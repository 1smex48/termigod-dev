//! Una carpeta temporal con repositorios y con una raíz para los worktrees.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread;
use std::time::Duration;

use tg_git::Git;
use tg_worktree::{
    Created, Error, InUse, Loss, Losses, RemoveMode, TaskSpec, WorktreeProvider, Worktrees,
};

/// De sobra para que pase algo, también en una máquina cargada.
pub const LIMIT: Duration = Duration::from_secs(60);

/// Una carpeta temporal que se borra al soltarla, con espacios y tildes en el nombre.
pub struct Sandbox {
    folder: PathBuf,
    env: Vec<(OsString, OsString)>,
}

impl Sandbox {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        // Sin enlaces ni nombres cortos por el camino: git dice las rutas así.
        let temp = plain(fs::canonicalize(std::env::temp_dir()).unwrap());
        let process = std::process::id();
        let folder = loop {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let folder = temp.join(format!("tg-wt ñ-{process}-{number}"));
            match fs::create_dir(&folder) {
                Ok(()) => break folder,
                // La dejó otro proceso con el mismo identificador.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("{error}"),
            }
        };
        let (home, empty) = (folder.join("casa"), folder.join("vacío"));
        fs::create_dir(&home).unwrap();
        fs::write(&empty, "").unwrap();
        let is_kept = |name: &OsStr| {
            let name = name.to_string_lossy().to_uppercase();
            // La última la pone `tg-worktree`, y con la de aquí no se sabría.
            !name.starts_with("GIT_")
                && !name.starts_with("TG_")
                && name != "XDG_CONFIG_HOME"
                && name != "NODEFAULTCURRENTDIRECTORYINEXEPATH"
        };
        let mut env: Vec<_> = std::env::vars_os()
            .filter(|(name, _)| is_kept(name))
            .collect();
        for (name, value) in [
            ("HOME", home.as_os_str()),
            ("USERPROFILE", home.as_os_str()),
            ("GIT_CONFIG_GLOBAL", empty.as_os_str()),
            ("GIT_CONFIG_SYSTEM", empty.as_os_str()),
            ("GIT_CONFIG_NOSYSTEM", OsStr::new("1")),
            ("GIT_CEILING_DIRECTORIES", folder.as_os_str()),
        ] {
            env.push((name.into(), value.to_owned()));
        }
        Self { folder, env }
    }

    pub fn path(&self) -> &Path {
        &self.folder
    }

    /// La raíz de los worktrees. No existe hasta que se crea uno.
    pub fn root(&self) -> PathBuf {
        self.folder.join("wt")
    }

    pub fn git(&self) -> Git {
        Git::find(self.env.clone()).unwrap()
    }

    /// Lo que se prueba. Cada uno es como otra app.
    pub fn worktrees(&self) -> Worktrees {
        self.worktrees_in(self.root(), &[])
    }

    /// Con otra raíz, y con algo más en el entorno de la orden de preparación.
    pub fn worktrees_in(&self, root: PathBuf, more: &[(&str, &OsStr)]) -> Worktrees {
        let more = more
            .iter()
            .map(|&(name, value)| (name.into(), value.to_owned()));
        let env = self.env.iter().cloned().chain(more).collect();
        Worktrees::new(self.git(), root, env)
    }

    /// Uno que nadie está usando.
    #[track_caller]
    pub fn unused(&self, repo: &Path, name: &str) -> Created {
        let mut created = self.create(repo, name);
        created.in_use = InUse::nothing();
        created
    }

    /// Crea uno, sin más.
    #[track_caller]
    pub fn create(&self, repo: &Path, name: &str) -> Created {
        self.try_create(repo, name).unwrap()
    }

    pub fn try_create(&self, repo: &Path, name: &str) -> Result<Created, Error> {
        self.worktrees()
            .create(repo, &task(name), &AtomicBool::new(false))
    }

    /// Lo que se perdería al quitarlo.
    #[track_caller]
    pub fn losses(&self, created: &Created) -> Vec<Loss> {
        self.refused(created).iter().cloned().collect()
    }

    /// La forma de quitarlo de un usuario que dice que sí a lo que hay ahora.
    #[track_caller]
    pub fn accept(&self, created: &Created) -> RemoveMode {
        RemoveMode::Discard(self.refused(created))
    }

    /// Intenta quitarlo, y comprueba que negarse no ha tocado nada.
    #[track_caller]
    pub fn refused(&self, created: &Created) -> Losses {
        let before = tree(&created.id.path);
        let error = self.worktrees().remove(&created.id, &RemoveMode::Safe);
        let Err(Error::WouldLose(losses)) = error else {
            panic!("no se ha negado por eso: {error:?}");
        };
        assert_eq!(tree(&created.id.path), before);
        losses
    }

    /// Ejecuta git tal cual, y da lo que dice.
    #[track_caller]
    pub fn run(&self, dir: &Path, args: &[&str]) -> String {
        let output = self.command(dir, args).output().unwrap();
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "git {args:?}: {errors}");
        String::from_utf8(output.stdout).unwrap()
    }

    pub fn command(&self, dir: &Path, args: &[&str]) -> Command {
        let mut command = Command::new("git");
        command
            .args(args)
            .current_dir(dir)
            .env_clear()
            .envs(self.env.iter().cloned())
            .envs([
                ("GIT_AUTHOR_NAME", "Prueba"),
                ("GIT_AUTHOR_EMAIL", "prueba@example.com"),
                ("GIT_COMMITTER_NAME", "Prueba"),
                ("GIT_COMMITTER_EMAIL", "prueba@example.com"),
            ]);
        command
    }

    /// Las órdenes de los submódulos, con el permiso para que vengan de otra carpeta.
    #[track_caller]
    pub fn submodule(&self, dir: &Path, args: &[&str]) {
        let start = ["-c", "protocol.file.allow=always", "submodule", "--quiet"];
        self.run(dir, &[&start[..], args].concat());
    }

    /// Mete en `repo` un submódulo, en `sub`, y da el repositorio del que sale.
    #[track_caller]
    pub fn add_submodule(&self, repo: &Path) -> PathBuf {
        let module = self.empty_repo("módulo");
        self.commit(&module, "m.txt", "");
        self.submodule(repo, &["add", module.to_str().unwrap(), "sub"]);
        self.run(repo, &["commit", "-q", "-m", "sub"]);
        module
    }

    /// Una carpeta nueva.
    pub fn folder(&self, name: &str) -> PathBuf {
        let folder = self.folder.join(name);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// Un repositorio sin commits, en la rama `main`.
    pub fn empty_repo(&self, name: &str) -> PathBuf {
        let repo = self.folder(name);
        self.run(&repo, &["init", "-q", "-b", "main"]);
        repo
    }

    /// Un repositorio con un commit, que tiene `a.txt` e ignora `*.log`, `.env*` y `fuera/`.
    pub fn repo(&self) -> PathBuf {
        let repo = self.empty_repo("Mi repo ñ");
        write(&repo, "a.txt", "uno\n");
        self.commit(&repo, ".gitignore", "*.log\n.env*\nfuera/\n");
        repo
    }

    /// Escribe un archivo y hace un commit con todo. Da su identificador.
    #[track_caller]
    pub fn commit(&self, repo: &Path, file: &str, text: &str) -> String {
        write(repo, file, text);
        self.run(repo, &["-c", "core.longpaths=true", "add", "-A"]);
        self.run(repo, &["commit", "-q", "-m", "x"]);
        self.run(repo, &["rev-parse", "HEAD"]).trim().to_owned()
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        // Un programa recién muerto puede tener todavía aquí su carpeta actual.
        for _ in 0..50 {
            if fs::remove_dir_all(&self.folder).is_ok() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

pub fn task(name: &str) -> TaskSpec {
    TaskSpec {
        task: name.to_owned(),
        ..TaskSpec::default()
    }
}

#[track_caller]
pub fn write(folder: &Path, file: &str, text: &str) {
    let path = folder.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

#[track_caller]
pub fn read(folder: &Path, file: &str) -> String {
    fs::read_to_string(folder.join(file)).unwrap()
}

/// Todo lo que hay en una carpeta, con lo que lleva cada archivo, sin pasar por los enlaces.
pub fn tree(folder: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut all = Vec::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let entry = entry.unwrap();
            let kind = entry.file_type().unwrap();
            let text = if kind.is_file() {
                fs::read(entry.path()).unwrap()
            } else {
                Vec::new()
            };
            all.push((entry.path(), text));
            if kind.is_dir() {
                folders.push(entry.path());
            }
        }
    }
    all.sort();
    all
}

/// La ruta sin el prefijo que le pone Windows al quitarle los enlaces.
fn plain(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|path| path.strip_prefix(r"\\?\")) {
        Some(short) => short.into(),
        None => path,
    }
}

/// Una carpeta que lleva a otra. En Windows es una unión, que no pide permisos.
#[track_caller]
pub fn link_folder(link: &Path, to: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, link).unwrap();
    #[cfg(windows)]
    {
        let mut command = Command::new("cmd");
        command.args(["/C", "mklink", "/J"]).arg(link).arg(to);
        assert!(command.output().unwrap().status.success(), "mklink /J");
    }
}
