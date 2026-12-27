//! La barra entera: la cabecera, lo que ocupa el centro, los avisos y la pregunta.

use gpui::{
    ClickEvent, Context, Div, ElementId, FocusHandle, Hsla, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, Pixels, Render, Role, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::live_region::LiveRegion;
use gpui_component::tooltip::Tooltip;
use gpui_component::{Disableable as _, FocusableExt as _, Icon, Sizable as _};
use gpui_kit_assets::IconName;
use tg_ui::sizes::TextSize;
use tg_ui::{Theme, Tone, motion, sizes};

use super::AgentsView;
use super::hint::NEW_SESSION;
use crate::rows::{Announcement, Screen, waiting_label};

impl Render for AgentsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.painted[0] += 1;
        }
        // Mientras se pinta no se puede cambiar de sitio.
        cx.defer_in(window, Self::settle_focus);
        let (marked, is_active) = self.marked(window, cx);
        self.lights.follow(marked.as_ref(), is_active, cx);
        self.follow_hint(window, cx);
        let theme = Theme::of(cx);
        let bar = div()
            .id("agents")
            .debug_selector(|| "agents".to_owned())
            .role(Role::Group)
            .aria_label("Sesiones de agentes")
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::capture_key_down))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_key_up(cx.listener(Self::on_key_up))
            .on_action(cx.listener(Self::on_show_menu))
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .bg(theme.surface.panel)
            .text_color(theme.text.primary)
            .text_size(sizes::TEXT.size)
            .line_height(sizes::TEXT.line_height)
            .child(self.announced().absolute().size_0().overflow_hidden());
        let bar = match self.rows.screen {
            Screen::Loading => bar.child(self.header(window, cx)).child(div().flex_1()),
            Screen::Empty => bar.child(self.first_screen(window, cx)),
            Screen::List => bar.child(self.header(window, cx)).child(self.list(cx)),
        };
        bar.children(self.notices(cx))
            .children(self.question(window, cx))
            .children(self.menu.as_ref().map(|menu| menu.render()))
            .children(self.hint(window, cx))
    }
}

impl AgentsView {
    /// Que alguna se ha puesto a esperar: se dice aunque nadie esté mirando la barra. Cada vez es
    /// otro elemento, porque el mismo texto en el mismo sitio no se oye dos veces.
    pub(super) fn announced(&self) -> LiveRegion {
        let Announcement { number, text, .. } = &self.announcement;
        LiveRegion::new(("announcement", *number), text.clone())
    }

    /// Cuántas esperan, si espera alguna, y el botón de crear otra. Está siempre a la vista: una
    /// que espera puede estar en un proyecto que no se ve.
    fn header(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement + use<> {
        let ring = Theme::of(cx).focus.ring;
        let new = ringed(self.new_button(cx), &self.buttons.new, ring, window)
            .id("new-session-tip")
            .tooltip_show_delay(motion::DELAY_TOOLTIP)
            .tooltip(|window, cx| Tooltip::new(NEW_SESSION).build(window, cx));
        let waiting = self.waiting_button(cx).map(|button| {
            let focus = &self.buttons.waiting;
            ringed(button.track_focus(focus), focus, ring, window).min_w_0()
        });
        div()
            .flex()
            .flex_none()
            .items_center()
            .w_full()
            .max_w(sizes::SIDEBAR_MAX_WIDTH)
            .h(sizes::BAR_HEIGHT)
            .pl_1()
            .pr_2()
            .child(div().flex().flex_1().min_w_0().children(waiting))
            .child(new)
    }

    /// El «+», que es solo un dibujo: su nombre se oye, y sale al pasar el ratón o al quedarse en
    /// él con el teclado.
    fn new_button(&self, cx: &Context<Self>) -> Button {
        Button::new("new-session")
            .debug_selector(|| "new-session".to_owned())
            .icon(Icon::new(IconName::Plus))
            .accessibility_label(NEW_SESSION)
            .ghost()
            .small()
            .focus_ring(false)
            .track_focus(&self.buttons.new)
            .disabled(!self.rows.can_create)
            .on_click(cx.listener(|view, click, window, cx| view.new_session(click, window, cx)))
    }

    pub(super) fn waiting_button(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let label = waiting_label(self.rows.waiting)?;
        let theme = Theme::of(cx);
        let hover = theme.surface.hover;
        let button = own_button("waiting", label.clone())
            .flex()
            .items_center()
            .gap_1()
            .h(sizes::CONTROL_SMALL)
            .px(sizes::ROW_PADDING_X)
            .rounded(sizes::RADIUS_CONTROL)
            .hover(move |button| button.bg(hover))
            .child(
                Icon::new(IconName::MessageCircleQuestionMark)
                    .with_size(sizes::ICON_SMALL)
                    .flex_none()
                    .text_color(Hsla::from(theme.accent.line)),
            )
            .child(
                text_like(div(), sizes::TEXT_SMALL)
                    .min_w_0()
                    .truncate()
                    .font_weight(sizes::TEXT_HEADING.weight)
                    .child(label),
            )
            .on_click(cx.listener(|view, click: &ClickEvent, window, cx| {
                // Con uno doble se pasaría de largo la primera.
                if click.click_count() <= 1 {
                    view.go_to_waiting(window, cx);
                }
            }));
        Some(button)
    }
}

/// Un botón sin el dibujo de GPUI Kit, para lo que va sobre el granate o lleva dos colores.
/// `name` es lo que oye un lector de pantalla. Mientras no se le dé un foco, es solo para el
/// ratón.
pub(super) fn own_button(id: &'static str, name: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(ElementId::from(id))
        .debug_selector(move || id.to_owned())
        .role(Role::Button)
        .aria_label(name)
        // Pulsarlo no se lleva el foco de donde esté.
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
}

/// Le pone a un botón el anillo de foco del documento, si lo tiene y es con el teclado con lo
/// que se está usando la app. El de GPUI Kit no se ve lo bastante en los que no llevan borde.
pub(super) fn ringed(
    button: impl IntoElement,
    focus: &FocusHandle,
    color: Tone,
    window: &Window,
) -> Div {
    ringed_inside(button, Pixels::ZERO, focus, color, window)
}

/// Como [`ringed`], con un botón que se dibuja `margin` más pequeño que la zona en la que se
/// puede pulsar: el anillo va alrededor del dibujo.
pub(super) fn ringed_inside(
    button: impl IntoElement,
    margin: Pixels,
    focus: &FocusHandle,
    color: Tone,
    window: &Window,
) -> Div {
    let outside = sizes::FOCUS_RING_GAP + sizes::INDICATOR;
    let has_ring = focus.is_focused(window) && window.last_input_was_keyboard();
    let ring = has_ring.then(|| {
        div()
            .debug_selector(|| "ring".to_owned())
            .absolute()
            .inset(margin - outside)
            .rounded(sizes::RADIUS_CONTROL + outside)
            .border(sizes::INDICATOR)
            .border_color(color)
    });
    div().relative().flex_none().child(button).children(ring)
}

/// Con la letra, la interlínea y el peso de `size`.
pub(super) fn text_like(element: Div, size: TextSize) -> Div {
    element
        .text_size(size.size)
        .line_height(size.line_height)
        .font_weight(size.weight)
}
