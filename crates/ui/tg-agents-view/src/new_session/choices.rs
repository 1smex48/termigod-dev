//! Una lista de la que se elige una cosa, con el motivo de las que no se pueden.
//!
//! No es el grupo de botones de radio de GPUI Kit: no deja poner el anillo del documento, y aquí
//! la elegida se marca como en las demás listas de la app.

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, ClickEvent, Context, Div, FocusHandle, Hsla, InteractiveElement as _, KeyDownEvent,
    ParentElement as _, Role, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _,
    Window, accesskit, div,
};
use gpui_component::{Icon, Sizable as _};
use gpui_kit_assets::IconName;
use tg_ui::{Fade, Theme, Tone, motion, sizes};

use super::NewSession;
use crate::pieces::text_like;

/// Cuál de las dos listas del cuadro.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Which {
    Agents,
    Places,
}

impl Which {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Agents => "Agente",
            Self::Places => "Dónde trabaja",
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::Agents => "agents-list",
            Self::Places => "places-list",
        }
    }
}

/// Una fila, como se ve y como se oye.
#[derive(Debug, Clone)]
pub(super) struct Line {
    pub(super) icon: Option<(IconName, Tone)>,
    pub(super) title: SharedString,
    pub(super) note: Option<SharedString>,
    pub(super) can_be_chosen: bool,
}

/// Lo que se guarda de una lista: su foco, que es uno para todas las filas, y lo que se enciende y
/// se apaga en ellas.
pub(super) struct Choices {
    pub(super) focus: FocusHandle,
    chosen: Option<usize>,
    /// De cada fila, la marca de elegida y el ratón.
    lights: Vec<[Fade; 2]>,
    /// Si la lista tiene el foco.
    active: Fade,
}

impl Choices {
    pub(super) fn new(cx: &App) -> Self {
        Self {
            focus: cx.focus_handle().tab_stop(true),
            chosen: None,
            lights: Vec::new(),
            active: Fade::default(),
        }
    }

    /// Pone al día cuántas hay, cuál está elegida y si tiene el foco.
    pub(super) fn follow(
        &mut self,
        chosen: Option<usize>,
        count: usize,
        window: &Window,
        cx: &App,
    ) {
        self.active
            .turn(self.focus.is_focused(window), motion::DURATION_FAST, cx);
        if self.lights.len() != count {
            // Son otras: están ya como tienen que estar.
            let lights =
                (0..count).map(|index| [Fade::new(Some(index) == chosen), Fade::default()]);
            self.lights = lights.collect();
        } else if self.chosen != chosen {
            for (index, [mark, _]) in self.lights.iter_mut().enumerate() {
                mark.turn(Some(index) == chosen, motion::DURATION_NORMAL, cx);
            }
        }
        self.chosen = chosen;
    }

    fn hover(&mut self, index: usize, is_over: bool, cx: &App) {
        if let Some([_, hover]) = self.lights.get_mut(index) {
            hover.turn(is_over, motion::DURATION_FAST, cx);
        }
    }
}

/// La siguiente que se puede elegir, o la anterior, dando la vuelta. Sin ninguna elegida, la
/// primera, o la última.
pub(super) fn next(can: &[bool], chosen: Option<usize>, forward: bool) -> Option<usize> {
    let count = can.len();
    let start = match (chosen, forward) {
        (Some(at), _) => at,
        (None, true) => count.checked_sub(1)?,
        (None, false) => 0,
    };
    let steps = 1..=count;
    let mut places = steps.map(|step| {
        let step = if forward { step } else { count - step };
        (start + step) % count
    });
    places.find(|&index| can[index])
}

impl NewSession {
    pub(super) fn choices(&self, which: Which) -> &Choices {
        match which {
            Which::Agents => &self.agents,
            Which::Places => &self.places,
        }
    }

    fn choices_mut(&mut self, which: Which) -> &mut Choices {
        match which {
            Which::Agents => &mut self.agents,
            Which::Places => &mut self.places,
        }
    }

    /// Una de las dos listas. `lines` y `chosen` salen de lo que se enseña.
    pub(super) fn choice_list(
        &self,
        which: Which,
        lines: &[Line],
        chosen: Option<usize>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let rows = lines.iter().enumerate();
        let rows = rows.map(|(index, line)| {
            let place = (index, lines.len());
            self.choice_row(which, line, place, chosen == Some(index), window, cx)
        });
        let can: Vec<_> = lines.iter().map(|line| line.can_be_chosen).collect();
        div()
            .id(which.id())
            .debug_selector(move || which.id().to_owned())
            .role(Role::RadioGroup)
            .aria_label(which.name())
            .track_focus(&self.choices(which).focus)
            .on_key_down(cx.listener(move |view, event: &KeyDownEvent, window, cx| {
                view.on_list_key(which, &can, chosen, event, window, cx);
            }))
            .flex()
            .flex_col()
            .children(rows)
    }

    /// Las flechas eligen, como en cualquier grupo de estos. El Intro no: crea la sesión.
    fn on_list_key(
        &mut self,
        which: Which,
        can: &[bool],
        chosen: Option<usize>,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let next = match event.keystroke.key.as_str() {
            "down" | "right" => next(can, chosen, true),
            "up" | "left" => next(can, chosen, false),
            "home" => can.iter().position(|can| *can),
            "end" => can.iter().rposition(|can| *can),
            // Con una elegida ya no hace nada.
            "space" => chosen.or_else(|| next(can, None, true)),
            _ => return,
        };
        if let Some(index) = next {
            self.choose(which, index, window, cx);
        }
    }

    pub(super) fn choice_row(
        &self,
        which: Which,
        line: &Line,
        (index, count): (usize, usize),
        is_chosen: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let theme = Theme::of(cx);
        let choices = self.choices(which);
        let [mark, hover] = choices.lights.get(index).copied().unwrap_or_default();
        let [mark, hover, active] = [mark, hover, choices.active].map(|one| one.step(window, cx));
        // Sobre el granate, los textos y los iconos son otros.
        let lit = mark * active;
        let mix = |out: Tone, on: Tone| Hsla::from(out).blend(Hsla::from(on).opacity(lit));
        let icon = |icon: IconName, color: Hsla| {
            // Los iconos miden 14 px, y la línea, 20.
            div()
                .flex()
                .flex_none()
                .items_center()
                .h(sizes::TEXT.line_height)
                .child(
                    Icon::new(icon)
                        .with_size(sizes::ICON_SMALL)
                        .text_color(color),
                )
        };
        let title = if line.can_be_chosen {
            theme.text.primary
        } else {
            theme.text.secondary
        };
        let text = div()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .text_color(mix(title, theme.text.on_accent))
                    .child(line.title.clone()),
            )
            .children(line.note.clone().map(|note| {
                text_like(div(), sizes::TEXT_SMALL)
                    .text_color(mix(theme.text.secondary, theme.text.on_accent_secondary))
                    .child(note)
            }));
        let start = line
            .icon
            .map(|(name, color)| icon(name, mix(color, theme.text.on_accent)));
        // Que está elegida se dice también con una forma: sin el foco, el fondo casi no se nota.
        let check = mix(theme.text.primary, theme.text.on_accent).opacity(mark);
        let layer = |mark: f32, fill: Tone, bar: Tone| {
            div()
                .absolute()
                .inset_0()
                .rounded(sizes::RADIUS_CONTROL)
                .border_l(sizes::INDICATOR)
                .border_color(Hsla::from(bar).opacity(mark))
                .bg(Hsla::from(fill).opacity(mark))
        };
        let selector = format!("{}-{index}", which.id());
        let name = if line.can_be_chosen {
            line.title.clone()
        } else {
            format!("{}, no se puede elegir", line.title).into()
        };
        div()
            .id(index)
            .debug_selector(move || selector.clone())
            .role(Role::RadioButton)
            .aria_label(name)
            .when_some(line.note.clone(), |row, note| row.aria_description(note))
            .aria_toggled(accesskit::Toggled::from(is_chosen))
            .aria_position_in_set(index + 1)
            .aria_size_of_set(count)
            .when(is_chosen, |row| row.aria_active_descendant())
            .relative()
            .min_h(sizes::ROW_HEIGHT)
            .px(sizes::ROW_PADDING_X)
            .py(sizes::ROW_PADDING_Y)
            .rounded(sizes::RADIUS_CONTROL)
            .bg(Hsla::from(theme.surface.hover).opacity(hover))
            .child(layer(
                mark,
                theme.surface.hover,
                theme.selection.bar_unfocused,
            ))
            .child(layer(lit, theme.accent.fill, theme.accent.line))
            .child(
                div()
                    .relative()
                    .flex()
                    .gap_2()
                    .children(start)
                    .child(text)
                    .child(icon(IconName::Check, check)),
            )
            .when(line.can_be_chosen, |row| {
                row.on_hover(cx.listener(move |view, is_over, _, cx| {
                    view.choices_mut(which).hover(index, *is_over, cx);
                    cx.notify();
                }))
                .on_click(cx.listener(
                    move |view, _: &ClickEvent, window, cx| {
                        view.choose(which, index, window, cx);
                    },
                ))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_flechas_saltan_lo_que_no_se_puede_y_dan_la_vuelta() {
        let some = [true, false, true, false];
        for (can, chosen, forward, expected) in [
            (&some[..], Some(0), true, Some(2)),
            (&some, Some(2), true, Some(0)),
            (&some, Some(0), false, Some(2)),
            (&some, None, true, Some(0)),
            (&some, None, false, Some(2)),
            // La elegida ha dejado de valer.
            (&some, Some(1), true, Some(2)),
            (&some, Some(1), false, Some(0)),
            (&[true], Some(0), true, Some(0)),
            (&[false; 3], Some(0), true, None),
            (&[], None, true, None),
            (&[], None, false, None),
        ] {
            assert_eq!(next(can, chosen, forward), expected, "{can:?} {chosen:?}");
        }
    }
}
