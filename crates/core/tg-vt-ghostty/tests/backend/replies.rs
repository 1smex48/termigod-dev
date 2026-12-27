//! Las respuestas desde el primer byte a las tres consultas que pide P9
//! (nota 0003, líneas 219 a 221), en un backend recién creado, sin
//! `resize` ni fotograma, y partidas por cualquier sitio.

use crate::support::{corpus_backend, feed, size};

fn replies_split(query: &[u8]) -> Vec<(usize, Vec<u8>, Vec<u8>)> {
    (0..query.len())
        .map(|cut| {
            let mut backend = corpus_backend(size(20, 3)).unwrap();
            let (first, second) = query.split_at(cut);
            let before = feed(backend.as_mut(), first);
            let after = feed(backend.as_mut(), second);
            (cut, before, after)
        })
        .collect()
}

fn answers_in_the_last_byte(query: &[u8], expected: &[u8]) {
    for (cut, before, after) in replies_split(query) {
        assert!(before.is_empty(), "corte en {cut}: {before:?}");
        assert_eq!(after, expected, "corte en {cut}");
    }
}

#[test]
fn atributos_del_dispositivo() {
    let mut backend = corpus_backend(size(20, 3)).unwrap();
    let reply = feed(backend.as_mut(), b"\x1b[c");
    assert!(
        reply.starts_with(b"\x1b[?") && reply.ends_with(b"c"),
        "{reply:?}"
    );
    answers_in_the_last_byte(b"\x1b[c", &reply);
}

#[test]
fn posicion_del_cursor() {
    answers_in_the_last_byte(b"\x1b[6n", b"\x1b[1;1R");
    let mut backend = corpus_backend(size(20, 3)).unwrap();
    assert_eq!(feed(backend.as_mut(), b"ab\r\nc\x1b[6n"), b"\x1b[2;2R");
}

#[test]
fn estado_del_modo_2026() {
    answers_in_the_last_byte(b"\x1b[?2026$p", b"\x1b[?2026;2$y");
    let mut backend = corpus_backend(size(20, 3)).unwrap();
    assert_eq!(
        feed(backend.as_mut(), b"\x1b[?2026h\x1b[?2026$p"),
        b"\x1b[?2026;1$y"
    );
}
