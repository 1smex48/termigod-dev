//! La numeración absoluta de las líneas, en lo que libghostty-vt hace
//! distinto del backend de juguete: borrar el historial, el reinicio
//! completo, la pantalla alternativa y el historial que se poda.

use tg_testkit::{CORPUS_INPUT, CORPUS_OPTIONS};
use tg_vt::contract::snapshot_reflects_script;
use tg_vt::{GridSize, LineBounds, LineRange, TerminalBackend, TerminalOptions};

use crate::support::{backend_with, corpus_backend, feed, full, ready, row_text, size};

fn lines(count: usize) -> Vec<u8> {
    (1..=count)
        .map(|n| format!("L{n}"))
        .collect::<Vec<_>>()
        .join("\r\n")
        .into_bytes()
}

#[test]
fn ocho_lineas_en_cinco_filas() {
    let mut backend = ready(20, 5);
    feed(&mut backend, &lines(8));
    let frame = full(&mut backend);
    assert_eq!(frame.top_line, 3);
    assert_eq!(frame.lines, LineBounds { first: 0, last: 7 });
    assert_eq!(backend.line_bounds(), frame.lines);
    assert_eq!(backend.scrollback_text(LineRange::new(0, 2)), "L1\nL2");
    assert_eq!(backend.scrollback_text(LineRange::new(3, 4)), "L4");
}

#[test]
fn borrar_el_historial_no_vuelve_a_numerar_la_pantalla() {
    let mut backend = ready(20, 5);
    feed(&mut backend, &lines(8));
    feed(&mut backend, b"\x1b[3J");
    let frame = full(&mut backend);
    assert_eq!(frame.top_line, 3);
    assert_eq!(frame.lines, LineBounds { first: 3, last: 7 });
    assert_eq!(row_text(&frame, 0), "L4");
    assert_eq!(backend.scrollback_text(LineRange::new(3, 4)), "L4");
    // Y sigue contando desde ahí.
    feed(&mut backend, b"\r\nL9");
    let frame = full(&mut backend);
    assert_eq!(frame.top_line, 4);
    assert_eq!(frame.lines, LineBounds { first: 3, last: 8 });
}

#[test]
fn el_reinicio_completo_borra_el_historial_y_sigue_numerando() {
    let mut backend = ready(20, 5);
    feed(&mut backend, &lines(8));
    feed(&mut backend, b"\x1bc");
    let frame = full(&mut backend);
    // libghostty borra la pantalla y el historial (`terminal.h`, opción
    // `GHOSTTY_TERMINAL_OPT_RESET`): no queda historial, y los números no
    // bajan.
    assert_eq!(frame.history_lines(), 0);
    assert!(frame.top_line >= 3, "{:?}", frame.lines);
    assert_eq!(backend.line_bounds(), frame.lines);
}

#[test]
fn en_la_pantalla_alternativa_solo_estan_sus_filas() {
    let mut backend = ready(20, 5);
    feed(&mut backend, &lines(8));
    feed(
        &mut backend,
        b"\x1b[?1049h\x1b[HALT\r\n\r\n\r\n\r\n\r\n\r\nfin",
    );
    let frame = full(&mut backend);
    assert!(frame.modes.alt_screen);
    // Su numeración empieza en la fila de arriba de la principal al entrar,
    // y no se mueve aunque la alternativa se desplace.
    assert_eq!(frame.top_line, 3);
    assert_eq!(frame.lines, LineBounds { first: 3, last: 7 });
    assert_eq!(backend.scrollback_text(LineRange::new(7, 8)), "fin");
    assert_eq!(backend.scrollback_text(LineRange::new(0, 3)), "");

    feed(&mut backend, b"\x1b[?1049l");
    let frame = full(&mut backend);
    assert!(!frame.modes.alt_screen);
    assert_eq!(frame.top_line, 3);
    assert_eq!(frame.lines, LineBounds { first: 0, last: 7 });
    assert_eq!(backend.scrollback_text(LineRange::new(0, 1)), "L1");
}

#[test]
fn las_marcas_de_prompt_llevan_su_linea_aunque_lleguen_en_un_solo_trozo() {
    let mut backend = ready(20, 3);
    let mut bytes = lines(5);
    bytes.extend_from_slice(b"\r\n\x1b]133;A\x07$ \r\nmas\r\nmas\r\n\x1b]133;A\x07$ ");
    feed(&mut backend, &bytes);
    let prompts: Vec<u64> = backend
        .drain_events()
        .into_iter()
        .filter_map(|event| match event {
            tg_vt::TermEvent::Prompt { line, .. } => Some(line),
            _ => None,
        })
        .collect();
    assert_eq!(prompts, [5, 8]);
    assert_eq!(backend.scrollback_text(LineRange::new(5, 6)), "$");
    assert_eq!(backend.scrollback_text(LineRange::new(8, 9)), "$");
}

fn ready_with(cols: u16, rows: u16, options: tg_vt::TerminalOptions) -> Box<dyn TerminalBackend> {
    let grid = size(cols, rows);
    let mut backend = backend_with(grid, options, tg_testkit::CORPUS_INPUT).unwrap();
    backend.resize(grid, tg_testkit::CELL_PX).unwrap();
    backend
}

#[test]
fn muchas_lineas_en_un_solo_feed_se_cuentan_todas_aunque_se_poden() {
    // 5000 líneas de una vez. Con 250 columnas, las páginas de libghostty
    // guardan unas 180 filas (medido en P9): 5000 son muchas más de las que
    // guarda un historial corto.
    for (cols, text) in [
        (10, "x\r\n".repeat(5000)),
        (250, "x\r\n".repeat(5000)),
        (250, "\n".repeat(5000)),
    ] {
        for options in [
            tg_vt::TerminalOptions {
                scrollback_lines: 0,
                ..tg_testkit::CORPUS_OPTIONS
            },
            tg_vt::TerminalOptions {
                scrollback_lines: 10,
                scrollback_max_bytes: Some(1),
                ..tg_testkit::CORPUS_OPTIONS
            },
        ] {
            let mut backend = ready_with(cols, 3, options);
            feed(backend.as_mut(), text.as_bytes());
            let frame = full(backend.as_mut());
            assert_eq!(frame.top_line, 4998, "{cols} columnas, {options:?}");
            assert_eq!(frame.lines.last, 5000, "{cols} columnas, {options:?}");
        }
    }
}

/// Las opciones del corpus sin historial: la biblioteca guarda lo menos que
/// guarda nunca, y es donde antes se pierden las filas que se siguen.
const NO_HISTORY: TerminalOptions = TerminalOptions {
    scrollback_lines: 0,
    ..CORPUS_OPTIONS
};

fn no_history(grid: GridSize) -> tg_vt::Result<Box<dyn TerminalBackend>> {
    backend_with(grid, NO_HISTORY, CORPUS_INPUT)
}

/// Las líneas de historial que enseña el backend.
fn shown_history(backend: &mut dyn TerminalBackend) -> u64 {
    let frame = full(backend);
    frame.top_line - frame.lines.first
}

#[test]
fn con_menos_de_diez_mil_lineas_se_ensenan_todas_las_pedidas_a_cualquier_anchura() {
    // Antes, por debajo de 10.000 líneas la biblioteca guardaba solo 4 MiB:
    // unas 1700 filas de 250 columnas, aunque se pidieran 5000.
    let text = "x\r\n".repeat(12_000);
    for cols in [10, 80, 250] {
        for lines in [100, 5000] {
            for bytes in [None, Some(64 << 20)] {
                let options = TerminalOptions {
                    scrollback_lines: lines,
                    scrollback_max_bytes: bytes,
                    ..CORPUS_OPTIONS
                };
                let mut backend = ready_with(cols, 3, options);
                feed(backend.as_mut(), text.as_bytes());
                assert_eq!(
                    shown_history(backend.as_mut()),
                    lines as u64,
                    "{cols} columnas, {options:?}"
                );
            }
        }
    }
}

#[test]
fn pedir_una_linea_menos_de_diez_mil_no_ensena_menos_lineas() {
    // Antes, a 80 columnas, con 9999 se enseñaban 5516 y con 10.000, 9527.
    let text = "x\r\n".repeat(25_000);
    for cols in [10, 80, 250] {
        let shown = |lines: usize| {
            let options = TerminalOptions {
                scrollback_lines: lines,
                ..CORPUS_OPTIONS
            };
            let mut backend = ready_with(cols, 3, options);
            feed(backend.as_mut(), text.as_bytes());
            shown_history(backend.as_mut())
        };
        let below = shown(9_999);
        let floor = shown(10_000);
        assert!(
            below >= floor.min(9_999),
            "{cols} columnas: {below} y {floor}"
        );
    }
}

#[test]
fn un_limite_de_bytes_menor_de_cuatro_mib_cuenta_como_cuatro_y_cero_es_sin_historial() {
    // Lo que dice la documentación de `GhosttyBackend::new`. A 250 columnas,
    // 4 MiB son unas 1700 filas.
    let text = "x\r\n".repeat(6_000);
    let shown = |lines: usize, bytes: Option<usize>| {
        let options = TerminalOptions {
            scrollback_lines: lines,
            scrollback_max_bytes: bytes,
            ..CORPUS_OPTIONS
        };
        let mut backend = ready_with(250, 3, options);
        feed(backend.as_mut(), text.as_bytes());
        shown_history(backend.as_mut())
    };
    let floor = shown(5_000, Some(4 << 20));
    assert!((1_000..5_000).contains(&floor), "{floor}");
    for bytes in [1, 100_000, 1 << 20] {
        // Las líneas pedidas caben en 4 MiB: se enseñan todas.
        assert_eq!(shown(1_000, Some(bytes)), 1_000, "{bytes} bytes");
        assert_eq!(shown(5_000, Some(bytes)), floor, "{bytes} bytes");
    }
    assert_eq!(shown(1_000, Some(0)), 0);
}

/// Las líneas de historial que enseña `backend`, de `rows` filas, según
/// `line_bounds` (sin pedir un fotograma).
fn shown_by_bounds(backend: &dyn TerminalBackend, rows: u16) -> u64 {
    let bounds = backend.line_bounds();
    let top = bounds.last + 1 - u64::from(rows);
    top - bounds.first
}

/// Da a `backend`, de `rows` filas, `count` líneas más en trozos de 997, y
/// tras cada trozo comprueba que enseña exactamente las líneas pedidas, o
/// todas las que han subido al historial si aún no llegan. `written` lleva
/// las líneas escritas hasta ahora; cada una sube una fila.
fn feed_and_check(
    backend: &mut dyn TerminalBackend,
    rows: u16,
    requested: usize,
    line: &str,
    count: usize,
    written: &mut usize,
    context: &str,
) {
    let chunk = format!("{line}\r\n").repeat(997);
    let mut fed = 0;
    while fed < count {
        feed(backend, chunk.as_bytes());
        fed += 997;
        *written += 997;
        check_shown(backend, rows, requested, *written, context);
    }
}

/// Comprueba que `backend` enseña exactamente las líneas pedidas, o las que
/// han subido al historial si aún no llegan, tras `written` líneas de una
/// fila cada una desde la primera fila.
fn check_shown(
    backend: &dyn TerminalBackend,
    rows: u16,
    requested: usize,
    written: usize,
    context: &str,
) {
    // Tras `written` saltos de línea el cursor está en la fila `written`:
    // han subido al historial las que pasan de `rows`.
    let history = (written + 1).saturating_sub(usize::from(rows));
    let expected = history.min(requested) as u64;
    assert_eq!(
        shown_by_bounds(backend, rows),
        expected,
        "{context}: tras {written} líneas"
    );
}

#[test]
fn se_ensenan_exactamente_las_lineas_pedidas_a_cualquier_anchura_y_en_todo_momento() {
    // Lo que guarda libghostty oscila entre el límite que se le da y una
    // página menos (medido en P9: con 10.000 a 20 columnas, entre 7790 y
    // 10.000), y una página tiene más filas cuanto más estrecha es la
    // pantalla y con páginas de 16 KiB (macOS arm64). Lo que se enseña no
    // puede depender de eso: con las pedidas o más en la biblioteca, se
    // enseñan las pedidas, se mire cuando se mire.
    for (cols, rows) in [
        (1, 3),
        (3, 3),
        (10, 3),
        (20, 4),
        (80, 24),
        (250, 50),
        (1000, 3),
        (2000, 5),
    ] {
        for requested in [100, 9_999, 10_000, 20_000] {
            let options = TerminalOptions {
                scrollback_lines: requested,
                ..CORPUS_OPTIONS
            };
            let mut backend = ready_with(cols, rows, options);
            // Más de lo pedido y de varias páginas a esa anchura: una página
            // no llega a 50.000 filas divididas entre las columnas más una.
            let count = requested + 4 * 50_000 / (usize::from(cols) + 1) + 2_000;
            let mut written = 0;
            feed_and_check(
                backend.as_mut(),
                rows,
                requested,
                "x",
                count,
                &mut written,
                &format!("{cols}x{rows}, {requested} pedidas"),
            );
        }
    }
}

#[test]
fn al_estrecharse_y_ensancharse_se_siguen_ensenando_las_pedidas() {
    // Las filas de una página cambian con las columnas: a 10 columnas caben
    // más de veinte veces las de 250. Con líneas cortas, que no se parten, y
    // con líneas de 100 caracteres, que a 10 columnas ocupan diez filas.
    for line in ["x".to_owned(), "y".repeat(100)] {
        let (rows, requested) = (5, 10_000);
        let options = TerminalOptions {
            scrollback_lines: requested,
            ..CORPUS_OPTIONS
        };
        let mut backend = ready_with(250, rows, options);
        let context = format!("líneas de {} caracteres", line.len());
        let mut written = 0;
        feed_and_check(
            backend.as_mut(),
            rows,
            requested,
            &line,
            15_000,
            &mut written,
            &format!("{context}, a 250"),
        );
        backend.resize(size(10, rows), tg_testkit::CELL_PX).unwrap();
        // Al estrecharse, las de 100 caracteres ocupan diez filas cada una:
        // hay de sobra para enseñar las pedidas.
        assert_eq!(
            shown_by_bounds(backend.as_ref(), rows),
            requested as u64,
            "{context}: justo tras estrecharse a 10"
        );
        // Las líneas se siguen contando desde el principio: ya hay más de las
        // pedidas, así que se tienen que enseñar todas en todo momento.
        feed_and_check(
            backend.as_mut(),
            rows,
            requested,
            "x",
            30_000,
            &mut written,
            &format!("{context}, a 10"),
        );
        backend
            .resize(size(250, rows), tg_testkit::CELL_PX)
            .unwrap();
        assert_eq!(
            shown_by_bounds(backend.as_ref(), rows),
            requested as u64,
            "{context}: justo tras ensancharse a 250"
        );
        feed_and_check(
            backend.as_mut(),
            rows,
            requested,
            "x",
            15_000,
            &mut written,
            &format!("{context}, otra vez a 250"),
        );
    }
}

/// Un backend de `cols` por `rows` con `requested` líneas de historial y
/// `RESIZE_PULL_SCROLLBACK` a `pull`.
fn ready_pulling(cols: u16, rows: u16, requested: usize, pull: bool) -> Box<dyn TerminalBackend> {
    let options = TerminalOptions {
        scrollback_lines: requested,
        resize_pulls_scrollback: pull,
        ..CORPUS_OPTIONS
    };
    ready_with(cols, rows, options)
}

#[test]
fn al_crecer_trayendo_historial_no_vuelve_ninguna_linea_que_ya_no_se_ensenaba() {
    // Con `resize_pulls_scrollback`, el valor de Linux y macOS, crecer en
    // filas con el cursor abajo pasa filas del historial a la pantalla. En su
    // sitio no entran las que la biblioteca guarda de más, que son más o
    // menos según el tamaño de página: la primera línea que se enseña no
    // baja (`LineBounds`: por debajo de ella, una línea se ha perdido), y el
    // historial se vuelve a llenar con lo que se escribe. Antes se enseñaban
    // las pedidas, salvo justo después de una poda: 9984 de 10.000 al pasar
    // de 24 a 60 filas con 250 columnas (medido en Windows x64).
    let requested = 10_000;
    for (cols, low, high) in [(250, 24, 60), (200, 24, 60), (80, 24, 100)] {
        let mut backend = ready_pulling(cols, low, requested, true);
        // El número de la última línea, que es la del cursor, y el de la
        // primera que se tiene que enseñar.
        let (mut last, mut first) = (0, 0);
        let mut write = |backend: &mut dyn TerminalBackend, rows: u16, count: usize| {
            feed(backend, "x\r\n".repeat(count).as_bytes());
            last += count as u64;
            first = first.max((last + 1 - u64::from(rows)).saturating_sub(requested as u64));
            let expected = LineBounds { first, last };
            assert_eq!(backend.line_bounds(), expected, "{cols}x{rows}");
            expected
        };
        write(backend.as_mut(), low, 12_000);
        // 53 líneas por vuelta, para crecer en muchos puntos distintos de una
        // página: con 185 filas de 250 columnas, en todos.
        for _ in 0..200 {
            let before = write(backend.as_mut(), low, 47);
            backend
                .resize(size(cols, high), tg_testkit::CELL_PX)
                .unwrap();
            // Las filas que suben a la pantalla salen de las que se
            // enseñaban, y los números no cambian.
            assert_eq!(backend.line_bounds(), before, "{cols}x{high}, tras crecer");
            write(backend.as_mut(), high, 6);
            backend
                .resize(size(cols, low), tg_testkit::CELL_PX)
                .unwrap();
        }
    }
}

#[test]
fn al_crecer_mas_de_lo_que_se_ensena_la_primera_es_la_de_arriba() {
    // Con 3 líneas pedidas y 15 filas más, suben a la pantalla también líneas
    // que ya no se enseñaban, porque la biblioteca las guarda: se ven, así
    // que cuentan. Es el único caso en el que la primera baja.
    let mut backend = ready_pulling(20, 5, 3, true);
    feed(backend.as_mut(), &lines(100));
    let bounds = LineBounds {
        first: 92,
        last: 99,
    };
    assert_eq!(backend.line_bounds(), bounds);
    backend.resize(size(20, 20), tg_testkit::CELL_PX).unwrap();
    let frame = full(backend.as_mut());
    assert_eq!(frame.top_line, 80);
    assert_eq!(
        frame.lines,
        LineBounds {
            first: 80,
            last: 99
        }
    );
    assert_eq!(row_text(&frame, 0), "L81");
    // Y lo que se escribe después vuelve a llenar el historial.
    feed(backend.as_mut(), b"\r\nL101\r\nL102");
    let frame = full(backend.as_mut());
    assert_eq!((frame.top_line, frame.lines.first), (82, 80));
    feed(backend.as_mut(), b"\r\nL103\r\nL104");
    let frame = full(backend.as_mut());
    assert_eq!((frame.top_line, frame.lines.first), (84, 81));
}

#[test]
fn al_juntarse_filas_partidas_se_ensenan_las_mismas_lineas_que_antes() {
    // Al ensanchar, las filas de una línea partida se juntan y quedan menos
    // de las pedidas. Las que la biblioteca guardaba de más, sin enseñar, no
    // pasan a enseñarse: cuántas son depende del tamaño de página. Se
    // compara con un historial que no se poda. Antes, con 3000 líneas de 100
    // caracteres, se enseñaban 1311 y no 1000 (medido en Windows x64).
    //
    // Y da lo mismo cambiar de tamaño con la pantalla alternativa puesta, que
    // rehace las filas de la principal sin que se vean hasta volver a ella.
    let rows = 5;
    for (pull, alternate) in [(false, false), (true, false), (false, true), (true, true)] {
        let (enter, leave): (&[u8], &[u8]) = if alternate {
            (b"\x1b[?1049h", b"\x1b[?1049l")
        } else {
            (b"", b"")
        };
        for count in [3000, 3200, 3400, 3600, 4000] {
            let context = format!("{count} líneas, pull {pull}, alternativa {alternate}");
            let text: String = (0..count)
                .map(|n| format!("{n:05}{}\r\n", "y".repeat(95)))
                .collect();
            let mut backend = ready_pulling(10, rows, 10_000, pull);
            let mut whole = ready_pulling(10, rows, 1_000_000, pull);
            for backend in [&mut backend, &mut whole] {
                feed(backend.as_mut(), text.as_bytes());
            }
            assert_eq!(shown_by_bounds(backend.as_ref(), rows), 10_000, "{context}");
            // Cada línea ocupa diez filas: la primera que se enseña es una
            // fila de la línea `oldest`.
            let oldest = backend.line_bounds().first / 10;
            for backend in [&mut backend, &mut whole] {
                feed(backend.as_mut(), enter);
                backend
                    .resize(size(250, rows), tg_testkit::CELL_PX)
                    .unwrap();
                feed(backend.as_mut(), leave);
            }
            let (bounds, reference) = (backend.line_bounds(), whole.line_bounds());
            assert_eq!(bounds.last, reference.last, "{context}");
            let shown = backend.scrollback_text(bounds.range());
            assert!(
                shown.starts_with(&format!("{oldest:05}y")),
                "{context}: empieza en {:?} y no en la línea {oldest}",
                shown.get(..5)
            );
            assert_eq!(shown, whole.scrollback_text(bounds.range()), "{context}");
            // A 120 columnas las filas se rehacen otra vez, pero ninguna
            // línea se parte: se enseñan las mismas.
            backend
                .resize(size(120, rows), tg_testkit::CELL_PX)
                .unwrap();
            assert_eq!(
                backend.scrollback_text(backend.line_bounds().range()),
                shown,
                "{context}, a 120"
            );
            // A 5, cada línea ocupa veinte filas y vuelve a haber de sobra:
            // la biblioteca poda y se lleva la que era la primera, y se
            // enseñan las pedidas.
            backend.resize(size(5, rows), tg_testkit::CELL_PX).unwrap();
            assert_eq!(
                shown_by_bounds(backend.as_ref(), rows),
                10_000,
                "{context}, a 5"
            );
        }
    }
}

/// `bytes` en trozos de 64 bytes, de una vez y trozo a trozo.
fn same_in_pieces(cols: u16, rows: u16, bytes: &[u8]) {
    let chunks: Vec<&[u8]> = bytes.chunks(64).collect();
    snapshot_reflects_script(no_history, size(cols, rows), &chunks)
        .unwrap_or_else(|violation| panic!("{cols}x{rows}: {violation}"));
}

#[test]
fn tormentas_de_ind_y_de_nel_se_cuentan_todas() {
    // `ESC D` y `ESC E` bajan una fila con dos bytes: un trozo de 4096 bytes
    // llevaba 2048, más de las que caben en el historial a 250 columnas.
    for control in [b"\x1bD", b"\x1bE"] {
        let bytes = control.repeat(5000);
        let mut backend = ready_with(250, 3, NO_HISTORY);
        feed(backend.as_mut(), &bytes);
        let frame = full(backend.as_mut());
        assert_eq!(
            (frame.top_line, frame.lines.last),
            (4998, 5000),
            "{control:?}"
        );
        same_in_pieces(250, 3, &bytes);
    }
}

#[test]
fn tormentas_de_ind_y_de_nel_de_ocho_bits_se_cuentan_todas() {
    // En medio de una secuencia, 0x84 y 0x85 la acaban y además se ejecutan:
    // son IND y NEL, y bajan una fila. A 2000 columnas y sin historial, un
    // trozo de 4096 bytes llevaba más filas de las que caben: tras 3000
    // `ESC 0x84`, la última línea era la 429 (medido en P10). Y 0x7F o un byte
    // de 0xA0 en adelante no sacan de la secuencia, así que `ESC 0xC3 D`
    // también es un IND.
    for unit in [
        &b"\x1b\x84"[..],
        b"\x1b\x85",
        b"x\x1b\x85",
        b"\x1b[\x84",
        b"\x1b[1;2\x85",
        b"\x1b[\xc3\x84",
        b"\x1b_x\x84",
        b"\x1bP1\x85",
        b"\x1b\xc3D",
        b"\x1b\x7fE",
    ] {
        let mut backend = ready_with(2000, 3, NO_HISTORY);
        feed(backend.as_mut(), &unit.repeat(3000));
        assert_eq!(
            backend.line_bounds(),
            LineBounds {
                first: 2998,
                last: 3000
            },
            "{}",
            unit.escape_ascii()
        );
    }
    same_in_pieces(2000, 3, &b"x\x1b\x85".repeat(1000));
}

#[test]
fn saltos_de_linea_a_2000_y_4000_columnas_se_cuentan_todos() {
    // A 2000 columnas caben unas 200 filas en el historial mínimo: menos que
    // los 256 saltos de línea que dejaba pasar un trozo antes de contar las
    // filas según la anchura (revisión de P9).
    let bytes = b"x\n".repeat(3000);
    for cols in [2000, 4000] {
        same_in_pieces(cols, 3, &bytes);
    }
}

#[test]
fn desplazamientos_repetidos_de_toda_la_pantalla_se_cuentan_todos() {
    // `CSI 50 S` en una pantalla de 50 filas sube 50 filas al historial con
    // cinco bytes: un trozo llevaba más de 800.
    let bytes = b"\x1b[50S".repeat(300);
    let mut backend = ready_with(250, 50, NO_HISTORY);
    feed(backend.as_mut(), &bytes);
    assert_eq!(full(backend.as_mut()).top_line, 15_000);
    same_in_pieces(250, 50, &bytes);
    // Más de las filas de la pantalla no sube más: libghostty desplaza como
    // mucho una pantalla (medido en P9).
    let mut backend = ready_with(20, 3, CORPUS_OPTIONS);
    feed(backend.as_mut(), b"a\r\nb\r\nc\x1b[10000S");
    assert_eq!(full(backend.as_mut()).top_line, 3);
}

#[test]
fn lineas_y_borrado_del_historial_en_el_mismo_feed() {
    let mut backend = ready(20, 5);
    let mut bytes = lines(8);
    bytes.extend_from_slice(b"\x1b[3J");
    feed(&mut backend, &bytes);
    let frame = full(&mut backend);
    assert_eq!(frame.top_line, 3);
    assert_eq!(frame.lines, LineBounds { first: 3, last: 7 });
}

#[test]
fn un_salto_de_linea_dentro_del_reinicio_cuenta_igual_de_una_vez_que_por_trozos() {
    // `ESC`, un salto de línea que se ejecuta dentro de la secuencia, y la
    // `c` del reinicio completo.
    let chunks: [&[u8]; 2] = [b"1\r\n2\r\n3\r\n4\r\n5\x1b\n", b"c"];
    snapshot_reflects_script(corpus_backend, size(20, 5), &chunks).unwrap();
}
