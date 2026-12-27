//! win32-input-mode (`?9001`), que libghostty-vt no conoce: lo lleva el
//! backend con su propio lector de bytes. Qué bytes da entonces cada
//! tecla lo dicen las tablas de entrada (`input.rs`).

use crate::support::{corpus_backend, feed, full, size};

fn win32_after(chunks: &[&[u8]]) -> (bool, bool) {
    let mut backend = corpus_backend(size(20, 3)).unwrap();
    for chunk in chunks {
        feed(backend.as_mut(), chunk);
    }
    let modes = full(backend.as_mut()).modes;
    (modes.win32_input, modes.focus_events)
}

#[test]
fn se_enciende_y_se_apaga() {
    assert_eq!(win32_after(&[b"\x1b[?9001h"]), (true, false));
    assert_eq!(
        win32_after(&[b"\x1b[?9001h", b"\x1b[?9001l"]),
        (false, false)
    );
    assert_eq!(win32_after(&[b"\x1b[?9001h\x1b[?9001l"]), (false, false));
}

#[test]
fn partido_en_cualquier_sitio_y_byte_a_byte() {
    let whole: &[u8] = b"x\x1b[?9001hy";
    for cut in 0..=whole.len() {
        let (first, second) = whole.split_at(cut);
        assert_eq!(
            win32_after(&[first, second]),
            (true, false),
            "corte en {cut}"
        );
    }
    let bytes: Vec<&[u8]> = whole.chunks(1).collect();
    assert_eq!(win32_after(&bytes), (true, false));
}

#[test]
fn junto_a_otros_modos() {
    assert_eq!(win32_after(&[b"\x1b[?9001;1004h"]), (true, true));
    assert_eq!(win32_after(&[b"\x1b[?1004;9001h"]), (true, true));
    assert_eq!(
        win32_after(&[b"\x1b[?9001;1004h", b"\x1b[?1004;9001l"]),
        (false, false)
    );
    assert_eq!(
        win32_after(&[b"\x1b[?9001;1004h", b"\x1b[?1004l"]),
        (true, false)
    );
}

#[test]
fn el_reinicio_completo_lo_apaga() {
    assert_eq!(win32_after(&[b"\x1b[?9001h", b"\x1bc"]), (false, false));
    assert_eq!(win32_after(&[b"\x1b[?9001h\x1bc"]), (false, false));
    assert_eq!(
        win32_after(&[b"\x1b[?9001h\x1bc\x1b[?9001h"]),
        (true, false)
    );
}

#[test]
fn dentro_de_otra_secuencia_no_cuenta() {
    // Un título que lleva el texto, sin escape.
    assert_eq!(win32_after(&[b"\x1b]0;[?9001h\x07"]), (false, false));
    // Con otros prefijos no es el modo privado.
    assert_eq!(win32_after(&[b"\x1b[9001h"]), (false, false));
    assert_eq!(win32_after(&[b"\x1b[>9001h"]), (false, false));
}

#[test]
fn con_mas_de_24_parametros_no_cuenta_como_en_libghostty() {
    // libghostty descarta una secuencia CSI con más de 24 parámetros, y el
    // lector de bytes también (medido en P9): el 1004 lo pone libghostty y el
    // 9001, el lector.
    let with = |params: usize| format!("\x1b[?{}9001h", "1004;".repeat(params - 1));
    assert_eq!(win32_after(&[with(24).as_bytes()]), (true, true));
    assert_eq!(win32_after(&[with(25).as_bytes()]), (false, false));
}
