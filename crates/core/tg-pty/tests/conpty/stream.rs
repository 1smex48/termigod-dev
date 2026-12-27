//! El lector, el escritor y la salida del programa.

use std::io::{BufRead, Read, Write};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use tg_pty::{GridSize, PtySystem};
use tg_testkit::fake_agent::{FloodCheck, Order, Report};
use windows_sys::Win32::System::Console::{GetStdHandle, STD_INPUT_HANDLE, SetConsoleMode};

use crate::support::{
    BY_CONSOLE, LIMIT, Session, is_part, part_spec, say, spec_of, system, without_blocking,
};

/// Lee entero lo que escribe `flood N`, y comprueba que no falta ni sobra nada.
/// `pause` se llama en cada lectura, con cuántas van.
fn flood(mebibytes: u32, pause: impl Fn(usize) + Send + 'static) {
    /// En una máquina sin un núcleo libre, 100 MiB pueden tardar un minuto,
    /// porque cada bloque son dos cambios de proceso. A los 120 segundos lo
    /// mata cargo-nextest.
    const LIMIT: Duration = Duration::from_secs(110);
    let (mut spec, _file) = spec_of([Order::Flood(mebibytes), Order::Exit(0)]);
    // Más ancho que una de sus líneas.
    spec.size = GridSize::new(120, 30).unwrap();

    let mut pty = system().spawn(spec).unwrap();
    let mut reader = pty.take_reader().unwrap();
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
            pause(turn);
        }
        sender.send(check.finish().problem(mebibytes))
    });
    // Más que las demás: con cuatro núcleos y ocho programas ocupándolos, los 100
    // MiB han tardado 68 segundos.
    assert_eq!(receiver.recv_timeout(LIMIT + LIMIT / 2).unwrap(), None);
    let status = pty.exit_waiter().unwrap().wait().unwrap();
    assert_eq!(status.code(), Some(0));
}

#[test]
fn llegan_enteros_100_mib() {
    flood(100, |_| {});
}

#[test]
fn con_un_lector_lento_tampoco_se_pierde_nada() {
    flood(8, |turn| {
        if turn % 8 == 0 {
            thread::sleep(Duration::from_millis(5));
        }
    });
}

#[test]
fn el_lector_y_el_escritor_se_piden_una_vez() {
    let (spec, _file) = spec_of([Order::Hang]);
    let mut pty = system().spawn(spec).unwrap();
    let _taken = (pty.take_reader().unwrap(), pty.take_writer().unwrap());
    for error in [pty.take_reader().err(), pty.take_writer().err()] {
        let error = error.unwrap();
        assert_eq!(error.detail(), "ya se había entregado", "{error}");
    }
}

/// Nadie lee la salida y el programa está parado escribiéndola: entonces el
/// anfitrión deja de leer la entrada, y a la tubería solo le caben unos KiB.
/// Sin la cola se pararía también quien escribe.
#[test]
fn escribir_no_bloquea_aunque_nadie_lea() {
    const TEST: &str = "stream::escribir_no_bloquea_aunque_nadie_lea";
    const SENT: usize = 256 * 1024;
    if is_part(TEST, "dentro") {
        // SAFETY: es la entrada de este proceso, y 0 es un modo que vale: sin
        // líneas, sin eco y sin tratar Ctrl+C aparte.
        assert_ne!(
            unsafe { SetConsoleMode(GetStdHandle(STD_INPUT_HANDLE), 0) },
            0
        );
        println!("{}", ".".repeat(256 * 1024));
        let mut input = std::io::stdin().lock();
        let mut all = Vec::new();
        input.read_until(b'!', &mut all).unwrap();
        return say("recibidos", all.len().to_string());
    }
    let mut pty = system().spawn(part_spec(TEST, "dentro", &[])).unwrap();
    let mut writer = pty.take_writer().unwrap();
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
    let session = Session::read(pty, writer);
    assert_eq!(session.said_number("recibidos") as usize, SENT + 1);
}

/// Para el par, quedarse sin entrada es que el terminal se ha ido: les manda a
/// los programas el aviso de cierre, y con él acaban los que no hacen nada con
/// él. No es un fin de archivo que el programa pueda leer.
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
        session.close_input();
        assert_eq!(session.finish(), Some(BY_CONSOLE));
        assert_eq!(child.wait_gone(), BY_CONSOLE);
        assert!(!session.reports().contains(&Report::InputEnded));
    }
}

/// El hijo directo sale y deja otro en el mismo terminal: son dos avisos
/// separados. Y el fin de flujo llega solo, sin cerrar.
#[test]
fn la_salida_del_programa_no_espera_al_fin_de_flujo() {
    let mut session = Session::start([Order::Child { detached: false }, Order::Exit(7)]);
    let child = session.child();
    assert_eq!(session.wait_exit().code(), Some(7));
    let waiter = session.pty().exit_waiter().unwrap();
    assert_eq!(waiter.wait().unwrap().code(), Some(7));
    thread::sleep(Duration::from_millis(200));
    assert!(child.is_alive() && !session.has_ended());
    drop(child);
    session.wait_end();
}

#[test]
fn se_espera_la_salida_desde_otro_hilo() {
    let mut session = Session::start([Order::Read(Some("\n".into())), Order::Exit(9)]);
    let (sender, receiver) = mpsc::channel();
    // Dos a la vez, y el segundo sigue cuando el `Pty` ya no está.
    for _ in 0..2 {
        let waiter = session.pty().exit_waiter().unwrap();
        let sender = sender.clone();
        thread::spawn(move || sender.send(waiter.wait().unwrap().code()));
    }
    assert!(receiver.recv_timeout(Duration::from_millis(200)).is_err());
    assert_eq!(session.pty().try_wait().unwrap(), None);
    session.send(b"\r");
    for _ in 0..2 {
        assert_eq!(receiver.recv_timeout(LIMIT).unwrap(), Some(9));
    }
    let late = session.pty().exit_waiter().unwrap();
    session.drop_pty();
    assert_eq!(late.wait().unwrap().code(), Some(9));
}

/// Windows usa el 259 para decir «sigue vivo», y un programa puede salir con
/// él.
#[test]
fn salir_con_el_codigo_259_es_salir() {
    const TEST: &str = "stream::salir_con_el_codigo_259_es_salir";
    if is_part(TEST, "dentro") {
        std::process::exit(259);
    }
    let mut session = Session::open(part_spec(TEST, "dentro", &[])).unwrap();
    assert_eq!(session.finish(), Some(259));
}
