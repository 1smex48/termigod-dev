//! Lo que se sabe de cada sesión, y qué cambia con cada cosa que pasa.
//!
//! Aquí no hay tareas, ni disco, ni reloj: lo que pasa entra por los métodos, y salen la foto
//! ([`Registry::photo`]), lo que hay que guardar ([`Registry::saved`]) y lo que toca preguntarle a
//! git ([`Registry::take_looks`], [`Registry::take_questions`]). Todo se deduce del estado, así
//! que nadie tiene que acordarse de pedirlo.

use std::collections::BTreeMap;
use std::mem;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use tg_agent::{
    AgentAdapter, AgentId, ExitRequest, Opening, ProcessExit, StatusTracker, VersionCheck,
};
use tg_settings::store::{StoreError, Version};
use tg_types::{SessionId, SessionState, TerminalId};
use tg_vt::ProgramStatus;
use tg_worktree::{InUse, Listed, State, WorktreeId, WorktreeStatus};

use crate::cut::{Cut, Why};
use crate::record::{Launched, Place, Record, Saved, Tree};
use crate::{
    Access, Can, Error, GitInfo, Leftover, NewSession, Phase, Repository, Result, Seen,
    SessionInfo, Sessions, Stopped,
};

#[cfg(test)]
mod tests;

/// Cuántas veces seguidas se reanudan las sesiones al abrir la app, si las veces anteriores la
/// app murió enseguida. Lo que la tumbe puede ser una de ellas, y sin este tope no se podría
/// abrir.
const MAX_RESTORES: u32 = 2;

/// Lo que puede medir el nombre de una sesión, en caracteres.
const MAX_NAME: usize = 200;

/// Los agentes que se conocen.
pub(crate) type Agents = [Arc<dyn AgentAdapter>];

pub(crate) fn find_agent(agents: &Agents, id: &AgentId) -> Option<Arc<dyn AgentAdapter>> {
    let mut agents = agents.iter();
    agents.find(|agent| agent.descriptor().id == *id).cloned()
}

/// Una ruta que se puede guardar: completa, y de texto. Una que no lo fuera impediría guardar
/// las demás sesiones.
pub(crate) fn check_path(path: &Path) -> Result<()> {
    let is_good = path.is_absolute() && path.to_str().is_some();
    is_good
        .then_some(())
        .ok_or_else(|| Error::BadFolder(path.to_owned()))
}

#[derive(Default)]
pub(crate) struct Registry {
    access: Access,
    problem: Option<StoreError>,
    is_closing: bool,
    restore_attempts: u32,
    restore_skipped: bool,
    places: Vec<Listing>,
    list_wanted: bool,
    /// Cuántas carpetas se han quitado.
    removals: u64,
    /// Por orden de número.
    sessions: Vec<Session>,
    waiting: Vec<SessionId>,
    /// Las que el usuario tiene a la vista, se conozcan o no: la interfaz puede enseñar una
    /// antes de que exista.
    watched: Vec<SessionId>,
    /// Lo que se sabe de git, por copia de trabajo: en una puede haber varias sesiones.
    checkouts: BTreeMap<PathBuf, Checkout>,
}

/// Un sitio con worktrees, y los que había la última vez que se miró.
struct Listing {
    place: Place,
    found: Vec<Listed>,
}

/// Una sesión.
struct Session {
    record: Record,
    /// Si va al disco. Una que se acaba de pedir, todavía no.
    is_kept: bool,
    agent: Option<Arc<dyn AgentAdapter>>,
    project: PathBuf,
    phase: Phase,
    since: Option<SystemTime>,
    /// Su creación o su lanzamiento, mientras duran.
    job: Option<Job>,
    /// Se está parando, archivando o quitando.
    is_busy: bool,
    run: Option<Run>,
    /// El terminal del último agente que acabó él solo y que todavía consta como en marcha.
    ended_alone: Option<TerminalId>,
    opening: Option<Opening>,
    version: Option<VersionCheck>,
    /// La próxima vez se reanuda por el identificador, y no la última de la carpeta.
    is_by_id_next: bool,
    /// La raíz de su copia de trabajo, si se sabe: una de [`Registry::checkouts`].
    checkout: Option<PathBuf>,
    question: Question,
}

/// Averiguar de qué copia de trabajo es la carpeta de una sesión.
#[derive(Default)]
struct Question {
    is_wanted: bool,
    /// Se está preguntando ahora.
    is_asked: bool,
    /// Por qué no se pudo saber la última vez. Mientras sea así, se vuelve a preguntar cada vez
    /// que la sesión cambia de fase.
    problem: Option<String>,
}

/// Algo que se está haciendo antes de que haya agente.
struct Job {
    cut: Arc<Cut>,
    /// Espera a que se reanuden otras, y no ha empezado.
    is_queued: bool,
    /// En qué estaba la sesión, por si se corta.
    before: Phase,
    /// Lo que se sabía del lanzamiento anterior, desde que se apunta el nuevo. Vuelve a valer si
    /// el nuevo no llega a nada.
    launch_before: Option<Launched>,
    /// El agente ya ha nacido, y se está cerrando porque lo han parado mientras nacía. Hasta
    /// entonces, el que tenga la sesión es el de antes.
    is_born: bool,
}

/// Un agente lanzado, hasta que se cierra su terminal.
pub(crate) struct Run {
    pub(crate) terminal: TerminalId,
    pub(crate) tracker: StatusTracker,
    pub(crate) exit: ExitRequest,
    /// Para que nadie quite la carpeta.
    pub(crate) in_use: Option<InUse>,
    /// Si sigue una conversación, lo que se sabía de si había trabajado.
    pub(crate) resumed: Option<Option<bool>>,
    /// Si, de no encontrar la última de la carpeta, se puede probar por el identificador.
    pub(crate) has_other_way: bool,
    pub(crate) has_exited: bool,
    /// Ya no queda ningún programa en el terminal.
    pub(crate) output_ended: bool,
}

impl Run {
    /// Si en su terminal queda algo vivo.
    fn has_programs(&self) -> bool {
        !(self.has_exited && self.output_ended)
    }

    /// Si ha trabajado en su conversación, como hay que guardarlo (nota 0015, punto 11).
    fn worked(&self) -> Option<bool> {
        let now = self.tracker.has_worked();
        let worked = match self.resumed {
            Some(before) if before == Some(true) || now == Some(true) => Some(true),
            Some(before) => before.and(now),
            None => now,
        };
        // Con el agente vivo, que no haya trabajado puede dejar de ser verdad sin que dé tiempo
        // a apuntarlo.
        let has_ended = matches!(self.tracker.state(), SessionState::Ended { .. });
        worked.filter(|&worked| worked || has_ended)
    }
}

/// Lo que hace falta saber de una sesión para lanzar su agente.
pub(crate) struct ToLaunch {
    pub(crate) agent: Arc<dyn AgentAdapter>,
    pub(crate) folder: PathBuf,
    /// Si la última conversación de la carpeta solo puede ser la suya.
    pub(crate) is_own_folder: bool,
    pub(crate) before: Launched,
}

/// Lo que hay que cerrar para parar una sesión.
pub(crate) struct ToClose {
    pub(crate) terminal: TerminalId,
    /// Cómo se le pide que salga. `None` si ya ha acabado.
    pub(crate) exit: Option<ExitRequest>,
}

/// Una copia de trabajo de un repositorio.
#[derive(Default)]
struct Checkout {
    git: GitInfo,
    /// Si la rama y el adelanto son de la fase de ahora.
    has_status: bool,
    changes_wanted: bool,
    /// El usuario ha pedido mirarla.
    is_by_hand: bool,
    is_looking: bool,
    was_free: bool,
    /// Se ha quitado su carpeta, y queda la sesión por quitar.
    is_gone: bool,
    /// Lo tiene quien la mira y quien la quita: git no puede estar abriendo sus archivos
    /// mientras se borran.
    turn: Arc<tokio::sync::Mutex<()>>,
}

/// Si se pueden abrir los archivos de una carpeta sin estorbar a nadie. De menos a más.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Usage {
    Free,
    /// Hay un agente que no cuenta en qué está. Solo si lo pide el usuario, que lo está viendo.
    Silent,
    /// Algo trabaja en ella, o puede empezar ahora mismo.
    Busy,
}

impl Session {
    fn new(record: Record, agents: &Agents, phase: Phase) -> Self {
        let folder = record.repository.as_ref().or(record.folder.as_ref());
        Self {
            agent: find_agent(agents, &record.agent),
            project: folder.cloned().unwrap_or_default(),
            checkout: None,
            question: Question::default(),
            record,
            is_kept: true,
            phase,
            since: None,
            job: None,
            is_busy: false,
            run: None,
            ended_alone: None,
            opening: None,
            version: None,
            is_by_id_next: false,
        }
    }

    /// Si se está lanzando otro agente, y el que tiene la sesión es todavía el de antes.
    fn is_replaced(&self) -> bool {
        let job = self.job.as_ref();
        job.is_some_and(|job| job.launch_before.is_some() && !job.is_born)
    }

    /// Lo que se guarda del lanzamiento de su agente. El de antes, mientras acaba de cerrarse,
    /// sigue hablando de su conversación y no de la nueva.
    fn launch_of_run(&mut self) -> &mut Launched {
        let is_replaced = self.is_replaced();
        let before = self.job.as_mut().filter(|_| is_replaced);
        let before = before.and_then(|job| job.launch_before.as_mut());
        before.unwrap_or(&mut self.record.launch)
    }

    fn is_alive(&self) -> bool {
        let has_ended = matches!(self.phase, Phase::Agent(SessionState::Ended { .. }));
        self.run.is_some() && matches!(self.phase, Phase::Agent(_)) && !has_ended
    }

    fn usage(&self) -> Usage {
        let Some(run) = &self.run else {
            // Sin agente, puede nacer en cualquier momento.
            return if self.job.is_some() {
                Usage::Busy
            } else {
                Usage::Free
            };
        };
        // Acabado el agente, lo que haya lanzado puede seguir escribiendo.
        let is_child_left = run.has_exited && !run.output_ended;
        if self.job.is_some() || is_child_left || run.tracker.is_anything_working() {
            Usage::Busy
        } else if run.tracker.state() == SessionState::Unknown {
            Usage::Silent
        } else {
            Usage::Free
        }
    }

    /// Si su agente puede tener abiertos los archivos de esa copia de trabajo. No basta con las
    /// que se sabe que están en ella: puede que git no contestara al preguntarle, o que el
    /// repositorio lo haya creado después el propio agente. Y uno trabaja también más abajo de
    /// donde se lanza, aunque ahí empiece otra copia.
    fn may_touch(&self, root: &Path) -> bool {
        let is_near = |folder: &Path| folder.starts_with(root) || root.starts_with(folder);
        let folder = self.record.folder.as_deref();
        self.checkout.as_deref() == Some(root) || folder.is_some_and(is_near)
    }
}

/// Si se pueden abrir los archivos de esa copia de trabajo.
fn usage(sessions: &[Session], root: &Path) -> Usage {
    // Primero lo barato: esto se pregunta con cada cosa que pasa.
    let busy = sessions.iter().filter(|one| one.usage() != Usage::Free);
    let here = busy.filter(|one| one.may_touch(root));
    here.map(Session::usage).max().unwrap_or(Usage::Free)
}

/// Lo que se ve, lo que se guarda y lo que toca mirar.
impl Registry {
    pub(crate) fn photo(&self) -> Sessions {
        Sessions {
            access: self.access,
            list: self.sessions.iter().map(|one| self.info(one)).collect(),
            waiting: self.waiting.clone(),
            leftovers: self.leftovers(),
            restore_skipped: self.restore_skipped,
            problem: self.problem.clone(),
        }
    }

    fn info(&self, session: &Session) -> SessionInfo {
        let record = &session.record;
        let agent = session.agent.as_ref().map(|agent| agent.descriptor());
        let checkout = session.checkout.as_ref();
        let checkout = checkout.and_then(|root| self.checkouts.get(root));
        let unknown = || GitInfo {
            problem: session.question.problem.clone(),
            ..GitInfo::default()
        };
        SessionInfo {
            id: record.id,
            name: record.name.clone(),
            agent: record.agent.clone(),
            agent_name: agent.map_or_else(|| record.agent.to_string(), |agent| agent.name.clone()),
            project: session.project.clone(),
            folder: record.folder.clone(),
            own_folder: record.worktree.is_some(),
            phase: session.phase.clone(),
            since: session.since,
            is_working: session
                .run
                .as_ref()
                .is_some_and(|run| run.tracker.is_anything_working()),
            archived: record.archived,
            terminal: session.run.as_ref().map(|run| run.terminal),
            opening: session.opening,
            version: session.version,
            git: checkout.map_or_else(unknown, |checkout| checkout.git.clone()),
            can: self.can(session),
        }
    }

    fn can(&self, session: &Session) -> Can {
        let nothing = Can::default();
        if self.access != Access::Own || self.is_closing || session.is_busy {
            return nothing;
        }
        if session.job.is_some() {
            return Can {
                stop: true,
                ..nothing
            };
        }
        match session.phase {
            Phase::Stopped(Stopped::Interrupted) => Can {
                remove: true,
                ..nothing
            },
            _ if session.is_alive() => Can {
                stop: true,
                archive: true,
                ..nothing
            },
            _ => Can {
                resume: session.agent.is_some(),
                archive: !session.record.archived,
                remove: true,
                ..nothing
            },
        }
    }

    fn leftovers(&self) -> Vec<Leftover> {
        let mut leftovers: Vec<Leftover> = Vec::new();
        for Listing { place, found } in &self.places {
            // La de una que se está creando existe antes de que se sepa que es suya.
            let is_creating = self.sessions.iter().any(|session| {
                let is_here = session.record.repository.as_ref() == Some(&place.repository);
                is_here && session.phase == Phase::Creating && session.record.folder.is_none()
            });
            if is_creating {
                continue;
            }
            for Listed { id, head, state } in found {
                let is_loose = matches!(state, State::Unfinished | State::Broken | State::Ready);
                let is_owned = self.folder_owner(&id.path).is_some();
                if is_loose && !is_owned && !leftovers.iter().any(|one| one.id.path == id.path) {
                    leftovers.push(Leftover {
                        id: id.clone(),
                        branch: head.branch.clone(),
                        state: *state,
                    });
                }
            }
        }
        leftovers
    }

    /// Una sesión que trabaja en esa carpeta.
    fn folder_owner(&self, folder: &Path) -> Option<usize> {
        let mut sessions = self.sessions.iter();
        sessions.position(|session| session.record.folder.as_deref() == Some(folder))
    }

    /// Lo que hay que guardar, o `None` si no es cosa de esta app.
    pub(crate) fn saved(&self) -> Option<Saved> {
        let kept = self.sessions.iter().filter(|session| session.is_kept);
        (self.access == Access::Own).then(|| Saved {
            version: Version::default(),
            restore_attempts: self.restore_attempts,
            worktrees: self.places.iter().map(|one| one.place.clone()).collect(),
            sessions: kept.map(|session| session.record.clone()).collect(),
        })
    }

    /// Las carpetas que toca mirar y que no está mirando nadie. Desde aquí, las mira quien llama.
    ///
    /// Los cambios sin guardar se miran cuando deja de haber algo trabajando, y para eso se
    /// llama con cada cosa que pasa.
    pub(crate) fn take_looks(&mut self) -> Vec<PathBuf> {
        let sessions = &self.sessions;
        let is_in = |session: &Session, root: &Path| session.checkout.as_deref() == Some(root);
        self.checkouts
            .retain(|root, _| sessions.iter().any(|session| is_in(session, root)));
        if self.access != Access::Own || self.is_closing {
            return Vec::new();
        }
        let mut looks = Vec::new();
        for (root, checkout) in &mut self.checkouts {
            let usage = usage(sessions, root);
            let is_free = usage == Usage::Free;
            if is_free && !checkout.was_free {
                checkout.changes_wanted = true;
            }
            checkout.was_free = is_free;
            let is_wanted =
                !checkout.has_status && !checkout.is_gone || checkout.may_look_inside(usage);
            let mut here = sessions.iter().filter(|session| is_in(session, root));
            let is_shown = here.any(|session| !session.record.archived);
            if is_wanted && is_shown && !checkout.is_looking {
                checkout.is_looking = true;
                looks.push(root.clone());
            }
        }
        looks
    }

    /// Las carpetas de las que hay que averiguar de qué copia de trabajo son, cada una con su
    /// sesión. Desde aquí lo averigua quien llama, y lo que sea va a [`answer`](Self::answer).
    pub(crate) fn take_questions(&mut self) -> Vec<(SessionId, PathBuf)> {
        if self.access != Access::Own || self.is_closing {
            return Vec::new();
        }
        let mut questions = Vec::new();
        for session in &mut self.sessions {
            let question = &mut session.question;
            // De la que se está lanzando ya lo pregunta quien la lanza.
            let is_due = question.is_wanted && !question.is_asked && session.job.is_none();
            if is_due && let Some(folder) = &session.record.folder {
                question.is_wanted = false;
                question.is_asked = true;
                questions.push((session.record.id, folder.clone()));
            }
        }
        questions
    }

    /// Los sitios con worktrees, si hay que volver a ver cuáles hay.
    pub(crate) fn take_list(&mut self) -> Vec<Place> {
        let is_wanted = mem::take(&mut self.list_wanted);
        let is_ours = self.access == Access::Own && !self.is_closing;
        let places = self.places.iter().filter(|_| is_wanted && is_ours);
        places.map(|one| one.place.clone()).collect()
    }
}

/// De quién son las sesiones, y lo que pasa al abrir la app y al cerrarla.
impl Registry {
    /// Las tiene otra app, y estas son las que tenía la última vez que se miró.
    pub(crate) fn show(&mut self, saved: Saved, agents: &Agents) {
        self.load(saved, agents);
        self.access = Access::OtherApp;
    }

    /// Son de esta.
    pub(crate) fn own(&mut self, saved: Saved, agents: &Agents) {
        self.load(saved, agents);
        self.access = Access::Own;
        self.list_wanted = true;
        for session in &mut self.sessions {
            let record = &session.record;
            let is_unknown = session.checkout.is_none() && record.repository.is_some();
            session.question.is_wanted = is_unknown && !record.archived;
        }
    }

    fn load(&mut self, saved: Saved, agents: &Agents) {
        self.restore_attempts = saved.restore_attempts;
        let places = saved.worktrees.into_iter().map(|place| Listing {
            place,
            found: Vec::new(),
        });
        self.places = places.collect();
        let sessions = saved.sessions.into_iter().map(|record| {
            let stopped = match record.folder {
                Some(_) => Stopped::Closed,
                None => Stopped::Interrupted,
            };
            Session::new(record, agents, Phase::Stopped(stopped))
        });
        self.sessions = sessions.collect();
        self.sessions.sort_by_key(|session| session.record.id);
        self.checkouts.clear();
        // La carpeta de un worktree es su raíz. La de una del usuario hay que preguntarla.
        let trees = self.sessions.iter().filter_map(|session| {
            let folder = session.record.folder.clone()?;
            let tree = session.record.worktree.as_ref();
            tree.map(|_| (session.record.id, folder))
        });
        for (id, folder) in trees.collect::<Vec<_>>() {
            self.set_checkout(id, folder);
        }
    }

    pub(crate) fn access(&self) -> Access {
        self.access
    }

    pub(crate) fn is_closing(&self) -> bool {
        self.is_closing
    }

    pub(crate) fn set_problem(&mut self, problem: Option<StoreError>) {
        self.problem = problem;
    }

    /// Pone en cola, por orden, las que estaban en marcha, y las da. Ninguna si las últimas
    /// veces la app murió nada más hacerlo: entonces las reanuda el usuario una a una, y la que
    /// la tumbe se nota.
    pub(crate) fn begin_restore(&mut self, now: SystemTime) -> Vec<SessionId> {
        let sessions = self.sessions.iter().filter(|session| {
            session.record.launch.running && !session.record.archived && self.can(session).resume
        });
        let ids: Vec<_> = sessions.map(|session| session.record.id).collect();
        if ids.is_empty() {
            return ids;
        }
        if self.restore_attempts >= MAX_RESTORES {
            self.restore_attempts = 0;
            self.restore_skipped = true;
            for session in &mut self.sessions {
                session.record.launch.running = false;
            }
            return Vec::new();
        }
        self.restore_attempts += 1;
        for &id in &ids {
            if let Some(at) = self.at(id) {
                self.begin_job(at, true, now);
            }
        }
        ids
    }

    /// Le toca a una de la cola. `None` si el usuario la ha parado mientras tanto.
    pub(crate) fn begin_queued(&mut self, id: SessionId) -> Option<Arc<Cut>> {
        let at = self.at(id)?;
        let job = self.sessions[at].job.as_mut()?;
        mem::take(&mut job.is_queued).then(|| Arc::clone(&job.cut))
    }

    /// La app ha durado después de reanudarlas, o se ha cerrado bien.
    pub(crate) fn has_survived(&mut self) {
        self.restore_attempts = 0;
    }

    /// Se cierra la app: desde aquí no se empieza nada, y se corta lo que haya a medias.
    pub(crate) fn begin_closing(&mut self) {
        self.is_closing = true;
        for job in self.sessions.iter().filter_map(|one| one.job.as_ref()) {
            job.cut.now(Why::Closing);
        }
    }

    /// Las que tienen un terminal que hay que cerrar y no está cerrando nadie. Desde aquí, las
    /// cierra quien llama.
    pub(crate) fn take_open(&mut self) -> Vec<SessionId> {
        let open = self.sessions.iter_mut().filter(|session| {
            let is_free = session.job.is_none() && !session.is_busy;
            session.run.is_some() && is_free
        });
        let open = open.map(|session| {
            session.is_busy = true;
            session.record.id
        });
        open.collect()
    }

    /// Si no queda ninguna con algo a medias.
    pub(crate) fn is_quiet(&self) -> bool {
        let mut sessions = self.sessions.iter();
        !sessions.any(|session| session.job.is_some() || session.is_busy)
    }
}

/// Lo que se pide. Cada uno comprueba si se puede, y lo deja empezado.
impl Registry {
    fn at(&self, id: SessionId) -> Option<usize> {
        let found = self
            .sessions
            .binary_search_by_key(&id, |session| session.record.id);
        found.ok()
    }

    /// Comprueba que esta app puede hacer algo con las sesiones.
    pub(crate) fn check_own(&self) -> Result<()> {
        match self.access {
            _ if self.is_closing => Err(Error::Closing),
            Access::Own => Ok(()),
            Access::OtherApp => Err(Error::OtherApp),
            Access::Loading => Err(match &self.problem {
                Some(problem) => Error::Store(problem.clone()),
                None => Error::NotReady,
            }),
        }
    }

    fn check(&self, id: SessionId, is_wanted: impl Fn(Can) -> bool) -> Result<usize> {
        self.check_own()?;
        let at = self.at(id).ok_or(Error::NoSession(id))?;
        let session = &self.sessions[at];
        if is_wanted(self.can(session)) {
            return Ok(at);
        }
        Err(match session.phase {
            Phase::Stopped(Stopped::Interrupted) => Error::Interrupted,
            _ => Error::Busy,
        })
    }

    pub(crate) fn begin_create(
        &mut self,
        new: &NewSession,
        agents: &Agents,
        now: SystemTime,
    ) -> Result<Arc<Cut>> {
        self.check_own()?;
        if self.at(new.id).is_some() {
            return Err(Error::Taken(new.id));
        }
        if find_agent(agents, &new.agent).is_none() {
            return Err(Error::UnknownAgent(new.agent.clone()));
        }
        check_path(&new.folder)?;
        let record = Record {
            id: new.id,
            agent: new.agent.clone(),
            name: name(&new.name, &new.folder),
            folder: (!new.worktree).then(|| new.folder.clone()),
            repository: None,
            worktree: None,
            launch: Launched::never(),
            archived: false,
        };
        let mut session = Session::new(record, agents, Phase::Stopped(Stopped::Closed));
        session.project = new.folder.clone();
        session.is_kept = false;
        let place = self
            .sessions
            .partition_point(|session| session.record.id < new.id);
        self.sessions.insert(place, session);
        let cut = self.begin_job(place, false, now);
        if new.worktree {
            self.set_phase(place, Phase::Creating, Some(now));
        }
        Ok(cut)
    }

    /// Desde aquí se guarda: ya se sabe que se puede crear, y todavía no se ha hecho nada.
    pub(crate) fn keep(&mut self, id: SessionId, tree: Option<Tree>) {
        if let Some(at) = self.at(id) {
            let session = &mut self.sessions[at];
            session.is_kept = true;
            session.record.worktree = tree;
        }
    }

    /// Es de ese repositorio, por su carpeta principal.
    pub(crate) fn set_project(&mut self, id: SessionId, main: &Path) {
        // Si no se puede guardar, se queda por su carpeta.
        if let Some(at) = self.at(id).filter(|_| check_path(main).is_ok()) {
            let session = &mut self.sessions[at];
            session.project = main.to_owned();
            session.record.repository = Some(main.to_owned());
        }
    }

    /// Lo que ha dicho git de su carpeta. Si no se ha podido saber **no se supone nada**: queda
    /// lo que se supiera, y se vuelve a preguntar.
    pub(crate) fn answer(&mut self, id: SessionId, found: Result<Option<Repository>>) {
        let Some(at) = self.at(id) else { return };
        let question = &mut self.sessions[at].question;
        question.is_asked = false;
        match found {
            Ok(None) => question.problem = None,
            Ok(Some(found)) => {
                question.problem = None;
                question.is_wanted = false;
                self.set_project(id, &found.main);
                self.set_checkout(id, found.root);
            }
            Err(error) => question.problem = Some(error.to_string()),
        }
    }

    pub(crate) fn name(&self, id: SessionId) -> String {
        let session = self.at(id).map(|at| &self.sessions[at]);
        session.map_or_else(String::new, |session| session.record.name.clone())
    }

    /// Si está apuntada y ya tiene dónde trabajar.
    pub(crate) fn has_folder(&self, id: SessionId) -> bool {
        let session = self.at(id).map(|at| &self.sessions[at]);
        session.is_some_and(|session| session.is_kept && session.record.folder.is_some())
    }

    /// En ese sitio se va a hacer un worktree.
    pub(crate) fn add_place(&mut self, place: Place) {
        if !self.places.iter().any(|one| one.place == place) {
            let found = Vec::new();
            self.places.push(Listing { place, found });
        }
    }

    /// Las raíces en las que se han hecho worktrees, también las que ya no están en los ajustes.
    pub(crate) fn roots(&self) -> impl Iterator<Item = &PathBuf> {
        self.places.iter().map(|one| &one.place.root)
    }

    /// La carpeta que eligió el usuario, ya escrita como se va a guardar.
    pub(crate) fn set_folder(&mut self, id: SessionId, folder: PathBuf) {
        if let Some(at) = self.at(id) {
            let session = &mut self.sessions[at];
            session.project = folder.clone();
            session.record.folder = Some(folder);
        }
    }

    /// Ya está su worktree.
    pub(crate) fn set_tree(&mut self, id: SessionId, folder: PathBuf, branch: String) {
        let Some(at) = self.at(id) else { return };
        let record = &mut self.sessions[at].record;
        record.folder = Some(folder.clone());
        if let Some(tree) = &mut record.worktree {
            tree.branch = Some(branch);
        }
        // Si la raíz de los ajustes lleva por un enlace, la de verdad es otra, y es con la que
        // empieza la carpeta: hace falta para encontrarla después.
        let repository = record.repository.clone();
        if let Some((repository, root)) = repository.zip(tree_root(&folder)) {
            let root = root.to_owned();
            self.add_place(Place { repository, root });
        }
        self.set_checkout(id, folder);
        // Ya no se está creando: se va a lanzar.
        self.set_phase(at, Phase::Starting, None);
    }

    /// Se sabe de qué copia de trabajo es su carpeta.
    pub(crate) fn set_checkout(&mut self, id: SessionId, root: PathBuf) {
        let Some(at) = self.at(id) else { return };
        let session = &mut self.sessions[at];
        // Hasta mirarla, la rama de la última vez.
        let tree = session.record.worktree.as_ref();
        let branch = tree.and_then(|tree| tree.branch.clone());
        self.checkouts
            .entry(root.clone())
            .or_insert_with(|| Checkout {
                git: GitInfo {
                    branch,
                    ..GitInfo::default()
                },
                ..Checkout::default()
            });
        session.checkout = Some(root);
    }

    pub(crate) fn begin_resume(&mut self, id: SessionId, now: SystemTime) -> Result<Arc<Cut>> {
        self.check_own()?;
        let session = self.at(id).map(|at| &self.sessions[at]);
        if let Some(session) = session.filter(|session| session.agent.is_none()) {
            return Err(Error::UnknownAgent(session.record.agent.clone()));
        }
        let at = self.check(id, |can| can.resume)?;
        let session = &mut self.sessions[at];
        session.record.archived = false;
        Ok(self.begin_job(at, false, now))
    }

    fn begin_job(&mut self, at: usize, is_queued: bool, now: SystemTime) -> Arc<Cut> {
        let cut = Arc::new(Cut::default());
        let session = &mut self.sessions[at];
        session.job = Some(Job {
            cut: Arc::clone(&cut),
            is_queued,
            before: session.phase.clone(),
            launch_before: None,
            is_born: false,
        });
        self.set_phase(at, Phase::Starting, Some(now));
        cut
    }

    /// Ha acabado sin agente, y por qué. Lo que se ha parado o cortado vuelve a estar como
    /// estaba. Pero si es que la app se cierra, consta como en marcha: el usuario quería
    /// lanzarlo, y es lo que se hace la próxima vez.
    pub(crate) fn fail_job(&mut self, id: SessionId, why: &Error, now: SystemTime) {
        if let Some(at) = self.at(id) {
            self.end_job(at, why, now);
        }
    }

    fn end_job(&mut self, at: usize, why: &Error, now: SystemTime) {
        let session = &mut self.sessions[at];
        let Some(job) = session.job.take() else {
            return;
        };
        let phase = match why {
            Error::Closing => {
                session.record.launch.running = true;
                job.before
            }
            Error::Cancelled => {
                session.record.launch.running = false;
                job.before
            }
            why => Phase::Stopped(Stopped::Failed(why.clone())),
        };
        self.set_phase(at, phase, Some(now));
    }

    /// Da si hay que cerrar su agente. Lo que se esté creando o lanzando se corta aquí, y una
    /// que no está en marcha ya está parada.
    pub(crate) fn begin_stop(&mut self, id: SessionId, now: SystemTime) -> Result<bool> {
        self.check_own()?;
        let at = self.at(id).ok_or(Error::NoSession(id))?;
        let session = &mut self.sessions[at];
        if let Some(job) = &session.job {
            if job.is_queued {
                self.end_job(at, &Error::Cancelled, now);
            } else {
                job.cut.now(Why::Stopped);
            }
            return Ok(false);
        }
        if session.is_busy {
            return Err(Error::Busy);
        }
        let is_alive = session.is_alive();
        if is_alive {
            session.record.launch.running = false;
        }
        session.is_busy = is_alive;
        Ok(is_alive)
    }

    /// Da si hay algo que cerrar. Una que ya está archivada ya está.
    pub(crate) fn begin_archive(&mut self, id: SessionId) -> Result<bool> {
        self.check_own()?;
        let session = self.at(id).map(|at| &self.sessions[at]);
        if session.is_some_and(|one| one.record.archived && one.job.is_none() && !one.is_busy) {
            return Ok(false);
        }
        let at = self.check(id, |can| can.archive)?;
        let session = &mut self.sessions[at];
        session.record.archived = true;
        session.record.launch.running = false;
        session.is_busy = session.run.is_some();
        Ok(session.is_busy)
    }

    /// Da su worktree, si tiene.
    pub(crate) fn begin_remove(&mut self, id: SessionId) -> Result<Option<WorktreeId>> {
        let at = self.check(id, |can| can.remove)?;
        let session = &mut self.sessions[at];
        session.is_busy = true;
        let record = &session.record;
        let tree = record.worktree.as_ref().and(record.folder.clone());
        Ok(tree
            .zip(record.repository.clone())
            .map(|(path, repo)| WorktreeId { repo, path }))
    }

    /// Ha acabado de pararse, de archivarse o de intentar quitarse.
    pub(crate) fn end_busy(&mut self, id: SessionId) {
        if let Some(at) = self.at(id) {
            self.sessions[at].is_busy = false;
        }
    }

    /// Deja de haber sesión.
    pub(crate) fn forget(&mut self, id: SessionId) {
        if let Some(at) = self.at(id) {
            // No está entre las que esperan: su agente ha acabado, o no ha llegado a nacer.
            self.sessions.remove(at);
        }
        self.list_wanted = true;
    }

    /// Se ha intentado quitar esa carpeta, y si ya no está. Hay que volver a ver cuáles hay, y
    /// hasta entonces que no parezca que se ha quedado suelta.
    pub(crate) fn tried_to_remove(&mut self, folder: &Path, is_gone: bool) {
        if let Some(checkout) = self.checkouts.get_mut(folder) {
            checkout.is_gone = is_gone;
        }
        for place in &mut self.places {
            place.found.retain(|one| !is_gone || one.id.path != folder);
        }
        self.removals += u64::from(is_gone);
        self.list_wanted = true;
    }

    /// Cuántas carpetas se han quitado, para saber si una lista es de antes de la última.
    pub(crate) fn removals(&self) -> u64 {
        self.removals
    }

    pub(crate) fn has_leftover(&self, id: &WorktreeId) -> bool {
        self.leftovers().iter().any(|leftover| leftover.id == *id)
    }

    /// Si en esa carpeta, o dentro, queda algo vivo de alguna sesión. Casi siempre lo dice
    /// también su [`InUse`], pero no hay si git no contestaba cuando se lanzó.
    pub(crate) fn is_used(&self, folder: &Path) -> bool {
        let is_inside = |own: &PathBuf| own.starts_with(folder);
        self.sessions.iter().any(|session| {
            let is_alive = session.run.as_ref().is_some_and(Run::has_programs);
            is_alive && session.record.folder.as_ref().is_some_and(is_inside)
        })
    }

    /// El usuario tiene estas a la vista, y ninguna más.
    pub(crate) fn set_watched(&mut self, watched: &[SessionId]) {
        self.watched = watched.to_vec();
        for at in 0..self.sessions.len() {
            let session = &mut self.sessions[at];
            let is_watched = watched.contains(&session.record.id);
            if let Some(run) = &mut session.run {
                run.tracker.set_watched(is_watched);
                self.follow_tracker(at, None);
            }
        }
    }

    pub(crate) fn mark_seen(&mut self, id: SessionId) {
        let Some(at) = self.at(id) else { return };
        if let Some(run) = &mut self.sessions[at].run {
            run.tracker.mark_seen();
            self.follow_tracker(at, None);
        }
    }

    /// Las carpetas de los repositorios que se conocen.
    pub(crate) fn projects(&self) -> Vec<PathBuf> {
        let projects = self.sessions.iter().map(|session| session.project.clone());
        let places = self.places.iter().map(|one| one.place.repository.clone());
        projects.chain(places).collect()
    }
}

/// Lanzar un agente y seguirlo.
impl Registry {
    pub(crate) fn to_launch(&self, id: SessionId) -> Option<ToLaunch> {
        let session = &self.sessions[self.at(id)?];
        let record = &session.record;
        let is_shared = self.sessions.iter().any(|other| {
            let is_same =
                other.record.folder == record.folder && other.record.agent == record.agent;
            is_same && other.record.id != id
        });
        Some(ToLaunch {
            agent: session.agent.clone()?,
            folder: record.folder.clone()?,
            is_own_folder: record.worktree.is_some() && !is_shared && !session.is_by_id_next,
            before: record.launch.clone(),
        })
    }

    /// Se va a lanzar así. Lo del lanzamiento anterior se guarda hasta que haya otro agente.
    pub(crate) fn begin_launch(&mut self, id: SessionId, launch: Launched) {
        let Some(at) = self.at(id) else { return };
        let session = &mut self.sessions[at];
        let mut before = mem::replace(&mut session.record.launch, launch);
        // Si el de antes acabó solo ya no hay que esperar a ver si la app también se cierra: el
        // usuario está delante, y no estaba en marcha.
        before.running &= session.ended_alone.take().is_none();
        if let Some(job) = &mut session.job {
            job.launch_before = Some(before);
        }
    }

    /// El agente no ha nacido, o lo han parado al nacer: vuelve a valer lo de la vez anterior, y
    /// con ello su conversación. Si al que han parado le ha dado tiempo a trabajar, vale la suya.
    pub(crate) fn undo_launch(&mut self, id: SessionId) {
        let Some(at) = self.at(id) else { return };
        let session = &mut self.sessions[at];
        let Some(job) = &mut session.job else { return };
        let has_worked = job.is_born && session.record.launch.worked == Some(true);
        if let Some(before) = job.launch_before.take()
            && !has_worked
        {
            session.record.launch = before;
        }
    }

    /// Ya hay agente. Da si, mientras nacía, el usuario ha pedido pararlo.
    pub(crate) fn started(
        &mut self,
        id: SessionId,
        mut run: Run,
        (opening, version): (Opening, VersionCheck),
        now: SystemTime,
    ) -> bool {
        let Some(at) = self.at(id) else { return true };
        let session = &mut self.sessions[at];
        run.tracker.set_watched(self.watched.contains(&id));
        session.record.launch.worked = run.worked();
        session.opening = Some(opening);
        session.version = Some(version);
        let state = run.tracker.state();
        session.run = Some(run);
        let mut job = session.job.take();
        let is_stopped = |job: &mut Job| job.cut.why() == Some(Why::Stopped);
        // Mientras se deshace, sigue siendo la misma creación o el mismo lanzamiento.
        session.job = job.take_if(is_stopped);
        let is_stopped = session.job.is_some();
        if let Some(job) = &mut session.job {
            job.is_born = true;
        }
        self.set_phase(at, Phase::Agent(state), Some(now));
        is_stopped
    }

    /// El agente de una, si es el de ese terminal: puede que ya haya otro.
    fn run(&mut self, id: SessionId, terminal: TerminalId) -> Option<(usize, &mut Session)> {
        let at = self.at(id)?;
        let session = &mut self.sessions[at];
        let is_it = |run: &Run| run.terminal == terminal;
        let is_run = session.run.as_ref().is_some_and(is_it);
        is_run.then_some((at, session))
    }

    /// El agente ha contado algo. Se mira uno a uno: si entre dos esperas hubo un «trabajando»,
    /// la segunda es otra, aunque los tres lleguen juntos.
    pub(crate) fn report(
        &mut self,
        (id, terminal): (SessionId, TerminalId),
        status: &ProgramStatus,
        now: SystemTime,
    ) {
        if let Some((at, session)) = self.run(id, terminal) {
            if let Some(run) = &mut session.run {
                run.tracker.report(status);
                let worked = run.worked();
                session.launch_of_run().worked = worked;
            }
            self.follow_tracker(at, Some(now));
        }
    }

    /// El programa ha acabado, o ya no queda nada en el terminal.
    pub(crate) fn saw_end(
        &mut self,
        (id, terminal): (SessionId, TerminalId),
        has_exited: bool,
        output_ended: bool,
    ) {
        let session = self.run(id, terminal).map(|(_, session)| session);
        if let Some(run) = session.and_then(|session| session.run.as_mut()) {
            run.has_exited |= has_exited;
            run.output_ended |= output_ended;
            if !run.has_programs() {
                run.in_use = None;
            }
        }
    }

    /// Su agente ha acabado, y ya ha contado todo lo que tenía que contar.
    ///
    /// Si nadie se lo ha pedido, deja de constar en marcha en el acto solo si duró poco
    /// (`is_short`), para que no se reanude sin fin uno que muere al nacer. Si no, da `true`, y
    /// hay que llamar un rato después a [`ended_long_ago`](Self::ended_long_ago): al apagar el
    /// equipo, el sistema puede matar a los agentes antes que a la app, y estaban en marcha.
    pub(crate) fn ended(
        &mut self,
        (id, terminal): (SessionId, TerminalId),
        exit: ProcessExit,
        is_short: bool,
        now: SystemTime,
    ) -> bool {
        let is_closing = self.is_closing;
        let Some((at, session)) = self.run(id, terminal) else {
            return false;
        };
        let Some(run) = &mut session.run else {
            return false;
        };
        let has_worked = run.tracker.has_worked() == Some(true);
        run.tracker.process_ended(exit);
        let (worked, has_other_way) = (run.worked(), run.has_other_way);
        // Si ya se está lanzando otro, el usuario está delante, y lo que se apunte es del de antes.
        let is_replaced = session.is_replaced();
        // Al que paran mientras nace lo cierra la app.
        let is_stopped = session.job.as_ref().is_some_and(|job| job.is_born);
        let launch = session.launch_of_run();
        let is_alone = launch.running && !is_closing && !is_stopped;
        launch.worked = worked;
        launch.running &= is_closing || !(is_short || is_replaced);
        if is_replaced {
            return false;
        }
        // Al que se mata también acaba mal, y no es que no encontrara la conversación.
        let has_failed = is_alone && exit != ProcessExit::Code(0) && !has_worked;
        session.is_by_id_next = has_other_way && has_failed;
        let is_later = is_alone && !is_short;
        session.ended_alone = is_later.then_some(terminal);
        self.follow_tracker(at, Some(now));
        is_later
    }

    /// Ha pasado un rato desde que acabó solo, y la app sigue.
    pub(crate) fn ended_long_ago(&mut self, id: SessionId, terminal: TerminalId) {
        let Some(at) = self.at(id).filter(|_| !self.is_closing) else {
            return;
        };
        let session = &mut self.sessions[at];
        if session.ended_alone == Some(terminal) {
            session.ended_alone = None;
            session.record.launch.running = false;
        }
    }

    /// El terminal ha dejado de funcionar.
    pub(crate) fn terminal_failed(
        &mut self,
        (id, terminal): (SessionId, TerminalId),
        why: String,
        now: SystemTime,
    ) {
        let Some((at, session)) = self.run(id, terminal) else {
            return;
        };
        let failed = Phase::Stopped(Stopped::Failed(Error::Terminal(why)));
        match &mut session.job {
            // Es el de antes, y la sesión ya está con el siguiente.
            Some(job) if !job.is_born => job.before = failed,
            _ => self.set_phase(at, failed, Some(now)),
        }
    }

    /// Ya no hay terminal, ni nada de lo que se lanzó en él.
    pub(crate) fn terminal_gone(&mut self, id: SessionId, terminal: TerminalId) {
        if let Some((_, session)) = self.run(id, terminal) {
            session.run = None;
        }
    }

    /// El agente de una sesión, mientras tenga terminal.
    fn run_of(&self, id: SessionId) -> Option<&Run> {
        self.sessions[self.at(id)?].run.as_ref()
    }

    pub(crate) fn has_exited(&self, id: SessionId, terminal: TerminalId) -> bool {
        let run = self.run_of(id);
        run.is_none_or(|run| run.terminal != terminal || run.has_exited)
    }

    pub(crate) fn has_terminal(&self, id: SessionId, terminal: TerminalId) -> bool {
        self.run_of(id).is_some_and(|run| run.terminal == terminal)
    }

    /// Su terminal, si está abierto, y cómo se cierra.
    pub(crate) fn to_close(&self, id: SessionId) -> Option<ToClose> {
        let run = self.run_of(id)?;
        Some(ToClose {
            terminal: run.terminal,
            exit: (!run.has_exited).then(|| run.exit.clone()),
        })
    }

    /// Si en su terminal queda algo vivo.
    pub(crate) fn has_programs(&self, id: SessionId) -> bool {
        self.run_of(id).is_some_and(Run::has_programs)
    }

    /// Pone la fase que diga su `StatusTracker`. `now` es `None` si lo único que ha pasado es que
    /// el usuario la ha visto: eso no cambia desde cuándo está así.
    fn follow_tracker(&mut self, at: usize, now: Option<SystemTime>) {
        let session = &self.sessions[at];
        if let (Phase::Agent(_), Some(run)) = (&session.phase, &session.run) {
            let state = run.tracker.state();
            self.set_phase(at, Phase::Agent(state), now);
        }
    }

    /// El único sitio en el que cambia la fase: la hora, la cola de las que esperan y mirar la
    /// rama van con ella.
    fn set_phase(&mut self, at: usize, phase: Phase, now: Option<SystemTime>) {
        let session = &mut self.sessions[at];
        if session.phase == phase {
            return;
        }
        let is_waiting = matches!(phase, Phase::Agent(SessionState::NeedsAnswer { .. }));
        session.phase = phase;
        session.since = now.or(session.since);
        session.question.is_wanted |= session.question.problem.is_some();
        let checkout = session.checkout.as_ref();
        if let Some(checkout) = checkout.and_then(|root| self.checkouts.get_mut(root)) {
            checkout.has_status = false;
        }
        let id = session.record.id;
        let place = self.waiting.iter().position(|&waiting| waiting == id);
        match place {
            None if is_waiting => self.waiting.push(id),
            // Una que cambia de motivo no pierde el sitio.
            Some(place) if !is_waiting => drop(self.waiting.remove(place)),
            _ => {}
        }
    }
}

/// Lo que se mira con git.
impl Registry {
    /// El usuario quiere ver cómo está.
    pub(crate) fn refresh(&mut self, id: SessionId) {
        let Some(at) = self.at(id) else { return };
        let session = &mut self.sessions[at];
        let checkout = session.checkout.as_ref();
        if let Some(checkout) = checkout.and_then(|root| self.checkouts.get_mut(root)) {
            checkout.has_status = false;
            checkout.is_by_hand = true;
        } else {
            session.question.is_wanted = true;
        }
    }

    pub(crate) fn turn(&self, root: &Path) -> Arc<tokio::sync::Mutex<()>> {
        let checkout = self.checkouts.get(root);
        checkout.map_or_else(Arc::default, |checkout| Arc::clone(&checkout.turn))
    }

    /// Si toca mirar la rama, con qué se compara: la rama de la que salió o, en una carpeta del
    /// usuario, `None`, que es la rama a la que siga.
    pub(crate) fn begin_status(&mut self, root: &Path) -> Option<Option<String>> {
        let checkout = self.checkouts.get_mut(root)?;
        if checkout.is_gone || mem::replace(&mut checkout.has_status, true) {
            return None;
        }
        let here = self
            .sessions
            .iter()
            .filter(|session| session.checkout.as_deref() == Some(root));
        let trees = here.filter_map(|session| session.record.worktree.as_ref());
        Some(trees.filter_map(|tree| tree.base.clone()).next())
    }

    pub(crate) fn saw_status(&mut self, root: &Path, status: Result<WorktreeStatus>) {
        let Some(checkout) = self.checkouts.get_mut(root) else {
            return;
        };
        match status {
            Err(error) => checkout.git.problem = Some(error.to_string()),
            Ok(status) => {
                checkout.git.problem = None;
                checkout.git.distance = status.distance;
                checkout.git.branch.clone_from(&status.head.branch);
                let Some(branch) = status.head.branch else {
                    return;
                };
                for session in &mut self.sessions {
                    if session.checkout.as_deref() == Some(root)
                        && let Some(tree) = &mut session.record.worktree
                    {
                        tree.branch = Some(branch.clone());
                    }
                }
            }
        }
    }

    /// Si se pueden mirar los cambios sin guardar **ahora mismo**. Se pregunta justo antes de
    /// lanzar git, con el turno y el cupo cogidos: mientras los esperaba ha podido empezar algo.
    pub(crate) fn begin_changes(&mut self, root: &Path) -> bool {
        let usage = usage(&self.sessions, root);
        let Some(checkout) = self.checkouts.get_mut(root) else {
            return false;
        };
        let may_look = checkout.may_look_inside(usage);
        if may_look {
            checkout.changes_wanted = false;
            checkout.is_by_hand = false;
        }
        may_look
    }

    pub(crate) fn saw_changes(&mut self, root: &Path, changes: Result<usize>, now: SystemTime) {
        if let Some(checkout) = self.checkouts.get_mut(root) {
            match changes {
                Ok(value) => checkout.git.changes = Some(Seen { value, at: now }),
                Err(error) => checkout.git.problem = Some(error.to_string()),
            }
        }
    }

    pub(crate) fn end_look(&mut self, root: &Path) {
        if let Some(checkout) = self.checkouts.get_mut(root) {
            checkout.is_looking = false;
        }
    }

    /// Los worktrees que hay en un sitio. Si la carpeta de una sesión parada ya no está o le
    /// faltan archivos, se dice sin esperar a que el usuario intente abrirla.
    ///
    /// `removals` son las que se habían quitado al pedir la lista. Si después se ha quitado
    /// otra, puede traerla todavía, y no vale: quitarla ha pedido una lista nueva.
    pub(crate) fn saw_list(&mut self, place: &Place, found: Vec<Listed>, removals: u64) {
        if removals != self.removals {
            return;
        }
        for Listed { id, state, .. } in &found {
            let why = match state {
                State::Missing => Error::NoFolder(id.path.clone()),
                State::Broken => tg_worktree::Error::Broken(id.path.clone()).into(),
                _ => continue,
            };
            let owner = self.folder_owner(&id.path);
            let owner = owner.filter(|&at| {
                let session = &self.sessions[at];
                session.phase == Phase::Stopped(Stopped::Closed) && !session.is_busy
            });
            if let Some(at) = owner {
                self.set_phase(at, Phase::Stopped(Stopped::Failed(why)), None);
            }
        }
        if let Some(listing) = self.places.iter_mut().find(|one| one.place == *place) {
            listing.found = found;
        }
    }
}

impl Checkout {
    /// Si toca mirar los cambios sin guardar, que es abrir los archivos.
    fn may_look_inside(&self, usage: Usage) -> bool {
        let is_time = self.changes_wanted && usage == Usage::Free
            || self.is_by_hand && usage <= Usage::Silent;
        is_time && !self.is_gone
    }
}

/// La raíz en la que está un worktree: su carpeta es `raíz/repositorio/tarea`.
fn tree_root(folder: &Path) -> Option<&Path> {
    folder.ancestors().nth(2)
}

/// De esas raíces, la del worktree que está en `folder`. Si no es de ninguna da la primera, y
/// quien la use dirá que no es suyo.
pub(crate) fn root_of<'a>(roots: &'a [PathBuf], folder: &Path) -> &'a Path {
    let mut known = roots.iter();
    let root = known.find(|root| tree_root(folder) == Some(root.as_path()));
    root.unwrap_or(&roots[0])
}

/// El nombre de una sesión nueva: el que escribió el usuario, en una línea, o el de su carpeta.
fn name(typed: &str, folder: &Path) -> String {
    let clean = |text: &str| {
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        let text: String = text.trim().chars().take(MAX_NAME).collect();
        text.trim_end().to_owned()
    };
    let typed = clean(typed);
    if !typed.is_empty() {
        return typed;
    }
    // La raíz de un disco no tiene nombre.
    let folder = folder.file_name().unwrap_or(folder.as_os_str());
    clean(&folder.to_string_lossy())
}
