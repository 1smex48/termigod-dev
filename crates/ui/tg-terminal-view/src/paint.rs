//! De los tramos a las órdenes de pintado, en píxeles.
//!
//! [`Row::new`] coloca lo de una fila, y se guarda hasta que la fila cambia. [`Screen`]
//! lo saca todo como una lista de [`Order`], que son las llamadas a GPUI: lo que miran
//! los tests.

use std::ops::Range;

use gpui::{
    BorderStyle, Bounds, ContentMask, Corners, Edges, FontId, GlyphId, Hsla, Pixels, Point, Rgba,
    UnderlineStyle, Window, WindowTextSystem, fill, point, quad, size, transparent_black,
};
use tg_ui::Theme;
use tg_vt::{Cursor, CursorShape, Rgb, Underline};

use crate::metrics::Metrics;
use crate::shapes::{self, Corner, Drawing, Rect};
use crate::spans::{Line, LineKind, Shape, Spans};
use crate::text::{Glyph, Letters, Style};
use crate::view::Thumb;

/// Una llamada a GPUI.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Order {
    Quad {
        bounds: Bounds<Pixels>,
        color: Hsla,
    },
    /// Una esquina redondeada, que solo se ve dentro de `cell`.
    Corner {
        cell: Bounds<Pixels>,
        /// El rectángulo que la lleva, con el borde en los dos lados que tocan.
        bounds: Bounds<Pixels>,
        corner: Corner,
        stroke: Pixels,
        color: Hsla,
    },
    /// Un subrayado ondulado, que mide tres veces su grosor.
    Wave {
        origin: Point<Pixels>,
        width: Pixels,
        stroke: Pixels,
        color: Hsla,
    },
    Glyph {
        /// Donde se apoya la letra.
        origin: Point<Pixels>,
        font: FontId,
        glyph: GlyphId,
        size: Pixels,
        /// Lleva sus propios colores.
        emoji: bool,
        color: Hsla,
    },
}

impl Order {
    pub fn paint(self, window: &mut Window) {
        match self {
            Self::Quad { bounds, color } => window.paint_quad(fill(bounds, color)),
            Self::Corner {
                cell,
                bounds,
                corner,
                stroke,
                color,
            } => {
                let radius = bounds.size.width.min(bounds.size.height) / 2.;
                let (mut radii, mut widths) = (Corners::default(), Edges::default());
                // El borde va en los lados de los que salen los brazos.
                *match (corner.right, corner.down) {
                    (true, true) => &mut radii.top_left,
                    (false, true) => &mut radii.top_right,
                    (false, false) => &mut radii.bottom_right,
                    (true, false) => &mut radii.bottom_left,
                } = radius;
                *if corner.right {
                    &mut widths.left
                } else {
                    &mut widths.right
                } = stroke;
                *if corner.down {
                    &mut widths.top
                } else {
                    &mut widths.bottom
                } = stroke;
                let border = quad(
                    bounds,
                    radii,
                    transparent_black(),
                    widths,
                    color,
                    BorderStyle::Solid,
                );
                let mask = ContentMask { bounds: cell };
                window.with_content_mask(Some(mask), |window| window.paint_quad(border));
            }
            Self::Wave {
                origin,
                width,
                stroke,
                color,
            } => {
                let style = UnderlineStyle {
                    thickness: stroke,
                    color: Some(color),
                    wavy: true,
                };
                window.paint_underline(origin, width, &style);
            }
            Self::Glyph {
                origin,
                font,
                glyph,
                size,
                emoji,
                color,
            } => {
                // Si el sistema no sabe dibujar una letra, las demás se pintan igual.
                let _ = if emoji {
                    window.paint_emoji(origin, font, glyph, size)
                } else {
                    window.paint_glyph(origin, font, glyph, size, color)
                };
            }
        }
    }
}

/// Una fila lista para pintar. Las medidas son píxeles del dispositivo desde su esquina
/// de arriba a la izquierda.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Row {
    backgrounds: Vec<Mark>,
    marks: Vec<Mark>,
    corners: Vec<CornerMark>,
    waves: Vec<Wave>,
    letters: Vec<Letter>,
}

/// Un rectángulo lleno.
#[derive(Debug, Clone, PartialEq)]
struct Mark {
    rect: Rect,
    color: Hsla,
}

#[derive(Debug, Clone, PartialEq)]
struct CornerMark {
    /// Dónde empieza su celda.
    x: i32,
    corner: Corner,
    color: Hsla,
}

#[derive(Debug, Clone, PartialEq)]
struct Wave {
    x: Range<i32>,
    y: i32,
    color: Hsla,
}

#[derive(Debug, Clone, PartialEq)]
struct Letter {
    /// Las columnas de su celda.
    cols: Range<u16>,
    glyph: Glyph,
    color: Hsla,
}

impl Row {
    pub fn new(
        spans: &Spans,
        metrics: &Metrics,
        letters: &mut Letters,
        text: &WindowTextSystem,
    ) -> Self {
        let mut row = Self::default();
        for background in &spans.backgrounds {
            let rect = Rect {
                x: metrics.columns(&background.cols),
                y: 0..metrics.tile.height,
            };
            let color = painted(background.color);
            row.backgrounds.push(Mark { rect, color });
        }
        for line in &spans.lines {
            row.line(line, metrics);
        }
        for shape in &spans.shapes {
            row.shape(shape, metrics);
        }
        for span in &spans.texts {
            let color = painted(span.color);
            for cell in &span.cells {
                let style = Style {
                    bold: span.bold,
                    italic: span.italic,
                    wide: cell.cols.len() > 1,
                };
                let written = &span.text[cell.bytes.clone()];
                let glyphs = letters.get(written, style, metrics, text);
                row.letters.extend(glyphs.iter().map(|&glyph| Letter {
                    cols: cell.cols.clone(),
                    glyph,
                    color,
                }));
            }
        }
        row
    }

    fn line(&mut self, line: &Line, metrics: &Metrics) {
        let (stroke, height) = (metrics.tile.stroke, metrics.tile.height);
        let x = metrics.columns(&line.cols);
        let color = painted(line.color);
        let mut mark = |x: Range<i32>, y: i32| {
            let rect = Rect {
                x,
                y: y..y + stroke,
            };
            self.marks.push(Mark { rect, color });
        };
        let underline = metrics.underline;
        match line.kind {
            LineKind::Over => mark(x, 0),
            LineKind::Strike => mark(x, metrics.strike),
            LineKind::Under(Underline::None) => {}
            LineKind::Under(Underline::Single) => mark(x, underline),
            LineKind::Under(Underline::Double) => {
                // La de abajo, donde quepan las dos con un hueco entre ellas.
                let lower = (underline + stroke).min(height - stroke);
                mark(x.clone(), lower - 2 * stroke);
                mark(x, lower);
            }
            LineKind::Under(Underline::Curly) => {
                let y = (underline - stroke).min(height - 3 * stroke).max(0);
                self.waves.push(Wave { x, y, color });
            }
            // Se cuentan desde el principio de la fila, así que dos tramos seguidos
            // continúan el mismo dibujo.
            LineKind::Under(Underline::Dotted) => {
                let step = 2 * stroke;
                for start in (x.start / step * step..x.end).step_by(step as usize) {
                    let dot = start.max(x.start)..(start + stroke).min(x.end);
                    if !dot.is_empty() {
                        mark(dot, underline);
                    }
                }
            }
            LineKind::Under(Underline::Dashed) => {
                let width = metrics.tile.width;
                for start in x.step_by(width as usize) {
                    mark(start..start + (width / 2).max(1), underline);
                }
            }
        }
    }

    fn shape(&mut self, shape: &Shape, metrics: &Metrics) {
        let color = painted(shape.color);
        let width = metrics.tile.width;
        let run = metrics.columns(&shape.cols);
        match shapes::draw(shape.ch, metrics.tile) {
            Some(Drawing::Rects { rects, opacity }) => {
                let color = color.opacity(opacity);
                for Rect { x, y } in rects {
                    // Lo que va de lado a lado de la celda es una sola pieza en todo el
                    // tramo.
                    if x == (0..width) {
                        let rect = Rect { x: run.clone(), y };
                        self.marks.push(Mark { rect, color });
                        continue;
                    }
                    for start in run.clone().step_by(width as usize) {
                        let rect = Rect {
                            x: start + x.start..start + x.end,
                            y: y.clone(),
                        };
                        self.marks.push(Mark { rect, color });
                    }
                }
            }
            Some(Drawing::Corner(corner)) => {
                let starts = run.step_by(width as usize);
                self.corners
                    .extend(starts.map(|x| CornerMark { x, corner, color }));
            }
            None => {}
        }
    }

    /// Lo que se pinta, con la fila en `origin`. Con `only`, solo lo que hay en esas
    /// columnas, sin el fondo y de ese color.
    fn orders(
        &self,
        metrics: &Metrics,
        origin: Point<i32>,
        only: Option<(&Range<u16>, Hsla)>,
        send: &mut impl FnMut(Order),
    ) {
        let clip = only.map(|(cols, _)| metrics.columns(cols));
        // Recorta una pieza a las columnas que tocan.
        let clipped = |x: &Range<i32>| {
            let clip = clip.as_ref().unwrap_or(x);
            let x = x.start.max(clip.start)..x.end.min(clip.end);
            (!x.is_empty()).then_some(x)
        };
        let recolor = |color: Hsla| match only {
            // La opacidad es de la forma y no del color.
            Some((_, cursor)) => cursor.opacity(color.a),
            None => color,
        };

        let backgrounds = self.backgrounds.iter().filter(|_| only.is_none());
        for Mark { rect, color } in backgrounds.chain(&self.marks) {
            if let Some(x) = clipped(&rect.x) {
                send(Order::Quad {
                    bounds: metrics.bounds(origin, &x, &rect.y),
                    color: recolor(*color),
                });
            }
        }
        let tile = metrics.tile;
        for &CornerMark { x, corner, color } in &self.corners {
            if clipped(&(x..x + tile.width)).is_none() {
                continue;
            }
            // El doble de lo que se ve, para que la curva pueda ocupar la celda entera.
            let twice = |arm: bool, center: Range<i32>, size: i32| {
                if arm {
                    center.start..center.start + 2 * (size - center.start)
                } else {
                    -center.end..center.end
                }
            };
            let wide = twice(corner.right, tile.center_x(), tile.width);
            let tall = twice(corner.down, tile.center_y(), tile.height);
            send(Order::Corner {
                cell: metrics.bounds(origin, &(x..x + tile.width), &(0..tile.height)),
                bounds: metrics.bounds(origin, &(x + wide.start..x + wide.end), &tall),
                corner,
                stroke: metrics.pixels(tile.stroke),
                color: recolor(color),
            });
        }
        for Wave { x, y, color } in &self.waves {
            if let Some(x) = clipped(x) {
                send(Order::Wave {
                    origin: metrics.point(origin, x.start, *y),
                    width: metrics.pixels(x.end - x.start),
                    stroke: metrics.pixels(tile.stroke),
                    color: recolor(*color),
                });
            }
        }
        for Letter { cols, glyph, color } in &self.letters {
            if only.is_some_and(|(only, _)| cols.end <= only.start || cols.start >= only.end) {
                continue;
            }
            let cell = metrics.point(origin, metrics.columns(cols).start, 0);
            send(Order::Glyph {
                origin: cell + point(glyph.x, glyph.y),
                font: glyph.font,
                glyph: glyph.id,
                size: glyph.size,
                emoji: glyph.emoji,
                color: recolor(*color),
            });
        }
    }
}

impl Metrics {
    /// Lo que ocupan unas columnas.
    fn columns(&self, cols: &Range<u16>) -> Range<i32> {
        let at = |col: u16| i32::from(col) * self.tile.width;
        at(cols.start)..at(cols.end)
    }

    fn point(&self, origin: Point<i32>, x: i32, y: i32) -> Point<Pixels> {
        point(self.pixels(origin.x + x), self.pixels(origin.y + y))
    }

    fn bounds(&self, origin: Point<i32>, x: &Range<i32>, y: &Range<i32>) -> Bounds<Pixels> {
        Bounds {
            origin: self.point(origin, x.start, y.start),
            size: size(self.pixels(x.end - x.start), self.pixels(y.end - y.start)),
        }
    }
}

/// Cómo se pinta el cursor. Que no se pinte es no tener ninguno.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CursorLook {
    /// Con su forma.
    Solid(CursorShape),
    /// Sin el foco: solo el borde, tenga la forma que tenga.
    Hollow,
}

/// Lo último que se preparó de un terminal, con todo lo que hace falta para pintarlo.
#[derive(Debug, Clone)]
pub(crate) struct Screen {
    pub metrics: Metrics,
    pub theme: &'static Theme,
    pub letters: Letters,
    pub rows: Vec<Row>,
    /// El cursor, si se ve.
    pub cursor: Option<Cursor>,
    /// La fila y las columnas de la celda en la que está, se vea o no.
    pub cursor_y: u16,
    pub cursor_cols: Range<u16>,
    /// La línea de la primera fila, con la numeración del núcleo.
    pub top_line: u64,
    /// Se está abajo: lo que se ve se mueve con lo que escribe el programa.
    pub is_down: bool,
}

/// Lo que se está componiendo, listo para pintarlo encima de la pantalla.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Overlay {
    /// Solo sus celdas: la primera es la de `cols.start`.
    pub row: Row,
    pub y: u16,
    pub cols: Range<u16>,
    /// La columna del punto de inserción. Puede ser la que sigue a la última.
    pub caret: u16,
    /// Cuántas columnas tiene el terminal.
    pub grid: u16,
}

impl Screen {
    /// Lo que ocupan unas celdas de una fila, con la rejilla en `origin`.
    pub fn cells(&self, origin: Point<i32>, y: u16, cols: &Range<u16>) -> Bounds<Pixels> {
        let origin = self.at_row(origin, i32::from(y));
        let x = self.metrics.columns(cols);
        self.metrics
            .bounds(origin, &x, &(0..self.metrics.tile.height))
    }

    /// Lo que se está componiendo: su fondo tapa lo que hay debajo, y el punto de
    /// inserción, si se ve, es una barra.
    pub fn overlay_orders(
        &self,
        origin: Point<i32>,
        overlay: &Overlay,
        shows_caret: bool,
        send: &mut impl FnMut(Order),
    ) {
        let metrics = &self.metrics;
        let Overlay {
            row,
            y,
            cols,
            caret,
            grid,
        } = overlay;
        send(Order::Quad {
            bounds: self.cells(origin, *y, cols),
            color: Hsla::from(self.theme.terminal.background),
        });
        let start = self.at_row(origin, i32::from(*y));
        let from = metrics.columns(cols).start;
        row.orders(metrics, point(start.x + from, start.y), None, send);
        if shows_caret {
            let edge = metrics.columns(&(*caret..*grid)).start;
            // Detrás de la última columna no hay sitio: se queda dentro.
            let last = metrics.columns(&(0..*grid)).end - metrics.cursor;
            let x = edge.min(last).max(0);
            send(Order::Quad {
                bounds: metrics.bounds(start, &(x..x + metrics.cursor), &(0..metrics.tile.height)),
                color: Hsla::from(self.theme.terminal.cursor),
            });
        }
    }

    /// Los fondos, las formas, las líneas y el texto, con la rejilla en `origin`.
    pub fn orders(&self, origin: Point<i32>, send: &mut impl FnMut(Order)) {
        for (y, row) in (0..).zip(&self.rows) {
            row.orders(&self.metrics, self.at_row(origin, y), None, send);
        }
    }

    /// Unas celdas seleccionadas: su fondo y, encima, lo que hay en ellas otra vez, con el
    /// color que se lee ahí.
    pub fn selected_orders(
        &self,
        origin: Point<i32>,
        y: u16,
        cols: &Range<u16>,
        send: &mut impl FnMut(Order),
    ) {
        let terminal = &self.theme.terminal;
        send(Order::Quad {
            bounds: self.cells(origin, y, cols),
            color: Hsla::from(terminal.selection),
        });
        if let Some(row) = self.rows.get(usize::from(y)) {
            let text = Hsla::from(terminal.selection_text);
            let origin = self.at_row(origin, i32::from(y));
            row.orders(&self.metrics, origin, Some((cols, text)), send);
        }
    }

    /// El subrayado de unas celdas que son parte de un enlace.
    pub fn link_orders(
        &self,
        origin: Point<i32>,
        y: u16,
        cols: &Range<u16>,
        send: &mut impl FnMut(Order),
    ) {
        let metrics = &self.metrics;
        let line = metrics.underline..metrics.underline + metrics.tile.stroke;
        let origin = self.at_row(origin, i32::from(y));
        send(Order::Quad {
            bounds: metrics.bounds(origin, &metrics.columns(cols), &line),
            color: Hsla::from(self.theme.terminal.text),
        });
    }

    /// El tirador de la barra, que ya dice en qué píxeles de la ventana va.
    pub fn thumb_orders(&self, thumb: &Thumb, send: &mut impl FnMut(Order)) {
        let color = if thumb.hot {
            self.theme.text.tertiary
        } else {
            self.theme.border.control
        };
        send(Order::Quad {
            bounds: self.metrics.bounds(Point::default(), &thumb.x, &thumb.y),
            color: Hsla::from(color),
        });
    }

    /// El cursor, que va encima de todo lo demás.
    pub fn cursor_orders(
        &self,
        origin: Point<i32>,
        look: CursorLook,
        send: &mut impl FnMut(Order),
    ) {
        let Some(cursor) = self.cursor else {
            return;
        };
        let metrics = &self.metrics;
        let origin = self.at_row(origin, i32::from(cursor.y));
        let color = Hsla::from(self.theme.terminal.cursor);
        let x = metrics.columns(&self.cursor_cols);
        let height = metrics.tile.height;
        let mut rect = |x: Range<i32>, y: Range<i32>| {
            send(Order::Quad {
                bounds: metrics.bounds(origin, &x, &y),
                color,
            });
        };
        match look {
            CursorLook::Solid(CursorShape::Block) => {
                rect(x, 0..height);
                // El carácter que hay debajo, otra vez y con el color que se lee ahí.
                if let Some(row) = self.rows.get(usize::from(cursor.y)) {
                    let text = Hsla::from(self.theme.terminal.cursor_text);
                    row.orders(metrics, origin, Some((&self.cursor_cols, text)), send);
                }
            }
            CursorLook::Solid(CursorShape::Bar) => {
                rect(x.start..(x.start + metrics.cursor).min(x.end), 0..height);
            }
            CursorLook::Solid(CursorShape::Underline) => {
                rect(x, (height - metrics.cursor).max(0)..height);
            }
            CursorLook::Hollow => {
                let border = metrics.cursor_border;
                let (top, bottom) = (border.min(height), (height - border).max(0));
                rect(x.clone(), 0..top);
                rect(x.clone(), bottom..height);
                if top < bottom {
                    rect(x.start..(x.start + border).min(x.end), top..bottom);
                    rect((x.end - border).max(x.start)..x.end, top..bottom);
                }
            }
        }
    }

    fn at_row(&self, origin: Point<i32>, y: i32) -> Point<i32> {
        point(origin.x, origin.y + y * self.metrics.tile.height)
    }
}

fn painted(Rgb { r, g, b }: Rgb) -> Hsla {
    let [r, g, b] = [r, g, b].map(|value| f32::from(value) / 255.);
    Rgba { r, g, b, a: 1. }.into()
}

#[cfg(test)]
mod tests;
