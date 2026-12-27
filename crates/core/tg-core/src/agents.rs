//! Las sesiones de agentes vistas desde el núcleo: la tarea que tiene a su gestor
//! ([`tg_sessions::SessionManager`]), cumple lo que se pide de ellas y les cuenta a los
//! suscriptores cómo están.
//!
//! Empieza con la primera orden que hable de ellas: hasta entonces no se toca su carpeta.
//!
//! **Todo lo que sale de aquí va en un orden**: primero la foto, y después lo que depende de
//! ella, que son las respuestas y las pantallas. Sale por un solo sitio, [`Keeper::run`].
//!
//! Si esto se cae, por un pánico, se dice, y se sigue contestando a lo que se pida, que no se
//! puede: [`refuse_all`].

use std::collections::BTreeSet;
use std::future::poll_fn;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::pin::pin;
use std::sync::Arc;
use std::task::Poll;

use tg_agent::{AgentAdapter, EnvVars};
use tg_sessions::{
    Error as SessionError, Outside, SessionManager, Sessions, SessionsConfig, Watch,
};
use tg_settings::LoadedSettings;
use tg_term::TerminalHost;
use tg_types::{GridSize, SessionId, TerminalId};
use tg_vt::CellPixels;
use tg_worktree::Error as WorktreeError;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::task::{JoinError, JoinSet};

use crate::mailbox::{Sink, Subscribers};
use crate::terminal::{self, Cells, Shared};
use crate::{Error, Event, Removing, Request, SessionCommand, WorktreesRoot};

pub(crate) mod terminals;

use terminals::AgentTerminals;

/// Con qué tamaño nacen los agentes mientras la interfaz no diga otro. No debería hacer
/// falta: lo dice antes de lanzar ninguno.
pub(crate) const CELLS: Cells = match (GridSize::new(120, 30), CellPixels::new(8, 16)) {
    (Ok(size), Ok(cell_px)) => (size, cell_px),
    _ => panic!("ninguna medida es cero"),
};

/// Quien da lo de fuera: git, los agentes instalados y el reloj. Se llama en un hilo que
/// puede esperar, porque buscar git es recorrer el `PATH`.
pub(crate) type NewOutside = Box<dyn FnOnce(EnvVars) -> Arc<dyn Outside> + Send>;

/// Con qué se empieza.
pub(crate) struct Start {
    pub(crate) folder: PathBuf,
    pub(crate) worktrees_root: WorktreesRoot,
    pub(crate) new_outside: NewOutside,
}

/// Lo que se le pide a la tarea.
pub(crate) enum Order {
    /// Alguien más mira.
    Subscribe(Arc<Sink>),
    /// Han cambiado los ajustes.
    Settings(Arc<LoadedSettings>),
    Command(SessionCommand),
}

/// Lleva las sesiones hasta que se suelta quien manda las órdenes, y entonces las cierra
/// todas, bien. Quien la espera pone el plazo.
pub(crate) async fn run<H: TerminalHost + 'static>(
    shared: Arc<Shared<H>>,
    start: Start,
    mut orders: UnboundedReceiver<Order>,
) {
    let has_crashed = {
        let mut work = pin!(keep(Arc::clone(&shared), start, &mut orders));
        poll_fn(|context| {
            // Después de un pánico no se vuelve a tocar.
            let polled = catch_unwind(AssertUnwindSafe(|| work.as_mut().poll(context)));
            polled.map_or(Poll::Ready(true), |polled| polled.map(|done| done.is_err()))
        })
        .await
    };
    if has_crashed {
        refuse_all(&shared, &mut orders).await;
    }
}

/// Lo que se dice cuando se ha caído quien las lleva.
const CRASHED: &str = "ha fallado Termigod; ciérralo y vuelve a abrirlo";

/// Dice que ya no las lleva nadie, y contesta a lo que quede por hacer y a lo que se pida: quien
/// espera una respuesta no la espera siempre. Lo que se estuviera haciendo no se sabe qué era, y
/// queda dicho con lo primero.
async fn refuse_all<H>(shared: &Shared<H>, orders: &mut UnboundedReceiver<Order>) {
    let down = || refusal(Request::LoadSessions);
    // A todos, también a los que se estaban apuntando.
    shared.subscribers.send(down());
    let mut queued = orders.len();
    while let Some(order) = orders.recv().await {
        let is_new = queued == 0;
        queued = queued.saturating_sub(1);
        match order {
            Order::Subscribe(sink) if is_new => sink.send(down()),
            Order::Subscribe(_) | Order::Settings(_) => {}
            Order::Command(command) => {
                if let Some(event) = refuse(command) {
                    shared.subscribers.send(event);
                }
            }
        }
    }
}

fn refusal(request: Request) -> Event {
    Event::Error(Error {
        request,
        detail: CRASHED.to_owned(),
        gone: false,
    })
}

/// Lo que se contesta a una orden que ya no puede hacer nadie. Las que no contestan nunca, nada.
fn refuse(command: SessionCommand) -> Option<Event> {
    Some(refusal(match command {
        SessionCommand::Load | SessionCommand::Restore | SessionCommand::FindAgents => {
            Request::LoadSessions
        }
        SessionCommand::Create(new) => Request::CreateSession(new.id),
        SessionCommand::Resume { session, .. } => Request::ResumeSession(session),
        SessionCommand::Stop { session } => Request::StopSession(session),
        SessionCommand::Archive { session } => Request::ArchiveSession(session),
        SessionCommand::Remove { session, .. } => Request::RemoveSession(session),
        SessionCommand::RemoveLeftover { .. } => Request::RemoveLeftover,
        SessionCommand::LookAt { folder } => {
            let found = Err(CRASHED.to_owned());
            return Some(Event::FolderLooked { folder, found });
        }
        SessionCommand::SetSize { .. }
        | SessionCommand::Show { .. }
        | SessionCommand::MarkSeen { .. }
        | SessionCommand::Refresh { .. } => return None,
    }))
}

/// Lo que hace [`run`] mientras no se cae. Da un error si no ha podido ni empezar.
async fn keep<H: TerminalHost + 'static>(
    shared: Arc<Shared<H>>,
    start: Start,
    orders: &mut UnboundedReceiver<Order>,
) -> Result<(), JoinError> {
    let env = shared.env.vars();
    let outside = tokio::task::spawn_blocking(move || (start.new_outside)(env));
    let outside = outside.await?;
    let (worktrees_root, is_fixed) = match start.worktrees_root {
        WorktreesRoot::UnlessSet(root) => (root, false),
        WorktreesRoot::Always(root) => (root, true),
    };
    let config = SessionsConfig {
        folder: start.folder,
        worktrees_root,
    };
    let agents = tg_agent_pty::agents().unwrap_or_else(|problem| {
        // Con las definiciones que trae Termigod no pasa.
        let subscribers = &shared.subscribers;
        subscribers.error(Request::LoadSessions, problem.to_string(), false);
        Vec::new()
    });
    let agents = agents.into_iter();
    let agents = agents.map(|agent| Arc::new(agent) as Arc<dyn AgentAdapter>);
    let settings = Arc::clone(&shared.settings.borrow());
    let manager = SessionManager::start(
        config,
        without_root(settings, is_fixed),
        agents.collect(),
        AgentTerminals(Arc::clone(&shared)),
        outside,
    );
    let mut watch = manager.subscribe();
    let keeper = Keeper {
        photo: watch.now(),
        watch,
        manager,
        shared,
        is_root_fixed: is_fixed,
        subscribers: Subscribers::default(),
        answers: JoinSet::new(),
        shown: Vec::new(),
        on_screen: BTreeSet::new(),
        is_restored: false,
        is_finding: false,
    };
    keeper.run(orders).await;
    Ok(())
}

/// Los ajustes, sin la raíz de los worktrees si es siempre la misma.
fn without_root(settings: Arc<LoadedSettings>, is_fixed: bool) -> Arc<LoadedSettings> {
    if !is_fixed || settings.settings.worktrees.root.is_none() {
        return settings;
    }
    let mut settings = Arc::unwrap_or_clone(settings);
    settings.settings.worktrees.root = None;
    Arc::new(settings)
}

type Manager<H> = SessionManager<AgentTerminals<H>>;

struct Keeper<H: TerminalHost + 'static> {
    manager: Manager<H>,
    watch: Watch,
    shared: Arc<Shared<H>>,
    /// Si la raíz de los worktrees no la cambian los ajustes.
    is_root_fixed: bool,
    /// Los que ya tienen la foto. Son los del núcleo, menos los que acaban de llegar.
    subscribers: Subscribers,
    /// Lo que se está haciendo y tiene que contestar.
    answers: JoinSet<Option<Event>>,
    /// La última que se ha mandado.
    photo: Arc<Sessions>,
    /// Las que enseña la interfaz.
    shown: Vec<SessionId>,
    /// Los terminales de esas, que son los que miran los suscriptores.
    on_screen: BTreeSet<TerminalId>,
    is_restored: bool,
    /// Ya se están buscando los agentes.
    is_finding: bool,
}

/// Lo siguiente que pasa.
enum Next {
    Photo(Arc<Sessions>),
    Answer(Option<Event>),
    Order(Order),
    Quit,
}

impl<H: TerminalHost + 'static> Keeper<H> {
    async fn run(mut self, orders: &mut UnboundedReceiver<Order>) {
        loop {
            match self.next(orders).await {
                Next::Photo(photo) => {
                    self.photo = Arc::clone(&photo);
                    self.subscribers.send(Event::Sessions(photo));
                    self.follow_shown();
                }
                Next::Answer(answer) => {
                    if let Some(event) = answer {
                        self.is_finding &= !matches!(event, Event::Agents(_));
                        self.subscribers.send(event);
                    }
                }
                Next::Order(Order::Subscribe(sink)) => self.subscribe(sink),
                Next::Order(Order::Settings(settings)) => {
                    let settings = without_root(settings, self.is_root_fixed);
                    self.manager.set_settings(settings);
                }
                Next::Order(Order::Command(command)) => self.command(command),
                Next::Quit => break,
            }
        }
        // Desde aquí no sale ninguna foto: a un agente que está trabajando se le pide que
        // salga, puede contar entonces que ha terminado, y la interfaz avisaría de ello.
        self.manager.shutdown().await;
    }

    /// La foto va delante: quien contesta ya la ha cambiado, y la respuesta depende de ella.
    async fn next(&mut self, orders: &mut UnboundedReceiver<Order>) -> Next {
        let mut changed = pin!(self.watch.changed());
        let answers = &mut self.answers;
        poll_fn(|context| {
            if let Poll::Ready(photo) = changed.as_mut().poll(context) {
                // No acaba nunca antes que el gestor, que está aquí.
                return Poll::Ready(photo.map_or(Next::Quit, Next::Photo));
            }
            // Sin nada pendiente dice que se ha acabado, y no es eso. Estas tareas no se caen: lo
            // que se caiga dentro del gestor lo cuenta él, como un error más.
            if let Poll::Ready(Some(done)) = answers.poll_join_next(context) {
                return Poll::Ready(Next::Answer(done.unwrap_or_default()));
            }
            let order = orders.poll_recv(context);
            order.map(|order| order.map_or(Next::Quit, Next::Order))
        })
        .await
    }

    fn subscribe(&mut self, sink: Arc<Sink>) {
        sink.send(Event::Sessions(Arc::clone(&self.photo)));
        for &terminal in &self.on_screen {
            // Uno que se acaba de cerrar no tiene nada que enseñar.
            let watch = terminal::Order::Watch(Arc::clone(&sink));
            let _ = self.shared.terminals.order(terminal, watch);
        }
        self.subscribers.add(sink);
    }

    /// Los suscriptores miran los terminales de las que se enseñan, y ninguno más. Cambian
    /// cuando la interfaz enseña otras y cuando una sesión cambia de terminal.
    fn follow_shown(&mut self) {
        let shown = self.shown.iter().filter_map(|&id| self.photo.get(id));
        let wanted: BTreeSet<_> = shown.filter_map(|session| session.terminal).collect();
        let terminals = &self.shared.terminals;
        for &hidden in self.on_screen.difference(&wanted) {
            // Si ya está cerrado, lo que quede por contar es solo cómo acaba, y a quien ni ha
            // visto su pantalla ya no le sirve. Sin quitarla, se acumularía una por cada vez que
            // se relanza el agente.
            let _ = terminals.order(hidden, terminal::Order::Unwatch);
            for sink in self.subscribers.list() {
                sink.withdraw(hidden);
            }
        }
        for &new in wanted.difference(&self.on_screen) {
            for sink in self.subscribers.list() {
                let _ = terminals.order(new, terminal::Order::Watch(sink));
            }
        }
        self.on_screen = wanted;
    }

    /// Hace lo que se pide. **Cuenta desde aquí**, y lo que tarda contesta después: así van
    /// en el orden en que se mandan.
    fn command(&mut self, command: SessionCommand) {
        let manager = &self.manager;
        match command {
            SessionCommand::Load => {}
            SessionCommand::Restore => self.restore(),
            SessionCommand::SetSize { size, cell_px } => {
                self.shared.agent_cells.send_replace((size, cell_px));
            }
            SessionCommand::Show { sessions, in_front } => {
                self.manager
                    .set_watched(if in_front { &sessions } else { &[] });
                self.shown = sessions;
                self.follow_shown();
            }
            SessionCommand::Create(new) => {
                let (session, request) = (new.id, Request::CreateSession(new.id));
                let created = move |created| Some(Event::SessionCreated { session, created });
                self.answer(request, None, manager.create(new), created);
            }
            SessionCommand::Resume { session, what } => {
                let work = manager.resume(session, what);
                self.answer(Request::ResumeSession(session), None, work, |()| None);
            }
            SessionCommand::Stop { session } => {
                let work = manager.stop(session);
                self.answer(Request::StopSession(session), None, work, |()| None);
            }
            SessionCommand::Archive { session } => {
                let work = manager.archive(session);
                self.answer(Request::ArchiveSession(session), None, work, |()| None);
            }
            SessionCommand::MarkSeen { session } => manager.mark_seen(session),
            SessionCommand::Remove { session, removal } => {
                let work = manager.remove(session, removal);
                let what = Some(Removing::Session(session));
                self.answer(Request::RemoveSession(session), what, work, |()| None);
            }
            SessionCommand::RemoveLeftover { folder, mode } => {
                let work = manager.remove_leftover(folder.clone(), mode);
                let what = Some(Removing::Leftover(folder));
                self.answer(Request::RemoveLeftover, what, work, |()| None);
            }
            SessionCommand::FindAgents => {
                if !std::mem::replace(&mut self.is_finding, true) {
                    let found = manager.find_agents();
                    let answer = async move { Some(Event::Agents(found.await)) };
                    self.answers.spawn(answer);
                }
            }
            SessionCommand::LookAt { folder } => {
                let looked = manager.look_at(folder.clone());
                self.answers.spawn(async move {
                    let found = looked.await.map_err(|error| error.to_string());
                    Some(Event::FolderLooked { folder, found })
                });
            }
            SessionCommand::Refresh { session } => manager.refresh(session),
        }
    }

    /// Reanuda las que estaban en marcha, si es lo que dicen los ajustes. Una sola vez: las
    /// que el usuario haya parado después no se relanzan solas.
    fn restore(&mut self) {
        let settings = Arc::clone(&self.shared.settings.borrow());
        let is_wanted = settings.settings.sessions.resume_on_start;
        if !std::mem::replace(&mut self.is_restored, true) && is_wanted {
            // Lo que falle queda dicho en cada sesión. Aunque no se espere, se hace.
            drop(self.manager.restore_all());
        }
    }

    /// Espera a `work`, que ya está en marcha, y contesta: `done` dice qué si va bien. `what`
    /// es lo que se quería quitar, si se quería quitar algo.
    fn answer<T: 'static>(
        &mut self,
        request: Request,
        what: Option<Removing>,
        work: impl Future<Output = tg_sessions::Result<T>> + Send + 'static,
        done: impl FnOnce(T) -> Option<Event> + Send + 'static,
    ) {
        self.answers.spawn(async move {
            match (work.await, what) {
                (Ok(result), _) => done(result),
                // Lo ha pedido él, o se está cerrando la app.
                (Err(SessionError::Cancelled | SessionError::Closing), _) => None,
                (Err(SessionError::Worktree(WorktreeError::WouldLose(losses))), Some(what)) => {
                    Some(Event::WouldLose { what, losses })
                }
                (Err(error), _) => Some(Event::Error(Error {
                    request,
                    gone: matches!(error, SessionError::NoSession(_)),
                    detail: error.to_string(),
                })),
            }
        });
    }
}
