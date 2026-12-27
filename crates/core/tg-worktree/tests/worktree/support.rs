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

    /// El git de siempre, pero que en Linux y en macOS se queda parado cuando le toca quitar un
    /// worktree, o abrirlo antes. Con los demás encargos cumple.
    ///
    /// Ahí, a uno sin plazo le puede dar tiempo a borrarlo todo antes de que se mire cómo va. En
    /// Windows no hace falta: solo arrancar le cuesta decenas de milisegundos, y se mira nada
    /// más lanzarlo.
    #[cfg(unix)]
    pub fn git_stuck_removing(&self) -> Git {
        let path = std::env::var_os("PATH").unwrap();
        let mut all = std::env::split_paths(&path).map(|folder| folder.join("git"));
        let real = all.find(|git| git.is_file()).unwrap();
        let real = real.to_str().unwrap().replace('\'', r"'\''");
        let text = format!(
            "#!/bin/sh\n\
             case \"$1 $2\" in 'worktree unlock' | 'worktree remove') exec sleep 60 ;; esac\n\
             exec '{real}' \"$@\"\n"
        );
        let bin = self.folder("parado");
        write(&bin, "guion", &text);
        // Lo escribe otro proceso: Linux no ejecuta un archivo que este acaba de escribir si
        // otro hilo lanza un programa a la vez.
        let (from, to) = (bin.join("guion"), bin.join("git"));
        let copied = Command::new("cp").args([&from, &to]).status();
        assert!(copied.unwrap().success());
        let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
        fs::set_permissions(&to, mode).unwrap();
        let folders = [bin].into_iter().chain(std::env::split_paths(&path));
        let mut env = self.env.clone();
        env.push(("PATH".into(), std::env::join_paths(folders).unwrap()));
        Git::find(env).unwrap()
    }

    #[cfg(windows)]
    pub fn git_stuck_removing(&self) -> Git {
        self.git()
    }

    /// El git de siempre, con una configuración del usuario.
    pub fn git_with_config(&self, text: &str) -> Git {
        let file = self.folder.join("global");
        fs::write(&file, text).unwrap();
        let mut env = self.env.clone();
        env.push(("GIT_CONFIG_GLOBAL".into(), file.into()));
        Git::find(env).unwrap()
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
                // Tras un commit, git deja en marcha su mantenimiento, que escribe en el
                // repositorio mientras el test ya está mirando otra cosa.
                ("GIT_CONFIG_COUNT", "1"),
                ("GIT_CONFIG_KEY_0", "maintenance.auto"),
                ("GIT_CONFIG_VALUE_0", "false"),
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

    /// Un clon parcial de `origin`, sin sacar sus archivos: tiene los commits y las carpetas, y
    /// le falta lo que lleva cada archivo.
    ///
    /// Se monta a mano, sin `git clone --filter`: en el CI de macOS, uno hecho así tenía los
    /// archivos, y no se sabe por qué.
    #[track_caller]
    pub fn partial_clone(&self, origin: &Path) -> PathBuf {
        let repo = self.empty_repo("clon");
        // Para poder pedírselos después.
        self.run(origin, &["config", "uploadpack.allowFilter", "true"]);
        let url = format!("file://{}", origin.to_str().unwrap().replace('\\', "/"));
        for (key, value) in [
            ("core.repositoryFormatVersion", "1"),
            ("extensions.partialClone", "origin"),
            ("remote.origin.url", &url),
            ("remote.origin.promisor", "true"),
            ("remote.origin.partialCloneFilter", "blob:none"),
        ] {
            self.run(&repo, &["config", key, value]);
        }
        let all = self.run(origin, &["rev-list", "--objects", "--all"]);
        let ids = all.lines().map(|line| line.split(' ').next().unwrap());
        let is_file = |id: &&str| self.run(origin, &["cat-file", "-t", id]).trim() == "blob";
        let (files, others): (Vec<_>, Vec<_>) = ids.partition(is_file);
        assert!(!files.is_empty());
        let list = self.path().join("objetos");
        fs::write(&list, others.join("\n") + "\n").unwrap();
        let pack = repo.join(".git/objects/pack/pack");
        let mut command = self.command(origin, &["pack-objects", "-q"]);
        let command = command.arg(&pack).stdin(fs::File::open(&list).unwrap());
        let output = command.output().unwrap();
        assert!(output.status.success(), "{output:?}");
        // Es lo que dice que lo que falte lo tiene el remoto.
        let name = String::from_utf8(output.stdout).unwrap();
        fs::write(format!("{}-{}.promisor", pack.display(), name.trim()), "").unwrap();
        let head = self.run(origin, &["rev-parse", "HEAD"]);
        self.run(&repo, &["update-ref", "refs/heads/main", head.trim()]);
        repo
    }

    /// Lo que hay guardado en un repositorio, para saber si se ha bajado algo.
    #[track_caller]
    pub fn objects(&self, repo: &Path) -> String {
        self.run(repo, &["count-objects", "-v"])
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
