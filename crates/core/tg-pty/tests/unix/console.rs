//! Lo que ve un programa desde dentro: el modo y el tamaño.

use std::process::Command;
use std::thread;
use std::time::Duration;

use rustix::termios::{InputModes, LocalModes, OutputModes, tcgetattr, tcgetpgrp, tcgetsid};
use tg_pty::{GridSize, PtySystem, UnixPtySystem};
use tg_testkit::fake_agent::{self, Order, Report, Script};

use crate::support::{
    Session, contains, exited, find, is_part, part_spec, say, spec_of, without_blocking,
};

fn write(text: &str) -> Order {
    Order::Write(text.into())
}

fn read(marker: &str) -> Order {
    Order::Read(Some(marker.into()))
}

/// Todo lo que dice haber recibido, junto.
fn received(session: &Session) -> Vec<u8> {
    let reports = session.reports().into_iter();
    let bytes = reports.filter_map(|report| match report {
        Report::Received(bytes) => Some(bytes),
        _ => None,
    });
    bytes.flatten().collect()
}

#[test]
fn en_crudo_llega_cada_byte_y_en_normal_una_linea_con_eco() {
    let mut session = Session::start([
        Order::Raw,
        write("crudo"),
        read("\r"),
        Order::Cooked,
        write("normal"),
        read("\n"),
        Order::Exit(0),
    ]);
    session.wait_text("crudo");
    // Ctrl+C es un byte más, y a las teclas de antes de `\r` no las toca nadie.
    let raw = "\x03\x1a\x04\x1b[A\x1bOP\tñ🙂\x7f\r".as_bytes();
    session.send(raw);
    session.wait_text("normal");
    assert_eq!(received(&session), raw);
    // Borrar dos letras, y la segunda es de dos bytes.
    session.send("zetañ\x7f\x7f\r");
    session.finish_with(exited(0));
    assert_eq!(&received(&session)[raw.len()..], b"zet\n");
    // El eco solo está en el modo normal.
    let output = session.output();
    let normal = find(&output, b"normal").unwrap();
    assert!(contains(&output[normal..], b"zeta"));
    assert!(!contains(&output[..normal], "🙂".as_bytes()));
}

/// Un programa que nace en un terminal se encuentra el modo de siempre, y es
/// quien manda en él.
#[test]
fn el_terminal_nace_en_su_modo_normal_y_es_del_programa() {
    const TEST: &str = "console::el_terminal_nace_en_su_modo_normal_y_es_del_programa";
    if is_part(TEST, "dentro") {
        let input = std::io::stdin();
        let modes = tcgetattr(&input).unwrap();
        let normal = modes
            .input_modes
            .contains(InputModes::ICRNL | InputModes::IUTF8)
            && modes
                .output_modes
                .contains(OutputModes::OPOST | OutputModes::ONLCR)
            && modes
                .local_modes
                .contains(LocalModes::ECHO | LocalModes::ICANON | LocalModes::ISIG);
        say(
            "modo",
            if normal {
                "normal".into()
            } else {
                format!("{modes:?}")
            },
        );
        let me = rustix::process::getpid();
        assert_eq!(rustix::process::getsid(None).unwrap(), me);
        assert_eq!(tcgetsid(&input).unwrap(), me);
        assert_eq!(tcgetpgrp(&input).unwrap(), me);
        return;
    }
    let mut session = Session::open(part_spec(TEST, "dentro", &[])).unwrap();
    assert_eq!(String::from_utf8(session.said("modo")).unwrap(), "normal");
    session.finish_with(exited(0));
}

#[test]
fn exit_deja_el_modo_como_estaba_y_die_no() {
    const TEST: &str = "console::exit_deja_el_modo_como_estaba_y_die_no";
    if is_part(TEST, "dentro") {
        // Solo estos, porque macOS apunta ahí también otras cosas.
        let look = LocalModes::ECHO | LocalModes::ICANON | LocalModes::ISIG;
        let mode = || tcgetattr(std::io::stdin()).unwrap().local_modes & look;
        for (name, last) in [("exit", Order::Exit(5)), ("die", Order::Die(5))] {
            let file = Script::from([Order::Raw, last]).save_temp().unwrap();
            let before = mode();
            let mut agent = Command::new(fake_agent::path().unwrap());
            let status = agent.arg(file.path()).status().unwrap();
            assert_eq!(status, exited(5));
            say(name, if mode() == before { "igual" } else { "otro" });
        }
        return;
    }
    let mut session = Session::open(part_spec(TEST, "dentro", &[])).unwrap();
    assert_eq!(session.said("exit"), b"igual");
    assert_eq!(session.said("die"), b"otro");
    // Antes de cerrar, que borre los guiones que hizo.
    session.finish_with(exited(0));
}

#[test]
fn el_programa_ve_el_tamano_y_cada_cambio() {
    let mut session = Session::start_with([Order::Size, Order::WatchSize(60_000)], |spec| {
        spec.size = GridSize::new(97, 31).unwrap();
    });
    let sizes = |session: &Session| -> Vec<_> {
        let reports = session.reports().into_iter();
        let sizes = reports.filter_map(|report| match report {
            Report::Size(size) => size,
            _ => None,
        });
        sizes.collect()
    };
    session.wait_for("el tamaño", |_| (sizes(&session).len() == 2).then_some(()));
    let mut expected = vec![(97, 31); 2];
    for (cols, rows) in [(120, 40), (20, 5), (40_000, 5)] {
        let size = GridSize::new(cols, rows).unwrap();
        session.pty().resize(size).unwrap();
        expected.push((cols, rows));
        session.wait_for("el cambio", |_| {
            (sizes(&session).last() == Some(&(cols, rows))).then_some(())
        });
    }
    assert_eq!(sizes(&session), expected);
}

#[test]
fn redimensionar_no_bloquea_aunque_nadie_lea() {
    let (mut spec, file) = spec_of([Order::Flood(1), Order::WatchSize(60_000)]);
    spec.size = GridSize::new(90, 24).unwrap();
    let mut pty = UnixPtySystem.spawn(spec).unwrap();
    // Tiempo para que se pare.
    thread::sleep(Duration::from_millis(200));
    let (reader, writer) = (pty.take_reader().unwrap(), pty.take_writer().unwrap());
    let pty = without_blocking(move || {
        for turn in 0..2000 {
            let size = GridSize::new(80 + turn % 2, 24).unwrap();
            pty.resize(size).unwrap();
        }
        pty.resize(GridSize::new(100, 40).unwrap()).unwrap();
        pty
    });
    // Y cuando alguien lee, el programa ve el último.
    let mut session = Session::read(pty, reader, writer);
    session.file = Some(file);
    session.wait_report("el último tamaño", |report| {
        (*report == Report::Size(Some((100, 40)))).then_some(())
    });
}

/// Una pestaña con el programa ya acabado sigue a la vista, y cambia de tamaño
/// con la ventana.
#[test]
fn redimensionar_cuando_ya_acabo_no_es_un_error() {
    let mut session = Session::start([Order::Exit(0)]);
    session.finish_with(exited(0));
    for cols in 81..91 {
        let size = GridSize::new(cols, 24).unwrap();
        session.pty().resize(size).unwrap();
    }
    // Tampoco si se mató, que es otra forma de quedarse sin terminal.
    session.pty().kill().unwrap();
    session
        .pty()
        .resize(GridSize::new(80, 24).unwrap())
        .unwrap();
}
