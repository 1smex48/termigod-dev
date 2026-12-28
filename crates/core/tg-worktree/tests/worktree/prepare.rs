//! La orden de preparación, que se ejecuta en el shell del sistema.

use std::ffi::OsStr;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use tg_testkit::fake_agent::{self, Order, REPORTS_VAR, Report, SCRIPT_VAR, Script, reports};
use tg_worktree::{
    Created, Error, PrepareEnd, PrepareLimits, RemoveMode, State, TaskSpec, WorktreeProvider,
    Worktrees,
};

use crate::support::{LIMIT, Sandbox, read, task, write};

fn create(worktrees: &Worktrees, repo: &Path, order: &str, stop: &AtomicBool) -> Created {
    let task = TaskSpec {
        prepare: Some(order.to_owned()),
        ..task("x")
    };
    worktrees.create(repo, &task, stop).unwrap()
}

#[test]
fn se_ejecuta_en_la_carpeta_nueva_y_se_ve_lo_que_dice() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let other = repo.join(".git");
    let env = [("GIT_DIR", other.as_os_str())];
    let worktrees = sandbox.worktrees_in(sandbox.root(), &env);
    let never = AtomicBool::new(false);
    let run = |order: &str| {
        let created = create(&worktrees, &repo, order, &never);
        let prepared = created.prepared.as_ref().unwrap();
        (prepared.end.clone(), prepared.output.clone(), created)
    };
    // Con comillas, tildes y las dos salidas. Y un `git` suyo va a esta carpeta, y no a la que
    // diga el entorno de la app.
    let order = "git rev-parse --sq-quote \"un ñandú\"&& echo mal>&2&& git rev-parse --abbrev-ref HEAD&& echo x>hecho";
    let (end, output, created) = run(order);
    assert_eq!(end, PrepareEnd::Done, "{output}");
    let lines: Vec<_> = output.lines().map(str::trim).collect();
    assert_eq!(lines, ["'un ñandú'", "mal", "termigod/x"]);
    assert_eq!(read(&created.id.path, "hecho").trim(), "x");

    // Que falle no deshace nada.
    let (end, _, created) = run("exit 3");
    assert_eq!(end, PrepareEnd::Failed(Some(3)));
    let text = "la orden de preparación ha acabado con el código 3";
    assert_eq!(end.to_string(), text);
    assert_eq!(read(&created.id.path, "a.txt"), "uno\n");
    let listed = worktrees.list(&repo).unwrap();
    assert!(listed.iter().all(|one| one.state == State::Ready));

    // Varias líneas son varias órdenes.
    let (end, output, _) = run("echo uno\n\necho dos\nexit 4\n");
    assert_eq!(end, PrepareEnd::Failed(Some(4)));
    assert_eq!(
        output.split_whitespace().collect::<Vec<_>>(),
        ["uno", "dos"]
    );
    // Y en blanco no es ninguna.
    let created = create(&worktrees, &repo, " \n", &never);
    assert_eq!(created.prepared, None);
    // Lo que escribe no se queda al lado de la carpeta.
    let container = created.id.path.parent().unwrap();
    let is_folder = |entry: fs::DirEntry| entry.file_type().unwrap().is_dir();
    let mut all = fs::read_dir(container).unwrap();
    assert!(all.all(|entry| is_folder(entry.unwrap())));
}

/// `cmd` busca primero en la carpeta en la que está, y ahí manda el repositorio.
#[cfg(windows)]
#[test]
fn un_programa_del_repositorio_no_gana_al_del_path() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let bin = sandbox.folder("bin");
    write(&bin, "npm-de-prueba.cmd", "@echo del usuario\r\n");
    sandbox.commit(&repo, "npm-de-prueba.cmd", "@echo del repositorio\r\n");
    let old = std::env::var_os("PATH").unwrap();
    let path = std::env::join_paths([bin].into_iter().chain(std::env::split_paths(&old)));
    let env = [("PATH", &*path.unwrap())];
    let worktrees = sandbox.worktrees_in(sandbox.root(), &env);
    let created = create(&worktrees, &repo, "npm-de-prueba", &AtomicBool::new(false));
    let output = created.prepared.unwrap().output;
    assert_eq!(output.trim(), "del usuario");
}

/// La biblioteca estándar buscaría `cmd.exe` primero en el `PATH` de la orden.
#[cfg(windows)]
#[test]
fn el_shell_es_el_de_windows() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let bin = sandbox.folder("bin");
    fs::copy(fake_agent::path().unwrap(), bin.join("cmd.exe")).unwrap();
    let old = std::env::var_os("PATH").unwrap();
    let path = std::env::join_paths([bin].into_iter().chain(std::env::split_paths(&old)));
    let env = [("PATH", &*path.unwrap())];
    let worktrees = sandbox.worktrees_in(sandbox.root(), &env);
    let created = create(&worktrees, &repo, "echo hola", &AtomicBool::new(false));
    let prepared = created.prepared.unwrap();
    assert_eq!(
        (prepared.end, prepared.output.trim()),
        (PrepareEnd::Done, "hola")
    );
}

/// Donde va lo que escribe la orden puede quedar algo de una vez que la app murió.
#[test]
fn lo_que_quedo_de_otra_vez_no_estorba() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let first = sandbox.create(&repo, "x");
    let old = first.id.path.with_file_name("x-2.salida");
    fs::write(&old, "de antes").unwrap();
    let worktrees = sandbox.worktrees();
    let created = create(&worktrees, &repo, "echo hola", &AtomicBool::new(false));
    assert_eq!(created.branch, "termigod/x-2");
    assert_eq!(created.prepared.unwrap().output.trim(), "hola");
    assert!(!old.exists());
}

/// Una orden que lanza un hijo y no acaba, y dónde dice quiénes son.
struct Endless {
    sandbox: Sandbox,
    script: fake_agent::ScriptFile,
}

impl Endless {
    fn new(orders: Vec<Order>) -> Self {
        Self {
            sandbox: Sandbox::new(),
            script: Script::from(orders).save_temp().unwrap(),
        }
    }

    fn worktrees(&self, limits: PrepareLimits) -> Worktrees {
        let reports = self.sandbox.path().join("avisos");
        let (script, agent) = (self.script.path(), fake_agent::path().unwrap());
        let env = [
            (SCRIPT_VAR, script.as_os_str()),
            (REPORTS_VAR, reports.as_os_str()),
            // Con comillas en la orden no habría que escaparlo de dos formas.
            ("AGENTE", agent.as_os_str()),
        ];
        let root = self.sandbox.root();
        self.sandbox.worktrees_in(root, &env).with_limits(limits)
    }

    /// Si han arrancado los dos.
    fn has_started(&self) -> bool {
        let text = fs::read(self.sandbox.path().join("avisos")).unwrap_or_default();
        let reports = reports(&text);
        reports.iter().any(|one| matches!(one, Report::Child(_)))
    }
}

const ORDER: &str = if cfg!(windows) {
    "\"%AGENTE%\""
} else {
    "\"$AGENTE\""
};

/// Mientras tanto la carpeta es de quien la crea.
#[test]
fn se_puede_parar() {
    let endless = Endless::new(vec![Order::Child { detached: false }, Order::Hang]);
    let repo = endless.sandbox.repo();
    let worktrees = endless.worktrees(PrepareLimits::default());
    let stop = AtomicBool::new(false);
    let created = thread::scope(|scope| {
        let creating = scope.spawn(|| create(&worktrees, &repo, ORDER, &stop));
        let start = Instant::now();
        while !endless.has_started() {
            assert!(start.elapsed() < LIMIT && !creating.is_finished());
            thread::sleep(Duration::from_millis(20));
        }
        let other = endless.sandbox.worktrees();
        let listed = other.list(&repo).unwrap();
        assert_eq!(listed[0].state, State::Busy);
        let error = other.remove(&listed[0].id, &RemoveMode::Safe).unwrap_err();
        assert!(matches!(error, Error::InUse(_)), "{error:?}");
        assert!(other.take(&listed[0].id).is_err());
        stop.store(true, Ordering::Relaxed);
        creating.join().unwrap()
    });
    assert_eq!(created.prepared.unwrap().end, PrepareEnd::Stopped);
    drop(created.in_use);
    // En Windows, un programa vivo con esta carpeta abierta no dejaría quitarla.
    let removed = endless.sandbox.worktrees();
    removed.remove(&created.id, &RemoveMode::Safe).unwrap();
}

/// Acabar de crear una borra un archivo que git lee al crear otra: también va por turnos.
#[test]
fn al_acabar_se_espera_a_la_otra_app() {
    let endless = Endless::new(vec![Order::Child { detached: false }, Order::Hang]);
    let repo = endless.sandbox.repo();
    let worktrees = endless.worktrees(PrepareLimits::default());
    let stop = AtomicBool::new(false);
    let locked = repo.join(".git/worktrees/x/locked");
    thread::scope(|scope| {
        let creating = scope.spawn(|| create(&worktrees, &repo, ORDER, &stop));
        let start = Instant::now();
        while !endless.has_started() {
            assert!(start.elapsed() < LIMIT && !creating.is_finished());
            thread::sleep(Duration::from_millis(20));
        }
        let listed = endless.sandbox.worktrees().list(&repo).unwrap();
        let container = listed[0].id.path.parent().unwrap().file_name().unwrap();
        let turn = endless.sandbox.root().join(".uso").join(container);
        let turn = fs::File::open(turn).unwrap();
        turn.lock().unwrap();
        stop.store(true, Ordering::Relaxed);
        thread::sleep(Duration::from_millis(700));
        assert!(locked.exists() && !creating.is_finished());
        turn.unlock().unwrap();
        creating.join().unwrap();
    });
    assert!(!locked.exists());
}

#[test]
fn tiene_un_plazo_y_un_tope() {
    let endless = Endless::new(vec![Order::Write("algo".into()), Order::Hang]);
    let repo = endless.sandbox.repo();
    let never = AtomicBool::new(false);
    let limits = PrepareLimits {
        time: Duration::from_millis(500),
        ..PrepareLimits::default()
    };
    let created = create(&endless.worktrees(limits), &repo, ORDER, &never);
    let end = created.prepared.unwrap().end;
    assert_eq!(end, PrepareEnd::TimedOut(limits.time));

    let endless = Endless::new(vec![Order::Flood(1), Order::Hang]);
    let repo = endless.sandbox.repo();
    let limits = PrepareLimits {
        time: LIMIT,
        output: 100_000,
    };
    let created = create(&endless.worktrees(limits), &repo, ORDER, &never);
    let prepared = created.prepared.unwrap();
    assert_eq!(prepared.end, PrepareEnd::TooMuchOutput(limits.output));
    // Lo último, y no todo.
    assert_eq!(prepared.output.len(), 64 * 1024);
}

/// Parado antes de empezar, la carpeta se queda y la orden no se ejecuta.
#[test]
fn parada_antes_no_se_ejecuta() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    write(&repo, ".env", "");
    write(&repo, ".worktreeinclude", ".env\n");
    let worktrees = sandbox.worktrees();
    let created = create(&worktrees, &repo, "echo x>hecho", &AtomicBool::new(true));
    assert_eq!(created.prepared.unwrap().end, PrepareEnd::Stopped);
    assert_eq!(created.warnings.len(), 1);
    assert!(!created.id.path.join("hecho").exists());
    assert!(!created.id.path.join(OsStr::new(".env")).exists());
}

/// Lo que dice el aviso que hay que poner para que los archivos pasen por el filtro.
#[test]
fn con_la_orden_del_aviso_los_filtros_se_aplican() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    for key in ["clean", "smudge"] {
        let filter = format!("filter.girar.{key}");
        sandbox.run(&repo, &["config", &filter, "tr a-z n-za-m"]);
    }
    write(&repo, ".gitattributes", "*.txt filter=girar\n");
    sandbox.commit(&repo, "b.txt", "hola\n");
    let never = AtomicBool::new(false);
    let worktrees = sandbox.worktrees();
    let created = create(&worktrees, &repo, "", &never);
    assert_eq!(read(&created.id.path, "b.txt"), "ubyn\n");
    let warning = created.warnings[0].to_string();
    let order = warning.split('`').nth(1).unwrap();
    let created = create(&worktrees, &repo, order, &never);
    assert_eq!(created.prepared.unwrap().end, PrepareEnd::Done);
    assert_eq!(read(&created.id.path, "b.txt"), "hola\n");
}
