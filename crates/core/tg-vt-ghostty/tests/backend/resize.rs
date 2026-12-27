//! El tamaño: lo que hace un cambio de tamaño, y que un programa no puede
//! cambiar las columnas por su cuenta (DECCOLM).
//!
//! `RESIZE_PULL_SCROLLBACK`: si al crecer en filas vuelven a la pantalla
//! filas del historial. Va apagada en Windows, donde el pseudoterminal es
//! ConPTY, que lleva su propia pantalla sin historial, y encendida, su valor
//! de serie, en Linux y macOS (nota 0004, «Decisiones (2026-12-17)», punto
//! 3). La decide quien abre el terminal, con
//! [`TerminalOptions::resize_pulls_scrollback`]; el valor de cada sistema es
//! [`RESIZE_PULLS_SCROLLBACK`].

use std::time::Instant;

use tg_testkit::{CELL_PX, CORPUS_INPUT, CORPUS_OPTIONS, Rng, show};
use tg_vt::{
    Frame, LineBounds, LineRange, MouseTracking, Scroll, TerminalBackend, TerminalOptions,
};
use tg_vt_ghostty::{GhosttyBackend, RESIZE_PULLS_SCROLLBACK};

use crate::support::{feed, full, ready, row_text, size};

/// Cinco líneas en tres filas, con el cursor en la última, y después de 3 a
/// 5 filas, con la opción a `pull`. Devuelve el fotograma y el backend.
fn grown(pull: bool) -> (Frame, GhosttyBackend) {
    let options = TerminalOptions {
        resize_pulls_scrollback: pull,
        ..CORPUS_OPTIONS
    };
    let mut backend = GhosttyBackend::new(size(10, 3), options, CORPUS_INPUT).unwrap();
    backend.resize(size(10, 3), CELL_PX).unwrap();
    feed(&mut backend, b"1\r\n2\r\n3\r\n4\r\n5");
    let before = full(&mut backend);
    assert_eq!(before.top_line, 2);
    assert_eq!((before.cursor.x, before.cursor.y), (1, 2));
    backend.resize(size(10, 5), CELL_PX).unwrap();
    (full(&mut backend), backend)
}

fn texts(frame: &Frame) -> Vec<String> {
    (0..frame.rows.len()).map(|y| row_text(frame, y)).collect()
}

#[test]
fn el_valor_de_cada_sistema() {
    let expected = match std::env::consts::OS {
        "windows" => false,
        "linux" | "macos" => true,
        other => panic!("este crate no enlaza libghostty-vt en {other}"),
    };
    assert_eq!(RESIZE_PULLS_SCROLLBACK, expected);
}

#[test]
fn encendida_crecer_trae_filas_del_historial() {
    let (frame, mut backend) = grown(true);
    assert_eq!(texts(&frame), ["1", "2", "3", "4", "5"]);
    assert_eq!((frame.cursor.x, frame.cursor.y), (1, 4));
    // Las filas que vuelven conservan su número.
    assert_eq!(frame.top_line, 0);
    assert_eq!(frame.lines, LineBounds { first: 0, last: 4 });
    assert_eq!(backend.line_bounds(), frame.lines);
    assert_eq!(
        backend.scrollback_text(LineRange::new(0, 5)),
        "1\n2\n3\n4\n5"
    );
    // Y se sigue numerando desde ahí.
    feed(&mut backend, b"\r\n6");
    let frame = full(&mut backend);
    assert_eq!(texts(&frame), ["2", "3", "4", "5", "6"]);
    assert_eq!(frame.top_line, 1);
    assert_eq!(frame.lines, LineBounds { first: 0, last: 5 });
}

#[test]
fn apagada_crecer_anade_filas_en_blanco_abajo() {
    let (frame, mut backend) = grown(false);
    assert_eq!(texts(&frame), ["3", "4", "5", "", ""]);
    assert_eq!((frame.cursor.x, frame.cursor.y), (1, 2));
    assert_eq!(frame.top_line, 2);
    assert_eq!(frame.lines, LineBounds { first: 0, last: 6 });
    assert_eq!(backend.line_bounds(), frame.lines);
    assert_eq!(backend.scrollback_text(LineRange::new(0, 2)), "1\n2");
    feed(&mut backend, b"\r\n6");
    let frame = full(&mut backend);
    assert_eq!(texts(&frame), ["3", "4", "5", "6", ""]);
    assert_eq!(frame.top_line, 2);
}

/// Con el valor del sistema, crecer hace lo que dice la nota 0004: en
/// Windows, filas en blanco abajo; en Linux y macOS, filas del historial.
#[test]
fn con_el_valor_del_sistema_crecer_hace_lo_de_su_sistema() {
    let (frame, _) = grown(RESIZE_PULLS_SCROLLBACK);
    let expected: &[&str] = if cfg!(windows) {
        &["3", "4", "5", "", ""]
    } else {
        &["1", "2", "3", "4", "5"]
    };
    assert_eq!(texts(&frame), expected);
}

/// Un backend de `cols`x`rows` con la opción a `pull`.
fn sized(cols: u16, rows: u16, pull: bool) -> GhosttyBackend {
    let options = TerminalOptions {
        resize_pulls_scrollback: pull,
        ..CORPUS_OPTIONS
    };
    let mut backend = GhosttyBackend::new(size(cols, rows), options, CORPUS_INPUT).unwrap();
    backend.resize(size(cols, rows), CELL_PX).unwrap();
    backend
}

/// Lo que se ve, sin las filas en blanco de abajo.
fn seen(frame: &Frame) -> Vec<String> {
    let mut rows = texts(frame);
    while rows.last().is_some_and(String::is_empty) {
        rows.pop();
    }
    rows
}

/// Con la pantalla a medio llenar, quitar filas quita las que están en blanco
/// debajo, y el texto se queda donde está. Aquí se iba entero al historial: la
/// biblioteca no quita una fila en blanco si la señala una referencia, y la
/// numeración tenía dos puestas en filas de debajo.
#[test]
fn al_quitar_filas_se_van_antes_las_que_estan_en_blanco() {
    for pull in [false, true] {
        let mut backend = sized(20, 12, pull);
        feed(&mut backend, b"uno\r\ndos\r\ntres\r\n");
        for rows in [9, 6, 4] {
            backend.resize(size(20, rows), CELL_PX).unwrap();
            let frame = full(&mut backend);
            assert_eq!(seen(&frame), ["uno", "dos", "tres"], "{pull}, {rows} filas");
            assert_eq!((frame.cursor.x, frame.cursor.y), (0, 3), "{pull}, {rows}");
            assert_eq!(frame.top_line, 0, "{pull}, {rows} filas");
            assert_eq!(frame.lines.last, u64::from(rows) - 1, "{pull}, {rows}");
        }
        // Ya sin ninguna en blanco, lo de arriba sí pasa al historial.
        backend.resize(size(20, 2), CELL_PX).unwrap();
        let frame = full(&mut backend);
        assert_eq!(seen(&frame), ["tres"], "{pull}");
        assert_eq!(frame.top_line, 2, "{pull}");
        assert_eq!(frame.lines, LineBounds { first: 0, last: 3 }, "{pull}");
    }
}

/// Lo mismo a lo ancho: si una línea pasa a ocupar más filas y debajo hay sitio,
/// las de arriba no se mueven.
#[test]
fn al_estrechar_con_sitio_debajo_lo_de_arriba_no_se_mueve() {
    for pull in [false, true] {
        let mut backend = sized(40, 10, pull);
        let long = "0123456789".repeat(3);
        feed(&mut backend, format!("abc\r\n{long}\r\nfin").as_bytes());
        backend.resize(size(20, 10), CELL_PX).unwrap();
        let frame = full(&mut backend);
        assert_eq!(
            seen(&frame),
            ["abc", &long[..20], &long[20..], "fin"],
            "{pull}"
        );
        assert_eq!((frame.cursor.x, frame.cursor.y), (3, 3), "{pull}");
        assert_eq!(frame.lines, LineBounds { first: 0, last: 9 }, "{pull}");
        backend.resize(size(40, 10), CELL_PX).unwrap();
        let frame = full(&mut backend);
        assert_eq!(seen(&frame), ["abc", &long, "fin"], "{pull}");
        assert_eq!(frame.lines, LineBounds { first: 0, last: 9 }, "{pull}");
    }
}

/// Con un programa en la pantalla alternativa, la principal cambia de tamaño
/// también, y al volver tiene que seguir igual.
#[test]
fn con_la_alternativa_puesta_la_principal_tampoco_se_mueve() {
    for pull in [false, true] {
        let mut backend = sized(20, 12, pull);
        feed(
            &mut backend,
            b"uno\r\ndos\r\ntres\r\n\x1b[?1049h\x1b[Hdentro",
        );
        for rows in [9, 7, 5] {
            backend.resize(size(20, rows), CELL_PX).unwrap();
        }
        feed(&mut backend, b"\x1b[?1049l");
        let frame = full(&mut backend);
        assert_eq!(seen(&frame), ["uno", "dos", "tres"], "{pull}");
        assert_eq!(frame.lines, LineBounds { first: 0, last: 4 }, "{pull}");
        // Y se sigue numerando bien.
        feed(&mut backend, b"cuatro\r\ncinco\r\nseis");
        let frame = full(&mut backend);
        assert_eq!(seen(&frame), ["dos", "tres", "cuatro", "cinco", "seis"]);
        assert_eq!(frame.lines, LineBounds { first: 0, last: 5 }, "{pull}");
    }
}

/// Las referencias que se dejan de usar al borrarse el historial tampoco pueden
/// quedarse puestas en una fila de la pantalla.
#[test]
fn tras_borrar_el_historial_quitar_filas_tampoco_mueve_el_texto() {
    for pull in [false, true] {
        let mut backend = sized(20, 6, pull);
        let lines: String = (1..=20).map(|n| format!("L{n}\r\n")).collect();
        feed(&mut backend, lines.as_bytes());
        // Borra el historial y la pantalla, y escribe arriba.
        feed(&mut backend, b"\x1b[3J\x1b[H\x1b[2Juno\r\ndos");
        backend.resize(size(20, 3), CELL_PX).unwrap();
        let frame = full(&mut backend);
        assert_eq!(seen(&frame), ["uno", "dos"], "{pull}");
        assert_eq!(frame.lines.first, frame.top_line, "{pull}");
    }
}

/// Para leer un fotograma con la vista subida se mueve la de la biblioteca, que deja
/// una referencia suya donde estuvo. Si esa fila vuelve a la pantalla al crecer, es otra
/// en blanco que no se quita.
#[test]
fn tras_subir_y_bajar_la_vista_quitar_filas_no_vacia_la_pantalla() {
    for pull in [false, true] {
        for up in [1, 10, 60, 185] {
            let context = format!("trae historial: {pull}, subida {up}");
            let mut backend = sized(80, 15, pull);
            feed(&mut backend, "línea\r\n".repeat(200).as_bytes());
            backend.scroll(Scroll::By(-up)).unwrap();
            assert_eq!(full(&mut backend).lines_below(), up.unsigned_abs());
            backend.scroll(Scroll::Bottom).unwrap();
            full(&mut backend);
            backend.resize(size(80, 50), CELL_PX).unwrap();
            feed(&mut backend, b"\x1b[H\x1b[2Juno\r\ndos\r\ntres");
            let top = full(&mut backend).top_line;
            backend.resize(size(80, 15), CELL_PX).unwrap();
            let frame = full(&mut backend);
            assert_eq!(seen(&frame), ["uno", "dos", "tres"], "{context}");
            assert_eq!(frame.top_line, top, "{context}");
        }
    }
}

/// Salir de un programa como vim deja guardado el cursor en la fila en la que se abrió, y
/// la biblioteca la trata como si tuviera texto. Ese cursor ya se ha usado: no lo espera
/// nadie.
#[test]
fn tras_salir_de_la_alternativa_quitar_filas_no_vacia_la_pantalla() {
    for pull in [false, true] {
        for (cols, rows) in [(80, 18), (60, 24), (60, 18)] {
            let context = format!("trae historial: {pull}, a {cols}x{rows}");
            let mut backend = sized(80, 24, pull);
            feed(&mut backend, "línea\r\n".repeat(40).as_bytes());
            feed(&mut backend, b"\x1b[?1049h\x1b[Hdentro\x1b[?1049l");
            feed(&mut backend, b"\x1b[H\x1b[2Juno\r\ndos\r\ntres");
            backend.resize(size(cols, rows), CELL_PX).unwrap();
            let frame = full(&mut backend);
            assert_eq!(seen(&frame), ["uno", "dos", "tres"], "{context}");
            assert_eq!((frame.cursor.x, frame.cursor.y), (4, 2), "{context}");
        }
    }
}

/// El cursor que guarda un programa con `ESC 7` o `CSI s` es suyo, haya salido antes de la
/// alternativa o no: un cambio de tamaño no lo toca.
#[test]
fn un_cambio_de_tamano_no_pierde_el_cursor_guardado() {
    for before in ["", "\x1b[?1049h\x1b[?1049l"] {
        for (save, restore) in [
            ("\x1b7", "\x1b8"),
            ("\x1b[s", "\x1b[u"),
            ("\x1b[?1048h", "\x1b[?1048l"),
            ("\x1b[3;5H\x1b[?1049h", "\x1b[?1049l"),
        ] {
            let context = format!("{before:?} {save:?}");
            let mut backend = sized(40, 12, false);
            let text = format!("uno\r\ndos\r\n{before}\x1b[3;5H{save}\x1b[Harriba");
            feed(&mut backend, text.as_bytes());
            backend.resize(size(40, 8), CELL_PX).unwrap();
            feed(&mut backend, restore.as_bytes());
            let cursor = full(&mut backend).cursor;
            assert_eq!((cursor.x, cursor.y), (4, 2), "{context}");
        }
    }
}

/// Lo mismo cuando no es un simple `ESC 7`: el cursor que se recupera es el que saldría
/// sin haber cambiado de tamaño.
#[test]
fn un_cambio_de_tamano_no_cambia_que_cursor_se_recupera() {
    let save = "\x1b[3;4H\x1b7";
    let vim = "\x1b[?1049h\x1b[?1049l";
    for (what, bytes, expected) in [
        (
            "vim dentro de quien entró con 47",
            format!("{save}\x1b[?47h{vim}\x1b[2;2H"),
            (3, 2),
        ),
        (
            "lo mismo con 1047, y después se sale",
            format!("{save}\x1b[?1047h{vim}\x1b[?1047l\x1b[2;2H"),
            (3, 2),
        ),
        (
            "DECSTR lo olvida",
            format!("\x1b[3;4H{vim}\x1b[!p\x1b[5;5H"),
            (0, 0),
        ),
        (
            "XTRESTORE lo guarda otra vez",
            format!("\x1b[?1048h\x1b[?1048s{vim}\x1b[3;4H\x1b[?1048r\x1b[5;5H"),
            (3, 2),
        ),
        (
            "dentro de la alternativa hay otro",
            format!("{vim}\x1b[?47h\x1b[5;5H"),
            (0, 0),
        ),
    ] {
        for resizes in [false, true] {
            let mut backend = sized(20, 7, false);
            feed(&mut backend, bytes.as_bytes());
            if resizes {
                backend.resize(size(20, 6), CELL_PX).unwrap();
            }
            feed(&mut backend, b"\x1b8");
            let cursor = full(&mut backend).cursor;
            assert_eq!((cursor.x, cursor.y), expected, "{what}, {resizes}");
        }
    }
}

/// Un cambio de tamaño puede llegar con una secuencia o un carácter a medias, y no los
/// rompe.
#[test]
fn un_cambio_de_tamano_no_rompe_lo_que_llega_partido() {
    for (first, rest, expected) in [
        ("\x1b[3", "1mrojo", "rojo"),
        ("\x1b]0;tít", "ulo\x07texto", "texto"),
        ("\x1b", "[1mnegrita", "negrita"),
    ] {
        let mut backend = sized(40, 12, false);
        feed(&mut backend, b"\x1b[?1049h\x1b[?1049l");
        feed(&mut backend, first.as_bytes());
        backend.resize(size(40, 8), CELL_PX).unwrap();
        feed(&mut backend, rest.as_bytes());
        assert_eq!(seen(&full(&mut backend)), [expected], "{first:?}");
    }
    let mut backend = sized(40, 12, false);
    feed(&mut backend, b"\x1b[?1049h\x1b[?1049la\xc3");
    backend.resize(size(40, 8), CELL_PX).unwrap();
    feed(&mut backend, b"\xb1o");
    assert_eq!(seen(&full(&mut backend)), ["año"]);
    // Ni separa una tilde suelta de su letra.
    let mut backend = sized(40, 12, false);
    feed(&mut backend, b"\x1b[?1049h\x1b[?1049lcafe");
    backend.resize(size(40, 8), CELL_PX).unwrap();
    feed(&mut backend, "\u{301}s".as_bytes());
    assert_eq!(seen(&full(&mut backend)), ["cafe\u{301}s"]);
}

/// No es lo que se quiere, es lo que hace la biblioteca sola (nota 0004, «Encoger la
/// pantalla (2026-12-25)»). Está aquí para que se note si otra versión lo cambia.
#[test]
fn lo_que_sigue_mandando_texto_al_historial() {
    let blank = "\r\n".repeat(9);
    for (what, below, cols, rows) in [
        (
            "un cursor guardado debajo",
            "\x1b[10;1H\x1b7\x1b[4;1H",
            40,
            6,
        ),
        ("un fondo de color, a lo ancho", "\x1b[44m\x1b[J", 39, 12),
        ("espacios escritos", "\x1b[10;1H \x1b[4;1H", 40, 6),
    ] {
        for pull in [false, true] {
            let mut backend = sized(40, 12, pull);
            feed(&mut backend, format!("{blank}\x1b[H").as_bytes());
            feed(&mut backend, b"uno\r\ndos\r\ntres\r\n");
            feed(&mut backend, below.as_bytes());
            backend.resize(size(cols, rows), CELL_PX).unwrap();
            assert_ne!(full(&mut backend).top_line, 0, "{what}, {pull}");
        }
    }
    // Esta sí es por una referencia que deja mirar el historial, y solo pasa donde
    // agrandar la pantalla lo trae: la fila en la que está vuelve partida en varias.
    let mut backend = sized(100, 5, true);
    feed(&mut backend, "x".repeat(95).as_bytes());
    feed(&mut backend, "\r\ncorta".repeat(6).as_bytes());
    for to in [Scroll::By(-1), Scroll::Bottom] {
        backend.scroll(to).unwrap();
        full(&mut backend);
    }
    backend.resize(size(10, 30), CELL_PX).unwrap();
    feed(&mut backend, b"\x1b[H\x1b[2Ja\r\nb");
    backend.resize(size(10, 5), CELL_PX).unwrap();
    assert_eq!(seen(&full(&mut backend)), [""; 0]);
}

/// Sin historial, quitar muchas filas de golpe no cambia el número de ninguna.
#[test]
fn sin_historial_quitar_filas_de_una_pantalla_enorme_no_cambia_los_numeros() {
    for (cols, rows, to) in [(1000, 623, 24), (500, 700, 50)] {
        let options = TerminalOptions {
            scrollback_lines: 0,
            ..CORPUS_OPTIONS
        };
        let mut backend = GhosttyBackend::new(size(cols, rows), options, CORPUS_INPUT).unwrap();
        backend.resize(size(cols, rows), CELL_PX).unwrap();
        feed(&mut backend, "x\r\n".repeat(usize::from(rows)).as_bytes());
        let before = full(&mut backend);
        backend.resize(size(cols, to), CELL_PX).unwrap();
        let after = full(&mut backend);
        assert_eq!(after.lines.last, before.lines.last, "{cols}x{rows} a {to}");
        assert_eq!(after.top_line, before.lines.last + 1 - u64::from(to));
    }
}

/// Lo que dice la biblioteca de su tamaño, por `CSI 18 t`, que se contesta
/// con las columnas y las filas que tiene ella y no con las del backend; y si
/// deja que el programa cambie las columnas (el modo 40, por DECRQM). Un CAN
/// delante acaba lo que haya a medias.
fn library_size(backend: &mut dyn TerminalBackend) -> String {
    show(&feed(backend, b"\x18\x1b[18t\x1b[?40$p"))
}

/// El tamaño lo decide quien lleva el backend, que se lo dice también al
/// pseudoterminal. libghostty cambia ella sola de columnas, a 132 o a 80, con
/// `CSI ? 3 h` y `CSI ? 3 l` (DECCOLM) si el programa encendió antes el modo
/// 40, y borra la pantalla: el backend no deja que se encienda.
#[test]
fn un_programa_no_puede_cambiar_las_columnas() {
    for cols in [40u16, 100, 200] {
        for bytes in [
            &b"\x1b[?40h\x1b[?3h"[..],
            b"\x1b[?40h\x1b[?3l",
            b"\x1b[?40;3h",
            b"\x1b[?3;40h\x1b[?3h",
            b"\x1b[?0040;h\x1b[?3l",
            b"\x1b[?4\n0h\x1b[?3l",
            b"\x1b[?40h\x1b[?40s\x1b[?40l\x1b[?40r\x1b[?3h",
            b"\x1b[\x9b?40h\x1b[?3h",
        ] {
            for step in [bytes.len(), 1] {
                let label = format!("{} a {cols} columnas, de {step} en {step}", show(bytes));
                let mut backend = ready(cols, 4);
                feed(&mut backend, b"uno\r\ndos\r\ntres\r\n\x1b[1;4H");
                let before = full(&mut backend);
                for piece in bytes.chunks(step) {
                    assert_eq!(feed(&mut backend, piece), b"", "{label}");
                }
                assert_eq!(
                    library_size(&mut backend),
                    show(format!("\x1b[8;4;{cols}t\x1b[?40;2$y").as_bytes()),
                    "{label}"
                );
                // Ni borra la pantalla ni mueve el cursor, salvo por el salto
                // de línea que va dentro de una de ellas.
                let mut after = full(&mut backend);
                if bytes.contains(&b'\n') {
                    assert_eq!((after.cursor.x, after.cursor.y), (3, 1), "{label}");
                    after.cursor = before.cursor;
                }
                assert_eq!(after, before, "{label}");
                assert_eq!(backend.drain_events(), [], "{label}");
            }
        }
    }
}

/// Sin eso, el fotograma salía mal: con 132 columnas en la biblioteca y 99 en
/// el backend, un carácter ancho entre la 99 y la 100 quedaba partido, y lo
/// escrito más allá de la 99 no se veía.
#[test]
fn tras_pedir_132_columnas_el_fotograma_sigue_bien_formado() {
    let mut backend = ready(99, 4);
    // La última va justo delante del texto: cancelada no se come nada.
    feed(&mut backend, b"\x1b[?40h\x1b[?3h\x1b[?40h");
    feed(&mut backend, format!("{}漢fin", "a".repeat(98)).as_bytes());
    let frame = full(&mut backend);
    assert_eq!(row_text(&frame, 0), "a".repeat(98));
    assert_eq!(row_text(&frame, 1), "漢fin");
    assert_eq!(
        backend.scrollback_text(LineRange::new(0, 2)),
        format!("{}漢fin", "a".repeat(98))
    );
}

/// De una secuencia que enciende el modo 40 junto a otros solo se quita ese:
/// los demás se encienden, en el mismo orden.
#[test]
fn los_modos_que_van_con_el_40_se_encienden_igual() {
    for bytes in [
        &b"\x1b[?1049;2004;9001;40;1003h"[..],
        b"\x1b[?40;1049;2004;9001;1003h",
        b"\x1b[?1049;40;2004;40;9001;1003;65576h",
    ] {
        for step in [bytes.len(), 1] {
            let label = format!("{} de {step} en {step}", show(bytes));
            let mut backend = ready(20, 3);
            feed(&mut backend, b"uno\r\ndos\r\ntres\r\ncuatro");
            for piece in bytes.chunks(step) {
                assert_eq!(feed(&mut backend, piece), b"", "{label}");
            }
            let modes = full(&mut backend).modes;
            assert!(modes.alt_screen, "{label}");
            assert!(modes.bracketed_paste, "{label}");
            assert!(modes.win32_input, "{label}");
            assert_eq!(modes.mouse_tracking, MouseTracking::Any, "{label}");
            // La numeración se puso al día antes de cambiar de pantalla.
            assert_eq!(
                backend.line_bounds(),
                LineBounds { first: 1, last: 3 },
                "{label}"
            );
            // El de la salida sincronizada abre su retención.
            backend.tick(Instant::now());
            assert_eq!(backend.next_deadline(), None, "{label}");
            for piece in b"\x1b[?40;2026h".chunks(step) {
                feed(&mut backend, piece);
            }
            assert!(backend.next_deadline().is_some(), "{label}");
            feed(&mut backend, b"\x1b[?2026l");
            // La secuencia acaba donde acababa: lo que sigue es texto.
            feed(&mut backend, b"\x1b[Hx");
            assert_eq!(row_text(&full(&mut backend), 0), "x", "{label}");
        }
    }
}

/// Con trozos al azar de las secuencias que cambian las columnas, revueltos
/// con otras, controles y bytes sueltos de 0x80 a 0x9F, la biblioteca tiene
/// siempre las columnas del backend.
#[test]
fn ninguna_entrada_cambia_las_columnas_de_la_biblioteca() {
    let pieces: [&[u8]; 24] = [
        b"\x1b[?", b"\x1b[?", b"\x1b[?", b"\x9b?", b"\x1b", b"[", b"?", b"40", b"40", b"40h",
        b"3h", b"3l", b";", b"h", b"r", b"s", b"\x90", b"\x9d", b"\x98", b"\x80", b"\xc3", b"P",
        b"\x07", b"\x1bc",
    ];
    let mut rng = Rng::new(40);
    let mut backend = ready(100, 4);
    for _ in 0..4000 {
        let bytes: Vec<u8> = (0..12)
            .flat_map(|_| pieces[usize::try_from(rng.below(24)).unwrap()])
            .copied()
            .collect();
        // Se acaba con lo que las cambia si algo dejó encendido el modo 40.
        feed(&mut backend, &bytes);
        feed(&mut backend, b"\x18\x1b[?3h");
        assert_eq!(
            library_size(&mut backend),
            show(b"\x1b[8;4;100t\x1b[?40;2$y"),
            "{}",
            show(&bytes)
        );
    }
}
