//! Con qué tamaño nace un terminal.

use gpui::{App, Pixels, Size, Window, font, px, size};
use gpui_component::ActiveTheme as _;
use tg_settings::FontSettings;
use tg_ui::sizes;
use tg_vt::{CellPixels, GridSize};

/// Las columnas y las filas que caben en un panel que mide `area`, y lo que mide una
/// celda. `None` si no cabe ni una.
///
/// Es la misma cuenta que hace [`TerminalView`](tg_terminal_view::TerminalView) al
/// pintarse, que no la da hecha: hace falta antes, para que el programa nazca ya con su
/// tamaño y no se lo cambien nada más empezar. Que las dos dan lo mismo lo miran los
/// tests, y si un día no lo dieran, manda la de la vista.
pub(crate) fn measure(
    area: Size<Pixels>,
    settings: &FontSettings,
    window: &Window,
    cx: &App,
) -> Option<(GridSize, CellPixels)> {
    let text = window.text_system();
    let asked = font(settings.family.as_str().to_owned());
    let id = text.resolve_font(&asked);
    let installed = (text.get_font_for_id(id)).is_some_and(|found| found.family == asked.family);
    let id = if installed {
        id
    } else {
        text.resolve_font(&font(cx.theme().mono_font_family.clone()))
    };

    let scale = window.scale_factor();
    let font_size = px(settings.size.get());
    let device = |length: Pixels| (f32::from(length) * scale).round() as i64;
    let width = device(text.layout_width(id, font_size, 'm')).max(1);
    let height = device(font_size * sizes::TERMINAL_CELL_HEIGHT).max(1);

    let inside = size(
        area.width - sizes::TERMINAL_PADDING_X * 2.,
        area.height - sizes::TERMINAL_PADDING_Y * 2.,
    );
    let small = |number: i64| u16::try_from(number.max(0)).unwrap_or(u16::MAX);
    let grid = GridSize::new(
        small(device(inside.width) / width),
        small(device(inside.height) / height),
    );
    let cell = CellPixels::new(small(width), small(height));
    grid.ok().zip(cell.ok())
}
