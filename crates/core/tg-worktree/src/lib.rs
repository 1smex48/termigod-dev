//! Una carpeta de trabajo y una rama por tarea, con `git worktree`: crearlas, mirarlas y
//! quitarlas.
//!
//! ```no_run
//! use std::path::Path;
//! use std::sync::atomic::AtomicBool;
//!
//! use tg_worktree::{RemoveMode, TaskSpec, WorktreeProvider, Worktrees};
//!
//! let env: Vec<_> = std::env::vars_os().collect();
//! let git = tg_git::Git::find(env.clone())?;
//! let worktrees = Worktrees::new(git, "/home/ana/wt".into(), env);
//! let task = TaskSpec {
//!     task: "Arreglar el menú".to_owned(),
//!     ..TaskSpec::default()
//! };
//! let repo = Path::new("/home/ana/proyecto");
//! let created = worktrees.create(repo, &task, &AtomicBool::new(false))?;
//! assert!(created.branch.starts_with("termigod/arreglar-el-menu"));
//! // Mientras `in_use` exista no se puede quitar.
//! drop(created.in_use);
//! worktrees.remove(&created.id, &RemoveMode::Safe)?;
//! # Ok::<_, Box<dyn std::error::Error>>(())
//! ```
//!
//! # Lo que cuida
//!
//! - **Quitar no pierde nada sin decirlo.** [`RemoveMode::Safe`] se niega si algo solo está
//!   ahí, y da la lista ([`Losses`]). Para quitarla igual hay que devolverle esa lista, así que
//!   lo que aparezca o cambie después de enseñársela al usuario vuelve a pararlo. Y se niega siempre,
//!   también así, si alguien la usa, si no está dentro de la raíz o si no se ha podido mirar
//!   todo. **La rama no se borra nunca.**
//! - **Crear no ejecuta nada del repositorio**: ni los ganchos ni sus filtros. Lo que se ha
//!   saltado sale en [`Warning`]. Lo único que se ejecuta es la orden de preparación, que
//!   escribe el usuario.
//! - **Si la app muere a medias**, la carpeta sale en [`list`](WorktreeProvider::list) como
//!   [`State::Unfinished`], y la siguiente con el mismo nombre va en otra. Si muere mientras la
//!   quita, como [`State::Broken`], y quitarla otra vez acaba lo que faltaba.
//!
//! # Quien lo use
//!
//! Todo bloquea el hilo que lo llama: crear tarda lo que git y la orden de preparación, que
//! pueden ser minutos. Los errores y los avisos son frases para una persona, sin mayúscula ni
//! punto final.

#![warn(missing_docs)]

mod copy;
mod create;
mod error;
mod in_use;
mod losses;
mod mark;
mod name;
mod place;
mod prepare;
mod remove;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use tg_git::{Base, Change, Distance, Git, Head};

pub use create::Warning;
pub use error::{Error, Result};
pub use in_use::InUse;
pub use losses::{Loss, Losses};
pub use place::default_root;
pub use prepare::{PrepareEnd, PrepareLimits, Prepared};

use mark::Mark;
use place::Place;

/// Qué worktree es.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WorktreeId {
    /// La carpeta del repositorio desde la que se creó. Si ya no está vale cualquier otra del
    /// mismo, menos la suya: solo cuenta para saber qué archivos ignorados siguen allí.
    pub repo: PathBuf,
    /// Su carpeta, como la da [`Created::id`].
    pub path: PathBuf,
}

/// Lo que se pide al crear uno.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskSpec {
    /// El nombre de la tarea, como lo ha escrito el usuario. Vale cualquiera.
    pub task: String,
    /// La rama de la que sale, por su nombre entero ([`tg_git::Branch::full_name`]). Con
    /// `None`, del commit en el que esté el repositorio.
    pub from: Option<String>,
    /// La orden que lo prepara, como `npm install`. **Sale de los ajustes del usuario, nunca
    /// del repositorio.** La ejecuta `cmd` en Windows y `sh` en los demás.
    pub prepare: Option<String>,
}

/// Uno recién creado.
#[derive(Debug)]
pub struct Created {
    /// Cuál es.
    pub id: WorktreeId,
    /// El nombre corto de su rama, como `termigod/menu`.
    pub branch: String,
    /// El identificador del commit del que sale.
    pub commit: String,
    /// Lo que el usuario tiene que saber, aunque se pueda trabajar en él.
    pub warnings: Vec<Warning>,
    /// Cómo acabó la orden de preparación, si había. Que falle no deshace nada.
    pub prepared: Option<Prepared>,
    /// Para que nadie lo quite entre crearlo y empezar a usarlo.
    pub in_use: InUse,
}

/// Uno de los que hay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    /// Cuál es.
    pub id: WorktreeId,
    /// Su rama y su commit.
    pub head: Head,
    /// Cómo está.
    pub state: State,
}

/// Cómo está un worktree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum State {
    /// Se puede trabajar en él.
    Ready,
    /// Otra app lo está creando o quitando ahora mismo.
    Busy,
    /// La app murió mientras lo creaba, y puede faltarle cualquier cosa.
    Unfinished,
    /// Le faltan archivos, y solo se puede quitar: se quedó a medio quitar, porque la app murió o
    /// porque git no acabó a tiempo, o alguien ha borrado su `.git`.
    Broken,
    /// Alguien ha borrado o movido su carpeta a mano.
    Missing,
}

/// En qué rama está y cuánto se ha alejado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeStatus {
    /// Su rama y su commit.
    pub head: Head,
    /// Lo que lo separa de la base, o `None` si no hay con qué comparar.
    pub distance: Option<Distance>,
}

/// Cómo se quita uno.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoveMode {
    /// Solo si no se pierde nada. Si no, el error es [`Error::WouldLose`], con la lista.
    Safe,
    /// Perdiendo como mucho esto, que **el usuario ha visto y ha dicho que sí**.
    Discard(Losses),
}

/// Quien crea y quita los worktrees. Es un trait para que `tg-sessions` se pueda probar sin
/// git.
pub trait WorktreeProvider: Send + Sync {
    /// Crea uno en una rama nueva. `stop` corta la copia de archivos y la orden de
    /// preparación, no a git, y el worktree se queda.
    fn create(&self, repo: &Path, task: &TaskSpec, stop: &AtomicBool) -> Result<Created>;

    /// Los que hay de ese repositorio en la carpeta de los worktrees.
    fn list(&self, repo: &Path) -> Result<Vec<Listed>>;

    /// Apunta que se está usando. Lo tiene cada sesión mientras esté en marcha.
    fn take(&self, id: &WorktreeId) -> Result<InUse>;

    /// Su rama y cuánto se ha alejado de `base`. No abre ningún archivo.
    fn status(&self, id: &WorktreeId, base: Base<'_>) -> Result<WorktreeStatus>;

    /// Los archivos con cambios sin guardar en un commit. **Los abre**, así que no se pregunta
    /// mientras algo trabaje ahí ([`Git::changes`]).
    fn changes(&self, id: &WorktreeId) -> Result<Vec<Change>>;

    /// Lo quita y borra su carpeta. La rama se queda. Si la carpeta ya no está no borra nada.
    fn remove(&self, id: &WorktreeId, mode: &RemoveMode) -> Result<()>;
}

/// El de verdad.
#[derive(Debug)]
pub struct Worktrees {
    git: Git,
    root: PathBuf,
    /// El de la orden de preparación.
    env: Vec<(OsString, OsString)>,
    limits: PrepareLimits,
}

impl Worktrees {
    /// Los pone en `root`, que es [`default_root`] si los ajustes no dicen otra cosa. `env` es
    /// el entorno de la orden de preparación.
    pub fn new(git: Git, root: PathBuf, env: Vec<(OsString, OsString)>) -> Self {
        Self {
            git,
            root,
            env: prepare::environment(env),
            limits: PrepareLimits::default(),
        }
    }

    /// Con otros límites para la orden de preparación.
    #[must_use]
    pub fn with_limits(self, limits: PrepareLimits) -> Self {
        Self { limits, ..self }
    }
}

/// Si a la carpeta le faltan archivos: se empezó a quitar, o no tiene su `.git`.
fn is_broken(place: &Place, path: &Path) -> bool {
    let mark = Mark::of(place, path);
    mark.exists() || mark.lacks_git()
}

/// El motivo con el que git tiene cerrado un worktree mientras se crea. Si sigue ahí y nadie
/// lo está creando, es que la app murió. Se ve en `git worktree list`.
const REASON: &str = "Termigod lo está preparando";

impl WorktreeProvider for Worktrees {
    fn create(&self, repo: &Path, task: &TaskSpec, stop: &AtomicBool) -> Result<Created> {
        self.create_worktree(repo, task, stop)
    }

    fn list(&self, repo: &Path) -> Result<Vec<Listed>> {
        let place = Place::of(&self.root)?;
        let repo = self.git.root(repo)?;
        let all = self.git.worktrees(&repo)?.into_iter();
        let ours = all.filter(|worktree| !worktree.is_main && place.has_shape(&worktree.path));
        Ok(ours
            .map(|worktree| Listed {
                state: if in_use::is_claimed(&place, &worktree.path) {
                    State::Busy
                } else if !worktree.path.exists() {
                    State::Missing
                } else if is_broken(&place, &worktree.path) {
                    State::Broken
                } else if worktree.locked.as_deref() == Some(REASON) {
                    State::Unfinished
                } else {
                    State::Ready
                },
                id: WorktreeId {
                    repo: repo.clone(),
                    path: worktree.path,
                },
                head: worktree.head,
            })
            .collect())
    }

    fn take(&self, id: &WorktreeId) -> Result<InUse> {
        let place = Place::of(&self.root)?;
        place.check(&id.path)?;
        let in_use = in_use::take(&place, &id.path)?;
        // Otra vez, por si alguien acababa de quitarla.
        place.check(&id.path)?;
        if is_broken(&place, &id.path) {
            return Err(Error::Broken(id.path.clone()));
        }
        Ok(in_use)
    }

    fn status(&self, id: &WorktreeId, base: Base<'_>) -> Result<WorktreeStatus> {
        Ok(WorktreeStatus {
            head: self.git.head(&id.path)?,
            distance: self.git.distance(&id.path, base)?,
        })
    }

    fn changes(&self, id: &WorktreeId) -> Result<Vec<Change>> {
        self.git.check_files(&id.path)?;
        Ok(self.git.changes(&id.path)?)
    }

    fn remove(&self, id: &WorktreeId, mode: &RemoveMode) -> Result<()> {
        self.remove_worktree(id, mode)
    }
}
