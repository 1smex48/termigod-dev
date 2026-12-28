//! Lo que hace en su carpeta: crear, cambiar y borrar archivos, y guardarlos en un commit.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use tg_testkit::fake_agent::{
    self, EXIT_FAILED, Order, REPORTS_VAR, Report, SCRIPT_VAR, Script, ScriptFile, reports,
};

use crate::support::{Agent, Finished, command, contains};

/// Una carpeta temporal, con otra dentro en la que trabaja y una más, al lado, que no puede
/// tocar.
struct Place {
    /// Se borra al soltarlo, con todo.
    folder: ScriptFile,
}

impl Place {
    fn new() -> Self {
        let folder = Script::default().save_temp().unwrap();
        for name in ["trabajo", "fuera", "usuario"] {
            fs::create_dir(folder.dir().join(name)).unwrap();
        }
        Self { folder }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.dir().join(name)
    }

    fn work(&self) -> PathBuf {
        self.path("trabajo")
    }

    /// Lo ejecuta en su carpeta de trabajo, hasta que acaba.
    fn play(&self, orders: impl Into<Script>) -> Finished {
        self.play_in(&self.work(), orders, |_| {})
    }

    fn play_in(
        &self,
        folder: &Path,
        orders: impl Into<Script>,
        change: impl FnOnce(&mut Command),
    ) -> Finished {
        // El guion no está en la carpeta en la que trabaja.
        let script = orders.into().save_temp().unwrap();
        let mut command = command();
        command.arg(script.path()).current_dir(folder);
        change(&mut command);
        Agent::spawn(command).finish()
    }

    /// Un repositorio en la carpeta de trabajo, con dos archivos en un commit.
    fn with_repo() -> Self {
        let place = Self::new();
        let work = place.work();
        fs::create_dir(work.join("src")).unwrap();
        fs::write(work.join("src/a.rs"), "uno\n").unwrap();
        fs::write(work.join("viejo.txt"), "adiós\n").unwrap();
        place.git(&work, &["init", "-q", "-b", "main"]);
        place.git(&work, &["add", "-A"]);
        place.git(&work, &["commit", "-q", "-m", "x"]);
        place
    }

    /// Ejecuta git sin nada de quien lanza el test, y da lo que dice.
    #[track_caller]
    fn git(&self, folder: &Path, args: &[&str]) -> String {
        let mut command = Command::new("git");
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("GIT_") {
                command.env_remove(name);
            }
        }
        let output = command
            .args(["-c", "maintenance.auto=false"])
            .args(args)
            .current_dir(folder)
            .envs([
                ("HOME", self.path("fuera").as_os_str()),
                ("USERPROFILE", self.path("fuera").as_os_str()),
                ("GIT_CONFIG_NOSYSTEM", OsStr::new("1")),
                ("GIT_CONFIG_GLOBAL", self.path("guion.txt").as_os_str()),
                ("GIT_CEILING_DIRECTORIES", self.folder.dir().as_os_str()),
                ("GIT_AUTHOR_NAME", OsStr::new("Prueba")),
                ("GIT_AUTHOR_EMAIL", OsStr::new("prueba@example.com")),
                ("GIT_AUTHOR_DATE", OsStr::new("2020-02-02T02:02:02+0000")),
                ("GIT_COMMITTER_NAME", OsStr::new("Prueba")),
                ("GIT_COMMITTER_EMAIL", OsStr::new("prueba@example.com")),
                ("GIT_COMMITTER_DATE", OsStr::new("2020-02-02T02:02:02+0000")),
            ])
            .output()
            .unwrap();
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "git {args:?}: {errors}");
        String::from_utf8(output.stdout)
            .unwrap()
            .trim_end()
            .to_owned()
    }
}

fn create(name: &str, bytes: &str) -> Order {
    let (name, bytes) = (name.to_owned(), bytes.into());
    Order::CreateFile { name, bytes }
}

fn change(name: &str, bytes: &str) -> Order {
    let (name, bytes) = (name.to_owned(), bytes.into());
    Order::ChangeFile { name, bytes }
}

fn delete(name: &str) -> Order {
    Order::DeleteFile(name.to_owned())
}

/// Que esa orden no se ha podido cumplir, y qué ha dicho.
#[track_caller]
fn assert_failed(finished: &Finished, order: &Order, reason: &str) {
    assert_eq!(finished.code, Some(EXIT_FAILED.into()), "{finished:?}");
    let start = format!("fake-agent: `{order}`: ");
    assert!(finished.errors.starts_with(&start), "{finished:?}");
    assert!(finished.errors.contains(reason), "{finished:?}");
}

/// Un enlace a esa carpeta: en Windows una unión, que no pide ningún permiso.
fn link_folder(link: &Path, to: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, link).unwrap();
    #[cfg(windows)]
    {
        let mut command = Command::new("cmd");
        command.args(["/C", "mklink", "/J"]).arg(link).arg(to);
        assert!(command.output().unwrap().status.success(), "mklink /J");
    }
}

/// Todos los archivos que hay ahí, con lo que llevan, menos lo de git.
fn files(folder: &Path) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    let mut left = vec![folder.to_owned()];
    while let Some(next) = left.pop() {
        for entry in fs::read_dir(next).unwrap() {
            let path = entry.unwrap().path();
            if path.ends_with(".git") {
                continue;
            }
            if path.is_dir() {
                left.push(path);
                continue;
            }
            let name = path.strip_prefix(folder).unwrap().to_str().unwrap();
            found.push((name.replace('\\', "/"), fs::read(&path).unwrap()));
        }
    }
    found.sort();
    found
}

#[test]
fn crea_cambia_y_borra_archivos_de_su_carpeta() {
    let place = Place::new();
    let work = place.work();
    fs::create_dir_all(work.join("src/con espacio")).unwrap();
    fs::write(work.join("a.txt"), "largo de antes\n").unwrap();
    fs::write(work.join("b.txt"), "algo").unwrap();
    fs::write(work.join("src/con espacio/ñ.rs"), "uno\ndos\n").unwrap();
    fs::write(work.join("src/viejo.rs"), "x").unwrap();
    let finished = place.play([
        change("a.txt", "corto"),
        change("b.txt", ""),
        change("src/con espacio/ñ.rs", "uno\r\n\ttres 😀\n"),
        delete("src/viejo.rs"),
        create("src/nuevo.rs", "hola\n"),
        // Uno que acaba de crear también se cambia.
        change("src/nuevo.rs", "hola\nadiós\n"),
    ]);
    assert_eq!(finished.code, Some(0), "{finished:?}");
    // No dice nada: lo que ha hecho se ve en la carpeta.
    assert_eq!(finished.output, b"");
    let expected = [
        ("a.txt", "corto"),
        ("b.txt", ""),
        ("src/con espacio/ñ.rs", "uno\r\n\ttres 😀\n"),
        ("src/nuevo.rs", "hola\nadiós\n"),
    ];
    let expected = expected.map(|(name, text)| (name.to_owned(), text.as_bytes().to_vec()));
    assert_eq!(files(&work), expected);
}

/// Un guion con un nombre equivocado se nota, y lo de detrás no se hace.
#[test]
fn lo_que_no_esta_ni_se_cambia_ni_se_borra() {
    let place = Place::new();
    let work = place.work();
    fs::create_dir(work.join("src")).unwrap();
    for order in [
        change("no-esta.txt", "x"),
        delete("no-esta.txt"),
        create("no-esta/a.txt", "x"),
        // Una carpeta no es un archivo.
        change("src", "x"),
        delete("src"),
        create("src", "x"),
    ] {
        let finished = place.play([order.clone(), create("despues.txt", "")]);
        assert_failed(&finished, &order, "");
        assert_eq!(files(&work), [], "{order}");
        assert!(work.join("src").is_dir(), "{order}");
    }
}

/// Que un nombre con `..` o absoluto no se lee lo miran los tests del guion.
#[test]
fn por_un_enlace_no_sale_de_su_carpeta() {
    let place = Place::new();
    let (work, outside) = (place.work(), place.path("fuera"));
    fs::create_dir(work.join("dentro")).unwrap();
    for folder in [&outside, &work.join("dentro")] {
        fs::write(folder.join("a.txt"), "uno").unwrap();
        fs::write(folder.join("b.txt"), "dos").unwrap();
    }
    link_folder(&work.join("enlace"), &outside);
    link_folder(&work.join("otro"), &work.join("dentro"));
    let before = files(&outside);
    for order in [
        change("enlace/a.txt", "x"),
        delete("enlace/a.txt"),
        create("enlace/c.txt", "x"),
    ] {
        let finished = place.play([order.clone()]);
        assert_failed(&finished, &order, "fuera de la carpeta actual");
        assert_eq!(files(&outside), before, "{order}");
    }
    // Uno que no sale vale.
    let finished = place.play([
        change("otro/a.txt", "x"),
        delete("otro/b.txt"),
        create("otro/c.txt", "y"),
    ]);
    assert_eq!(finished.code, Some(0), "{finished:?}");
    let inside = [("a.txt", "x"), ("c.txt", "y")];
    let inside = inside.map(|(name, text)| (name.to_owned(), text.as_bytes().to_vec()));
    assert_eq!(files(&work.join("dentro")), inside);
}

/// Un nombre que empiece por un punto no se lee en un guion, pero se puede llegar a lo de git con
/// otro: por un enlace o, en Windows, por el corto que le da el disco.
#[test]
fn a_lo_de_git_no_se_llega_con_otro_nombre() {
    let place = Place::with_repo();
    let work = place.work();
    let tree = place.path("wt");
    let add = ["worktree", "add", "-q", "-b", "otra"];
    place.git(&work, &[&add[..], &[tree.to_str().unwrap()]].concat());
    link_folder(&work.join("enlace"), &work.join(".git"));
    let config = fs::read(work.join(".git/config")).unwrap();
    // En un worktree, `.git` es un archivo.
    let pointer = fs::read(tree.join(".git")).unwrap();
    let orders = |name: &str| {
        [
            change(&format!("{name}/config"), "x"),
            delete(&format!("{name}/config")),
            create(&format!("{name}/nuevo"), "x"),
        ]
    };
    for order in orders("enlace") {
        let finished = place.play([order.clone()]);
        assert_failed(&finished, &order, "empieza por un punto");
    }
    // Un disco puede no dar nombres cortos, y entonces lo que falla es que no está.
    for order in orders("GIT~1") {
        assert_failed(&place.play([order.clone()]), &order, "");
    }
    for order in [change("GIT~1", "x"), delete("GIT~1")] {
        let finished = place.play_in(&tree, [order.clone()], |_| {});
        assert_failed(&finished, &order, "");
    }
    assert_eq!(fs::read(work.join(".git/config")).unwrap(), config);
    assert!(!work.join(".git/nuevo").exists());
    assert_eq!(fs::read(tree.join(".git")).unwrap(), pointer);
}

/// Un enlace a un archivo, que en Windows no puede crear cualquiera.
#[cfg(unix)]
#[test]
fn un_enlace_a_un_archivo_de_fuera_se_borra_y_no_se_cambia() {
    let place = Place::new();
    let (work, outside) = (place.work(), place.path("fuera"));
    fs::write(outside.join("a.txt"), "uno").unwrap();
    std::os::unix::fs::symlink(outside.join("a.txt"), work.join("a.txt")).unwrap();
    std::os::unix::fs::symlink(outside.join("nada.txt"), work.join("nada.txt")).unwrap();
    let order = change("a.txt", "x");
    let finished = place.play([order.clone()]);
    assert_failed(&finished, &order, "fuera de la carpeta actual");
    let order = create("nada.txt", "x");
    assert_failed(&place.play([order.clone()]), &order, "");
    assert_eq!(place.play([delete("a.txt")]).code, Some(0));
    assert!(!work.join("a.txt").exists());
    let expected = [("a.txt".to_owned(), b"uno".to_vec())];
    assert_eq!(files(&outside), expected);
}

/// El identificador que dice, si ha acabado bien.
#[track_caller]
fn committed(finished: &Finished) -> String {
    assert_eq!(finished.code, Some(0), "{finished:?}");
    // Nada de lo que escribe git sale por su terminal.
    match &finished.reports()[..] {
        [Report::Committed(id)] => {
            let expected = format!("<<0:commit:{id}>>\r\n");
            assert_eq!(finished.output, expected.as_bytes());
            id.clone()
        }
        _ => panic!("{finished:?}"),
    }
}

/// Todo lo que hay cambiado, con un mensaje cualquiera, y siempre con el mismo identificador.
#[test]
fn hace_un_commit_con_todo_y_dice_cual_es() {
    let message = "Un título\n\n# Con \"comillas\", tildes y\nvarias líneas";
    let orders = [
        change("src/a.rs", "uno\ndos\n"),
        delete("viejo.txt"),
        create("nuevo.txt", "hola\n"),
        Order::Commit(message.into()),
    ];
    let ids = [(); 2].map(|()| {
        let place = Place::with_repo();
        let work = place.work();
        let before = place.git(&work, &["rev-parse", "HEAD"]);
        let id = committed(&place.play(orders.clone()));
        assert_eq!(id, place.git(&work, &["rev-parse", "main"]));
        assert_eq!(before, place.git(&work, &["rev-parse", "main~"]));
        assert_eq!(place.git(&work, &["status", "--porcelain"]), "");
        let changes = place.git(&work, &["diff", "--name-status", "main~", "main"]);
        assert_eq!(changes, "A\tnuevo.txt\nM\tsrc/a.rs\nD\tviejo.txt");
        let format = "--format=%an|%ae|%at|%cn|%ce|%ct|%B";
        let one = "fake-agent|fake-agent@example.com|1767225600";
        let said = place.git(&work, &["log", "-1", format]);
        assert_eq!(said, format!("{one}|{one}|{message}"));
        id
    });
    assert_eq!(ids[0], ids[1]);
}

/// Con todo lo que podría cambiar un commit puesto en contra: la configuración del usuario, la
/// del repositorio, lo que se da por el entorno y los ganchos.
#[test]
fn el_commit_no_depende_de_quien_lo_lanza() {
    let place = Place::with_repo();
    let (work, user) = (place.work(), place.path("usuario"));
    fs::create_dir_all(user.join(".config/git")).unwrap();
    let hostile = "[user]\nname = Otra\nemail = otra@example.com\n[commit]\ngpgSign = true\n\
                   [core]\nautocrlf = true\n[gpg]\nprogram = no-existe\n";
    for file in [".gitconfig", ".config/git/config", "otra"] {
        fs::write(user.join(file), hostile).unwrap();
    }
    // El repositorio también, y además con otra copia de trabajo.
    let worktree = place.path("fuera");
    let worktree = worktree.to_str().unwrap();
    for (key, value) in [
        ("commit.gpgSign", "true"),
        ("gpg.program", "no-existe"),
        ("user.name", "Otra"),
        ("core.worktree", worktree),
        // Es una orden, y git la ejecuta para saber qué ha cambiado.
        ("core.fsmonitor", "echo x > gancho.txt; false"),
    ] {
        place.git(&work, &["config", key, value]);
    }
    fs::write(user.join(".config/git/ignore"), "*.txt\n").unwrap();
    fs::write(user.join(".config/git/attributes"), "* text=auto\n").unwrap();
    for hook in ["pre-commit", "commit-msg", "post-commit"] {
        let hook = work.join(".git/hooks").join(hook);
        fs::create_dir_all(hook.parent().unwrap()).unwrap();
        fs::write(&hook, "#!/bin/sh\necho x > gancho.txt\nexit 1\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    let orders = [
        create("nuevo.txt", "uno\r\ndos\r\n"),
        Order::Commit("x".into()),
    ];
    let finished = place.play_in(&work, orders, |command| {
        command.envs([
            ("HOME", user.as_os_str()),
            ("USERPROFILE", user.as_os_str()),
            ("XDG_CONFIG_HOME", user.join(".config").as_os_str()),
            ("GIT_CONFIG_GLOBAL", user.join("otra").as_os_str()),
            ("GIT_DIR", place.path("fuera").as_os_str()),
            ("GIT_INDEX_FILE", place.path("fuera/index").as_os_str()),
            ("GIT_TRACE", place.path("fuera/traza").as_os_str()),
            ("GIT_AUTHOR_NAME", OsStr::new("Otra")),
            ("GIT_CONFIG_COUNT", OsStr::new("1")),
            ("GIT_CONFIG_KEY_0", OsStr::new("commit.gpgSign")),
            ("GIT_CONFIG_VALUE_0", OsStr::new("true")),
        ]);
    });
    let id = committed(&finished);
    place.git(&work, &["config", "--unset", "core.worktree"]);
    assert_eq!(id, place.git(&work, &["rev-parse", "main"]));
    let said = place.git(&work, &["log", "-1", "--format=%an|%cn|%G?"]);
    assert_eq!(said, "fake-agent|fake-agent|N");
    // Está, con sus saltos de línea.
    let size = place.git(&work, &["cat-file", "-s", "main:nuevo.txt"]);
    assert_eq!(size, "10");
    assert!(!work.join("gancho.txt").exists());
    assert_eq!(files(&place.path("fuera")), []);
}

/// Lo que no se nota en el commit, visto desde git, que aquí es otro `fake-agent`. Sus errores
/// salen en inglés, hable lo que hable quien lo lanza: hay quien los busca por su texto.
#[test]
fn a_git_no_le_llega_ni_el_idioma_ni_el_sistema() {
    let place = Place::new();
    let (scripts, programs) = (place.path("fuera"), place.path("usuario"));
    fake_agent::install(&programs.join(if cfg!(windows) { "git.exe" } else { "git" })).unwrap();
    let names = [
        "LC_ALL",
        "LANGUAGE",
        "GIT_CONFIG_NOSYSTEM",
        "GIT_ATTR_NOSYSTEM",
        "GIT_TERMINAL_PROMPT",
    ];
    let order = Order::Commit("x".into());
    let mut git = vec![Order::Args];
    git.extend(names.map(|name| Order::Env(name.to_owned())));
    git.push(Order::Exit(1));
    // El primer arranque es el suyo, y el segundo, el de git.
    for (name, script) in [
        ("0.txt", Script::from([order.clone()])),
        ("1.txt", git.into()),
    ] {
        fs::write(scripts.join(name), script.to_string()).unwrap();
    }
    let said = place.path("avisos");
    let mut command = command();
    command
        .current_dir(place.work())
        .env("PATH", &programs)
        .env(SCRIPT_VAR, &scripts)
        .env(REPORTS_VAR, &said)
        .envs([("LC_ALL", "es_ES.UTF-8"), ("LANGUAGE", "es")])
        .envs(names[2..].iter().map(|name| (name, "2")));
    assert_failed(&Agent::spawn(command).finish(), &order, "git add --all: ");
    let mut said = reports(&fs::read(said).unwrap()).into_iter();
    let Some(Report::Args(args)) = said.next() else {
        panic!("no dice sus argumentos");
    };
    let args = String::from_utf8(args).unwrap();
    for setting in ["maintenance.auto=false", "gc.auto=0", "core.longpaths=true"] {
        assert!(args.contains(&format!("-c {setting} ")), "{args}");
    }
    let values = [Some("C"), None, Some("1"), Some("1"), Some("0")];
    let expected = names.iter().zip(values).map(|(name, value)| Report::Env {
        name: (*name).to_owned(),
        value: value.map(Into::into),
    });
    assert_eq!(said.collect::<Vec<_>>(), Vec::from_iter(expected));
}

/// Como lo hará en una sesión, y sin tocar la copia de trabajo de al lado.
#[test]
fn en_un_worktree_el_commit_va_a_su_rama() {
    let place = Place::with_repo();
    let work = place.work();
    let tree = place.path("wt");
    let add = ["worktree", "add", "-q", "-b", "otra"];
    place.git(&work, &[&add[..], &[tree.to_str().unwrap()]].concat());
    let before = place.git(&work, &["rev-parse", "main"]);
    let orders = [change("src/a.rs", "dos\n"), Order::Commit("x".into())];
    let id = committed(&place.play_in(&tree, orders, |_| {}));
    assert_eq!(id, place.git(&work, &["rev-parse", "otra"]));
    assert_eq!(before, place.git(&work, &["rev-parse", "main"]));
    assert_eq!(place.git(&work, &["status", "--porcelain"]), "");
    assert_eq!(fs::read(work.join("src/a.rs")).unwrap(), b"uno\n");
}

/// Una carpeta metida en un repositorio no es ese repositorio: podría ser el del propio
/// Termigod.
#[test]
fn si_no_puede_hacer_el_commit_lo_dice_y_no_toca_nada() {
    let place = Place::with_repo();
    let work = place.work();
    let before = place.git(&work, &["rev-parse", "main"]);
    let order = Order::Commit("x".into());
    // Sin nada que guardar.
    assert_failed(&place.play([order.clone()]), &order, "nothing to commit");
    // En una de dentro.
    fs::write(work.join("src/a.rs"), "dos\n").unwrap();
    let finished = place.play_in(&work.join("src"), [order.clone()], |_| {});
    assert_failed(&finished, &order, "not a git repository");
    let status = place.git(&work, &["status", "--porcelain"]);
    assert_eq!(status, " M src/a.rs");
    assert_eq!(before, place.git(&work, &["rev-parse", "main"]));
    // Sin git.
    let finished = place.play_in(&work, [order.clone()], |command| {
        command.env("PATH", place.path("usuario"));
    });
    assert_failed(&finished, &order, "git: ");
    assert!(!contains(&finished.output, b"commit"), "{finished:?}");
}
