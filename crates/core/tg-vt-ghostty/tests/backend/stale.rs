//! La red contra el fotograma atrasado (nota 0004, «Decisiones
//! (2026-12-17)», punto 2): con el modo 2027 apagado, libghostty no marca
//! como cambiada la celda a la que se le añade un carácter que se combina
//! con el anterior, y un estado de render que se reutiliza la enseña vieja.
//!
//! Cada caso da los bytes en dos trozos y pide un fotograma entre los dos,
//! que es lo que deja ver el fallo; el fotograma final tiene que ser el de
//! un backend nuevo que recibe todo de una vez.

use tg_vt::contract::snapshot_reflects_script;
use tg_vt::{CellWidth, Frame, SnapshotKind, TerminalBackend};

use crate::support::{corpus_backend, feed, full, ready, size};

/// Los cinco combinantes de 0004: U+200B y U+200D tras «a», U+0301 tras
/// «e», U+FE0F tras U+2764 y U+0E35 tras U+0E17.
const PAIRS: [(&str, &str); 5] = [
    ("a", "\u{200B}"),
    ("a", "\u{200D}"),
    ("e", "\u{0301}"),
    ("\u{2764}", "\u{FE0F}"),
    ("\u{0E17}", "\u{0E35}"),
];

/// El fotograma de `chunks` con uno entre cada trozo, aplicado sobre los
/// anteriores, y el de un backend nuevo con todo de una vez.
fn stepped_and_fresh(chunks: &[&str]) -> (Frame, Frame) {
    let grid = size(20, 3);
    let mut stepped = corpus_backend(grid).unwrap();
    let mut frame = full(stepped.as_mut());
    for chunk in chunks {
        feed(stepped.as_mut(), chunk.as_bytes());
        let update = stepped.snapshot(SnapshotKind::SinceLast).unwrap();
        update.validate().unwrap();
        frame.apply(update).unwrap();
    }
    let mut fresh = corpus_backend(grid).unwrap();
    feed(fresh.as_mut(), chunks.concat().as_bytes());
    (frame, full(fresh.as_mut()))
}

/// Lo que se ve de la fila 0: su texto con los grafemas enteros.
fn seen(frame: &Frame) -> String {
    frame.rows[0].text()
}

fn assert_same_as_fresh(label: &str, chunks: &[&str]) {
    let (stepped, fresh) = stepped_and_fresh(chunks);
    assert_eq!(seen(&stepped), seen(&fresh), "{label}: {chunks:?}");
    assert_eq!(stepped.rows, fresh.rows, "{label}: {chunks:?}");
    assert_eq!(stepped.cursor, fresh.cursor, "{label}: {chunks:?}");
    let script: Vec<&[u8]> = chunks.iter().map(|chunk| chunk.as_bytes()).collect();
    snapshot_reflects_script(corpus_backend, size(20, 3), &script)
        .unwrap_or_else(|violation| panic!("{label}: {violation}"));
}

#[test]
fn con_el_2027_apagado_el_combinante_sale_en_el_fotograma_siguiente() {
    for (base, mark) in PAIRS {
        let first = format!("\x1b[?2027l{base}");
        assert_same_as_fresh("2027 apagado", &[&first, mark]);
    }
}

#[test]
fn apagar_escribir_y_encender_en_el_mismo_trozo_tambien() {
    // Mirar el modo antes de cada fotograma no lo ve: cuando se pide el
    // fotograma, el modo ya vuelve a estar encendido.
    for (base, mark) in PAIRS {
        let second = format!("\x1b[?2027l{mark}\x1b[?2027h");
        assert_same_as_fresh("apagado y encendido en un trozo", &[base, &second]);
    }
}

#[test]
fn tras_volver_a_encender_el_modo_el_fotograma_sigue_al_dia() {
    for (base, mark) in PAIRS {
        let first = format!("\x1b[?2027l{base}");
        assert_same_as_fresh(
            "encendido después",
            &[&first, mark, "\x1b[?2027h", "x", "\u{0301}"],
        );
    }
}

#[test]
fn con_el_modo_partido_entre_dos_trozos_tambien() {
    for (base, mark) in PAIRS {
        let first = format!("{base}\x1b[?20");
        let second = format!("27l{mark}");
        assert_same_as_fresh("modo partido", &[&first, &second]);
    }
}

#[test]
fn restaurar_el_modo_con_xtrestore_tambien() {
    // XTSAVE con el modo encendido, apagarlo y escribir; en el trozo
    // siguiente, el combinante y XTRESTORE, que lo vuelve a encender: cuando
    // se pide el fotograma, el modo está encendido otra vez.
    for (base, mark) in PAIRS {
        let first = format!("\x1b[?2027s\x1b[?2027l{base}");
        let second = format!("{mark}\x1b[?2027r");
        assert_same_as_fresh("XTRESTORE", &[&first, &second]);
    }
}

#[test]
fn el_reinicio_suave_deja_el_modo_como_estaba() {
    // Medido en P9: DECSTR (`CSI ! p`) no cambia el modo 2027, ni encendido
    // ni apagado, así que no puede dejar atrasado un fotograma. El backend
    // lee igual el siguiente de un estado de render nuevo, por si una versión
    // posterior lo cambiara.
    for (set, reply) in [
        (&b"\x1b[?2027h"[..], &b"\x1b[?2027;1$y"[..]),
        (b"\x1b[?2027l", b"\x1b[?2027;2$y"),
    ] {
        let mut backend = corpus_backend(size(20, 3)).unwrap();
        feed(backend.as_mut(), set);
        assert_eq!(feed(backend.as_mut(), b"\x1b[!p\x1b[?2027$p"), reply);
    }
    for (base, mark) in PAIRS {
        let first = format!("\x1b[?2027l{base}");
        let second = format!("{mark}\x1b[!p");
        assert_same_as_fresh("DECSTR", &[&first, &second]);
    }
}

#[test]
fn el_fotograma_parcial_sigue_trayendo_solo_lo_que_cambia() {
    let grid = size(20, 3);
    let mut backend = corpus_backend(grid).unwrap();
    feed(backend.as_mut(), b"uno\r\ndos");
    full(backend.as_mut());
    feed(backend.as_mut(), b"\r\ntres");
    let update = backend.snapshot(SnapshotKind::SinceLast).unwrap();
    assert!(!update.full);
    let rows: Vec<u16> = update.rows.iter().map(|row| row.y).collect();
    assert_eq!(rows, [2]);
}

/// Lo que suman los fotogramas parciales de `chunks` tiene que ser el último
/// completo, y todos, cumplir sus invariantes.
#[track_caller]
fn partials_add_up(cols: u16, chunks: &[&[u8]]) -> Frame {
    let mut backend = ready(cols, 4);
    let mut seen = full(&mut backend);
    for chunk in chunks {
        feed(&mut backend, chunk);
        let update = backend.snapshot(SnapshotKind::SinceLast).unwrap();
        update.validate().unwrap();
        seen.apply(update).unwrap();
    }
    let mut whole = ready(cols, 4);
    feed(&mut whole, &chunks.concat());
    assert_eq!(seen, full(&mut whole), "{chunks:?}");
    seen
}

/// `CSI 1 J` quita de las filas de arriba que siguen en la de abajo, y si ya
/// estaban en blanco la biblioteca no las da por cambiadas. Lo encontró la
/// entrada aleatoria larga.
#[test]
fn borrar_hacia_arriba_unas_filas_ya_en_blanco_les_quita_que_siguen_abajo() {
    for erase in ["\x1b[1J", "\x1b[?1J", "\x1b[01J", "\x1b[1;J"] {
        let chunks = [&b"aab\x1b[H\x1b[2@\x1b[4H"[..], erase.as_bytes()];
        let frame = partials_add_up(2, &chunks);
        // Con `?` solo borra lo que no está protegido, y deja las filas como estaban.
        let wrapped = frame.rows.iter().any(|row| row.wrapped);
        assert_eq!(wrapped, erase.contains('?'), "{erase:?}");
    }
}

/// Con `ESC V` lo que se escribe queda protegido, y borrar la pantalla no se lo
/// lleva. Un carácter que se ensancha después de cambiar eso tiene una mitad
/// protegida y la otra no, y la biblioteca borra solo una.
#[test]
fn borrar_medio_caracter_protegido_no_rompe_el_fotograma() {
    let widen = "\u{94d}ष".as_bytes();
    for (before, after, left) in [
        // La primera mitad se borra y la segunda no.
        (&b"a\x1bV"[..], &b""[..], ' '),
        // Al revés.
        (b"\x1bVa\x1bW", b"", 'a'),
        (b"\x1bVa\x1bW", b"\x1bV", 'a'),
    ] {
        let first = [before, widen, after].concat();
        let frame = partials_add_up(20, &[&first, b"\x1b[2J"]);
        let cells = &frame.rows[0].cells;
        assert_eq!((cells[0].ch, cells[1].ch), (left, ' '), "{before:?}");
        for cell in &cells[..2] {
            assert_eq!(cell.width, CellWidth::Narrow, "{before:?}");
        }
    }
}
