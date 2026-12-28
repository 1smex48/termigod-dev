//! Los guiones de la batería de P42 (`fake_agent::battery`): qué enseñaría la barra de
//! sesiones en cada paso, y cómo acaban.
//!
//! Se ejecutan por tuberías, con todos los Intro ya escritos, y lo que cuentan pasa por el
//! núcleo de terminal y por `StatusTracker`, que son los de la app. Uno se ejecuta también
//! en un terminal entero, paso a paso; con el núcleo delante, es de P42.

use std::fs::{self, File};
use std::io::{self, Write};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use tg_agent::{ProcessExit, StatusTracker};
use tg_pty::{CommandSpec, Program, ProgramSpec};
use tg_term::{ProgramExit, TermUpdate, TerminalHost, Updates};
use tg_testkit::fake_agent::battery::{self, SECRET};
use tg_testkit::fake_agent::{Cast, FloodCheck, LIFETIME_VAR, Opened, Report, Role, Script};
use tg_types::{GridSize, SessionState, WaitReason};
use tg_vt::{InputConfig, Key, Modifiers, TermEvent, TerminalBackend, TerminalOptions};
use tg_vt_ghostty::GhosttyBackend;

use crate::support::{LIMIT, is_alive, received, wait_gone};
use crate::terminal::{block_on, host, open_spec, press};

/// Lo que se ve de una sesión que nadie mira, si no es lo mismo que antes, y si algo suyo
/// sigue trabajando.
type Shown = (SessionState, bool);

/// Lo que ha dado un guion.
struct Watched {
    shown: Vec<Shown>,
    output: Vec<u8>,
    launch: Vec<Report>,
}

/// Ejecuta el guion en `role`, con eso ya escrito y nada más. Detrás se acaba la entrada.
fn watch(role: Role, script: &Script, typed: &str) -> Watched {
    watch_in(&Cast::new().unwrap(), role, script, typed)
}

/// Lo mismo, en ese reparto. Estrenar uno puede costar más que lanzar unas cuantas veces el
/// programa que lleva.
fn watch_in(cast: &Cast, role: Role, script: &Script, typed: &str) -> Watched {
    let program = cast.install(role, script).unwrap();
    let mut child = Command::new(program)
        .envs(cast.env())
        .env(LIFETIME_VAR, "90000")
        .current_dir(cast.dir())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    input.write_all(typed.as_bytes()).unwrap();
    drop(input);
    let output = child.wait_with_output().unwrap();
    // Se ve también en la pantalla: solo ahí va seguida de un salto de línea.
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains(&format!("{SECRET}\r\n")), "{script}");
    let (mut session, mut shown) = told(&output.stdout);
    let code = output.status.code().unwrap();
    session.process_ended(ProcessExit::Code(code));
    see(&session, &mut shown);
    Watched {
        shown,
        output: output.stdout,
        launch: cast.launches(role).unwrap().pop().unwrap(),
    }
}

/// Lo que se ve de una sesión con esa salida, y cómo se queda.
fn told(output: &[u8]) -> (StatusTracker, Vec<Shown>) {
    let mut session = StatusTracker::new();
    let mut shown = Vec::new();
    for event in events(output) {
        if let TermEvent::ProgramStatus(status) = event {
            for text in [&status.app, &status.title, &status.message] {
                assert_eq!(text, SECRET);
            }
            session.report(&status);
            see(&session, &mut shown);
        }
    }
    (session, shown)
}

/// Apunta lo que se ve ahora, si no es lo mismo que antes.
fn see(session: &StatusTracker, shown: &mut Vec<Shown>) {
    let now = (session.state(), session.is_anything_working());
    if shown.last() != Some(&now) {
        shown.push(now);
    }
}

/// Lo que cuenta el núcleo de terminal de esa salida.
fn events(output: &[u8]) -> Vec<TermEvent> {
    let options = TerminalOptions {
        scrollback_lines: 100,
        scrollback_max_bytes: None,
        grapheme_clustering: true,
        resize_pulls_scrollback: false,
        kitty_image_storage_limit: 0,
    };
    let size = GridSize::new(80, 24).unwrap();
    let mut terminal = GhosttyBackend::new(size, options, InputConfig::ALL).unwrap();
    terminal.feed(output, &mut Vec::new()).unwrap();
    terminal.drain_events()
}

const IDLE: Shown = (SessionState::Idle, false);
const WORKING: Shown = (SessionState::Working, true);
const REVIEW: Shown = (SessionState::ReadyForReview { failed: false }, false);

const fn asks(is_working: bool) -> Shown {
    let reason = Some(WaitReason::Permission);
    (SessionState::NeedsAnswer { reason }, is_working)
}

const fn ended(code: i32) -> Shown {
    let exit_code = Some(code);
    (SessionState::Ended { exit_code }, false)
}

/// Si después se puede seguir la conversación, que es lo que hace falta para reanudar.
fn resumes(role: Role, script: &Script, typed: &str) -> bool {
    resumes_in(&Cast::new().unwrap(), role, script, typed)
}

/// Lo mismo, en ese reparto y en una carpeta nueva, que todavía no tiene ninguna conversación.
fn resumes_in(cast: &Cast, role: Role, script: &Script, typed: &str) -> bool {
    let program = cast.install(role, script).unwrap();
    let before = cast.launches(role).unwrap().len();
    let folder = cast.dir().join(format!("trabajo-{before}"));
    fs::create_dir(&folder).unwrap();
    let run = |args: &[&str]| {
        let mut command = Command::new(&program);
        command.args(args).envs(cast.env()).current_dir(&folder);
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        // Si no hay nada que seguir, puede haber acabado antes de leer.
        let _ = input.write_all(typed.as_bytes());
        drop(input);
        child.wait().unwrap();
    };
    run(&[]);
    run(match role {
        Role::ClaudeCode | Role::OpenCode => &["--continue"],
        Role::Codex => &["resume", "--last"],
    });
    let launch = cast.launches(role).unwrap().remove(before + 1);
    let is_resumed =
        |report: &Report| matches!(report, Report::Opened { how, .. } if *how == Opened::Resumed);
    launch.iter().any(is_resumed)
}

/// Tres a la vez: es este, uno en cada agente. Los tres pasan por lo mismo, aunque opencode
/// no diga nunca que ha terminado.
#[test]
fn un_turno_entero_pasa_por_todos_los_estados() {
    let all = [IDLE, WORKING, asks(false), WORKING, REVIEW, ended(0)];
    for role in Role::ALL {
        let script = battery::turn(role);
        for steps in 0..=5 {
            let watched = watch(role, &script, &"\r".repeat(steps));
            // Con cada Intro, uno más. Sin más entrada acaba bien, esté donde esté.
            let mut expected = all[..=steps.min(4)].to_vec();
            expected.push(ended(0));
            assert_eq!(watched.shown, expected, "{role:?}, {steps}");
            let says_done = String::from_utf8(watched.output)
                .unwrap()
                .contains("state=done");
            assert_eq!(says_done, steps >= 4 && role != Role::OpenCode);
        }
        let left = watch(role, &script, "\r\x03\x03");
        assert_eq!(left.shown, [IDLE, WORKING, ended(0)]);
        // Hay algo que seguir desde que se le escribe, y no antes.
        assert!(!resumes(role, &script, ""));
        assert!(resumes(role, &script, "\r"));
        let title = |event| matches!(event, TermEvent::Title(title) if title == SECRET);
        assert!(events(&left.output).into_iter().any(title));
    }
}

/// En el terminal de la app no hay nada escrito de antemano: cada Intro se pulsa cuando ya ha
/// llegado el estado de antes.
#[test]
fn en_un_terminal_cada_intro_es_un_paso() {
    let cast = Cast::new().unwrap();
    let role = Role::Codex;
    let program = cast.install(role, &battery::turn(role)).unwrap();
    let host = host();
    let spec = open_spec(&program, &[], cast.dir(), cast.env());
    let id = block_on(host.open(spec)).unwrap();
    let (_, mut updates) = block_on(host.attach(id)).unwrap();
    let mut session = StatusTracker::new();
    let steps = [IDLE, WORKING, asks(false), WORKING, REVIEW, ended(0)];
    for (step, (state, _)) in steps.into_iter().enumerate() {
        if step > 0 {
            let enter = press(Key::Enter, Modifiers::NONE);
            block_on(host.input(id, enter)).unwrap();
        }
        while session.state() != state {
            let update = block_on(updates.next());
            let update: TermUpdate = update.unwrap();
            for event in update.events {
                if let TermEvent::ProgramStatus(status) = event {
                    session.report(&status);
                }
            }
            if let Some(ProgramExit::Code(code)) = update.exit {
                session.process_ended(ProcessExit::Code(code));
            }
        }
    }
}

#[test]
fn salir_de_golpe_trabajando_deja_su_codigo() {
    let script = battery::crash(7);
    let watched = watch(Role::Codex, &script, "\r\r");
    assert_eq!(watched.shown, [IDLE, WORKING, ended(7)]);
    assert!(resumes(Role::Codex, &script, "\r\r"));
}

/// El caso por el que a git no se le pregunta por el estado, sino por si algo trabaja.
#[test]
fn una_conversacion_hija_sigue_trabajando_mientras_la_raiz_espera() {
    let expected = [
        IDLE,
        WORKING,
        // La raíz pide permiso, y la hija sigue.
        asks(true),
        // La hija acaba, y la raíz sigue esperando.
        asks(false),
        WORKING,
        REVIEW,
        ended(0),
    ];
    let script = battery::busy_child();
    let watched = watch(Role::OpenCode, &script, "\r\r\r\r\r\r");
    assert_eq!(watched.shown, expected);
    assert!(resumes(Role::OpenCode, &script, "\r"));
}

/// Los de la revisión, por una tubería: aquí se ve cada estado. Lo que les llega y lo que enseñan
/// lo mira `review.rs`, en un terminal.
///
/// Cada agente va en un hilo y con un solo reparto: entre los tres se lanzan 51 programas.
#[test]
fn los_de_la_revision_cuentan_un_turno_y_lo_suyo() {
    let batch = "\x1b[200~uno\ndos\x1b[201~";
    let typed = |after: &str| format!("\r{batch}{batch}{after}");
    let check = |role| {
        let cast = Cast::new().unwrap();
        let review = battery::review(role, &[], &[]);
        let watched = watch_in(&cast, role, &review, &typed("\r\r"));
        let expected = [IDLE, WORKING, REVIEW, WORKING, REVIEW, ended(0)];
        assert_eq!(watched.shown, expected, "{role:?}");
        // Sin el Intro, el lote no se manda.
        let watched = watch_in(&cast, role, &review, &typed(""));
        assert_eq!(watched.shown, [IDLE, WORKING, REVIEW, ended(0)]);

        let blocked = battery::review_blocked(role, &[]);
        let watched = watch_in(&cast, role, &blocked, &typed("\r\r"));
        let expected = [
            IDLE,
            WORKING,
            REVIEW,
            asks(false),
            WORKING,
            REVIEW,
            ended(0),
        ];
        assert_eq!(watched.shown, expected, "{role:?}");
        // Con el primer trozo todavía no pide nada.
        let watched = watch_in(&cast, role, &blocked, &format!("\r{batch}\r"));
        assert_eq!(watched.shown, [IDLE, WORKING, REVIEW, ended(0)]);

        let menu = battery::review_menu(role, &[]);
        let watched = watch_in(&cast, role, &menu, &typed("\r\r"));
        assert_eq!(watched.shown, [IDLE, WORKING, REVIEW, ended(0)]);
        for script in [&review, &blocked, &menu] {
            assert!(!resumes_in(&cast, role, script, ""));
            assert!(resumes_in(&cast, role, script, "\r"));
        }
    };
    thread::scope(|scope| {
        for role in Role::ALL {
            scope.spawn(move || check(role));
        }
    });
}

/// Lo que puede hacer Claude Code (nota 0015, «paquete P38», punto 10): contar que está
/// en reposo cuando no puede trabajar.
#[test]
fn con_el_inicio_de_sesion_delante_no_hay_manera_de_que_trabaje() {
    let script = battery::login();
    let watched = watch(Role::ClaudeCode, &script, "hola\r\r\r");
    assert_eq!(watched.shown, [IDLE, ended(0)]);
    assert_eq!(received(&watched.launch), b"hola\r\r\r");
    assert!(!resumes(Role::ClaudeCode, &script, "\r\r"));
}

#[test]
fn uno_que_no_cuenta_nada_tiene_igual_su_conversacion() {
    let script = battery::silent();
    let watched = watch(Role::Codex, &script, "\r\r");
    assert_eq!(watched.shown, [ended(0)]);
    assert!(resumes(Role::Codex, &script, "\r"));
    // Hace lo suyo, y se ve.
    let text = String::from_utf8(watched.output).unwrap();
    assert!(text.contains("Trabajo") && text.contains("He terminado"));
}

/// Ni en reposo ni trabajando: si hiciera caso en alguno de los dos, cerrarlo ahí no probaría
/// que se mata a quien no quiere salir.
#[test]
fn uno_que_no_hace_caso_de_ctrl_c_no_sale_nunca() {
    let script = battery::stubborn();
    let typed = "\x03\x03\x03\r\x03\x03\x03\r";
    let watched = watch(Role::Codex, &script, typed);
    // Solo acaba porque ya no queda nadie que le escriba.
    assert_eq!(watched.shown, [IDLE, WORKING, ended(0)]);
    assert_eq!(received(&watched.launch), typed.as_bytes());
    assert!(resumes(Role::Codex, &script, "\r"));
}

#[test]
fn el_que_lanza_hijos_y_nietos_dice_quienes_son() {
    let cast = Cast::new().unwrap();
    let program = cast.install(Role::Codex, &battery::family()).unwrap();
    // Esta no se cierra mientras dura el test.
    let (input, _open) = io::pipe().unwrap();
    // En un archivo y no por una tubería, que también tienen los hijos.
    let output = cast.dir().join("salida");
    let ours = cast.env().map(|(name, value)| (name.into(), value));
    let program = Program::spawn(ProgramSpec {
        command: CommandSpec::Args {
            program,
            args: Vec::new(),
        },
        cwd: cast.dir().into(),
        env: std::env::vars_os().chain(ours).collect(),
        stdin: Some(input.into()),
        stdout: Some(File::create(&output).unwrap().into()),
        stderr: None,
    });
    let program = program.unwrap();
    let start = Instant::now();
    let pids = loop {
        let launches = cast.launches(Role::Codex).unwrap();
        let reports = launches.iter().flatten();
        let pids = reports.filter_map(|report| match report {
            Report::Pid(pid) | Report::Child(pid) => Some(*pid),
            _ => None,
        });
        let pids: Vec<_> = pids.collect();
        if pids.len() == 3 {
            break pids;
        }
        assert!(start.elapsed() < LIMIT, "{launches:?}");
        thread::sleep(Duration::from_millis(5));
    };
    // Con los dos en marcha se queda en reposo.
    while told(&fs::read(&output).unwrap()).1 != [IDLE] {
        assert!(start.elapsed() < LIMIT, "no llega a estar en reposo");
        thread::sleep(Duration::from_millis(5));
    }
    assert!(pids.iter().all(|&pid| is_alive(pid)), "{pids:?}");
    drop(program);
    pids.into_iter().for_each(wait_gone);
}

#[test]
fn el_que_escribe_mucho_termina_y_no_le_falta_nada() {
    let script = battery::flood(1);
    let watched = watch(Role::ClaudeCode, &script, "\r\r");
    assert_eq!(watched.shown, [IDLE, WORKING, REVIEW, ended(0)]);
    assert!(resumes(Role::ClaudeCode, &script, "\r"));
    let mut check = FloodCheck::default();
    check.feed(&watched.output);
    assert_eq!(check.finish().problem(1), None);
}
