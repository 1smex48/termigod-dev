//! El hilo del núcleo: arranca lo que haya que arrancar, reparte las órdenes y,
//! al acabar, lo cierra todo en orden.

use std::collections::BTreeMap;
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
use tokio::time::timeout;

use crate::env::Env;
use crate::mailbox::{Sink, Subscribers};
use crate::terminal::{self, CLOSED, Order, Shared};
use crate::{Command, CoreConfig, Error, Event, OpenTerminal, Request, layouts, shells};

/// Lo que se espera al disco al cerrar: a que se guarden las disposiciones, y a
/// que acabe quien esté leyendo. Con un disco que no contesta se cierra igual.
const DISK_PATIENCE: Duration = Duration::from_secs(5);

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
    config: CoreConfig,
    patience: Duration,
    new_host: impl FnOnce(&CoreConfig) -> Result<H, String>,
    runtime: Runtime,
    mut messages: UnboundedReceiver<Message>,
    to_core: UnboundedSender<Message>,
) {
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
        theme: watch::Sender::new(config.theme),
        recordings_dir: config.recordings_dir,
        turn: Semaphore::new(1),
        patience,
        subscribers: Subscribers::default(),
    });
    let core = Core {
        shared: Arc::clone(&shared),
        settings,
        unwatched: watcher.as_ref().err().map(cannot_watch),
        layouts_dir: config.layouts_dir,
        terminals: BTreeMap::new(),
    };
    runtime.block_on(core.serve(&mut messages));
    drop(watcher);
    // Aquí se sueltan todas las tareas. Lo que se estuviera abriendo se cierra.
    runtime.shutdown_timeout(DISK_PATIENCE);
    // Ya solo queda este: cierra los terminales, espera a que acaben y, después,
    // les dice a los suscriptores que se ha parado.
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
    settings: Arc<LoadedSettings>,
    /// Por qué no se vigilan los ajustes, si no se pudo.
    unwatched: Option<Error>,
    layouts_dir: PathBuf,
    /// Por dónde se le habla a cada terminal. Los cerrados se quedan, para
    /// distinguirlos de los que no han existido, pero sin su canal, que ocupa unos
    /// 2 KiB: ver [`forget_closed`](Self::forget_closed).
    terminals: BTreeMap<TerminalId, Option<UnboundedSender<Order>>>,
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
                    self.settings = Arc::new(loaded);
                    let settings = Event::Settings(Arc::clone(&self.settings));
                    self.shared.subscribers.send(settings);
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
                    Command::Close { terminal } => self.order(terminal, Order::Close),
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
                    Command::DetectShells => self.detect_shells(),
                    Command::Quit => break,
                },
            }
        }
        drop(to_disk);
        let _ = timeout(DISK_PATIENCE, keeper).await;
    }

    fn subscribe(&mut self, sink: Arc<Sink>) {
        sink.send(Event::Settings(Arc::clone(&self.settings)));
        if let Some(error) = &self.unwatched {
            sink.send(Event::Error(error.clone()));
        }
        for terminal in self.terminals.values().flatten() {
            // Uno cerrado no tiene nada que enseñar.
            let _ = terminal.send(Order::Watch(Arc::clone(&sink)));
        }
        self.shared.subscribers.add(sink);
    }

    fn open(&mut self, open: OpenTerminal) {
        let id = open.terminal;
        if self.terminals.contains_key(&id) {
            let detail = "ya ha habido un terminal con ese número";
            let subscribers = &self.shared.subscribers;
            subscribers.error(Request::Open(id), detail, false);
            return;
        }
        self.forget_closed();
        let (orders, queue) = unbounded_channel();
        for sink in self.shared.subscribers.list() {
            let _ = orders.send(Order::Watch(sink));
        }
        self.terminals.insert(id, Some(orders));
        tokio::spawn(terminal::run(
            Arc::clone(&self.shared),
            open,
            Arc::clone(&self.settings),
            queue,
        ));
    }

    /// Suelta el canal de los que se han cerrado.
    fn forget_closed(&mut self) {
        for terminal in self.terminals.values_mut() {
            if terminal.as_ref().is_some_and(UnboundedSender::is_closed) {
                *terminal = None;
            }
        }
    }

    fn order(&self, id: TerminalId, order: Order) {
        let subscribers = &self.shared.subscribers;
        let request = order.request(id);
        let Some(terminal) = self.terminals.get(&id) else {
            let request = request.unwrap_or(Request::Close(id));
            let detail = "no existe ningún terminal con ese número";
            subscribers.error(request, detail, true);
            return;
        };
        let orders = terminal.as_ref();
        let is_sent = orders.is_some_and(|orders| orders.send(order).is_ok());
        if let Some(request) = request
            && !is_sent
        {
            subscribers.error(request, CLOSED, true);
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
}

impl DiskOrder {
    fn request(&self) -> Request {
        match self {
            Self::SaveLayout(surface, _) => Request::SaveLayout(*surface),
            Self::LoadLayout(surface) => Request::LoadLayout(*surface),
            Self::SaveSurface(_) => Request::SaveSurface,
            Self::LoadSurface => Request::LoadSurface,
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
        })
    }
}

/// Guarda y lee disposiciones, y la superficie que se ve, de una en una y en el
/// orden en que se piden: leer justo después de guardar da lo guardado.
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
    use std::task::{Context, Waker};

    use tg_vt::{ColorScheme, Palette, Rgb, TerminalColors};

    use super::*;
    use crate::mailbox::mailbox;

    /// Uno que no ha arrancado, sin nada dentro.
    fn core() -> Core<tg_term::InProcHost> {
        let black = Rgb::new(0, 0, 0);
        let theme = Theme {
            scheme: ColorScheme::Dark,
            colors: TerminalColors {
                foreground: black,
                background: black,
                cursor: black,
                palette: Palette::xterm([black; 16]),
            },
        };
        Core {
            shared: Arc::new(Shared {
                host: Err("no hay".to_owned()),
                env: Arc::new(Env::new(Vec::new())),
                theme: watch::Sender::new(theme),
                recordings_dir: PathBuf::new(),
                turn: Semaphore::new(1),
                patience: Duration::ZERO,
                subscribers: Subscribers::default(),
            }),
            settings: Arc::default(),
            unwatched: None,
            layouts_dir: PathBuf::new(),
            terminals: BTreeMap::new(),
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

    #[test]
    fn de_un_cerrado_no_se_guarda_el_canal() {
        let mut core = core();
        let (closed, open) = (TerminalId::new(1), TerminalId::new(2));
        let (orders, mut queue) = unbounded_channel();
        core.terminals.insert(closed, Some(orders));
        let (orders, mut others) = unbounded_channel();
        core.terminals.insert(open, Some(orders));
        queue.close();
        core.forget_closed();
        let kept = core.terminals.values().map(Option::is_some);
        assert_eq!(kept.collect::<Vec<_>>(), [false, true]);
        core.order(open, Order::Close);
        let mut context = Context::from_waker(Waker::noop());
        assert!(others.poll_recv(&mut context).is_ready());
    }
}
