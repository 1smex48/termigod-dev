//! Lo que ve un programa desde dentro: el modo, el tamaño, las teclas, las
//! consultas, Ctrl+C y la anchura de los glifos.

use std::io::Write;
use std::process::Command;
use std::thread;
use std::time::Duration;

use tg_pty::{GlyphWidth, GridSize, PtySystem};
use tg_testkit::fake_agent::{self, CtrlC, Order, Report, Script};
use windows_sys::Win32::System::Console::{
    CONSOLE_SCREEN_BUFFER_INFO, GetConsoleMode, GetConsoleScreenBufferInfo, GetStdHandle,
    STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetConsoleCtrlHandler,
};
use windows_sys::Win32::System::Threading::DETACHED_PROCESS;

use crate::support::{
    BY_CONSOLE, Session, contains, find, in_own_process, is_part, part_spec, say, spec_of, system,
    without_blocking,
};

fn write(text: &str) -> Order {
    Order::Write(text.into())
}

fn read(marker: &str) -> Order {
    Order::Read(Some(marker.into()))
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
    let raw = "\x03\x1a\x1b[A\x1bOP\tñ🙂\x7f\r".as_bytes();
    session.send(raw);
    session.wait_text("normal");
    assert_eq!(session.received(), raw);
    session.send(b"zeta\x7f\r");
    assert_eq!(session.finish(), Some(0));
    assert_eq!(session.received()[raw.len()..], *b"zet\r\n");
    // El eco solo está en el modo normal.
    let output = session.output();
    let normal = find(&output, b"normal").unwrap();
    assert!(contains(&output[normal..], b"zet"));
    assert!(!contains(&output[..normal], "🙂".as_bytes()));
}

/// Los modos de la entrada y de la salida de la consola de este proceso.
fn modes() -> [u32; 2] {
    [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE].map(|which| {
        let mut mode = 0;
        // SAFETY: el handle es el de este proceso, y `mode` recibe el
        // resultado.
        assert_ne!(unsafe { GetConsoleMode(GetStdHandle(which), &mut mode) }, 0);
        mode
    })
}

#[test]
fn exit_deja_el_modo_como_estaba_y_die_no() {
    const TEST: &str = "console::exit_deja_el_modo_como_estaba_y_die_no";
    if is_part(TEST, "dentro") {
        for (name, last) in [("exit", Order::Exit(5)), ("die", Order::Die(5))] {
            let file = Script::from([Order::Raw, last]).save_temp().unwrap();
            let before = modes();
            let mut agent = Command::new(fake_agent::path().unwrap());
            let status = agent.arg(file.path()).status().unwrap();
            assert_eq!(status.code(), Some(5));
            say(name, if modes() == before { "igual" } else { "otro" });
        }
        return;
    }
    let mut session = Session::open(part_spec(TEST, "dentro", &[])).unwrap();
    assert_eq!(session.said("exit"), b"igual");
    assert_eq!(session.said("die"), b"otro");
    // Antes de cerrar, que borre los guiones que hizo.
    assert_eq!(session.finish(), Some(0));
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
    for (cols, rows) in [(120, 40), (20, 5), (300, 5)] {
        let size = GridSize::new(cols, rows).unwrap();
        session.pty().resize(size).unwrap();
        expected.push((cols, rows));
        session.wait_for("el cambio", |_| {
            (sizes(&session).last() == Some(&(cols, rows))).then_some(())
        });
    }
    // Uno que no cabe no cambia nada.
    let error = session
        .pty()
        .resize(GridSize::new(40_000, 5).unwrap())
        .unwrap_err();
    assert_eq!(error.operation(), "redimensionar");
    assert!(error.detail().contains("40000x5"), "{error}");
    assert_eq!(sizes(&session), expected);
}

/// El anfitrión parado escribiendo la salida tampoco atiende los cambios de
/// tamaño, y a su tubería le caben unos 680. Sin otro hilo se pararía quien
/// redimensiona, que no podría ni cerrar ni matar.
#[test]
fn redimensionar_no_bloquea_aunque_nadie_lea() {
    let (spec, file) = spec_of([Order::Flood(1), Order::WatchSize(60_000)]);
    let mut pty = system().spawn(spec).unwrap();
    let writer = pty.take_writer().unwrap();
    // Tiempo para que se pare.
    thread::sleep(Duration::from_millis(200));
    let pty = without_blocking(move || {
        for turn in 0..2000 {
            let size = GridSize::new(80 + turn % 2, 24).unwrap();
            pty.resize(size).unwrap();
        }
        pty.resize(GridSize::new(100, 40).unwrap()).unwrap();
        pty
    });
    // Y cuando alguien lee, el programa ve el último.
    let mut session = Session::read(pty, writer);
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
    assert_eq!(session.finish(), Some(0));
    for cols in 81..91 {
        let size = GridSize::new(cols, 24).unwrap();
        session.pty().resize(size).unwrap();
        // Un error de uno saldría en el siguiente.
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn las_teclas_llegan_como_teclas() {
    const SHIFT: u32 = 0x10;
    const CTRL: u32 = 0x08;
    let mut session = Session::start([Order::Keys, Order::Exit(0)]);
    // El par pide las teclas de Windows en cuanto arranca.
    session.wait_text("\x1b[?9001h");
    // Una letra suelta, y Mayús+Intro y Ctrl+D como las manda un terminal que
    // lo ha entendido: tecla, código, carácter, si baja, modificadores y
    // repeticiones.
    session.send(b"a\x1b[13;28;13;1;16;1_\x1b[13;28;13;0;16;1_\x1b[68;32;4;1;8;1_");
    assert_eq!(session.finish(), Some(0));
    let keys: Vec<_> = session
        .reports()
        .into_iter()
        .filter_map(|report| match report {
            Report::Key {
                virtual_key,
                unit,
                modifiers,
                down: true,
            } => Some((virtual_key, unit, modifiers)),
            _ => None,
        })
        .collect();
    assert_eq!(
        keys,
        [(0x41, 0x61, 0), (0x0d, 0x0d, SHIFT), (0x44, 0x04, CTRL)]
    );
}

/// A una consulta le contesta el terminal, que aquí es el test, y no el par.
/// Se nota porque lo que contesta no es verdad: el cursor no está en 1;1.
#[test]
fn a_las_consultas_contesta_el_terminal() {
    let query = |bytes: &[u8]| Order::Query {
        timeout_ms: 30_000,
        bytes: bytes.into(),
    };
    let mut session = Session::start([
        write("lejos de la esquina"),
        query(b"\x1b[6n"),
        query(b"\x1b[c"),
        Order::Exit(0),
    ]);
    assert_eq!(session.finish(), Some(0));
    let replies: Vec<_> = session
        .reports()
        .into_iter()
        .map(|report| match report {
            Report::Reply { bytes, .. } => bytes,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(replies, [&b"\x1b[1;1R"[..], b"\x1b[?62;22c"]);
}

/// Cambia si este proceso, y los que lance, ignoran Ctrl+C.
fn ignore_ctrl_c(ignore: bool) {
    // SAFETY: sin manejador, solo cambia una marca de este proceso.
    assert_ne!(unsafe { SetConsoleCtrlHandler(None, ignore.into()) }, 0);
}

#[test]
fn ctrl_c_llega_aunque_este_proceso_lo_ignore() {
    in_own_process(
        "console::ctrl_c_llega_aunque_este_proceso_lo_ignore",
        0,
        |_| {
            for ignored in [true, false] {
                let start = |orders: &[Order]| {
                    ignore_ctrl_c(ignored);
                    let session = Session::start(orders);
                    session.wait_text("listo");
                    session
                };
                let mut session = start(&[write("listo"), Order::Hang]);
                session.send(b"\x03");
                assert_eq!(session.finish(), Some(BY_CONSOLE));

                // El que lo ignora sigue, y el que lo atiende acaba como quiere.
                let mut session = start(&[
                    Order::OnCtrlC(CtrlC::Ignore),
                    write("listo"),
                    read("\n"),
                    Order::OnCtrlC(CtrlC::Exit(6)),
                    write("casi"),
                    Order::Hang,
                ]);
                session.send(b"\x03");
                session.wait_report("el aviso", |report| {
                    (*report == Report::CtrlC(1)).then_some(())
                });
                session.send(b"sigue\r");
                session.wait_text("casi");
                assert!(contains(&session.received(), b"sigue"));
                session.send(b"\x03");
                assert_eq!(session.finish(), Some(6));
            }
        },
    );
}

/// Como la app: un programa con ventana no tiene consola, y su salida puede ir
/// a cualquier parte.
#[test]
fn funciona_desde_un_proceso_sin_consola() {
    const TEST: &str = "console::funciona_desde_un_proceso_sin_consola";
    in_own_process(TEST, DETACHED_PROCESS, |_| {
        let mut mode = 0;
        // SAFETY: igual que en `modes`.
        let console = unsafe { GetConsoleMode(GetStdHandle(STD_OUTPUT_HANDLE), &mut mode) };
        assert_eq!(console, 0);
        let mut session = Session::start([
            Order::Child { detached: false },
            Order::Size,
            read("\n"),
            Order::Exit(8),
        ]);
        let child = session.child();
        session.send(b"hola\r");
        assert_eq!(session.wait_exit().code(), Some(8));
        assert!(session.reports().contains(&Report::Size(Some((80, 24)))));
        assert!(contains(&session.received(), b"hola"));
        session.pty().close().unwrap();
        session.wait_end();
        child.wait_gone();
    });
}

/// La familia de cuatro unida con ZWJ, que es donde se separan las tres (nota
/// 0004).
#[test]
fn cada_forma_de_medir_da_su_anchura() {
    const TEST: &str = "console::cada_forma_de_medir_da_su_anchura";
    if is_part(TEST, "dentro") {
        let mut out = std::io::stdout();
        out.write_all("\r👨\u{200d}👩\u{200d}👧\u{200d}👦".as_bytes())
            .unwrap();
        out.flush().unwrap();
        let mut info = CONSOLE_SCREEN_BUFFER_INFO::default();
        // SAFETY: el handle es el de la salida de este proceso, e `info` recibe
        // el resultado.
        let read =
            unsafe { GetConsoleScreenBufferInfo(GetStdHandle(STD_OUTPUT_HANDLE), &mut info) };
        assert_ne!(read, 0);
        println!();
        say("columnas", info.dwCursorPosition.X.to_string());
        return;
    }
    for (width, columns) in [
        (GlyphWidth::Grapheme, 2),
        (GlyphWidth::Wcswidth, 8),
        (GlyphWidth::Console, 11),
    ] {
        let mut spec = part_spec(TEST, "dentro", &[]);
        spec.glyph_width = width;
        let session = Session::open(spec).unwrap();
        assert_eq!(session.said_number("columnas"), columns, "{width:?}");
    }
}
