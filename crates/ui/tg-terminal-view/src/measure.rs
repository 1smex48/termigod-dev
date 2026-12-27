//! Cuánto se tarda en preparar y pintar un fotograma, con las letras de la máquina.
//!
//! No va con los demás tests, porque lo que mide depende de lo que esté haciendo la
//! máquina. Se lanza a mano, y el resultado se escribe en la nota 0012:
//!
//! ```text
//! cargo test --release -p tg-terminal-view -- --ignored --nocapture mide
//! ```
//!
//! Cuenta desde que llega el fotograma hasta que GPUI tiene la escena entera, con las
//! letras que hagan falta ya dibujadas. No cuenta lo que tarda la tarjeta gráfica ni la
//! espera a la pantalla: aquí no hay ventana.

use std::time::{Duration, Instant};

use gpui::{TestAppContext, px, size};
use tg_settings::Settings;
use tg_vt::{Cell, CellAttrs, CellWidth, Color, Frame, GridSize, Underline};

use crate::testing::{Bench, partial};

const FRAMES: usize = 300;

/// Una pantalla llena. Las de una vuelta y la siguiente no tienen ninguna fila igual.
type Fill = fn(turn: usize, x: usize, y: usize) -> Cell;

/// Lo que se ve al compilar o al mirar código: palabras de varios colores y huecos.
fn code(turn: usize, x: usize, y: usize) -> Cell {
    const LINE: &[u8] =
        b"    let value = self.frame.rows.get(index).map(|row| row.cells.len()); // ";
    let at = x + 3 * y + turn;
    let word = (at / 7 + y) % 6;
    Cell {
        fg: match word {
            0 | 1 => Color::Default,
            word => Color::Indexed(word as u8),
        },
        attrs: if word == 5 {
            CellAttrs::BOLD
        } else {
            CellAttrs::NONE
        },
        ..Cell::narrow(char::from(LINE[at % LINE.len()]))
    }
}

/// Cada celda con su color, su fondo y una línea. Son 256 parejas de colores, y desde la
/// primera pantalla ya se han visto todas.
fn mosaic(turn: usize, x: usize, y: usize) -> Cell {
    let at = x * 7 + y * 31 + turn * 13;
    let byte = |shift: usize| (at * shift % 256) as u8;
    Cell {
        fg: Color::Rgb(byte(3), byte(5), byte(11)),
        bg: Color::Rgb(byte(13), byte(17), byte(19)),
        underline: Underline::Single,
        ..Cell::narrow(char::from(b'!' + (at % 94) as u8))
    }
}

/// Lo peor: como el mosaico, pero ninguna pareja de colores se repite en las cuatro
/// pantallas, ninguna llega al contraste mínimo y no caben en la memoria de `CellText`. Hay
/// que buscarle el color a cada celda, en cada fotograma.
fn gradient(turn: usize, x: usize, y: usize) -> Cell {
    let at = x + 250 * (y + 50 * turn);
    let [r, g, b] = [at % 256, at / 256, 128].map(|value| value as u8);
    Cell {
        fg: Color::Rgb(r, g, b + 40),
        bg: Color::Rgb(r, g, b),
        ..mosaic(turn, x, y)
    }
}

/// Texto que no es ASCII, y al que el sistema tiene que dar forma en cada fila.
fn chinese(turn: usize, x: usize, y: usize) -> Cell {
    if x % 2 == 1 {
        return Cell {
            width: CellWidth::SpacerTail,
            ..Cell::BLANK
        };
    }
    let at = (x / 2 * 7 + y * 31 + turn * 13) % 500;
    Cell {
        width: CellWidth::Wide,
        ..Cell::narrow(char::from_u32(0x4E00 + at as u32).unwrap())
    }
}

fn frame(size: GridSize, fill: Fill, turn: usize) -> Frame {
    let mut frame = Frame::blank(size);
    for (y, row) in frame.rows.iter_mut().enumerate() {
        for (x, cell) in row.cells.iter_mut().enumerate() {
            *cell = fill(turn, x, y);
        }
    }
    frame
}

#[gpui::test]
#[ignore = "mide: se lanza a mano, con --release y la máquina quieta"]
fn mide_un_fotograma(cx: &mut TestAppContext) {
    println!("pantalla    contenido  qué cambia      p50     p99     máx    primero  (ms)");
    for (cols, rows) in [(80, 24), (250, 50)] {
        for (name, fill) in [
            ("código", code as Fill),
            ("mosaico", mosaic),
            ("degradado", gradient),
            ("chino", chinese),
        ] {
            let grid = GridSize::new(cols, rows).unwrap();
            let screens: Vec<_> = (0..4).map(|turn| frame(grid, fill, turn)).collect();
            // Con `true`, en Windows, GPUI da uno vacío, que no mide ni dibuja nada. Este
            // no abre ninguna ventana a la vista.
            let text = gpui_platform::current_platform(false).text_system();
            let fonts = text.all_font_names().len();
            assert!(fonts > 1, "no hay letras de verdad");
            let room = size(px(4000.), px(3000.));
            let mut bench =
                Bench::open_with(cx, text, Frame::blank(grid), &Settings::default(), room);
            bench.settle(1.);

            let mut measure = |what: &str, next: &dyn Fn(usize) -> Frame| {
                let mut times: Vec<Duration> = (0..FRAMES)
                    .map(|turn| {
                        let next = next(turn);
                        let start = Instant::now();
                        bench
                            .view
                            .update(&mut bench.cx, |view, cx| view.set_screen(next, cx))
                            .unwrap();
                        start.elapsed()
                    })
                    .collect();
                let first = times[0];
                times.sort();
                let ms = |time: Duration| time.as_secs_f64() * 1000.;
                println!(
                    "{:<11} {name:<10} {what:<12} {:>6.2}  {:>6.2}  {:>6.2}  {:>6.2}",
                    format!("{cols}x{rows}"),
                    ms(times[FRAMES / 2]),
                    ms(times[FRAMES * 99 / 100]),
                    ms(times[FRAMES - 1]),
                    ms(first),
                );
            };
            measure("todo", &|turn| screens[turn % 4].clone());
            let base = &screens[(FRAMES - 1) % 4];
            measure("una fila", &|turn| {
                let row = screens[turn % 4].rows[1].cells.clone();
                partial(base, &[(1, row)])
            });
            measure("el cursor", &|turn| {
                let mut frame = partial(base, &[]);
                frame.cursor.x = (turn % 2) as u16;
                frame
            });
        }
    }
}
