//! La batería de las sesiones de agentes: el paquete P42 de `docs/plan-hito-2.md`, y con él los
//! criterios 1, 2, 4 y 8 del hito. Qué prueba cubre cada guion de su tabla está en la nota 0010,
//! «Decisiones (2026-12-27), paquete P42».
//!
//! Ninguna mira un reloj: esperan a que algo pase, y lo que se comprueba es qué pasa y en qué
//! orden.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde_json::{Value, json};
use tg_agent::Opening;
use tg_core::{Event, SessionCommand};
use tg_sessions::{Phase, Resume, SessionInfo, Stopped};
use tg_testkit::fake_agent::{Opened, Order, Report, Role, Script, battery};
use tg_types::{SessionId, SessionState};

use crate::app::{App, Survivor};
use crate::studio::{Started, Studio, TURN};
use crate::support::{Window, assert_alive, is_alive, kill, wait_for, wait_gone};

/// Lo que hace un agente antes de nada, y después su guion.
fn first<const N: usize>(orders: [Order; N], script: &Script) -> Script {
    let orders = orders.into_iter().chain(script.orders().iter().cloned());
    orders.collect::<Vec<_>>().into()
}

fn ended(code: i32) -> SessionState {
    SessionState::Ended {
        exit_code: Some(code),
    }
}

/// Cierra la app, y comprueba que no ha dado ningún error.
#[track_caller]
fn quit(mut window: Window) {
    window.core = None;
    window.until_stopped();
    assert_eq!(window.errors, []);
}

impl Window {
    fn stop(&mut self, id: SessionId) {
        self.ask(SessionCommand::Stop { session: id });
        self.until("que pare", |window| window.session(id).terminal.is_none());
    }

    /// Vuelve a lanzar una que está parada, y espera a que esté en ese estado.
    #[track_caller]
    fn resume(&mut self, id: SessionId, what: Resume, state: SessionState) -> SessionInfo {
        // Si no se ha parado, el de antes se queda abierto hasta que hay otro.
        let before = self.session(id).terminal;
        self.until("que se pueda", |window| window.session(id).can.resume);
        self.ask(SessionCommand::Resume { session: id, what });
        self.until("que vuelva", |window| {
            let info = window.session(id);
            let is_new = info.terminal.is_some() && info.terminal != before;
            is_new && info.phase == Phase::Agent(state)
        });
        self.session(id).clone()
    }
}

/// Criterio 1: tres carpetas y tres ramas, cada una con su estado, y lo que se escribe en una, o
/// escribe ella, no llega a las otras.
#[test]
fn tres_a_la_vez_cada_una_en_su_carpeta_y_con_lo_suyo() {
    /// Hasta dónde llega cada una: trabajando, pidiendo permiso y con el turno acabado.
    const STEPS: [usize; 3] = [1, 2, 4];
    let studio = Studio::new();
    let own_file = |role: Role| format!("{}.txt", role.id());
    for role in Role::ALL {
        let create = Order::CreateFile {
            name: own_file(role),
            bytes: Vec::new(),
        };
        studio.install(role, &first([create], &battery::turn(role)));
    }
    let mut window = Window::open_with_sessions(studio.config());
    // Se piden seguidas, y las tres se llaman igual.
    let repo = studio.path("repo");
    let ids = Role::ALL.map(|role| window.create(role, &repo, true));
    window.show(&ids, false);
    for id in ids {
        window.until_state(id, SessionState::Idle);
    }
    let agents = || ids.into_iter().zip(Role::ALL).zip(STEPS);
    // A la vez, una tecla en cada una.
    for (step, state) in TURN.iter().enumerate().skip(1) {
        for ((id, role), _) in agents().filter(|(_, steps)| step <= *steps) {
            let terminal = window.terminal_of(id);
            window.paste(terminal, role.id());
            window.press_enter(terminal);
            window.until_state(id, *state);
        }
    }
    let phases = ids.map(|id| window.session(id).phase.clone());
    assert_eq!(phases, STEPS.map(|step| Phase::Agent(TURN[step])));
    assert_eq!(window.sessions.waiting, [ids[1]]);

    let (mut folders, mut branches) = (BTreeSet::new(), BTreeSet::new());
    for ((id, role), steps) in agents() {
        let folder = window.session(id).folder.clone().unwrap();
        assert!(folder.starts_with(studio.path("wt")), "{folder:?}");
        let starts = studio.starts(role);
        assert_eq!(starts.len(), 1);
        assert_eq!((&starts[0].cwd, starts[0].how), (&folder, Opened::New));
        // Lo que ha dejado cada una en el disco.
        let files = Role::ALL.map(|other| folder.join(own_file(other)).exists());
        assert_eq!(files, Role::ALL.map(|other| other == role));
        // La rama, según git y según Termigod.
        let branch = studio.git(&folder, &["branch", "--show-current"]);
        assert!(branch.starts_with("termigod/"), "{branch}");
        window.until("la rama", |window| {
            window.session(id).git.branch.as_deref() == Some(&branch)
        });
        // Lo que se le ha escrito.
        let said = studio.last_launch(role).into_iter();
        let typed = said.filter_map(|report| match report {
            Report::Received(bytes) => Some(bytes),
            _ => None,
        });
        let typed: Vec<u8> = typed.flatten().collect();
        let expected = format!("{}\r", role.id()).repeat(steps);
        assert_eq!(String::from_utf8(typed).unwrap(), expected);
        // Y lo que se ve en su terminal.
        let notice = |role: Role| format!("fake-agent hace de {}:", role.name());
        let terminal = window.terminal_of(id);
        window.until_text(terminal, &notice(role));
        let text = window.pane(terminal).text();
        let seen = Role::ALL.map(|other| text.contains(&notice(other)));
        assert_eq!(seen, Role::ALL.map(|other| other == role), "{text}");
        folders.insert(folder);
        branches.insert(branch);
    }
    assert_eq!((folders.len(), branches.len()), (3, 3));

    // Parar una no toca a las otras dos.
    let pids = Role::ALL.map(|role| studio.pids(role)[0]);
    window.stop(ids[0]);
    wait_gone(pids[0]);
    pids[1..].iter().copied().for_each(assert_alive);
    let left = [ids[1], ids[2]].map(|id| window.session(id).phase.clone());
    assert_eq!(left, phases[1..]);
    quit(window);
}

/// Trabaja, pide permiso, sigue, termina y sale, contado por cada uno de los tres.
#[test]
fn los_estados_de_un_turno_llegan_en_orden_hasta_que_sale() {
    let studio = Studio::new();
    for role in Role::ALL {
        studio.install(role, &battery::turn(role));
    }
    let mut window = Window::open_with_sessions(studio.config());
    let folder = studio.path("suelta");
    let ids = Role::ALL.map(|role| window.create(role, &folder, false));
    for id in ids {
        window.play(id, TURN.len() - 1);
        // Recién lanzado no se sabe nada, y puede que se vea o que no.
        let states = window.states(id);
        let states = states
            .strip_prefix(&[SessionState::Unknown])
            .unwrap_or(&states);
        assert_eq!(states, TURN);
        let info = window.session(id);
        // Lo último que dijo se puede leer todavía.
        assert!(info.terminal.is_some() && info.can.resume, "{info:?}");
    }
    assert_eq!(window.sessions.waiting, []);
    // Con esto se pregunta al cerrar.
    for info in window.photos.iter().flat_map(|photo| &photo.list) {
        let is_working = info.phase == Phase::Agent(SessionState::Working);
        assert_eq!(info.is_working, is_working, "{info:?}");
    }
    quit(window);
}

#[test]
fn una_que_se_cae_trabajando_da_su_codigo_y_se_puede_seguir() {
    let studio = Studio::new();
    studio.install(Role::ClaudeCode, &battery::crash(7));
    let mut window = Window::open_with_sessions(studio.config());
    let id = window.create(Role::ClaudeCode, &studio.path("repo"), true);
    window.play(id, 1);
    window.press_enter(window.terminal_of(id));
    window.until_state(id, ended(7));
    wait_gone(studio.pids(Role::ClaudeCode)[0]);
    assert!(!window.session(id).is_working);
    // La conversación que tenía sigue ahí.
    let info = window.resume(id, Resume::Previous, SessionState::Idle);
    assert_eq!(info.opening, Some(Opening::Resumed));
    let how = studio.starts(Role::ClaudeCode).into_iter();
    let how: Vec<_> = how.map(|started| started.how).collect();
    assert_eq!(how, [Opened::New, Opened::Resumed]);
    quit(window);
}

/// Una versión vieja, por ejemplo. No se sabe en qué está, y todo lo demás va igual.
#[test]
fn una_que_no_cuenta_nada_sale_sin_estado_y_funciona() {
    let studio = Studio::new();
    studio.install(Role::ClaudeCode, &battery::silent());
    let mut window = Window::open_with_sessions(studio.config());
    let id = window.create(Role::ClaudeCode, &studio.path("repo"), true);
    window.show(&[id], true);
    window.until_state(id, SessionState::Unknown);
    let terminal = window.terminal_of(id);
    // Antes no lee lo que se le escriba.
    window.until_text(terminal, battery::SECRET);
    window.press_enter(terminal);
    window.until_text(terminal, "Trabajo");
    // Los cambios sin guardar no se miran solos, porque puede estar trabajando, y a mano sí.
    let folder = window.session(id).folder.clone().unwrap();
    fs::write(folder.join("a.txt"), "dos\n").unwrap();
    window.ask(SessionCommand::Refresh { session: id });
    window.until("el cambio", |window| {
        let changes = window.session(id).git.changes;
        changes.is_some_and(|seen| seen.value == 1)
    });
    window.press_enter(terminal);
    window.until_text(terminal, "He terminado");
    window.press_enter(terminal);
    window.until_state(id, ended(0));
    assert_eq!(window.states(id), [SessionState::Unknown, ended(0)]);
    // Tampoco se sabe si trabajó, y entonces se sigue la conversación, por si la hay.
    window.resume(id, Resume::Previous, SessionState::Unknown);
    window.until_text(window.terminal_of(id), battery::SECRET);
    assert_eq!(studio.starts(Role::ClaudeCode)[1].how, Opened::Resumed);
    window.stop(id);
    let phase = &window.session(id).phase;
    let is_ended = matches!(phase, Phase::Agent(SessionState::Ended { .. }));
    assert!(is_ended, "{phase:?}");
    quit(window);
}

/// Tarda los tres segundos que le da su definición para salir. Cerrar la app con uno así lo mira
/// `al_cerrar_la_app_no_queda_ningun_agente`, y que antes se le pide bien, los tests del gestor.
#[test]
fn a_una_que_no_hace_caso_de_ctrl_c_se_la_para_igual() {
    let studio = Studio::new();
    studio.install(Role::Codex, &battery::stubborn());
    let mut window = Window::open_with_sessions(studio.config());
    let id = window.create(Role::Codex, &studio.path("suelta"), false);
    window.play(id, 1);
    window.stop(id);
    wait_gone(studio.pids(Role::Codex)[0]);
    // Con lo que acaba uno al que se mata.
    let killed = if cfg!(windows) { 1 } else { 128 + 9 };
    assert_eq!(window.session(id).phase, Phase::Agent(ended(killed)));
    quit(window);
}

/// Un hijo, un nieto y otro que se suelta, en Windows si puede: no puede. A uno se le para, y el
/// otro sale él solo y los deja.
#[test]
fn no_queda_nada_de_lo_que_lanzo_un_agente() {
    let studio = Studio::new();
    let loose = Order::Child { detached: true };
    studio.install(Role::ClaudeCode, &first([loose], &battery::family()));
    let mut window = Window::open_with_sessions(studio.config());
    for exits_alone in [false, true] {
        let id = window.create(Role::ClaudeCode, &studio.path("suelta"), false);
        window.until_state(id, SessionState::Idle);
        let pids = studio.pids(Role::ClaudeCode);
        assert_eq!(pids.len(), if cfg!(windows) { 3 } else { 4 });
        pids.iter().copied().for_each(assert_alive);
        if exits_alone {
            window.press_enter(window.terminal_of(id));
            window.until_state(id, ended(0));
            wait_gone(pids[0]);
            assert!(pids[1..].iter().any(|&pid| is_alive(pid)), "{pids:?}");
            window.ask(SessionCommand::Archive { session: id });
        } else {
            window.ask(SessionCommand::Stop { session: id });
        }
        window.until("que se cierre", |window| {
            window.session(id).terminal.is_none()
        });
        pids.into_iter().for_each(wait_gone);
    }
    quit(window);
}

/// Codex y opencode solo saben seguir la última de la carpeta, que en una que ha elegido el
/// usuario puede ser la de otra sesión. A Claude Code se le puede pedir una por su
/// identificador, pero aquí no llegó a trabajar, y no hay ninguna.
#[test]
fn si_no_hay_conversacion_que_seguir_empieza_otra_y_se_dice() {
    let studio = Studio::new();
    let mut window = Window::open_with_sessions(studio.config());
    let folder = studio.path("suelta");
    for (role, steps, opening) in [
        (Role::ClaudeCode, 0, Opening::New),
        (Role::Codex, 1, Opening::NotResumed),
        (Role::OpenCode, 1, Opening::NotResumed),
    ] {
        studio.install(role, &battery::turn(role));
        let id = window.create(role, &folder, false);
        window.play(id, steps);
        window.stop(id);
        let info = window.resume(id, Resume::Previous, SessionState::Idle);
        assert_eq!(info.opening, Some(opening), "{role:?}");
        let starts = studio.starts(role);
        assert_eq!(starts.len(), 2);
        assert_eq!([starts[0].how, starts[1].how], [Opened::New; 2]);
        // No se le vuelve a dar el identificador de la primera.
        let is_same = starts[0].args == starts[1].args;
        assert_eq!(is_same, role != Role::ClaudeCode, "{starts:?}");
    }
    quit(window);
}

/// El núcleo tiene un solo hilo para todas las sesiones. El plan pide 100 MiB; se escriben 1.000,
/// para que no acaben antes que el aviso ni con la máquina a tope, y no se espera a que pasen.
///
/// Lo que prueba es que el aviso llega mientras la otra sigue escribiendo, con el minuto de tope
/// de cualquier espera. Uno que tardara unos segundos pasaría: cuánto tarda no lo mira nadie aquí,
/// porque en una máquina cargada cualquier tope pequeño falla.
#[test]
fn el_aviso_de_una_no_espera_a_otra_que_escribe_sin_parar() {
    let studio = Studio::new();
    studio.install(Role::ClaudeCode, &battery::flood(1000));
    studio.install(Role::Codex, &battery::turn(Role::Codex));
    let mut window = Window::open_with_sessions(studio.config());
    let folder = studio.path("suelta");
    let [writer, asker] =
        [Role::ClaudeCode, Role::Codex].map(|role| window.create(role, &folder, false));
    // A la vista, que es cuando más da que hacer.
    window.show(&[writer], false);
    window.play(asker, 1);
    window.play(writer, 1);
    let terminal = window.terminal_of(writer);
    let lines = move |window: &Window| -> u64 {
        let screen = window.panes.get(&terminal);
        let screen = screen.and_then(|pane| pane.screen.as_ref());
        screen.map_or(0, |screen| screen.lines.last)
    };
    window.until("que escriba", |window| lines(window) > 1000);
    window.press_enter(window.terminal_of(asker));
    window.until_state(asker, TURN[2]);
    assert_eq!(window.sessions.waiting, [asker]);
    // La otra no ha acabado, y sigue.
    let working = Phase::Agent(SessionState::Working);
    assert_eq!(window.session(writer).phase, working);
    let seen = lines(&window);
    window.until("que siga", |window| lines(window) > seen + 1000);
    // Pararla bien serían tres segundos: hasta que acabe no lee ningún Ctrl+C.
    kill(studio.pids(Role::ClaudeCode)[0]);
    window.until("que acabe", |window| {
        matches!(
            window.session(writer).phase,
            Phase::Agent(SessionState::Ended { .. })
        )
    });
    assert_eq!(window.session(asker).phase, Phase::Agent(TURN[2]));
    quit(window);
}

/// Si a este proceso le toca hacer de app, crea una sesión con cada agente, cada una en su
/// worktree, les da esos pasos y espera a que la maten.
fn is_app(steps: [usize; 3]) -> bool {
    let Some(config) = App::config() else {
        return false;
    };
    let repo = std::env::current_dir().unwrap();
    let file = config.sessions_dir.join("sessions.json");
    let mut window = Window::open_with_sessions(config);
    let ids = Role::ALL.map(|role| window.create(role, &repo, true));
    for (id, steps) in ids.into_iter().zip(steps) {
        window.play(id, steps);
    }
    // Un estado se ve antes de guardarse. Al lanzar un agente se guarda que no ha trabajado, y
    // si la mataran con eso en el disco, la siguiente no buscaría su conversación.
    let expected = steps.map(|steps| if steps > 0 { json!(true) } else { json!(null) });
    wait_for("que se guarde", || saved_worked(&file) == expected);
    App::wait_to_be_killed();
    true
}

/// Lo que hay guardado de si cada agente ha llegado a trabajar: `null` es que no se sabe. Nada si
/// el archivo no está o se está cambiando.
fn saved_worked(file: &Path) -> Vec<Value> {
    let saved = fs::read(file).unwrap_or_default();
    let saved: Value = serde_json::from_slice(&saved).unwrap_or_default();
    let sessions = saved["sessions"].as_array().into_iter().flatten();
    let worked = sessions.map(|session| session["launch"]["worked"].clone());
    worked.collect()
}

/// Abre la app después de haber matado a la otra. Están las tres, paradas y cada una en su
/// carpeta, y no se relanza ninguna hasta que lo pide la interfaz.
#[track_caller]
fn open_again(studio: &Studio) -> (Window, [SessionId; 3]) {
    let mut window = Window::open_with_sessions(studio.config());
    // Cuando contesta a algo que se le pide después, ya habría empezado a relanzarlas.
    let folder = studio.path("no está");
    window.ask(SessionCommand::LookAt { folder });
    window.until("la respuesta", |window| {
        let last = window.others.last();
        matches!(last, Some(Event::FolderLooked { .. }))
    });
    let sessions = &window.sessions;
    assert!(!sessions.restore_skipped, "{sessions:?}");
    assert_eq!(sessions.problem, None);
    let list: &[SessionInfo; 3] = sessions.list[..].try_into().unwrap();
    for (info, role) in list.iter().zip(Role::ALL) {
        assert_eq!(info.agent.as_str(), role.id());
        assert_eq!(info.phase, Phase::Stopped(Stopped::Closed));
        let starts = studio.starts(role);
        assert_eq!(starts.len(), 1, "{starts:?}");
        assert_eq!(info.folder.as_ref(), Some(&starts[0].cwd));
        assert!(info.own_folder);
    }
    let ids = list.each_ref().map(|info| info.id);
    window.ask(SessionCommand::Restore);
    (window, ids)
}

/// Criterio 2: con las tres en marcha se mata a la app, que no se entera, y otra las restaura.
///
/// Lo que queda vivo es lo que dice `KillTree` (`crates/core/tg-pty/src/spec.rs`). En Windows,
/// nada. En Linux y macOS, lo que un agente haya lanzado en segundo plano, y eso ya no lo ve
/// nadie: la app nueva trabaja en la misma carpeta sin saberlo.
#[test]
fn matar_la_app_y_abrir_otra_las_restaura_donde_estaban() {
    const TEST: &str = "battery::matar_la_app_y_abrir_otra_las_restaura_donde_estaban";
    // Trabajando, pidiendo permiso y con el turno acabado.
    if is_app([1, 2, 4]) {
        return;
    }
    let studio = Studio::new();
    let turn = battery::turn;
    let loose = Order::Child { detached: true };
    studio.install(Role::ClaudeCode, &turn(Role::ClaudeCode));
    studio.install(Role::Codex, &first([loose], &turn(Role::Codex)));
    studio.install(
        Role::OpenCode,
        &first([Order::Family], &turn(Role::OpenCode)),
    );
    let app = App::start(&studio, TEST);
    let branch = |folder: &Path| studio.git(folder, &["branch", "--show-current"]);
    let before = Role::ALL.map(|role| {
        let folder = studio.starts(role).remove(0).cwd;
        (branch(&folder), folder)
    });
    let mut pids: Vec<u32> = Role::ALL
        .iter()
        .flat_map(|&role| studio.pids(role))
        .collect();
    // El de Codex va detrás de él. En Windows no ha podido ni lanzarlo.
    let loose = (!cfg!(windows)).then(|| Survivor(pids.remove(2)));
    assert_eq!(pids.len(), 5);
    pids.iter().copied().for_each(assert_alive);
    loose.iter().for_each(Survivor::assert_alive);
    app.kill();
    pids.into_iter().for_each(wait_gone);

    let (mut window, ids) = open_again(&studio);
    for ((id, role), (branch, folder)) in ids.into_iter().zip(Role::ALL).zip(before) {
        window.until_state(id, SessionState::Idle);
        assert_eq!(window.session(id).opening, Some(Opening::Resumed));
        window.until("la rama", |window| {
            window.session(id).git.branch.as_ref() == Some(&branch)
        });
        let args = match role {
            Role::ClaudeCode => "--continue",
            Role::Codex => "resume --no-daemon --last",
            Role::OpenCode => "--standalone --continue",
        };
        let resumed = Started {
            args: args.to_owned(),
            cwd: folder,
            how: Opened::Resumed,
        };
        assert_eq!(studio.starts(role)[1..], [resumed]);
    }
    // Y se puede seguir trabajando.
    window.play(ids[0], 2);
    assert_eq!(window.sessions.waiting, [ids[0]]);
    assert_eq!(window.sessions.leftovers, []);
    loose.iter().for_each(Survivor::assert_alive);
    quit(window);
}

/// La app no ha podido apuntar que no llegaron a trabajar, porque con el agente vivo no se sabe.
/// Así que pide seguir una conversación que no existe.
#[test]
fn matar_la_app_sin_haberles_escrito_nada_y_abrir_otra() {
    const TEST: &str = "battery::matar_la_app_sin_haberles_escrito_nada_y_abrir_otra";
    if is_app([0; 3]) {
        return;
    }
    let studio = Studio::new();
    for role in Role::ALL {
        studio.install(role, &battery::turn(role));
    }
    let app = App::start(&studio, TEST);
    app.kill();
    let (mut window, ids) = open_again(&studio);
    // Codex y opencode empiezan otra ellos solos.
    for (id, role) in [(ids[1], Role::Codex), (ids[2], Role::OpenCode)] {
        window.until_state(id, SessionState::Idle);
        assert_eq!(studio.starts(role)[1].how, Opened::Another);
    }
    // Claude Code dice que no la hay, y acaba. No se empieza otra sin que lo pida el usuario:
    // puede que la haya, y que el fallo sea otro.
    let claude = ids[0];
    window.show(&[claude], false);
    window.until_state(claude, ended(1));
    window.until_text(window.terminal_of(claude), "no hay ninguna conversación");
    window.resume(claude, Resume::Previous, ended(1));
    window.resume(claude, Resume::New, SessionState::Idle);
    let starts = studio.starts(Role::ClaudeCode);
    let how: Vec<_> = starts.iter().map(|started| started.how).collect();
    let missing = Opened::Missing;
    assert_eq!(how, [Opened::New, missing, missing, Opened::New]);
    let is_by_id = starts[2].args.starts_with("--resume ");
    assert!(starts[1].args == "--continue" && is_by_id, "{starts:?}");
    quit(window);
}
