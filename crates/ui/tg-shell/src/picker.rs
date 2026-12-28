//! El selector de pantalla principal: qué se quiere tener delante, el terminal o los agentes.
//!
//! Ocupa la ventana antes de que haya un [`Shell`](crate::Shell), y no sabe nada del núcleo:
//! enseña las que se pueden elegir, dice una vez cuál se ha elegido y ya está. Cada dibujo sale de
//! la disposición que se va a ver, repartida por sus pesos.
//!
//! Cómo se ve es una propuesta que falta que vea el usuario (nota 0013).

use std::collections::HashMap;

use gpui::{
    App, Context, Div, FocusHandle, Hsla, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Pixels, Render, Role, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, div, px, relative, transparent_black,
};
use tg_settings::Keybindings;
use tg_types::{Axis, LayoutNode, LayoutSpec, PanelKind, PanelSpec, Surface, preset};
use tg_ui::sizes::TextSize;
use tg_ui::{Fade, Theme, Tone, motion, sizes};

use crate::actions::{ACTIONS, PALETTE};
use crate::keys;
use crate::notice::spoken;

/// Una pantalla principal, como se ofrece.
struct Offer {
    surface: Surface,
    title: &'static str,
    about: &'static str,
}

/// Las que se pueden elegir, en el orden en que salen.
const OFFERS: [Offer; 2] = [
    Offer {
        surface: Surface::TerminalFirst,
        title: "El terminal delante",
        about: "Escribes en el terminal, y tus agentes quedan en una barra al lado.",
    },
    Offer {
        surface: Surface::AgentsFirst,
        title: "Los agentes delante",
        about: "Ves de un vistazo en qué está cada agente, con un terminal al lado.",
    },
];

/// La que todavía no. Cuando haya editor pasa a [`OFFERS`], y su acción vuelve a la paleta
/// (`layout.editor_first`, en [`ACTIONS`]).
const LATER: Offer = Offer {
    surface: Surface::EditorFirst,
    title: "El editor delante",
    about: "Todavía no se puede elegir: llegará con el editor.",
};
/// Su sitio en la fila, detrás de las que se pueden elegir.
const LATER_AT: usize = OFFERS.len();

const TITLE: &str = "¿Qué quieres tener delante?";

/// Lo que mide de ancho cada una, como mucho: con ella el dibujo es la ventana de serie a una
/// quinta parte.
const CARD: Pixels = px(280.);
/// La forma del dibujo, que es la de la ventana de serie.
const SHAPE: f32 = 1280. / 800.;
/// Lo que se ve del dibujo de la que no se puede elegir: como un control apagado de GPUI Kit.
const OFF: f32 = 0.5;

type Choose = Box<dyn FnOnce(Surface, &mut Window, &mut App)>;

/// El selector de pantalla principal: qué se quiere tener delante. Ocupa la ventana antes de que
/// haya un [`Shell`](crate::Shell), y no sabe nada del núcleo.
pub struct SurfacePicker {
    /// A quién se le dice la elegida. `None` cuando ya se le ha dicho.
    choose: Option<Choose>,
    cards: [Card; OFFERS.len()],
    /// Con qué se abre la paleta, si tiene atajo.
    palette_keys: Option<String>,
    #[cfg(test)]
    renders: usize,
}

/// Una de [`OFFERS`]. La señalada es la que tiene el foco: no se apunta aparte.
struct Card {
    /// Lo que se ve al elegirla.
    layout: LayoutSpec,
    focus: FocusHandle,
    ring: Fade,
    hover: Fade,
}

impl SurfacePicker {
    /// Lo hace y le da el foco a la opción de `current`, la superficie que se veía; si esa no se
    /// puede elegir, a la primera.
    ///
    /// Los dibujos son los de las disposiciones de `saved`, que son las que tiene guardadas el
    /// usuario, y los de fábrica de las que falten. De `keybindings`, sus atajos, sale con cuál se
    /// abre la paleta.
    ///
    /// A `choose` se le llama una sola vez, con la elegida y con esta vista ya suelta: puede
    /// quitarla.
    pub fn new(
        current: Surface,
        mut saved: HashMap<Surface, LayoutSpec>,
        keybindings: &Keybindings,
        choose: impl FnOnce(Surface, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // Lo que haya que decir de los suyos lo dirá `Shell`, que los vuelve a poner.
        keys::bind(keybindings, cx);
        let palette = ACTIONS.iter().find(|entry| entry.name == PALETTE);
        let palette_keys = palette.and_then(|entry| keys::in_window(&*(entry.action)(), cx));
        let first = OFFERS.iter().position(|offer| offer.surface == current);
        let first = first.unwrap_or(0);
        let cards = OFFERS.each_ref().map(|offer| Card {
            layout: (saved.remove(&offer.surface)).unwrap_or_else(|| preset(offer.surface)),
            focus: cx.focus_handle().tab_stop(true),
            ring: Fade::default(),
            hover: Fade::default(),
        });
        let mut picker = Self {
            choose: Some(Box::new(choose)),
            cards,
            palette_keys,
            #[cfg(test)]
            renders: 0,
        };
        // Al salir no entra nada: ya está encendido.
        picker.cards[first].ring = Fade::new(true);
        picker.cards[first].focus.focus(window, cx);
        picker
    }

    fn choose(&mut self, surface: Surface, window: &Window, cx: &mut Context<Self>) {
        if let Some(choose) = self.choose.take() {
            window.defer(cx, move |window, cx| choose(surface, window, cx));
        }
    }

    /// Las flechas llevan a la de al lado, sin dar la vuelta. Tab y Mayús+Tab son de la raíz de
    /// GPUI Kit.
    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let mut cards = self.cards.iter();
        let focused = cards.position(|card| card.focus.is_focused(window));
        let Some(at) = focused.filter(|_| !event.keystroke.modifiers.modified()) else {
            return;
        };
        let next = match event.keystroke.key.as_str() {
            "left" | "up" => at.saturating_sub(1),
            "right" | "down" => (at + 1).min(self.cards.len() - 1),
            _ => return,
        };
        self.cards[next].focus.focus(window, cx);
    }

    /// Cómo se cambia después.
    fn how_to_change(&self) -> SharedString {
        match &self.palette_keys {
            Some(keys) => format!("Para cambiarlo después, pulsa {keys} y busca «delante».").into(),
            None => "Para cambiarlo después, busca «delante» en la paleta de acciones.".into(),
        }
    }

    /// Lo que es entero para un lector de pantalla. El pie va también aquí, porque a él no se llega
    /// con el foco.
    fn whole(&self) -> Stateful<Div> {
        div()
            .id("picker")
            .debug_selector(|| "picker".to_owned())
            .role(Role::Group)
            .aria_label(TITLE)
            .aria_description(self.how_to_change())
    }

    /// Lo que se pulsa de una de las que se pueden elegir. `over` es lo que se nota el ratón.
    fn button(&self, at: usize, over: f32, cx: &Context<Self>) -> Stateful<Div> {
        let theme = Theme::of(cx);
        let (offer, card) = (&OFFERS[at], &self.cards[at]);
        let surface = offer.surface;
        contents(offer, sketch(at, &card.layout, cx), cx)
            .id(at)
            .debug_selector(move || format!("offer-{at}"))
            .role(Role::Button)
            .aria_label(offer.title)
            .aria_description(offer.about)
            .aria_position_in_set(at + 1)
            .aria_size_of_set(OFFERS.len())
            .track_focus(&card.focus)
            .border_color(theme.border.control)
            .bg(Hsla::from(theme.surface.panel)
                .blend(Hsla::from(theme.surface.hover).opacity(over)))
            .on_hover(cx.listener(move |picker, is_over, _, cx| {
                let hover = &mut picker.cards[at].hover;
                hover.turn(*is_over, motion::DURATION_FAST, cx);
                cx.notify();
            }))
            // Con el teclado, al soltar la tecla: así no le llega a lo que salga después.
            .on_click(cx.listener(move |picker, _, window, cx| {
                picker.choose(surface, window, cx);
            }))
    }

    fn card(&self, at: usize, window: &Window, cx: &Context<Self>) -> Div {
        let card = &self.cards[at];
        let (lit, over) = (card.ring.step(window, cx), card.hover.step(window, cx));
        let around = sizes::FOCUS_RING_GAP + sizes::INDICATOR;
        let ring = div()
            .debug_selector(move || format!("ring-{at}"))
            .absolute()
            .inset(-around)
            .rounded(sizes::RADIUS_OVERLAY + around)
            .border(sizes::INDICATOR)
            .border_color(Hsla::from(Theme::of(cx).focus.ring).opacity(lit));
        place().child(self.button(at, over, cx)).child(ring)
    }
}

/// La que todavía no se puede elegir. No es un botón ni coge el foco: con las flechas y con Tab no
/// se pasa por algo que no hace nada.
fn later(cx: &App) -> Stateful<Div> {
    let theme = Theme::of(cx);
    let drawing = sketch(LATER_AT, &preset(LATER.surface), cx).opacity(OFF);
    contents(&LATER, drawing, cx)
        .id("later")
        .debug_selector(|| "later".to_owned())
        .role(Role::Label)
        .aria_value(format!("{}. {}", LATER.title, LATER.about))
        .border_color(theme.border.separator)
        .text_color(theme.text.secondary)
}

/// El sitio de una en la fila. Las tres miden lo mismo.
fn place() -> Div {
    div().relative().flex_1().min_w_0().max_w(CARD)
}

fn contents(offer: &Offer, drawing: Div, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .size_full()
        .p(sizes::PANEL_PADDING)
        .rounded(sizes::RADIUS_OVERLAY)
        .border(sizes::SEPARATOR)
        .child(drawing.mb_2())
        .child(text_like(div(), sizes::TEXT_HEADING).child(offer.title))
        .child(
            div()
                .text_color(Theme::of(cx).text.secondary)
                .child(offer.about),
        )
}

fn text_like<E: gpui::Styled>(element: E, size: TextSize) -> E {
    element
        .text_size(size.size)
        .line_height(size.line_height)
        .font_weight(size.weight)
}

/// El dibujo de una disposición, para la tarjeta `at`: cada zona, con la parte que ocupa.
fn sketch(at: usize, layout: &LayoutSpec, cx: &App) -> Div {
    let theme = Theme::of(cx);
    div()
        .debug_selector(move || format!("sketch-{at}"))
        .flex()
        .w_full()
        .aspect_ratio(SHAPE)
        .overflow_hidden()
        .rounded(sizes::RADIUS_CONTROL)
        .border(sizes::SEPARATOR)
        .border_color(theme.border.separator)
        .bg(theme.surface.base)
        .child(zone(at, layout.root(), cx).flex_1())
}

/// Un trozo de disposición. El margen de dentro va siempre en otro elemento: en el que se reparte
/// el sitio, contaría en el reparto.
fn zone(at: usize, node: &LayoutNode, cx: &App) -> Div {
    match node {
        LayoutNode::Split(split) => {
            let is_row = split.axis == Axis::Horizontal;
            let children = split.children.iter().enumerate();
            let zones = children.map(|(index, child)| {
                let zone = zone(at, &child.node, cx)
                    .flex_basis(px(0.))
                    .flex_grow(f32::from(child.weight))
                    .min_w_0()
                    .min_h_0()
                    .border_color(Theme::of(cx).border.separator);
                match (index, is_row) {
                    (0, _) => zone,
                    (_, true) => zone.border_l(sizes::SEPARATOR),
                    (_, false) => zone.border_t(sizes::SEPARATOR),
                }
            });
            let whole = div().flex();
            let whole = if is_row { whole } else { whole.flex_col() };
            whole.children(zones)
        }
        LayoutNode::Tabs(tabs) => {
            let shown = tabs.panels.get(tabs.active);
            div().children(shown.map(|panel| inside(at, *panel, cx)))
        }
    }
}

/// Lo que se dibuja de un panel.
fn inside(at: usize, panel: PanelSpec, cx: &App) -> Div {
    let theme = Theme::of(cx);
    let text = |long| line(long, theme.text.tertiary);
    let zone = div()
        .debug_selector(move || format!("sketch-{at}-{}", panel.id.get()))
        .flex()
        .flex_col()
        .gap_1()
        .size_full()
        .overflow_hidden();
    match panel.kind {
        PanelKind::Agents => zone
            .p_1()
            .bg(theme.surface.panel)
            .children((0..3).map(|row| session(row == 0, cx))),
        // En una disposición guardada, su zona sigue vacía: es lo que se va a ver.
        PanelKind::Review(_) => zone,
        PanelKind::Editor if at != LATER_AT => zone,
        PanelKind::Editor => {
            let lines = [(0, 0.3), (1, 0.5), (1, 0.4), (2, 0.45), (1, 0.2), (0, 0.1)];
            zone.p_2()
                .children(lines.map(|(deep, long)| text(long).ml(sizes::PANEL_PADDING * deep)))
        }
        PanelKind::Terminal | PanelKind::Session(_) => zone
            .p_2()
            .children([0.35, 0.6, 0.45].map(text))
            // El cursor.
            .child(div().flex_none().w_1().h_2().bg(theme.text.primary)),
    }
}

/// Un renglón, que ocupa esa parte de su zona.
fn line(long: f32, color: Tone) -> Div {
    let high = sizes::SPACES[1];
    div()
        .flex_none()
        .w(relative(long))
        .h(high)
        .rounded(sizes::radius_full(high))
        .bg(color)
}

/// Una sesión de la barra, con los colores de sus filas.
fn session(is_chosen: bool, cx: &App) -> Div {
    let Theme { text, accent, .. } = Theme::of(cx);
    let (first, second) = if is_chosen {
        (text.on_accent, text.on_accent_secondary)
    } else {
        (text.secondary, text.tertiary)
    };
    let row = div()
        .flex()
        .flex_none()
        .flex_col()
        .gap_0p5()
        .p_1()
        .border_l(sizes::INDICATOR)
        .border_color(transparent_black())
        .child(line(0.8, first))
        .child(line(0.5, second));
    if is_chosen {
        row.bg(accent.fill).border_color(accent.line)
    } else {
        row
    }
}

impl Render for SurfacePicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.renders += 1;
        }
        // Que cambie el foco no lo dice nadie, pero GPUI repinta la ventana entera.
        for card in &mut self.cards {
            let is_focused = card.focus.is_focused(window);
            card.ring.turn(is_focused, motion::DURATION_NORMAL, cx);
        }
        let theme = Theme::of(cx);
        let cards: Vec<_> = (0..OFFERS.len())
            .map(|at| self.card(at, window, cx))
            .collect();
        let title = spoken("title", Role::Heading, TITLE).aria_level(1);
        let column = div()
            .debug_selector(|| "column".to_owned())
            .flex()
            .flex_col()
            .items_center()
            .gap_6()
            .w_full()
            .p_6()
            .child(text_like(title, sizes::TEXT_HEADING))
            .child(
                div()
                    .flex()
                    .justify_center()
                    .gap_4()
                    .w_full()
                    .children(cards)
                    .child(place().child(later(cx))),
            )
            .child(
                spoken("change", Role::Label, self.how_to_change())
                    .text_center()
                    .text_color(theme.text.secondary),
            );
        self.whole()
            // El Intro con el que se ha abierto la app puede seguir apretado, y no elige.
            .capture_key_down(|event, _, cx| {
                if event.is_held && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    cx.stop_propagation();
                }
            })
            .on_key_down(cx.listener(Self::on_key_down))
            .size_full()
            .overflow_y_scroll()
            .bg(theme.surface.base)
            .text_color(theme.text.primary)
            .text_size(sizes::TEXT.size)
            .line_height(sizes::TEXT.line_height)
            .child(
                // En medio y, si no cabe, desde arriba.
                div()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .w_full()
                    .min_h_full()
                    .child(column),
            )
    }
}

#[cfg(test)]
mod tests;
