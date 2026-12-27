//! Con qué familias se escribe: las de `docs/identidad-visual.md`, punto 3.
//!
//! IBM Plex Sans y Lilex no vienen todavía con la app. Mientras tanto salen si el usuario
//! las tiene instaladas, y si no, las de reserva.

use std::sync::LazyLock;

use gpui::{App, FontFallbacks, SharedString};

/// La de la interfaz y sus reservas, por orden. El documento dice «Segoe UI Variable»,
/// que en Windows son tres familias: esta es la de los tamaños de texto.
const INTERFACE: [&str; 3] = ["IBM Plex Sans", "Segoe UI Variable Text", "Segoe UI"];

/// La del terminal y el editor y sus reservas, por orden.
const MONO: [&str; 3] = ["Lilex", "Cascadia Mono", "Consolas"];

/// Pone en GPUI Kit las familias que haya. Va después de preparar el kit.
///
/// Solo en Windows, que es donde el documento dice cuáles son las de reserva: en los demás
/// sistemas las elige el kit.
pub(crate) fn init(cx: &mut App) {
    if !cfg!(windows) {
        return;
    }
    let installed = cx.text_system().all_font_names();
    gpui_component::Theme::update(cx, |kit| {
        if let Some(family) = first_installed(INTERFACE, &installed) {
            kit.font_family = family;
        }
        if let Some(family) = first_installed(MONO, &installed) {
            kit.mono_font_family = family;
        }
    });
}

fn first_installed(families: [&'static str; 3], installed: &[String]) -> Option<SharedString> {
    let is_installed = |family: &&str| installed.iter().any(|name| name == family);
    families.into_iter().find(is_installed).map(Into::into)
}

/// De qué fuentes salen los caracteres que no tiene la del terminal, según ocupen una
/// columna (`false`) o dos. `None` es que las elige el sistema.
///
/// Windows trae dos dibujos de muchos símbolos: el de Segoe UI Symbol, del color del
/// texto, y el de Segoe UI Emoji, de colores. Unicode dice cuál toca, y con eso mismo
/// reparte las columnas: `✔` y `⚠` son texto y ocupan una; `✅` y `😀`, emoji y ocupan dos.
/// Si elige Windows, `✔` sale de colores y encogido para que quepa en su columna.
pub fn terminal_fallbacks(wide: bool) -> Option<FontFallbacks> {
    const SYMBOL: &str = "Segoe UI Symbol";
    const EMOJI: &str = "Segoe UI Emoji";
    static ORDERS: LazyLock<[FontFallbacks; 2]> = LazyLock::new(|| {
        [[SYMBOL, EMOJI], [EMOJI, SYMBOL]]
            .map(|order| FontFallbacks::from_fonts(order.map(str::to_owned).to_vec()))
    });
    cfg!(windows).then(|| ORDERS[usize::from(wide)].clone())
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;
    use gpui_component::ActiveTheme;

    use super::*;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn sale_la_primera_que_este_instalada() {
        let all = names(&["Consolas", "Lilex", "Cascadia Mono", "Arial"]);
        assert_eq!(first_installed(MONO, &all).unwrap(), "Lilex");
        let without = names(&["Consolas", "Cascadia Mono"]);
        assert_eq!(first_installed(MONO, &without).unwrap(), "Cascadia Mono");
        assert_eq!(
            first_installed(MONO, &names(&["Consolas"])).unwrap(),
            "Consolas"
        );
        assert_eq!(first_installed(MONO, &names(&["Lilex Nerd Font"])), None);
    }

    /// El sistema de texto de los tests de GPUI no tiene ninguna fuente.
    #[gpui::test]
    fn sin_ninguna_se_queda_la_del_kit(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            let of_kit = [
                cx.theme().font_family.clone(),
                cx.theme().mono_font_family.clone(),
            ];
            crate::init(cx);
            assert_eq!(cx.theme().font_family, of_kit[0]);
            assert_eq!(cx.theme().mono_font_family, of_kit[1]);
        });
    }

    /// Con las letras de Windows de verdad.
    #[cfg(windows)]
    mod windows {
        use std::sync::Arc;

        use gpui::{Font, FontId, FontRun, FontWeight, PlatformTextSystem, font, px};

        use super::*;

        fn system() -> Arc<dyn PlatformTextSystem> {
            // Con `true` da uno vacío. Este no abre ninguna ventana.
            gpui_platform::current_platform(false).text_system()
        }

        /// La fuente de la que sale `text`, y si lleva colores.
        fn source(
            system: &Arc<dyn PlatformTextSystem>,
            text: &str,
            wide: Option<bool>,
        ) -> (FontId, bool) {
            let font = Font {
                fallbacks: wide.and_then(terminal_fallbacks),
                ..font("Consolas")
            };
            let run = FontRun {
                len: text.len(),
                font_id: system.font_id(&font).unwrap(),
            };
            let line = system.layout_line(text, px(14.), &[run]);
            let [run] = &line.runs[..] else {
                panic!("«{text}» sale de {} fuentes", line.runs.len());
            };
            (run.font_id, run.glyphs[0].is_emoji)
        }

        #[gpui::test]
        fn el_kit_lleva_las_de_esta_maquina(cx: &mut TestAppContext) {
            let system = system();
            let cx = TestAppContext::build_with_text_system(
                cx.dispatcher.clone(),
                cx.test_function_name(),
                system.clone(),
            );
            cx.update(crate::init);
            cx.run_until_parked();
            let (interface, mono) = cx.update(|cx| {
                let kit = cx.theme();
                (kit.font_family.clone(), kit.mono_font_family.clone())
            });
            // La primera de cada lista que esté, y no otra que también lo esté.
            let installed = system.all_font_names();
            let expected = first_installed(INTERFACE, &installed);
            assert_eq!(Some(&interface), expected.as_ref());
            let expected = first_installed(MONO, &installed);
            assert_eq!(Some(&mono), expected.as_ref());
            let width = |family: &SharedString, weight| {
                let text = "Termigod";
                let font = Font {
                    weight,
                    ..font(family.clone())
                };
                let run = FontRun {
                    len: text.len(),
                    font_id: system.font_id(&font).unwrap(),
                };
                system.layout_line(text, px(14.), &[run]).width
            };
            // Tiene el peso de los títulos, y no solo el normal y la negrita.
            let [normal, title, bold] =
                [FontWeight::NORMAL, FontWeight::SEMIBOLD, FontWeight::BOLD]
                    .map(|weight| width(&interface, weight));
            assert!(normal < title && title < bold, "{normal} {title} {bold}");
            assert_eq!(
                width(&mono, FontWeight::NORMAL),
                width(&mono, FontWeight::BOLD)
            );
        }

        #[test]
        fn cada_simbolo_sale_de_la_suya() {
            let system = system();
            let [symbol, emoji] = ["Segoe UI Symbol", "Segoe UI Emoji"]
                .map(|family| system.font_id(&font(family)).unwrap());
            for text in ["✔", "⚠", "⏺", "✻", "⎿", "❯", "☐"] {
                assert_eq!(
                    source(&system, text, Some(false)),
                    (symbol, false),
                    "{text}"
                );
            }
            for text in ["✅", "😀", "🚀"] {
                assert_eq!(source(&system, text, Some(true)), (emoji, true), "{text}");
            }
            // Lo que se evita: que elija Windows.
            assert_eq!(source(&system, "✔", None), (emoji, true));
        }

        #[test]
        fn lo_que_no_tienen_esas_dos_lo_pone_windows() {
            let system = system();
            for wide in [false, true] {
                assert_eq!(
                    source(&system, "漢", Some(wide)),
                    source(&system, "漢", None),
                );
            }
        }

        #[test]
        fn lo_que_tiene_la_del_terminal_no_cambia() {
            let system = system();
            for wide in [false, true] {
                let letter = source(&system, "a", Some(wide));
                for text in ["ñ", "─", "█", "→", "●"] {
                    assert_eq!(source(&system, text, Some(wide)), letter, "{text}");
                }
            }
        }
    }
}
