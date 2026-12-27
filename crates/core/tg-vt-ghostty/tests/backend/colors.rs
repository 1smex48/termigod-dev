//! Los colores por defecto (nota 0007), en lo que la quinta regla del
//! contrato no mira o deja a cada núcleo: `ESC c` detrás de algo a medias y
//! con la salida retenida, lo que contesta el backend antes de la primera
//! llamada a `set_default_colors`, los colores de kitty (`OSC 21`) y el
//! reinicio suave (`CSI ! p`); y que dar colores no cambia nada más.

use std::time::Instant;

use tg_testkit::{CELL_PX, CORPUS_INPUT, CORPUS_OPTIONS, Op, script, show};
use tg_vt::{
    GridSize, LineRange, Palette, Rgb, SYNC_HOLD_TIMEOUT, TermEvent, TerminalBackend,
    TerminalColors, TerminalOptions,
};
use tg_vt_ghostty::GhosttyBackend;

use crate::support::{feed, full, ready, row_text};

/// Lo que se pregunta: el texto, el fondo, el cursor y un índice de la
/// paleta, tal como van en su OSC.
const CODES: [&str; 4] = ["10", "11", "12", "4;1"];

/// Los colores de [`colors`] que contestan a [`CODES`].
const GIVEN: [&str; 4] = [
    "rgb:a1a1/a2a2/a3a3",
    "rgb:b1b1/b2b2/b3b3",
    "rgb:c1c1/c2c2/c3c3",
    "rgb:0101/1111/2222",
];

/// Un cambio de los cuatro por el programa, y lo que se contesta después.
const CHANGES: &[u8] =
    b"\x1b]10;#d1d2d3\x07\x1b]11;#e1e2e3\x07\x1b]12;#f1f2f3\x07\x1b]4;1;#313233\x07";
const CHANGED: [&str; 4] = [
    "rgb:d1d1/d2d2/d3d3",
    "rgb:e1e1/e2e2/e3e3",
    "rgb:f1f1/f2f2/f3f3",
    "rgb:3131/3232/3333",
];

/// Unos colores que no son los de la biblioteca ni los de ningún tema.
fn colors() -> TerminalColors {
    TerminalColors {
        foreground: Rgb::new(0xa1, 0xa2, 0xa3),
        background: Rgb::new(0xb1, 0xb2, 0xb3),
        cursor: Rgb::new(0xc1, 0xc2, 0xc3),
        palette: Palette::new(std::array::from_fn(|index| {
            Rgb::new(u8::try_from(index).unwrap(), 0x11, 0x22)
        })),
    }
}

/// Un backend de 20 por 3 con esos colores.
fn with_colors() -> GhosttyBackend {
    let mut backend = ready(20, 3);
    backend.set_default_colors(&colors()).unwrap();
    backend
}

/// Lo que contesta a las consultas de [`CODES`], sin el principio ni el
/// final. Vacío, si no contesta.
fn answers(backend: &mut dyn TerminalBackend) -> [String; 4] {
    CODES.map(|code| {
        let reply = feed(backend, format!("\x1b]{code};?\x07").as_bytes());
        let reply = String::from_utf8(reply).unwrap();
        if reply.is_empty() {
            return reply;
        }
        reply
            .strip_prefix(&format!("\x1b]{code};"))
            .and_then(|rest| rest.strip_suffix('\x07'))
            .unwrap_or_else(|| panic!("{code}: {reply:?}"))
            .to_owned()
    })
}

/// Da `bytes` de una vez y byte a byte, a dos backends de `new_backend`, y
/// llama a `check` con cada uno y con lo que contestó.
fn whole_and_split(
    new_backend: impl Fn() -> GhosttyBackend,
    bytes: &[u8],
    check: impl Fn(&str, GhosttyBackend, Vec<u8>),
) {
    let mut backend = new_backend();
    let replies = feed(&mut backend, bytes);
    check(&format!("{} de una vez", show(bytes)), backend, replies);
    let mut backend = new_backend();
    let replies = bytes
        .iter()
        .flat_map(|byte| feed(&mut backend, &[*byte]))
        .collect();
    check(&format!("{} byte a byte", show(bytes)), backend, replies);
}

/// Lo que contesta y los eventos que da un backend sin colores a `bytes`:
/// lo que se espera de uno que los tiene, si no hay ninguna consulta.
fn without_colors(bytes: &[u8]) -> (Vec<u8>, Vec<TermEvent>) {
    let mut backend = ready(20, 3);
    let replies = feed(&mut backend, bytes);
    (replies, backend.drain_events())
}

/// Un backend con los colores dados y los cuatro cambiados por el programa.
fn changed_by_the_program() -> GhosttyBackend {
    let mut backend = with_colors();
    assert!(feed(&mut backend, CHANGES).is_empty());
    assert_eq!(answers(&mut backend), CHANGED);
    backend
}

/// libghostty conserva en `ESC c` el texto, el fondo y el cursor que puso el
/// programa (nota 0007, M5); el backend los devuelve a los que se le dieron
/// (punto 3.5), sin contestar nada ni dar ningún evento por ello.
#[test]
fn el_reinicio_completo_devuelve_los_cuatro_colores_que_se_dieron() {
    whole_and_split(
        changed_by_the_program,
        b"\x1bc",
        |label, mut backend, replies| {
            assert_eq!(
                (replies, backend.drain_events()),
                without_colors(b"\x1bc"),
                "{label}"
            );
            assert_eq!(answers(&mut backend), GIVEN, "{label}");
        },
    );
    // Lo que el programa cambie detrás, en el mismo `feed`, se conserva, y lo
    // que preguntó delante se contestó con lo de entonces.
    whole_and_split(
        changed_by_the_program,
        b"\x1b]11;?\x07\x1bc\x1b]11;?\x07\x1b]11;#010203\x07",
        |label, mut backend, replies| {
            assert_eq!(
                show(&replies),
                show(b"\x1b]11;rgb:e1e1/e2e2/e3e3\x07\x1b]11;rgb:b1b1/b2b2/b3b3\x07"),
                "{label}"
            );
            let mut expected = GIVEN;
            expected[1] = "rgb:0101/0202/0303";
            assert_eq!(answers(&mut backend), expected, "{label}");
        },
    );
}

/// Tras `ESC c` se siguen aceptando otros colores, y el siguiente `ESC c`
/// vuelve a los últimos que se dieron, no a los primeros.
#[test]
fn el_reinicio_completo_vuelve_a_los_ultimos_que_se_dieron() {
    let mut backend = changed_by_the_program();
    feed(&mut backend, b"\x1bc");
    let mut other = colors();
    other.foreground = Rgb::new(0x01, 0x02, 0x03);
    other.palette = Palette::new([Rgb::new(0x04, 0x05, 0x06); 256]);
    backend.set_default_colors(&other).unwrap();
    let expected = [
        "rgb:0101/0202/0303",
        GIVEN[1],
        GIVEN[2],
        "rgb:0404/0505/0606",
    ];
    assert_eq!(answers(&mut backend), expected);
    feed(&mut backend, CHANGES);
    assert_eq!(answers(&mut backend), CHANGED);
    feed(&mut backend, b"\x1bc");
    assert_eq!(answers(&mut backend), expected);
}

/// Un programa puede reiniciar más de una vez: los colores vuelven en cada
/// `ESC c`, no solo en el primero, sin que nadie los dé otra vez.
#[test]
fn cada_reinicio_completo_devuelve_los_colores_y_no_solo_el_primero() {
    let mut backend = with_colors();
    for round in 1..=3 {
        feed(&mut backend, CHANGES);
        assert_eq!(answers(&mut backend), CHANGED, "vuelta {round}");
        feed(&mut backend, b"\x1bc");
        assert_eq!(answers(&mut backend), GIVEN, "vuelta {round}");
    }
    // Dos en el mismo `feed`: pegados, y con otro cambio entre medias.
    for between in [&b""[..], CHANGES] {
        let bytes = [b"\x1bc", between, b"\x1bc"].concat();
        whole_and_split(
            changed_by_the_program,
            &bytes,
            |label, mut backend, replies| {
                assert_eq!(
                    (replies, backend.drain_events()),
                    without_colors(&bytes),
                    "{label}"
                );
                assert_eq!(answers(&mut backend), GIVEN, "{label}");
            },
        );
    }
}

/// El ESC de `ESC c` acaba lo que haya a medias: una cadena sin cerrar, una
/// secuencia o un carácter de varios bytes. El reinicio vale igual, los
/// colores vuelven y no queda nada escrito.
#[test]
fn el_reinicio_completo_detras_de_algo_a_medias_tambien() {
    for unfinished in [
        &b"\x1b]11;#654321"[..],
        b"\x1b]4;1;#654321;2",
        b"\x1b]2;titulo",
        b"\x1b]110",
        b"\x1b]",
        b"\x1bP$q",
        b"\x1bP+q544e",
        b"\x1bP1;2",
        b"\x1b_Gi=31,s=1",
        b"\x1bXsos",
        b"\x1b^pm",
        b"\x1b[1;31",
        b"\x1b[?2026",
        b"\x1b",
        b"\xe2\x94",
    ] {
        let bytes = [unfinished, b"\x1bc"].concat();
        whole_and_split(
            changed_by_the_program,
            &bytes,
            |label, mut backend, replies| {
                assert_eq!(
                    (replies, backend.drain_events()),
                    without_colors(&bytes),
                    "{label}"
                );
                assert_eq!(answers(&mut backend), GIVEN, "{label}");
                // Los reinicios de color no se han leído como texto.
                feed(&mut backend, b"x");
                let frame = full(&mut backend);
                assert_eq!(row_text(&frame, 0), "x", "{label}");
                assert_eq!((frame.cursor.x, frame.cursor.y), (1, 0), "{label}");
                assert_eq!(frame.title, "", "{label}");
            },
        );
    }
}

/// Lo contrario: un `ESC` cancelado (CAN, SUB o un control C1 de 8 bits, que
/// libghostty sí mira dentro de una secuencia) y una `c` no son un reinicio.
/// La biblioteca escribe la `c`, y los colores del programa siguen puestos.
#[test]
fn un_reinicio_cancelado_no_toca_los_colores() {
    for bytes in [&b"\x1b\x18c"[..], b"\x1b\x1ac", b"\x1b\x80c", b"\x1b\x9cc"] {
        whole_and_split(
            changed_by_the_program,
            bytes,
            |label, mut backend, replies| {
                assert!(replies.is_empty(), "{label}: {}", show(&replies));
                assert_eq!(answers(&mut backend), CHANGED, "{label}");
                assert_eq!(row_text(&full(&mut backend), 0), "c", "{label}");
            },
        );
    }
}

/// Con la salida retenida (modo 2026), las consultas se contestan en el acto,
/// dar otros colores no la cierra ni la alarga, y `ESC c`, que sí la cierra,
/// devuelve también los colores. Con una que ya venció, lo mismo.
#[test]
fn con_la_salida_retenida_valen_las_mismas_reglas() {
    for expired in [false, true] {
        let start = Instant::now();
        let mut backend = ready(20, 3);
        backend.tick(start);
        feed(&mut backend, b"antes");
        full(&mut backend);
        feed(&mut backend, b"\x1b[?2026h\r\ndentro");
        backend.set_default_colors(&colors()).unwrap();
        assert_eq!(answers(&mut backend), GIVEN);
        assert_eq!(backend.next_deadline(), Some(start + SYNC_HOLD_TIMEOUT));
        let frame = full(&mut backend);
        assert!(frame.sync_held);
        assert_eq!(row_text(&frame, 1), "");
        if expired {
            backend.tick(start + SYNC_HOLD_TIMEOUT);
            assert_eq!(row_text(&full(&mut backend), 1), "dentro");
        }

        feed(&mut backend, CHANGES);
        assert_eq!(answers(&mut backend), CHANGED);
        assert!(feed(&mut backend, b"\x1bcz").is_empty());
        assert_eq!(backend.next_deadline(), None);
        let frame = full(&mut backend);
        assert!(!frame.sync_held && !frame.modes.sync_output);
        assert_eq!(row_text(&frame, 0), "z");
        assert_eq!(answers(&mut backend), GIVEN);
    }
}

/// Los colores son del terminal, no de una de sus dos pantallas.
#[test]
fn en_la_pantalla_alternativa_valen_las_mismas_reglas() {
    let mut backend = with_colors();
    feed(&mut backend, b"\x1b[?1049h");
    assert_eq!(answers(&mut backend), GIVEN);
    feed(&mut backend, CHANGES);
    feed(&mut backend, b"\x1b[?1049l");
    assert_eq!(answers(&mut backend), CHANGED);
    feed(&mut backend, b"\x1b[?1049h\x1bc");
    assert_eq!(answers(&mut backend), GIVEN);
}

/// Antes de la primera llamada, el backend no toca los colores: contesta lo
/// que contesta la biblioteca, que en `ESC c` conserva el texto, el fondo y
/// el cursor del programa. La nota 0007 no lo fija (punto 3.6): quien lleva
/// el backend da los colores antes del primer `feed`.
#[test]
fn antes_de_la_primera_llamada_el_reinicio_completo_es_el_de_la_biblioteca() {
    let library_red = "rgb:cccc/6666/6666";
    let mut backend = ready(20, 3);
    assert_eq!(answers(&mut backend), ["", "", "", library_red]);
    feed(&mut backend, CHANGES);
    feed(&mut backend, b"\x1bc");
    let [fg, bg, cursor, _] = CHANGED;
    assert_eq!(answers(&mut backend), [fg, bg, cursor, library_red]);

    // Desde la llamada sí, también con lo que ya estaba puesto.
    backend.set_default_colors(&colors()).unwrap();
    assert_eq!(answers(&mut backend), [fg, bg, cursor, GIVEN[3]]);
    feed(&mut backend, b"\x1bc");
    assert_eq!(answers(&mut backend), GIVEN);
}

/// Dos cosas más de antes de la primera llamada: `OSC 21` sí contesta, con el
/// texto, el fondo y el cursor vacíos; y `OSC 12`, si el programa cambió el
/// color del texto y no el del cursor, contesta con el del texto, y `OSC 21`
/// sigue diciendo que no hay color de cursor.
#[test]
fn antes_de_la_primera_llamada_osc_21_contesta_vacio_y_osc_12_con_el_texto() {
    let query = b"\x1b]21;foreground=?;background=?;cursor=?;1=?\x1b\\";
    let mut backend = ready(20, 3);
    assert_eq!(
        show(&feed(&mut backend, query)),
        show(b"\x1b]21;foreground=;background=;cursor=;1=rgb:cc/66/66\x1b\\")
    );
    feed(&mut backend, b"\x1b]10;#112233\x07");
    let text = "rgb:1111/2222/3333";
    assert_eq!(
        answers(&mut backend),
        [text, "", text, "rgb:cccc/6666/6666"]
    );
    assert_eq!(
        show(&feed(&mut backend, query)),
        show(b"\x1b]21;foreground=rgb:11/22/33;background=;cursor=;1=rgb:cc/66/66\x1b\\")
    );
    // El del cursor, si lo cambia el programa, manda.
    feed(&mut backend, b"\x1b]12;#445566\x07");
    assert_eq!(answers(&mut backend)[2], "rgb:4444/5555/6666");
}

/// La consulta de colores de kitty (`OSC 21`) contesta con los mismos, con 8
/// bits por canal, y lo que cambia el programa por ella es el mismo cambio
/// que con `OSC 10`: `ESC c` también lo quita.
#[test]
fn los_colores_de_kitty_son_los_mismos() {
    let query = b"\x1b]21;foreground=?;background=?;cursor=?;1=?\x1b\\";
    let given =
        b"\x1b]21;foreground=rgb:a1/a2/a3;background=rgb:b1/b2/b3;cursor=rgb:c1/c2/c3;1=rgb:01/11/22\x1b\\";
    let mut backend = with_colors();
    assert_eq!(show(&feed(&mut backend, query)), show(given));
    let change = b"\x1b]21;foreground=#d1d2d3;background=#e1e2e3;cursor=#f1f2f3;1=#313233\x1b\\";
    assert!(feed(&mut backend, change).is_empty());
    assert_eq!(answers(&mut backend), CHANGED);
    feed(&mut backend, b"\x1bc");
    assert_eq!(answers(&mut backend), GIVEN);
    assert_eq!(show(&feed(&mut backend, query)), show(given));
}

/// El reinicio suave devuelve la paleta y conserva el texto, el fondo y el
/// cursor del programa. El contrato no lo fija (nota 0007, punto 3.6): este
/// test está para enterarse si otra versión de la biblioteca hace otra cosa.
#[test]
fn el_reinicio_suave_devuelve_solo_la_paleta() {
    let mut backend = changed_by_the_program();
    assert!(feed(&mut backend, b"\x1b[!p").is_empty());
    let [fg, bg, cursor, _] = CHANGED;
    assert_eq!(answers(&mut backend), [fg, bg, cursor, GIVEN[3]]);
}

/// Dar colores, en cualquier momento, y los reinicios de color que el backend
/// manda detrás de `ESC c` no cambian nada más: con los mismos guiones
/// aleatorios, con muchos `ESC c`, un backend con colores y otro sin ellos
/// dan las mismas respuestas, eventos, fotogramas y líneas.
#[test]
fn con_colores_todo_lo_demas_sale_igual() {
    /// Lo que se ve de un backend tras un paso.
    fn seen(
        backend: &mut GhosttyBackend,
        bytes: &[u8],
    ) -> (Vec<u8>, Vec<TermEvent>, tg_vt::Frame, String) {
        let replies = feed(backend, bytes);
        let events = backend.drain_events();
        let frame = full(backend);
        assert_eq!(frame.lines, backend.line_bounds());
        let first = frame.lines.first;
        let text = backend.scrollback_text(LineRange::new(first, first + 50));
        (replies, events, frame, text)
    }

    let options = TerminalOptions {
        scrollback_lines: 100,
        ..CORPUS_OPTIONS
    };
    for seed in 0..12 {
        let script = script(seed, 160);
        let grid = GridSize::new(script.size.0, script.size.1).unwrap();
        let [mut plain, mut colored] = [(); 2].map(|()| {
            let mut backend = GhosttyBackend::new(grid, options, CORPUS_INPUT).unwrap();
            backend.resize(grid, CELL_PX).unwrap();
            backend
        });
        colored.set_default_colors(&colors()).unwrap();
        for (index, op) in script.ops.iter().enumerate() {
            // Un `ESC c` cada siete pasos, además de los del guion, y otra
            // vez los colores cada cinco.
            let mut bytes = if index % 7 == 0 {
                b"\x1bc".to_vec()
            } else {
                Vec::new()
            };
            match op {
                Op::Feed(piece) => bytes.extend(piece),
                Op::Resize { cols, rows } => {
                    let size = GridSize::new(*cols, *rows).unwrap();
                    plain.resize(size, CELL_PX).unwrap();
                    colored.resize(size, CELL_PX).unwrap();
                }
                // El reloj no, que es el de cada backend.
                Op::Tick(_) | Op::Input(_) | Op::Checkpoint => {}
            }
            if index % 5 == 0 {
                colored.set_default_colors(&colors()).unwrap();
            }
            assert_eq!(
                seen(&mut colored, &bytes),
                seen(&mut plain, &bytes),
                "semilla {seed}, paso {index}: {}",
                show(&bytes)
            );
        }
    }
}
