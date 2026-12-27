use std::fs;
use std::time::Instant;

use tg_agent::{DetectError, Opening};
use tg_core::{Command, Event, MAX_CLOSE, Removing, SessionCommand};
use tg_sessions::{Removal, Resume};
use tg_testkit::fake_agent::{self, Order, Report, Role, Script, battery};
use tg_types::{SessionState, WaitReason};
use tg_worktree::{PrepareEnd, RemoveMode};

use crate::studio::Studio;
use crate::support::{Window, assert_alive, wait_for, wait_gone};

const ENDED_WELL: SessionState = SessionState::Ended { exit_code: Some(0) };

/// Todo lo que hace la interfaz con una tarea, de principio a fin.
#[test]
fn una_tarea_entera() {
    let studio = Studio::new();
    studio.install(Role::ClaudeCode, &battery::turn(Role::ClaudeCode));
    let repo = studio.path("repo");
    // Se piden grabar los terminales, y una preparación que deja un archivo.
    studio.write_settings(&format!(
        "[recording]\nenabled = true\n[worktrees.prepare]\n'{}' = \"echo hola> nuevo.txt\"\n",
        repo.display()
    ));
    let mut window = Window::open_with_sessions(studio.config());
    window.others.clear();

    // Lo que hace falta para el cuadro de «sesión nueva».
    window.ask(SessionCommand::FindAgents);
    window.until("los agentes", |window| !window.others.is_empty());
    let Some(Event::Agents(agents)) = window.others.pop() else {
        panic!("{:?}", window.others)
    };
    let found: Vec<_> = agents.iter().map(|one| one.found.as_ref()).collect();
    let program = studio.cast.program(Role::ClaudeCode);
    assert_eq!(found[0].unwrap().program, program);
    let missing = Err(&DetectError::NotInstalled);
    assert_eq!(found[1..], [missing, missing]);
    window.ask(SessionCommand::LookAt {
        folder: repo.clone(),
    });
    window.until("la carpeta", |window| !window.others.is_empty());
    let Some(Event::FolderLooked { folder, found }) = window.others.pop() else {
        panic!("{:?}", window.others)
    };
    assert_eq!(folder, repo);
    let found = found.unwrap();
    let repository = found.repository.unwrap();
    assert_eq!(repository.root, repo);
    assert_eq!(repository.head.branch.as_deref(), Some("main"));
    assert_eq!(found.branches.len(), 1);
    assert_eq!(found.prepare.as_deref(), Some("echo hola> nuevo.txt"));

    // Crearla, con su panel delante.
    let id = window.create(Role::ClaudeCode, &repo, true);
    window.show(&[id], true);
    window.until("que se cree", |window| !window.others.is_empty());
    let Some(Event::SessionCreated { session, created }) = window.others.pop() else {
        panic!("{:?}", window.others)
    };
    assert_eq!((session, &created.warnings[..]), (id, &[][..]));
    assert_eq!(created.prepared.unwrap().end, PrepareEnd::Done);
    window.until_state(id, SessionState::Idle);
    let info = window.session(id).clone();
    let folder = info.folder.unwrap();
    assert!(folder.starts_with(studio.path("wt")), "{folder:?}");
    assert_eq!((info.project, &info.name[..]), (repo, "Mi tarea"));
    let terminal = info.terminal.unwrap();
    window.until_text(terminal, battery::SECRET);

    // Trabajar: cada Intro es un paso.
    let waiting = SessionState::NeedsAnswer {
        reason: Some(WaitReason::Permission),
    };
    // Lo último, con la ventana delante, ya está visto.
    let working = SessionState::Working;
    for state in [working, waiting, working, SessionState::Idle] {
        window.press_enter(terminal);
        window.until_state(id, state);
        let is_waiting = state == waiting;
        assert_eq!(window.sessions.waiting, vec![id; usize::from(is_waiting)]);
    }

    // Pararla deja su terminal en la foto hasta que se cierra, y a quien lo mira le llega.
    window.ask(SessionCommand::Stop { session: id });
    window.until("que se cierre", |window| window.pane(terminal).ended);
    window.until_state(id, ENDED_WELL);

    // Quitarla: se pierde el archivo de la preparación, y se confirma con la misma lista.
    let remove = |mode| SessionCommand::Remove {
        session: id,
        removal: Removal::Folder(mode),
    };
    window.until("que se pueda quitar", |window| {
        window.session(id).can.remove
    });
    window.ask(remove(RemoveMode::Safe));
    window.until("lo que se perdería", |window| !window.others.is_empty());
    let Some(Event::WouldLose { what, losses }) = window.others.pop() else {
        panic!("{:?}", window.others)
    };
    assert_eq!(what, Removing::Session(id));
    let lost: Vec<_> = losses.iter().map(ToString::to_string).collect();
    assert_eq!(lost, ["«nuevo.txt», que git no conoce"]);
    assert!(folder.exists());
    window.ask(remove(RemoveMode::Discard(losses)));
    window.until("que no quede", |window| window.sessions.list.is_empty());
    assert!(!folder.exists());
    assert_eq!(window.sessions.leftovers, []);

    let secrets = format!("{:?} {:?}", window.sessions, window.others);
    assert_eq!((window.errors.len(), window.others.len()), (0, 0));
    assert!(!secrets.contains(battery::SECRET));
    window.core = None;
    window.until_stopped();
    // De un agente no se guarda nada de lo que escribe, aunque se pida grabar.
    assert!(!studio.path("recordings").exists());
    let saved = studio.path("sessions").join("sessions.json");
    assert!(!fs::read_to_string(saved).unwrap().contains(battery::SECRET));
}

/// El usuario quita la sesión y deja su carpeta, que sale como una que sobra. Con ella se
/// pregunta lo mismo que con la de una sesión.
#[test]
fn una_carpeta_sin_sesion_tambien_se_quita_preguntando() {
    let studio = Studio::new();
    studio.install(Role::ClaudeCode, &battery::turn(Role::ClaudeCode));
    let mut window = Window::open_with_sessions(studio.config());
    let id = window.create(Role::ClaudeCode, &studio.path("repo"), true);
    let changes = |window: &Window| {
        let info = window.sessions.get(id)?;
        info.git.changes.map(|seen| seen.value)
    };
    window.until("que no haya cambios", |window| changes(window) == Some(0));
    let folder = window.session(id).folder.clone().unwrap();
    fs::write(folder.join("a.txt"), "dos\n").unwrap();
    window.ask(SessionCommand::Refresh { session: id });
    window.until("el cambio", |window| changes(window) == Some(1));

    window.ask(SessionCommand::Stop { session: id });
    window.until("que pare", |window| window.session(id).can.remove);
    window.ask(SessionCommand::Remove {
        session: id,
        removal: Removal::KeepFolder,
    });
    window.until("la que sobra", |window| {
        !window.sessions.leftovers.is_empty()
    });
    assert_eq!(window.sessions.list, []);
    let left = window.sessions.leftovers[0].id.clone();
    assert_eq!(left.path, folder);
    window.others.clear();
    window.ask(SessionCommand::RemoveLeftover {
        folder: left.clone(),
        mode: RemoveMode::Safe,
    });
    window.until("lo que se perdería", |window| !window.others.is_empty());
    let Some(Event::WouldLose { what, losses }) = window.others.pop() else {
        panic!("{:?}", window.others)
    };
    assert_eq!(what, Removing::Leftover(left.clone()));
    assert_eq!(losses.iter().len(), 1);
    window.ask(SessionCommand::RemoveLeftover {
        folder: left,
        mode: RemoveMode::Discard(losses),
    });
    // Mientras se está quitando tampoco sobra: no basta con que salga de la foto.
    wait_for("que se borre", || !folder.exists());
    window.until("que no quede", |window| {
        window.sessions.leftovers.is_empty()
    });
    assert_eq!((&window.errors[..], &window.others[..]), (&[][..], &[][..]));
}

/// Cerrar la app no es pararlas: al volver siguen donde estaban, y cada una con su terminal.
#[test]
fn cerrar_la_app_y_volver_a_abrirla() {
    let studio = Studio::new();
    studio.install(Role::ClaudeCode, &battery::turn(Role::ClaudeCode));
    let repo = studio.path("repo");
    let mut window = Window::open_with_sessions(studio.config());
    let id = window.create(Role::ClaudeCode, &repo, true);
    window.until_state(id, SessionState::Idle);
    window.press_enter(window.terminal_of(id));
    window.until_state(id, SessionState::Working);
    let pids = studio.pids(Role::ClaudeCode);
    assert_eq!(pids.len(), 1);
    assert_alive(pids[0]);
    window.send(Command::Quit);
    window.until_stopped();
    wait_gone(pids[0]);

    let mut window = Window::open_with_sessions(studio.config());
    // Lo que se enseña se dice una vez, y vale para el terminal que llegue a tener.
    window.show(&[id], false);
    assert_eq!(window.session(id).terminal, None);
    window.ask(SessionCommand::Restore);
    window.until_state(id, SessionState::Idle);
    assert_eq!(window.session(id).opening, Some(Opening::Resumed));
    let first = window.terminal_of(id);
    window.until_text(first, battery::SECRET);
    let args = studio.last_launch(Role::ClaudeCode)[1].clone();
    assert_eq!(args, Report::Args(b"--continue".to_vec()));

    // Y reanudarla otra vez es otro terminal, que llega solo.
    window.ask(SessionCommand::Stop { session: id });
    window.until("que pare", |window| window.session(id).terminal.is_none());
    window.ask(SessionCommand::Resume {
        session: id,
        what: Resume::Previous,
    });
    window.until_state(id, SessionState::Idle);
    let second = window.terminal_of(id);
    assert_ne!(first, second);
    assert_eq!(window.session(id).opening, Some(Opening::Resumed));
    window.until_text(second, battery::SECRET);
    window.core = None;
    window.until_stopped();
    assert_eq!(window.errors, []);
}

/// Los tres a la vez: uno con hijos y nietos, otro que no hace caso de Ctrl+C, y otro que
/// trabaja. Tarda los tres segundos que la definición le da al segundo para salir.
#[test]
fn al_cerrar_la_app_no_queda_ningun_agente() {
    let studio = Studio::new();
    studio.install(Role::ClaudeCode, &battery::family());
    studio.install(Role::Codex, &battery::stubborn());
    studio.install(Role::OpenCode, &battery::turn(Role::OpenCode));
    let mut window = Window::open_with_sessions(studio.config());
    let folder = studio.path("suelta");
    let ids = Role::ALL.map(|role| window.create(role, &folder, false));
    for id in ids {
        window.until_state(id, SessionState::Idle);
    }
    for id in &ids[1..] {
        window.press_enter(window.terminal_of(*id));
        window.until_state(*id, SessionState::Working);
    }
    let pids: Vec<_> = Role::ALL
        .iter()
        .flat_map(|&role| studio.pids(role))
        .collect();
    // El primero, con su hijo y su nieto.
    assert_eq!(pids.len(), 5);
    pids.iter().copied().for_each(assert_alive);
    let start = Instant::now();
    window.core = None;
    window.until_stopped();
    // Es lo que espera `tg-app` antes de darse por vencida, y es diez veces lo que tarda.
    assert!(start.elapsed() < MAX_CLOSE, "{:?}", start.elapsed());
    pids.into_iter().for_each(wait_gone);
}

/// Con la app abierta desde un agente que se abrió desde otro terminal. Un shell ve lo mismo.
#[test]
fn un_agente_no_sabe_desde_donde_se_abrio_la_app() {
    const GONE: [(&str, &str); 6] = [
        ("CLAUDECODE", "1"),
        ("CLAUDE_CODE_SESSION_ID", "x"),
        ("CODEX_THREAD_ID", "x"),
        ("NO_COLOR", "1"),
        ("OSC7577_TOKEN", "x"),
        ("WT_SESSION", "x"),
    ];
    const KEPT: (&str, &str) = ("CLAVE", "valor");
    let studio = Studio::new();
    let names = GONE.iter().chain([&KEPT]).map(|(name, _)| *name);
    let names: Vec<_> = names.chain(["TERM", "COLORTERM"]).collect();
    let ask = names.iter().map(|name| Order::Env((*name).to_owned()));
    let then = |last| Script::from(ask.clone().chain([last]).collect::<Vec<_>>());
    // Los dos salen cuando se cierra la app: si no, no se podría borrar su programa.
    studio.install(Role::ClaudeCode, &then(Order::Prompt { deaf: false }));
    // Otra que la de siempre, donde no puede aparecer nada.
    let folder = studio.path("con guion");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("guion.txt"), then(Order::Hang).to_string()).unwrap();
    let shell = fake_agent::path().unwrap();
    studio.write_settings(&format!(
        "[shell]\nprogram = '{}'\nargs = ['guion.txt']\n",
        shell.display()
    ));
    let mut config = studio.config();
    for (name, value) in GONE.iter().chain([&KEPT]) {
        config.env.push(((*name).into(), (*value).into()));
    }
    let mut window = Window::open_with_sessions(config);
    let id = window.create(Role::ClaudeCode, &folder, false);
    window.show(&[id], false);
    window.until("el agente", |window| {
        let info = window.sessions.get(id);
        let terminal = info.and_then(|info| info.terminal);
        terminal.is_some_and(|terminal| window.panes.contains_key(&terminal))
    });
    let agent = window.terminal_of(id);
    let shell = window.open_in(Some(folder));
    for terminal in [agent, shell] {
        let seen = |window: &Window| -> Vec<Report> {
            let pane = window.panes.get(&terminal);
            let reports = pane.map(|pane| pane.reports()).unwrap_or_default();
            let is_env = |report: &Report| matches!(report, Report::Env { .. });
            reports.into_iter().filter(is_env).collect()
        };
        window.until("lo que ve", |window| seen(window).len() == names.len());
        let env = |name: &str, value: Option<&str>| Report::Env {
            name: name.to_owned(),
            value: value.map(|value| value.as_bytes().to_vec()),
        };
        let gone = GONE.iter().map(|(name, _)| env(name, None));
        let expected = gone.chain([
            env(KEPT.0, Some(KEPT.1)),
            env("TERM", Some("xterm-256color")),
            env("COLORTERM", Some("truecolor")),
        ]);
        assert_eq!(seen(&window), expected.collect::<Vec<_>>());
    }
    assert_eq!(window.errors, []);
    window.core = None;
    window.until_stopped();
}

/// Una que no se enseña escribe 8 MiB: no llega ni un fotograma. Al enseñarla, llega entera
/// la pantalla de ese momento.
#[test]
fn una_tapada_no_hace_fotogramas_y_al_ensenarla_se_ve_como_esta() {
    let studio = Studio::new();
    studio.install(Role::ClaudeCode, &battery::flood(8));
    let mut window = Window::open_with_sessions(studio.config());
    let id = window.create(Role::ClaudeCode, &studio.path("suelta"), false);
    window.until_state(id, SessionState::Idle);
    let terminal = window.terminal_of(id);
    window.press_enter(terminal);
    window.until_state(id, SessionState::ReadyForReview { failed: false });
    assert!(window.panes.is_empty());
    // Con la ventana delante, enseñarla es verla.
    window.show(&[id], true);
    window.until_state(id, SessionState::Idle);
    window.until("la pantalla", |window| window.panes.contains_key(&terminal));
    let pane = window.pane(terminal);
    // Lo primero que escribe ya no cabe en ella.
    assert!(pane.screen.as_ref().unwrap().lines.last > 1000);
    assert!(!pane.text().contains(battery::SECRET), "{}", pane.text());
    window.core = None;
    window.until_stopped();
}
