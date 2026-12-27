use super::*;
use crate::testing::cells;

const COLS: u16 = 20;

fn row(y: u16, text: &str, wrapped: bool) -> FrameRow {
    let mut row = FrameRow::blank(y, COLS);
    let cells = cells(text);
    row.cells[..cells.len()].copy_from_slice(&cells);
    row.wrapped = wrapped;
    row
}

/// Unas filas a partir de la línea 100. Una que acaba en `↩` sigue en la de abajo.
fn rows(lines: &[&str]) -> Vec<FrameRow> {
    let lines = (0..).zip(lines);
    lines
        .map(|(y, line)| match line.strip_suffix('↩') {
            Some(line) => row(y, line, true),
            None => row(y, line, false),
        })
        .collect()
}

fn edge(line: u64, col: u16) -> Edge {
    Edge { line, col }
}

fn span(from: (u64, u16), to: (u64, u16)) -> Option<TextSpan> {
    let at = |(line, col)| CellPos::new(line, col);
    Some(TextSpan::new(at(from), at(to)))
}

/// Lo que se lee en un trozo, sin los blancos del final de cada fila.
fn read(rows: &[FrameRow], piece: &Range<Edge>) -> String {
    let selection = Selection::new(Unit::Cell, piece.clone());
    let Some(span) = selection.span(COLS) else {
        return String::new();
    };
    let parts = (100..).zip(rows).filter_map(|(line, row)| {
        let cols = cols_on(&span, line, COLS)?;
        let mut row = row.clone();
        row.cells = row.cells[usize::from(cols.start)..usize::from(cols.end)].to_vec();
        Some(row.text().trim_end().to_owned())
    });
    parts.collect::<Vec<_>>().join("/")
}

#[test]
fn la_cuenta_de_los_clics_vuelve_a_empezar() {
    use Unit::{Cell, Line, Word};
    let units = [0, 1, 2, 3, 4, 5, 6, 7].map(Unit::of_click);
    assert_eq!(units, [Cell, Cell, Word, Line, Cell, Word, Line, Cell]);
}

#[test]
fn de_los_bordes_a_las_celdas() {
    // Donde se empieza y donde se acaba, y las celdas que quedan dentro.
    for (from, to, expected) in [
        ((5, 2), (5, 2), None),
        ((5, 2), (5, 3), span((5, 2), (5, 2))),
        ((5, 3), (5, 2), span((5, 2), (5, 2))),
        ((5, 0), (5, 20), span((5, 0), (5, 19))),
        ((5, 2), (7, 4), span((5, 2), (7, 3))),
        ((7, 4), (5, 2), span((5, 2), (7, 3))),
        // Del final de una línea al principio de otra, solo lo que hay entre las dos.
        ((5, 20), (6, 0), None),
        ((5, 20), (7, 0), span((6, 0), (6, 19))),
        ((5, 19), (6, 0), span((5, 19), (5, 19))),
        ((0, 0), (0, 0), None),
    ] {
        let mut selection = Selection::new(Unit::Cell, edge(from.0, from.1)..edge(from.0, from.1));
        selection.extend(edge(to.0, to.1)..edge(to.0, to.1));
        assert_eq!(selection.span(COLS), expected, "{from:?} a {to:?}");
    }
}

#[test]
fn lo_que_se_empezo_se_queda_dentro_al_cambiar_de_lado() {
    let mut selection = Selection::new(Unit::Word, edge(5, 4)..edge(5, 8));
    assert_eq!(selection.span(COLS), span((5, 4), (5, 7)));
    selection.extend(edge(5, 10)..edge(5, 12));
    assert_eq!(selection.span(COLS), span((5, 4), (5, 11)));
    selection.extend(edge(4, 1)..edge(4, 3));
    assert_eq!(selection.span(COLS), span((4, 1), (5, 7)));
    selection.extend(edge(5, 4)..edge(5, 8));
    assert_eq!(selection.span(COLS), span((5, 4), (5, 7)));
}

#[test]
fn las_columnas_de_cada_linea() {
    let several = TextSpan::new(CellPos::new(5, 3), CellPos::new(7, 1));
    let cols: Vec<_> = (4..9).map(|line| cols_on(&several, line, COLS)).collect();
    assert_eq!(cols, [None, Some(3..20), Some(0..20), Some(0..2), None]);
    let one = TextSpan::new(CellPos::new(5, 3), CellPos::new(5, 3));
    assert_eq!(cols_on(&one, 5, COLS), Some(3..4));
}

#[test]
fn un_borde_no_parte_un_caracter_ancho() {
    let rows = rows(&["a日b"]);
    let text = Text {
        rows: &rows,
        top: 100,
    };
    // La celda y su borde más cercano, y el borde que queda.
    for (col, near, expected) in [
        (0, 0, 0),
        (0, 1, 1),
        (1, 1, 1),
        // Las dos mitades de `日`, por dentro.
        (1, 2, 1),
        (2, 2, 3),
        (2, 3, 3),
        (3, 3, 3),
        (3, 4, 4),
        (19, 20, 20),
    ] {
        let piece = text.piece(Unit::Cell, 100, col, near);
        assert_eq!(
            piece,
            edge(100, expected)..edge(100, expected),
            "{col} {near}"
        );
    }
    // Una línea que ya no se ve no se puede mirar.
    let piece = text.piece(Unit::Cell, 90, 2, 2);
    assert_eq!(piece, edge(90, 2)..edge(90, 2));
}

#[test]
fn una_palabra_es_lo_que_se_querria_copiar() {
    // El texto, las celdas en las que se hace clic y lo que se selecciona.
    for (text, clicks, expected) in [
        ("ls ./a-b_c.rs --all", vec![3, 9, 12], "./a-b_c.rs"),
        ("ls ./a-b_c.rs --all", vec![14, 18], "--all"),
        ("ls ./a-b_c.rs --all", vec![2], ""),
        ("en src/main.rs:12:5", vec![3, 13], "src/main.rs"),
        ("en src/main.rs:12:5", vec![15, 16], "12"),
        ("en src/main.rs:12:5", vec![14], ":"),
        ("(https://a.es/b?c=1)", vec![1, 6, 18], "https://a.es/b?c=1"),
        (r"C:\a\b.txt", vec![0, 1, 9], r"C:\a\b.txt"),
        ("\"hola\", 'mundo'", vec![1, 4], "hola"),
        ("\"hola\", 'mundo'", vec![0], "\""),
        ("│celda│otra│", vec![1, 5], "celda"),
        ("│celda│otra│", vec![6], "│"),
        // En la segunda mitad de un carácter ancho también es él.
        ("a日本 b", vec![0, 1, 2, 3, 4], "a日本"),
        ("", vec![0, 19], ""),
    ] {
        let rows = rows(&[text]);
        let words = Text {
            rows: &rows,
            top: 100,
        };
        for click in clicks {
            let piece = words.piece(Unit::Word, 100, click, click);
            assert_eq!(read(&rows, &piece), expected, "{text} en {click}");
        }
    }
}

#[test]
fn una_palabra_y_una_linea_siguen_en_la_fila_de_abajo() {
    let rows = rows(&[
        "antes",
        "ver https://ejemplo.↩",
        "es/una/ruta/larguisi↩",
        "ma ya",
        "despues",
    ]);
    let text = Text {
        rows: &rows,
        top: 100,
    };
    for (line, col) in [(101, 4), (102, 0), (102, 19), (103, 1)] {
        let piece = text.piece(Unit::Word, line, col, col);
        let word = "https://ejemplo./es/una/ruta/larguisi/ma";
        assert_eq!(read(&rows, &piece), word, "{line} {col}");
    }
    for line in [101, 102, 103] {
        let piece = text.piece(Unit::Line, line, 7, 7);
        assert_eq!(piece, edge(101, 0)..edge(103, 20), "{line}");
    }
    for line in [100, 104] {
        let piece = text.piece(Unit::Line, line, 7, 7);
        assert_eq!(piece, edge(line, 0)..edge(line, 20), "{line}");
    }

    // De lo que se sale por arriba o por abajo no se sabe nada: hasta donde se ve.
    let cut = &rows[2..3];
    let text = Text {
        rows: cut,
        top: 102,
    };
    let piece = text.piece(Unit::Line, 102, 0, 0);
    assert_eq!(piece, edge(102, 0)..edge(102, 20));
}

#[test]
fn el_hueco_de_un_ancho_que_no_cabia_no_corta_la_palabra() {
    let mut rows = rows(&["aaaaaaaaaaaaaaaaaaa↩", "日b"]);
    rows[0].cells[19].width = CellWidth::SpacerHead;
    let text = Text {
        rows: &rows,
        top: 100,
    };
    for (line, col) in [(100, 0), (100, 19), (101, 1), (101, 2)] {
        let piece = text.piece(Unit::Word, line, col, col);
        assert_eq!(piece, edge(100, 0)..edge(101, 3), "{line} {col}");
    }
}

#[test]
fn solo_cuenta_lo_que_se_lee() {
    let base = row(0, "uno dos tres", false);
    let mut painted = base.clone();
    painted.cells[4].fg = tg_vt::Color::Indexed(3);
    painted.cells[5].attrs = tg_vt::CellAttrs::BOLD;
    assert!(same_text(&base, &painted, &(0..COLS)));

    let other = row(0, "uno DOS tres", false);
    assert!(!same_text(&base, &other, &(0..COLS)));
    assert!(!same_text(&base, &other, &(6..7)));
    assert!(same_text(&base, &other, &(0..4)));
    assert!(same_text(&base, &other, &(7..COLS)));

    // El mismo primer carácter con otro acento detrás.
    let accent = |mark: &str| {
        let mut row = base.clone();
        row.graphemes = vec![format!("u{mark}")];
        row.cells[0].grapheme = 1;
        row
    };
    assert!(same_text(&accent("\u{301}"), &accent("\u{301}"), &(0..1)));
    assert!(!same_text(&accent("\u{301}"), &accent("\u{308}"), &(0..1)));
    assert!(!same_text(&base, &accent("\u{301}"), &(0..1)));
}
