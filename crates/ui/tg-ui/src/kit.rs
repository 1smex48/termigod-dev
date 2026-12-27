//! El tema de GPUI Kit, sacado del nuestro para que sus componentes salgan con nuestros
//! colores, radios y tamaños.
//!
//! El kit tiene más campos que tokens el documento: los que no tienen un equivalente
//! claro, con lo que llevan y por qué, están en `docs/decisions/0011-tg-ui.md`.

use std::rc::Rc;

use gpui::{App, Hsla};
use gpui_component::highlighter::{HighlightThemeStyle, SyntaxColors};
use gpui_component::input::CursorBlink;
use gpui_component::{ThemeColor, ThemeConfig, ThemeMode};
use serde_json::{Map, Value, json};
use tg_vt::ColorScheme;

use crate::theme::Syntax;
use crate::{Theme, Tone, motion, sizes};

/// Pone el tema en GPUI Kit y repinta todas las ventanas.
pub(crate) fn install(theme: &Theme, cursor_blink: CursorBlink, cx: &mut App) {
    let mut config = ThemeConfig::default();
    (config.name, config.mode) = match theme.scheme {
        ColorScheme::Light => ("Termigod claro".into(), ThemeMode::Light),
        ColorScheme::Dark => ("Termigod oscuro".into(), ThemeMode::Dark),
    };
    config.highlight = highlight(theme);
    let config = Rc::new(config);

    gpui_component::Theme::update(cx, |kit| {
        // Cambia de modo sin que el kit vuelva a cargar el suyo. Los colores no van en
        // la configuración: leyéndolos de ahí, el kit rebaja algunos.
        kit.apply_config(&config);
        kit.colors = colors(theme);
        // El kit guarda cada color dos veces.
        kit.tokens = kit.colors.into();

        kit.font_size = sizes::REM;
        kit.mono_font_size = sizes::TEXT_EDITOR.size;
        kit.radius = sizes::RADIUS_CONTROL;
        kit.radius_lg = sizes::RADIUS_OVERLAY;
        kit.window_radius = sizes::RADIUS_NONE;
        // La de los botones y los campos. Los menús, los diálogos y las notificaciones
        // ponen la suya sin mirar esto.
        kit.shadow = false;

        kit.motion.duration_instant = motion::DURATION_INSTANT;
        kit.motion.duration_fast = motion::DURATION_FAST;
        kit.motion.duration_normal = motion::DURATION_NORMAL;
        kit.motion.duration_slow = motion::DURATION_SLOW;
        kit.motion.distance_short = gpui::rems(motion::DISTANCE_SHORT / sizes::REM);
        kit.motion.distance_medium = gpui::rems(motion::DISTANCE_MEDIUM / sizes::REM);
        // Las curvas son ya las del kit. El muelle de serie se pasa del destino.
        kit.motion.spring_move = kit.motion.spring_move.with_damping(1.);

        kit.cursor_blink = cursor_blink;
    });
}

/// Da a cada campo el color de su línea.
macro_rules! paint {
    ($colors:ident, $($color:expr => $($field:ident)+;)+) => {
        $(
            let color: Hsla = $color.into();
            $($colors.$field = color;)+
        )+
    };
}

fn colors(theme: &Theme) -> ThemeColor {
    let Theme {
        surface,
        border,
        text,
        accent,
        status,
        chart,
        ..
    } = theme;
    let ansi = &theme.terminal.ansi;
    let faint = |tone: Tone, alpha: f32| Hsla::from(tone).alpha(alpha);
    // Cuánto se nota el granate de línea en la fila activa de una lista o de una tabla del
    // kit, que no cambian el color de su texto: con el relleno entero no se leería.
    let active_row = match theme.scheme {
        ColorScheme::Light => 0.15,
        ColorScheme::Dark => 0.2,
    };
    // Lo que va encima del granate de línea, que en el kit puede ser texto: el día elegido
    // de un calendario, una etiqueta. En el oscuro, `text.on_accent` se queda en 4,36.
    let on_line = match theme.scheme {
        ColorScheme::Light => text.on_accent,
        ColorScheme::Dark => ansi[15],
    };
    // El velo que un diálogo pone sobre lo que tapa: el color más oscuro de cada modo, con
    // lo que se nota el del kit.
    let veil = match theme.scheme {
        ColorScheme::Light => faint(text.primary, 0.05),
        ColorScheme::Dark => faint(surface.base, 0.2),
    };

    let mut colors = ThemeColor::default();
    paint! { colors,
        surface.base => background accordion button switch_thumb slider_thumb tab_active
            table description_list_label;
        surface.panel => popover list list_even list_head sidebar title_bar status_bar
            tab_bar tab_bar_segmented table_even table_head table_foot group_box;
        surface.hover => accent muted secondary skeleton button_hover button_secondary
            list_hover sidebar_accent table_hover;
        faint(surface.base, 0.) => scrollbar tab;

        border.separator => border chart_grid secondary_hover secondary_active
            button_active button_secondary_hover button_secondary_active sidebar_border
            status_bar_border table_row_border title_bar_border window_border;
        border.control => input switch scrollbar_thumb;

        text.primary => foreground accent_foreground button_foreground
            button_secondary_foreground caret group_box_foreground link link_active
            popover_foreground secondary_foreground sidebar_accent_foreground
            sidebar_foreground tab_active_foreground;
        text.secondary => description_list_label_foreground link_hover muted_foreground
            tab_foreground table_head_foreground table_foot_foreground;
        text.tertiary => scrollbar_thumb_hover;

        accent.fill => button_primary button_primary_hover button_primary_active
            sidebar_primary;
        text.on_accent => button_primary_foreground sidebar_primary_foreground;
        on_line => primary_foreground;
        accent.line => primary primary_hover primary_active drag_border
            list_active_border progress_bar slider_bar table_active_border;
        faint(accent.line, active_row) => drop_target list_active table_active;
        theme.focus.ring => ring;
        theme.editor.selection => selection;
        veil => overlay;

        status.success => success success_hover success_active button_success
            button_success_hover button_success_active chart_bullish;
        status.warning => warning warning_hover warning_active button_warning
            button_warning_hover button_warning_active;
        status.error => danger danger_hover danger_active button_danger
            button_danger_hover button_danger_active chart_bearish;
        status.info => info info_hover info_active button_info button_info_hover
            button_info_active list_highlight_foreground;
        surface.base => success_foreground warning_foreground danger_foreground
            info_foreground button_success_foreground button_warning_foreground
            button_danger_foreground button_info_foreground;

        chart.series[0] => chart_1;
        chart.series[1] => chart_2;
        chart.series[2] => chart_3;
        chart.series[3] => chart_4;
        chart.series[4] => chart_5;

        ansi[1] => red;
        ansi[2] => green;
        ansi[3] => yellow;
        ansi[4] => blue;
        ansi[5] => magenta;
        ansi[6] => cyan;
        ansi[9] => red_light;
        ansi[10] => green_light;
        ansi[11] => yellow_light;
        ansi[12] => blue_light;
        ansi[13] => magenta_light;
        ansi[14] => cyan_light;
    }
    colors
}

/// El editor y su resaltado. `None`, y se queda el del kit, si sus tipos ya no se leen
/// así: es la única forma de hacer uno de sus estilos.
fn highlight(theme: &Theme) -> Option<HighlightThemeStyle> {
    let syntax: Map<String, Value> = Syntax::CAPTURES
        .iter()
        .filter_map(|capture| {
            let style = theme.syntax.style(capture)?;
            let font_style = match (style.italic, style.underline) {
                (true, _) => "italic",
                (_, true) => "underline",
                _ => "normal",
            };
            // El kit llama a esta con un guion bajo, y a las demás, con su nombre.
            let field = match *capture {
                "comment.doc" => "comment_doc",
                capture => capture,
            };
            let style = json!({
                "color": Hsla::from(style.color),
                "font_style": font_style,
                "font_weight": if style.bold { 700 } else { 400 },
            });
            Some((field.to_owned(), style))
        })
        .collect();

    let mut style = HighlightThemeStyle::default();
    style.syntax = serde_json::from_value::<SyntaxColors>(Value::Object(syntax)).ok()?;
    style.editor_background = Some(theme.surface.base.into());
    style.editor_foreground = Some(theme.text.primary.into());
    style.editor_active_line = Some(theme.editor.active_line.into());
    style.editor_line_number = Some(theme.text.tertiary.into());
    style.editor_active_line_number = Some(theme.text.secondary.into());
    style.editor_invisible = Some(theme.border.control.into());
    Some(style)
}

#[cfg(test)]
mod tests {
    use gpui::{FontStyle, FontWeight, TestAppContext, px};
    use gpui_component::ActiveTheme;
    use tg_vt::Rgb;

    use super::*;
    use crate::contrast;

    const SCHEMES: [ColorScheme; 2] = [ColorScheme::Light, ColorScheme::Dark];

    /// Los campos del kit por su nombre, cada uno con su color y su opacidad.
    fn fields(theme: &Theme) -> Map<String, Value> {
        match serde_json::to_value(colors(theme)).unwrap() {
            Value::Object(fields) => fields,
            other => panic!("{other}"),
        }
    }

    fn rgba(value: &Value) -> (Rgb, u8) {
        let hex = value.as_str().unwrap().trim_start_matches('#');
        let [r, g, b, a] = u32::from_str_radix(hex, 16).unwrap().to_be_bytes();
        (Rgb::new(r, g, b), a)
    }

    /// Un color con esa opacidad encima de otro.
    fn over(tint: Rgb, alpha: f32, under: Rgb) -> Rgb {
        let mix = |tint: u8, under: u8| {
            (f32::from(tint) * alpha + f32::from(under) * (1. - alpha)).round() as u8
        };
        Rgb::new(
            mix(tint.r, under.r),
            mix(tint.g, under.g),
            mix(tint.b, under.b),
        )
    }

    /// Todos los colores de un tema, para saber si uno es suyo.
    fn tones(theme: &Theme) -> Vec<Rgb> {
        let Theme {
            surface,
            border,
            text,
            accent,
            chart,
            ..
        } = theme;
        let mut tones = vec![
            surface.base,
            surface.panel,
            surface.hover,
            border.separator,
            border.control,
            text.primary,
            text.secondary,
            text.tertiary,
            text.on_accent,
            accent.fill,
            accent.line,
            theme.editor.selection,
        ];
        tones.extend(theme.terminal.ansi);
        tones.extend(chart.series);
        tones.into_iter().map(Rgb::from).collect()
    }

    /// Un campo que el kit añada en otra versión, y que nadie pinte, sale transparente.
    #[test]
    fn todos_los_colores_del_kit_son_nuestros() {
        for theme in SCHEMES.map(Theme::for_scheme) {
            let tones = tones(theme);
            for (name, value) in fields(theme) {
                let (color, alpha) = rgba(&value);
                assert!(
                    tones.contains(&color),
                    "{name}: {value} no es de los nuestros"
                );
                let light = theme.scheme == ColorScheme::Light;
                let expected = match name.as_str() {
                    "scrollbar" | "tab" => 0,
                    "drop_target" | "list_active" | "table_active" if light => 38,
                    "drop_target" | "list_active" | "table_active" => 51,
                    "overlay" if light => 13,
                    "overlay" => 51,
                    _ => 255,
                };
                assert_eq!(alpha, expected, "{name}: {value}");
            }
        }
    }

    /// Los campos que quieren decir algo llevan su color, y no otro de los nuestros. Están
    /// todos los de la tabla de la nota 0011.
    #[test]
    fn cada_campo_con_significado_lleva_su_color() {
        for theme in SCHEMES.map(Theme::for_scheme) {
            let Theme {
                surface,
                border,
                text,
                accent,
                status,
                chart,
                ..
            } = theme;
            let ansi = theme.terminal.ansi;
            let dark = theme.scheme == ColorScheme::Dark;
            let fields = fields(theme);
            for (tone, names) in [
                (surface.base, "background"),
                (
                    surface.panel,
                    "popover sidebar title_bar status_bar tab_bar table_head",
                ),
                (
                    surface.hover,
                    "accent secondary muted skeleton button_hover list_hover table_hover",
                ),
                (
                    border.separator,
                    "border button_active button_secondary_hover button_secondary_active",
                ),
                (border.control, "input switch scrollbar_thumb"),
                (text.primary, "foreground link"),
                (text.secondary, "muted_foreground"),
                (text.tertiary, "scrollbar_thumb_hover"),
                (
                    accent.fill,
                    "button_primary button_primary_hover button_primary_active",
                ),
                (text.on_accent, "button_primary_foreground"),
                (
                    accent.line,
                    "primary progress_bar list_active_border table_active_border",
                ),
                (accent.line, "list_active table_active drop_target"),
                (theme.focus.ring, "ring"),
                (theme.editor.selection, "selection"),
                (if dark { surface.base } else { text.primary }, "overlay"),
                (
                    if dark { ansi[15] } else { text.on_accent },
                    "primary_foreground",
                ),
                (
                    status.success,
                    "success button_success button_success_hover button_success_active chart_bullish",
                ),
                (
                    status.warning,
                    "warning button_warning button_warning_hover button_warning_active",
                ),
                (
                    status.error,
                    "danger button_danger button_danger_hover button_danger_active chart_bearish",
                ),
                (
                    status.info,
                    "info button_info button_info_hover button_info_active list_highlight_foreground",
                ),
            ] {
                for name in names.split(' ') {
                    assert_eq!(rgba(&fields[name]).0, tone.into(), "{name}");
                }
            }
            for (at, tone) in chart.series[..5].iter().enumerate() {
                let name = format!("chart_{}", at + 1);
                assert_eq!(rgba(&fields[&name]).0, (*tone).into(), "{name}");
            }
            for (at, name) in ["red", "green", "yellow", "blue", "magenta", "cyan"]
                .into_iter()
                .enumerate()
            {
                let light = format!("{name}_light");
                assert_eq!(rgba(&fields[name]).0, ansi[at + 1].into(), "{name}");
                assert_eq!(rgba(&fields[&light]).0, ansi[at + 9].into(), "{light}");
            }
        }
    }

    #[test]
    fn el_texto_del_kit_se_lee() {
        for theme in SCHEMES.map(Theme::for_scheme) {
            let fields = fields(theme);
            let color = |name: &str| rgba(&fields[name]).0;
            for (text, under) in [
                ("foreground", "background"),
                ("muted_foreground", "background"),
                ("muted_foreground", "muted"),
                ("muted_foreground", "popover"),
                ("popover_foreground", "popover"),
                ("accent_foreground", "accent"),
                ("secondary_foreground", "secondary"),
                ("secondary_foreground", "secondary_active"),
                ("button_foreground", "button"),
                ("button_foreground", "button_hover"),
                ("button_foreground", "button_active"),
                ("button_primary_foreground", "button_primary"),
                ("primary_foreground", "primary"),
                ("button_secondary_foreground", "button_secondary"),
                ("button_danger_foreground", "button_danger"),
                ("button_warning_foreground", "button_warning"),
                ("button_success_foreground", "button_success"),
                ("button_info_foreground", "button_info"),
                ("tab_foreground", "tab_bar"),
                ("tab_active_foreground", "tab_active"),
                ("sidebar_foreground", "sidebar"),
                ("sidebar_accent_foreground", "sidebar_accent"),
                ("sidebar_primary_foreground", "sidebar_primary"),
                ("table_head_foreground", "table_head"),
                ("table_foot_foreground", "table_foot"),
                (
                    "description_list_label_foreground",
                    "description_list_label",
                ),
                ("group_box_foreground", "group_box"),
                ("list_highlight_foreground", "list_hover"),
                ("foreground", "selection"),
            ] {
                let ratio = contrast(color(text), color(under));
                assert!(ratio >= 4.5, "{text} sobre {under}: {ratio:.2}");
            }
            // Lo que no es texto: una casilla o un interruptor marcados, y su marca. `ring`
            // tal cual es solo el borde de un control que lo tiene, con el foco.
            for (mark, under) in [
                ("primary", "background"),
                ("switch_thumb", "switch"),
                ("switch_thumb", "primary"),
                ("input", "background"),
                ("ring", "background"),
                ("ring", "popover"),
            ] {
                let ratio = contrast(color(mark), color(under));
                assert!(ratio >= 3., "{mark} sobre {under}: {ratio:.2}");
            }

            // Un botón de color no tiene borde: con el foco solo lleva el anillo del kit, a
            // la mitad de opacidad (`FOCUS_RING_OPACITY`), y ese no llega. Por eso nuestras
            // vistas pintan el suyo (nota 0011).
            for under in ["background", "popover"] {
                let halo = over(color("ring"), 0.5, color(under));
                let ratio = contrast(halo, color(under));
                assert!(ratio < 3., "el anillo del kit ya llega: {ratio:.2}");
            }

            // La fila activa, que deja ver la lista por debajo.
            let (tint, alpha) = rgba(&fields["list_active"]);
            let row = over(tint, f32::from(alpha) / 255., color("list"));
            for text in ["foreground", "muted_foreground"] {
                let ratio = contrast(color(text), row);
                assert!(ratio >= 4.5, "{text} sobre la fila activa: {ratio:.2}");
            }
        }
    }

    #[gpui::test]
    fn el_kit_lleva_nuestras_medidas_y_nuestro_movimiento(cx: &mut TestAppContext) {
        cx.update(crate::init);
        cx.update(|cx| {
            let kit = cx.theme();
            assert_eq!(kit.font_size, px(16.));
            assert_eq!(kit.mono_font_size, px(14.));
            assert_eq!((kit.radius, kit.radius_lg), (px(4.), px(8.)));
            assert_eq!(kit.window_radius, px(0.));
            assert!(!kit.shadow);
            assert_eq!(kit.theme_name(), "Termigod claro");

            let tokens = &kit.motion;
            assert_eq!(tokens.duration_instant, motion::DURATION_INSTANT);
            assert_eq!(tokens.duration_fast, motion::DURATION_FAST);
            assert_eq!(tokens.duration_normal, motion::DURATION_NORMAL);
            assert_eq!(tokens.duration_slow, motion::DURATION_SLOW);
            assert_eq!(tokens.distance_short.to_pixels(kit.font_size), px(4.));
            assert_eq!(tokens.distance_medium.to_pixels(kit.font_size), px(8.));
            for spring in [tokens.spring_move, tokens.spring_control] {
                let without_overshoot = format!("{:?}", spring.with_damping(1.));
                assert_eq!(format!("{spring:?}"), without_overshoot);
            }

            // El tipo de sus curvas no se puede nombrar desde aquí, y no se le ponen: si
            // en otra versión cambian, esto lo dice.
            for (kit, ours) in [
                (&tokens.easing_enter, motion::EASING_ENTER),
                (&tokens.easing_exit, motion::EASING_EXIT),
                (&tokens.easing_move, motion::EASING_MOVE),
            ] {
                let [x1, y1, x2, y2] = ours.points;
                let expected =
                    format!("CubicBezier {{ x1: {x1:?}, y1: {y1:?}, x2: {x2:?}, y2: {y2:?} }}");
                assert_eq!(format!("{kit:?}"), expected);
            }
        });
    }

    #[test]
    fn el_kit_resalta_como_nosotros() {
        for theme in SCHEMES.map(Theme::for_scheme) {
            let kit = highlight(theme).unwrap();
            for (theirs, ours) in [
                (kit.editor_background, theme.surface.base),
                (kit.editor_foreground, theme.text.primary),
                (kit.editor_active_line, theme.editor.active_line),
                (kit.editor_line_number, theme.text.tertiary),
                (kit.editor_active_line_number, theme.text.secondary),
                (kit.editor_invisible, theme.border.control),
            ] {
                assert_eq!(theirs, Some(ours.into()));
            }
            let asked = serde_json::to_value(&kit.syntax).unwrap();
            for capture in Syntax::CAPTURES {
                let ours = theme.syntax.style(capture).unwrap();
                let theirs = kit.syntax.style(capture).unwrap();
                assert_eq!(theirs.color, Some(ours.color.into()), "{capture}");
                let italic = theirs.font_style == Some(FontStyle::Italic);
                assert_eq!(italic, ours.italic, "{capture}");
                let bold = theirs.font_weight == Some(FontWeight::BOLD);
                assert_eq!(bold, ours.bold, "{capture}");
                // El subrayado se le pide, y hoy no lo pone (nota 0011). Si otra versión
                // lo arregla, esto lo dice.
                assert_eq!(theirs.underline, None, "{capture}");
                let asked = &asked[capture]["font_style"];
                assert_eq!(asked == "underline", ours.underline, "{capture}");
            }
        }
    }
}
