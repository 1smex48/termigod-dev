//! Preguntarle cosas al `git` del usuario: la raíz de un repositorio, la rama, los
//! cambios, cuánto adelanta o atrasa, los worktrees y las ramas. Crear y quitar un
//! worktree. Y sacar una foto de una carpeta, y saber qué hay entre dos.
//!
//! ```no_run
//! use std::path::Path;
//!
//! let git = tg_git::Git::find(std::env::vars_os().collect())?;
//! let root = git.root(Path::new("/home/ana/proyecto/src"))?;
//! println!("{} en {:?}", root.display(), git.head(&root)?.branch);
//! # Ok::<_, tg_git::Error>(())
//! ```
//!
//! # Lo que cuida
//!
//! - **Solo pregunta**, menos las cuatro órdenes de [`Git::add_worktree`] y
//!   compañía, que acaban en `_worktree`. No hace commits, no toca un remoto y no cambia la
//!   configuración, ni el índice, ni siquiera para bloquearlo un momento: si un agente
//!   está trabajando ahí, no se entera. [`Git::snapshot`] escribe, pero en la carpeta que le
//!   da quien llama ([`Store`]).
//! - **No ejecuta nada que traiga el repositorio.** Uno ajeno puede llevar en su
//!   configuración programas que git lanza sin avisar. Cuáles y cómo se apagan está en
//!   `src/command.rs`.
//! - **El programa es el del usuario**, buscado en su `PATH`: nunca uno de la carpeta
//!   actual ni del propio repositorio.
//! - **Acaba siempre.** Cada git tiene un plazo y un tope de salida ([`Limits`]), y al
//!   vencer muere con todo lo que haya lanzado.
//!
//! # Quien lo use
//!
//! - **Cada consulta bloquea** el hilo que la hace: lanza de uno a tres git, de unos
//!   30 ms cada uno en Windows, y si algo va mal tarda hasta el plazo. [`Git::snapshot`] tarda
//!   mucho más: lanza ocho o nueve, copia todo lo nuevo, y a cada uno que guarda le deja
//!   [`Limits::writing`]. No va en el hilo de la interfaz ni en una tarea.
//! - **[`Git::changes`] abre archivos** de la carpeta para compararlos, y en Windows eso
//!   puede romperle la escritura a un programa que esté trabajando en ella.
//!   [`Git::leftovers`] y [`Git::snapshot`], igual. Las demás no abren ninguno: tampoco
//!   [`Git::diff`], que solo mira lo que ya está guardado.
//! - Los errores son frases para enseñárselas a una persona.

#![warn(missing_docs)]

mod command;
mod diff;
mod error;
mod find;
mod ignored;
mod parse;
mod run;
mod snapshot;
mod store;
mod worktree;

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

pub use diff::{DiffOptions, Difference, DifferenceKind, Patch};
pub use error::{Error, ErrorKind, Result};
pub use snapshot::{LeftOut, LeftOutReason, MAX_FILE, Snapshot};
pub use store::{Store, Tree};
pub use worktree::{NewWorktree, Private, Skipped, Special, SpecialKind};

use command::Settings;
use find::Chosen;
use parse::Programs;
use run::Output;

/// El git del usuario.
#[derive(Debug)]
pub struct Git {
    /// Los que hay en el `PATH`, en orden.
    programs: Vec<PathBuf>,
    /// Las carpetas del `PATH` que valen.
    folders: Vec<PathBuf>,
    /// Lo demás del entorno.
    env: Vec<(OsString, OsString)>,
    limits: Limits,
    /// Los que ya se sabe que son de una versión que vale.
    checked: Mutex<BTreeSet<PathBuf>>,
}

/// Lo que se le deja a cada git que se lanza. Una consulta puede necesitar varios.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Cuánto puede tardar.
    pub time: Duration,
    /// Cuántos bytes puede escribir. Una consulta que da una línea por archivo del
    /// repositorio, dieciséis veces más.
    pub output: u64,
    /// Cuánto puede tardar uno que crea o que borra una carpeta entera, o que copia al almacén
    /// lo nuevo de una foto.
    pub writing: Duration,
}

impl Default for Limits {
    /// Medio minuto, que es mucho más de lo que tarda en un repositorio enorme; 16 MiB, que
    /// son unos cien mil archivos cambiados; y diez minutos para escribir, porque un
    /// antivirus mira los archivos uno a uno.
    fn default() -> Self {
        Self {
            time: Duration::from_secs(30),
            output: 16 * 1024 * 1024,
            writing: Duration::from_secs(600),
        }
    }
}

/// Dónde está una carpeta: en qué rama y en qué commit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Head {
    /// El nombre corto de la rama, como `main`, o `None` si está en un commit suelto.
    pub branch: Option<String>,
    /// El identificador entero del commit, o `None` si todavía no hay ninguno.
    pub commit: Option<String>,
}

/// Con qué se compara en [`Git::distance`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Base<'a> {
    /// La rama a la que sigue la actual, si sigue a alguna.
    Upstream,
    /// Otra, por su nombre entero, como `refs/heads/main`: es [`Branch::full_name`].
    Ref(&'a str),
}

/// Lo que separa a dos ramas, en commits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Distance {
    /// Los que tiene la actual y la otra no.
    pub ahead: u64,
    /// Los que tiene la otra y la actual no.
    pub behind: u64,
}

/// Un archivo con cambios sin guardar en un commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// La ruta desde la raíz. Una carpeta entera sin seguir sale como una sola.
    ///
    /// En Windows, lo que no sea UTF-8 sale con el carácter de sustitución.
    pub path: PathBuf,
    /// Qué le pasa.
    pub kind: ChangeKind,
}

/// Qué le pasa a un archivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChangeKind {
    /// Está en git y ha cambiado, esté o no preparado para el commit.
    Tracked,
    /// Está a medias de una fusión, con las dos versiones.
    Conflicted,
    /// Es nuevo y git no lo sigue.
    Untracked,
    /// Git lo ignora. Solo sale en [`Git::leftovers`].
    Ignored,
}

/// Una carpeta de trabajo de un repositorio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    /// Su carpeta. Para la principal de un submódulo, ver [`Git::worktrees`].
    pub path: PathBuf,
    /// Su rama y su commit. Vacío si [`is_bare`](Self::is_bare).
    pub head: Head,
    /// Si es la del propio repositorio, y no una que se añadió después.
    pub is_main: bool,
    /// Si no tiene archivos: es un repositorio sin carpeta de trabajo.
    pub is_bare: bool,
    /// Si está cerrada para que no se quite, y por qué, que puede estar en blanco.
    pub locked: Option<String>,
    /// Si git la da por perdida, y por qué, en inglés: alguien ha borrado o movido la
    /// carpeta a mano.
    pub prunable: Option<String>,
}

/// Una rama.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch {
    /// El nombre entero, como `refs/heads/main` o `refs/remotes/origin/main`. Uno que no
    /// sea UTF-8 sale con el carácter de sustitución, y con él no se encuentra.
    pub full_name: String,
    /// El identificador entero de su commit.
    pub commit: String,
    /// El nombre entero de la rama a la que sigue, aunque ya no exista.
    pub upstream: Option<String>,
}

const LOCAL: &str = "refs/heads/";
const REMOTE: &str = "refs/remotes/";

impl Branch {
    /// El nombre como se escribe: `main`, u `origin/main` si es de un remoto.
    pub fn name(&self) -> &str {
        let name = self.full_name.strip_prefix(LOCAL);
        name.or_else(|| self.full_name.strip_prefix(REMOTE))
            .unwrap_or(&self.full_name)
    }

    /// Si es la copia de una de un remoto.
    pub fn is_remote(&self) -> bool {
        self.full_name.starts_with(REMOTE)
    }
}

impl Git {
    /// Busca git en el `PATH` de `env`, que es también el entorno con el que se
    /// ejecuta. De las variables que empiezan por `GIT_` solo pasan las que dicen dónde
    /// está la configuración del usuario y hasta dónde se busca un repositorio.
    pub fn find(env: Vec<(OsString, OsString)>) -> Result<Self> {
        let folders = find::folders(&env);
        let programs: Vec<_> = find::programs(&folders).collect();
        if programs.is_empty() {
            return Err(Error::new(
                ErrorKind::NotFound,
                "no se encuentra git en ninguna carpeta del `PATH`",
            ));
        }
        Ok(Self {
            programs,
            folders,
            env: command::environment(env),
            limits: Limits::default(),
            checked: Mutex::default(),
        })
    }

    /// Con otros límites.
    #[must_use]
    pub fn with_limits(self, limits: Limits) -> Self {
        Self { limits, ..self }
    }

    /// La raíz de la carpeta de trabajo en la que está `dir`. La de un worktree es la
    /// suya; la del repositorio es la primera de [`worktrees`](Self::worktrees), salvo en un
    /// submódulo.
    pub fn root(&self, dir: &Path) -> Result<PathBuf> {
        let output = self.ask(dir, &["rev-parse", "--show-toplevel"])?;
        parse::root(&output.success(dir)?)
    }

    /// La rama y el commit de `dir`.
    pub fn head(&self, dir: &Path) -> Result<Head> {
        // Las dos contestan 1, sin decir nada, si no hay rama o si no hay commit.
        let branch = self.ask(dir, &["symbolic-ref", "--quiet", "HEAD"])?;
        let branch = branch.success_or_nothing(dir)?;
        let commit = self.commit(dir, "HEAD")?;
        Ok(Head {
            branch: branch.as_deref().map(parse::branch),
            commit,
        })
    }

    /// Cuánto adelanta y atrasa `dir` respecto a `base`, o `None` si no hay con qué
    /// comparar: no sigue a ninguna rama, la otra ya no está o todavía no hay commits.
    pub fn distance(&self, dir: &Path, base: Base<'_>) -> Result<Option<Distance>> {
        let base = match base {
            Base::Upstream => "@{upstream}",
            Base::Ref(name) => diff::full_name(name)?,
        };
        let (Some(base), Some(head)) = (self.commit(dir, base)?, self.commit(dir, "HEAD")?) else {
            return Ok(None);
        };
        let range = format!("{head}...{base}");
        let output = self.ask(dir, &["rev-list", "--count", "--left-right", &range])?;
        parse::distance(&output.success(dir)?).map(Some)
    }

    /// Los archivos con cambios sin guardar en un commit, de todo el repositorio aunque
    /// `dir` sea una subcarpeta, sin los que git ignora.
    ///
    /// Un cambio de nombre son dos: el archivo que falta y el nuevo. De un submódulo
    /// solo se ve si está en otro commit, y no lo que haya cambiado dentro.
    ///
    /// Si git no puede abrir una carpeta o mirar un archivo es un error, y no que ahí no
    /// haya cambios.
    ///
    /// **Abre archivos de la carpeta.** No se hace mientras un programa esté trabajando en ella.
    pub fn changes(&self, dir: &Path) -> Result<Vec<Change>> {
        self.status(dir, &command::STATUS)
    }

    fn status(&self, dir: &Path, args: &[&str]) -> Result<Vec<Change>> {
        let settings = Settings::without_filters(self.unsafe_programs(dir)?.of_repository);
        let output = self.launch(dir, args, &settings, self.limits, None)?;
        parse::changes(&output.complete(dir)?)
    }

    /// Los programas que hay en la configuración. En `of_repository` van los filtros que
    /// ejecutarían algo del repositorio: los que trae él y, si le dice a Git LFS qué ejecutar,
    /// también los del usuario. Son todos porque Git LFS puede tener ahí cualquier nombre.
    fn unsafe_programs(&self, dir: &Path) -> Result<Programs> {
        let config = |args: &[&str]| {
            // Contesta 1 si no hay ninguna.
            let said = self.ask(dir, args)?.success_or_nothing(dir)?;
            Ok(said.unwrap_or_default())
        };
        let mut programs = parse::programs(&config(&command::PROGRAMS)?)?;
        // Es otro git, así que solo se lanza si puede cambiar algo.
        let is_used = !programs.of_user.is_subset(&programs.of_repository);
        if is_used
            && (programs.has_extensions
                || parse::is_any_of_repository(&config(&command::HIDDEN_EXTENSIONS)?)?)
        {
            programs.of_repository.append(&mut programs.of_user);
        }
        Ok(programs)
    }

    /// Las carpetas de trabajo del repositorio de `dir`. La primera es la principal.
    ///
    /// **En un submódulo, la ruta de la principal no es la de sus archivos**, sino la
    /// carpeta en la que los guarda el repositorio de fuera, `.git/modules/nombre`: es lo
    /// que contesta git. La de sus archivos la da [`root`](Self::root) desde dentro.
    pub fn worktrees(&self, dir: &Path) -> Result<Vec<Worktree>> {
        let args = ["worktree", "list", "--porcelain", "-z"];
        let output = worktree::patiently(|| self.ask(dir, &args)?.success(dir))?;
        parse::worktrees(&output)
    }

    /// Las ramas de aquí y las de los remotos que hay copiadas, por orden de nombre.
    ///
    /// Una estropeada, que no dice en qué commit está, no sale, y no impide ver las demás.
    pub fn branches(&self, dir: &Path) -> Result<Vec<Branch>> {
        let args = ["for-each-ref", command::BRANCH_FORMAT, LOCAL, REMOTE];
        let output = self.ask(dir, &args)?;
        parse::branches(&output.success(dir)?)
    }

    /// El identificador del commit al que apunta `name`, si apunta a alguno.
    fn commit(&self, dir: &Path, name: &str) -> Result<Option<String>> {
        let args = ["rev-parse", "--verify", "--quiet", "--end-of-options", name];
        let commit = self.ask(dir, &args)?.success_or_nothing(dir)?;
        commit.as_deref().map(parse::commit).transpose()
    }

    fn ask(&self, dir: &Path, args: &[&str]) -> Result<Output> {
        self.launch(dir, args, &Settings::default(), self.limits, None)
    }

    fn launch(
        &self,
        dir: &Path,
        args: &[impl AsRef<OsStr>],
        settings: &Settings,
        limits: Limits,
        input: Option<File>,
    ) -> Result<Output> {
        self.launch_until(dir, args, settings, limits, input, None)
    }

    /// Lo mismo, y se puede parar.
    fn launch_until(
        &self,
        dir: &Path,
        args: &[impl AsRef<OsStr>],
        settings: &Settings,
        limits: Limits,
        input: Option<File>,
        stop: Option<&AtomicBool>,
    ) -> Result<Output> {
        // Una relativa se contaría desde la carpeta actual de la app.
        if !(dir.is_absolute() && dir.is_dir()) {
            let message = format!("no existe la carpeta «{}»", dir.display());
            return Err(Error::new(ErrorKind::NoFolder, message));
        }
        let chosen = find::choose(&self.programs, &self.folders, dir)?;
        self.check(&chosen, dir)?;
        let env = self.environment(&chosen, settings);
        let command = chosen.command(args);
        run::run(command, env, dir, limits, input, stop)
    }

    /// Comprueba, una vez por programa, que es git y que entiende lo que se le va a
    /// pedir. Uno antiguo no haría caso de lo que apaga los programas del repositorio, y
    /// no lo diría.
    fn check(&self, chosen: &Chosen<'_>, dir: &Path) -> Result<()> {
        let checked = || self.checked.lock().unwrap_or_else(PoisonError::into_inner);
        if checked().contains(chosen.program) {
            return Ok(());
        }
        let settings = Settings::default();
        let env = self.environment(chosen, &settings);
        let command = chosen.command(&["version"]);
        let output = run::run(command, env, dir, self.limits, None, None)?;
        parse::check_version(&output.success(dir)?)?;
        checked().insert(chosen.program.to_owned());
        Ok(())
    }

    /// El entorno entero de ese git.
    fn environment(&self, chosen: &Chosen<'_>, settings: &Settings) -> Vec<(OsString, OsString)> {
        let mut env = self.env.clone();
        env.push(("PATH".into(), chosen.path.clone()));
        env.extend(settings.variables());
        env
    }
}
