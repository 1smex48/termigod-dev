//! Un pegado a través del pseudoterminal de verdad.

use tg_testkit::fake_agent::Order;

use super::super::support::wait;
use super::Session;
use crate::{Pasted, ProgramExit, Submitted, TerminalHost, TypedSince};

const SIGN: &str = "[Pasted text";
const BEGIN: &str = "\x1b[200~";
const END: &str = "\x1b[201~";

/// Un lote de `len` bytes con de todo: líneas cortas y largas, tildes, letras de dos
/// columnas, emojis y tabuladores. Cada línea lleva su número, para que se note si falta
/// una o si cambian de orden.
fn batch(len: usize) -> String {
    const LINES: [&str; 5] = [
        "Que salga del tema, como los demás.",
        "> let ancho = \"C:\\ruta\\del\\menú\";\t// ¿260 u 80?",
        "漢字かな交じり文 👍🏽 👨‍👩‍👧 é",
        "",
        "Una línea larga, que en ningún terminal cabe en una sola fila porque tiene bastantes \
         más de ciento veinte columnas, y así se ve también qué hace el sistema con ella.",
    ];
    let mut text = String::new();
    let mut number = 0;
    loop {
        let line = format!("{number}. {}\n", LINES[number % LINES.len()]);
        if text.len() + line.len() > len {
            break;
        }
        text += &line;
        number += 1;
    }
    let left = len - text.len();
    text += &"x".repeat(left);
    text
}

/// Lo que recibe el programa es, byte a byte, lo que se pegó. Y el recorrido entero: lo
/// enseña, se ve y se pulsa Intro.
#[test]
fn un_lote_grande_llega_byte_a_byte() {
    for kib in [16, 64] {
        let batch = batch(kib * 1024);
        assert_eq!(batch.len(), kib * 1024);
        let request = "Aplica estos comentarios.";
        let expected = [BEGIN, request, END, BEGIN, &batch, END].concat();
        let mut session = Session::start([
            Order::Raw,
            Order::Write(b"\x1b[?2004hlisto".to_vec()),
            Order::Read(Some(END.into())),
            Order::Read(Some(END.into())),
            Order::Write(b"\r\n[Pasted text #1]".to_vec()),
            Order::Read(Some(b"\r".to_vec())),
            Order::Exit(0),
        ]);
        session.viewer.until_text("listo");
        let parts = vec![request.to_owned(), batch];
        let pasted = session
            .host
            .paste_framed(session.id, parts, SIGN.to_owned());
        let Pasted::Done {
            paste,
            typed_before: false,
        } = wait(pasted).unwrap()
        else {
            panic!("no se ha pegado");
        };
        session.viewer.until_text("[Pasted text #1]");
        let received = session.received();
        assert_eq!(received.len(), expected.len());
        assert!(received == expected, "{kib} KiB no han llegado iguales");
        let since = wait(session.host.since(session.id, paste)).unwrap();
        assert!(since.seen);
        assert_eq!(since.typed, TypedSince::Nothing);
        let submitted = wait(session.host.submit(session.id, paste)).unwrap();
        assert_eq!(submitted, Submitted::Pressed);
        assert_eq!(session.until_end(), ProgramExit::Code(0));
        assert_eq!(session.received()[expected.len()..], *"\r");
    }
}
