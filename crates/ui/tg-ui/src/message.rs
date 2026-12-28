//! Un mensaje en una ventana propia.

use gpui::{
    AnyWindowHandle, App, AppContext as _, ClickEvent, Context, FocusHandle,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Pixels, Render,
    SharedString, Size, StatefulInteractiveElement as _, Styled as _, Task, TitlebarOptions,
    Window, WindowBounds, WindowOptions, div, font, size,
};
use gpui_component::button::Button;
use gpui_component::{ActiveTheme as _, Root};

use crate::{Theme, open_window, sizes};

/// Las letras que caben en una línea sin partirla. La ayuda de `termigod` cuenta con ellas.
const COLUMNS: usize = 90;
/// Con más líneas, el texto se desplaza.
const MAX_LINES: usize = 30;
/// El margen, y lo que hay entre el texto y el botón.
const PADDING: Pixels = sizes::PANEL_PADDING;

struct Message {
    text: SharedString,
    focus: FocusHandle,
}

impl Render for Message {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(cx);
        let close = |_: &ClickEvent, window: &mut Window, _: &mut App| window.remove_window();
        div()
            .track_focus(&self.focus)
            .on_key_down(|event: &KeyDownEvent, window, _| {
                if matches!(event.keystroke.key.as_str(), "escape" | "enter") {
                    window.remove_window();
                }
            })
            .size_full()
            .flex()
            .flex_col()
            .gap(PADDING)
            .p(PADDING)
            .bg(theme.surface.base)
            .text_color(theme.text.primary)
            .child(
                div()
                    .id("text")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(sizes::TEXT.size)
                    .line_height(sizes::TEXT.line_height)
                    .child(self.text.clone()),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .child(Button::new("close").label("Cerrar").on_click(close)),
            )
    }
}

/// Abre una ventana con `text`, que se cierra con su botón, con Intro o con Esc. Las líneas de
/// hasta 90 letras salen enteras.
///
/// Es para cuando no hay otra ventana, ni un terminal, en los que decirlo: sin consola, quien
/// abre la app con doble clic no vería nada. La tarea dice si se ha podido, y hay que esperarla
/// ([`open_window`]).
pub fn show_message(text: &str, cx: &mut App) -> Task<gpui::Result<AnyWindowHandle>> {
    let text: SharedString = text.trim_end().to_owned().into();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(None, size_for(&text, cx), cx)),
        titlebar: Some(TitlebarOptions {
            title: Some("Termigod".into()),
            ..TitlebarOptions::default()
        }),
        is_resizable: false,
        is_minimizable: false,
        ..WindowOptions::default()
    };
    let build = |window: &mut Window, cx: &mut App| {
        let message = cx.new(|cx| Message {
            text,
            focus: cx.focus_handle(),
        });
        let focus = message.read(cx).focus.clone();
        window.focus(&focus, cx);
        cx.new(|cx| Root::new(message, window, cx))
    };
    let opening = open_window(options, build, cx);
    cx.spawn(async move |cx| {
        let window = opening.await?;
        cx.update(|cx| cx.activate(true));
        Ok(window.into())
    })
}

/// Lo que mide la ventana de ese texto, sin su marco.
fn size_for(text: &str, cx: &App) -> Size<Pixels> {
    let lines: usize = text
        .lines()
        .map(|line| line.chars().count().div_ceil(COLUMNS).max(1))
        .sum();
    let texts = cx.text_system();
    let family = texts.resolve_font(&font(cx.theme().mono_font_family.clone()));
    let letter = texts.em_advance(family, sizes::TEXT.size);
    // Si no se deja medir, se cuenta una tan ancha como alta: sobra sitio, y nada más.
    let letter = letter.unwrap_or(sizes::TEXT.size);
    size(
        // Una de más, para que el redondeo no parta una línea justa.
        letter * (COLUMNS + 1) as f32 + PADDING * 2.,
        sizes::TEXT.line_height * lines.min(MAX_LINES) as f32 + PADDING * 3. + sizes::CONTROL,
    )
}

#[cfg(test)]
mod tests {
    use gpui::{Modifiers, TestAppContext, VisualTestContext, point, px};

    use super::*;

    fn show(text: &str, cx: &mut TestAppContext) -> AnyWindowHandle {
        cx.update(|cx| {
            crate::init(cx);
            show_message(text, cx).detach();
        });
        cx.run_until_parked();
        cx.windows()[0]
    }

    #[gpui::test]
    fn se_cierra_con_intro_y_con_esc_y_no_con_otra_tecla(cx: &mut TestAppContext) {
        for key in ["enter", "escape"] {
            let window = show("algo", cx);
            cx.simulate_keystrokes(window, "a");
            assert_eq!(cx.windows(), [window]);
            cx.simulate_keystrokes(window, key);
            assert_eq!(cx.windows(), [], "{key}");
        }
    }

    #[gpui::test]
    fn se_cierra_con_el_boton_que_esta_abajo_a_la_derecha(cx: &mut TestAppContext) {
        let window = show("algo", cx);
        let mut cx = VisualTestContext::from_window(window, cx);
        let size = cx.update(|window, _| window.viewport_size());
        cx.simulate_click(point(PADDING * 2., PADDING * 2.), Modifiers::none());
        assert_eq!(cx.windows(), [window]);
        let button = point(size.width - PADDING * 2., size.height - PADDING * 2.);
        cx.simulate_click(button, Modifiers::none());
        assert_eq!(cx.windows(), []);
    }

    #[gpui::test]
    fn mide_lo_que_ocupa_su_texto_hasta_un_tope(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let height = |text: &str| cx.update(|cx| size_for(text, cx)).height;
        let line = sizes::TEXT.line_height;
        let one = height("a");
        assert_eq!(one, line + PADDING * 3. + sizes::CONTROL);
        assert_eq!(height("a\n\nb"), one + line * 2.);
        assert_eq!(height(&"a".repeat(COLUMNS)), one);
        assert_eq!(height(&"á".repeat(COLUMNS + 1)), one + line);
        let most = one + line * (MAX_LINES - 1) as f32;
        assert_eq!(height(&"a\n".repeat(MAX_LINES)), most);
        assert_eq!(height(&"a\n".repeat(MAX_LINES + 1)), most);

        // La letra de los tests mide 0,6 veces su tamaño, como la de Lilex.
        let width = cx.update(|cx| size_for("a", cx)).width;
        let text = sizes::TEXT.size * 0.6 * COLUMNS as f32;
        assert!(
            width > text + PADDING * 2. && width < text + px(40.),
            "{width}"
        );
    }
}
