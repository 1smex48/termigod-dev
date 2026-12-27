//! El hilo del núcleo: arranca lo que haya que arrancar, reparte las órdenes y,
//! al acabar, lo cierra todo en orden.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tg_settings::store::StoreError;
use tg_settings::{LoadedSettings, SettingsFile, WatchIntervals};
use tg_term::{TerminalHost, Theme};
use tg_types::{LayoutSpec, Surface, TerminalId};
use tokio::runtime::Runtime;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::{Semaphore, watch};
use tokio::task::JoinHandle;
use tokio::time::{Instant, timeout, timeout_at};

use crate::env::Env;
use crate::mailbox::{Sink, Subscribers};
use crate::terminal::{self, CLOSED, Order, Shared};
use crate::terminals::{Missing, Numbers, Terminals};
use crate::{Command, CoreConfig, Error, Event, OpenTerminal, Request, agents, layouts, shells};

/// Lo que se espera al disco al cerrar: a que se guarden las disposiciones, y a
/// que acabe quien esté leyendo. Con un disco que no contesta se cierra igual.
const DISK_PATIENCE: Duration = Duration::from_secs(5);

/// Lo que se espera a que se cierren bien las sesiones de agentes ([`Patience::agents`]).
const AGENTS_PATIENCE: Duration = Duration::from_secs(10);

/// Lo que tarda como mucho el anfitrión en cerrar los terminales, que acaban a la vez: diez
/// segundos hasta que mata a los que no hacen caso, y otros diez hasta que los da por
/// imposibles (`tg-term`, `actor.rs`).
const HOST_PATIENCE: Duration = Duration::from_secs(10 + 10);

/// Lo que tarda como mucho en llegar [`Event::Stopped`](crate::Event::Stopped) después de
/// [`Command::Quit`](crate::Command::Quit). Suele ser un instante: esto es con un disco que no
/// contesta y un programa que no se deja matar.
///
/// Quien se canse de esperar antes puede dejar un agente en marcha.
pub const MAX_CLOSE: Duration = AGENTS_PATIENCE
    // Lo de las disposiciones va a la vez que los agentes, y tiene menos. Esto es lo que se
    // espera después a quien esté usando el disco.
    .saturating_add(DISK_PATIENCE)
    .saturating_add(HOST_PATIENCE);
const _: () = assert!(DISK_PATIENCE.as_secs() <= AGENTS_PATIENCE.as_secs());

/// Lo que se espera.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Patience {
    /// Al terminal que se está abriendo, para abrir el siguiente, y a todos al cambiar el
    /// tema. Lo normal son milisegundos.
    pub(crate) terminal: Duration,
    /// A que se cierren bien las sesiones de agentes, al cerrar la app. A cada una se le
    /// pide que salga, y las definiciones de los agentes le dan tres segundos; después se
    /// mata, que son milisegundos. Pasado esto **no se queda ninguna sin cerrar**: siguen en
    /// el anfitrión, que las cierra y espera lo que haga falta. Lo que se pierde es que otra
    /// app se las pueda quedar antes de que acabe el proceso.
    pub(crate) agents: Duration,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            terminal: Duration::from_secs(5),
            agents: AGENTS_PATIENCE,
        }
    }
}

/// Lo que hace falta para arrancar, menos el anfitrión.
pub(crate) struct Parts {
    pub(crate) config: CoreConfig,
    pub(crate) patience: Patience,
    pub(crate) numbers: Arc<Numbers>,
    pub(crate) new_outside: agents::NewOutside,
}

/// Lo que le llega al hilo, por orden.
pub(crate) enum Message {
    Command(Command),
    Subscribe(Sink),
    /// Ha cambiado el archivo de configuración.
    Settings(LoadedSettings),
}

/// Todo el hilo del núcleo, desde que arranca hasta que no queda nada.
///
/// Leer los ajustes y cargar el par van aquí, antes de atender nada: pueden
/// tardar, y todo lo demás los necesita. Lo que se mande mientras espera.
pub(crate) fn run<H: TerminalHost + 'static>(
    parts: Parts,
    new_host: impl FnOnce(&CoreConfig) -> Result<H, String>,
    runtime: Runtime,
    mut messages: UnboundedReceiver<Message>,
    to_core: UnboundedSender<Message>,
) {
    let Parts {
        config, patience, ..
    } = parts;
    let host = new_host(&config);
    let file = SettingsFile::open(config.settings_file);
    let settings = Arc::new(file.loaded().clone());
    let watcher = file.watch(WatchIntervals::default(), move |loaded| {
        // Si ya no está, se está cerrando.
        let _ = to_core.send(Message::Settings(loaded));
    });
    let shared = Arc::new(Shared {
        host,
        env: Arc::new(Env::new(config.env)),
        settings: watch::Sender::new(settings),
        theme: watch::Sender::new(config.theme),
        agent_cells: watch::Sender::new(agents::CELLS),
        recordings_dir: config.recordings_dir,
        turn: Semaphore::new(1),
        patience: patience.terminal,
        numbers: parts.numbers,
        terminals: Terminals::default(),
        subscribers: Subscribers::default(),
    });
    let core = Core {
        shared: Arc::clone(&shared),
        unwatched: watcher.as_ref().err().map(cannot_watch),
        layouts_dir: config.layouts_dir,
        agents_start: Some(agents::Start {
            folder: config.sessions_dir,
            worktrees_root: config.worktrees_root,
            new_outside: parts.new_outside,
        }),
        agents: None,
        agents_patience: patience.agents,
    };
    runtime.block_on(core.serve(&mut messages));
    drop(watcher);
    // Aquí se sueltan todas las tareas. Lo que se estuviera abriendo se cierra.
    runtime.shutdown_timeout(DISK_PATIENCE);
    // Ya solo queda este: cierra los terminales, también los de los agentes que no hayan
    // salido a tiempo, espera a que acaben y, después, les dice a los suscriptores que se ha
    // parado.
    drop(shared);
    // Y quien se suscribió demasiado tarde se entera al soltarse `messages`.
}

fn cannot_watch(error: &io::Error) -> Error {
    Error {
        request: Request::WatchSettings,
        detail: error.to_string(),
        gone: false,
    }
}

struct Core<H> {
    shared: Arc<Shared<H>>,
    /// Por qué no se vigilan los ajustes, si no se pudo.
    unwatched: Option<Error>,
    layouts_dir: PathBuf,
    /// Con qué empezar a llevar las sesiones de agentes, mientras nadie pregunte por ellas.
    agents_start: Option<agents::Start>,
    /// La tarea que las lleva, desde entonces.
    agents: Option<Agents>,
    /// Lo que se espera a que se cierren.
    agents_patience: Duration,
}

struct Agents {
    orders: UnboundedSender<agents::Order>,
    task: JoinHandle<()>,
}

impl<H: TerminalHost + 'static> Core<H> {
    /// Atiende hasta que se pide parar. No espera nunca a nadie: todo lo que
    /// puede tardar va en su tarea.
    async fn serve(mut self, messages: &mut UnboundedReceiver<Message>) {
        let (to_disk, disk) = unbounded_channel();
        let dir = self.layouts_dir.clone();
        let keeper = tokio::spawn(keep_layouts(Arc::clone(&self.shared), dir, disk));
        tokio::spawn(apply_theme(
            Arc::clone(&self.shared),
            self.shared.theme.subscribe(),
        ));
        while let Some(message) = messages.recv().await {
            match message {
                Message::Subscribe(sink) => self.subscribe(Arc::new(sink)),
                Message::Settings(loaded) => {
                    let loaded = Arc::new(loaded);
                    self.shared.settings.send_replace(Arc::clone(&loaded));
                    self.tell_agents(agents::Order::Settings(Arc::clone(&loaded)));
                    self.shared.subscribers.send(Event::Settings(loaded));
                }
                Message::Command(command) => match command {
                    Command::Open(open) => self.open(open),
                    Command::Input { terminal, event } => {
                        self.order(terminal, Order::Input(event));
                    }
                    Command::Scroll { terminal, to } => {
                        self.order(terminal, Order::Scroll(to));
                    }
                    Command::ReadText { terminal, span } => {
                        self.order(terminal, Order::ReadText(span));
                    }
                    Command::Resize {
                        terminal,
                        size,
                        cell_px,
                    } => self.order(terminal, Order::Resize(size, cell_px)),
                    Command::Close { terminal } => self.close(terminal),
                    Command::SetTheme(theme) => {
                        self.shared.theme.send_replace(*theme);
                    }
                    // La tarea del disco vive más que este bucle.
                    Command::SaveLayout { surface, layout } => {
                        let _ = to_disk.send(DiskOrder::SaveLayout(surface, layout));
                    }
                    Command::LoadLayout { surface } => {
                        let _ = to_disk.send(DiskOrder::LoadLayout(surface));
                    }
                    Command::SaveSurface { surface } => {
                        let _ = to_disk.send(DiskOrder::SaveSurface(surface));
                    }
                    Command::LoadSurface => {
                        let _ = to_disk.send(DiskOrder::LoadSurface);
                    }
                    Command::SaveMainSurface { surface } => {
                        let _ = to_disk.send(DiskOrder::SaveMainSurface(surface));
                    }
                    Command::LoadMainSurface => {
                        let _ = to_disk.send(DiskOrder::LoadMainSurface);
                    }
                    Command::Session(command) => {
                        self.start_agents();
                        self.tell_agents(agents::Order::Command(command));
                    }
                    Command::DetectShells => self.detect_shells(),
                    Command::Quit => break,
                },
            }
        }
        // Al soltar por donde se les pide, cada tarea acaba lo suyo, las dos a la vez.
        drop(to_disk);
        let deadline = Instant::now() + self.agents_patience;
        let agents = self.agents.take().map(|Agents { orders, task }| {
            drop(orders);
            task
        });
        let _ = timeout(DISK_PATIENCE, keeper).await;
        if let Some(agents) = agents {
            let _ = timeout_at(deadline, agents).await;
        }
    }

    /// Empieza a llevar las sesiones de agentes, si no se llevan ya.
    fn start_agents(&mut self) {
        let Some(start) = self.agents_start.take() else {
            return;
        };
        let (orders, queue) = unbounded_channel();
        for sink in self.shared.subscribers.list() {
            let _ = orders.send(agents::Order::Subscribe(sink));
        }
        let task = tokio::spawn(agents::run(Arc::clone(&self.shared), start, queue));
        self.agents = Some(Agents { orders, task });
    }

    /// Le manda algo a la tarea que las lleva, si hay.
    fn tell_agents(&self, order: agents::Order) {
        if let Some(agents) = &self.agents {
            let _ = agents.orders.send(order);
        }
    }

    fn subscribe(&mut self, sink: Arc<Sink>) {
        let settings = Arc::clone(&self.shared.settings.borrow());
        sink.send(Event::Settings(settings));
        if let Some(error) = &self.unwatched {
            sink.send(Event::Error(error.clone()));
        }
        for terminal in self.shared.terminals.of_the_interface() {
            // Uno cerrado no tiene nada que enseñar.
            let watch = Order::Watch(Arc::clone(&sink));
            let _ = self.shared.terminals.order(terminal, watch);
        }
        // Lo de las sesiones se lo cuenta quien las lleva.
        self.tell_agents(agents::Order::Subscribe(Arc::clone(&sink)));
        self.shared.subscribers.add(sink);
    }

    fn open(&mut self, open: OpenTerminal) {
        let id = open.terminal;
        let shared = &self.shared;
        let Some(queue) = shared.terminals.add(id, None) else {
            let detail = "ya ha habido un terminal con ese número";
            shared.subscribers.error(Request::Open(id), detail, false);
            return;
        };
        for sink in shared.subscribers.list() {
            let _ = shared.terminals.order(id, Order::Watch(sink));
        }
        let settings = Arc::clone(&shared.settings.borrow());
        tokio::spawn(terminal::run(Arc::clone(shared), open, settings, queue));
    }

    /// Cierra uno que haya abierto la interfaz. El de una sesión no: cerrarlo mata al agente
    /// en el acto, y antes hay que pedirle que salga.
    fn close(&self, id: TerminalId) {
        if !self.shared.terminals.is_of_an_agent(id) {
            return self.order(id, Order::Close);
        }
        let detail = "es de una sesión de agente, que se para o se archiva";
        let subscribers = &self.shared.subscribers;
        subscribers.error(Request::Close(id), detail, false);
    }

    fn order(&self, id: TerminalId, order: Order) {
        let subscribers = &self.shared.subscribers;
        let request = order.request(id);
        match (self.shared.terminals.order(id, order), request) {
            (Err(Missing::Unknown), request) => {
                let request = request.unwrap_or(Request::Close(id));
                let detail = "no existe ningún terminal con ese número";
                subscribers.error(request, detail, true);
            }
            (Err(Missing::Closed), Some(request)) => subscribers.error(request, CLOSED, true),
            (Err(Missing::Closed), None) | (Ok(()), _) => {}
        }
    }

    fn detect_shells(&self) {
        let shared = Arc::clone(&self.shared);
        tokio::spawn(async move {
            let env = Arc::clone(&shared.env);
            let found = tokio::task::spawn_blocking(move || shells::detect(&env)).await;
            if let Ok(shells) = found {
                shared.subscribers.send(Event::Shells(shells));
            }
        });
    }
}

/// Lo que se hace en el disco.
enum DiskOrder {
    SaveLayout(Surface, LayoutSpec),
    LoadLayout(Surface),
    SaveSurface(Surface),
    LoadSurface,
    SaveMainSurface(Surface),
    LoadMainSurface,
}

impl DiskOrder {
    fn request(&self) -> Request {
        match self {
            Self::SaveLayout(surface, _) => Request::SaveLayout(*surface),
            Self::LoadLayout(surface) => Request::LoadLayout(*surface),
            Self::SaveSurface(_) => Request::SaveSurface,
            Self::LoadSurface => Request::LoadSurface,
            Self::SaveMainSurface(_) => Request::SaveMainSurface,
            Self::LoadMainSurface => Request::LoadMainSurface,
        }
    }

    /// Lo hace, y da lo que hay que contestar.
    fn carry_out(self, dir: &Path) -> Result<Option<Event>, StoreError> {
        Ok(match self {
            Self::SaveLayout(surface, layout) => {
                layouts::save(dir, surface, &layout)?;
                Some(Event::LayoutSaved { surface })
            }
            Self::LoadLayout(surface) => {
                let layout = layouts::load(dir, surface)?;
                Some(Event::LayoutLoaded { surface, layout })
            }
            Self::SaveSurface(surface) => {
                layouts::save_surface(dir, surface)?;
                None
            }
            Self::LoadSurface => {
                let surface = layouts::load_surface(dir)?;
                Some(Event::SurfaceLoaded { surface })
            }
            Self::SaveMainSurface(surface) => {
                layouts::save_main_surface(dir, surface)?;
                None
            }
            Self::LoadMainSurface => {
                let surface = layouts::load_main_surface(dir)?;
                Some(Event::MainSurfaceLoaded { surface })
            }
        })
    }
}

/// Guarda y lee disposiciones, la superficie que se ve y la pantalla principal, de una en
/// una y en el orden en que se piden: leer justo después de guardar da lo guardado.
async fn keep_layouts<H: TerminalHost>(
    shared: Arc<Shared<H>>,
    dir: PathBuf,
    mut orders: UnboundedReceiver<DiskOrder>,
) {
    while let Some(order) = orders.recv().await {
        let request = order.request();
        let dir = dir.clone();
        let done = tokio::task::spawn_blocking(move || order.carry_out(&dir));
        let done = match done.await {
            Ok(done) => done.map_err(|error| error.to_string()),
            Err(error) => Err(error.to_string()),
        };
        match done {
            Ok(Some(event)) => shared.subscribers.send(event),
            Ok(None) => {}
            Err(detail) => shared.subscribers.error(request, detail, false),
        }
    }
}

/// Lleva cada cambio de tema a los terminales. De varios seguidos, el último.
async fn apply_theme<H: TerminalHost>(shared: Arc<Shared<H>>, mut theme: watch::Receiver<Theme>) {
    let Ok(host) = &shared.host else { return };
    while theme.changed().await.is_ok() {
        let current = theme.borrow_and_update().clone();
        // Ya se les ha pedido a todos: a uno que no contesta no se le espera, para
        // que el tema siguiente les llegue a los demás.
        if let Ok(Err(error)) = timeout(shared.patience, host.set_theme(current)).await {
            let subscribers = &shared.subscribers;
            subscribers.error(Request::SetTheme, error.detail(), false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mailbox::mailbox;

    /// Uno que no ha arrancado, sin nada dentro.
    fn core() -> Core<tg_term::InProcHost> {
        Core {
            shared: Arc::new(Shared::with_host(Err("no hay".to_owned()))),
            unwatched: None,
            layouts_dir: PathBuf::new(),
            agents_start: None,
            agents: None,
            agents_patience: Duration::ZERO,
        }
    }

    /// No hay forma de que falle desde fuera: el sistema tendría que negar un hilo.
    #[test]
    fn que_no_se_vigilan_los_ajustes_se_le_dice_a_cada_uno() {
        let mut core = core();
        core.unwatched = Some(cannot_watch(&io::Error::other("no hay hilos")));
        for _ in 0..2 {
            let (sink, mut events) = mailbox();
            core.subscribe(Arc::new(sink));
            let settings = events.try_next();
            assert!(matches!(settings, Some(Event::Settings(_))), "{settings:?}");
            let Some(Event::Error(error)) = events.try_next() else {
                panic!("no se dice")
            };
            assert_eq!(
                error.to_string(),
                "no se pudo vigilar los ajustes: no hay hilos"
            );
        }
    }
}
