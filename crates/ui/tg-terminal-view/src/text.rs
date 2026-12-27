//! Los glifos del texto, celda a celda.
//!
//! El sistema da forma a lo que hay en cada celda por separado, y lo que contesta se
//! guarda. En una rejilla es lo que toca: el núcleo ya junta en una celda todo lo que va
//! unido (un acento, un emoji de varias piezas), y nada de lo que hay al lado puede
//! cambiarla ni moverla, ni una ligadura ni un carácter que sale de otra fuente. Y es lo
//! que hace que pintar sea barato: preguntárselo en cada fila costaba más que todo lo
//! demás.
//!
//! Los caracteres van en el orden en el que los escribe el programa, también los de las
//! lenguas que se leen de derecha a izquierda, y los de una que enlaza las letras, como
//! el árabe, salen sueltos.

use std::collections::HashMap;

use gpui::{FontId, GlyphId, Hsla, Pixels, ShapedRun, SharedString, TextRun, WindowTextSystem};

use crate::metrics::Metrics;

/// Un glifo. Lo que mide está en píxeles de GPUI.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Glyph {
    /// Desde el principio de su celda.
    pub x: Pixels,
    /// Desde arriba de su celda hasta donde se apoya.
    pub y: Pixels,
    pub font: FontId,
    pub id: GlyphId,
    pub size: Pixels,
    /// Lleva sus propios colores.
    pub emoji: bool,
}

/// Lo que cambia los glifos de un mismo texto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Style {
    pub bold: bool,
    pub italic: bool,
    /// Ocupa dos columnas.
    pub wide: bool,
}

/// Los glifos de cada celda distinta que se ha visto, con las medidas de la rejilla. Si
/// cambian, hay que empezar otra vez.
#[derive(Debug, Clone, Default)]
pub(crate) struct Letters {
    /// Por estilo y por lo que lleva escrito la celda.
    known: [HashMap<String, Vec<Glyph>>; 8],
    count: usize,
}

impl Letters {
    /// Las celdas distintas que se guardan. Al llegar aquí se tiran todas, para que un
    /// programa que escriba de todo no llene la memoria. En una pantalla suele haber
    /// menos de doscientas.
    const LIMIT: usize = 8192;

    pub fn get(
        &mut self,
        written: &str,
        style: Style,
        metrics: &Metrics,
        text: &WindowTextSystem,
    ) -> &[Glyph] {
        if self.count >= Self::LIMIT {
            *self = Self::default();
        }
        let Style { bold, italic, wide } = style;
        let index = usize::from(bold) + 2 * usize::from(italic) + 4 * usize::from(wide);
        let known = &mut self.known[index];
        // En dos pasos para no copiar el texto de los que ya están, que son casi todos.
        if !known.contains_key(written) {
            self.count += 1;
            known.insert(written.to_owned(), shape(written, style, metrics, text));
        }
        known.get(written).map_or(&[], Vec::as_slice)
    }
}

/// Pide los glifos de una celda y los pone en su sitio.
fn shape(written: &str, style: Style, metrics: &Metrics, text: &WindowTextSystem) -> Vec<Glyph> {
    let run = TextRun {
        len: written.len(),
        font: metrics.font(style.bold, style.italic, style.wide).clone(),
        // El color se pone al pintar.
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let written = SharedString::from(written.to_owned());
    let layout = text.layout_line(written, metrics.font_size, &[run], None);

    // Lo que es más ancho que su sitio y sale de otra fuente, como los emoji, se encoge
    // hasta que cabe: si no, taparía lo de al lado. La letra propia no, que solo se pasa
    // por el redondeo. Por eso lo que mide como ella tampoco: puede ser ella con un acento
    // ajeno, o una variante suya que GPUI ya no sabe de qué familia es.
    let cols = if style.wide { 2 } else { 1 };
    let room = metrics.pixels(metrics.tile.width * cols);
    let own = metrics.advance(style.bold, style.italic, text) * cols as f32;
    let too_wide = metrics.device(layout.width - room.max(own)) > 0;
    let foreign = |run: &ShapedRun| !metrics.has_font(run.font_id, text);
    let scale = if too_wide && layout.runs.iter().any(foreign) {
        room / layout.width
    } else {
        1.
    };
    // Lo que es más estrecho va en el centro.
    let left = ((room - layout.width) / 2.).max(Pixels::ZERO);
    let baseline = metrics.pixels(metrics.baseline);
    let glyphs = layout.runs.iter().flat_map(|run| {
        run.glyphs.iter().map(|glyph| Glyph {
            x: left + glyph.position.x * scale,
            y: baseline + glyph.position.y * scale,
            font: run.font_id,
            id: glyph.id,
            size: metrics.font_size * scale,
            emoji: glyph.is_emoji,
        })
    });
    glyphs.collect()
}

#[cfg(test)]
mod tests;
