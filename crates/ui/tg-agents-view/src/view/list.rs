//! La lista: solo se hacen las filas que se ven.
//!
//! Lo que no cabe en una línea no se ve a medias: las líneas se parten, y miden lo de una. Así
//! desaparece entero, empezando por lo último, que es lo menos importante.

use std::ops::Range;
use std::path::Path;
use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, ClickEvent, Context, Div, ElementId, Hsla, InteractiveElement as _, IntoElement,
    MouseButton, MouseDownEvent, ParentElement as _, Pixels, Role, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use gpui_component::tooltip::Tooltip;
use gpui_component::{Icon, Sizable as _, v_virtual_list};
use gpui_kit_assets::IconName;
use tg_ui::names::{one_line, quoted};
use tg_ui::{SessionStatus, Theme, Tone, motion, sizes};

use super::{AgentsView, LIST_PADDING};
use crate::pieces::{breakable, own_button, ringed_inside, text_like};
use crate::rows::{Fold, FolderRow, Part, Row, RowId, SessionRow, Told, told, told_folder};

/// Lo que se le deja a un nombre antes de quitar lo que lleva al lado. Con esto, en una barra de
/// 200 px cabe todavía «Claude Code». Es una propuesta: el documento no lo dice.
const NAME_LEAST: Pixels = px(72.);
/// Lo que se le deja a una rama: con menos no se reconocería, y no sale. También es una
/// propuesta.
const BRANCH_LEAST: Pixels = px(64.);
/// Cuánto se nota el ratón sobre un botón que está encima del granate, de 0 a 1. Es otra
/// propuesta: el documento da un fondo para lo que está bajo el ratón, y es del panel.
const HOVER_ON_ACCENT: f32 = 0.15;

/// Cómo se ve una fila en este fotograma.
pub(super) struct Look {
    is_marked: bool,
    /// Si va sobre el granate.
    is_on_accent: bool,
    /// Cuánto se notan la marca, el ratón y el foco de la barra, de 0 a 1.
    mark: f32,
    hover: f32,
    active: f32,
}

impl Look {
    /// La de una fila cualquiera, sin nada encendido.
    #[cfg(test)]
    pub(super) fn still() -> Self {
        Self {
            is_marked: false,
            is_on_accent: false,
            mark: 0.,
            hover: 0.,
            active: 0.,
        }
    }

    /// El color de un texto, que sobre el granate es otro.
    fn text(&self, out: Tone, on: Tone) -> Hsla {
        between(out, on, self.mark * self.active)
    }
}

/// Un color a medio camino entre dos, de 0 a 1.
fn between(from: Tone, to: Tone, amount: f32) -> Hsla {
    Hsla::from(from).blend(Hsla::from(to).opacity(amount))
}

impl AgentsView {
    pub(super) fn list(&self, cx: &Context<Self>) -> Stateful<Div> {
        let sizes = Rc::clone(&self.rows.sizes);
        let rows = v_virtual_list(cx.entity(), "rows", sizes, Self::make_rows);
        div()
            .id("sessions")
            .debug_selector(|| "sessions".to_owned())
            .role(Role::ListBox)
            .aria_label("Sesiones")
            .flex_1()
            .min_h_0()
            .w_full()
            .child(rows.track_scroll(&self.scroll).p(LIST_PADDING))
    }

    /// La lista pide primero la fila 0, para medirla, y después las que se ven: valen las últimas.
    fn make_rows(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        #[cfg(test)]
        {
            self.painted[1] += range.len();
        }
        self.seen = range.clone();
        let rows = range.map(|index| self.row(index, window, cx).into_any_element());
        rows.collect()
    }

    pub(super) fn row(&self, index: usize, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        match self.rows.list.get(index) {
            Some(Row::Project { path, name }) => project(path, name, cx),
            Some(row) => self.choosable(row, index, window, cx),
            // La lista tiene tantas como se le han dicho.
            None => div().id(index),
        }
    }

    /// Una que se puede elegir: lo que tienen todas en común.
    fn choosable(
        &self,
        row: &Row,
        index: usize,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id = row.id();
        let [mark, hover, active] = self.lights.of(&id, window, cx);
        let is_marked = self.lights.is_marked(&id);
        let look = Look {
            is_marked,
            is_on_accent: is_marked && self.lights.is_active(),
            mark,
            hover,
            active,
        };
        let inside = match row {
            Row::Session(session) => session_lines(session, &look, cx),
            Row::Folder(folder) => folder_lines(folder, &look, cx),
            Row::Fold {
                fold,
                count,
                is_open,
            } => fold_line(*fold, *count, *is_open, &look, cx),
            Row::Project { .. } => div(),
        };
        let side = self.side(row, &look, window, cx);
        let is_open = match row {
            Row::Fold { is_open, .. } => Some(*is_open),
            _ => None,
        };
        let (name, description) = self.heard(row);
        let can = |row: &&Row| row.can_be_chosen();
        let place = self.rows.list[..=index].iter().filter(can).count();
        let count = self.rows.list.iter().filter(can).count();
        let (key, selector) = (element_id(&id), element_id(&id).to_string());
        let [over, clicked, asked, told] = [(); 4].map(|()| id.clone());
        let bar = cx.weak_entity();
        div()
            .id(key)
            .debug_selector(move || selector.clone())
            .role(Role::ListBoxOption)
            .aria_label(name)
            .when_some(description, |row, text| row.aria_description(text))
            .aria_selected(is_marked)
            .aria_position_in_set(place)
            .aria_size_of_set(count)
            .when(is_marked, |row| row.aria_active_descendant())
            .when_some(is_open, |row, is_open| row.aria_expanded(is_open))
            .relative()
            .w_full()
            .h(row.height())
            .px(sizes::ROW_PADDING_X)
            .rounded(sizes::RADIUS_CONTROL)
            .overflow_hidden()
            .bg(Hsla::from(Theme::of(cx).surface.hover).opacity(look.hover))
            .child(mark_layer(&look, cx))
            .child(
                div()
                    .relative()
                    .flex()
                    .size_full()
                    .max_w(sizes::SIDEBAR_MAX_WIDTH)
                    .child(inside.flex_1().min_w_0())
                    .children(side),
            )
            .on_hover(cx.listener(move |view, is_over, _, cx| view.hover(&over, *is_over, cx)))
            // El foco no viene aquí al pulsar: se va a la sesión, que lo coge ella.
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |view, event: &MouseDownEvent, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    view.open_menu(&asked, event.position, window, cx);
                }),
            )
            .on_click(cx.listener(move |view, click: &ClickEvent, window, cx| {
                // Uno doble no despliega algo y lo vuelve a plegar.
                if click.click_count() <= 1 {
                    view.activate(&clicked, click.position(), window, cx);
                }
            }))
            .tooltip_show_delay(motion::DELAY_TOOLTIP)
            .tooltip(move |window, cx| {
                // Se hace al abrirlo: lleva cuánto hace, que en la fila obligaría a repintar.
                let lines = bar.upgrade().map(|bar| bar.read(cx).tip(&told));
                let lines = lines.unwrap_or_default();
                let width = sizes::SIDEBAR_MAX_WIDTH;
                Tooltip::element(move |_, _| tip_lines(&lines).max_w(width)).build(window, cx)
            })
    }

    /// Lo que hay al final de una fila: arriba, el botón de más acciones; abajo, a la altura del
    /// estado, el punto de las que esperan. Su sitio está siempre reservado: al elegirla, o al
    /// pasar el ratón, no se mueve nada.
    fn side(&self, row: &Row, look: &Look, window: &Window, cx: &Context<Self>) -> Option<Div> {
        if let Row::Project { .. } | Row::Fold { .. } = row {
            return None;
        }
        let theme = Theme::of(cx);
        let waits = matches!(row, Row::Session(session) if session.waits);
        let dot = waits.then(|| {
            div()
                .debug_selector(|| "dot".to_owned())
                .flex_none()
                .size(sizes::ATTENTION_DOT)
                .rounded(sizes::radius_full(sizes::ATTENTION_DOT))
                .bg(look.text(theme.accent.line, theme.text.on_accent))
        });
        let dot = div()
            .absolute()
            .bottom_0()
            .left_0()
            .flex()
            .items_center()
            .justify_center()
            .w_full()
            .h(sizes::SESSION_STATUS_HEIGHT)
            .children(dot);
        let is_shown = look.is_marked || self.lights.hovered.as_ref() == Some(&row.id());
        let more = (is_shown && row.has_menu()).then(|| {
            let button = self.more_button(row, look, cx);
            // El foco es para el de la fila elegida; el de la que está bajo el ratón es solo de él.
            let button = if look.is_marked {
                let (focus, color) = (&self.buttons.more, more_colors(look, cx).1);
                let margin = (sizes::HIT_AREA - sizes::CONTROL_TINY) / 2.;
                ringed_inside(button.track_focus(focus), margin, focus, color, window)
            } else {
                div().child(button)
            };
            // Mide más que la línea del nombre, y va centrado con ella.
            let above = (sizes::HIT_AREA - sizes::SESSION_TITLE_HEIGHT) / 2.;
            button.absolute().top(-above).left_0()
        });
        let side = div()
            .relative()
            .flex_none()
            .w(sizes::HIT_AREA)
            .my(sizes::SESSION_ROW_PADDING_Y)
            .child(dot)
            .children(more);
        Some(side)
    }

    /// Sin él, lo que se le puede hacer a una sesión solo se sabría con el botón derecho.
    pub(super) fn more_button(&self, row: &Row, look: &Look, cx: &Context<Self>) -> Stateful<Div> {
        let name = match row {
            Row::Session(SessionRow { name, .. })
            | Row::Folder(FolderRow { name, .. })
            | Row::Project { name, .. } => name.as_ref(),
            Row::Fold { fold, .. } => fold_name(*fold),
        };
        let (color, _, hover) = more_colors(look, cx);
        let id = row.id();
        let is_open = self.menu.as_ref().is_some_and(|menu| menu.row == id);
        // Se dibuja más pequeño que la zona en la que se puede pulsar: así su anillo no toca ni el
        // agente ni el punto.
        let drawing = div()
            .flex()
            .items_center()
            .justify_center()
            .size(sizes::CONTROL_TINY)
            .rounded(sizes::RADIUS_CONTROL)
            .group_hover("more", move |drawing| drawing.bg(hover))
            .child(Icon::new(IconName::Ellipsis).with_size(sizes::ICON));
        own_button("more", format!("Más acciones de {}", quoted(name)))
            .aria_expanded(is_open)
            .group("more")
            .flex()
            .items_center()
            .justify_center()
            .size(sizes::HIT_AREA)
            .text_color(color)
            .child(drawing)
            .on_click(cx.listener(move |view, click: &ClickEvent, window, cx| {
                view.open_menu(&id, click.position(), window, cx);
            }))
    }

    /// Lo que oye un lector de pantalla en una fila: su nombre y lo demás que se sabe.
    pub(super) fn heard(&self, row: &Row) -> (String, Option<String>) {
        if let Row::Fold { fold, count, .. } = row {
            let description = fold_tip(*fold).to_owned();
            return (format!("{}, {count}", fold_name(*fold)), Some(description));
        }
        let told = self.told(&row.id());
        let heard = told.map(|told| (told.description(), told.name));
        heard.map_or_else(Default::default, |(description, name)| {
            (name, Some(description))
        })
    }

    /// Lo que se sabe de una fila, con palabras.
    fn told(&self, id: &RowId) -> Option<Told> {
        match id {
            RowId::Session(session) => {
                let session = self.photo.get(*session)?;
                Some(told(session, self.keeper(), &(self.moment)()))
            }
            RowId::Folder(_) => match self.rows.list.get(self.rows.position(id)?)? {
                Row::Folder(row) => Some(told_folder(row)),
                _ => None,
            },
            RowId::Project(_) | RowId::Fold(_) => None,
        }
    }

    /// Lo que sale al pasar el ratón por una fila.
    pub(super) fn tip(&self, id: &RowId) -> Vec<String> {
        match id {
            RowId::Session(_) | RowId::Folder(_) => {
                self.told(id).map(|told| told.lines()).unwrap_or_default()
            }
            RowId::Fold(fold) => vec![fold_tip(*fold).to_owned()],
            RowId::Project(_) => Vec::new(),
        }
    }
}

/// Lo que sale al pasar el ratón, una cosa por línea.
pub(super) fn tip_lines(lines: &[String]) -> Div {
    let lines = lines.iter().map(|line| div().child(breakable(line)));
    div().flex().flex_col().children(lines)
}

/// Los colores del botón de más acciones: el suyo, el de su anillo y el de debajo del ratón.
fn more_colors(look: &Look, cx: &Context<AgentsView>) -> (Tone, Tone, Hsla) {
    let theme = Theme::of(cx);
    if look.is_on_accent {
        let on_accent = theme.text.on_accent;
        let hover = Hsla::from(on_accent).opacity(HOVER_ON_ACCENT);
        (on_accent, on_accent, hover)
    } else {
        let hover = theme.border.separator.into();
        (theme.text.secondary, theme.focus.ring, hover)
    }
}

/// Con qué identificador va una fila en GPUI: el suyo, y no el sitio en el que está.
fn element_id(id: &RowId) -> ElementId {
    let named = |kind, path: &Path| SharedString::from(format!("{kind}-{}", path.display()));
    match id {
        RowId::Session(session) => ("session", session.get()).into(),
        RowId::Fold(Fold::Archived) => "archived".into(),
        RowId::Fold(Fold::Folders) => "folders".into(),
        RowId::Project(path) => named("project", path).into(),
        RowId::Folder(path) => named("folder", path).into(),
    }
}

fn fold_name(fold: Fold) -> &'static str {
    match fold {
        Fold::Archived => "Archivadas",
        Fold::Folders => "Carpetas sin sesión",
    }
}

/// Qué es lo que va plegado.
fn fold_tip(fold: Fold) -> &'static str {
    match fold {
        Fold::Archived => "Las sesiones que has apartado: están paradas, y se pueden reanudar",
        Fold::Folders => "Carpetas de trabajo que no son de ninguna sesión",
    }
}

/// El nombre de un proyecto, encima de sus sesiones. No se puede elegir.
fn project(path: &Path, name: &SharedString, cx: &Context<AgentsView>) -> Stateful<Div> {
    let id = element_id(&RowId::Project(path.to_owned()));
    let selector = id.to_string();
    let tip = one_line(&path.display().to_string());
    let line = text_like(div(), sizes::TEXT_SMALL)
        .w_full()
        .max_w(sizes::SIDEBAR_MAX_WIDTH)
        .truncate()
        .text_color(Theme::of(cx).text.secondary)
        .child(name.clone());
    div()
        .id(id)
        .debug_selector(move || selector.clone())
        .role(Role::Label)
        // El nombre de una etiqueta es su valor: `aria_label` no se leería.
        .aria_value(format!("Proyecto {name}"))
        .aria_description(tip.clone())
        .flex()
        .items_center()
        .w_full()
        .h(sizes::ROW_HEIGHT)
        .px(sizes::ROW_PADDING_X)
        .child(line)
        .tooltip_show_delay(motion::DELAY_TOOLTIP)
        .tooltip(move |window, cx| Tooltip::new(breakable(&tip)).build(window, cx))
}

/// Lo que marca la fila elegida: con foco, el relleno granate y su barra; sin él, el fondo de la
/// que está bajo el ratón y otra barra. En el modo claro, la del granate no se distingue de él.
fn mark_layer(look: &Look, cx: &Context<AgentsView>) -> Div {
    let theme = Theme::of(cx);
    let bar = between(
        theme.selection.bar_unfocused,
        theme.accent.line,
        look.active,
    );
    let fill = between(theme.surface.hover, theme.accent.fill, look.active);
    div()
        .absolute()
        .inset_0()
        .rounded(sizes::RADIUS_CONTROL)
        .border_l(sizes::INDICATOR)
        .border_color(bar.opacity(look.mark))
        .bg(fill.opacity(look.mark))
}

/// Las dos líneas de una fila, una encima de otra. Lo que no cabe en una baja a la siguiente, que
/// no se ve.
fn two_lines(title: Div, status: Div) -> Div {
    let title = text_like(title, sizes::TEXT)
        .flex()
        .flex_none()
        .flex_wrap()
        .gap_x_2()
        .h(sizes::SESSION_TITLE_HEIGHT)
        .overflow_hidden();
    let status = text_like(status, sizes::TEXT_SMALL)
        .flex()
        .flex_none()
        .flex_wrap()
        .gap_x_1()
        .h(sizes::SESSION_STATUS_HEIGHT)
        .overflow_hidden();
    div()
        .flex()
        .flex_col()
        .py(sizes::SESSION_ROW_PADDING_Y)
        .child(title)
        .child(status)
}

/// La línea de arriba: un nombre, que se corta si hace falta, y algo suyo, que o cabe o no sale.
fn title(name: &SharedString, beside: &SharedString, look: &Look, cx: &Context<AgentsView>) -> Div {
    let text = Theme::of(cx).text;
    let name = div()
        .debug_selector(|| "name".to_owned())
        .flex_basis(NAME_LEAST)
        .flex_grow_1()
        .min_w_0()
        .truncate()
        .text_color(look.text(text.primary, text.on_accent))
        .child(name.clone());
    let beside = text_like(div(), sizes::TEXT_SMALL)
        .debug_selector(|| "beside".to_owned())
        .line_height(sizes::SESSION_TITLE_HEIGHT)
        .flex_none()
        .max_w_full()
        .truncate()
        .text_color(look.text(text.secondary, text.on_accent_secondary))
        .child(beside.clone());
    div().child(name).child(beside)
}

fn session_lines(session: &SessionRow, look: &Look, cx: &Context<AgentsView>) -> Div {
    let text = Theme::of(cx).text;
    let rest = SessionStatus::rest_tone(session.state, look.is_on_accent, cx);
    let told = if look.is_on_accent {
        text.on_accent_secondary
    } else {
        text.secondary
    };
    let status = SessionStatus::new("status", session.state)
        .on_accent(look.is_on_accent)
        // Lo cuenta la fila, con más.
        .silent();
    let status = match session.label {
        Some(label) => status.label(label),
        None => status,
    };
    let status = div()
        .debug_selector(|| "status".to_owned())
        .min_w_0()
        .child(status);
    let tail = session.tail.iter().map(|part| match part {
        Part::Since(text) => whole(text.clone()).text_color(rest),
        Part::Told(text) => whole(format!("· {text}")).text_color(told),
        Part::Git(text) => whole(format!("· {text}")).text_color(rest),
        Part::Branch(name) => branch(name).text_color(rest),
    });
    let title = title(&session.name, &session.agent, look, cx);
    two_lines(title, div().child(status).children(tail))
}

fn folder_lines(folder: &FolderRow, look: &Look, cx: &Context<AgentsView>) -> Div {
    let text = Theme::of(cx).text;
    let status = div()
        .text_color(look.text(text.secondary, text.on_accent_secondary))
        .child(whole(folder.how()))
        .children(folder.branch.as_ref().map(branch));
    two_lines(title(&folder.name, &folder.repository, look, cx), status)
}

/// Un trozo de la línea de estado que o se ve entero o no se ve.
fn whole(text: impl Into<SharedString>) -> Div {
    div()
        .debug_selector(|| "part".to_owned())
        .flex_none()
        .whitespace_nowrap()
        .child(text.into())
}

/// Una rama, que sí se corta: con el principio ya se sabe cuál es.
fn branch(name: &SharedString) -> Div {
    div()
        .debug_selector(|| "branch".to_owned())
        .flex_basis(BRANCH_LEAST)
        .flex_grow_1()
        .min_w_0()
        .truncate()
        .child(format!("· {name}"))
}

fn fold_line(
    fold: Fold,
    count: usize,
    is_open: bool,
    look: &Look,
    cx: &Context<AgentsView>,
) -> Div {
    let text = Theme::of(cx).text;
    let color = look.text(text.secondary, text.on_accent);
    let icon = if is_open {
        IconName::ChevronDown
    } else {
        IconName::ChevronRight
    };
    let icon = Icon::new(icon)
        .with_size(sizes::ICON_SMALL)
        .flex_none()
        .text_color(color);
    let name = format!("{} · {count}", fold_name(fold));
    text_like(div(), sizes::TEXT_SMALL)
        .flex()
        .items_center()
        .gap_1()
        .text_color(color)
        .child(icon)
        .child(div().min_w_0().truncate().child(name))
}
