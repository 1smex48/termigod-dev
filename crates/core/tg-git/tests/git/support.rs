//! Una carpeta temporal con repositorios, y el entorno con el que se usan.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, SystemTime};

use tg_git::Git;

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
            let folder = temp.join(format!("tg-git ñ-{process}-{number}"));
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
        // El de quien lanza el test, sin nada de git y con otra carpeta de usuario.
        let is_kept = |name: &OsStr| {
            let name = name.to_string_lossy().to_uppercase();
            !name.starts_with("GIT_") && !name.starts_with("TG_") && name != "XDG_CONFIG_HOME"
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
            // Por si la carpeta temporal estuviera dentro de un repositorio.
            ("GIT_CEILING_DIRECTORIES", folder.as_os_str()),
        ] {
            env.push((name.into(), value.to_owned()));
        }
        Self { folder, env }
    }

    pub fn path(&self) -> &Path {
        &self.folder
    }

    /// El entorno, con algo más puesto.
    pub fn env(&self, more: &[(&str, &OsStr)]) -> Vec<(OsString, OsString)> {
        let more = more
            .iter()
            .map(|&(name, value)| (name.into(), value.to_owned()));
        self.env.iter().cloned().chain(more).collect()
    }

    /// Lo que se prueba.
    pub fn git(&self) -> Git {
        Git::find(self.env(&[])).unwrap()
    }

    /// Ejecuta git tal cual, para preparar un repositorio, y da lo que dice.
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

    /// Un repositorio con un commit, que tiene el archivo `a.txt`.
    pub fn repo(&self, name: &str) -> PathBuf {
        let repo = self.empty_repo(name);
        self.commit(&repo, "a.txt", "uno\n");
        repo
    }

    /// Escribe un archivo y hace un commit con todo. Da su identificador.
    #[track_caller]
    pub fn commit(&self, repo: &Path, file: &str, text: &str) -> String {
        write(repo, file, text);
        self.run(repo, &["add", "-A"]);
        self.run(repo, &["commit", "-q", "-m", file]);
        self.run(repo, &["rev-parse", "HEAD"]).trim().to_owned()
    }

    /// Mete `module` en `repo` como submódulo, en `sub`, y hace un commit.
    #[track_caller]
    pub fn add_submodule(&self, repo: &Path, module: &Path) {
        let from = module.to_str().unwrap();
        let add = ["submodule", "--quiet", "add", from, "sub"];
        let add = [&["-c", "protocol.file.allow=always"][..], &add].concat();
        self.run(repo, &add);
        self.run(repo, &["commit", "-q", "-m", "sub"]);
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

    /// El árbol que daría un git corriente con lo que hay en la carpeta, que es el que iría al
    /// commit. Trabaja con una copia del índice, pero **escribe en el repositorio**: se llama lo
    /// último.
    #[track_caller]
    pub fn plain_tree(&self, repo: &Path, env: &[(&str, &OsStr)]) -> String {
        let index = repo.join(".git").join("index");
        let copy = self.path().join("índice de la prueba");
        let _ = fs::remove_file(&copy);
        if index.exists() {
            fs::copy(&index, &copy).unwrap();
            set_date(&copy, fs::metadata(&index).unwrap().modified().unwrap());
        }
        let run = |args: &[&str]| {
            let mut command = self.command(repo, args);
            command.envs(env.iter().copied());
            let output = command.env("GIT_INDEX_FILE", &copy).output().unwrap();
            let errors = String::from_utf8_lossy(&output.stderr);
            assert!(output.status.success(), "git {args:?}: {errors}");
            String::from_utf8(output.stdout).unwrap()
        };
        run(&["-c", "core.longpaths=true", "add", "-A"]);
        run(&["write-tree"]).trim().to_owned()
    }

    /// Una configuración del usuario con Git LFS. **Hace falta el de verdad**: lo que se
    /// comprueba es dónde guarda él sus archivos.
    #[track_caller]
    pub fn lfs_config(&self) -> PathBuf {
        let version = Command::new("git-lfs").arg("version").output();
        assert!(
            version.is_ok_and(|output| output.status.success()),
            "para este test hace falta Git LFS en el `PATH`: viene con Git para Windows, y en los \
             demás sistemas es el paquete `git-lfs`"
        );
        let text = "[filter \"lfs\"]\n\tclean = git-lfs clean -- %f\n\t\
                    smudge = git-lfs smudge -- %f\n\tprocess = git-lfs filter-process\n\t\
                    required = true\n";
        write(self.path(), "global con lfs", text);
        self.path().join("global con lfs")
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

#[track_caller]
pub fn write(folder: &Path, file: &str, text: &str) {
    let path = folder.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// Todo lo que hay en una carpeta, con la fecha y lo que lleva dentro cada cosa. Para comprobar que
/// no la ha tocado nadie.
pub fn everything_in(folder: &Path) -> BTreeMap<PathBuf, (SystemTime, Vec<u8>)> {
    let mut all = BTreeMap::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            let data = fs::symlink_metadata(&path).unwrap();
            let inside = if data.is_dir() {
                folders.push(path.clone());
                Vec::new()
            } else {
                fs::read(&path).unwrap()
            };
            all.insert(path, (data.modified().unwrap(), inside));
        }
    }
    all
}

/// Le pone a los datos de un repositorio, que están en esa carpeta, una fecha de hace años: si
/// alguien toca algo, se nota aunque lo deje igual. Al índice no, porque con una anterior a la de
/// los archivos git tiene que compararlos todos cada vez.
#[track_caller]
pub fn age(folder: &Path) {
    let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1 << 30);
    for path in everything_in(folder).into_keys() {
        if path.is_file() && !path.ends_with("index") {
            set_date(&path, old);
        }
    }
}

/// Cambia la fecha de un archivo, también si es de solo lectura.
#[track_caller]
pub fn set_date(path: &Path, date: SystemTime) {
    let before = fs::metadata(path).unwrap().permissions();
    let mut open = before.clone();
    #[cfg(windows)]
    #[expect(
        clippy::permissions_set_readonly_false,
        reason = "en Windows es solo un atributo"
    )]
    open.set_readonly(false);
    #[cfg(unix)]
    std::os::unix::fs::PermissionsExt::set_mode(&mut open, 0o644);
    fs::set_permissions(path, open).unwrap();
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(date).unwrap();
    drop(file);
    fs::set_permissions(path, before).unwrap();
}

/// La ruta sin el prefijo que le pone Windows al quitarle los enlaces.
fn plain(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|path| path.strip_prefix(r"\\?\")) {
        Some(short) => short.into(),
        None => path,
    }
}

/// Un guion de shell que se puede ejecutar.
#[track_caller]
pub fn write_script(folder: &Path, file: &str, orders: &str) {
    write(folder, file, &format!("#!/bin/sh\n{orders}\n"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(folder.join(file), fs::Permissions::from_mode(0o755)).unwrap();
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

/// Escrita como la quiere un shell de Unix, también el de Git para Windows.
pub fn for_shell(path: &Path) -> String {
    path.to_str().unwrap().replace('\\', "/")
}
