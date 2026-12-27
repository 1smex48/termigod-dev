//! Crear y quitar worktrees, y lo que hay que mirar antes de quitar uno.
//!
//! Es lo único de este crate que escribe. **Tampoco ejecuta nada**: ni los ganchos, sean de
//! quien sean, ni los filtros del repositorio. Los que se ha saltado los dice
//! [`Git::fill_worktree`], y quien los quiera los ejecuta después.
//!
//! Aquí no se decide nada: `remove_worktree` borra lo que se le diga. Cuándo se puede es
//! cosa de `tg-worktree`.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use crate::command::{self, Settings};
use crate::find;
use crate::parse;
use crate::{Change, Error, ErrorKind, Git, Limits, Result};

/// Un worktree que se quiere crear.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewWorktree<'a> {
    /// Su carpeta, con la ruta completa. Si existe tiene que estar vacía.
    pub path: &'a Path,
    /// El nombre corto de su rama, como `termigod/menu`.
    pub branch: &'a str,
    /// El identificador del commit del que sale la rama, si es nueva. Con `None` se usa la
    /// que ya hay con ese nombre.
    pub start: Option<&'a str>,
    /// Por qué se queda cerrado al acabar. Mientras lo esté, git no lo quita.
    pub reason: &'a str,
}

/// Los programas que un git corriente habría ejecutado al crear un worktree.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Skipped {
    /// Si había un gancho `post-checkout`. El que instala Git LFS no cuenta: solo marca
    /// archivos como de solo lectura.
    pub hook: bool,
    /// Los filtros por los que no han pasado sus archivos, que están como los guarda git: los
    /// que pone el repositorio, y `lfs`.
    pub filters: Vec<String>,
}

/// Un archivo del índice que no es como los demás.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Special {
    /// La ruta desde la raíz.
    pub path: PathBuf,
    /// Qué tiene.
    pub kind: SpecialKind,
}

/// Por qué no es como los demás.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpecialKind {
    /// Alguien le ha dicho a git que no lo mire, con `assume-unchanged` o `skip-worktree`:
    /// sus cambios no salen en ninguna parte.
    Unwatched,
    /// Es un submódulo, esté o no iniciado, y también si git tiene orden de no mirarlo.
    Submodule,
    /// Es un enlace.
    Link,
}

/// Lo que git guarda solo para un worktree fuera de su carpeta. Se borra con ella.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Private {
    /// La carpeta en la que están los repositorios de sus submódulos, si hay. **Con ella, aunque
    /// esté vacía, git no quita el worktree sin forzarlo.**
    pub modules: Option<PathBuf>,
    /// Los que hay ahí, contados desde ella. Cada uno se llama como el submódulo, que suele ser
    /// su ruta. Siguen ahí, con sus commits, aunque el submódulo ya no esté.
    pub submodules: Vec<PathBuf>,
    /// Los commits en los que `--autostash` ha apartado cambios sin guardar, hasta que acabe un
    /// `rebase` o una fusión. No son de ninguna rama.
    pub stashes: Vec<String>,
    /// Si hay un `rebase` o un `git am` a medias.
    pub is_rebasing: bool,
}

/// El filtro de Git LFS, que se llama siempre así.
const LFS: &str = "lfs";

/// De cuántos filtros se mira si los usa alguien. Un repositorio puede definir los que
/// quiera, y cada uno es un git.
const MAX_FILTERS: usize = 8;

impl Git {
    /// Crea un worktree del repositorio de `dir`, **todavía sin sus archivos**, y lo deja
    /// cerrado. Los saca [`fill_worktree`](Self::fill_worktree).
    ///
    /// Si falla no queda la carpeta, pero sí puede quedar la rama, en el commit del que salía.
    ///
    /// **Dos a la vez en el mismo repositorio pueden fallar**: git escribe los datos de cada uno
    /// archivo a archivo, y si otro los lee a medias acaba con un error. No se repite aquí,
    /// porque puede haber creado ya la rama: quien lo use, que vaya por turnos.
    pub fn add_worktree(&self, dir: &Path, new: &NewWorktree<'_>) -> Result<()> {
        let settings = self.without_programs(dir)?.0;
        let mut args = ["worktree", "add", "--quiet", "--no-checkout", "--lock"]
            .map(OsStr::new)
            .to_vec();
        args.extend(["--reason", new.reason].map(OsStr::new));
        if new.start.is_some() {
            args.extend(["-b", new.branch].map(OsStr::new));
        }
        let from = new.start.unwrap_or(new.branch);
        args.extend(["--".as_ref(), new.path.as_os_str(), from.as_ref()]);
        self.write(dir, &args, &settings)
    }

    /// Saca los archivos de un worktree recién creado, pisando lo que haya. Da los programas que
    /// un git corriente habría ejecutado.
    ///
    /// Va aparte de crearlo porque **la configuración de un repositorio puede cambiar según la
    /// carpeta y la rama** (`includeIf`): la que cuenta hay que preguntarla desde dentro.
    pub fn fill_worktree(&self, path: &Path) -> Result<Skipped> {
        self.check_files(path)?;
        let (settings, programs) = self.without_programs(path)?;
        let reset = ["reset", "--hard", "--quiet", "--no-recurse-submodules"];
        self.write(path, &reset, &settings)?;
        let mut filters = Vec::new();
        for (at, name) in programs.of_repository.iter().enumerate() {
            if at >= MAX_FILTERS || self.is_filter_used(path, name)? {
                filters.push(name.to_string_lossy().into_owned());
            }
        }
        let lfs = OsStr::new(LFS);
        if !programs.of_repository.contains(lfs) && self.is_filter_used(path, lfs)? {
            filters.push(LFS.to_owned());
        }
        Ok(Skipped {
            hook: programs.has_checkout_hook || self.has_hook_file(path)?,
            filters,
        })
    }

    /// Comprueba que, para git, los archivos del worktree `path` son los que hay en `path`. Con
    /// `core.worktree`, la configuración de un repositorio puede decir que están en otra carpeta:
    /// lo que git dijera sería de esa, y ahí escribiría.
    pub fn check_files(&self, path: &Path) -> Result<()> {
        let real = |path: &Path| fs::canonicalize(path).ok();
        let root = self.root(path)?;
        if real(&root).is_some() && real(&root) == real(path) {
            return Ok(());
        }
        let (path, root) = (path.display(), root.display());
        let message = format!(
            "el repositorio pone los archivos de «{path}» en «{root}»; quita `core.worktree` de su \
             configuración"
        );
        Err(Error::new(ErrorKind::Failed, message))
    }

    /// Lo que guarda git solo para el worktree `dir`.
    pub fn private(&self, dir: &Path) -> Result<Private> {
        let output = self.ask(dir, &["rev-parse", "--absolute-git-dir"])?;
        let folder = parse::root(&output.success(dir)?)?;
        let failed = |error: io::Error| {
            let folder = folder.display();
            let message = format!("no se pudo mirar lo que git guarda en «{folder}»: {error}");
            Error::new(ErrorKind::Failed, message)
        };
        let is_there = |name: &str| match fs::symlink_metadata(folder.join(name)) {
            Ok(_) => true,
            Err(error) => error.kind() != io::ErrorKind::NotFound,
        };
        let modules = folder.join("modules");
        let mut private = Private {
            modules: is_there("modules").then(|| modules.clone()),
            is_rebasing: is_there("rebase-merge") || is_there("rebase-apply"),
            ..Private::default()
        };
        if private.modules.is_some() {
            find_repositories(&modules, Path::new(""), &mut private.submodules).map_err(failed)?;
        }
        for file in ["rebase-merge/autostash", "rebase-apply/autostash"] {
            match fs::read(folder.join(file)) {
                Ok(id) => private.stashes.push(parse::commit(&id)?),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(failed(error)),
            }
        }
        // El de una fusión lo guarda como si fuera una rama, y no siempre en un archivo.
        private.stashes.extend(self.commit(dir, "MERGE_AUTOSTASH")?);
        Ok(private)
    }

    /// Lo que apaga todo lo que podría ejecutar un git que escribe en `dir`, y qué había.
    fn without_programs(&self, dir: &Path) -> Result<(Settings, parse::Programs)> {
        let programs = self.unsafe_programs(dir)?;
        // Dentro de un archivo no puede haber nada, y nadie puede ponerlo.
        let git = find::choose(&self.programs, &self.folders, dir)?.program;
        let nowhere = git.join("ninguno");
        let settings = Settings::without_filters(programs.of_repository.iter().cloned())
            .and_without_hooks(nowhere, &programs.hooks);
        Ok((settings, programs))
    }

    /// Si algún archivo de `dir` pasa por ese filtro.
    fn is_filter_used(&self, dir: &Path, name: &OsStr) -> Result<bool> {
        // Con otros caracteres git no sabe buscarlo. Se dice de más, y no de menos.
        let is_plain = |byte: &u8| byte.is_ascii_alphanumeric() || b"-_,".contains(byte);
        if name.is_empty() || !name.as_encoded_bytes().iter().all(is_plain) {
            return Ok(true);
        }
        let mut pattern = OsString::from(":(attr:filter=");
        pattern.push(name);
        pattern.push(")");
        let args = ["ls-files", "-z", "--"].map(OsStr::new);
        let args = [&args[..], &[&pattern]].concat();
        let output = self.list(dir, &args)?;
        Ok(!output.is_empty())
    }

    /// Si hay un archivo `post-checkout` que no sea el de Git LFS.
    fn has_hook_file(&self, dir: &Path) -> Result<bool> {
        /// Más largo que cualquier guion. De un programa sobra con el principio.
        const MAX: u64 = 64 * 1024;
        let output = self.ask(dir, &["rev-parse", "--git-path", "hooks/post-checkout"])?;
        let file = dir.join(parse::root(&output.success(dir)?)?);
        // En Unix, abrir una tubería con nombre espera a que alguien escriba en ella.
        if !tg_pty::is_program(&file) {
            return Ok(false);
        }
        let mut text = Vec::new();
        let read = fs::File::open(&file).and_then(|file| file.take(MAX).read_to_end(&mut text));
        let text = String::from_utf8_lossy(&text);
        Ok(read.is_err() || !(text.contains("git lfs ") || text.contains("git-lfs ")))
    }

    /// Abre el worktree `path`, que estaba cerrado para que no se quitara.
    pub fn unlock_worktree(&self, dir: &Path, path: &Path) -> Result<()> {
        let args = ["worktree".as_ref(), "unlock".as_ref(), "--".as_ref(), path];
        let args = args.map(Path::as_os_str);
        patiently(|| self.write(dir, &args, &Settings::default()))
    }

    /// Quita el worktree `path` **y borra su carpeta**, con lo que git ignora. Su rama se
    /// queda. `dir` es otra carpeta del repositorio, de fuera de él.
    ///
    /// Sin `force` git se niega si hay cambios o archivos nuevos; con ella los borra. **Lo que
    /// ignora lo borra siempre sin decirlo**, y si no puede con un archivo, por ejemplo porque
    /// en Windows lo tiene abierto otro programa, borra los demás y deja de conocer la carpeta.
    pub fn remove_worktree(&self, dir: &Path, path: &Path, force: bool) -> Result<()> {
        // Lo comprueba con un `git status` dentro de él, así que cuenta su configuración.
        let settings = self.without_programs(path)?.0;
        let mut args = ["worktree", "remove"].map(OsStr::new).to_vec();
        args.extend(force.then_some(OsStr::new("--force")));
        args.extend(["--".as_ref(), path.as_os_str()]);
        // Si pilla a otro a medias, es antes de borrar nada.
        patiently(|| self.write(dir, &args, &settings))
    }

    /// Todo lo que se perdería al borrar la carpeta `dir` sin que nadie lo tenga en git: los
    /// [`changes`](Self::changes), y además lo que git ignora. Una carpeta ignorada entera
    /// sale como una sola.
    ///
    /// Como `changes`, abre archivos de la carpeta.
    pub fn leftovers(&self, dir: &Path) -> Result<Vec<Change>> {
        self.status(
            dir,
            &[&command::STATUS[..], &["--ignored=matching"]].concat(),
        )
    }

    /// Los archivos que esconden algo: un submódulo, que tiene dentro su propio repositorio, y
    /// los que git tiene orden de no mirar. Y los enlaces.
    pub fn specials(&self, dir: &Path) -> Result<Vec<Special>> {
        let output = self.list(dir, &["ls-files", "-z", "-v", "--stage"])?;
        parse::specials(&output)
    }

    /// Los archivos que tiene git en la carpeta `dir`, estén o no en el disco.
    pub fn files(&self, dir: &Path) -> Result<Vec<PathBuf>> {
        Ok(parse::paths(&self.list(dir, &["ls-files", "-z"])?))
    }

    /// Si `commit` está en alguna rama, de aquí o de un remoto, o en alguna etiqueta. Si no,
    /// git acaba borrándolo cuando nadie está en él.
    pub fn is_in_a_ref(&self, dir: &Path, commit: &str) -> Result<bool> {
        let commit = parse::commit(commit.as_bytes())?;
        let refs = ["--not", "--branches", "--remotes", "--tags"];
        let args = [&["rev-list", "--max-count=1", &commit][..], &refs].concat();
        Ok(self.ask(dir, &args)?.success(dir)?.is_empty())
    }

    /// Una consulta que puede dar una línea por archivo del repositorio.
    pub(crate) fn list(&self, dir: &Path, args: &[impl AsRef<OsStr>]) -> Result<Vec<u8>> {
        self.launch(dir, args, &Settings::default(), self.list_limits(), None)?
            .success(dir)
    }

    pub(crate) fn list_limits(&self) -> Limits {
        Limits {
            output: self.limits.output.saturating_mul(16),
            ..self.limits
        }
    }

    /// Una orden que cambia algo, y que puede escribir o borrar una carpeta entera.
    fn write(&self, dir: &Path, args: &[impl AsRef<OsStr>], settings: &Settings) -> Result<()> {
        let limits = Limits {
            time: self.limits.writing,
            ..self.limits
        };
        self.launch(dir, args, settings, limits, None)?
            .success(dir)
            .map(drop)
    }
}

/// Los repositorios que hay en `root`, que tienen archivos: `libs/uno` está en una carpeta que
/// solo tiene otras.
fn find_repositories(root: &Path, inside: &Path, found: &mut Vec<PathBuf>) -> io::Result<()> {
    let entries = fs::read_dir(root.join(inside))?.collect::<io::Result<Vec<_>>>()?;
    let mut folders = Vec::new();
    for entry in entries {
        if !entry.file_type()?.is_dir() {
            found.push(inside.to_owned());
            return Ok(());
        }
        folders.push(inside.join(entry.file_name()));
    }
    let mut folders = folders.iter();
    folders.try_for_each(|folder| find_repositories(root, folder, found))
}

/// Lo intenta otra vez, un segundo como mucho, si pilla a otro git creando un worktree. Solo para
/// lo que no ha hecho nada cuando falla por eso.
pub(crate) fn patiently<T>(attempt: impl Fn() -> Result<T>) -> Result<T> {
    for _ in 0..50 {
        match attempt() {
            Err(error) if error.kind() == ErrorKind::HalfMade => {
                thread::sleep(Duration::from_millis(20));
            }
            done => return done,
        }
    }
    attempt()
}
