//! Los colores de la app, en claro y en oscuro: los de `docs/identidad-visual.md`.
//!
//! Cada valor está escrito una sola vez, y los tests de este módulo comparan los de
//! aquí con las tablas del documento. Nada de esto usa GPUI: quien lo pone en la
//! aplicación es `appearance`.

mod syntax;

use tg_vt::{ColorScheme, Palette, Rgb, TerminalColors};

use syntax::SyntaxTones;
pub use syntax::{Syntax, SyntaxStyle};

/// Un color del tema.
///
/// Se le da tal cual a los métodos de estilo de GPUI: `div().bg(theme.surface.panel)`.
/// Para lo demás se convierte con `into()`, en [`Rgb`] o en `gpui::Hsla`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Tone(Rgb);

impl Tone {
    /// El de `0xRRGGBB`.
    const fn hex(value: u32) -> Self {
        let [_, r, g, b] = value.to_be_bytes();
        Self(Rgb::new(r, g, b))
    }
}

impl From<Tone> for Rgb {
    fn from(tone: Tone) -> Self {
        tone.0
    }
}

/// El tema: todos los colores de la app, por lo que significan.
///
/// Una vista lo pide con `Theme::of`, y no escribe ningún color a mano:
///
/// ```no_run
/// # use gpui::{App, IntoElement, Styled, div};
/// # use tg_ui::Theme;
/// fn row(cx: &App) -> impl IntoElement + use<> {
///     let theme = Theme::of(cx);
///     div().bg(theme.surface.hover).text_color(theme.text.primary)
/// }
/// ```
///
/// Los nombres son los del documento, con un nivel por grupo: `accent.line` es
/// `theme.accent.line`, y `text.on_accent.secondary`,
/// `theme.text.on_accent_secondary`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Theme {
    /// Si es el claro o el oscuro.
    pub scheme: ColorScheme,
    /// Los fondos.
    pub surface: Surface,
    /// Los bordes.
    pub border: Border,
    /// El texto.
    pub text: Text,
    /// El granate, el único acento.
    pub accent: Accent,
    /// La fila seleccionada de una lista.
    pub selection: Selection,
    /// El foco del teclado.
    pub focus: Focus,
    /// Los avisos que no son de una sesión. Van siempre con icono y texto.
    pub status: Status,
    /// El terminal.
    pub terminal: Terminal,
    /// El editor, que pinta sobre `surface.base`.
    pub editor: Editor,
    /// El diff.
    pub diff: Diff,
    /// El resaltado de sintaxis.
    pub syntax: Syntax,
    /// Las gráficas.
    pub chart: Chart,
}

/// Los fondos, de más atrás a más delante.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Surface {
    /// La base: el fondo de la ventana, del terminal y del editor.
    pub base: Tone,
    /// Los paneles.
    pub panel: Tone,
    /// La fila bajo el cursor.
    pub hover: Tone,
}

/// Los bordes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Border {
    /// Un separador. No tiene contraste para decir dónde hay un control.
    pub separator: Tone,
    /// El borde de un control: un campo, una casilla.
    pub control: Tone,
}

/// El texto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Text {
    /// El normal.
    pub primary: Tone,
    /// El secundario.
    pub secondary: Tone,
    /// El terciario: nada que haya que leer para decidir. Nunca sobre `accent.fill`.
    pub tertiary: Tone,
    /// El normal y los iconos, sobre `accent.fill`.
    pub on_accent: Tone,
    /// El secundario, sobre `accent.fill`.
    pub on_accent_secondary: Tone,
}

/// El granate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Accent {
    /// El relleno de la selección con foco. En el oscuro casi no se distingue de la
    /// base: lleva además una barra de `accent.line`.
    pub fill: Tone,
    /// Lo fino: la barra de la selección con foco, el anillo de atención y el icono
    /// de «necesita respuesta». En el oscuro no vale para texto.
    pub line: Tone,
}

/// La fila seleccionada de una lista.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    /// Su barra cuando la lista no tiene el foco.
    pub bar_unfocused: Tone,
}

/// El foco del teclado.
///
/// Una vista pinta el anillo ella misma, con [`INDICATOR`](crate::sizes::INDICATOR) y
/// [`FOCUS_RING_GAP`](crate::sizes::FOCUS_RING_GAP), y a un control de GPUI Kit le apaga
/// el suyo con `focus_ring(false)`: en los que no tienen borde no se ve lo bastante.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Focus {
    /// El anillo.
    pub ring: Tone,
}

/// Los avisos que no son de una sesión.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    /// Éxito.
    pub success: Tone,
    /// Aviso.
    pub warning: Tone,
    /// Error.
    pub error: Tone,
    /// Información.
    pub info: Tone,
}

/// El terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Terminal {
    /// El fondo.
    pub background: Tone,
    /// El texto sin color.
    pub text: Tone,
    /// El cursor de bloque.
    pub cursor: Tone,
    /// El carácter bajo el cursor de bloque.
    pub cursor_text: Tone,
    /// El fondo de la selección.
    pub selection: Tone,
    /// El texto seleccionado, tenga el color que tenga.
    pub selection_text: Tone,
    /// Los 16 colores de ANSI, en el orden de sus índices.
    pub ansi: [Tone; 16],
}

/// El editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Editor {
    /// La línea activa. No se resalta mientras haya una selección.
    pub active_line: Tone,
    /// El fondo de la selección. El texto conserva sus colores.
    pub selection: Tone,
}

/// El diff.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Diff {
    /// El fondo de una línea añadida.
    pub added_line: Tone,
    /// El de una línea quitada.
    pub removed_line: Tone,
    /// El de una palabra añadida.
    pub added_word: Tone,
    /// El de una palabra quitada.
    pub removed_word: Tone,
    /// La marca de añadido en el margen, que lleva además un `+`.
    pub added_mark: Tone,
    /// La de quitado, que lleva además un `-`.
    pub removed_mark: Tone,
    /// La de cambiado.
    pub changed_mark: Tone,
}

/// Las gráficas. Van sobre `surface.base` o `surface.panel`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chart {
    /// Los colores de las series, en orden fijo.
    pub series: [Tone; 6],
    /// La escala del mapa de calor, de menos a más.
    pub heat: [Tone; 5],
    /// Una celda del mapa de calor sin actividad.
    pub heat_empty: Tone,
}

/// Los valores de un modo. Lo que es igual a otra cosa por definición no está: lo
/// pone [`Theme::new`].
struct Tones {
    base: Tone,
    panel: Tone,
    hover: Tone,
    separator: Tone,
    control: Tone,
    text: Tone,
    secondary: Tone,
    tertiary: Tone,
    on_accent: Tone,
    on_accent_secondary: Tone,
    line: Tone,
    ansi: [Tone; 16],
    syntax: SyntaxTones,
    editor_selection: Tone,
    added_line: Tone,
    removed_line: Tone,
    added_word: Tone,
    removed_word: Tone,
    series: [Tone; 6],
    heat: [Tone; 5],
}

/// El granate que eligió el usuario, el mismo en los dos modos.
const GARNET: Tone = Tone::hex(0x43141B);

static DARK: Theme = {
    let text = Tone::hex(0xEFE7D8);
    let secondary = Tone::hex(0xADA596);
    let line = Tone::hex(0xB8405A);
    Theme::new(
        ColorScheme::Dark,
        Tones {
            base: Tone::hex(0x0A0909),
            panel: Tone::hex(0x121010),
            hover: Tone::hex(0x1C1918),
            separator: Tone::hex(0x2C2725),
            control: Tone::hex(0x6E675C),
            text,
            secondary,
            tertiary: Tone::hex(0x8D877B),
            on_accent: text,
            on_accent_secondary: secondary,
            line,
            ansi: [
                Tone::hex(0x36302D),
                Tone::hex(0xD0655B),
                Tone::hex(0x93AA74),
                Tone::hex(0xCCA055),
                Tone::hex(0x7B9BC0),
                Tone::hex(0xC185A8),
                Tone::hex(0x78ADA4),
                Tone::hex(0xCDC4B4),
                Tone::hex(0x8D877B),
                Tone::hex(0xEB8A7E),
                Tone::hex(0xB4CA92),
                Tone::hex(0xEAC57E),
                Tone::hex(0xA3BEDD),
                Tone::hex(0xDDA6C6),
                Tone::hex(0x9CCEC4),
                Tone::hex(0xF6F0E4),
            ],
            syntax: SyntaxTones {
                text,
                secondary,
                comment: Tone::hex(0x9A9488),
                property: Tone::hex(0xD8CBB3),
                rose: Tone::hex(0xD9899B),
                sage: Tone::hex(0xA3B77F),
                ochre: Tone::hex(0xD4A75E),
                blue: Tone::hex(0x8FAED2),
                teal: Tone::hex(0x84BBB1),
                mauve: Tone::hex(0xC99BC0),
                terracotta: Tone::hex(0xE0937F),
            },
            editor_selection: GARNET,
            added_line: Tone::hex(0x18251A),
            removed_line: Tone::hex(0x2B1517),
            added_word: Tone::hex(0x1F3019),
            removed_word: Tone::hex(0x3A1B1A),
            series: [
                line,
                Tone::hex(0x2D94BD),
                Tone::hex(0xC08C30),
                Tone::hex(0x7C7FDC),
                Tone::hex(0x7FA650),
                Tone::hex(0xB06CC0),
            ],
            heat: [
                Tone::hex(0x7C2C40),
                Tone::hex(0x9C3650),
                line,
                Tone::hex(0xD26B82),
                Tone::hex(0xEA9DAE),
            ],
        },
    )
};

static LIGHT: Theme = {
    let base = Tone::hex(0xE6DCC8);
    let text = Tone::hex(0x1B1716);
    let secondary = Tone::hex(0x4A433A);
    let tertiary = Tone::hex(0x564E44);
    let green = Tone::hex(0x3F5925);
    let yellow = Tone::hex(0x6E4C0E);
    let blue = Tone::hex(0x2A4E78);
    let cyan = Tone::hex(0x1A5852);
    Theme::new(
        ColorScheme::Light,
        Tones {
            base,
            panel: Tone::hex(0xDCD1BA),
            hover: Tone::hex(0xD1C5AC),
            separator: Tone::hex(0xBFB299),
            control: Tone::hex(0x746A5B),
            text,
            secondary,
            tertiary,
            on_accent: base,
            on_accent_secondary: Tone::hex(0xBFB09A),
            line: GARNET,
            ansi: [
                text,
                Tone::hex(0x962C23),
                green,
                yellow,
                blue,
                Tone::hex(0x7A3162),
                cyan,
                Tone::hex(0x4F483E),
                Tone::hex(0x645C50),
                Tone::hex(0xA43426),
                Tone::hex(0x4A6828),
                Tone::hex(0x7C570F),
                Tone::hex(0x32609A),
                Tone::hex(0x8C3E76),
                Tone::hex(0x1E6862),
                Tone::hex(0x2E2824),
            ],
            syntax: SyntaxTones {
                text,
                secondary,
                comment: tertiary,
                property: Tone::hex(0x3A332D),
                rose: Tone::hex(0x8A2A44),
                sage: green,
                ochre: yellow,
                blue,
                teal: cyan,
                mauve: Tone::hex(0x6E3566),
                terracotta: Tone::hex(0x8A3221),
            },
            editor_selection: Tone::hex(0xD6C8B7),
            added_line: Tone::hex(0xD6D9B6),
            removed_line: Tone::hex(0xE8CBBB),
            added_word: Tone::hex(0xCDD3A9),
            removed_word: Tone::hex(0xE4C0AF),
            series: [
                Tone::hex(0x8E2A3F),
                Tone::hex(0x00739A),
                Tone::hex(0x956412),
                Tone::hex(0x5A5BB0),
                Tone::hex(0x4F7A2A),
                Tone::hex(0x8A4598),
            ],
            heat: [
                Tone::hex(0xB8807F),
                Tone::hex(0xA0606A),
                Tone::hex(0x84404F),
                Tone::hex(0x66263A),
                GARNET,
            ],
        },
    )
};

impl Theme {
    /// El claro o el oscuro.
    pub fn for_scheme(scheme: ColorScheme) -> &'static Self {
        match scheme {
            ColorScheme::Light => &LIGHT,
            ColorScheme::Dark => &DARK,
        }
    }

    /// Lo que necesita el núcleo, para contestar a los programas que preguntan los
    /// colores: los del terminal, con los índices del 16 al 255 de xterm.
    pub fn for_core(&self) -> tg_core::Theme {
        tg_core::Theme {
            scheme: self.scheme,
            colors: TerminalColors {
                foreground: self.terminal.text.into(),
                background: self.terminal.background.into(),
                cursor: self.terminal.cursor.into(),
                palette: Palette::xterm(self.terminal.ansi.map(Rgb::from)),
            },
        }
    }

    const fn new(scheme: ColorScheme, tones: Tones) -> Self {
        let status = Status {
            success: tones.ansi[2],
            warning: tones.ansi[3],
            error: tones.ansi[1],
            info: tones.ansi[4],
        };
        Self {
            scheme,
            surface: Surface {
                base: tones.base,
                panel: tones.panel,
                hover: tones.hover,
            },
            border: Border {
                separator: tones.separator,
                control: tones.control,
            },
            text: Text {
                primary: tones.text,
                secondary: tones.secondary,
                tertiary: tones.tertiary,
                on_accent: tones.on_accent,
                on_accent_secondary: tones.on_accent_secondary,
            },
            accent: Accent {
                fill: GARNET,
                line: tones.line,
            },
            selection: Selection {
                bar_unfocused: tones.tertiary,
            },
            focus: Focus { ring: tones.line },
            status,
            terminal: Terminal {
                background: tones.base,
                text: tones.text,
                cursor: tones.text,
                cursor_text: tones.base,
                selection: GARNET,
                selection_text: tones.on_accent,
                ansi: tones.ansi,
            },
            editor: Editor {
                active_line: tones.hover,
                selection: tones.editor_selection,
            },
            diff: Diff {
                added_line: tones.added_line,
                removed_line: tones.removed_line,
                added_word: tones.added_word,
                removed_word: tones.removed_word,
                added_mark: status.success,
                removed_mark: status.error,
                changed_mark: status.warning,
            },
            syntax: Syntax::new(tones.syntax),
            chart: Chart {
                series: tones.series,
                heat: tones.heat,
                heat_empty: tones.hover,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_nucleo_recibe_los_colores_del_terminal() {
        for scheme in [ColorScheme::Dark, ColorScheme::Light] {
            let theme = Theme::for_scheme(scheme);
            let core = theme.for_core();
            assert_eq!(core.scheme, scheme);
            assert_eq!(core.colors.background, theme.surface.base.into());
            assert_eq!(core.colors.foreground, theme.text.primary.into());
            assert_eq!(core.colors.cursor, theme.terminal.cursor.into());
            let palette = core.colors.palette;
            assert_eq!(palette.colors()[..16], theme.terminal.ansi.map(Rgb::from));
            // Los de xterm, iguales en los dos modos.
            for (index, value) in [
                (16, 0x000000),
                (67, 0x5F87AF),
                (196, 0xFF0000),
                (231, 0xFFFFFF),
                (232, 0x080808),
                (255, 0xEEEEEE),
            ] {
                assert_eq!(palette[index], Tone::hex(value).into(), "{index}");
            }
        }
    }
}
