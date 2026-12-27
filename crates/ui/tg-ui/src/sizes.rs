//! Las medidas: radios, textos, altos y márgenes, a escala 100 %
//! (`docs/identidad-visual.md`, punto 8).
//!
//! GPUI escala los píxeles de aquí con la pantalla.

use gpui::{FontWeight, Pixels, px};

/// Paneles, dock, barras, terminal y editor.
pub const RADIUS_NONE: Pixels = px(0.);
/// Botones, campos, pestañas, filas resaltadas y tooltips.
pub const RADIUS_CONTROL: Pixels = px(4.);
/// Menús, desplegables, diálogos, notificaciones y tarjetas.
pub const RADIUS_OVERLAY: Pixels = px(8.);

/// El radio de lo que es redondo a propósito: la mitad del lado.
pub fn radius_full(side: Pixels) -> Pixels {
    side / 2.
}

/// El tamaño base. No es el del texto: los controles de GPUI Kit se miden con él.
pub const REM: Pixels = px(16.);

/// El tamaño de un texto.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextSize {
    /// El de la letra.
    pub size: Pixels,
    /// La interlínea.
    pub line_height: Pixels,
    /// El peso.
    pub weight: FontWeight,
}

impl TextSize {
    const fn new(size: f32, line_height: f32, weight: FontWeight) -> Self {
        Self {
            size: px(size),
            line_height: px(line_height),
            weight,
        }
    }
}

/// El texto de la interfaz.
pub const TEXT: TextSize = TextSize::new(14., 20., FontWeight::NORMAL);
/// Las horas y las etiquetas secundarias.
pub const TEXT_SMALL: TextSize = TextSize::new(12., 16., FontWeight::NORMAL);
/// Los títulos de sección.
pub const TEXT_HEADING: TextSize = TextSize::new(16., 24., FontWeight::SEMIBOLD);
/// Las cifras grandes del panel de consumo, que van con cifras de ancho fijo.
pub const TEXT_FIGURE: TextSize = TextSize::new(28., 32., FontWeight::SEMIBOLD);
/// El texto del editor.
pub const TEXT_EDITOR: TextSize = TextSize::new(14., 20., FontWeight::NORMAL);
/// La letra del terminal, si el ajuste no dice otra.
pub const TERMINAL_FONT_SIZE: Pixels = px(14.);
/// El alto de una celda del terminal, en veces el tamaño de su letra. Después se
/// redondea al píxel de la pantalla.
pub const TERMINAL_CELL_HEIGHT: f32 = 1.2;

/// El alto de la barra de título, las pestañas y las cabeceras de panel.
pub const BAR_HEIGHT: Pixels = px(32.);
/// El alto de la barra de estado.
pub const STATUS_BAR_HEIGHT: Pixels = px(24.);
/// El alto de una fila de una línea, en listas y menús.
pub const ROW_HEIGHT: Pixels = px(28.);
/// Su margen interior, arriba y abajo.
pub const ROW_PADDING_Y: Pixels = px(4.);
/// Su margen interior, a los lados.
pub const ROW_PADDING_X: Pixels = px(8.);
/// El alto de una fila de sesión, de dos líneas.
pub const SESSION_ROW_HEIGHT: Pixels = px(48.);
/// Su margen interior, arriba y abajo.
pub const SESSION_ROW_PADDING_Y: Pixels = px(6.);
/// El alto de la línea de su título.
pub const SESSION_TITLE_HEIGHT: Pixels = px(20.);
/// El alto de su línea de estado.
pub const SESSION_STATUS_HEIGHT: Pixels = px(16.);

/// El alto de un control normal.
pub const CONTROL: Pixels = px(32.);
/// El de uno pequeño.
pub const CONTROL_SMALL: Pixels = px(24.);
/// El de uno muy pequeño.
pub const CONTROL_TINY: Pixels = px(20.);

/// Los espacios que hay para separar cosas. Son los de `gap_0p5`, `gap_1`, `gap_2`,
/// `gap_3`, `gap_4`, `gap_6` y `gap_8` de GPUI.
pub const SPACES: [Pixels; 7] = [px(2.), px(4.), px(8.), px(12.), px(16.), px(24.), px(32.)];
/// El margen interior de un panel.
pub const PANEL_PADDING: Pixels = px(12.);
/// El margen interior del terminal, a los lados.
pub const TERMINAL_PADDING_X: Pixels = px(8.);
/// El margen interior del terminal, arriba y abajo.
pub const TERMINAL_PADDING_Y: Pixels = px(4.);

/// El ancho de la barra lateral, de serie.
pub const SIDEBAR_WIDTH: Pixels = px(260.);
/// Lo mínimo a lo que se puede estrechar.
pub const SIDEBAR_MIN_WIDTH: Pixels = px(200.);
/// Lo máximo a lo que se puede ensanchar.
pub const SIDEBAR_MAX_WIDTH: Pixels = px(480.);
/// El grosor de un separador.
pub const SEPARATOR: Pixels = px(1.);
/// El ancho de la zona desde la que se arrastra.
pub const SEPARATOR_GRIP: Pixels = px(6.);

/// El grosor del anillo de foco y de las barras de selección.
pub const INDICATOR: Pixels = px(2.);
/// Lo que se separa el anillo de foco del control.
pub const FOCUS_RING_GAP: Pixels = px(1.);
/// El lado de cada uno de los tres puntos de «trabajando».
pub const WORKING_DOT: Pixels = px(4.);
/// El lado del punto que lleva al final la fila de una sesión que necesita respuesta.
pub const ATTENTION_DOT: Pixels = px(6.);

/// El lado de un icono.
pub const ICON: Pixels = px(16.);
/// El de los de la barra de estado y la línea de estado de las sesiones.
pub const ICON_SMALL: Pixels = px(14.);
/// El lado mínimo de lo que se puede pulsar.
pub const HIT_AREA: Pixels = px(24.);
