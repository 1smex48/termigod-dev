//! La letra y lo que mide una celda.

use gpui::{
    Font, FontFeatures, FontId, FontStyle, FontWeight, Pixels, SharedString, Size, TextSystem,
    WindowTextSystem, font, underline_y_offset,
};
use tg_ui::sizes;
use tg_vt::{CellPixels, GridSize};

use crate::shapes::Tile;

/// La letra de la rejilla y sus medidas, en píxeles del dispositivo.
///
/// Son enteros a propósito: todas las celdas miden lo mismo, cada una empieza donde
/// acaba la anterior y no hay rendijas que rellenar.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Metrics {
    /// La normal, la negrita, la cursiva y la negrita cursiva, y las cuatro otra vez para
    /// lo que ocupa dos columnas, que tiene otras de reserva.
    fonts: [Font; 8],
    /// Lo que GPUI ha encontrado para cada una. Cambia si se añaden fuentes después.
    ids: [FontId; 8],
    pub font_size: Pixels,
    pub scale: f32,
    /// La celda, con el grosor de una línea.
    pub tile: Tile,
    /// Desde arriba de la celda hasta donde se apoya el texto.
    pub baseline: i32,
    /// Dónde empiezan las líneas, desde arriba de la celda.
    pub underline: i32,
    pub strike: i32,
    /// El grosor del cursor de barra y del de raya.
    pub cursor: i32,
    /// El del cursor hueco.
    pub cursor_border: i32,
}

impl Metrics {
    /// `family` es la del ajuste. Si no está instalada se usa `fallback`: con una que no
    /// existe, GPUI pone la primera que encuentre, y no será de ancho fijo.
    pub fn new(
        text: &WindowTextSystem,
        family: &str,
        fallback: SharedString,
        font_size: Pixels,
        scale: f32,
    ) -> Self {
        let family = SharedString::from(family.to_owned());
        let family = if is_installed(text, &grid_font(family.clone(), false)) {
            family
        } else {
            fallback
        };
        let styled = |weight, style, wide| Font {
            weight,
            style,
            ..grid_font(family.clone(), wide)
        };
        let fonts = [
            styled(FontWeight::NORMAL, FontStyle::Normal, false),
            styled(FontWeight::BOLD, FontStyle::Normal, false),
            styled(FontWeight::NORMAL, FontStyle::Italic, false),
            styled(FontWeight::BOLD, FontStyle::Italic, false),
            styled(FontWeight::NORMAL, FontStyle::Normal, true),
            styled(FontWeight::BOLD, FontStyle::Normal, true),
            styled(FontWeight::NORMAL, FontStyle::Italic, true),
            styled(FontWeight::BOLD, FontStyle::Italic, true),
        ];
        let ids = fonts.each_ref().map(|font| text.resolve_font(font));

        let device = |length: Pixels| (f32::from(length) * scale).round() as i32;
        let height = device(font_size * sizes::TERMINAL_CELL_HEIGHT).max(1);
        // El grosor crece con la letra, como el de sus trazos.
        let relative = font_size / sizes::TERMINAL_FONT_SIZE;
        let stroke = device(sizes::SEPARATOR * relative).max(1);
        let line_height = Pixels::from(height as f32 / scale);
        let ascent = text.ascent(ids[0], font_size);
        // GPUI lo da negativo, y `TextSystem::baseline_offset` lo resta como si no lo fuera:
        // dejaría el texto más abajo de su sitio.
        let descent = text.descent(ids[0], font_size).abs();
        let baseline = (line_height - ascent - descent) / 2. + ascent;
        let strike = baseline - text.x_height(ids[0], font_size) / 2.;
        // Una letra más alta que la celda no saca las líneas de ella.
        let inside = |y: Pixels| device(y).clamp(0, (height - stroke).max(0));
        Self {
            ids,
            font_size,
            scale,
            tile: Tile {
                width: device(text.layout_width(ids[0], font_size, 'm')).max(1),
                height,
                stroke,
            },
            baseline: device(baseline),
            underline: inside(underline_y_offset(line_height, ascent, descent)),
            strike: inside(strike - Pixels::from(stroke as f32 / scale) / 2.),
            cursor: device(sizes::INDICATOR).max(1),
            cursor_border: device(sizes::SEPARATOR).max(1),
            fonts,
        }
    }

    pub fn font(&self, bold: bool, italic: bool, wide: bool) -> &Font {
        &self.fonts[Self::variant(bold, italic) + 4 * usize::from(wide)]
    }

    /// Lo que avanza una letra de la rejilla, sin redondear.
    pub fn advance(&self, bold: bool, italic: bool, text: &WindowTextSystem) -> Pixels {
        let id = self.ids[Self::variant(bold, italic)];
        text.layout_width(id, self.font_size, 'm')
    }

    fn variant(bold: bool, italic: bool) -> usize {
        usize::from(bold) + 2 * usize::from(italic)
    }

    /// Si una fuente es la de la rejilla o una de sus variantes. Las demás las pone el
    /// sistema para lo que falta en ella.
    ///
    /// No basta con mirar el número. Cuando otra parte de la app pide la misma familia de
    /// otra forma, por ejemplo con las ligaduras puestas, GPUI cambia en Windows y en macOS
    /// el número con el que salen sus letras desde entonces, también las de aquí.
    pub fn has_font(&self, id: FontId, text: &TextSystem) -> bool {
        let own = |font: Font| font.family.eq_ignore_ascii_case(&self.fonts[0].family);
        self.ids.contains(&id) || text.get_font_for_id(id).is_some_and(own)
    }

    /// De píxeles del dispositivo a los de GPUI.
    pub fn pixels(&self, device: i32) -> Pixels {
        Pixels::from(device as f32 / self.scale)
    }

    /// De píxeles de GPUI a los del dispositivo, al más cercano.
    pub fn device(&self, length: Pixels) -> i32 {
        (f32::from(length) * self.scale).round() as i32
    }

    /// Las columnas y las filas que caben en `available`, y lo que mide una celda.
    /// `None` si no cabe ni una.
    pub fn grid(&self, available: Size<Pixels>) -> Option<(GridSize, CellPixels)> {
        let count = |length: Pixels, cell: i32| {
            // Al píxel, como se pinta: la mitad de un píxel no es una columna menos.
            let cells = (f32::from(length) * self.scale).round() as i64 / i64::from(cell);
            u16::try_from(cells.max(0)).unwrap_or(u16::MAX)
        };
        let Tile { width, height, .. } = self.tile;
        let size = GridSize::new(
            count(available.width, width),
            count(available.height, height),
        );
        let pixels = |length: i32| u16::try_from(length).unwrap_or(u16::MAX);
        let cell = CellPixels::new(pixels(width), pixels(height));
        size.ok().zip(cell.ok())
    }
}

/// Con las ligaduras apagadas (`docs/identidad-visual.md`, punto 3): en un terminal, lo
/// que se ve es lo que se escribe.
///
/// Lo que no tenga sale de otras, y de cuáles depende de si ocupa dos columnas.
fn grid_font(family: SharedString, wide: bool) -> Font {
    Font {
        features: FontFeatures::disable_ligatures(),
        fallbacks: tg_ui::terminal_fallbacks(wide),
        ..font(family)
    }
}

/// Si la letra es la que se pide y no otra que GPUI pone en su lugar.
///
/// No se busca en la lista de fuentes instaladas: Windows las da con el nombre
/// traducido, y pedirla tarda más.
fn is_installed(text: &TextSystem, font: &Font) -> bool {
    // GPUI solo recuerda aquí las que ha encontrado con su nombre.
    text.get_font_for_id(text.resolve_font(font))
        .is_some_and(|found| found.family == font.family)
}

#[cfg(test)]
mod tests;
