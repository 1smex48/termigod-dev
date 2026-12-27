//! Lo que tiene que sobrevivir a un reinicio completo (`ESC c`), según la
//! nota 0004, «Decisiones (2026-12-17)», puntos 1 y 4; el título que quita
//! el reinicio; y la forma del cursor.

use tg_testkit::{CORPUS_INPUT, CORPUS_OPTIONS};
use tg_vt::{CursorShape, TermEvent, TerminalOptions};

use crate::support::{backend_with, corpus_backend, feed, full, size};

/// La consulta de imágenes del corpus (`tg-testkit`, `corpus/added.rs`).
const KITTY_IMAGE_QUERY: &[u8] = b"\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\";

#[test]
fn tras_un_reinicio_completo_el_modo_2027_sigue_encendido() {
    let mut backend = corpus_backend(size(20, 3)).unwrap();
    assert_eq!(feed(backend.as_mut(), b"\x1b[?2027$p"), b"\x1b[?2027;1$y");
    assert_eq!(
        feed(backend.as_mut(), b"\x1b[?2027l\x1b[?2027$p"),
        b"\x1b[?2027;2$y"
    );
    assert!(!full(backend.as_mut()).modes.grapheme_cluster);
    assert_eq!(
        feed(backend.as_mut(), b"\x1bc\x1b[?2027$p"),
        b"\x1b[?2027;1$y"
    );
    assert!(full(backend.as_mut()).modes.grapheme_cluster);
}

#[test]
fn con_el_modo_apagado_de_serie_el_reinicio_lo_deja_apagado() {
    let options = TerminalOptions {
        grapheme_clustering: false,
        ..CORPUS_OPTIONS
    };
    let mut backend = backend_with(size(20, 3), options, CORPUS_INPUT).unwrap();
    assert_eq!(
        feed(backend.as_mut(), b"\x1b[?2027h\x1bc\x1b[?2027$p"),
        b"\x1b[?2027;2$y"
    );
}

#[test]
fn el_reinicio_completo_quita_el_titulo_y_lo_avisa() {
    // libghostty quita el título al reiniciar sin llamar al callback del
    // título (medido en P9): el aviso lo da el backend.
    let mut backend = corpus_backend(size(20, 3)).unwrap();
    feed(backend.as_mut(), b"\x1b]2;hola\x07");
    assert_eq!(full(backend.as_mut()).title, "hola");
    assert!(
        backend
            .drain_events()
            .contains(&TermEvent::Title("hola".to_owned()))
    );
    feed(backend.as_mut(), b"\x1bc");
    let events = backend.drain_events();
    assert!(
        events.contains(&TermEvent::Title(String::new())),
        "{events:?}"
    );
    assert_eq!(full(backend.as_mut()).title, "");
    // Sin título puesto, el reinicio no avisa de ninguno.
    feed(backend.as_mut(), b"\x1bc");
    let events = backend.drain_events();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, TermEvent::Title(_))),
        "{events:?}"
    );
}

/// Quien no dice nada tiene el cursor que parpadea; el que lo quiere fijo lo pide.
#[test]
fn el_cursor_de_serie_parpadea() {
    let mut backend = corpus_backend(size(20, 5)).unwrap();
    assert!(full(backend.as_mut()).cursor.blinking, "al empezar");
    for (bytes, blinking, when) in [
        ("\x1b[2 q", false, "fijo con DECSCUSR"),
        ("\x1b[0 q", true, "el de serie"),
        ("\x1b[?12l", false, "sin el modo 12"),
        ("\x1b[?12h", true, "con el modo 12"),
        ("\x1b[2 q\x1bc", true, "tras un reinicio (RIS)"),
        ("\x1b[2 q\x1b[!p", true, "tras un reinicio suave (DECSTR)"),
        ("\x1b[?1049h", true, "en la pantalla alternativa"),
    ] {
        feed(backend.as_mut(), bytes.as_bytes());
        assert_eq!(full(backend.as_mut()).cursor.blinking, blinking, "{when}");
    }
}

#[test]
fn la_forma_del_cursor_sigue_a_decscusr() {
    for (number, shape, blinking) in [
        (0, CursorShape::Block, true),
        (1, CursorShape::Block, true),
        (2, CursorShape::Block, false),
        (3, CursorShape::Underline, true),
        (4, CursorShape::Underline, false),
        (5, CursorShape::Bar, true),
        (6, CursorShape::Bar, false),
    ] {
        let mut backend = corpus_backend(size(20, 3)).unwrap();
        feed(backend.as_mut(), format!("\x1b[{number} q").as_bytes());
        let cursor = full(backend.as_mut()).cursor;
        assert_eq!(
            (cursor.shape, cursor.blinking),
            (shape, blinking),
            "{number}"
        );
    }
}

fn says_yes(reply: &[u8]) -> bool {
    reply.windows(3).any(|window| window == b";OK")
}

#[test]
fn tras_un_reinicio_completo_las_imagenes_siguen_apagadas() {
    let mut backend = corpus_backend(size(20, 3)).unwrap();
    let before = feed(backend.as_mut(), KITTY_IMAGE_QUERY);
    assert!(!says_yes(&before), "{before:?}");
    let after = feed(backend.as_mut(), b"\x1bc");
    assert!(!says_yes(&after), "{after:?}");
    let again = feed(backend.as_mut(), KITTY_IMAGE_QUERY);
    assert!(!says_yes(&again), "{again:?}");
}

#[test]
fn con_imagenes_la_misma_consulta_si_dice_que_si() {
    // El testigo de que el test de arriba puede fallar: con un límite, la
    // biblioteca contesta que sí.
    let options = TerminalOptions {
        kitty_image_storage_limit: 1024 * 1024,
        ..CORPUS_OPTIONS
    };
    let mut backend = backend_with(size(20, 3), options, CORPUS_INPUT).unwrap();
    let reply = feed(backend.as_mut(), KITTY_IMAGE_QUERY);
    assert!(says_yes(&reply), "{reply:?}");
}
