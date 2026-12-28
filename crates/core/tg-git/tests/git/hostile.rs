//! Repositorios ajenos, que intentan que preguntarles algo ejecute un programa suyo.
//!
//! Cada trampa se prueba después con un git corriente, sin haber tocado nada: si no
//! saltara, el test no probaría nada.

use std::cell::Cell;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::{Duration, SystemTime};

use tg_git::{Base, DiffOptions, Error, Git, LeftOutReason, NewWorktree, Skipped, Snapshot};

use crate::support::{Sandbox, for_shell, write, write_script};

/// Un repositorio con algo que mirar en `a.txt`, y dónde apuntan las trampas.
struct Trap {
    sandbox: Sandbox,
    repo: PathBuf,
    marks: PathBuf,
    /// La fecha del último archivo, en segundos.
    date: Cell<u64>,
}

impl Trap {
    fn new() -> Self {
        let sandbox = Sandbox::new();
        let repo = sandbox.repo("repo");
        sandbox.commit(&repo, ".gitattributes", "*.txt filter=malo diff=malo\n");
        let marks = sandbox.path().join("marcas");
        Self {
            sandbox,
            repo,
            marks,
            date: Cell::new(1 << 30),
        }
    }

    /// Una orden que deja una marca y copia su entrada, como un filtro.
    fn order(&self, name: &str) -> String {
        format!("echo {name} >> '{}'; cat", for_shell(&self.marks))
    }

    fn config(&self, key: &str, value: &str) {
        self.sandbox.run(&self.repo, &["config", key, value]);
    }

    /// Le pone a un archivo una fecha que no ha tenido nunca, para que git tenga que
    /// mirar lo de dentro.
    fn touch(&self, file: &Path) {
        self.date.set(self.date.get() + 1);
        let date = SystemTime::UNIX_EPOCH + Duration::from_secs(self.date.get());
        let file = fs::File::options().write(true).open(file).unwrap();
        file.set_modified(date).unwrap();
    }

    /// Las marcas que hay, y las quita.
    fn take_marks(&self) -> String {
        let marks = fs::read_to_string(&self.marks).unwrap_or_default();
        let _ = fs::remove_file(&self.marks);
        marks
    }

    /// Hace todas las consultas, contesten lo que contesten, y no se ejecuta nada. Las órdenes
    /// que escriben están en `adding_runs_nothing`, porque son más lentas.
    #[track_caller]
    fn nothing_runs(&self) {
        let (git, dir) = (self.sandbox.git(), &self.repo);
        let _ = git.root(dir);
        let _ = git.head(dir);
        let _ = git.changes(dir);
        let _ = git.worktrees(dir);
        let _ = git.branches(dir);
        let _ = git.distance(dir, Base::Upstream);
        let _ = git.distance(dir, Base::Ref("refs/heads/vieja"));
        let _ = git.leftovers(dir);
        let _ = git.specials(dir);
        let _ = git.files(dir);
        let _ = git.check_files(dir);
        let _ = git.private(dir);
        let _ = git.is_in_a_ref(dir, &"0".repeat(40));
        let _ = git.ignored_matching(dir, &dir.join(".gitattributes"));
        let _ = git.own_filters(dir);
        assert_eq!(self.take_marks(), "");
        // Con algo nuevo, para que haya que guardarlo. Lo demás está sin tocar.
        write(dir, "solo para la foto.txt", "nuevo\n");
        let _ = self.photo(&git);
        fs::remove_file(dir.join("solo para la foto.txt")).unwrap();
        assert_eq!(self.take_marks(), "", "al sacar una foto");
    }

    /// Saca una foto en un almacén nuevo, y pregunta todo lo que se puede preguntar con ella.
    fn photo(&self, git: &Git) -> Result<Snapshot, Error> {
        self.date.set(self.date.get() + 1);
        let folder = format!("almacén {}", self.date.get());
        let store = git.store(&self.repo, &self.sandbox.path().join(folder))?;
        let base = git.merge_base(&store, Some("refs/heads/vieja"), None);
        let photo = git.snapshot(&store, &AtomicBool::new(false));
        let empty = store.empty_tree();
        let head = git.head_tree(&store);
        // Con una basta: se pregunta desde el almacén, sin la configuración del repositorio.
        let taken = photo.as_ref().ok().map(|photo| photo.tree.clone());
        if let Some(tree) = taken.or(base.ok().flatten()).or(head.ok()) {
            let _ = git.diff(&empty, &tree, &DiffOptions::default());
            let _ = git.differences(&empty, &tree);
            let _ = git.read(&tree, Path::new("a.txt"));
        }
        photo
    }

    /// Crea un worktree, si se puede, y lo quita. Da lo que git se ha saltado.
    #[track_caller]
    fn adding_runs_nothing(&self) -> Option<Skipped> {
        let (git, dir) = (self.sandbox.git(), &self.repo);
        self.date.set(self.date.get() + 1);
        let name = format!("w{}", self.date.get());
        let path = self.sandbox.path().join(&name);
        let start = git.head(dir).ok()?.commit?;
        let new = NewWorktree {
            path: &path,
            branch: &format!("termigod/{name}"),
            start: Some(&start),
            reason: "a medias",
        };
        let is_added = git.add_worktree(dir, &new).is_ok();
        let skipped = git.fill_worktree(&path).ok();
        assert_eq!(self.take_marks(), "", "al crearlo");
        if !is_added {
            return None;
        }
        git.unlock_worktree(dir, &path).unwrap();
        if skipped.is_some() {
            // Para que git tenga que mirar lo de dentro.
            self.touch(&path.join("a.txt"));
        }
        git.remove_worktree(dir, &path, skipped.is_none()).unwrap();
        assert_eq!(self.take_marks(), "", "al quitarlo");
        assert!(!path.exists());
        skipped
    }

    /// Crear un worktree con un git corriente.
    fn add_plainly(&self) -> String {
        self.date.set(self.date.get() + 1);
        let name = format!("w{}", self.date.get());
        let path = self.sandbox.path().join(&name);
        let args = ["worktree", "add", "-q", "-b", &format!("termigod/{name}")];
        let mut command = self.sandbox.command(&self.repo, &args);
        command.arg(path).stdin(Stdio::null()).output().unwrap();
        self.take_marks()
    }

    /// La trampa `name` no salta con ninguna consulta, y sí con un git corriente.
    #[track_caller]
    fn is_avoided(&self, args: &[&str], name: &str) {
        self.touch(&self.repo.join("a.txt"));
        self.nothing_runs();
        let mut command = self.sandbox.command(&self.repo, args);
        // Puede fallar: el programa no contesta lo que git espera.
        command.stdin(Stdio::null()).output().unwrap();
        let marks = self.take_marks();
        assert!(marks.contains(name), "«{name}» no salta: {marks:?}");
    }
}

const STATUS: [&str; 2] = ["status", "--porcelain"];

/// Prueba lo mismo con cada uno, todos a la vez: son muchos programas.
fn at_once<const N: usize>(all: [&str; N], test: impl Fn(&str) + Sync) {
    let test = &test;
    thread::scope(|scope| {
        for one in all {
            scope.spawn(move || test(one));
        }
    });
}

#[test]
fn ni_fsmonitor_ni_los_ganchos() {
    let trap = Trap::new();
    let hooks = trap.sandbox.folder("ganchos");
    let hook = format!("{} </dev/null", trap.order("gancho"));
    write_script(&hooks, "post-index-change", &hook);
    trap.config("core.hooksPath", &for_shell(&hooks));
    trap.is_avoided(&STATUS, "gancho");
    trap.config("core.fsmonitor", &trap.order("fsmonitor"));
    trap.is_avoided(&STATUS, "fsmonitor");
    trap.adding_runs_nothing().unwrap();
}

/// Las que git no usa en ninguna de estas consultas. Si una versión nueva lo hiciera,
/// se vería aquí.
#[test]
fn ni_lo_demas_que_puede_llevar_una_orden() {
    let trap = Trap::new();
    for key in [
        "core.alternateRefsCommand",
        "core.askPass",
        "core.editor",
        "core.gitProxy",
        "core.pager",
        "core.sshCommand",
        "credential.helper",
        "diff.external",
        "diff.malo.command",
        "diff.malo.textconv",
        "gpg.program",
        "hook.malo.command",
        "pager.status",
        "pager.worktree",
    ] {
        trap.config(key, &trap.order(key));
    }
    trap.config("hook.malo.event", "post-index-change");
    for command in ["config", "for-each-ref", "rev-list", "rev-parse", "status"] {
        let order = format!("!{}", trap.order("alias"));
        trap.config(&format!("alias.{command}"), &order);
    }
    // Una sí la usa otra orden, con el archivo cambiado: están bien puestas.
    write(&trap.repo, "a.txt", "otra cosa\n");
    trap.is_avoided(&["diff"], "diff.malo.command");
    trap.adding_runs_nothing().unwrap();
}

#[test]
fn ni_los_filtros() {
    at_once(["clean", "process"], |key| {
        let trap = Trap::new();
        trap.config(&format!("filter.malo.{key}"), &trap.order(key));
        trap.config("filter.malo.required", "true");
        trap.touch(&trap.repo.join("a.txt"));
        // Y sin él se puede preguntar: el archivo es el mismo.
        assert_eq!(trap.sandbox.git().changes(&trap.repo).unwrap(), []);
        trap.is_avoided(&STATUS, key);
        trap.adding_runs_nothing().unwrap();
    });
}

/// Con todo puesto a la vez, y con algo que guardar en cada sitio. La foto sale: que no se ejecute
/// nada porque ha fallado antes no probaría nada.
#[test]
fn sacar_una_foto_tampoco_ejecuta_nada() {
    let trap = Trap::new();
    trap.sandbox.commit(&trap.repo, "b.md", "uno\n");
    trap.sandbox.run(&trap.repo, &["branch", "vieja"]);
    let hooks = trap.sandbox.folder("ganchos");
    let hook = |name| format!("{} </dev/null", trap.order(name));
    write_script(&hooks, "post-index-change", &hook("carpeta"));
    trap.config("core.hooksPath", &for_shell(&hooks));
    trap.config("hook.mío.event", "post-index-change");
    trap.config("hook.mío.command", &hook("config"));
    trap.config("filter.malo.clean", &trap.order("filtro"));
    trap.config("diff.malo.textconv", &trap.order("textconv"));
    trap.config("diff.malo.command", &trap.order("programa"));
    trap.take_marks();
    write(&trap.repo, "a.txt", "dos\n");
    write(&trap.repo, "b.md", "dos\n");
    write(&trap.repo, "nuevo.md", "tres\n");
    for fsmonitor in [false, true] {
        if fsmonitor {
            trap.config("core.fsmonitor", &trap.order("fsmonitor"));
        }
        let photo = trap.photo(&trap.sandbox.git()).unwrap();
        assert_eq!(trap.take_marks(), "");
        assert_eq!(photo.left_out.len(), 1);
        assert_eq!(photo.left_out[0].path, Path::new("a.txt"));
    }
    // Las mismas órdenes, con un git corriente.
    for args in [&["add", "-A"][..], &["diff", "--cached"], &["status"]] {
        let mut command = trap.sandbox.command(&trap.repo, args);
        command.stdin(Stdio::null()).output().unwrap();
    }
    let marks = trap.take_marks();
    for name in ["carpeta", "config", "filtro", "programa", "fsmonitor"] {
        assert!(marks.contains(name), "«{name}» no salta: {marks:?}");
    }
}

/// El nombre lo pone quien hace el repositorio.
#[test]
fn ni_un_filtro_con_un_nombre_raro() {
    at_once(["a=b", "a.b.clean", "Ñu\u{1f600}", "-c", "a\"b"], |name| {
        let trap = Trap::new();
        let attributes = format!("*.txt filter={name}\n");
        write(&trap.repo, ".gitattributes", &attributes);
        trap.config(&format!("filter.{name}.clean"), &trap.order("filtro"));
        trap.is_avoided(&STATUS, "filtro");
    });
}

/// Todos los ganchos que conoce git, en su carpeta y en la configuración. Lo segundo es nuevo,
/// y un git más antiguo no lo hace.
#[test]
fn al_crear_un_worktree_tampoco_los_ganchos() {
    let trap = Trap::new();
    let hooks = trap.sandbox.folder("ganchos");
    let all = [
        "applypatch-msg",
        "commit-msg",
        "post-applypatch",
        "post-checkout",
        "post-commit",
        "post-index-change",
        "post-merge",
        "post-rewrite",
        "pre-applypatch",
        "pre-auto-gc",
        "pre-commit",
        "pre-merge-commit",
        "pre-rebase",
        "prepare-commit-msg",
        "reference-transaction",
    ];
    for name in all {
        // Sin copiar su entrada: git leería lo que dijeran.
        let mark = |from| format!("echo {from}:{name} >> '{}'", for_shell(&trap.marks));
        write_script(&hooks, name, &mark("carpeta"));
        let key = format!("hook.mío.{name}");
        trap.config(&format!("{key}.command"), &mark("config"));
        trap.config(&format!("{key}.event"), name);
    }
    trap.config("core.hooksPath", &for_shell(&hooks));
    // Prepararlo ya los ha hecho saltar.
    trap.take_marks();
    let skipped = trap.adding_runs_nothing().unwrap();
    assert!(skipped.hook);
    let marks = trap.add_plainly();
    for name in [
        "post-checkout",
        "post-index-change",
        "reference-transaction",
    ] {
        assert!(
            marks.contains(&format!("carpeta:{name}")),
            "{name}: {marks}"
        );
    }
}

/// El que pone Git LFS en todos sus repositorios no hace falta decirlo.
#[test]
fn se_dice_si_habia_un_gancho_que_no_sea_el_de_git_lfs() {
    let trap = Trap::new();
    let hooks = trap.repo.join(".git").join("hooks");
    let is_told = || trap.adding_runs_nothing().unwrap().hook;
    let _ = fs::remove_file(hooks.join("post-checkout"));
    assert!(!is_told());
    write_script(&hooks, "post-checkout", "git lfs post-checkout \"$@\"");
    assert!(!is_told());
    write_script(&hooks, "post-checkout", &trap.order("gancho"));
    assert!(is_told());
    // Con `husky` es una ruta que se cuenta desde cada carpeta, y en la nueva no está.
    trap.config("core.hooksPath", ".husky/_");
    write_script(
        &trap.repo.join(".husky/_"),
        "post-checkout",
        &trap.order("husky"),
    );
    assert!(!is_told());
    trap.sandbox.commit(&trap.repo, "b.txt", "");
    trap.take_marks();
    assert!(is_told());
}

#[test]
fn al_crear_un_worktree_tampoco_los_filtros() {
    for key in ["smudge", "process"] {
        let trap = Trap::new();
        trap.config(&format!("filter.malo.{key}"), &trap.order(key));
        trap.config("filter.malo.required", "true");
        trap.config("filter.sin-usar.smudge", &trap.order(key));
        let skipped = trap.adding_runs_nothing().unwrap();
        assert_eq!(skipped.filters, ["malo"]);
        assert!(trap.add_plainly().contains(key));
    }
    // Un nombre que git no sabe buscar se dice sin mirarlo.
    let trap = Trap::new();
    trap.config("filter.Ñu a.smudge", &trap.order("smudge"));
    let skipped = trap.adding_runs_nothing().unwrap();
    assert_eq!(
        skipped,
        Skipped {
            hook: false,
            filters: vec!["Ñu a".to_owned()]
        }
    );
}

/// Un trozo de la configuración que solo cuenta en la carpeta nueva, o en su rama: desde el
/// repositorio no se ve.
#[test]
fn ni_lo_que_solo_esta_en_la_configuracion_de_la_carpeta_nueva() {
    for condition in ["gitdir:**/worktrees/**", "onbranch:termigod/**"] {
        let trap = Trap::new();
        let git = |args: &[&str]| trap.sandbox.run(&trap.repo, args);
        let order = trap.order("escondido");
        for (key, value) in [
            ("filter.malo.smudge", order.as_str()),
            ("filter.malo.clean", order.as_str()),
            ("hook.mío.command", order.as_str()),
            ("hook.mío.event", "post-checkout"),
            ("hook.mío.event", "post-index-change"),
            ("hook.mío.event", "reference-transaction"),
            ("core.fsmonitor", order.as_str()),
        ] {
            git(&["config", "-f", ".git/otra", "--add", key, value]);
        }
        trap.config(&format!("includeIf.{condition}.path"), "otra");
        assert!(!git(&["config", "--list"]).contains("escondido"));
        let skipped = trap.adding_runs_nothing().unwrap();
        assert!(skipped.hook);
        assert_eq!(skipped.filters, ["malo"]);
        assert!(trap.add_plainly().contains("escondido"), "{condition}");
    }
}

/// Al sacar un archivo que no tiene, Git LFS se lo pide al remoto con los programas que diga
/// el repositorio. Hace de él un guion que hace lo mismo.
#[test]
fn ni_lo_que_ejecuta_git_lfs_para_bajar_un_archivo() {
    let trap = Trap::new();
    write(&trap.repo, ".gitattributes", "*.txt filter=lfs\n");
    trap.sandbox.commit(&trap.repo, "b.txt", "dos\n");
    let bin = trap.sandbox.folder("bin");
    let lfs = "[ -n \"$GIT_LFS_SKIP_SMUDGE\" ] || sh -c \"$(git config core.sshCommand)\"\ncat";
    write_script(&bin, "lfs-de-mentira", lfs);
    let global = trap.sandbox.path().join("global");
    let args = [
        "config",
        "-f",
        global.to_str().unwrap(),
        "filter.lfs.smudge",
        "lfs-de-mentira",
    ];
    trap.sandbox.run(&trap.repo, &args);
    let old = std::env::var_os("PATH").unwrap();
    let path = [bin].into_iter().chain(std::env::split_paths(&old));
    let path = std::env::join_paths(path).unwrap();
    let env = [
        ("GIT_CONFIG_GLOBAL", global.as_os_str()),
        ("PATH", path.as_os_str()),
    ];
    trap.config("core.sshCommand", &trap.order("ssh"));
    let git = Git::find(trap.sandbox.env(&env)).unwrap();
    let start = git.head(&trap.repo).unwrap().commit.unwrap();
    let path = trap.sandbox.path().join("w");
    let new = NewWorktree {
        path: &path,
        branch: "w",
        start: Some(&start),
        reason: "a medias",
    };
    git.add_worktree(&trap.repo, &new).unwrap();
    assert_eq!(git.fill_worktree(&path).unwrap().filters, ["lfs"]);
    assert_eq!(fs::read_to_string(path.join("b.txt")).unwrap(), "dos\n");
    assert_eq!(trap.take_marks(), "");
    let other = trap.sandbox.path().join("otro");
    let mut command = trap.sandbox.command(&trap.repo, &["worktree", "add", "-q"]);
    command
        .arg(other)
        .envs(env)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(trap.take_marks().contains("ssh"));
}

/// La configuración del repositorio puede estar en más de un archivo.
#[test]
fn ni_un_filtro_de_otro_archivo() {
    let trap = Trap::new();
    let git = |args: &[&str]| trap.sandbox.run(&trap.repo, args);
    let order = trap.order("incluido");
    git(&["config", "-f", "otra", "filter.malo.clean", &order]);
    trap.config("include.path", "../otra");
    trap.is_avoided(&STATUS, "incluido");

    trap.config("include.path", "../no-está");
    trap.config("core.repositoryFormatVersion", "1");
    trap.config("extensions.worktreeConfig", "true");
    let order = trap.order("de-worktree");
    git(&["config", "--worktree", "filter.malo.clean", &order]);
    trap.is_avoided(&STATUS, "de-worktree");
    // Se copia al worktree nuevo.
    trap.adding_runs_nothing().unwrap();
}

/// El suyo sí: lo instaló él, como el de Git LFS, y sin él saldrían cambios que no hay.
#[test]
fn el_filtro_del_usuario_se_usa() {
    let trap = Trap::new();
    let global = trap.sandbox.path().join("global");
    let file = global.to_str().unwrap();
    // Dé lo que dé el archivo, guarda «uno», que es lo que hay en el commit.
    let order = format!("echo usuario >> '{}'; echo uno", for_shell(&trap.marks));
    let args = ["config", "-f", file, "filter.malo.clean", &order];
    trap.sandbox.run(&trap.repo, &args);
    write(&trap.repo, "a.txt", "dos\n");
    let env = [("GIT_CONFIG_GLOBAL", global.as_os_str())];
    let git = Git::find(trap.sandbox.env(&env)).unwrap();
    assert_eq!(git.changes(&trap.repo).unwrap(), []);
    assert!(trap.take_marks().contains("usuario"));
    let photo = trap.photo(&git).unwrap();
    assert_eq!(photo.left_out, []);
    let committed = trap.sandbox.run(&trap.repo, &["rev-parse", "HEAD^{tree}"]);
    assert_eq!(photo.tree.id(), committed.trim());
    assert!(trap.take_marks().contains("usuario"));
    // Si el repositorio lo cambia por otro, ninguno de los dos.
    trap.config("filter.malo.clean", &trap.order("cambiado"));
    assert_eq!(git.changes(&trap.repo).unwrap().len(), 1);
    let photo = trap.photo(&git).unwrap();
    assert_eq!(
        photo.left_out[0].reason,
        LeftOutReason::Filtered("malo".to_owned())
    );
    assert_eq!(trap.take_marks(), "");
}

/// Git LFS es un filtro del usuario, y sus extensiones son programas que ejecuta él al
/// limpiar un archivo. Las lee también de la configuración del repositorio, línea a
/// línea de `git config -l`: vale una metida en el valor de cualquier otra clave.
///
/// Hace de Git LFS un guion que las lee igual, porque el de verdad puede no estar.
#[test]
fn ni_las_extensiones_de_git_lfs() {
    let plain = "lfs.extension.malo.clean";
    let upper = "lfs.EXTENSION.malo.clean";
    let hidden = "otra.clave";
    for key in [plain, upper, hidden] {
        let trap = Trap::new();
        let bin = trap.sandbox.folder("bin");
        let read = "git config -l | sed -n 's/^lfs\\.[eE][^.]*\\.malo\\.clean=//p'";
        let lfs = format!("order=$({read})\n[ -z \"$order\" ] || exec sh -c \"$order\"\ncat");
        write_script(&bin, "lfs-de-mentira", &lfs);
        let global = trap.sandbox.path().join("global");
        let args = ["config", "-f", global.to_str().unwrap()];
        let filter = ["filter.malo.clean", "lfs-de-mentira"];
        trap.sandbox
            .run(&trap.repo, &[&args[..], &filter[..]].concat());
        let old = std::env::var_os("PATH").unwrap();
        let path = [bin].into_iter().chain(std::env::split_paths(&old));
        let path = std::env::join_paths(path).unwrap();
        let env = [
            ("GIT_CONFIG_GLOBAL", global.as_os_str()),
            ("PATH", path.as_os_str()),
        ];
        let git = Git::find(trap.sandbox.env(&env)).unwrap();
        let mark = trap.order("extensión");
        let value = if key == hidden {
            format!("nada\n{plain}={mark}")
        } else {
            mark
        };
        let a = trap.repo.join("a.txt");

        // Sin ninguna, el filtro del usuario se usa.
        trap.touch(&a);
        assert_eq!(git.changes(&trap.repo).unwrap(), []);
        trap.config(key, &value);
        trap.touch(&a);
        assert_eq!(git.changes(&trap.repo).unwrap(), [], "{key}");
        assert_eq!(trap.take_marks(), "", "{key}");
        // Sin ese filtro no se sabe qué ha cambiado.
        write(&trap.repo, "a.txt", "otra cosa\n");
        let photo = trap.photo(&git).unwrap();
        assert_eq!(
            photo.left_out[0].reason,
            LeftOutReason::Filtered("malo".to_owned())
        );
        assert_eq!(git.own_filters(&trap.repo).unwrap(), ["malo"]);
        assert_eq!(trap.take_marks(), "", "{key}");
        write(&trap.repo, "a.txt", "uno\n");
        // Y con un git corriente salta.
        let mut command = trap.sandbox.command(&trap.repo, &STATUS);
        command.envs(env).stdin(Stdio::null()).output().unwrap();
        assert!(trap.take_marks().contains("extensión"), "{key}");
    }
}

/// `npm run` pone en el `PATH` una carpeta del repositorio, y ahí busca git los programas
/// de los filtros del usuario.
#[test]
fn el_filtro_del_usuario_no_se_busca_en_el_repositorio() {
    let trap = Trap::new();
    let ours = trap.repo.join("node_modules").join(".bin");
    let users = trap.sandbox.folder("bin");
    for (folder, name) in [(&ours, "suyo"), (&users, "usuario")] {
        write_script(folder, "filtro-de-prueba", &trap.order(name));
    }
    let global = trap.sandbox.path().join("global");
    write(
        trap.sandbox.path(),
        "global",
        "[filter \"malo\"]\n\tclean = filtro-de-prueba\n",
    );
    let old = std::env::var_os("PATH").unwrap();
    let path = [ours, users].into_iter().chain(std::env::split_paths(&old));
    let path = std::env::join_paths(path).unwrap();
    let env = [
        ("GIT_CONFIG_GLOBAL", global.as_os_str()),
        ("PATH", path.as_os_str()),
    ];
    let git = Git::find(trap.sandbox.env(&env)).unwrap();
    trap.touch(&trap.repo.join("a.txt"));
    git.changes(&trap.repo).unwrap();
    assert_eq!(trap.take_marks().trim(), "usuario");
    trap.touch(&trap.repo.join("a.txt"));
    let mut command = trap.sandbox.command(&trap.repo, &STATUS);
    command.envs(env).stdin(Stdio::null()).output().unwrap();
    assert_eq!(trap.take_marks().trim(), "suyo");
}

/// A un clon parcial le pueden faltar objetos, y git los pide al remoto en cuanto le
/// hace falta uno: con `ssh`, que es el programa que diga el repositorio.
#[test]
fn no_se_pide_nada_al_remoto() {
    let trap = Trap::new();
    let git = |args: &[&str]| trap.sandbox.run(&trap.repo, args);
    git(&["branch", "vieja"]);
    trap.sandbox.commit(&trap.repo, "b.txt", "dos\n");
    // Sin esto, el árbol que falta no hace falta.
    write(&trap.repo, "c.txt", "");
    git(&["add", "c.txt"]);
    let ids = ["HEAD^{tree}", "HEAD"].map(|name| git(&["rev-parse", name]));
    for (key, value) in [
        ("core.repositoryFormatVersion", "1"),
        ("extensions.partialClone", "origin"),
        ("remote.origin.promisor", "true"),
        ("remote.origin.url", "ssh://nadie@localhost/nada"),
        ("core.sshCommand", &trap.order("ssh")),
    ] {
        trap.config(key, value);
    }
    for id in ids {
        let (folder, file) = id.trim().split_at(2);
        let object = trap.repo.join(".git/objects").join(folder).join(file);
        fs::rename(object, trap.sandbox.path().join(file)).unwrap();
        trap.is_avoided(&STATUS, "ssh");
        // No se puede crear, y tampoco se pide.
        assert_eq!(trap.adding_runs_nothing(), None);
    }
    trap.is_avoided(&["rev-list", "HEAD...vieja"], "ssh");
    // Saber la rama y su commit no necesita el objeto.
    let head = trap.sandbox.git().head(&trap.repo).unwrap();
    assert_eq!(head.branch.as_deref(), Some("main"));
    assert!(head.commit.is_some());
}

/// Dentro de un submódulo hay otra configuración, y otros filtros.
#[test]
fn ni_lo_que_traiga_un_submodulo() {
    let trap = Trap::new();
    let module = trap.sandbox.repo("módulo");
    let attributes = "*.txt filter=sub\n";
    trap.sandbox.commit(&module, ".gitattributes", attributes);
    trap.sandbox.add_submodule(&trap.repo, &module);
    let sub = trap.repo.join("sub");
    let order = trap.order("submódulo");
    trap.sandbox
        .run(&sub, &["config", "filter.sub.clean", &order]);
    trap.touch(&sub.join("a.txt"));
    trap.is_avoided(&STATUS, "submódulo");
    // Y con el submódulo en otro commit, que eso sí se guarda.
    trap.sandbox.commit(&sub, "b.txt", "dos\n");
    trap.touch(&sub.join("a.txt"));
    trap.take_marks();
    let photo = trap.photo(&trap.sandbox.git()).unwrap();
    assert_eq!(trap.take_marks(), "");
    assert_eq!((photo.left_out.len(), photo.submodules.len()), (0, 1));
    trap.sandbox.run(&trap.repo, &["add", "sub"]);
    trap.sandbox.run(&trap.repo, &["commit", "-q", "-m", "sub"]);
    trap.take_marks();
    trap.adding_runs_nothing().unwrap();
}

/// Un git lanzado desde un gancho, o un terminal en el que alguien las puso, deja
/// variables que apuntan a otro repositorio o que ejecutan algo.
#[test]
fn las_variables_de_git_heredadas_no_cuentan() {
    let trap = Trap::new();
    let other = trap.sandbox.repo("otro");
    trap.sandbox.run(&other, &["checkout", "-q", "-b", "otra"]);
    let git_dir = other.join(".git");
    let trace = trap.sandbox.path().join("traza");
    let order = trap.order("heredada");
    let env = [
        ("GIT_DIR", git_dir.as_os_str()),
        ("GIT_WORK_TREE", other.as_os_str()),
        ("GIT_INDEX_FILE", trace.as_os_str()),
        ("GIT_TRACE", trace.as_os_str()),
        ("GIT_CONFIG_COUNT", OsStr::new("1")),
        ("GIT_CONFIG_KEY_0", OsStr::new("core.fsmonitor")),
        ("GIT_CONFIG_VALUE_0", OsStr::new(&order)),
        ("GIT_CONFIG_PARAMETERS", OsStr::new("'core.bare'='true'")),
        ("GIT_OPTIONAL_LOCKS", OsStr::new("1")),
    ];
    let git = Git::find(trap.sandbox.env(&env)).unwrap();
    assert_eq!(git.root(&trap.repo).unwrap(), trap.repo);
    assert_eq!(
        git.head(&trap.repo).unwrap().branch.as_deref(),
        Some("main")
    );
    assert_eq!(git.changes(&trap.repo).unwrap(), []);
    assert_eq!(trap.take_marks(), "");
    assert!(!trace.exists());
}
