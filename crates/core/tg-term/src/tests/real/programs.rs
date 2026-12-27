//! Los guiones de `fake-agent`, en los tres sistemas.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use tg_pty::ClosePolicy;
use tg_testkit::fake_agent::{self, CtrlC, FloodCheck, Order, Report, Script};
use tg_types::SessionState;
use tg_vt::{Key, Modifiers, ProgramState, PromptMark, TermEvent};

use super::super::status::tracker;
use super::super::support::{Listener, Viewer, cell_px, size, wait};
#[cfg(windows)]
use super::system_program;
use super::{Session, is_alive, kill, new_host, spec_of, wait_gone};
use crate::{OpenSpec, ProgramExit, TerminalHost};

fn write(text: &str) -> Order {
    Order::Write(text.into())
}

/// Un programa que repinta con el modo 2026 no se ve nunca a medias, aunque
/// escriba cada pantalla en varios trozos.
#[test]
fn una_pantalla_sincronizada_no_se_ve_a_medias() {
    const PARTS: usize = 3;
    const TURNS: usize = 20;
    // Los trozos de una ráfaga tienen que caber en los 150 ms que dura una
    // retención, y en Windows se han visto 15 en cada orden de `fake-agent`.
    let script = (0..=TURNS)
        .flat_map(|turn| {
            let part = write(&format!("cuadro {turn}\r\ncuadro {turn}\r\n"));
            let parts = [write("\x1b[H")].into_iter().chain(vec![part; PARTS - 1]);
            [Order::SyncBegin]
                .into_iter()
                .chain(parts)
                .chain([Order::SyncEnd])
        })
        .chain([Order::Hang]);
    let mut session = Session::start(script.collect::<Vec<_>>());
    let last = format!("cuadro {TURNS}");
    let mut seen = Vec::new();
    while session.viewer.rows()[3] != last {
        session.viewer.step("la última pantalla");
        seen.push(session.viewer.rows()[..4].to_vec());
    }
    let torn = seen
        .iter()
        .filter(|rows| rows.iter().any(|row| *row != rows[0]))
        .count();
    // Si la máquina se para a mitad de una, la retención vence, y entonces sí se
    // ve lo que falta de esa.
    let expired = session.control.count("vence");
    assert!(
        torn <= expired * PARTS,
        "{torn} a medias y {expired} vencidas: {seen:#?}"
    );
}

#[test]
fn la_pantalla_alternativa_no_toca_la_de_siempre() {
    let mut session = Session::start([
        write("antes"),
        Order::AltEnter,
        Order::Raw,
        write("\x1b[Hdentro"),
        Order::Read(Some(b"q".to_vec())),
        Order::AltLeave,
        Order::Hang,
    ]);
    session.viewer.until_text("dentro");
    assert!(session.viewer.screen.modes.alt_screen);
    assert!(!session.viewer.text().contains("antes"));
    session.type_text("q");
    session.viewer.until_text("antes");
    assert!(!session.viewer.screen.modes.alt_screen);
    assert!(!session.viewer.text().contains("dentro"));
}

/// Un programa que pregunta y espera la respuesta la recibe.
#[test]
fn las_preguntas_tienen_respuesta() {
    let ask = |bytes: &str| Order::Query {
        timeout_ms: 60_000,
        bytes: bytes.into(),
    };
    let mut session = Session::start([
        ask("\x1b[c"),
        write("\x1b[3;5H"),
        ask("\x1b[6n"),
        ask("\x1b]11;?\x1b\\"),
        Order::Exit(0),
    ]);
    assert_eq!(session.until_end(), ProgramExit::Code(0));
    let answers: Vec<_> = session
        .reports()
        .into_iter()
        .map(|report| match report {
            Report::Reply { bytes, .. } => String::from_utf8(bytes).unwrap(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(answers.len(), 3, "{answers:?}");
    assert!(answers[0].starts_with("\x1b[?"), "{answers:?}");
    assert_eq!(answers[1], "\x1b[3;5R");
    // El color del tema.
    assert_eq!(answers[2], "\x1b]11;rgb:1010/1010/1010\x1b\\");
}

#[test]
fn llega_entero_lo_que_escribe_un_programa_sin_parar() {
    const MIB: u32 = 8;
    // `fake-agent` no empieza hasta que hay quien lo cuente.
    let mut session = Session::start_with(
        [
            Order::Raw,
            write("listo"),
            Order::Read(Some(b"q".to_vec())),
            Order::Flood(MIB),
            Order::Exit(0),
        ],
        |spec| spec.spawn.size = size(120, 30),
    );
    session.viewer.until_text("listo");
    *session.control.flood.lock().unwrap() = Some(FloodCheck::default());
    session.type_text("q");
    session
        .viewer
        .until("el fin de flujo", |viewer| viewer.output_ended);
    let flood = session.control.flood.lock().unwrap().take().unwrap();
    assert_eq!(flood.finish().problem(MIB), None);
    // Y al ritmo del que mira, no uno por trozo.
    session.viewer.until_exit();
    let made = session.control.count("fotograma");
    assert!(
        made <= session.viewer.frames + 3,
        "{made} fotogramas hechos"
    );
}

/// En plena inundación, con el programa a medio gigabyte del final.
#[test]
fn con_un_programa_que_no_para_las_ordenes_llegan_enseguida() {
    const MIB: usize = 1024;
    let mut session = Session::start_with(
        [
            Order::OnCtrlC(CtrlC::Exit(7)),
            Order::Flood(MIB as u32),
            Order::Exit(0),
        ],
        |spec| spec.spawn.size = size(120, 30),
    );
    // Para no guardar lo que escribe.
    *session.control.flood.lock().unwrap() = Some(FloodCheck::default());
    let control = Arc::clone(&session.control);
    let fed = || control.fed_bytes.load(Ordering::Relaxed);
    session
        .viewer
        .until("que empiece", |_| fed() > 4 * 1024 * 1024);
    wait(session.host.resize(session.id, size(100, 20), cell_px())).unwrap();
    session.viewer.until("el tamaño nuevo", |viewer| {
        viewer.screen.size == size(100, 20)
    });
    session.press(Key::Char('c'), Modifiers::CTRL);
    assert_eq!(session.viewer.until_exit(), ProgramExit::Code(7));
    assert!(fed() < MIB / 2 * 1024 * 1024, "{} bytes", fed());
}

#[test]
fn se_puede_cerrar_a_un_programa_que_no_para() {
    let mut session = Session::start([Order::Pid, Order::Flood(1024), Order::Exit(0)]);
    let pid = session.report("su número", |report| match report {
        Report::Pid(pid) => Some(*pid),
        _ => None,
    });
    session.close();
    session.viewer.until_ended();
    assert_eq!(session.viewer.failure, None);
    wait_gone(pid);
}

/// Acaba de golpe, con la pantalla alternativa puesta y una ráfaga sin cerrar:
/// se sabe cómo acabó, y lo último que escribió se ve.
#[test]
fn una_salida_brusca_deja_ver_lo_ultimo() {
    let mut session = Session::start([
        Order::AltEnter,
        Order::SyncBegin,
        write("\x1b[Hlo último"),
        Order::Die(3),
    ]);
    session.viewer.until_text("lo último");
    assert_eq!(session.viewer.until_exit(), ProgramExit::Code(3));
    session
        .viewer
        .until("el fin de flujo", |viewer| viewer.output_ended);
    // Sigue ahí hasta que alguien lo cierre, también para uno que llega ahora.
    let late = Viewer::attach(&session.host, session.id);
    assert_eq!(late.text(), "lo último");
    session.close();
    session.viewer.until_ended();
}

/// Sale el programa y deja un hijo con el terminal: la salida se cuenta ya, y al
/// cerrar no queda ninguno.
#[test]
fn si_queda_un_hijo_al_cerrar_acaba_tambien() {
    let mut session = Session::start([Order::Child { detached: false }, Order::Exit(4)]);
    let child = session.child();
    assert_eq!(session.viewer.until_exit(), ProgramExit::Code(4));
    // En Linux y macOS, al salir el programa le quitan el terminal al hijo.
    #[cfg(windows)]
    assert!(!session.viewer.output_ended && is_alive(child));
    session.close();
    session.viewer.until_ended();
    assert!(session.viewer.output_ended);
    wait_gone(child);
}

/// En un terminal de usuario, lo que se soltó con permiso sigue vivo, y no
/// impide cerrar.
#[test]
fn un_hijo_suelto_no_impide_cerrar() {
    let mut session = Session::start_with([Order::Child { detached: true }, Order::Hang], |spec| {
        spec.spawn.on_close = ClosePolicy::LeaveDetached
    });
    let child = session.child();
    session.close();
    session.viewer.until_ended();
    let alive = is_alive(child);
    kill(child);
    assert!(alive);
    assert_eq!(session.viewer.failure, None);
    wait_gone(child);
}

#[test]
fn lo_que_se_teclea_llega_al_programa() {
    let mut session = Session::start([
        Order::Raw,
        write("listo"),
        Order::Read(Some(b"\r".to_vec())),
        Order::Exit(0),
    ]);
    session.viewer.until_text("listo");
    session.type_text("hola ñ 漢\n");
    assert_eq!(session.until_end(), ProgramExit::Code(0));
    assert_eq!(session.received(), "hola ñ 漢\r");
}

#[test]
fn los_eventos_del_programa_llegan() {
    let mut session = Session::start([
        Order::Title("compilando".into()),
        Order::Osc7("file:///tmp".into()),
        Order::Osc133("A".into()),
        write("$ "),
        Order::Osc7501("state=working:app=prueba".into()),
        write("\x1b]9;hecho\x07"),
        write("\x07"),
        Order::Exit(0),
    ]);
    session.viewer.until_exit();
    session
        .viewer
        .until("el fin de flujo", |viewer| viewer.output_ended);
    let seen = &session.viewer.events;
    let has = |wanted: &dyn Fn(&TermEvent) -> bool| {
        assert!(seen.iter().any(wanted), "{seen:?}");
    };
    has(&|event| *event == TermEvent::Title("compilando".into()));
    has(&|event| *event == TermEvent::Cwd("file:///tmp".into()));
    has(&|event| *event == TermEvent::Bell);
    has(&|event| {
        matches!(
            event,
            TermEvent::Prompt {
                mark: PromptMark::PromptStart,
                ..
            }
        )
    });
    has(&|event| {
        matches!(event, TermEvent::ProgramStatus(status)
            if status.state == ProgramState::Working && status.app == "prueba")
    });
    has(&|event| matches!(event, TermEvent::Notification { body, .. } if body == "hecho"));
}

#[test]
fn el_programa_se_entera_del_tamano_nuevo() {
    let mut session = Session::start([Order::WatchSize(100_000), Order::Hang]);
    let wait_size = |session: &mut Session, cols, rows| {
        session.report(&format!("{cols}x{rows}"), |report| {
            (*report == Report::Size(Some((cols, rows)))).then_some(())
        });
    };
    wait_size(&mut session, 80, 24);
    wait(session.host.resize(session.id, size(100, 30), cell_px())).unwrap();
    wait_size(&mut session, 100, 30);
}

/// Con varios abiertos, cada uno haciendo una cosa, no queda nada.
#[test]
fn soltar_el_anfitrion_no_deja_ningun_programa_ni_ningun_hilo() {
    let sessions = [
        vec![Order::Pid, Order::Hang],
        vec![Order::Pid, Order::Child { detached: false }, Order::Hang],
        vec![Order::Pid, Order::Flood(1024), Order::Exit(0)],
        vec![Order::Pid, Order::Exit(0)],
    ];
    let (host, control) = new_host();
    let mut folders = Vec::new();
    let mut pids = Vec::new();
    for script in sessions {
        let count = script
            .iter()
            .filter(|order| matches!(order, Order::Pid | Order::Child { .. }))
            .count();
        let folder = Script::from(script).save_temp().unwrap();
        let agent = fake_agent::path().unwrap();
        let mut spec = spec_of(agent, &[folder.name()]);
        folder.dir().clone_into(&mut spec.spawn.cwd);
        control.take_output();
        let id = wait(host.open(spec)).unwrap();
        let mut viewer = Viewer::attach(&host, id);
        let started = || {
            let reports = fake_agent::reports(&control.output());
            reports
                .into_iter()
                .filter_map(|report| match report {
                    Report::Pid(pid) | Report::Child(pid) => Some(pid),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        viewer.until("los números", |_| started().len() == count);
        pids.extend(started());
        folders.push(folder);
    }
    drop(host);
    assert_eq!(Arc::strong_count(&control), 1);
    for pid in pids {
        wait_gone(pid);
    }
}

/// Uno que no hace caso de que le cierren el terminal. En Linux y macOS, un
/// programa que ignora el aviso. En Windows, la consola no deja ignorarlo, así
/// que es uno que no la usa: `conhost.exe --headless`, con la suya, sin ventana.
fn deaf_spec() -> OpenSpec {
    let agent = fake_agent::path().unwrap();
    let agent = agent.to_str().unwrap();
    #[cfg(windows)]
    let mut spec = spec_of(
        system_program("conhost.exe"),
        &["--headless", agent, "--hang"],
    );
    #[cfg(unix)]
    let mut spec = spec_of(
        "/bin/sh",
        &["-c", r#"trap '' HUP; exec "$0" --hang"#, agent],
    );
    spec.spawn.on_close = ClosePolicy::LeaveDetached;
    spec
}

#[test]
fn al_que_no_hace_caso_del_cierre_se_le_mata() {
    const GRACE: Duration = Duration::from_millis(500);
    let (mut host, control) = new_host();
    host.timing.close = GRACE;
    let folder = Script::default().save_temp().unwrap();
    let mut session = Session::open((host, control), folder, deaf_spec());
    // En Windows no dice nada en este terminal.
    #[cfg(unix)]
    session.viewer.until_text("listo");
    let start = Instant::now();
    session.close();
    let killed = if cfg!(unix) {
        ProgramExit::Signal(9)
    } else {
        ProgramExit::Code(1)
    };
    assert_eq!(session.viewer.until_exit(), killed);
    assert!(start.elapsed() >= GRACE);
    session.viewer.until_ended();
    assert_eq!(session.viewer.failure, None);
}

/// Un agente en una sesión que no se ve: se sabe en qué está hasta que acaba, y no se
/// hace ni un fotograma. En Windows, quien pregunta al arrancar es también la consola.
#[test]
fn de_un_programa_que_nadie_mira_se_sabe_en_que_esta() {
    let (host, control) = new_host();
    let script = Script::from([
        Order::Osc7501("state=working".into()),
        write("trabajando"),
        Order::Osc7501("state=working:id=orden".into()),
        Order::Osc7501("state=clear:id=orden".into()),
        Order::Osc7501("state=done".into()),
        Order::Exit(4),
    ]);
    let folder = script.save_temp().unwrap();
    let mut spec = spec_of(fake_agent::path().unwrap(), &[folder.name()]);
    folder.dir().clone_into(&mut spec.spawn.cwd);
    let id = wait(host.open(spec)).unwrap();
    let mut listener = Listener::attach(&host, id);
    listener.until("el final", |heard| {
        heard.exit.is_some() && heard.output_ended
    });
    assert_eq!(listener.heard.exit, Some(ProgramExit::Code(4)));
    let session = tracker(&listener.heard.events);
    let done = SessionState::ReadyForReview { failed: false };
    assert_eq!(session.state(), done, "{:?}", listener.heard.events);
    assert!(!session.is_anything_working());
    assert_eq!(control.count("fotograma"), 0);
    listener.close(&host, id);
}
