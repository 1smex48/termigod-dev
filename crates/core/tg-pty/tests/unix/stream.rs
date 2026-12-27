//! El lector, el escritor y la salida del programa.

use std::io::{BufRead, Read, Write};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread;
use std::time::Duration;

use rustix::process::{Pid, Signal, kill_process};
use rustix::termios::{OptionalActions, tcgetattr, tcsetattr};
use tg_pty::{GridSize, PtySystem, UnixPtySystem};
use tg_testkit::fake_agent::{self, FloodCheck, Order, Report};
use tg_testkit::show;

use crate::support::{
    LIMIT, Session, Watched, exited, give_up, is_part, killed_by, part_spec, read_until, say, spec,
    spec_of, wait_stopped, wait_until, wait_with, without_blocking,
};

/// Lee entero lo que escribe `flood N`, y comprueba que no falta ni sobra nada.
/// `pause` se llama en cada lectura, con cuántas van.
#[track_caller]
fn flood(mebibytes: u32, pause: impl Fn(usize) + Send + 'static) {
    /// En una máquina sin un núcleo libre, 100 MiB pueden tardar bastante,
    /// porque cada trozo son dos cambios de proceso. A los 120 segundos lo mata
    /// cargo-nextest.
    const LIMIT: Duration = Duration::from_secs(110);
    // En crudo, para que el terminal no añada nada a cada línea.
    let (mut spec, _file) = spec_of([Order::Raw, Order::Flood(mebibytes), Order::Exit(0)]);
    // Más ancho que una de sus líneas.
    spec.size = GridSize::new(120, 30).unwrap();

    let mut pty = UnixPtySystem.spawn(spec).unwrap();
    let mut reader = pty.take_reader().unwrap();
    // Cuánto se ha leído y lo último, por si falla.
    let seen = Arc::new(Mutex::new((0, Vec::new())));
    let into = Arc::clone(&seen);
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut check = FloodCheck::default();
        let mut buffer = vec![0; 64 * 1024];
        for turn in 0.. {
            let count = reader.read(&mut buffer).unwrap();
            if count == 0 {
                break;
            }
            check.feed(&buffer[..count]);
            let mut seen = into.lock().unwrap();
            seen.0 += count;
            seen.1.clear();
            seen.1
                .extend_from_slice(&buffer[count.saturating_sub(500)..count]);
            drop(seen);
            pause(turn);
        }
        sender.send(check.finish().problem(mebibytes))
    });
    let problem = match receiver.recv_timeout(LIMIT) {
        Ok(None) => return wait_with(pty.exit_waiter().unwrap(), exited(0)),
        Ok(Some(problem)) => problem,
        Err(error) => format!("no se acaba: {error}"),
    };
    let status = pty.try_wait();
    let seen = seen.lock().unwrap_or_else(PoisonError::into_inner);
    give_up(&format!(
        "{problem}\n\nDe {mebibytes} MiB se han leído {} bytes, y lo último es «{}». El programa: \
         {status:?}",
        seen.0,
        show(&seen.1)
    ));
}

/// Son 100 MiB porque es lo que pide el plan. Puede pasar de 5 segundos: el
/// sistema los da en trozos de 4 KiB como mucho.
#[test]
fn llegan_enteros_100_mib() {
    flood(100, |_| {});
}

#[test]
fn con_un_lector_lento_tampoco_se_pierde_nada() {
    flood(4, |turn| {
        if turn % 8 == 0 {
            thread::sleep(Duration::from_millis(2));
        }
    });
}

/// Acabar justo después de escribir es lo que hace casi cualquier programa.
#[test]
fn lo_ultimo_que_escribe_un_programa_llega_siempre() {
    let text = "0123456789".repeat(300);
    for _ in 0..10 {
        let mut session = Session::start([Order::Write(text.clone().into()), Order::Die(0)]);
        session.finish_with(exited(0));
        assert_eq!(String::from_utf8(session.output()).unwrap(), text);
    }
}

/// En macOS, el sistema tira lo que quede si nadie lee mientras el último programa cierra el
/// terminal. Con la máquina cargada pasa sin que sea culpa de nadie, así que `fake-agent` espera
/// a que lo lean: los tests que lo usan no pueden depender de eso.
#[test]
fn lo_que_escribe_fake_agent_se_puede_leer_tarde() {
    let (spec, _file) = spec_of([Order::Write("tarde".into()), Order::Exit(0)]);
    let mut pty = UnixPtySystem.spawn(spec).unwrap();
    let (reader, writer) = (pty.take_reader().unwrap(), pty.take_writer().unwrap());
    // Más de lo que aguanta el sistema.
    thread::sleep(Duration::from_millis(1500));
    let mut session = Session::read(pty, reader, writer);
    session.finish_with(exited(0));
    assert_eq!(session.output(), b"tarde");
}

#[test]
fn el_lector_y_el_escritor_se_piden_una_vez() {
    let (spec, _file) = spec_of([Order::Hang]);
    let mut pty = UnixPtySystem.spawn(spec).unwrap();
    let _taken = (pty.take_reader().unwrap(), pty.take_writer().unwrap());
    for error in [pty.take_reader().err(), pty.take_writer().err()] {
        let error = error.unwrap();
        assert_eq!(error.detail(), "ya se había entregado", "{error}");
    }
}

/// El programa está parado escribiendo y no lee: al terminal solo le caben unos
/// KiB de entrada. Sin la cola se pararía también quien escribe.
#[test]
fn escribir_no_bloquea_aunque_nadie_lea() {
    const TEST: &str = "stream::escribir_no_bloquea_aunque_nadie_lea";
    const SENT: usize = 256 * 1024;
    if is_part(TEST, "dentro") {
        let mut input = std::io::stdin().lock();
        // En el modo normal una línea tan larga no cabe, y se perdería.
        let mut modes = tcgetattr(&input).unwrap();
        modes.make_raw();
        tcsetattr(&input, OptionalActions::Now, &modes).unwrap();
        println!("listo");
        println!("{}", ".".repeat(256 * 1024));
        let mut all = Vec::new();
        input.read_until(b'!', &mut all).unwrap();
        return say("recibidos", all.len().to_string());
    }
    let mut pty = UnixPtySystem.spawn(part_spec(TEST, "dentro", &[])).unwrap();
    let mut writer = pty.take_writer().unwrap();
    let reader = read_until(pty.take_reader().unwrap(), "listo");
    // Tiempo para que se pare.
    thread::sleep(Duration::from_millis(200));
    let writer = without_blocking(move || {
        for _ in 0..SENT / 1024 {
            writer.write_all(&[b'a'; 1024]).unwrap();
        }
        writer.write_all(b"!").unwrap();
        writer.flush().unwrap();
        writer
    });
    // Y cuando alguien lee, llega todo.
    let session = Session::read(pty, reader, writer);
    assert_eq!(session.said_number("recibidos") as usize, SENT + 1);
}

/// El terminal sigue abierto, porque nadie lo ha cerrado, pero ya no hay a quién
/// escribir.
#[test]
fn escribir_cuando_ya_no_queda_nadie_es_un_error() {
    let mut session = Session::start([Order::Exit(0)]);
    session.finish_with(exited(0));
    session.wait_input_gone();
    // Tampoco se queda parado el hilo que escribe, con lo que no le cupo al
    // terminal: el programa no lee, y lo mata otro.
    let mut session = Session::start([Order::Raw, Order::Write("listo".into()), Order::Hang]);
    session.wait_text("listo");
    session.send(vec![b'a'; 1024 * 1024]);
    // Tiempo para que se pare.
    thread::sleep(Duration::from_millis(200));
    let pid = Pid::from_raw(session.pty().pid().try_into().unwrap()).unwrap();
    kill_process(pid, Signal::KILL).unwrap();
    session.finish_with(killed_by(Signal::KILL));
    session.wait_input_gone();
}

/// Es como cerrar el terminal, igual que en Windows, y no un fin de archivo que
/// el programa pueda leer. Lo que había en la cola se entrega antes.
#[test]
fn soltar_el_escritor_es_el_fin_de_la_entrada() {
    for raw in [Order::Raw, Order::Cooked] {
        let mut session = Session::start([
            Order::Child { detached: false },
            raw,
            Order::Write("listo".into()),
            Order::Read(None),
        ]);
        let child = session.child();
        session.wait_text("listo");
        session.send("fin\r");
        session.close_input();
        session.finish_with(killed_by(Signal::HUP));
        child.wait_gone();
        assert!(!session.reports().contains(&Report::InputEnded));
    }
}

/// A uno que no escribe no le pasa nada: puede estar trabajando.
#[test]
fn soltar_el_lector_solo_cierra_al_que_sigue_escribiendo() {
    let (mut spec, _file) = spec_of([Order::Raw, Order::Read(Some("!".into())), Order::Hang]);
    spec.on_close = tg_pty::ClosePolicy::LeaveDetached;
    let mut pty = UnixPtySystem.spawn(spec).unwrap();
    let mut writer = pty.take_writer().unwrap();
    drop(pty.take_reader().unwrap());
    thread::sleep(Duration::from_millis(300));
    assert_eq!(pty.try_wait().unwrap(), None);
    // Ahora dice lo que ha recibido, y no hay quien lo lea. Sin un Intro, que hasta que está el
    // modo crudo llega cambiado.
    writer.write_all(b"hola!").unwrap();
    wait_with(pty.exit_waiter().unwrap(), killed_by(Signal::HUP));
}

/// El hijo directo sale y deja otro en el mismo terminal: son dos avisos
/// separados, y el segundo llega solo, sin cerrar.
///
/// En macOS los dos llegan juntos: cuando acaba el líder de la sesión, el
/// sistema les quita el terminal a los demás.
#[test]
fn la_salida_del_programa_no_espera_al_fin_de_flujo() {
    // Al acabar el líder, el sistema manda SIGHUP al grupo en primer plano.
    let order = r#"trap '' HUP; "$0" --hang & read -r line
        printf '<<%s:child:%s>>\n' 0 $!; exit 7"#;
    let agent = fake_agent::path().unwrap();
    let spec = spec("/bin/sh", &["-c", order, agent.to_str().unwrap()]);
    let mut session = Session::open(spec).unwrap();
    // El segundo no sigue hasta que el primero está en marcha.
    session.wait_text("listo");
    session.send("\r");
    let child = session.child();
    session.exit_with(exited(7));
    let waiter = session.pty().exit_waiter().unwrap();
    assert_eq!(waiter.wait().unwrap(), exited(7));
    child.survives();
    if cfg!(target_os = "macos") {
        session.wait_end();
        assert!(child.is_alive());
    } else {
        assert!(!session.has_ended(), "acabó con {child:?} dentro");
        drop(child);
        session.wait_end();
    }
}

/// Lo que está en primer plano con el programa recibe SIGHUP del sistema cuando
/// este acaba, y lo que está en otro grupo, no.
#[test]
fn al_salir_el_programa_muere_lo_que_tiene_en_primer_plano() {
    let mut session = Session::start([
        Order::Child { detached: false },
        Order::Child { detached: true },
        Order::Exit(7),
    ]);
    session.exit_with(exited(7));
    let [attached, detached] = session.child_pids(2).try_into().unwrap();
    // El primero era el último que tenía abierto el terminal.
    session.wait_end();
    Watched::unchecked(attached).wait_gone();
    let detached = Watched::open(detached);
    detached.survives();
    // Sigue siendo de la sesión.
    session.pty().kill().unwrap();
    detached.wait_gone();
}

#[test]
fn se_espera_la_salida_desde_otro_hilo() {
    let mut session = Session::start([Order::Read(Some("\n".into())), Order::Exit(9)]);
    let (sender, receiver) = mpsc::channel();
    // Dos a la vez, y el segundo sigue cuando el `Pty` ya no está.
    for _ in 0..2 {
        let waiter = session.pty().exit_waiter().unwrap();
        let sender = sender.clone();
        thread::spawn(move || sender.send(waiter.wait().unwrap()));
    }
    assert!(receiver.recv_timeout(Duration::from_millis(200)).is_err());
    session.still_running();
    session.send("\r");
    for _ in 0..2 {
        assert_eq!(receiver.recv_timeout(LIMIT), Ok(exited(9)));
    }
    let late = session.pty().exit_waiter().unwrap();
    session.drop_pty();
    assert_eq!(late.wait().unwrap(), exited(9));
}

#[test]
fn se_sabe_como_acabo_el_programa() {
    for code in [0, 1, 119, 255] {
        let mut session = Session::start([Order::Exit(code)]);
        session.finish_with(exited(code));
    }
    for signal in [Signal::TERM, Signal::KILL, Signal::USR1] {
        let mut session = Session::start([Order::Write("listo".into()), Order::Hang]);
        session.wait_text("listo");
        let number = session.pty().pid();
        let pid = Pid::from_raw(number.try_into().unwrap()).unwrap();
        // Detenido no es acabado.
        kill_process(pid, Signal::STOP).unwrap();
        wait_stopped(number);
        session.still_running();
        kill_process(pid, signal).unwrap();
        kill_process(pid, Signal::CONT).unwrap();
        session.finish_with(killed_by(signal));
    }
}

/// Quien mata el programa quiere saber qué fue lo último que dijo.
#[test]
fn matar_no_pierde_lo_que_ya_estaba_escrito() {
    let (_, file) = spec_of([Order::Hang]);
    let mark = file.dir().join("escrito");
    let order = r#"printf '%01000d.' 7; : > "$0"; exec sleep 100"#;
    let mut pty = UnixPtySystem
        .spawn(spec("/bin/sh", &["-c", order, mark.to_str().unwrap()]))
        .unwrap();
    wait_until("no lo escribe", || mark.exists());
    pty.kill().unwrap();
    let mut reader = pty.take_reader().unwrap();
    let output = without_blocking(move || {
        let mut output = String::new();
        reader.read_to_string(&mut output).unwrap();
        output
    });
    assert_eq!(output, format!("{:01000}.", 7));
    wait_with(pty.exit_waiter().unwrap(), killed_by(Signal::KILL));
}

/// Si otro lo recoge antes, por ejemplo porque este proceso dice que no le
/// interesan sus hijos, no se sabe cómo acabó, y su número puede ser ya de otro.
/// Nadie se queda esperando, y no se mata a quien no es.
#[cfg(target_os = "linux")]
#[test]
fn si_otro_recoge_al_programa_es_un_error_y_no_se_para_nadie() {
    const TEST: &str = "stream::si_otro_recoge_al_programa_es_un_error_y_no_se_para_nadie";
    crate::support::in_own_process(TEST, || {
        // Puede compilarlo, y para eso tiene que esperar a un hijo.
        fake_agent::path().unwrap();
        // SAFETY: es una señal que existe.
        let before = unsafe { libc::signal(libc::SIGCHLD, libc::SIG_IGN) };
        assert_ne!(before, libc::SIG_ERR);
        let mut session = Session::start([Order::Exit(0)]);
        session.wait_end();
        let waiter = session.pty().exit_waiter().unwrap();
        let error = without_blocking(|| waiter.wait()).unwrap_err();
        assert_eq!(error.operation(), "esperar al programa");
        assert_eq!(error.os_error(), Some(libc::ECHILD));
        assert_eq!(session.pty().try_wait().unwrap_err(), error);
        let error = session.pty().kill().unwrap_err();
        assert!(error.detail().contains("no se sabe cuáles"), "{error}");
        session.pty().close().unwrap_err();
    });
}
