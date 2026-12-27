//! La paleta de acciones: se busca una por su nombre y se hace.
//!
//! El campo es el de GPUI Kit, que ya sabe de teclas muertas y de métodos de entrada. La
//! lista es nuestra: la del kit (`Command`) marca la fila elegida como la que tiene el ratón
//! encima, la mueve al pasarlo y escribe las teclas en inglés.
//!
//! Aquí solo se pinta y se elige. Qué se puede hacer, desde qué panel y qué pasa con el foco
//! lo sabe [`Shell`].

use std::collections::HashMap;

use gpui::{
    App, AppContext as _, Context, Div, Entity, FocusHandle, Focusable, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render, Role, ScrollHandle,
    Stateful, StatefulInteractiveElement as _, Styled as _, Subscription, WeakEntity, Window, div,
    px,
};
use gpui_component::input::{
    Enter, Escape, IndentInline, Input, InputEvent, InputState, MoveDown, MoveUp, OutdentInline,
};
use gpui_component::{Icon, IconName, Sizable as _};
use tg_ui::{Theme, motion, sizes};

use crate::actions::Entry;
use crate::movement::{Fade, Passage};
use crate::notice::spoken;
use crate::shell::Shell;
use crate::{keys, search};

#[cfg(test)]
mod tests;

/// Lo que mide de ancho, y como mucho lo que dice un panel sin pantalla. Es una propuesta: `docs/identidad-visual.md` no lo dice.
pub(crate) const WIDTH: Pixels = px(480.);

/// Las filas que se ven a la vez. Las demás, desplazando la lista. También es una propuesta.
const ROWS: f32 = 10.;

/// Una acción de la lista, y su atajo, si tiene alguno.
struct Row {
    entry: &'static Entry,
    keys: Option<String>,
}

/// La paleta abierta. Ocupa la ventana entera, para que lo de debajo no reciba el ratón.
pub(crate) struct Palette {
    shell: WeakEntity<Shell>,
    input: Entity<InputState>,
    /// Lo que se ve, que es también lo que se puede elegir.
    rows: Vec<Row>,
    /// La acción elegida. Sin ninguna, o si ya no sale, la primera.
    chosen: Option<&'static str>,
    /// Las filas que se están encendiendo o apagando al mover la elección.
    choices: HashMap<&'static str, Fade>,
    /// Las que tienen el ratón encima, o lo han tenido.
    hovers: HashMap<&'static str, Fade>,
    scroll: ScrollHandle,
    arrival: Passage,
    #[cfg(test)]
    renders: usize,
    _subscriptions: [Subscription; 2],
}

impl Palette {
    pub(crate) fn new(shell: &Entity<Shell>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Buscar una acción")
                // El del kit no está en español.
                .context_menu(false)
        });
        let search = cx.subscribe(&input, |palette, _, event, cx| {
            if let InputEvent::Change = event {
                // La lista es otra: se empieza por la primera.
                palette.chosen = None;
                palette.scroll.scroll_to_item(0);
                cx.notify();
            }
        });
        // Lo que se puede hacer cambia si algo cambia debajo: un panel que se cierra solo.
        let changes = cx.observe(shell, |_, _, cx| cx.notify());
        Self {
            shell: shell.downgrade(),
            input,
            rows: Vec::new(),
            chosen: None,
            choices: HashMap::new(),
            hovers: HashMap::new(),
            scroll: ScrollHandle::new(),
            arrival: Passage::start(motion::DURATION_NORMAL, cx),
            #[cfg(test)]
            renders: 0,
            _subscriptions: [search, changes],
        }
    }

    /// Pone en la lista las que se pueden hacer ahora y encuentra lo que se ha escrito. Si ya
    /// no está abierta, y solo se la ve irse, se queda como estaba.
    fn refresh(&mut self, window: &Window, cx: &App) {
        let shell = self.shell.upgrade();
        let Some((offered, from)) = shell.and_then(|shell| shell.read(cx).offered(cx)) else {
            return;
        };
        let query = self.input.read(cx).value();
        let found = offered
            .into_iter()
            .filter(|entry| search::finds(&query, entry.title));
        let rows = found.map(|entry| Row {
            entry,
            keys: keys::shown(&*(entry.action)(), &from, window, cx),
        });
        self.rows = rows.collect();
        // Los atajos los dice GPUI por el último fotograma. Si `from` no estaba en él, porque ha
        // cambiado lo de debajo, no dice ninguno: en el siguiente ya está, porque es siempre un
        // panel que se ve.
        if !from.is_rendered(window) {
            window.request_animation_frame();
        }
    }

    /// Cuál de las filas es la elegida.
    fn chosen_row(&self) -> usize {
        let is_chosen = |row: &Row| Some(row.entry.name) == self.chosen;
        self.rows.iter().position(is_chosen).unwrap_or(0)
    }

    /// Pasa a la siguiente, o a la anterior. De la última se va a la primera.
    fn turn(&mut self, forward: bool, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let Some(last) = self.rows.len().checked_sub(1) else {
            return;
        };
        let before = self.chosen_row();
        let after = match (forward, before) {
            (true, at) if at == last => 0,
            (true, at) => at + 1,
            (false, 0) => last,
            (false, at) => at - 1,
        };
        for (at, is_on) in [(before, false), (after, true)] {
            let choice = self.choices.entry(self.rows[at].entry.name);
            let choice = choice.or_insert_with(|| Fade::new(!is_on));
            choice.turn(is_on, motion::DURATION_NORMAL, cx);
        }
        self.chosen = Some(self.rows[after].entry.name);
        self.scroll.scroll_to_item(after);
        cx.notify();
    }

    /// Hace la elegida. Si no hay ninguna, la paleta sigue abierta.
    fn accept(&mut self, _: &Enter, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        if let Some(row) = self.rows.get(self.chosen_row()) {
            self.choose(row.entry, Some("enter"), window, cx);
        }
    }

    /// `key` es la tecla con la que se ha elegido, que puede seguir apretada.
    fn choose(
        &self,
        entry: &'static Entry,
        key: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Si la ventana ya no está, no hay nada que hacer. Tampoco al cerrarla.
        _ = (self.shell).update(cx, |shell, cx| shell.choose(entry, key, window, cx));
    }

    fn close(&self, key: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        _ = (self.shell).update(cx, |shell, cx| shell.close_palette(key, window, cx));
    }

    fn row(
        &self,
        row: &Row,
        is_chosen: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let theme = Theme::of(cx);
        let Row { entry, keys } = row;
        let entry = *entry;
        let choice = self.choices.get(entry.name);
        // Si la elegida es otra porque ha cambiado la lista, y no por moverse, está así ya.
        let choice = choice.filter(|choice| choice.is_on() == is_chosen).copied();
        let lit = choice
            .unwrap_or_else(|| Fade::new(is_chosen))
            .step(window, cx);
        let hover = self.hovers.get(entry.name).copied().unwrap_or_default();
        let hover = hover.step(window, cx);
        let mix = |out: Hsla, on: Hsla| out.blend(on.opacity(lit));
        let name = entry.name;
        let row = div()
            .id(name)
            .debug_selector(move || format!("action-{name}"))
            .role(Role::ListBoxOption)
            .aria_label(entry.title)
            .aria_selected(is_chosen)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap_4()
            .h(sizes::ROW_HEIGHT)
            .px(sizes::ROW_PADDING_X)
            .rounded(sizes::RADIUS_CONTROL)
            .bg(Hsla::from(theme.surface.hover).opacity(hover))
            .child(
                // En el modo claro la barra es del color del relleno, y no se nota.
                div()
                    .debug_selector(move || format!("choice-{name}"))
                    .absolute()
                    .inset_0()
                    .rounded(sizes::RADIUS_CONTROL)
                    .border_l(sizes::INDICATOR)
                    .border_color(Hsla::from(theme.accent.line).opacity(lit))
                    .bg(Hsla::from(theme.accent.fill).opacity(lit)),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(mix(theme.text.primary.into(), theme.text.on_accent.into()))
                    .child(entry.title),
            );
        let row = match keys {
            Some(keys) => row.aria_keyshortcuts(keys.clone()).child(
                div()
                    .relative()
                    .flex_none()
                    .text_size(sizes::TEXT_SMALL.size)
                    .line_height(sizes::TEXT_SMALL.line_height)
                    .text_color(mix(
                        theme.text.secondary.into(),
                        theme.text.on_accent_secondary.into(),
                    ))
                    .child(keys.clone()),
            ),
            None => row,
        };
        row.on_hover(cx.listener(move |palette, is_over, _, cx| {
            let hover = palette.hovers.entry(name).or_default();
            hover.turn(*is_over, motion::DURATION_FAST, cx);
            cx.notify();
        }))
        .on_click(cx.listener(move |palette, _, window, cx| {
            palette.choose(entry, None, window, cx);
        }))
    }
}

impl Focusable for Palette {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.focus_handle(cx)
    }
}

impl Render for Palette {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.renders += 1;
        }
        self.refresh(window, cx);
        let theme = Theme::of(cx);
        let chosen = self.chosen_row();
        let rows = self.rows.iter().enumerate();
        let rows = rows.map(|(index, row)| self.row(row, index == chosen, window, cx));
        let rows: Vec<_> = rows.collect();
        let nothing = rows.is_empty().then(|| {
            let text = "Ninguna de las que se pueden hacer ahora se llama así";
            spoken("nothing", Role::Status, text)
                .flex_none()
                .px(sizes::ROW_PADDING_X)
                .py(sizes::ROW_PADDING_Y)
                .text_color(theme.text.secondary)
        });
        let field = Input::new(&self.input)
            .aria_label("Buscar una acción")
            .appearance(false)
            .prefix(
                Icon::new(IconName::Search)
                    .with_size(sizes::ICON)
                    .text_color(Hsla::from(theme.text.secondary)),
            );
        let list = div()
            .id("actions")
            .role(Role::ListBox)
            .aria_label("Acciones")
            .flex()
            .flex_col()
            .min_h_0()
            .p_1()
            .max_h(sizes::ROW_HEIGHT * ROWS + sizes::SPACES[1] * 2.)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(rows)
            .children(nothing);
        let left = self
            .arrival
            .step(window, cx)
            .map_or(0., |progress| 1. - motion::EASING_ENTER.curve()(progress));
        let palette = div()
            .id("palette")
            .debug_selector(|| "palette".to_owned())
            .key_context(keys::PALETTE_CONTEXT)
            .role(Role::Dialog)
            .aria_label("Paleta de acciones")
            // Van antes que el campo, que en una línea se las queda para no hacer nada.
            .capture_action(cx.listener(|palette, _: &MoveUp, _, cx| palette.turn(false, cx)))
            .capture_action(cx.listener(|palette, _: &MoveDown, _, cx| palette.turn(true, cx)))
            .capture_action(cx.listener(Self::accept))
            .capture_action(cx.listener(|palette, _: &Escape, window, cx| {
                cx.stop_propagation();
                palette.close(Some("escape"), window, cx);
            }))
            // El foco no sale de aquí: se iría a algo que está tapado.
            .capture_action(|_: &IndentInline, _, cx| cx.stop_propagation())
            .capture_action(|_: &OutdentInline, _, cx| cx.stop_propagation())
            .occlude()
            .relative()
            .top(-motion::DISTANCE_SHORT * left)
            .opacity(1. - left)
            .flex()
            .flex_col()
            .w_full()
            .max_w(WIDTH)
            .max_h_full()
            .overflow_hidden()
            .rounded(sizes::RADIUS_OVERLAY)
            .border(sizes::SEPARATOR)
            .border_color(theme.border.separator)
            .bg(theme.surface.panel)
            .shadow_lg()
            .text_color(theme.text.primary)
            .text_size(sizes::TEXT.size)
            .line_height(sizes::TEXT.line_height)
            .child(
                div()
                    .flex_none()
                    .border_b(sizes::SEPARATOR)
                    .border_color(theme.border.separator)
                    .child(field),
            )
            .child(list);
        div()
            .id("around-palette")
            .occlude()
            .flex()
            .flex_col()
            .items_center()
            .size_full()
            .px_4()
            .pt(sizes::BAR_HEIGHT * 2.)
            .pb_4()
            .on_click(cx.listener(|palette, _, window, cx| palette.close(None, window, cx)))
            .child(palette)
    }
}
