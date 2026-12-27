//! Lo que entra y lo que sale: lo que se pide de una sesión, y la foto de cómo están todas.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use tg_agent::{AgentDescriptor, AgentId, DetectError, Installation, Opening, VersionCheck};
use tg_git::{Branch, Distance};
use tg_settings::store::StoreError;
use tg_settings::{MissingFolder, Os, recordings_dir};
use tg_types::{SessionId, SessionState, TerminalId};
use tg_worktree::{Prepared, RemoveMode, State, Warning, WorktreeId};
use tokio::sync::watch;

use crate::{Error, Repository};

/// Una sesión que se quiere crear.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSession {
    /// De [`new_session_id`]. Uno que ya tiene otra es un error.
    pub id: SessionId,
    /// Con qué agente.
    pub agent: AgentId,
    /// Cómo la llama el usuario. En blanco, se llama como su carpeta.
    pub name: String,
    /// La carpeta: donde trabaja o, con `worktree`, una cualquiera del repositorio.
    pub folder: PathBuf,
    /// Si va en su propia carpeta y su propia rama.
    pub worktree: bool,
    /// Con `worktree`, la rama de la que sale, por su nombre entero
    /// ([`tg_git::Branch::full_name`]). `None`: la de `folder`.
    pub from: Option<String>,
}

/// Lo que hay que contarle al usuario de una recién creada.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Created {
    /// Los avisos de su worktree. Cada uno es una frase.
    pub warnings: Vec<Warning>,
    /// Cómo fue la orden de preparación, si había.
    pub prepared: Option<Prepared>,
}

/// Qué conversación se abre al volver a lanzar un agente.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resume {
    /// La que tenía. Si el agente no sabe, empieza otra y lo dice [`SessionInfo::opening`].
    Previous,
    /// Una nueva, en la misma carpeta.
    New,
}

/// Qué se quita con una sesión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Removal {
    /// La sesión y, si su carpeta es un worktree hecho para ella, también la carpeta.
    Folder(RemoveMode),
    /// Solo la sesión. Su worktree se queda como está, y sale en [`Sessions::leftovers`]. Es la
    /// salida cuando la carpeta no se puede quitar, porque el repositorio se ha movido, por
    /// ejemplo.
    KeepFolder,
}

/// Un agente conocido, y si está.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundAgent {
    /// Quién es: su nombre, su versión mínima y si está probado.
    pub agent: AgentDescriptor,
    /// Dónde está y en qué versión, o por qué no se puede usar.
    pub found: Result<Installation, DetectError>,
}

/// Lo que hay en una carpeta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderInfo {
    /// Su repositorio. `None`: no está en ninguno, o no se sabe ([`problem`](Self::problem)), y
    /// no puede tener worktree.
    pub repository: Option<Repository>,
    /// Las ramas de las que puede salir una tarea.
    pub branches: Vec<Branch>,
    /// La orden que se ejecutaría al crear un worktree. **Hay que enseñarla antes.**
    pub prepare: Option<String>,
    /// Por qué no se ha podido mirar con git: no está, o no se fía del repositorio, por ejemplo.
    /// En la carpeta se puede trabajar igual, sin worktree, y hay que decir el motivo.
    pub problem: Option<tg_git::Error>,
}

/// Cómo están todas las sesiones en un momento.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sessions {
    /// Si esta app puede hacer algo con ellas.
    pub access: Access,
    /// Todas, de la más vieja a la más nueva, también las archivadas.
    pub list: Vec<SessionInfo>,
    /// Las que necesitan respuesta, en el orden en que se pusieron a esperar.
    pub waiting: Vec<SessionId>,
    /// Carpetas de worktrees que no son de ninguna sesión, para ofrecer quitarlas.
    pub leftovers: Vec<Leftover>,
    /// Que esta vez no se ha reanudado ninguna sola, porque las dos anteriores la app murió nada
    /// más reanudarlas. **Hay que decirlo.**
    pub restore_skipped: bool,
    /// Lo que pasa con `sessions.json`, si pasa algo. Es una frase.
    pub problem: Option<StoreError>,
}

impl Sessions {
    /// Una, por su número.
    pub fn get(&self, id: SessionId) -> Option<&SessionInfo> {
        self.list.iter().find(|session| session.id == id)
    }

    /// La siguiente que espera, detrás de la que se está viendo; después de la última, la
    /// primera. `None` si no espera ninguna otra.
    pub fn next_waiting(&self, current: Option<SessionId>) -> Option<SessionId> {
        let at = self.waiting.iter().position(|&id| Some(id) == current);
        let after = at.and_then(|at| self.waiting.get(at + 1));
        let next = after.or(self.waiting.first()).copied();
        next.filter(|&id| Some(id) != current)
    }
}

/// Quién tiene las sesiones.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Access {
    /// Todavía no se sabe, o no se puede leer el archivo: se vuelve a intentar solo.
    #[default]
    Loading,
    /// Esta app.
    Own,
    /// Otra que está abierta. Aquí solo se ven, y no se sabe en qué están.
    OtherApp,
}

/// Una sesión, con todo lo que hace falta para pintar su fila.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInfo {
    /// Cuál es.
    pub id: SessionId,
    /// Cómo la llamó el usuario.
    pub name: String,
    /// Su agente.
    pub agent: AgentId,
    /// Cómo se llama su agente, para personas. Uno que ya no se conoce, por su [`AgentId`].
    pub agent_name: String,
    /// Por lo que se agrupan: la carpeta principal de su repositorio o, sin git, la suya.
    pub project: PathBuf,
    /// Dónde trabaja. `None` mientras no exista su worktree. La que eligió el usuario sale sin
    /// enlaces ni otras mayúsculas desde que se sabe que se puede crear.
    pub folder: Option<PathBuf>,
    /// Si la carpeta es un worktree hecho para ella. Entonces quitarla lo borra.
    pub own_folder: bool,
    /// En qué está.
    pub phase: Phase,
    /// Desde cuándo. Que el usuario la vea no lo cambia: una que acabó a las 14:32 está inactiva
    /// desde las 14:32. `None` si no se ha tocado en esta ejecución de la app.
    pub since: Option<SystemTime>,
    /// Si algo suyo está trabajando, aunque la fase diga otra cosa. Con esto se pregunta al
    /// cerrar. La orden de preparación no cuenta aquí: mientras dura, la fase es
    /// [`Phase::Creating`].
    pub is_working: bool,
    /// Si está apartada.
    pub archived: bool,
    /// Su terminal, también con el agente ya acabado, mientras se pueda leer.
    pub terminal: Option<TerminalId>,
    /// Qué conversación abrió la última vez. **[`Opening::NotResumed`] hay que decirlo.**
    pub opening: Option<Opening>,
    /// La versión del agente la última vez: es la causa de muchos «sin estado».
    pub version: Option<VersionCheck>,
    /// Lo último que se sabe de git en su carpeta.
    pub git: GitInfo,
    /// Qué se puede hacer con ella ahora.
    pub can: Can,
}

/// En qué está una sesión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    /// Se está haciendo su worktree, con la orden de preparación.
    Creating,
    /// Se está buscando y lanzando su agente, o espera su turno.
    Starting,
    /// Se ha lanzado, y este es su estado. También si ya ha acabado.
    Agent(SessionState),
    /// No hay agente, y por qué.
    Stopped(Stopped),
}

impl Phase {
    /// El estado con el que se dibuja: creando y lanzando, [`SessionState::Unknown`]; parada,
    /// [`SessionState::Ended`].
    pub fn state(&self) -> SessionState {
        match self {
            Self::Creating | Self::Starting => SessionState::Unknown,
            Self::Agent(state) => *state,
            Self::Stopped(_) => SessionState::Ended { exit_code: None },
        }
    }
}

/// Por qué no hay agente en una sesión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stopped {
    /// Nadie ha pedido lanzarlo.
    Closed,
    /// No se ha podido.
    Failed(Error),
    /// La app murió mientras hacía su carpeta. Solo se puede quitar.
    Interrupted,
}

/// Lo que se sabe de git en una carpeta. Es lo último que se pudo mirar.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GitInfo {
    /// Su rama. `None`: sin git, en un commit suelto o sin mirar.
    pub branch: Option<String>,
    /// Lo que se ha alejado de la rama de la que salió, si hay con qué comparar. Se mira cada
    /// vez que cambia la fase, así que es de entonces.
    pub distance: Option<Distance>,
    /// Cuántos archivos tienen cambios sin guardar, y cuándo se miró. Puede ser de hace rato:
    /// no se mira mientras algo trabaje en la carpeta.
    pub changes: Option<Seen<usize>>,
    /// Por qué no se pudo mirar la última vez. Es una frase.
    pub problem: Option<String>,
}

/// Algo que se vio, y cuándo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seen<T> {
    /// Qué.
    pub value: T,
    /// Cuándo.
    pub at: SystemTime,
}

/// Lo que se puede hacer con una sesión.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Can {
    /// [`resume`](crate::SessionManager::resume), con cualquiera de sus dos valores.
    pub resume: bool,
    /// [`stop`](crate::SessionManager::stop).
    pub stop: bool,
    /// [`archive`](crate::SessionManager::archive).
    pub archive: bool,
    /// [`remove`](crate::SessionManager::remove).
    pub remove: bool,
}

/// Una carpeta de worktree sin sesión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leftover {
    /// Cuál es: lo que pide [`remove_leftover`](crate::SessionManager::remove_leftover).
    pub id: WorktreeId,
    /// Su rama.
    pub branch: Option<String>,
    /// [`State::Unfinished`], [`State::Broken`] o [`State::Ready`].
    pub state: State,
}

/// Cómo están las sesiones, ahora y cada vez que cambie algo que se vea. No se acumula nada:
/// quien lee tarde ve lo último.
#[derive(Debug, Clone)]
pub struct Watch(pub(crate) watch::Receiver<Arc<Sessions>>);

impl Watch {
    /// Cómo están. Lo que se da por visto es esto: [`changed`](Self::changed) espera a algo
    /// posterior.
    pub fn now(&mut self) -> Arc<Sessions> {
        Arc::clone(&self.0.borrow_and_update())
    }

    /// Espera a que cambie algo desde la última vez que se miró, y da cómo están. `None` si ya
    /// no hay gestor. Se puede dejar de esperar sin perder nada.
    pub async fn changed(&mut self) -> Option<Arc<Sessions>> {
        self.0.changed().await.ok()?;
        Some(self.now())
    }
}

/// Un número para una sesión nueva: los milisegundos desde 1970, o uno más que el último que dio.
///
/// No sale de un contador guardado: si se perdiera el archivo volvería a empezar, y el panel de
/// una disposición antigua enseñaría la sesión de otro.
pub fn new_session_id(now: SystemTime) -> SessionId {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = now.duration_since(SystemTime::UNIX_EPOCH);
    let now = u64::try_from(now.unwrap_or_default().as_millis()).unwrap_or(u64::MAX);
    let next = |last: u64| now.max(last.saturating_add(1));
    let last = LAST.update(Ordering::Relaxed, Ordering::Relaxed, next);
    SessionId::new(next(last))
}

/// La carpeta de las sesiones: `sessions`, junto a la de las grabaciones
/// ([`recordings_dir`]).
pub fn sessions_dir(
    os: Os,
    var: impl Fn(&str) -> Option<OsString>,
) -> Result<PathBuf, MissingFolder> {
    Ok(recordings_dir(os, var)?.with_file_name("sessions"))
}
