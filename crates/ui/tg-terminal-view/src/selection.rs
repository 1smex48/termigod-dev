//! Lo seleccionado: qué texto abarca y cómo se alarga.
//!
//! Va en líneas absolutas, las de [`LineBounds`](tg_vt::LineBounds), así que no se mueve
//! con lo que escriba el programa ni al subir por el historial. No sabe nada de la vista.

use std::ops::Range;

use tg_vt::{CellPos, CellWidth, FrameRow, TextSpan};

/// Un borde entre dos celdas: el que hay a la izquierda de la columna `col`. El último de
/// una línea, el de la derecha de todo, es el número de columnas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Edge {
    pub line: u64,
    pub col: u16,
}

/// De cuánto en cuánto se selecciona.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unit {
    /// Al arrastrar.
    Cell,
    /// Con doble clic.
    Word,
    /// Con triple clic. Es la línea que escribió el programa, aunque ocupe varias filas.
    Line,
}

impl Unit {
    /// La de un clic, que es el primero, el segundo o el tercero de una serie. El cuarto
    /// vuelve a empezar.
    pub fn of_click(count: usize) -> Self {
        match count.saturating_sub(1) % 3 {
            0 => Self::Cell,
            1 => Self::Word,
            _ => Self::Line,
        }
    }
}

/// Lo que hay entre donde se empezó y donde está el puntero, los dos incluidos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Selection {
    pub unit: Unit,
    /// El trozo en el que se empezó: un borde, una palabra o una línea.
    anchor: Range<Edge>,
    /// El trozo en el que está el puntero.
    head: Range<Edge>,
}

impl Selection {
    pub fn new(unit: Unit, piece: Range<Edge>) -> Self {
        Self {
            unit,
            anchor: piece.clone(),
            head: piece,
        }
    }

    /// Llega hasta `piece`, y deja de llegar hasta donde llegaba.
    pub fn extend(&mut self, piece: Range<Edge>) {
        self.head = piece;
    }

    /// Lo que se le pide al núcleo, que cuenta celdas y no bordes. `None` si no hay
    /// ninguna, como tras un clic sin arrastrar.
    pub fn span(&self, cols: u16) -> Option<TextSpan> {
        let start = self.anchor.start.min(self.head.start);
        let end = self.anchor.end.max(self.head.end);
        // Detrás de la última celda de una línea se empieza en la primera de la siguiente,
        // y delante de la primera se acaba en la última de la anterior.
        let from = if start.col >= cols {
            CellPos::new(start.line + 1, 0)
        } else {
            CellPos::new(start.line, start.col)
        };
        let to = match end.col.checked_sub(1) {
            Some(col) => CellPos::new(end.line, col),
            None => CellPos::new(end.line.checked_sub(1)?, cols.checked_sub(1)?),
        };
        (from <= to).then(|| TextSpan::new(from, to))
    }
}

/// Las columnas de una línea que entran en `span`, que va ordenado.
pub(crate) fn cols_on(span: &TextSpan, line: u64, cols: u16) -> Option<Range<u16>> {
    if !(span.from.line..=span.to.line).contains(&line) {
        return None;
    }
    let start = if line == span.from.line {
        span.from.col
    } else {
        0
    };
    let end = if line == span.to.line {
        (span.to.col + 1).min(cols)
    } else {
        cols
    };
    (start < end).then_some(start..end)
}

/// Si esas columnas dicen lo mismo en las dos filas. Los colores no cuentan: un programa
/// que resalta otra fila de su menú no cambia lo que dice.
pub(crate) fn same_text(one: &FrameRow, other: &FrameRow, cols: &Range<u16>) -> bool {
    let range = usize::from(cols.start)..usize::from(cols.end);
    let (Some(left), Some(right)) = (one.cells.get(range.clone()), other.cells.get(range)) else {
        return false;
    };
    left.iter().zip(right).all(|(left, right)| {
        left.ch == right.ch && one.grapheme_of(left) == other.grapheme_of(right)
    })
}

/// Las filas que hay a la vista, con la línea que es la primera.
#[derive(Clone, Copy)]
pub(crate) struct Text<'a> {
    pub rows: &'a [FrameRow],
    pub top: u64,
}

/// Lo que separa dos palabras, además de los blancos. Lo que suele ir dentro de una ruta,
/// de una dirección, de una opción o de una versión no está: `./src/a-b_c.rs`, `--all`,
/// `a@b.es`, `v1.2.3`, `x=1`.
const SEPARATORS: &str = ",;|\"'`()[]{}<>";

/// Una celda con lo que hay escrito en ella, y lo que ocupa.
struct Written {
    start: Edge,
    end: Edge,
    ch: char,
}

impl<'a> Text<'a> {
    fn row(&self, line: u64) -> Option<&'a FrameRow> {
        let y = usize::try_from(line.checked_sub(self.top)?).ok()?;
        self.rows.get(y)
    }

    /// El trozo de `unit` que hay en una celda. `edge` es su borde más cercano.
    pub fn piece(&self, unit: Unit, line: u64, col: u16, edge: u16) -> Range<Edge> {
        match unit {
            Unit::Cell => {
                let col = self.whole_edge(line, col, edge);
                let edge = Edge { line, col };
                edge..edge
            }
            Unit::Word => self.word(line, col),
            Unit::Line => {
                let lines = self.whole_line(line);
                let cols = self.row(line).map_or(0, |row| row.cells.len());
                let end = Edge {
                    line: lines.end - 1,
                    col: u16::try_from(cols).unwrap_or(u16::MAX),
                };
                let start = Edge {
                    line: lines.start,
                    col: 0,
                };
                start..end
            }
        }
    }

    /// El borde más cercano que no parte un carácter ancho por la mitad.
    fn whole_edge(&self, line: u64, col: u16, edge: u16) -> u16 {
        let cell = |col: u16| self.row(line)?.cells.get(usize::from(col));
        let splits = cell(edge).is_some_and(|cell| cell.width == CellWidth::SpacerTail);
        match splits {
            true if col >= edge => edge + 1,
            true => edge.saturating_sub(1),
            false => edge,
        }
    }

    /// Las filas a la vista de la línea que escribió el programa y pasa por `line`. Lo que
    /// siga por encima o por debajo de lo que se ve no se sabe.
    fn whole_line(&self, line: u64) -> Range<u64> {
        let wraps = |line: u64| self.row(line).is_some_and(|row| row.wrapped);
        let mut start = line;
        while start > self.top && wraps(start - 1) {
            start -= 1;
        }
        let mut end = line + 1;
        while wraps(end - 1) && self.row(end).is_some() {
            end += 1;
        }
        start..end
    }

    fn word(&self, line: u64, col: u16) -> Range<Edge> {
        let mut written = Vec::new();
        for line in self.whole_line(line) {
            let cells = self.row(line).map_or(&[][..], |row| &row.cells);
            for (col, cell) in (0..).zip(cells) {
                let width = match cell.width {
                    CellWidth::Narrow => 1,
                    CellWidth::Wide => 2,
                    // Una es del carácter de antes, y la otra no es de ninguno.
                    CellWidth::SpacerTail | CellWidth::SpacerHead => continue,
                };
                written.push(Written {
                    start: Edge { line, col },
                    end: Edge {
                        line,
                        col: col + width,
                    },
                    ch: cell.ch,
                });
            }
        }
        // La última que empieza antes o en la celda: en la segunda mitad de un carácter
        // ancho, él.
        let clicked = Edge { line, col };
        let after = written.partition_point(|cell| cell.start <= clicked);
        let Some(at) = after.checked_sub(1) else {
            return clicked..clicked;
        };
        let is_word = |at: usize| {
            let next = written.get(at + 1).map(|cell| cell.ch);
            written.get(at).is_some_and(|cell| in_word(cell.ch, next))
        };
        let (mut first, mut last) = (at, at);
        if is_word(at) {
            while first > 0 && is_word(first - 1) {
                first -= 1;
            }
            while is_word(last + 1) {
                last += 1;
            }
        }
        written[first].start..written[last].end
    }
}

/// Si un carácter es parte de una palabra. Los dos puntos, solo en `https://` y en `C:\`:
/// en `main.rs:12` lo que se quiere es el archivo.
fn in_word(ch: char, next: Option<char>) -> bool {
    match ch {
        ':' => matches!(next, Some('/' | '\\')),
        // Las rayas de los marcos.
        '\u{2500}'..='\u{257F}' => false,
        _ => !ch.is_whitespace() && !SEPARATORS.contains(ch),
    }
}

#[cfg(test)]
mod tests;
