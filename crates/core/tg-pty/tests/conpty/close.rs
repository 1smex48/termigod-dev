//! Cerrar, soltar y matar, con las dos políticas.

use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use tg_pty::{ClosePolicy, CommandSpec, GridSize, PtySystem};
use tg_testkit::fake_agent::{self, Order, Report};
use windows_sys::Win32::Foundation::ERROR_ACCESS_DENIED;
use windows_sys::Win32::System::Threading::{
    CREATE_BREAKAWAY_FROM_JOB, CREATE_SUSPENDED, GetCurrentProcess, GetProcessHandleCount,
};

use crate::support::{
    AT_ONCE, BY_CONSOLE, Halfway, KILLED, LIMIT, Session, Watched, copy_handles, in_own_process,
    is_part, launch_outsider, part_command, part_spec, say, spec_of, system, wait_write_error,
    without_blocking,
};

const POLICIES: [ClosePolicy; 2] = [ClosePolicy::LeaveDetached, ClosePolicy::KillTree];

/// El código con el que acaba, al cerrar, un programa que no hace nada con el
/// aviso.
fn closed(policy: ClosePolicy) -> i32 {
    match policy {
        ClosePolicy::LeaveDetached => BY_CONSOLE,
        ClosePolicy::KillTree => KILLED,
    }
}

fn start(policy: ClosePolicy, orders: impl Into<Vec<Order>>) -> Session {
    Session::start_with(orders.into(), |spec| spec.on_close = policy)
}

fn child(detached: bool) -> Order {
    Order::Child { detached }
}

#[test]
fn al_cerrar_un_terminal_de_usuario_lo_suelto_sigue_vivo() {
    let mut session = start(ClosePolicy::LeaveDetached, [child(true), Order::Hang]);
    let detached = session.child();
    session.pty().close().unwrap();
    // Al hijo directo lo cierra el aviso, sin que nadie lo mate.
    assert_eq!(session.finish(), Some(BY_CONSOLE));
    assert!(detached.is_alive());
    // `kill` no lo alcanza, porque se soltó del árbol.
    session.pty().kill().unwrap();
    session.drop_pty();
    thread::sleep(Duration::from_millis(200));
    assert!(detached.is_alive());
}

/// Una sesión en la que alguien ha hecho [`launch_outsider`].
fn start_with_outsider(policy: ClosePolicy) -> (Session, Watched) {
    const TEST: &str = "close::lo_que_no_usa_el_terminal_solo_muere_con_el_arbol";
    let mut spec = part_spec(TEST, "dentro", &[]);
    spec.on_close = policy;
    let session = Session::open(spec).unwrap();
    let outsider = Watched::open(session.said_number("otro")).unwrap();
    (session, outsider)
}

#[test]
fn lo_que_no_usa_el_terminal_solo_muere_con_el_arbol() {
    if is_part(
        "close::lo_que_no_usa_el_terminal_solo_muere_con_el_arbol",
        "dentro",
    ) {
        launch_outsider(fake_agent::path().unwrap()).wait().unwrap();
        return;
    }
    let survives = |outsider: &Watched| {
        thread::sleep(Duration::from_millis(200));
        assert!(outsider.is_alive());
    };
    // En un terminal de usuario no lo mata ni cerrar ni soltar; `kill`, sí.
    let (mut session, outsider) = start_with_outsider(ClosePolicy::LeaveDetached);
    session.pty().close().unwrap();
    assert_eq!(session.finish(), Some(BY_CONSOLE));
    survives(&outsider);
    session.drop_pty();
    survives(&outsider);
    let (mut session, outsider) = start_with_outsider(ClosePolicy::LeaveDetached);
    session.pty().close().unwrap();
    session.finish();
    session.pty().kill().unwrap();
    assert_eq!(outsider.wait_gone(), KILLED);
    // En una sesión de agente, las tres cosas.
    let (mut session, outsider) = start_with_outsider(ClosePolicy::KillTree);
    session.pty().close().unwrap();
    assert_eq!(outsider.wait_gone(), KILLED);
    let (mut session, outsider) = start_with_outsider(ClosePolicy::KillTree);
    session.drop_pty();
    assert_eq!(outsider.wait_gone(), KILLED);
    let (mut session, outsider) = start_with_outsider(ClosePolicy::KillTree);
    session.pty().kill().unwrap();
    assert_eq!(outsider.wait_gone(), KILLED);
}

#[test]
fn al_cerrar_una_sesion_de_agente_no_queda_nada() {
    let mut session = start(
        ClosePolicy::KillTree,
        [child(false), child(true), Order::Hang],
    );
    let attached = session.child();
    // Nada puede soltarse de su árbol.
    let error = session.wait_report("el error", |report| match report {
        &Report::ChildFailed(error) => Some(error),
        _ => None,
    });
    assert_eq!(error, ERROR_ACCESS_DENIED as i32);
    session.pty().close().unwrap();
    assert_eq!(session.finish(), Some(KILLED));
    assert_eq!(attached.wait_gone(), KILLED);
}

/// Cinco veces cada una, porque lo que puede fallar es una carrera: el hijo
/// recién lanzado no se había pegado todavía a la consola.
#[test]
fn se_puede_cerrar_nada_mas_ver_al_hijo() {
    for policy in POLICIES {
        for _ in 0..5 {
            let mut session = start(policy, [child(false), Order::Hang]);
            let attached = session.child();
            session.pty().close().unwrap();
            assert_eq!(session.finish(), Some(closed(policy)));
            assert_eq!(attached.wait_gone(), closed(policy));
        }
    }
}

/// Recién lanzado, el programa todavía no está en la consola, y el aviso de
/// cierre se manda una sola vez: hay que esperar a que esté.
#[test]
fn se_puede_cerrar_nada_mas_abrir() {
    for policy in POLICIES {
        for _ in 0..5 {
            let mut session = start(policy, [Order::Hang]);
            session.pty().close().unwrap();
            assert_eq!(session.finish(), Some(closed(policy)));
        }
    }
}

#[test]
fn matar_mata_tambien_al_nieto() {
    for policy in POLICIES {
        let mut session = start(policy, [child(false), Order::Hang]);
        let attached = session.child();
        session.pty().kill().unwrap();
        assert_eq!(session.wait_exit().code(), Some(KILLED));
        assert_eq!(attached.wait_gone(), KILLED);
        // El fin de flujo llega sin cerrar, y matar otra vez no es un error.
        session.wait_end();
        session.pty().kill().unwrap();
        session.pty().close().unwrap();
        session.pty().kill().unwrap();
    }
}

/// Matar y cerrar trae el fin de flujo siempre, en cualquier orden. Un programa
/// matado puede tardar en morir, y el anfitrión que se encuentra el cierre con
/// alguien dentro no se va hasta que nadie tenga handles suyos: con Git Bash,
/// puede que nunca (nota 0003).
#[test]
fn matar_y_cerrar_trae_el_fin_de_flujo_aunque_quede_alguien_dentro() {
    for policy in POLICIES {
        for kill_first in [true, false] {
            let mut session = start(policy, [Order::Write("listo".into()), Order::Hang]);
            session.wait_text("listo");
            let inside = copy_handles(session.pty().pid());
            if kill_first {
                session.pty().kill().unwrap();
                session.pty().close().unwrap();
            } else {
                session.pty().close().unwrap();
                session.pty().kill().unwrap();
            }
            session.wait_end();
            drop(inside);
        }
    }
}

/// Hay programas que sacan del árbol todo lo que lanzan en cuanto el job les
/// deja, sin soltarlo del terminal. Git Bash es uno.
#[test]
fn matar_alcanza_a_lo_que_sigue_pegado_al_terminal() {
    const TEST: &str = "close::matar_alcanza_a_lo_que_sigue_pegado_al_terminal";
    if is_part(TEST, "dentro") {
        let mut child = Command::new(fake_agent::path().unwrap())
            .arg("--hang")
            .creation_flags(CREATE_BREAKAWAY_FROM_JOB)
            .spawn()
            .unwrap();
        say("hijo", child.id().to_string());
        child.wait().unwrap();
        return;
    }
    let mut spec = part_spec(TEST, "dentro", &[]);
    spec.on_close = ClosePolicy::LeaveDetached;
    let mut session = Session::open(spec).unwrap();
    let child = Watched::open(session.said_number("hijo")).unwrap();
    session.pty().kill().unwrap();
    assert_eq!(session.finish(), Some(KILLED));
    assert_eq!(child.wait_gone(), KILLED);
}

/// Tampoco se escapa lo que acaba de lanzar uno de esos, que hasta que arranca no
/// está en el terminal. Git Bash lo crea suspendido: si se le mata antes de que
/// lo suelte, se quedaría parado para siempre. Y no lo crea su hijo directo, que
/// es solo un lanzador, sino otro que está ya fuera del job.
#[test]
fn matar_alcanza_a_lo_que_aun_no_ha_llegado_al_terminal() {
    const TEST: &str = "close::matar_alcanza_a_lo_que_aun_no_ha_llegado_al_terminal";
    if is_part(TEST, "lanzador") {
        let mut outside = part_command(TEST, "fuera")
            .creation_flags(CREATE_BREAKAWAY_FROM_JOB)
            .spawn()
            .unwrap();
        outside.wait().unwrap();
        return;
    }
    let outside = is_part(TEST, "fuera");
    if outside || is_part(TEST, "dentro") {
        // Desde fuera del job no hay de qué salir, y puede ser un error.
        let breakaway = if outside {
            0
        } else {
            CREATE_BREAKAWAY_FROM_JOB
        };
        let mut child = Command::new(fake_agent::path().unwrap())
            .arg("--hang")
            .creation_flags(breakaway | CREATE_SUSPENDED)
            .spawn()
            .unwrap();
        say("hijo", child.id().to_string());
        child.wait().unwrap();
        return;
    }
    for (part, halfway, closed) in [
        ("dentro", false, false),
        ("dentro", false, true),
        ("dentro", true, false),
        ("dentro", true, true),
        // Cerrado no: si el aviso acaba con quien lo creó, `kill` no lo encuentra.
        ("lanzador", false, false),
    ] {
        let mut spec = part_spec(TEST, part, &[]);
        spec.on_close = ClosePolicy::LeaveDetached;
        let mut session = Session::open(spec).unwrap();
        let number = session.said_number("hijo");
        let child = Watched::open(number).unwrap();
        // Git Bash ya lo ha soltado, pero no le ha dado tiempo a conectarse.
        let halfway = halfway.then(|| Halfway::hold(number));
        if closed {
            session.pty().close().unwrap();
            session.wait_exit();
        }
        session.pty().kill().unwrap();
        session.wait_exit();
        if let Some(halfway) = halfway {
            // Lo que puede tardar en conectarse con la máquina cargada: `kill`
            // sigue mirando.
            thread::sleep(Duration::from_millis(400));
            assert!(child.is_alive());
            halfway.resume();
            // Con el terminal cerrado acaba él solo, porque no puede conectarse.
            let code = child.wait_gone();
            assert!(closed || code == KILLED, "{code}");
        } else {
            assert_eq!(child.wait_gone(), KILLED, "{part} {closed}");
        }
        session.wait_end();
    }
}

/// Y da lo mismo que cerrarlo, también el código de salida: quien lo espera en
/// otro hilo no puede creer que un programa que se mató acabó bien.
#[test]
fn soltarlo_lo_cierra() {
    for policy in POLICIES {
        for by_drop in [false, true] {
            let mut session = start(policy, [child(false), Order::Hang]);
            let attached = session.child();
            let waiter = session.pty().exit_waiter().unwrap();
            let start = Instant::now();
            if by_drop {
                session.drop_pty();
            } else {
                session.pty().close().unwrap();
            }
            assert!(start.elapsed() < AT_ONCE);
            session.wait_end();
            assert_eq!(attached.wait_gone(), closed(policy), "{policy:?} {by_drop}");
            let code = waiter.wait().unwrap().code();
            assert_eq!(code, Some(closed(policy)), "{policy:?} {by_drop}");
        }
    }
}

/// El peor caso: el programa parado escribiendo, nadie que lea y, la segunda
/// vez, cambios de tamaño que tampoco se atienden.
#[test]
fn cerrar_no_bloquea_aunque_nadie_lea() {
    for policy in POLICIES {
        for (by_drop, resizes) in [(false, 0), (true, 0), (false, 1000), (true, 1000)] {
            let (mut spec, _file) = spec_of([Order::Flood(100)]);
            spec.on_close = policy;
            let mut pty = system().spawn(spec).unwrap();
            let mut writer = pty.take_writer().unwrap();
            let program = Watched::open(pty.pid()).unwrap();
            // Tiempo para llenar lo que cabe entre él y este proceso.
            thread::sleep(Duration::from_millis(200));
            assert!(program.is_alive());
            let mut pty = without_blocking(move || {
                for turn in 0..resizes {
                    let size = GridSize::new(80 + turn % 2, 24).unwrap();
                    pty.resize(size).unwrap();
                }
                pty
            });
            let start = Instant::now();
            let closed = if by_drop {
                drop(pty);
                assert!(start.elapsed() < AT_ONCE, "{policy:?}");
                None
            } else {
                pty.close().unwrap();
                assert!(start.elapsed() < AT_ONCE, "{policy:?}");
                // Cerrar otra vez no hace nada, y ya no se puede redimensionar.
                pty.close().unwrap();
                let error = pty.resize(GridSize::new(80, 25).unwrap()).unwrap_err();
                assert_eq!(error.detail(), "ya está cerrado");
                // Parado así, y con el lector sin leer ni soltar, el aviso de
                // cierre de un terminal de usuario no le llega: solo acaba
                // con `kill`.
                pty.kill().unwrap();
                assert_eq!(program.wait_gone(), KILLED);
                Some(pty)
            };
            // Quien escribe se entera de que ya no hay nadie. Tampoco el
            // anfitrión, aunque alguien tenga todavía el lector sin leer.
            drop(program);
            wait_write_error(&mut writer);
            drop(closed);
        }
    }
}

/// Si este proceso muere sin poder cerrar nada, una sesión de agente muere con
/// él. Lo suelto de un terminal de usuario, no.
#[test]
fn si_muere_quien_lo_abrio_no_queda_ninguna_sesion_de_agente() {
    const TEST: &str = "close::si_muere_quien_lo_abrio_no_queda_ninguna_sesion_de_agente";
    if is_part(TEST, "abrir") {
        let (_agent, killed) = start_with_outsider(ClosePolicy::KillTree);
        let (mut spec, file) = spec_of([child(true), Order::Hang]);
        // Fuera de la carpeta del guion, para poder borrarla antes de morir.
        spec.cwd = std::env::temp_dir();
        if let CommandSpec::Args { args, .. } = &mut spec.command {
            args[0] = file.path().into();
        }
        spec.on_close = ClosePolicy::LeaveDetached;
        let user = Session::open(spec).unwrap();
        let detached = user.child_pid().unwrap();
        drop(file);
        println!("\npids {} {detached}", killed.pid());
        std::io::stdin().read_line(&mut String::new()).unwrap();
        // Sin soltar nada.
        std::process::exit(0);
    }
    let mut opener = part_command(TEST, "abrir")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let pids = BufReader::new(opener.stdout.take().unwrap())
        .lines()
        .map(|line| line.unwrap())
        .find_map(|line| line.strip_prefix("pids ").map(str::to_owned))
        .unwrap();
    let [killed, detached] = pids
        .split(' ')
        .map(|pid| Watched::open(pid.parse().unwrap()).unwrap())
        .collect::<Vec<_>>()
        .try_into()
        .ok()
        .unwrap();
    opener.stdin.take().unwrap().write_all(b"\n").unwrap();
    opener.wait().unwrap();
    killed.wait_gone();
    assert!(detached.is_alive());
}

#[test]
fn abrir_y_soltar_no_fuga_handles() {
    in_own_process("close::abrir_y_soltar_no_fuga_handles", 0, |_| {
        let handles = || {
            let mut count = 0;
            // SAFETY: el handle de este proceso vale siempre, y `count` recibe
            // el resultado.
            assert_ne!(
                unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut count) },
                0
            );
            count
        };
        let turn = |index: usize| {
            let policy = POLICIES[index % 2];
            match index % 4 {
                // Con todo en uso, y cerrando a mano o soltando.
                0 | 1 => {
                    let mut session = start(policy, [Order::Write("listo".into()), Order::Hang]);
                    session.wait_text("listo");
                    let _waiter = session.pty().exit_waiter().unwrap();
                    if index.is_multiple_of(3) {
                        session.pty().close().unwrap();
                    }
                    session.drop_pty();
                    session.wait_end();
                }
                // Sin tocar nada.
                2 => drop(system().spawn(spec_of([Order::Hang]).0).unwrap()),
                // Una carpeta que no existe: falla cuando ya está todo lo demás.
                _ => {
                    let (mut spec, file) = spec_of([Order::Hang]);
                    spec.cwd = file.dir().join("no-esta");
                    system().spawn(spec).err().unwrap();
                }
            }
        };
        // Lo que Windows y la biblioteca estándar abren la primera vez.
        (0..8).for_each(turn);
        thread::sleep(Duration::from_millis(300));
        let before = handles();
        (0..80).for_each(turn);
        // Los cierres van en otros hilos: se les da tiempo.
        let start = Instant::now();
        while handles() > before {
            assert!(
                start.elapsed() < LIMIT,
                "había {before} y hay {}",
                handles()
            );
            thread::sleep(Duration::from_millis(20));
        }
    });
}
