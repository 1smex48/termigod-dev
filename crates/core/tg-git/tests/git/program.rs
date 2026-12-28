//! Qué git se ejecuta, y qué pasa cuando no va bien. Hace de git `fake-agent`.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use tg_git::{Error, ErrorKind, Git, Limits};
use tg_testkit::fake_agent::{
    self, Order, REPORTS_VAR, Report, SCRIPT_VAR, Script, ScriptFile, reports,
};

use crate::support::{LIMIT, Sandbox, link_folder};

const FILE_NAME: &str = if cfg!(windows) { "git.exe" } else { "git" };

/// Pone en `folder` un git de mentira.
pub fn install(folder: &Path) {
    fs::create_dir_all(folder).unwrap();
    let (from, to) = (fake_agent::path().unwrap(), folder.join(FILE_NAME));
    #[cfg(windows)]
    fs::copy(from, to).map(drop).unwrap();
    // Un enlace, porque Linux no ejecuta un archivo que alguien acaba de escribir si
    // otro hilo lanza un programa a la vez.
    #[cfg(unix)]
    std::os::unix::fs::symlink(from, to).unwrap();
}

/// Un git de mentira que hace lo que dice un guion a todo lo que se le pregunte.
struct Fake {
    sandbox: Sandbox,
    script: ScriptFile,
}

impl Fake {
    fn new(orders: impl Into<Vec<Order>>) -> Self {
        let sandbox = Sandbox::new();
        install(&sandbox.path().join("bin"));
        let script = Script::from(orders).save_temp().unwrap();
        Self { sandbox, script }
    }

    fn reports_file(&self) -> PathBuf {
        self.sandbox.path().join("avisos")
    }

    fn git(&self, limits: Limits) -> Git {
        let bin = self.sandbox.path().join("bin");
        let (script, reports) = (self.script.path(), self.reports_file());
        let env = [
            ("PATH", bin.as_os_str()),
            (SCRIPT_VAR, script.as_os_str()),
            (REPORTS_VAR, reports.as_os_str()),
        ];
        Git::find(self.sandbox.env(&env))
            .unwrap()
            .with_limits(limits)
    }

    /// Los procesos que ha dicho que hay: él y sus hijos.
    fn processes(&self) -> Vec<u32> {
        let text = fs::read(self.reports_file()).unwrap_or_default();
        let pids = reports(&text)
            .into_iter()
            .filter_map(|report| match report {
                Report::Pid(pid) | Report::Child(pid) => Some(pid),
                _ => None,
            });
        pids.collect()
    }
}

/// Si un proceso sigue vivo.
fn is_alive(pid: u32) -> bool {
    let pid = pid.to_string();
    let output = if cfg!(windows) {
        Command::new("tasklist")
            .args(["/NH", "/FO", "CSV", "/FI", &format!("PID eq {pid}")])
            .output()
    } else {
        Command::new("ps")
            .args(["-o", "stat=", "-p", &pid])
            .output()
    };
    let text = String::from_utf8_lossy(&output.unwrap().stdout).into_owned();
    if cfg!(windows) {
        text.contains(&format!("\"{pid}\""))
    } else {
        // Uno que ha acabado y que nadie ha recogido todavía sale con una `Z`.
        !text.trim().is_empty() && !text.trim().starts_with('Z')
    }
}

#[track_caller]
fn wait_gone(processes: &[u32]) {
    let start = Instant::now();
    while let Some(pid) = processes.iter().find(|&&pid| is_alive(pid)) {
        assert!(start.elapsed() < LIMIT, "el proceso {pid} sigue vivo");
        thread::sleep(Duration::from_millis(50));
    }
}

fn said(text: &str) -> Order {
    Order::Write(text.into())
}

/// Con un hijo que tiene abierta su salida, como el git de verdad detrás de un
/// lanzador.
#[test]
fn uno_que_no_contesta_se_mata_con_lo_que_haya_lanzado() {
    // El plazo tiene que dar para que arranquen los dos, y en una máquina cargada puede
    // hacer falta otro más largo.
    for seconds in [2, 10, 40] {
        let fake = Fake::new([Order::Pid, Order::Child { detached: false }, Order::Hang]);
        let limits = Limits {
            time: Duration::from_secs(seconds),
            ..Limits::default()
        };
        let error = fake.git(limits).root(fake.sandbox.path()).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::TimedOut);
        let expected = format!("git no ha contestado en {seconds} s");
        assert_eq!(error.to_string(), expected);
        let processes = fake.processes();
        wait_gone(&processes);
        if processes.len() == 2 {
            return;
        }
    }
    panic!("no les da tiempo a arrancar");
}

/// Que un hijo se quede con la salida abierta no hace esperar a nadie.
#[test]
fn uno_que_acaba_y_deja_un_hijo_contesta_igual() {
    let version = said("git version 2.55.0\n");
    let fake = Fake::new([version, Order::Child { detached: false }, Order::Exit(0)]);
    let limits = Limits {
        time: LIMIT,
        ..Limits::default()
    };
    let start = Instant::now();
    // Dice siempre lo mismo, también cuando se le pregunta por la raíz.
    fake.git(limits).root(fake.sandbox.path()).unwrap();
    assert!(start.elapsed() < LIMIT);
    let processes = fake.processes();
    assert_eq!(processes.len(), 2, "{processes:?}");
    wait_gone(&processes);
}

#[test]
fn uno_que_no_para_de_escribir_se_mata() {
    let fake = Fake::new([Order::Pid, Order::Flood(1024), Order::Hang]);
    let limits = Limits {
        time: LIMIT,
        output: 64 * 1024,
        ..Limits::default()
    };
    let error = fake.git(limits).root(fake.sandbox.path()).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::TooMuchOutput);
    assert_eq!(error.to_string(), "git ha contestado más de 64 KiB");
    wait_gone(&fake.processes());
}

/// Lo mismo si acaba antes de que nadie se dé cuenta.
#[test]
fn una_respuesta_larga_no_se_corta_en_silencio() {
    let long = "x".repeat(2_000);
    let fake = Fake::new([said(&format!("git version 2.55.0 {long}\n"))]);
    let limits = |output| Limits {
        time: LIMIT,
        output,
        ..Limits::default()
    };
    let error = fake.git(limits(1_000)).root(fake.sandbox.path());
    assert_eq!(error.unwrap_err().kind(), ErrorKind::TooMuchOutput);
    fake.git(limits(10_000)).root(fake.sandbox.path()).unwrap();
}

/// Lo que dice por la salida de errores cuenta igual.
#[test]
fn un_error_largo_tampoco() {
    let sandbox = Sandbox::new();
    // Cabe la versión, y no que ahí no hay ningún repositorio.
    let limits = Limits {
        time: LIMIT,
        output: 50,
        ..Limits::default()
    };
    let git = sandbox.git().with_limits(limits);
    let error = git.root(sandbox.path()).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::TooMuchOutput);
    assert_eq!(error.to_string(), "git ha contestado más de 50 bytes");
}

#[test]
fn el_entorno_es_solo_el_que_se_da() {
    // La pone cargo a cada test.
    let name = "CARGO_MANIFEST_DIR";
    assert!(std::env::var_os(name).is_some());
    let fake = Fake::new([said("git version 2.55.0\n"), Order::Env(name.to_owned())]);
    let bin = fake.sandbox.path().join("bin");
    let (script, reports_file) = (fake.script.path(), fake.reports_file());
    let env = [
        ("PATH", bin.as_os_str()),
        (SCRIPT_VAR, script.as_os_str()),
        (REPORTS_VAR, reports_file.as_os_str()),
    ];
    let mut env = fake.sandbox.env(&env);
    env.retain(|(key, _)| key != name);
    Git::find(env).unwrap().root(fake.sandbox.path()).unwrap();
    // Se lanza dos veces y dice lo mismo, así que cuenta como un aviso.
    let said = reports(&fs::read(reports_file).unwrap());
    let unset = Report::Env {
        name: name.to_owned(),
        value: None,
    };
    assert_eq!(said, [unset]);
}

#[test]
fn uno_antiguo_o_que_no_es_git() {
    let ask = |orders: Vec<Order>| -> Result<PathBuf, Error> {
        let fake = Fake::new(orders);
        fake.git(Limits::default()).root(fake.sandbox.path())
    };
    for old in ["2.37.9", "1.99.0", "2.37.1.windows.2"] {
        let error = ask(vec![said(&format!("git version {old}\n"))]).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::TooOld);
        let expected =
            format!("git {old} es demasiado antiguo: hace falta el 2.38 o uno posterior");
        assert_eq!(error.to_string(), expected);
    }
    for new in ["2.38.0", "2.38.rc0", "3.0", "2.39.5 (Apple Git-154)"] {
        ask(vec![said(&format!("git version {new}\n"))]).unwrap();
    }
    for other in ["hola\n", "", "git version x\n"] {
        let orders = if other.is_empty() {
            vec![]
        } else {
            vec![said(other)]
        };
        let error = ask(orders).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Failed);
        assert!(
            error.to_string().contains("no dice qué versión es"),
            "{error}"
        );
    }
    // Uno que falla, como el de macOS sin las herramientas de Apple.
    let error = ask(vec![Order::Exit(1)]).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Failed);
}

#[test]
fn sin_git_en_el_path() {
    let sandbox = Sandbox::new();
    let empty = sandbox.folder("nada");
    // Una carpeta que se llame así no es un programa.
    sandbox.folder(&format!("carpeta/{FILE_NAME}"));
    let folder = sandbox.path().join("carpeta");
    for path in [empty.as_os_str(), folder.as_os_str(), OsStr::new("")] {
        let error = Git::find(sandbox.env(&[("PATH", path)])).err().unwrap();
        assert_eq!(error.kind(), ErrorKind::NotFound);
        let expected = "no se encuentra git en ninguna carpeta del `PATH`";
        assert_eq!(error.to_string(), expected);
    }
}

/// El archivo vacío que deja la tienda de Windows no es el programa, y uno que no se
/// puede ejecutar, tampoco.
#[test]
fn un_archivo_que_no_se_puede_ejecutar_no_es_git() {
    let sandbox = Sandbox::new();
    let folder = sandbox.folder("bin");
    let text = if cfg!(windows) { "" } else { "#!/bin/sh\n" };
    fs::write(folder.join(FILE_NAME), text).unwrap();
    let found = Git::find(sandbox.env(&[("PATH", folder.as_os_str())]));
    assert_eq!(found.err().unwrap().kind(), ErrorKind::NotFound);
}

/// `npm run` pone en el `PATH` una carpeta del repositorio, con ruta completa.
#[test]
fn el_git_que_trae_el_repositorio_no_se_usa() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("repo");
    let worktree = sandbox.path().join("w");
    let path = worktree.to_str().unwrap();
    sandbox.run(&repo, &["worktree", "add", "-q", "-b", "b", path]);
    let bin = repo.join("node_modules").join(".bin");
    install(&bin);

    // Detrás está el de verdad.
    let old = std::env::var_os("PATH").unwrap();
    let both = std::env::join_paths([bin.clone()].into_iter().chain(std::env::split_paths(&old)));
    let git = Git::find(sandbox.env(&[("PATH", &both.unwrap())])).unwrap();
    assert_eq!(git.root(&repo).unwrap(), repo);
    assert_eq!(git.root(&bin).unwrap(), repo);
    // En un worktree suyo tampoco.
    assert_eq!(git.root(&worktree).unwrap(), worktree);

    let git = Git::find(sandbox.env(&[("PATH", bin.as_os_str())])).unwrap();
    for dir in [&repo, &worktree] {
        let error = git.root(dir).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::NotFound);
        assert!(
            error.to_string().contains("dentro del propio repositorio"),
            "{error}"
        );
    }
}

/// Un enlace de fuera que lleva a uno de dentro es el de dentro.
#[test]
fn ni_por_un_enlace() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("repo");
    install(&repo.join("bin"));
    let link = sandbox.path().join("enlace");
    link_folder(&link, &repo.join("bin"));
    let git = Git::find(sandbox.env(&[("PATH", link.as_os_str())])).unwrap();
    assert_eq!(git.root(&repo).unwrap_err().kind(), ErrorKind::NotFound);
}

/// Ni por uno que esté en el repositorio y lleve fuera, si se llega a él por otro: ni la ruta
/// escrita ni la del final están dentro, y quien elige qué se ejecuta es el repositorio.
#[test]
fn ni_por_un_enlace_suyo_que_lleva_fuera() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("repo");
    let other = sandbox.path().join("de otro");
    install(&other);
    link_folder(&repo.join("bin"), &other);
    let link = sandbox.path().join("enlace");
    link_folder(&link, &repo);
    let bin = link.join("bin");
    let git = Git::find(sandbox.env(&[("PATH", bin.as_os_str())])).unwrap();
    assert_eq!(git.root(&repo).unwrap_err().kind(), ErrorKind::NotFound);
    // Desde otro repositorio es uno cualquiera: se ejecuta, y no sabe hacer de git.
    let elsewhere = sandbox.repo("otro");
    assert_eq!(git.root(&elsewhere).unwrap_err().kind(), ErrorKind::Failed);
}

/// Git sigue los enlaces, y desde uno de fuera que lleva dentro se pregunta por el mismo
/// repositorio.
#[test]
fn ni_preguntando_por_un_enlace() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("repo");
    fs::create_dir(repo.join("src")).unwrap();
    let bin = repo.join("node_modules").join(".bin");
    install(&bin);
    let link = sandbox.path().join("enlace");
    link_folder(&link, &repo.join("src"));
    assert_eq!(sandbox.git().root(&link).unwrap(), repo);
    let git = Git::find(sandbox.env(&[("PATH", bin.as_os_str())])).unwrap();
    assert_eq!(git.root(&link).unwrap_err().kind(), ErrorKind::NotFound);
}

/// Abrir una tubería con nombre espera a que alguien escriba en ella, y no hay plazo que
/// lo corte.
#[cfg(unix)]
#[test]
fn un_git_que_es_una_tuberia_no_deja_a_nadie_esperando() {
    let sandbox = Sandbox::new();
    let folder = sandbox.folder("repo");
    let status = Command::new("mkfifo").arg(folder.join(".git")).status();
    assert!(status.unwrap().success());
    let git = sandbox.git();
    let (done, wait) = std::sync::mpsc::channel();
    thread::spawn(move || done.send(git.root(&folder).unwrap_err()));
    let error = wait.recv_timeout(LIMIT).unwrap();
    assert_eq!(error.kind(), ErrorKind::NotRepository, "{error}");
}
