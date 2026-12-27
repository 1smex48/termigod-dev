//! El error de este crate y su `Result`.

use std::fmt;
use std::path::PathBuf;

use tg_agent::{AgentId, DetectError};
use tg_settings::store::StoreError;
use tg_types::SessionId;

/// Lo que devuelve todo.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Por qué no se ha podido. Su texto es una frase para una persona, sin mayúscula ni punto
/// final. **Lleva rutas**: no es para un registro. No lleva nunca argumentos ni entorno.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Todavía no se han leído las sesiones guardadas.
    NotReady,
    /// Las sesiones las tiene otra app abierta.
    OtherApp,
    /// La app se está cerrando.
    Closing,
    /// La sesión no se ha podido guardar antes de crearla.
    Store(StoreError),
    /// No hay ninguna con ese número.
    NoSession(SessionId),
    /// Ya hay una con ese número.
    Taken(SessionId),
    /// Esta versión de la app no conoce ese agente.
    UnknownAgent(AgentId),
    /// Ese agente, por su nombre, no se puede usar.
    Agent(String, DetectError),
    /// No es una ruta completa, o no es texto y no se podría guardar.
    BadFolder(PathBuf),
    /// La carpeta no está: se ha borrado, o es de un disco sin conectar.
    NoFolder(PathBuf),
    /// Se pidió un worktree fuera de un repositorio.
    NoRepository(PathBuf),
    /// Lo que ha dicho git.
    Git(tg_git::Error),
    /// Lo que ha dicho quien hace los worktrees. Con
    /// [`WouldLose`](tg_worktree::Error::WouldLose), la lista que hay que confirmar.
    Worktree(tg_worktree::Error),
    /// No se pudo abrir el terminal, o ha fallado.
    Terminal(String),
    /// La paró el usuario antes de lanzar el agente.
    Cancelled,
    /// La sesión está en marcha, o haciendo otra cosa.
    Busy,
    /// La app murió mientras hacía su carpeta, y solo se puede quitar.
    Interrupted,
    /// Un fallo de Termigod: algo acabó con un pánico.
    Crashed,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotReady => f.write_str("todavía se están leyendo las sesiones guardadas"),
            Self::OtherApp => f.write_str("las sesiones las tiene otra ventana de Termigod"),
            Self::Closing => f.write_str("Termigod se está cerrando"),
            Self::Store(error) => write!(f, "{error}"),
            Self::NoSession(id) => write!(f, "no existe la sesión {id}"),
            Self::Taken(id) => write!(f, "ya hay una sesión {id}"),
            Self::UnknownAgent(id) => {
                write!(f, "esta versión de Termigod no conoce el agente «{id}»")
            }
            Self::Agent(name, why) => write!(f, "no se puede usar {name}: {why}"),
            Self::BadFolder(path) => write!(
                f,
                "«{}» no es una ruta completa que se pueda guardar",
                path.display()
            ),
            Self::NoFolder(path) => write!(f, "no existe la carpeta «{}»", path.display()),
            Self::NoRepository(path) => {
                let path = path.display();
                write!(f, "«{path}» no está en ningún repositorio de git")
            }
            Self::Git(error) => write!(f, "{error}"),
            Self::Worktree(error) => write!(f, "{error}"),
            Self::Terminal(why) => write!(f, "ha fallado el terminal: {why}"),
            Self::Cancelled => f.write_str("se ha parado antes de lanzar el agente"),
            Self::Busy => f.write_str("la sesión está ocupada; párala, o espera a que acabe"),
            Self::Interrupted => f.write_str(
                "Termigod murió mientras hacía la carpeta de la sesión, y solo se puede quitar",
            ),
            Self::Crashed => f.write_str("ha fallado Termigod; vuelve a probar"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Store(error) => Some(error),
            Self::Agent(_, error) => Some(error),
            Self::Git(error) => Some(error),
            Self::Worktree(error) => Some(error),
            _ => None,
        }
    }
}

impl From<tg_git::Error> for Error {
    fn from(error: tg_git::Error) -> Self {
        Self::Git(error)
    }
}

impl From<tg_worktree::Error> for Error {
    fn from(error: tg_worktree::Error) -> Self {
        Self::Worktree(error)
    }
}

impl From<tg_term::Error> for Error {
    fn from(error: tg_term::Error) -> Self {
        Self::Terminal(error.detail().to_owned())
    }
}
