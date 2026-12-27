//! De una fila del fotograma a lo que hay que pintar en ella, todavía en columnas: los
//! fondos, las líneas, las formas y el texto, cada cosa junta en tramos iguales.
//!
//! No sabe nada de píxeles ni de letras.

use std::ops::Range;

use tg_ui::{CellText, Theme};
use tg_vt::{CellAttrs, CellWidth, Color, FrameRow, Palette, Rgb, Underline};

use crate::shapes;

/// Los colores con los que se pinta lo que pide un programa.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Colors {
    pub text: Rgb,
    pub background: Rgb,
    pub palette: Palette,
}

impl Colors {
    pub fn new(theme: &Theme) -> Self {
        let colors = theme.for_core().colors;
        Self {
            text: colors.foreground,
            background: colors.background,
            palette: colors.palette,
        }
    }

    fn resolve(&self, color: Color, default: Rgb) -> Rgb {
        match color {
            Color::Default => default,
            Color::Indexed(index) => self.palette[index],
            Color::Rgb(r, g, b) => Rgb::new(r, g, b),
        }
    }
}

/// Lo que se pinta en una fila.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Spans {
    /// Los fondos que no son el del terminal.
    pub backgrounds: Vec<Background>,
    pub lines: Vec<Line>,
    pub shapes: Vec<Shape>,
    pub texts: Vec<Text>,
}

/// Un fondo de un solo color.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Background {
    pub cols: Range<u16>,
    pub color: Rgb,
}

/// Una línea del mismo color y del mismo tipo.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Line {
    pub cols: Range<u16>,
    pub kind: LineKind,
    pub color: Rgb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LineKind {
    Under(Underline),
    Strike,
    Over,
}

/// Un carácter de cajas o bloques, repetido en todas esas columnas.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Shape {
    pub cols: Range<u16>,
    pub ch: char,
    pub color: Rgb,
}

/// Texto del mismo color y con la misma letra.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Text {
    pub bold: bool,
    pub italic: bool,
    pub color: Rgb,
    /// El texto de sus celdas, seguido. Entre una y otra puede haber columnas vacías.
    pub text: String,
    /// Las celdas que tienen texto.
    pub cells: Vec<TextCell>,
}

/// Dónde va el texto de una celda.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TextCell {
    /// Dos columnas si el carácter es ancho.
    pub cols: Range<u16>,
    /// Su parte de [`Text::text`], en bytes.
    pub bytes: Range<usize>,
}

impl Spans {
    pub fn new(row: &FrameRow, colors: &Colors, contrast: &mut CellText) -> Self {
        let mut spans = Self::default();
        for (col, cell) in (0_u16..).zip(&row.cells) {
            let cols = match cell.width {
                // Va con su primera mitad.
                CellWidth::SpacerTail => continue,
                CellWidth::Wide => col..col.saturating_add(2),
                CellWidth::Narrow | CellWidth::SpacerHead => col..col.saturating_add(1),
            };
            let has = |attribute| cell.attrs.contains(attribute);

            let mut text = colors.resolve(cell.fg, colors.text);
            let mut background = colors.resolve(cell.bg, colors.background);
            if has(CellAttrs::INVERSE) {
                (text, background) = (background, text);
            }
            if background != colors.background {
                spans.background(cols.clone(), background);
            }
            if has(CellAttrs::INVISIBLE) {
                continue;
            }

            let color = contrast.color(cell.ch, text, background, has(CellAttrs::FAINT));
            if cell.underline != Underline::None {
                let color = colors.resolve(cell.underline_color, color);
                spans.line(cols.clone(), LineKind::Under(cell.underline), color);
            }
            if has(CellAttrs::STRIKETHROUGH) {
                spans.line(cols.clone(), LineKind::Strike, color);
            }
            if has(CellAttrs::OVERLINE) {
                spans.line(cols.clone(), LineKind::Over, color);
            }

            let mut buffer = [0; 4];
            let grapheme = row.grapheme_of(cell);
            if cell.width == CellWidth::SpacerHead || (grapheme.is_none() && is_blank(cell.ch)) {
                continue;
            }
            match grapheme {
                None if shapes::is_drawn(cell.ch) => spans.shape(cols, cell.ch, color),
                _ => {
                    let style = Text {
                        bold: has(CellAttrs::BOLD),
                        italic: has(CellAttrs::ITALIC),
                        color,
                        ..Text::default()
                    };
                    let text = grapheme.unwrap_or_else(|| cell.ch.encode_utf8(&mut buffer));
                    spans.text(cols, style, text);
                }
            }
        }
        spans
    }

    fn background(&mut self, cols: Range<u16>, color: Rgb) {
        match self.backgrounds.last_mut() {
            Some(last) if last.cols.end == cols.start && last.color == color => {
                last.cols.end = cols.end;
            }
            _ => self.backgrounds.push(Background { cols, color }),
        }
    }

    fn line(&mut self, cols: Range<u16>, kind: LineKind, color: Rgb) {
        // Una celda puede llevar las tres, así que la suya no es siempre la última.
        let same = self
            .lines
            .iter_mut()
            .rev()
            .take_while(|line| line.cols.end >= cols.start)
            .find(|line| line.cols.end == cols.start && line.kind == kind && line.color == color);
        match same {
            Some(line) => line.cols.end = cols.end,
            None => self.lines.push(Line { cols, kind, color }),
        }
    }

    fn shape(&mut self, cols: Range<u16>, ch: char, color: Rgb) {
        match self.shapes.last_mut() {
            Some(last) if last.cols.end == cols.start && last.ch == ch && last.color == color => {
                last.cols.end = cols.end;
            }
            _ => self.shapes.push(Shape { cols, ch, color }),
        }
    }

    fn text(&mut self, cols: Range<u16>, style: Text, text: &str) {
        let same = |last: &Text| {
            (last.bold, last.italic, last.color) == (style.bold, style.italic, style.color)
        };
        if !self.texts.last().is_some_and(same) {
            self.texts.push(style);
        }
        let Some(span) = self.texts.last_mut() else {
            return;
        };
        let start = span.text.len();
        span.text.push_str(text);
        let bytes = start..span.text.len();
        span.cells.push(TextCell { cols, bytes });
    }
}

/// Un carácter que no pinta nada. Los de control no deberían llegar en un fotograma, y
/// GPUI no admite un salto de línea dentro de una línea.
fn is_blank(ch: char) -> bool {
    ch == ' ' || ch.is_control()
}

#[cfg(test)]
mod tests;
