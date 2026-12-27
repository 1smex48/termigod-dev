//! Los fotogramas de verdad, los que da el núcleo de terminal con el corpus de
//! `tg-testkit`, pasan por la vista uno detrás de otro.

// Los sistemas en los que `tg-vt-ghostty` no está vacío.
#![cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64"),
))]

use gpui::TestAppContext;
use tg_testkit::{CORPUS_INPUT, CORPUS_OPTIONS, cases, run_case};
use tg_ui::{CellText, Theme};
use tg_vt::{
    CellAttrs, CellWidth, ColorScheme, Frame, FrameRow, GridSize, SnapshotKind, TerminalBackend,
};
use tg_vt_ghostty::GhosttyBackend;

use crate::links;
use crate::paint::{Order, Row};
use crate::shapes;
use crate::spans::{Colors, Spans};
use crate::testing::{Bench, settings};
use crate::text::Letters;

/// Los fotogramas de cada caso, en orden.
pub(crate) fn corpus() -> Vec<(&'static str, Vec<Frame>)> {
    let mut backend = |size: GridSize| {
        let backend = GhosttyBackend::new(size, CORPUS_OPTIONS, CORPUS_INPUT)?;
        Ok(Box::new(backend) as Box<dyn TerminalBackend>)
    };
    let frames = cases().into_iter().map(|case| {
        let outcome = run_case(&case, &mut backend).unwrap();
        let frames = outcome.frames().into_iter().cloned().collect();
        (case.name, frames)
    });
    frames.collect()
}

/// El primer carácter de cada celda que se escribe con la letra, y su columna. Se saca
/// de las celdas sin pasar por nada de lo que se prueba.
fn written(row: &FrameRow) -> Vec<(char, u16)> {
    let cells = (0_u16..).zip(&row.cells).filter(|(_, cell)| {
        let own = matches!(cell.width, CellWidth::Narrow | CellWidth::Wide);
        own && !cell.attrs.contains(CellAttrs::INVISIBLE)
    });
    let chars = cells.filter_map(|(x, cell)| match row.grapheme_of(cell) {
        Some(grapheme) => Some((grapheme.chars().next()?, x)),
        None if cell.ch == ' ' || shapes::is_drawn(cell.ch) => None,
        None => Some((cell.ch, x)),
    });
    chars.collect()
}

#[gpui::test]
fn cada_caracter_del_corpus_sale_en_su_celda(cx: &mut TestAppContext) {
    let corpus = corpus();
    assert!(corpus.len() >= 77, "{}", corpus.len());
    let (mut letters, mut shapes) = (0, 0);
    let mut bench = Bench::new(cx, Frame::blank(GridSize::new(80, 24).unwrap()));
    let colors = Colors::new(Theme::for_scheme(ColorScheme::Dark));
    let mut contrast = CellText::new(settings().terminal.min_contrast);
    let mut known = Letters::default();
    for (name, frames) in corpus {
        // Cada caso empieza con una pantalla vacía de su tamaño.
        bench.show(Frame::blank(frames[0].size));
        for frame in frames {
            let held = frame.sync_held;
            bench.show(frame);
            if held {
                continue;
            }
            let (orders, cursor) = bench.orders();
            let text = bench.cx.update(|window, _| window.text_system().clone());
            let view = bench.view.clone();
            view.read_with(&bench.cx, |view, _| {
                let (frame, screen) = (view.frame(), view.screen());
                assert_eq!(cursor.is_empty(), !frame.cursor.visible, "{name}");
                for (row, painted) in frame.rows.iter().zip(&screen.rows) {
                    // Fila a fila da lo mismo que de una vez.
                    let spans = Spans::new(row, &colors, &mut contrast);
                    let fresh = Row::new(&spans, &screen.metrics, &mut known, &text);
                    assert_eq!(*painted, fresh, "{name}, fila {}", row.y);
                }
            });

            let frame = view.read_with(&bench.cx, |view, _| view.frame().clone());
            let mut glyphs = Vec::new();
            for order in &orders {
                match order {
                    Order::Glyph { origin, glyph, .. } => {
                        let ch = char::from_u32(glyph.0).unwrap();
                        let (x, y) = (f32::from(origin.x), f32::from(origin.y));
                        glyphs.push((ch, (x / 8.) as u16, (y / 17.) as u16));
                    }
                    _ => shapes += 1,
                }
            }
            for row in &frame.rows {
                for (ch, x) in written(row) {
                    let found = glyphs.contains(&(ch, x, row.y));
                    assert!(found, "{name}: falta {ch:?} en {x}, {}", row.y);
                    letters += 1;
                }
            }
        }
    }
    // Que no haya pasado por no haber nada.
    assert!(letters > 500 && shapes > 0, "{letters} y {shapes}");
}

/// Un enlace como lo cuenta el núcleo: con caracteres anchos, uno de ellos sin sitio al
/// final de su fila.
#[test]
fn un_enlace_del_nucleo_es_uno_en_dos_filas() {
    let size = GridSize::new(8, 3).unwrap();
    let mut backend = GhosttyBackend::new(size, CORPUS_OPTIONS, CORPUS_INPUT).unwrap();
    let text = "ver \x1b]8;;https://a.es/\x1b\\a日本語\x1b]8;;\x1b\\ y ya".as_bytes();
    backend.feed(text, &mut Vec::new()).unwrap();
    let frame = backend.snapshot(SnapshotKind::Full).unwrap();
    for (y, col) in [(0, 4), (0, 5), (0, 6), (0, 7), (1, 0), (1, 1), (1, 3)] {
        let link = links::find(&frame.rows, y, col).unwrap();
        assert_eq!(link.address, "https://a.es/");
        assert_eq!(link.cells, [(0, 4..8), (1, 0..4)], "{y}, {col}");
    }
    assert_eq!(links::find(&frame.rows, 0, 3), None);
    assert_eq!(links::find(&frame.rows, 1, 4), None);
}
