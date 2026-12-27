//! Lo que sube muchas filas al historial con pocos bytes, todo en un mismo
//! `feed`: la numeración las cuenta todas (nota 0004, «Decisiones
//! (2026-12-22), paquete P9, arreglo de la numeración y del texto»).
//!
//! La verdad la da otro backend con un historial que nunca se poda, al que lo
//! mismo le llega secuencia a secuencia: a ese no se le pierde ninguna de las
//! filas que sigue.

use tg_testkit::{CELL_PX, CORPUS_INPUT, CORPUS_OPTIONS, Rng};
use tg_vt::{Frame, LineBounds, LineRange, TerminalBackend, TerminalOptions};

use crate::support::{backend_with, feed, full, size};

/// Pone una imagen de kitty tan alta como la pantalla, que la baja entera.
const TALL_IMAGE: &str = "\x1b_Ga=T,f=24,s=1,v=1,c=1,r=9999;AAAA\x1b\\";

/// Las opciones del corpus con `lines` líneas de historial y las imágenes de
/// kitty encendidas.
fn options(lines: usize) -> TerminalOptions {
    TerminalOptions {
        scrollback_lines: lines,
        kitty_image_storage_limit: 1 << 20,
        ..CORPUS_OPTIONS
    }
}

fn ready(cols: u16, rows: u16, options: TerminalOptions) -> Box<dyn TerminalBackend> {
    let grid = size(cols, rows);
    let mut backend = backend_with(grid, options, CORPUS_INPUT).unwrap();
    backend.resize(grid, CELL_PX).unwrap();
    backend
}

/// Comprueba que los dos backends tienen lo mismo: la última línea, el
/// fotograma y el texto de las 100 últimas líneas que enseña `backend`, que
/// puede enseñar menos historial.
fn same(backend: &mut dyn TerminalBackend, truth: &mut dyn TerminalBackend) -> Result<(), String> {
    let LineBounds { first, last } = backend.line_bounds();
    let expected = truth.line_bounds().last;
    if last != expected {
        return Err(format!("la última línea es {last} y no {expected}"));
    }
    let range = LineRange::new(last.saturating_sub(100).max(first), last + 1);
    if backend.scrollback_text(range) != truth.scrollback_text(range) {
        return Err("otro texto".to_owned());
    }
    let expected = full(truth);
    let frame = Frame {
        lines: expected.lines,
        ..full(backend)
    };
    if frame != expected {
        return Err("otro fotograma".to_owned());
    }
    Ok(())
}

/// Comprueba que `steps`, de una vez, deja lo mismo que paso a paso en un
/// historial que no se poda.
fn check(cols: u16, rows: u16, options: TerminalOptions, steps: &[Vec<u8>]) -> Result<(), String> {
    let mut whole = ready(cols, rows, options);
    feed(whole.as_mut(), &steps.concat());
    let unlimited = TerminalOptions {
        scrollback_lines: usize::MAX,
        scrollback_max_bytes: None,
        ..options
    };
    let mut truth = ready(cols, rows, unlimited);
    for step in steps {
        feed(truth.as_mut(), step);
    }
    same(whole.as_mut(), truth.as_mut())
}

/// `setup` y después `unit` `count` veces.
fn storm(setup: &str, unit: &str, count: usize) -> Vec<Vec<u8>> {
    let mut steps = vec![setup.as_bytes().to_vec()];
    steps.extend(std::iter::repeat_n(unit.as_bytes().to_vec(), count));
    steps
}

/// Lo que sube una pantalla entera de una vez, con lo que hay que mandar
/// antes.
const SCREENS: [(&str, &str); 8] = [
    ("", "\x1b[999Hx\x1b[22J"),
    ("", "\x1b[999Hx\x1b[?22J"),
    ("", "\x1b[999Hx\x1b[22;J"),
    ("", "\x1b[9999S"),
    // Con un prompt marcado en la pantalla, `CSI 2 J` también la sube.
    ("\x1b]133;A\x07", "\x1b[999H\nx\x1b[2J"),
    ("\x1b]133;A\x07", "\x1b[999H\nx\x1b[?2J"),
    ("\x1b]133;A\x07", "\x1b[999H\nx\x1b[2;J"),
    ("\x1b[999H", TALL_IMAGE),
];

/// Lo que baja una fila con unos pocos bytes a cualquier anchura, porque
/// lleva el cursor a la última columna.
const JUMPS: [(&str, &str); 8] = [
    ("\x1b[999H", "\x1b[9999Gab"),
    ("\x1b[999H", "\x1b[9999G漢"),
    // Sin paradas, un tabulador va a la última columna.
    ("\x1b[999H\x1b[3g", "\tab"),
    ("\x1b[999H", "\x1b[999Iab"),
    // `ESC 8` y `CSI u` devuelven también el salto de fila pendiente.
    ("\x1b[999;9999Ha\x1b7", "\x1b8a"),
    ("\x1b[999;9999Ha\x1b[s", "\x1b[ua"),
    ("\x1b[999H", "\x1b[9999Ga\x1b[b"),
    // Con el modo 1045, un retroceso en la primera columna sube al final de la
    // fila anterior y, desde la de arriba de la región, al de la de abajo.
    ("\x1b[?1045h\x1b[1;2r\x1b[2H", "\r\x08\r\x08ab"),
];

#[test]
fn muchas_repeticiones_seguidas_se_cuentan_todas() {
    // Quince `CSI 60000 b` a 80 columnas son 900.001 letras: 11.250 filas y
    // una letra más (nota 0007, tercer cambio, punto 8).
    let mut backend = ready(80, 24, options(10_000));
    feed(
        backend.as_mut(),
        format!("x{}", "\x1b[60000b".repeat(15)).as_bytes(),
    );
    assert_eq!(backend.line_bounds().last, 11_250);

    for (cols, rows, count) in [(20, 5, 5), (80, 24, 15), (250, 50, 43), (2000, 50, 20)] {
        for lines in [0, 10_000] {
            for (setup, unit) in [("x", "\x1b[60000b"), ("漢", "\x1b[60000b")] {
                check(cols, rows, options(lines), &storm(setup, unit, count))
                    .unwrap_or_else(|error| panic!("{cols}x{rows}, {lines}, {setup}: {error}"));
            }
        }
    }
    // Muchas cortas: cada una sube una fila.
    for lines in [0, 10_000] {
        check(2000, 50, options(lines), &storm("x", "\x1b[2000b", 600)).unwrap();
        check(80, 24, options(lines), &storm("x", "\x1b[80b", 12_000)).unwrap();
    }
}

#[test]
fn las_repeticiones_y_los_saltos_de_un_mismo_trozo_se_cuentan_juntos() {
    // Cada `feed` baja 474 filas repitiendo, las que caben en medio trozo a 80
    // columnas, y 1000 con saltos de línea. Contadas por separado, un trozo
    // subía 1421, más de las que quedan tras una poda.
    let mut backend = ready(80, 1, options(0));
    let bytes = format!("\r漢\x1b[18960b\r{}", "\n".repeat(1000));
    for round in 1..=50 {
        feed(backend.as_mut(), bytes.as_bytes());
        assert_eq!(backend.line_bounds().last, 1474 * round);
    }
}

#[test]
fn una_sola_repeticion_a_pocas_columnas_se_cuenta_entera() {
    // 65.535 es lo más que repite libghostty, y a una columna son otras
    // tantas filas: más de las que guarda con 10.000 líneas de historial.
    for (cols, text, last) in [
        (1, "x", 65_535),
        (2, "x", 32_767),
        (10, "x", 6_553),
        (10, "漢", 13_107),
    ] {
        for lines in [0, 1, 10_000] {
            for count in ["65535", "65536", "99999999"] {
                let mut backend = ready(cols, 3, options(lines));
                feed(backend.as_mut(), format!("{text}\x1b[{count}b").as_bytes());
                assert_eq!(
                    backend.line_bounds().last,
                    last,
                    "{cols} columnas, {lines} líneas, {text}, {count}"
                );
            }
        }
    }
}

#[test]
fn una_repeticion_partida_da_lo_mismo_que_las_letras() {
    // Las que no caben en un trozo se le dan a la biblioteca en varias.
    // Repetir es escribir otra vez el último carácter, así que tiene que
    // quedar lo mismo que con las letras escritas, también para lo que venga
    // detrás: el salto de fila pendiente y cuál fue el último carácter.
    let count = 12_345;
    for (cols, rows) in [(1, 3), (2, 3), (5, 4), (10, 4)] {
        for mode in [
            "",
            "\x1b[?7l",
            "\x1b[4h",
            "\x1b[?69h\x1b[2;4s",
            "\x1b[1;2r\x1b[2H",
            "\x1b[2;3r\x1b[3H",
            "\x1b[?2027l",
            "\x1b[1;31m\x1b(0",
        ] {
            // Lo que se escribe y lo que se repite: el último carácter, sin
            // el acento que lo acompañe; de una bandera, su primera mitad.
            for (text, last) in [("ax", "x"), ("漢", "漢"), ("e\u{301}", "e"), ("🇪🇸", "🇪")]
            {
                // Sin agrupar grafemas, cada mitad de una bandera es un carácter.
                let last = if mode == "\x1b[?2027l" && text == "🇪🇸" {
                    "🇸"
                } else {
                    last
                };
                let start = format!("{mode}{text}");
                let repeated = format!("{start}\x1b[{count}b\x1b[3by");
                let typed = format!("{start}{}y", last.repeat(count + 3));
                let [mut repeated, mut typed] = [repeated, typed].map(|bytes| {
                    let mut backend = ready(cols, rows, options(10_000));
                    feed(backend.as_mut(), bytes.as_bytes());
                    backend
                });
                same(repeated.as_mut(), typed.as_mut())
                    .unwrap_or_else(|error| panic!("{cols}x{rows}, {start:?}: {error}"));
            }
        }
    }
}

#[test]
fn lo_que_sube_una_pantalla_entera_se_cuenta_entero() {
    // La última es más alta que todo lo que guarda la biblioteca sin historial.
    for (cols, rows, count) in [(80, 24, 400), (250, 50, 60), (2000, 50, 8), (2000, 200, 4)] {
        for lines in [0, 10_000] {
            for (setup, unit) in SCREENS {
                check(cols, rows, options(lines), &storm(setup, unit, count))
                    .unwrap_or_else(|error| panic!("{cols}x{rows}, {lines}, {unit:?}: {error}"));
            }
        }
    }
}

#[test]
fn lo_que_vuelve_al_borde_y_baja_una_fila_se_cuenta_todo() {
    for (cols, rows, count) in [(500, 1, 1600), (500, 5, 1600), (2000, 50, 400)] {
        for (setup, unit) in JUMPS {
            check(cols, rows, options(0), &storm(setup, unit, count))
                .unwrap_or_else(|error| panic!("{cols}x{rows}, {unit:?}: {error}"));
        }
    }
}

#[test]
fn el_texto_a_una_columna_se_cuenta_entero() {
    // Un trozo de texto a una columna baja hasta 4096 filas.
    for (cols, text) in [(1, "x"), (3, "漢")] {
        for lines in [0, 1, 100, 3000] {
            let mut backend = ready(cols, 3, options(lines));
            feed(backend.as_mut(), text.repeat(60_000).as_bytes());
            assert_eq!(backend.line_bounds().last, 59_999, "{cols}, {lines}");
        }
    }
}

#[test]
fn con_un_color_en_cada_celda_se_cuentan_igual() {
    // Con un estilo distinto en cada celda, una página del historial ocupa
    // varias veces más: en los 4 MiB que guardaba la biblioteca sin historial
    // no cabían ni dos (medido).
    for (cols, rows, count) in [(250, 50, 200), (2000, 24, 60)] {
        let mut fill = String::new();
        for color in 0..115_000u32 {
            let [_, r, g, b] = (color * 7).to_be_bytes();
            fill += &format!("\x1b[38;2;{r};{g};{b}mx");
        }
        fill += "\x1b[m\x1b[999H\x1b[3g";
        for unit in ["\n", "\tab", "\x1b[999S", "\x1b[60000b"] {
            check(cols, rows, options(0), &storm(&fill, unit, count))
                .unwrap_or_else(|error| panic!("{cols}x{rows}, {unit:?}: {error}"));
        }
    }
}

#[test]
fn borrar_el_historial_con_sus_otras_formas_no_vuelve_a_numerar() {
    // `CSI ? 3 J` y `CSI 3 ; J` borran el historial igual que `CSI 3 J`.
    for clear in ["\x1b[3J", "\x1b[?3J", "\x1b[3;J", "\x1b[?3;J", "\x1b[03J"] {
        let mut backend = ready(20, 3, options(100));
        feed(
            backend.as_mut(),
            format!("1\r\n2\r\n3\r\n4\r\n5{clear}").as_bytes(),
        );
        let bounds = backend.line_bounds();
        assert_eq!(bounds, LineBounds { first: 2, last: 4 }, "{clear:?}");
        assert_eq!(backend.scrollback_text(bounds.range()), "3\n4\n5");
    }
}

/// Un elemento de `items`.
fn pick<'a, T>(rng: &mut Rng, items: &'a [T]) -> &'a T {
    &items[usize::try_from(rng.below(items.len() as u64)).unwrap()]
}

/// Lo que puede salir en un guion al azar, además de las tormentas de arriba.
const PIECES: [&str; 76] = [
    "\n",
    "\r\n",
    "\x0b",
    "\x0c",
    "\x1bD",
    "\x1bE",
    "\x1bM",
    "x\r\n",
    "\r",
    "\x08",
    "\t",
    "a",
    "texto ",
    "漢字",
    "e\u{301}",
    "👩\u{200d}🚀",
    "🇪🇸",
    "\x1b[b",
    "\x1b[79b",
    "\x1b[5000b",
    "\x1b[7;b",
    "\x1b[7;1b",
    "\x1b[2J",
    "\x1b[J",
    "\x1b[1J",
    "\x1b[3J",
    "\x1b[?3J",
    "\x1bc",
    "\x1b]133;A\x07",
    "\x1b]133;B\x07",
    "\x1b]133;C\x07",
    "\x1b]133;D\x07",
    "\x1b]133;L\x07",
    "\x1b[S",
    "\x1b[T",
    "\x1b[999T",
    "\x1b[L",
    "\x1b[999L",
    "\x1b[M",
    "\x1b[999M",
    "\x1b[99@",
    "\x1b[99P",
    "\x1b[K",
    "\x1b[999E",
    "\x1b[999B",
    "\x1b[999A",
    "\x1b[9999C",
    "\x1b[H",
    "\x1b[999H",
    "\x1b[2;3r",
    "\x1b[1;2r",
    "\x1b[1;20r",
    "\x1b[r",
    "\x1b[?69h",
    "\x1b[2;8s",
    "\x1b[?69l",
    "\x1b[?7l",
    "\x1b[?7h",
    "\x1b[?1045h",
    "\x1b[?1045l",
    "\x1b[4h",
    "\x1b[4l",
    "\x1b[?6h",
    "\x1b[?6l",
    "\x1b[?1049h",
    "\x1b[?1049l",
    "\x1b[?47h",
    "\x1b[?47l",
    "\x1b7",
    "\x1b8",
    "\x1b#8",
    "\x1b[3g",
    "\x1b[2 @",
    "\x1b[!p",
    "\x18",
    "\x1b[",
];

/// Un guion al azar: unos pocos bloques, cada uno repetido varias veces.
fn random_steps(rng: &mut Rng, cols: u16, rows: u16) -> Vec<Vec<u8>> {
    let mut steps = Vec::new();
    for _ in 0..2 + rng.below(4) {
        let mut rows_up = 0;
        let mut block = Vec::new();
        for _ in 0..1 + rng.below(4) {
            let piece = match rng.below(6) {
                0 => {
                    let count = rng.below(66_000);
                    rows_up += 2 * count / u64::from(cols);
                    format!("\x1b[{count}b")
                }
                1 | 2 => {
                    rows_up += 2 * u64::from(rows);
                    pick(rng, &SCREENS).1.to_owned()
                }
                3 => pick(rng, &JUMPS).1.to_owned(),
                _ => (*pick(rng, &PIECES)).to_owned(),
            };
            rows_up += 1 + 10_000 * u64::from(piece == "\x1b[5000b") / u64::from(cols);
            block.push(piece.into_bytes());
        }
        // Sin pasarse de filas ni de celdas: la verdad las guarda todas.
        let most = (3_000_000 / u64::from(cols)).min(20_000) / rows_up;
        for _ in 0..1 + rng.below(most.clamp(1, 800)) {
            steps.extend_from_slice(&block);
        }
    }
    steps
}

#[test]
fn al_azar_da_lo_mismo_de_una_vez_que_de_uno_en_uno() {
    for seed in 0..150 {
        let mut rng = Rng::new(seed);
        let cols = *pick(&mut rng, &[1, 2, 3, 10, 80, 250, 500, 2000]);
        let rows = *pick(&mut rng, &[1, 3, 24, 50]);
        let lines = *pick(&mut rng, &[0, 0, 0, 1, 10_000]);
        let steps = random_steps(&mut rng, cols, rows);
        check(cols, rows, options(lines), &steps).unwrap_or_else(|error| {
            panic!("semilla {seed}, {cols}x{rows}, {lines} líneas: {error}")
        });
    }
}
