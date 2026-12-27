//! Grabar programas de verdad y esconderles consultas.

use std::time::Duration;

use tg_testkit::fake_agent::{FloodCheck, Order};
use tg_vt::ColorScheme;

use super::super::filter::{ASKED, only};
use super::super::recording::{Folder, output, replay_here};
use super::super::support::{cell_px, size, theme, wait};
use super::{Session, new_host};
use crate::TerminalHost;

fn write(text: &str) -> Order {
    Order::Write(text.into())
}

fn ask(bytes: impl Into<Vec<u8>>) -> Order {
    Order::Query {
        timeout_ms: 60_000,
        bytes: bytes.into(),
    }
}

/// Se queda esperando a que tecleen una letra.
fn wait_key() -> Order {
    Order::Read(Some(b"q".to_vec()))
}

/// Con pantallas partidas en trozos, una retención que vence, cambios de tamaño y
/// de tema, preguntas, título y pantalla alternativa.
#[test]
fn una_sesion_de_verdad_se_reproduce_igual() {
    let folder = Folder::new();
    let screens = (0..15).flat_map(|turn| {
        [
            Order::SyncBegin,
            write("\x1b[H"),
            write(&format!("\x1b[3{}mcuadro {turn}\r\n", turn % 8)),
            write(&format!("é漢 \x1b[1mcuadro {turn}\x1b[m\r\n")),
            Order::SyncEnd,
        ]
    });
    let script = [
        Order::Raw,
        Order::Title("prueba".into()),
        ask("\x1b[6n"),
        Order::SyncBegin,
        write("sin cerrar"),
        wait_key(),
        write(" ahora"),
        Order::SyncEnd,
        wait_key(),
        Order::AltEnter,
    ];
    let end = [
        write("\r\nlisto"),
        wait_key(),
        Order::AltLeave,
        Order::Exit(0),
    ];
    let script: Vec<_> = script.into_iter().chain(screens).chain(end).collect();
    let mut host = new_host();
    host.0.studio.every = Duration::ZERO;
    let mut session = Session::start_in(host, script, |spec| {
        spec.record_to = Some(folder.path().to_owned());
    });
    // Se ve porque vence.
    session.viewer.until_text("sin cerrar");
    session.type_text("q");
    session.viewer.until_text(" ahora");
    for (cols, rows) in [(100, 30), (60, 10), (61, 11), (120, 40), (70, 20)] {
        wait(session.host.resize(session.id, size(cols, rows), cell_px())).unwrap();
    }
    wait(session.host.set_theme(theme(ColorScheme::Light, 0xf0))).unwrap();
    session.type_text("q");
    session.viewer.until_text("listo");
    session.type_text("q");
    session.viewer.until_exit();
    session.close();
    session.viewer.until_ended();
    let recording = folder.recording();
    let reached = replay_here(&recording).unwrap();
    assert!(reached.summaries > 10, "{reached}");
    // No falta nada de lo que vio el núcleo.
    assert_eq!(output(&recording), session.control.output());
}

/// Con el disco de verdad y a toda velocidad, no se pierde nada.
#[test]
fn lo_que_escribe_un_programa_sin_parar_se_graba_entero() {
    const MIB: u32 = 8;
    let folder = Folder::new();
    let mut session = Session::start_with([Order::Flood(MIB), Order::Exit(0)], |spec| {
        spec.record_to = Some(folder.path().to_owned());
    });
    session.viewer.until_exit();
    session
        .viewer
        .until("el fin de flujo", |viewer| viewer.output_ended);
    session.close();
    session.viewer.until_ended();
    assert_eq!(session.viewer.events, []);
    let recording = folder.recording();
    let mut flood = FloodCheck::default();
    flood.feed(&output(&recording));
    assert_eq!(flood.finish().problem(MIB), None);
    replay_here(&recording).unwrap();
}

/// La que se esconde se queda sin respuesta; las demás, no.
#[test]
fn un_programa_no_recibe_respuesta_a_la_que_se_le_esconde() {
    let queries = ASKED.map(|(query, _)| query).concat();
    // La última se contesta siempre, y es la que se espera.
    let script = [
        Order::Raw,
        write(&(queries + "\x1b[c")),
        Order::Read(Some(b"\x1b[?62;22c".to_vec())),
        Order::Exit(0),
    ];
    // Con el 4, ninguna.
    for hidden in 0..=ASKED.len() {
        let mut session = Session::start_with(script.clone(), |spec| {
            spec.options.kitty_image_storage_limit = 1_000_000;
            spec.hidden_queries = only(hidden);
        });
        session.until_end();
        let kept = ASKED.iter().enumerate().filter(|&(at, _)| at != hidden);
        let answers: String = kept.map(|(_, (_, answer))| *answer).collect();
        assert_eq!(session.received(), answers + "\x1b[?62;22c");
    }
}
