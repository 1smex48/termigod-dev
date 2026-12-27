//! Las comprobaciones de la séptima regla,
//! [`text_between_cells_is_what_is_written`](super::text_between_cells_is_what_is_written).
//!
//! El texto que se espera sale de las celdas de un backend tan alto que nunca se
//! desplaza, con cada línea en la fila de su número.

use super::{Checker, ContractViolation, Viewer};
use crate::{CellPos, CellWidth, Frame, FrameRow, Scroll, SnapshotKind, TextSpan};

const COLS: u16 = 20;

/// Filas del backend al que se le pide el texto.
const ROWS: u16 = 5;

/// Filas del que enseña todas las líneas a la vez.
const TALL: u16 = 30;

/// Una línea corta, una partida, caracteres anchos y uno con acento aparte, una
/// vacía, un carácter ancho que no cabe al final de su fila y una con espacios
/// en medio. La última es la 8, y la pantalla empieza en la 4.
const WRITTEN: &str = "uno dos\r\n\
                       abcdefghijklmnopqrstuvwxy\r\n\
                       漢字 y e\u{301}\r\n\
                       \r\n\
                       aaaaaaaaaaaaaaaaaaa漢b\r\n\
                       ocho\r\n\
                       \x20\x20nueve  diez";

/// La última línea de [`WRITTEN`].
const LAST: u64 = 8;

/// Las columnas de las celdas que se prueban: los bordes, las dos mitades de un
/// carácter ancho y la que hay detrás.
const CELLS: [u16; 4] = [0, 1, 2, 19];

fn at(line: u64, col: u16) -> CellPos {
    CellPos::new(line, col)
}

/// El texto sin los espacios del final de cada línea ni las líneas vacías del
/// final, que no los fija el trait.
fn trimmed(text: &str) -> String {
    let lines = text.split('\n').map(|line| line.trim_end_matches(' '));
    let lines = lines.collect::<Vec<_>>().join("\n");
    lines.trim_end_matches('\n').to_owned()
}

/// El texto de `row` entre dos columnas. De un carácter ancho basta una.
fn row_text(row: &FrameRow, first: u16, last: u16) -> String {
    let mut text = String::new();
    let mut first = usize::from(first);
    if row.cells[first].width == CellWidth::SpacerTail {
        first -= 1;
    }
    for cell in &row.cells[first..=usize::from(last)] {
        if matches!(cell.width, CellWidth::Narrow | CellWidth::Wide) {
            match row.grapheme_of(cell) {
                Some(grapheme) => text.push_str(grapheme),
                None => text.push(cell.ch),
            }
        }
    }
    text
}

/// El texto de `span`, que ya está ordenado, en unas filas que son las líneas
/// desde la 0.
fn text_of(rows: &[FrameRow], span: TextSpan) -> String {
    let TextSpan { from, to } = span;
    let mut text = String::new();
    for (line, row) in (0..).zip(rows) {
        if line < from.line || line > to.line {
            continue;
        }
        let first = if line == from.line { from.col } else { 0 };
        let last = if line == to.line { to.col } else { COLS - 1 };
        text += &row_text(row, first, last);
        if line < to.line && !row.wrapped {
            text.push('\n');
        }
    }
    text
}

impl Checker<'_> {
    /// Uno que ha recibido [`WRITTEN`], y el fotograma que enseña todas sus
    /// líneas.
    fn written(&mut self) -> Result<(Viewer, Frame, String), ContractViolation> {
        let when = format!("en un backend de {COLS}x{ROWS}, tras un `feed` con nueve líneas");
        let size = self.grid(COLS, TALL)?;
        let tall = self.reference(size, WRITTEN.as_bytes(), false, false, &when)?;
        let mut viewer = Viewer::new(self.backend_of(COLS, ROWS)?);
        self.feed(viewer.backend.as_mut(), WRITTEN.as_bytes(), &mut Vec::new())?;
        Ok((viewer, tall, when))
    }

    /// Pide el texto de `span`, que tiene que ser `expected`.
    fn expect_text(
        &self,
        viewer: &Viewer,
        span: TextSpan,
        expected: &str,
        when: &str,
    ) -> Result<(), ContractViolation> {
        let TextSpan { from, to } = span;
        let asked = format!(
            "`text` de la línea {}, columna {}, a la línea {}, columna {}",
            from.line, from.col, to.line, to.col
        );
        let text = viewer.backend.text(span);
        let text =
            text.map_err(|error| self.violation(format!("{when}, {asked} falló: {error}")))?;
        let (text, expected) = (trimmed(&text), trimmed(expected));
        if text == expected {
            return Ok(());
        }
        self.fail(format!(
            "{when}, {asked} tiene que dar {expected:?}, y da {text:?}"
        ))
    }

    /// Lo mismo, con lo que se ha escrito.
    fn expect_written(
        &self,
        viewer: &Viewer,
        tall: &Frame,
        span: TextSpan,
        when: &str,
    ) -> Result<(), ContractViolation> {
        let kept = viewer.backend.line_bounds();
        let kept_span = span.clamp_to(kept, COLS);
        let expected = kept_span.map(|span| text_of(&tall.rows, span));
        self.expect_text(viewer, span, &expected.unwrap_or_default(), when)
    }

    /// Cada pareja de celdas una vez, unas en el orden en que se leen y otras al
    /// revés.
    pub(super) fn text_between_any_two_cells(&mut self) -> Result<(), ContractViolation> {
        let (viewer, tall, when) = self.written()?;
        let cells = (0..=LAST).flat_map(|line| CELLS.map(|col| at(line, col)));
        let cells: Vec<CellPos> = cells.collect();
        for (number, first) in cells.iter().enumerate() {
            for (distance, last) in cells[number..].iter().enumerate() {
                let (from, to) = if distance % 2 == 0 {
                    (first, last)
                } else {
                    (last, first)
                };
                self.expect_written(&viewer, &tall, TextSpan::new(*from, *to), &when)?;
            }
        }
        Ok(())
    }

    /// Lo que se pide de más no quita lo que sí hay.
    pub(super) fn text_outside_the_terminal(&mut self) -> Result<(), ContractViolation> {
        let (viewer, tall, when) = self.written()?;
        for (from, to) in [
            (at(7, 1), at(u64::MAX, 0)),
            (at(7, 1), at(LAST, u16::MAX)),
            (at(0, 0), at(u64::MAX, u16::MAX)),
            (at(LAST + 1, 0), at(LAST + 3, 5)),
            (at(u64::MAX, 0), at(u64::MAX, 0)),
        ] {
            self.expect_written(&viewer, &tall, TextSpan::new(from, to), &when)?;
        }
        Ok(())
    }

    /// Lo que se ve no cuenta.
    pub(super) fn text_with_the_history_in_view(&mut self) -> Result<(), ContractViolation> {
        for to in [Scroll::By(-1), Scroll::To(0)] {
            let (mut viewer, tall, when) = self.written()?;
            let when = format!("{when} y `scroll({to:?})`");
            let moved = viewer.backend.scroll(to);
            moved.map_err(|error| self.violation(format!("{when}, `scroll` falló: {error}")))?;
            for (from, to) in [(at(0, 1), at(3, 4)), (at(3, 1), at(LAST, 8))] {
                self.expect_written(&viewer, &tall, TextSpan::new(from, to), &when)?;
            }
        }
        Ok(())
    }

    /// Leer entre un `feed` y su fotograma no se lleva lo que cambió.
    pub(super) fn text_reading_changes_nothing(&mut self) -> Result<(), ContractViolation> {
        let (mut viewer, _, when) = self.written()?;
        self.refresh(&mut viewer, SnapshotKind::SinceLast, &when)?;
        let change = "\x1b[2;1Hotra\x1b[4;3H";
        self.feed(viewer.backend.as_mut(), change.as_bytes(), &mut Vec::new())?;
        let when = format!("{when}, un fotograma y un `feed` que escribe «otra» en la fila 1");
        let span = TextSpan::new(at(5, 0), at(5, 3));
        self.expect_text(&viewer, span, "otra", &when)?;
        let when = format!("{when}, y después de leer su texto");
        let size = self.grid(COLS, ROWS)?;
        let bytes = [WRITTEN, change].concat();
        let expected = self.reference(size, bytes.as_bytes(), false, false, &when)?;
        let screen = self.refresh(&mut viewer, SnapshotKind::SinceLast, &when)?;
        let what = "el fotograma siguiente tiene que traer lo que cambió";
        self.expect_same(&expected, screen, what, &when)
    }

    /// En la pantalla alternativa, lo que hay en ella; al salir, lo de antes.
    pub(super) fn text_in_the_alternate_screen(&mut self) -> Result<(), ContractViolation> {
        let (mut viewer, tall, when) = self.written()?;
        let inside = b"\x1b[?1049h\x1b[2;3Hfuera";
        self.feed(viewer.backend.as_mut(), inside, &mut Vec::new())?;
        let entered = format!("{when} y otro que escribe «fuera» en la pantalla alternativa");
        let screen = self.refresh(&mut viewer, SnapshotKind::Full, &entered)?;
        let line = screen.top_line + 1;
        for (first, last, expected) in [(0, COLS - 1, "  fuera"), (3, 5, "uer")] {
            let span = TextSpan::new(at(line, first), at(line, last));
            self.expect_text(&viewer, span, expected, &entered)?;
        }
        self.feed(viewer.backend.as_mut(), b"\x1b[?1049l", &mut Vec::new())?;
        let left = format!("{entered}, y al salir de ella");
        let span = TextSpan::new(at(0, 4), at(LAST, 6));
        self.expect_written(&viewer, &tall, span, &left)
    }
}
