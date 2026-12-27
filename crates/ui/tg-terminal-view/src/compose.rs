//! El texto a medio componer con un método de entrada: qué celdas ocupa y dónde.
//!
//! Todavía no es del programa, así que no está en su pantalla: se pinta encima, donde
//! está el cursor.

use std::ops::Range;

use tg_vt::{Cell, CellWidth, FrameRow, Underline};
use unicode_width::UnicodeWidthChar;

/// Lo que se está componiendo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Composition {
    pub text: String,
    /// Dónde va lo siguiente que se escriba, en unidades de UTF-16, que es como cuentan
    /// los sistemas.
    pub caret: usize,
}

/// Sus celdas en una fila del terminal.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Placed {
    /// Solo sus celdas: la primera es la de `cols.start`.
    pub row: FrameRow,
    pub cols: Range<u16>,
    /// La columna del punto de inserción. Puede ser la que sigue a la última.
    pub caret: u16,
}

/// Un carácter con lo que lleva encima.
struct Piece {
    text: String,
    ch: char,
    width: usize,
}

impl Composition {
    /// Sin punto de inserción, va al final. Un texto vacío es que ya no hay nada.
    pub fn new(text: &str, caret: Option<usize>) -> Option<Self> {
        let (text, end) = (text.to_owned(), text.encode_utf16().count());
        let caret = caret.map_or(end, |caret| caret.min(end));
        (!text.is_empty()).then_some(Self { text, caret })
    }

    /// Cuánto mide, en unidades de UTF-16.
    pub fn len(&self) -> usize {
        self.text.encode_utf16().count()
    }

    /// Lo coloca a partir de la columna `at` de una fila de `cols`. Si no cabe, se corre
    /// hacia la izquierda, y si no cabe ni así se ve lo que rodea al punto de inserción.
    pub fn place(&self, at: u16, cols: u16) -> Placed {
        let room = usize::from(cols);
        let mut pieces: Vec<Piece> = Vec::new();
        // Cuántas hay delante del punto de inserción.
        let mut before = 0;
        let mut offset = 0;
        for ch in self.text.chars() {
            let is_before = offset < self.caret;
            offset += ch.len_utf16();
            match (ch.width(), pieces.last_mut()) {
                // Un carácter de control.
                (None, _) => continue,
                (Some(0), Some(last)) => last.text.push(ch),
                (Some(width), _) => pieces.push(Piece {
                    text: ch.into(),
                    ch,
                    width: width.clamp(1, 2),
                }),
            }
            if is_before {
                before = pieces.len();
            }
        }

        let width = |pieces: &[Piece]| pieces.iter().map(|piece| piece.width).sum::<usize>();
        let mut first = 0;
        if width(&pieces) > room {
            while width(&pieces[first..before]) > room {
                first += 1;
            }
        }
        let caret = width(&pieces[first..before]);
        let mut row = FrameRow::blank(0, 0);
        for piece in &pieces[first..] {
            if row.cells.len() + piece.width > room {
                break;
            }
            let mut grapheme = 0;
            if piece.text.len() > piece.ch.len_utf8() {
                row.graphemes.push(piece.text.clone());
                grapheme = row.graphemes.len().try_into().unwrap_or_default();
            }
            let cell = Cell {
                ch: piece.ch,
                grapheme,
                underline: Underline::Single,
                ..Cell::BLANK
            };
            if piece.width == 1 {
                row.cells.push(cell);
                continue;
            }
            let (wide, tail) = (CellWidth::Wide, CellWidth::SpacerTail);
            row.cells.push(Cell {
                width: wide,
                ..cell
            });
            row.cells.push(Cell {
                width: tail,
                ..Cell::BLANK
            });
        }

        // Caben los dos en `u16`: ninguno pasa de `cols`.
        let used = u16::try_from(row.cells.len()).unwrap_or(cols);
        let start = at.min(cols - used);
        Placed {
            row,
            cols: start..start + used,
            caret: start + u16::try_from(caret).unwrap_or(used).min(used),
        }
    }
}

#[cfg(test)]
mod tests;
