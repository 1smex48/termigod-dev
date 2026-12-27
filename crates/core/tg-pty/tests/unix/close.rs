//! Cerrar, soltar y matar, con las dos políticas.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use rustix::io::Errno;
use rustix::process::{Pid, Signal, WaitId, WaitIdOptions, kill_process, setsid, waitid};
use rustix::termios::tcsetpgrp;
use tg_pty::{ClosePolicy, GridSize, PtySystem, UnixPtySystem};
use tg_testkit::fake_agent::{self, Order};

use crate::launch::open_descriptors;
use crate::support::{
    AT_ONCE, LIMIT, POLICIES, Session, Watched, closed, deaf_spec, exited, in_own_process, is_part,
    killed_by, part_command, part_spec, read_until, say, spec, spec_of, wait_stopped, wait_until,
    wait_with, wait_write_error, without_blocking,
};

fn start(policy: ClosePolicy, orders: impl Into<Vec<Order>>) -> Session {
    Session::start_with(orders.into(), |spec| spec.on_close = policy)
}

fn child(detached: bool) -> Order {
    Order::Child { detached }
}

#[test]
fn al_cerrar_un_terminal_de_usuario_lo_suelto_sigue_vivo() {
    let mut session = start(
        ClosePolicy::LeaveDetached,
        [child(false), child(true), Order::Hang],
    );
    let [attached, detached] = session.children(2).try_into().unwrap();
    session.pty().close().unwrap();
    // A los que están en primer plano los cierra el aviso, sin que nadie los
    // mate.
    session.finish_with(killed_by(Signal::HUP));
    attached.wait_gone();
    detached.survives();
    // `kill` sí lo alcanza: está en otro grupo, pero no se soltó de la sesión.
    session.pty().kill().unwrap();
    detached.wait_gone();
    // Y sin él, soltar el `Pty` tampoco lo mata.
    let mut session = start(ClosePolicy::LeaveDetached, [child(true), Order::Hang]);
    let detached = session.child();
    session.drop_pty();
    session.wait_end();
    detached.survives();
}

#[test]
fn al_cerrar_una_sesion_de_agente_no_queda_nada() {
    let mut session = start(
        ClosePolicy::KillTree,
        [child(false), child(true), Order::Hang],
    );
    let children = session.children(2);
    session.pty().close().unwrap();
    session.finish_with(killed_by(Signal::KILL));
    children.iter().for_each(Watched::wait_gone);
}

/// Una sesión en la que hay otro programa que pidió la suya con `setsid`, que es
/// como se suelta un programa en Unix. Sigue teniendo abierto el terminal.
fn start_with_outsider(policy: ClosePolicy) -> (Session, Watched) {
    const TEST: &str = "close::lo_que_pide_su_sesion_solo_muere_con_una_de_agente";
    let mut spec = part_spec(TEST, "dentro", &[]);
    spec.on_close = policy;
    let session = Session::open(spec).unwrap();
    let outsider = Watched::open(session.said_number("otro"));
    (session, outsider)
}

/// Lanza `command` en su propia sesión.
fn spawn_outside(command: &mut Command) -> std::process::Child {
    // SAFETY: `setsid` se puede llamar entre `fork` y `exec`.
    unsafe {
        command.pre_exec(|| {
            setsid()?;
            Ok(())
        });
    }
    command.spawn().unwrap()
}

#[test]
fn lo_que_pide_su_sesion_solo_muere_con_una_de_agente() {
    if is_part(
        "close::lo_que_pide_su_sesion_solo_muere_con_una_de_agente",
        "dentro",
    ) {
        let mut other = Command::new(fake_agent::path().unwrap());
        let mut other = spawn_outside(other.arg("--hang").stderr(Stdio::piped()));
        // Dice «listo» cuando está en marcha.
        other.stderr.take().unwrap().read_exact(&mut [0]).unwrap();
        say("otro", other.id().to_string());
        other.wait().unwrap();
        return;
    }
    // En un terminal de usuario no lo alcanza nada, y aunque tenga abierto el
    // terminal el lector acaba.
    let (mut session, outsider) = start_with_outsider(ClosePolicy::LeaveDetached);
    session.pty().close().unwrap();
    session.finish_with(killed_by(Signal::HUP));
    session.pty().kill().unwrap();
    session.drop_pty();
    outsider.survives();
    let (mut session, outsider) = start_with_outsider(ClosePolicy::LeaveDetached);
    session.pty().kill().unwrap();
    session.finish_with(killed_by(Signal::KILL));
    outsider.survives();
    // En una sesión de agente lo mata cualquiera de las tres cosas.
    let (mut session, outsider) = start_with_outsider(ClosePolicy::KillTree);
    session.pty().close().unwrap();
    outsider.wait_gone();
    let (mut session, outsider) = start_with_outsider(ClosePolicy::KillTree);
    session.drop_pty();
    outsider.wait_gone();
    let (mut session, outsider) = start_with_outsider(ClosePolicy::KillTree);
    session.pty().kill().unwrap();
    outsider.wait_gone();
}

/// Uno que escribe sin parar y al que `kill` no alcanza no puede impedir que el
/// lector acabe.
#[test]
fn el_lector_acaba_aunque_quede_alguien_escribiendo() {
    const TEST: &str = "close::el_lector_acaba_aunque_quede_alguien_escribiendo";
    if is_part(TEST, "dentro") {
        spawn_outside(&mut Command::new("yes")).wait().unwrap();
        return;
    }
    let mut spec = part_spec(TEST, "dentro", &[]);
    spec.on_close = ClosePolicy::LeaveDetached;
    let mut pty = UnixPtySystem.spawn(spec).unwrap();
    let mut reader = read_until(pty.take_reader().unwrap(), "y\r\ny\r\n");
    // Al soltar el lector, `yes` se queda sin terminal y acaba.
    without_blocking(move || {
        pty.kill().unwrap();
        while reader.read(&mut [0; 4096]).unwrap() != 0 {}
    });
}

/// Varias veces cada una, porque lo que puede fallar es una carrera: el hijo
/// acaba de nacer.
#[test]
fn se_puede_cerrar_nada_mas_ver_al_hijo() {
    for policy in POLICIES {
        for _ in 0..5 {
            let mut session = start(policy, [child(false), Order::Hang]);
            let attached = session.child_pids(1).remove(0);
            session.pty().close().unwrap();
            session.finish_with(closed(policy));
            Watched::unchecked(attached).wait_gone();
        }
    }
}

/// Mientras se mata, el programa lanza otros sin parar, cada uno en su grupo, y
/// no se escapa ninguno.
#[test]
fn matar_alcanza_tambien_a_los_que_estan_naciendo() {
    // Más de lo que dura el test: si alguno se escapa, no acaba antes él solo.
    const MARK: &str = "314.1592";
    // Con un tope, por si se escapan de verdad.
    let order = format!(
        "set -m; echo listo; i=0; while [ $i -lt 300 ]; do sleep {MARK} & i=$((i + 1)); done; wait"
    );
    let mut spec = spec("/bin/sh", &["-c", &order]);
    spec.on_close = ClosePolicy::LeaveDetached;
    let mut session = Session::open(spec).unwrap();
    session.wait_text("listo");
    session.pty().kill().unwrap();
    session.finish_with(killed_by(Signal::KILL));
    wait_until("queda alguno de los que lanzó", || {
        let mut ps = Command::new("ps");
        let list = ps.args(["-A", "-o", "stat=", "-o", "command="]).output();
        let list = String::from_utf8(list.unwrap().stdout).unwrap();
        let left = |line: &str| line.contains(MARK) && !line.trim().starts_with('Z');
        !list.lines().any(left)
    });
}

#[test]
fn matar_mata_tambien_al_nieto() {
    for policy in POLICIES {
        let mut session = start(policy, [child(false), Order::Hang]);
        let attached = session.child();
        session.pty().kill().unwrap();
        session.exit_with(killed_by(Signal::KILL));
        attached.wait_gone();
        // El fin de flujo llega sin cerrar, y matar otra vez no es un error.
        session.wait_end();
        session.pty().kill().unwrap();
        session.pty().close().unwrap();
        session.pty().kill().unwrap();
    }
}

/// Uno que no hace caso del aviso sigue ahí hasta que lo matan: es lo que hace
/// el plazo de quien cierra.
#[test]
fn el_que_no_hace_caso_del_aviso_acaba_con_kill() {
    let mut session = Session::open(deaf_spec(ClosePolicy::LeaveDetached)).unwrap();
    session.wait_text("listo");
    session.pty().close().unwrap();
    thread::sleep(Duration::from_millis(200));
    session.still_running();
    assert!(!session.has_ended());
    session.pty().kill().unwrap();
    session.finish_with(killed_by(Signal::KILL));
}

/// El aviso de cierre despierta también a uno que está detenido. No se detiene
/// con Ctrl+Z, porque el sistema no deja: no tiene un shell que lo reanude.
#[test]
fn cerrar_acaba_tambien_con_un_programa_detenido() {
    let order = [Order::Write("listo".into()), Order::Hang];
    let mut session = start(ClosePolicy::LeaveDetached, order);
    session.wait_text("listo");
    let number = session.pty().pid();
    let pid = Pid::from_raw(number.try_into().unwrap()).unwrap();
    kill_process(pid, Signal::STOP).unwrap();
    wait_stopped(number);
    session.pty().close().unwrap();
    session.finish_with(killed_by(Signal::HUP));
}

/// Un programa puede no hacer caso del aviso y tener en primer plano otro que
/// sí, en su propio grupo, como tiene un shell cada orden.
#[test]
fn el_aviso_llega_tambien_al_que_esta_en_primer_plano() {
    const TEST: &str = "close::el_aviso_llega_tambien_al_que_esta_en_primer_plano";
    if is_part(TEST, "dentro") {
        // SAFETY: es una señal que existe.
        let before = unsafe { libc::signal(libc::SIGHUP, libc::SIG_IGN) };
        assert_ne!(before, libc::SIG_ERR);
        let mut front = Command::new(fake_agent::path().unwrap());
        front.arg("--hang").stderr(Stdio::piped()).process_group(0);
        // Si no, heredaría que se ignora.
        // SAFETY: `signal` se puede llamar entre `fork` y `exec`.
        unsafe {
            front.pre_exec(|| {
                libc::signal(libc::SIGHUP, libc::SIG_DFL);
                Ok(())
            });
        }
        let mut front = front.spawn().unwrap();
        // Dice «listo» cuando está en marcha.
        front.stderr.take().unwrap().read_exact(&mut [0]).unwrap();
        tcsetpgrp(std::io::stdin(), Pid::from_child(&front)).unwrap();
        say("otro", front.id().to_string());
        let status = front.wait().unwrap();
        say("final", status.to_string());
        // Hasta que lo maten.
        thread::sleep(LIMIT * 2);
        return;
    }
    let mut spec = part_spec(TEST, "dentro", &[]);
    spec.on_close = ClosePolicy::LeaveDetached;
    let mut session = Session::open(spec).unwrap();
    let front = Watched::open(session.said_number("otro"));
    session.pty().close().unwrap();
    // Lo dice el programa, que sigue ahí y con el terminal.
    let status = String::from_utf8(session.said("final")).unwrap();
    assert_eq!(status, killed_by(Signal::HUP).to_string());
    front.wait_gone();
    session.still_running();
    session.pty().kill().unwrap();
    session.finish_with(killed_by(Signal::KILL));
}

/// Sin lector no hay final que leer, y cerrar quita el terminal en el momento,
/// que es la única forma de que se entere un programa que no hace caso del aviso
/// y está parado leyendo. Si no, se quedarían para siempre él y sus dos hilos.
#[test]
fn sin_lector_cerrar_quita_el_terminal_en_el_momento() {
    let (_, file) = spec_of([Order::Hang]);
    for by_drop in [false, true] {
        let mark = file.dir().join(format!("listo-{by_drop}"));
        let order = r#"trap '' HUP; : > "$0"; read -r line; exit 3"#;
        let mut spec = spec("/bin/sh", &["-c", order, mark.to_str().unwrap()]);
        spec.on_close = ClosePolicy::LeaveDetached;
        let mut pty = UnixPtySystem.spawn(spec).unwrap();
        let waiter = pty.exit_waiter().unwrap();
        drop(pty.take_reader().unwrap());
        wait_until("el programa no arranca", || mark.exists());
        // Soltar el lector no le hace nada a uno que no escribe.
        thread::sleep(Duration::from_millis(200));
        assert_eq!(pty.try_wait().unwrap(), None);
        let kept = if by_drop {
            drop(pty);
            None
        } else {
            pty.close().unwrap();
            Some(pty)
        };
        // Lo que lee se acaba, y sigue con lo suyo.
        wait_with(waiter, exited(3));
        drop(kept);
    }
}

/// Y da lo mismo que cerrarlo, también cómo acaba el programa.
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
            assert!(start.elapsed() < AT_ONCE, "{:?}", start.elapsed());
            session.wait_end();
            attached.wait_gone();
            let status = without_blocking(|| waiter.wait().unwrap());
            assert_eq!(status, closed(policy), "{policy:?} {by_drop}");
        }
    }
}

/// El peor caso: el programa parado escribiendo y nadie que lea.
#[test]
fn cerrar_no_bloquea_aunque_nadie_lea() {
    for policy in POLICIES {
        for by_drop in [false, true] {
            let (mut spec, _file) = spec_of([Order::Flood(100)]);
            spec.on_close = policy;
            let mut pty = UnixPtySystem.spawn(spec).unwrap();
            let mut writer = pty.take_writer().unwrap();
            let waiter = pty.exit_waiter().unwrap();
            // Tiempo para llenar lo que cabe entre él y este proceso.
            thread::sleep(Duration::from_millis(200));
            assert_eq!(pty.try_wait().unwrap(), None);
            let start = Instant::now();
            let kept = if by_drop {
                drop(pty);
                None
            } else {
                pty.close().unwrap();
                Some(pty)
            };
            assert!(start.elapsed() < AT_ONCE, "{:?}", start.elapsed());
            let status = without_blocking(|| waiter.wait().unwrap());
            assert_eq!(status, closed(policy), "{policy:?} {by_drop}");
            // Quien escribe se entera de que ya no hay nadie.
            wait_write_error(&mut writer);
            if let Some(mut pty) = kept {
                // Cerrar otra vez no hace nada, y ya no se puede redimensionar.
                pty.close().unwrap();
                let error = pty.resize(GridSize::new(80, 25).unwrap()).unwrap_err();
                assert_eq!(error.detail(), "ya está cerrado");
            }
        }
    }
}

/// Si este proceso muere sin poder cerrar nada, el sistema cuelga sus
/// terminales: muere lo que recibe el aviso. En Linux, además, el programa de
/// una sesión de agente muere aunque no haga caso de él.
#[test]
fn si_muere_quien_lo_abrio_se_cierran_sus_terminales() {
    const TEST: &str = "close::si_muere_quien_lo_abrio_se_cierran_sus_terminales";
    if is_part(TEST, "abrir") {
        let mut sessions = Vec::new();
        for policy in POLICIES {
            let mut session = start(policy, [child(false), child(true), Order::Hang]);
            let children = session.children(2);
            let pids = [session.pty().pid(), children[0].pid(), children[1].pid()];
            println!("\npids {pids:?}");
            // Sin soltar nada, que los mataría: de eso se encarga el otro.
            children.into_iter().for_each(std::mem::forget);
            // El guion ya se ha leído.
            session.file = None;
            sessions.push(session);
        }
        let mut deaf = Session::open(deaf_spec(ClosePolicy::KillTree)).unwrap();
        deaf.wait_text("listo");
        println!("\npids [{}]", deaf.pty().pid());
        std::io::stdin().read_line(&mut String::new()).unwrap();
        std::process::exit(0);
    }
    let mut opener = part_command(TEST, "abrir")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let watched: Vec<Watched> = BufReader::new(opener.stdout.take().unwrap())
        .lines()
        .map(|line| line.unwrap())
        .filter_map(|line| Some(line.strip_prefix("pids [")?.strip_suffix(']')?.to_owned()))
        .flat_map(|pids| {
            let pids = pids.split(", ").map(|pid| pid.parse().unwrap());
            pids.map(Watched::open).collect::<Vec<_>>()
        })
        .take(7)
        .collect();
    let [
        user,
        user_child,
        user_loose,
        agent,
        agent_child,
        agent_loose,
        deaf,
    ] = watched.try_into().unwrap();
    opener.stdin.take().unwrap().write_all(b"\n").unwrap();
    assert_eq!(opener.wait().unwrap(), exited(0));
    for gone in [user, user_child, agent, agent_child] {
        gone.wait_gone();
    }
    user_loose.survives();
    // No está en primer plano, y a su sesión ya no la mata nadie.
    assert!(agent_loose.is_alive());
    if cfg!(target_os = "linux") {
        deaf.wait_gone();
    } else {
        assert!(deaf.is_alive());
    }
}

#[test]
fn abrir_y_soltar_no_fuga_descriptores_ni_deja_zombis() {
    in_own_process(
        "close::abrir_y_soltar_no_fuga_descriptores_ni_deja_zombis",
        || {
            let turn = |index: usize| {
                let policy = POLICIES[index % 2];
                let orders = [Order::Write("listo".into()), Order::Hang];
                let (mut spec, file) = spec_of(orders.clone());
                spec.on_close = policy;
                match index % 7 {
                    // Con todo en uso, y cerrando a mano o soltando.
                    0 | 1 => {
                        let mut session = start(policy, orders);
                        session.wait_text("listo");
                        let _waiter = session.pty().exit_waiter().unwrap();
                        if index.is_multiple_of(3) {
                            session.pty().close().unwrap();
                        }
                        session.drop_pty();
                        session.wait_end();
                    }
                    // Sin tocar nada.
                    2 => drop(UnixPtySystem.spawn(spec).unwrap()),
                    // Soltando el lector antes, con el programa vivo.
                    3 => {
                        let mut pty = UnixPtySystem.spawn(spec).unwrap();
                        drop(pty.take_reader().unwrap());
                        drop(pty.take_writer().unwrap());
                    }
                    // Lo mismo con uno que no hace caso del aviso y está leyendo.
                    4 => {
                        let order = "trap '' HUP; echo listo; read -r line";
                        let mut spec = crate::support::spec("/bin/sh", &["-c", order]);
                        spec.on_close = policy;
                        let mut pty = UnixPtySystem.spawn(spec).unwrap();
                        drop(read_until(pty.take_reader().unwrap(), "listo\r\n"));
                    }
                    // Una carpeta que no existe: falla cuando ya está todo lo
                    // demás.
                    _ => {
                        spec.cwd = file.dir().join("no-está");
                        UnixPtySystem.spawn(spec).err().unwrap();
                    }
                }
            };
            // Lo que el sistema y la biblioteca estándar abren la primera vez.
            (0..7).for_each(turn);
            thread::sleep(Duration::from_millis(300));
            let before = open_descriptors();
            (0..84).for_each(turn);
            // El final de cada uno va en otros hilos: se les da tiempo.
            wait_until(&format!("quedan más de {before} descriptores"), || {
                open_descriptors() <= before
            });
            // Sin recogerlo, que es lo que tiene que hacer el crate.
            let look = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
            wait_until("queda algún hijo, vivo o zombi", || {
                waitid(WaitId::All, look).err() == Some(Errno::CHILD)
            });
        },
    );
}
