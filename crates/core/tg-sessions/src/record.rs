//! Lo que se guarda de las sesiones, y quién puede guardarlo.
//!
//! Está en `sessions.json`, en la carpeta que diga [`SessionsConfig`](crate::SessionsConfig),
//! y lo escribe [`tg_settings::store`]. **De un agente no hay nada de lo que escribe**: ni su
//! título, ni sus mensajes, ni en qué está.
//!
//! Los tipos rechazan los campos que no conocen: uno nuevo pide subir la versión, y así una
//! app más antigua no lo pierde sin decirlo al guardar encima.

use std::fs::{self, DirBuilder, File, TryLockError};
use std::io;
use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tg_agent::{AgentId, ConversationId};
use tg_settings::store::Version;
use tg_types::SessionId;

/// El archivo de las sesiones.
pub(crate) const FILE: &str = "sessions.json";

/// El que tiene bloqueado la app que manda en ellas. No es `lock`, que es el de los turnos de
/// `store`: cada lectura esperaría un segundo.
const OWNER: &str = "owner";

/// Todo lo que se guarda.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Saved {
    pub(crate) version: Version<1, 1>,
    /// Cuántas veces seguidas se han reanudado al abrir la app sin que ella durase después.
    pub(crate) restore_attempts: u32,
    /// Dónde se han hecho worktrees: ahí se buscan los que se queden sin sesión.
    pub(crate) worktrees: Vec<Place>,
    pub(crate) sessions: Vec<Record>,
}

/// Un repositorio y una de las carpetas en las que tiene, o tuvo, sus worktrees. La carpeta va
/// aquí porque el usuario la puede cambiar, y los de antes siguen en la suya.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Place {
    /// Su carpeta principal.
    pub(crate) repository: PathBuf,
    /// La raíz de los worktrees.
    pub(crate) root: PathBuf,
}

/// Una sesión.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Record {
    pub(crate) id: SessionId,
    pub(crate) agent: AgentId,
    /// El que le puso el usuario.
    pub(crate) name: String,
    /// Donde trabaja, siempre escrita igual. `None`: se estaba haciendo su worktree.
    pub(crate) folder: Option<PathBuf>,
    /// La carpeta principal de su repositorio, si está en uno.
    pub(crate) repository: Option<PathBuf>,
    /// Su worktree, si la carpeta es uno hecho para ella.
    pub(crate) worktree: Option<Tree>,
    pub(crate) launch: Launched,
    /// El usuario la ha apartado.
    pub(crate) archived: bool,
}

/// El worktree de una sesión.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Tree {
    /// La última rama que se le ha visto.
    pub(crate) branch: Option<String>,
    /// La rama de la que salió, por su nombre entero. `None` si salió de un commit suelto.
    pub(crate) base: Option<String>,
}

/// Lo que se sabe de la última vez que se lanzó su agente. Va junto porque **se cambia
/// entero**: si el agente no llega a nacer, vuelve a quedar lo de la vez anterior, y con ello
/// la conversación que se pueda reanudar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Launched {
    /// La conversación que abrió, si se sabe.
    pub(crate) conversation: Option<ConversationId>,
    /// Si ha llegado a trabajar en esa conversación. `None` es que no se sabe, y también lo que
    /// se escribe con el agente vivo mientras no trabaje: si la app muere antes de apuntar que
    /// sí, un `false` haría perder la conversación sin decirlo.
    pub(crate) worked: Option<bool>,
    /// Se lanzó, y nadie lo ha visto acabar ni lo ha parado.
    pub(crate) running: bool,
}

impl Launched {
    /// Ninguna vez.
    pub(crate) fn never() -> Self {
        Self {
            conversation: None,
            worked: Some(false),
            running: false,
        }
    }
}

/// Que esta app manda en las sesiones, mientras no lo suelte.
///
/// **Olvidarlo no lo suelta**: si la app acaba sin haber cerrado los agentes, los puede tener
/// todavía en marcha, y otra app que se quedara con las sesiones los lanzaría por segunda vez
/// en la misma conversación. El sistema lo suelta cuando muere el proceso.
#[derive(Debug)]
pub(crate) struct Owner(Option<ManuallyDrop<File>>);

impl Owner {
    /// Se queda con las sesiones de esa carpeta, o `None` si las tiene otra app.
    ///
    /// Si la carpeta no sabe de bloqueos, como algunas de red, manda igual: si no, ahí no habría
    /// sesiones.
    pub(crate) fn take(folder: &Path) -> Option<Self> {
        let Ok(file) = open(folder) else {
            return Some(Self(None));
        };
        match file.try_lock() {
            Ok(()) => Some(Self(Some(ManuallyDrop::new(file)))),
            Err(TryLockError::WouldBlock) => None,
            Err(TryLockError::Error(_)) => Some(Self(None)),
        }
    }

    /// Las suelta para otra app. Solo con todos los agentes cerrados.
    pub(crate) fn release(self) {
        if let Some(file) = self.0 {
            // No basta con cerrarlo: en Linux y macOS, un programa que se esté lanzando en ese
            // instante tiene una copia, y seguiría bloqueado.
            let _ = ManuallyDrop::into_inner(file).unlock();
        }
    }
}

/// El archivo está vacío y se queda vacío. Sin permiso para leerlo, Windows no deja bloquearlo.
fn open(folder: &Path) -> io::Result<File> {
    if fs::metadata(folder).is_err() {
        // Como las que crea `store`: solo para su dueño.
        let mut folders = DirBuilder::new();
        folders.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut folders, 0o700);
        folders.create(folder)?;
    }
    let mut options = File::options();
    options.append(true).create(true).read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(folder.join(OWNER))
}
