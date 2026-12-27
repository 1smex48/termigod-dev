use std::fs;
use std::time::Duration;

use tg_agent::Opening;
use tg_git::Base;
use tg_sessions::{Error, Outside, Phase, Removal, Resume, Stopped};
use tg_testkit::fake_agent::{Opened, Order, Report, Role, Script, battery};
use tg_types::SessionState;
use tg_worktree::{RemoveMode, WorktreeId, WorktreeProvider};

use super::support::{App, Sandbox};

const SAFE: Removal = Removal::Folder(RemoveMode::Safe);

/// Lo que cuenta un agente, con ese cuerpo de OSC 7501.
fn says(body: &str) -> Order {
    Order::Osc7501(body.into())
}

fn is_idle(state: SessionState) -> bool {
    state == SessionState::Idle
}

fn is_ended(state: SessionState) -> bool {
    matches!(state, SessionState::Ended { .. })
}

/// `fake-agent` se acuerda de sus conversaciones como el de verdad: si se buscara una que no
/// existe, o en la carpeta escrita de otra forma, acabaría con un error.
#[test]
fn crear_trabajar_morir_reanudar_parar_y_quitar() {
    let sandbox = Sandbox::new();
    sandbox.set_script(&battery::turn(Role::ClaudeCode));
    let mut app = App::start(&sandbox, "sesiones");
    let id = app.create(sandbox.path("repo"), "Arreglar el menú", true);
    let info = app.until_state(id, is_idle);
    let folder = info.folder.unwrap();
    assert!(folder.starts_with(sandbox.path("wt")));
    assert_eq!(fs::read_to_string(folder.join("a.txt")).unwrap(), "uno\n");
    assert_eq!(info.project, sandbox.path("repo"));
    assert_eq!(info.agent_name, "Claude Code");
    let now = app.until("lo de git", |now| now.list[0].git.changes.is_some());
    let git = &now.list[0].git;
    assert_eq!(git.branch.as_deref(), Some("termigod/arreglar-el-menu"));
    assert_eq!(git.changes.unwrap().value, 0);
    let distance = git.distance.unwrap();
    assert_eq!((distance.ahead, distance.behind), (0, 0));
    assert_eq!(git.problem, None);
    let (args, first) = sandbox.last_launch();
    assert!(args.starts_with("--session-id "), "{args}");

    // Muere trabajando, sin avisar. Mientras este proceso siga, las sesiones son suyas: la app
    // nueva va sobre una copia de lo que hay en el disco.
    app.enter(info.terminal.unwrap());
    app.until_state(id, |state| state == SessionState::Working);
    let saved = sandbox.path("sesiones").join("sessions.json");
    while !fs::read_to_string(&saved)
        .unwrap()
        .contains("\"worked\": true")
    {
        app.wait(async { tokio::time::sleep(Duration::from_millis(10)).await });
    }
    app.die();
    fs::create_dir(sandbox.path("después")).unwrap();
    fs::copy(&saved, sandbox.path("después").join("sessions.json")).unwrap();

    let mut app = App::start(&sandbox, "después");
    app.wait(app.manager.restore_all());
    let info = app.until_state(id, is_idle);
    assert_eq!(info.opening, Some(Opening::Resumed));
    assert_eq!(info.folder.as_deref(), Some(&*folder));
    let Report::Opened { id: first, .. } = first else {
        panic!("no dice cuál abre: {first:?}");
    };
    let resumed = Report::Opened {
        how: Opened::Resumed,
        id: first,
    };
    let (args, opened) = sandbox.last_launch();
    assert_eq!((&args[..], &opened), ("--continue", &resumed));

    // En marcha no se quita. Y se para como pide su definición.
    let refused = app.wait(app.manager.remove(id, SAFE));
    assert_eq!(refused, Err(Error::Busy));
    app.wait(app.manager.stop(id)).unwrap();
    app.until_state(id, is_ended);

    // Con otra sesión en su carpeta, la última puede ser la de la otra.
    let other = app.create(folder.clone(), "", false);
    app.until_state(other, is_idle);
    app.wait(app.manager.resume(id, Resume::Previous)).unwrap();
    app.until_state(id, is_idle);
    let (args, opened) = sandbox.last_launch();
    assert!(args.starts_with("--resume "), "{args}");
    assert_eq!(opened, resumed);
    app.wait(app.manager.stop(id)).unwrap();
    // Y si está en marcha, no se quita la carpeta de las dos.
    let refused = app.wait(app.manager.remove(id, SAFE));
    let in_use = tg_worktree::Error::InUse(folder.clone());
    assert_eq!(refused, Err(Error::Worktree(in_use)));
    app.wait(app.manager.stop(other)).unwrap();
    app.wait(app.manager.remove(other, SAFE)).unwrap();
    assert!(folder.exists());

    app.wait(app.manager.remove(id, SAFE)).unwrap();
    assert!(!folder.exists());
    let now = app.until("que no quede nada", |now| now.list.is_empty());
    assert_eq!(now.leftovers, []);
    // La rama no se borra nunca.
    let branches = sandbox.git("repo", &["branch", "--list", "termigod/*"]);
    assert!(branches.contains("termigod/arreglar-el-menu"));
    app.wait(app.manager.shutdown());
}

/// El terminal sigue abierto para leer lo último, y no estorba: ni a preguntar si se puede quitar
/// ni a quitarla.
#[test]
fn quitar_una_con_el_terminal_todavia_abierto() {
    let sandbox = Sandbox::new();
    let create = |name: &str| Order::CreateFile {
        name: name.to_owned(),
        bytes: Vec::new(),
    };
    for file in [None, Some("nota.txt")] {
        let orders = [says("state=idle")].into_iter();
        let orders = orders.chain(file.map(create)).chain([Order::Exit(0)]);
        sandbox.set_script(&Script::from(orders.collect::<Vec<_>>()));
        let mut app = App::start(&sandbox, "sesiones");
        let id = app.create(sandbox.path("repo"), "menú", true);
        let info = app.until_state(id, is_ended);
        assert!(info.terminal.is_some());
        let mut removed = app.wait(app.manager.remove(id, SAFE));
        if file.is_some() {
            let Err(Error::Worktree(tg_worktree::Error::WouldLose(losses))) = removed else {
                panic!("no dice lo que se perdería: {removed:?}");
            };
            assert_eq!(losses.iter().len(), 1);
            let now = app.until("nada", |_| true);
            assert_eq!(now.list[0].terminal, info.terminal);
            let confirmed = Removal::Folder(RemoveMode::Discard(losses));
            removed = app.wait(app.manager.remove(id, confirmed));
        }
        assert_eq!(removed, Ok(()));
        assert!(!info.folder.unwrap().exists());
        // Bien cerrada, otra app se las puede quedar.
        app.wait(app.manager.shutdown());
        app.die();
    }
}

/// El usuario cambia la raíz de los worktrees en los ajustes, y los que había siguen en la suya:
/// ahí se protegen, también de otra ventana, y se quitan.
#[test]
fn lo_de_la_raiz_de_antes_se_sigue_protegiendo_y_quitando() {
    let sandbox = Sandbox::new();
    sandbox.set_script(&battery::turn(Role::ClaudeCode));
    let mut app = App::start(&sandbox, "sesiones");
    let id = app.create(sandbox.path("repo"), "menú", true);
    let folder = app.until_state(id, is_idle).folder.unwrap();
    let tree = WorktreeId {
        repo: sandbox.path("repo"),
        path: folder.clone(),
    };
    let remove_elsewhere = || sandbox.worktrees("wt").remove(&tree, &RemoveMode::Safe);
    app.wait(app.manager.stop(id)).unwrap();
    app.set_root(&sandbox.path("otra raíz"));
    app.wait(app.manager.resume(id, Resume::New)).unwrap();
    app.until_state(id, is_idle);
    let in_use = tg_worktree::Error::InUse(folder.clone());
    assert_eq!(remove_elsewhere(), Err(in_use));
    app.wait(app.manager.stop(id)).unwrap();
    // Sin la sesión, la carpeta pasa a ser una que sobra.
    app.wait(app.manager.remove(id, Removal::KeepFolder))
        .unwrap();
    let now = app.until("la carpeta", |now| !now.leftovers.is_empty());
    assert_eq!(now.leftovers[0].id, tree);
    let removed = app.manager.remove_leftover(tree.clone(), RemoveMode::Safe);
    app.wait(removed).unwrap();
    assert!(!folder.exists());
    app.wait(app.manager.shutdown());
}

/// «Crea un proyecto nuevo» en una carpeta vacía: la primera sesión no sabe que está en un
/// repositorio, y la segunda sí.
#[test]
fn no_se_abren_los_archivos_del_repositorio_que_ha_creado_el_agente_que_trabaja() {
    let sandbox = Sandbox::new();
    sandbox.set_script(&battery::turn(Role::ClaudeCode));
    let mut app = App::start(&sandbox, "sesiones");
    let first = app.create(sandbox.path("suelta"), "", false);
    let info = app.until_state(first, is_idle);
    let terminal = info.terminal.unwrap();
    sandbox.git("suelta", &["init", "-q", "-b", "nueva"]);
    app.enter(terminal);
    app.until_state(first, |state| state == SessionState::Working);

    let second = app.create(sandbox.path("suelta"), "", false);
    app.until_state(second, is_idle);
    app.manager.refresh(second);
    let branch = |now: &tg_sessions::Sessions| now.get(second).unwrap().git.branch.clone();
    app.until("la rama", |now| branch(now).as_deref() == Some("nueva"));
    // Es para comprobar que no pasa. Si tardara más, el test no se enteraría, pero no fallaría.
    app.wait(async { tokio::time::sleep(Duration::from_millis(300)).await });
    let now = app.until("nada", |_| true);
    assert!(now.get(first).unwrap().is_working);
    assert_eq!(now.get(second).unwrap().git.changes, None);

    // Pide permiso, y ya no trabaja.
    app.enter(terminal);
    app.until("los cambios", |now| {
        now.get(second).unwrap().git.changes.is_some()
    });
    app.wait(app.manager.shutdown());
}

/// Una carpeta que no está en git, y un agente que muere al nacer dejando a un hijo en el
/// terminal: es lo que hace Codex 0.152 con un argumento que no entiende, y más.
#[test]
fn uno_que_acaba_mal_ensena_su_error_y_no_vuelve() {
    let sandbox = Sandbox::new();
    sandbox.set_script(&Script::from([
        Order::Child { detached: false },
        Order::Exit(2),
    ]));
    let mut app = App::start(&sandbox, "sesiones");
    let id = app.create(sandbox.path("suelta"), "", false);
    let info = app.until_state(id, is_ended);
    let ended = SessionState::Ended { exit_code: Some(2) };
    assert_eq!(info.phase, Phase::Agent(ended));
    assert_eq!((&info.name[..], info.own_folder), ("suelta", false));
    assert!(info.terminal.is_some() && info.can.resume);
    app.wait(app.manager.archive(id)).unwrap();
    app.wait(app.manager.shutdown());
    app.die();

    let mut app = App::start(&sandbox, "sesiones");
    app.wait(app.manager.restore_all());
    let now = app.until("nada", |_| true);
    assert_eq!(now.list[0].phase, Phase::Stopped(Stopped::Closed));
    assert!(now.list[0].archived);

    // El programa ya no está.
    fs::remove_file(sandbox.cast().program(Role::ClaudeCode)).unwrap();
    let failed = app.wait(app.manager.resume(id, Resume::Previous));
    assert!(matches!(failed, Err(Error::Agent(..))), "{failed:?}");
    app.wait(app.manager.shutdown());
}

/// Por lo que se agrupan las sesiones, y donde no se busca un agente.
#[test]
fn de_que_repositorio_es_una_carpeta() {
    let sandbox = Sandbox::new();
    let outside = sandbox.outside();
    fs::create_dir(sandbox.path("repo").join("web")).unwrap();
    sandbox.git("repo", &["worktree", "add", "-q", "../otra", "-b", "otra"]);
    sandbox.git(".", &["clone", "-q", "--bare", "repo", "sin-archivos"]);
    let from_bare = ["worktree", "add", "-q", "../de-bare", "-b", "nueva"];
    sandbox.git("sin-archivos", &from_bare);
    sandbox.git(".", &["init", "-q", "-b", "main", "vacio"]);
    let allowed = ["-c", "protocol.file.allow=always"];
    let submodule = ["submodule", "--quiet", "add", "../sin-archivos", "sub"];
    sandbox.git("vacio", &[&allowed[..], &submodule].concat());

    for (folder, root, main, branch) in [
        ("repo", "repo", "repo", "main"),
        ("repo/web", "repo", "repo", "main"),
        ("otra", "otra", "repo", "otra"),
        // La principal de estos dos no es una carpeta en la que trabajar.
        ("de-bare", "de-bare", "de-bare", "nueva"),
        ("vacio/sub", "vacio/sub", "vacio/sub", "main"),
        // Sin ningún commit.
        ("vacio", "vacio", "vacio", "main"),
    ] {
        let found = outside.repository(&sandbox.path(folder)).unwrap().unwrap();
        assert_eq!(found.root, sandbox.path(root), "{folder}");
        assert_eq!(found.main, sandbox.path(main), "{folder}");
        assert_eq!(found.head.branch.as_deref(), Some(branch), "{folder}");
    }
    assert_eq!(outside.repository(&sandbox.path("suelta")), Ok(None));

    let repo = sandbox.path("repo");
    assert_eq!(outside.changes(&repo), Ok(0));
    fs::write(repo.join("nuevo.txt"), "").unwrap();
    assert_eq!(outside.changes(&repo), Ok(1));
    let status = outside.status(&repo, Base::Ref("refs/heads/otra")).unwrap();
    assert_eq!(status.head.branch.as_deref(), Some("main"));
    assert!(status.distance.is_some());
    // Sus archivos, para git, son los de otra carpeta: se abrirían esos.
    sandbox.git("repo", &["config", "core.worktree", "../../suelta"]);
    assert!(outside.changes(&repo).is_err());
    // Los identificadores de las conversaciones salen de aquí.
    let (one, other) = (outside.random(), outside.random());
    assert!(one != other && one >> 64 != other >> 64 && one as u64 != other as u64);
}

/// En todos los sitios en los que un agente puede escribir algo.
#[test]
fn nada_de_lo_que_escribe_un_agente_llega_al_disco_ni_a_la_foto() {
    const SECRET: &str = battery::SECRET;
    let sandbox = Sandbox::new();
    let texts = "app=SECRETO:title=U0VDUkVUTw==:msg=U0VDUkVUTw==";
    let says_all = |body: &str| says(&format!("{body}:{texts}"));
    sandbox.set_script(&Script::from([
        Order::Title(SECRET.into()),
        Order::Osc7(format!("file:///{SECRET}").into()),
        Order::Osc133(format!("D;{SECRET}").into()),
        Order::Write(format!("{SECRET}\r\n\x1b]9;{SECRET}\x07").into()),
        Order::Write(format!("\x1b]777;notify;{SECRET};{SECRET}\x07").into()),
        says_all("state=working:id=SECRETO"),
        says_all("state=working"),
        says_all("state=blocked:kind=permission"),
        Order::Hang,
    ]));
    let mut app = App::start(&sandbox, "sesiones");
    app.create(sandbox.path("suelta"), "mi tarea", false);
    let photo = app.until("que espere", |now| now.waiting.len() == 1);
    // Ha llegado también lo del hijo, que es donde va el identificador.
    assert!(photo.list[0].is_working);
    let photo = format!("{photo:?}");
    app.wait(app.manager.shutdown());
    let disk = sandbox.everything_in("sesiones");
    for text in [photo, disk] {
        assert!(text.contains("mi tarea"), "{text}");
        for secret in [SECRET, "U0VDUkVUTw"] {
            assert!(!text.contains(secret), "{text}");
        }
    }
}
