//! Crear un worktree.
//!
//! # Qué queda si algo falla
//!
//! | Cuándo | Qué queda |
//! |---|---|
//! | Antes de que git la cree | Nada. Puede quedar una carpeta vacía, que se vuelve a usar |
//! | Mientras git saca los archivos | La rama, en el commit del que salía. La siguiente tarea con el mismo nombre la usa |
//! | Al copiar archivos o con la orden de preparación | Todo, y un aviso: se puede trabajar en él |
//! | Si la app muere | La carpeta, cerrada para git con [`REASON`]. Sale como `Unfinished`, y nadie la toca hasta que el usuario diga |

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use tg_git::{Branch, NewWorktree, Worktree};

use crate::error::show_some;
use crate::in_use::{self, Claim};
use crate::mark::Mark;
use crate::place::{Place, long_files, real_inside};
use crate::remove::failed;
use crate::{Created, Error, REASON, Result, TaskSpec, WorktreeId, Worktrees, copy, name, prepare};

/// Algo que el usuario tiene que saber de un worktree recién creado, aunque se pueda trabajar
/// en él. Su texto es una frase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Warning {
    /// Hay archivos con una ruta de más de 259 caracteres, que en Windows algunos programas no
    /// ven.
    LongFiles {
        /// Cuántos.
        count: usize,
        /// El más largo, contado desde la raíz.
        longest: PathBuf,
    },
    /// No se sabe si los hay, y por qué.
    NotMeasured(String),
    /// Había un gancho `post-checkout`, y no se ha ejecutado.
    SkippedHook,
    /// Los archivos que pasan por estos filtros del repositorio están como los guarda git.
    SkippedFilters(Vec<String>),
    /// Hay archivos de Git LFS, y en su lugar está el texto que dice cuáles son.
    LfsPointers,
    /// Hay submódulos, y están sin iniciar: sus carpetas están vacías.
    Submodules,
    /// Lo que pedía el `.worktreeinclude` y no se ha copiado, y por qué cada uno.
    NotCopied(Vec<(PathBuf, String)>),
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LongFiles { count, longest } => {
                let what = if *count == 1 {
                    "un archivo tiene una ruta".to_owned()
                } else {
                    format!("{count} archivos tienen rutas")
                };
                write!(
                    f,
                    "{what} de más de 259 caracteres, y en Windows algunos programas no lo \
                     verán: «{}»",
                    longest.display()
                )
            }
            Self::NotMeasured(why) => {
                write!(
                    f,
                    "no se sabe si hay rutas demasiado largas para Windows: {why}"
                )
            }
            Self::SkippedHook => f.write_str(
                "no se ha ejecutado el gancho `post-checkout`; si hace falta, pon `git hook run \
                 post-checkout` en la orden de preparación",
            ),
            Self::SkippedFilters(names) => {
                f.write_str(
                    "los archivos de estos filtros del repositorio están sin pasar por ellos, y git \
                     los verá cambiados: ",
                )?;
                show_some(f, names)?;
                f.write_str(
                    "; si te fías de él, pon `git rm -r -q --cached . && git reset -q --hard` en la \
                     orden de preparación",
                )
            }
            Self::LfsPointers => f.write_str(
                "los archivos de Git LFS no se han bajado; pon `git lfs pull` en la orden de \
                 preparación",
            ),
            Self::Submodules => f.write_str(
                "los submódulos no se han bajado; pon `git submodule update --init` en la orden de \
                 preparación",
            ),
            Self::NotCopied(files) => {
                let each = files
                    .iter()
                    .map(|(file, why)| format!("«{}» ({why})", file.display()));
                f.write_str("no se ha copiado todo lo que pide `.worktreeinclude`: ")?;
                show_some(f, &each.collect::<Vec<_>>())
            }
        }
    }
}

/// Delante del nombre de cada rama. Así se sabe cuáles son de Termigod.
const PREFIX: &str = "termigod";

/// Cuántas tareas con el mismo nombre se admiten.
const MAX_SAME_NAME: usize = 1000;

/// Uno que ya ha creado git, sin archivos.
struct Spot {
    place: Place,
    /// La carpeta del repositorio, sin la raíz.
    repository: String,
    claim: Claim,
    path: PathBuf,
    /// El nombre corto de la rama.
    branch: String,
}

impl Worktrees {
    pub(crate) fn create_worktree(
        &self,
        repo: &Path,
        task: &TaskSpec,
        stop: &AtomicBool,
    ) -> Result<Created> {
        let repo = self.git.root(repo)?;
        let commit = self.start(&repo, task.from.as_deref())?;
        let spot = self.add(&repo, &name::task(&task.task), &commit)?;
        let path = &spot.path;
        let filled = self.git.fill_worktree(path);
        if filled.is_err() {
            // Acaba de crearla git, y lo que haya dentro lo ha puesto él. Si no puede quitarla se
            // queda a medias, y el error que importa es el primero.
            let _turn = in_use::turn(&spot.place, &spot.repository);
            let _ = self.git.unlock_worktree(&repo, path);
            let _ = self.git.remove_worktree(&repo, path, true);
        }
        let skipped = filled?;

        let mut warnings = Vec::new();
        if cfg!(windows) {
            warnings.extend(match self.git.files(path) {
                Ok(files) => long_files(path, files)
                    .map(|(count, longest)| Warning::LongFiles { count, longest }),
                Err(error) => Some(Warning::NotMeasured(error.to_string())),
            });
        }
        warnings.extend(skipped.hook.then_some(Warning::SkippedHook));
        let (lfs, filters): (Vec<_>, _) = skipped.filters.into_iter().partition(|f| f == "lfs");
        warnings.extend((!lfs.is_empty()).then_some(Warning::LfsPointers));
        warnings.extend((!filters.is_empty()).then_some(Warning::SkippedFilters(filters)));
        let modules = fs::symlink_metadata(path.join(".gitmodules"));
        // Al quitar el último, git lo deja en blanco.
        let has_modules = modules.is_ok_and(|data| data.len() > 0);
        warnings.extend(has_modules.then_some(Warning::Submodules));
        warnings.extend(copy::copy_included(&self.git, &repo, path, stop));
        let order = task
            .prepare
            .as_deref()
            .filter(|order| !order.trim().is_empty());
        let prepared = order.map(|order| prepare::run(order, path, &self.env, self.limits, stop));

        // Hasta aquí, si la app muere, se sabe que está a medias. Con el turno: borra un archivo
        // que git lee de todos los demás al crear otro, y si le falta a mitad, no lo crea.
        let turn = in_use::turn(&spot.place, &spot.repository)?;
        self.git.unlock_worktree(&repo, path)?;
        drop(turn);
        Ok(Created {
            branch: spot.branch,
            commit,
            warnings,
            prepared,
            in_use: spot.claim.into_use()?,
            id: WorktreeId {
                repo,
                path: spot.path,
            },
        })
    }

    /// El commit del que sale.
    fn start(&self, repo: &Path, from: Option<&str>) -> Result<String> {
        let Some(name) = from else {
            return self.git.head(repo)?.commit.ok_or(Error::NoCommits);
        };
        let mut branches = self.git.branches(repo)?.into_iter();
        let branch = branches.find(|branch| branch.full_name == name);
        let branch = branch.ok_or_else(|| Error::NoBranch(name.to_owned()))?;
        Ok(branch.commit)
    }

    /// Crea la primera carpeta libre, con su rama y todavía sin archivos: `menu`, `menu-2`,
    /// `menu-3`… No toca el disco hasta saber que la ruta cabe.
    fn add(&self, repo: &Path, task: &str, commit: &str) -> Result<Spot> {
        let place = Place::of(&self.root)?;
        let repository = name::repository(Taken::ask(self, repo)?.main());
        place.folder(&repository, task)?;
        let turn = in_use::turn(&place, &repository)?;
        let taken = Taken::ask(self, repo)?;
        for number in 1..=MAX_SAME_NAME {
            let name = match number {
                1 => task.to_owned(),
                _ => format!("{task}-{number}"),
            };
            let path = place.folder(&repository, &name)?;
            let branch = format!("{PREFIX}/{name}");
            let state = taken.branch(&branch, commit);
            if taken.has_folder(&path) || state == BranchState::Taken {
                continue;
            }
            // Puede haber una sesión en marcha en una carpeta que alguien ha borrado.
            let Some(claim) = Claim::take(&place, &path)? else {
                continue;
            };
            // La de otra que se llamaba igual, que alguien acabó de borrar a mano.
            let cleared = Mark::of(&place, &path).clear();
            cleared.map_err(|error| failed("preparar", &path, &error))?;
            let made = fs::create_dir_all(place.root().join(&repository));
            made.map_err(|error| Error::Root(self.root.clone(), error.to_string()))?;
            // Si alguien ha puesto ahí un enlace, lo que se creara acabaría en otra parte.
            real_inside(place.root(), repository.as_ref())
                .map_err(|why| Error::Root(self.root.clone(), why))?;
            let new = NewWorktree {
                path: &path,
                branch: &branch,
                start: (state == BranchState::New).then_some(commit),
                reason: REASON,
            };
            self.git.add_worktree(repo, &new)?;
            drop(turn);
            return Ok(Spot {
                place,
                repository,
                claim,
                path,
                branch,
            });
        }
        Err(Error::TooMany(task.to_owned()))
    }
}

/// Cómo está una rama.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BranchState {
    /// No existe, y se puede crear.
    New,
    /// Está en el commit del que se va a salir y no la usa nadie: la dejó una vez que falló, o
    /// una tarea que no llegó a guardar nada. Usarla es lo mismo que crearla.
    Unused,
    /// Tiene algo, o la usa alguien.
    Taken,
}

/// Lo que ya hay en el repositorio.
struct Taken {
    worktrees: Vec<Worktree>,
    branches: Vec<Branch>,
}

impl Taken {
    fn ask(worktrees: &Worktrees, repo: &Path) -> Result<Self> {
        let taken = Self {
            worktrees: worktrees.git.worktrees(repo)?,
            branches: worktrees.git.branches(repo)?,
        };
        let is_parent = |branch: &&Branch| !branch.is_remote() && is_same(branch.name(), PREFIX);
        match taken.branches.iter().find(is_parent) {
            Some(branch) => Err(Error::NameTaken(branch.name().to_owned())),
            None => Ok(taken),
        }
    }

    /// La carpeta del repositorio principal.
    fn main(&self) -> &Path {
        self.worktrees
            .first()
            .map_or(Path::new(""), |worktree| &worktree.path)
    }

    /// Si la carpeta tiene algo o git la conoce, aunque alguien la haya borrado.
    fn has_folder(&self, path: &Path) -> bool {
        self.worktrees.iter().any(|worktree| worktree.path == path)
            || match fs::symlink_metadata(path) {
                Ok(data) if data.is_dir() && !data.is_symlink() => {
                    !fs::read_dir(path).is_ok_and(|mut entries| entries.next().is_none())
                }
                Ok(_) => true,
                Err(error) => error.kind() != io::ErrorKind::NotFound,
            }
    }

    fn branch(&self, name: &str, commit: &str) -> BranchState {
        let local = || self.branches.iter().filter(|branch| !branch.is_remote());
        let in_use = self
            .worktrees
            .iter()
            .filter_map(|w| w.head.branch.as_deref());
        // Git no deja que una rama se llame como el principio de otra.
        let below = format!("{name}/");
        let is_below = |branch: &Branch| {
            let start = branch.name().get(..below.len());
            start.is_some_and(|start| is_same(start, &below))
        };
        match local().find(|branch| is_same(branch.name(), name)) {
            _ if local().any(is_below) => BranchState::Taken,
            None => BranchState::New,
            Some(branch)
                if branch.name() == name
                    && branch.commit == commit
                    && !in_use.into_iter().any(|used| used == name) =>
            {
                BranchState::Unused
            }
            Some(_) => BranchState::Taken,
        }
    }
}

/// Las ramas son archivos, y en Windows y en macOS uno no se distingue por las mayúsculas.
fn is_same(one: &str, other: &str) -> bool {
    one.eq_ignore_ascii_case(other)
}
