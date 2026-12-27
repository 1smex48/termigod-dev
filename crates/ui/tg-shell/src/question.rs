//! Una pregunta con botones, encima de la ventana: antes de cortarle el trabajo a un agente, o de
//! quitar de la vista uno que trabaja.
//!
//! No es el diálogo de GPUI Kit (`open_dialog`): ese va fuera de [`Shell`], al cerrarse deja la
//! ventana sin foco un rato, y no habría cómo parar una tecla que sigue apretada. Los botones sí
//! son los suyos.
//!
//! Aquí solo se pinta y se elige. Qué se pregunta y qué hace cada respuesta lo sabe [`Shell`]
//! (`src/shell/questions.rs`).

use gpui::{
    App, ClickEvent, Context, Div, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Render, Role, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div,
};
use gpui_component::FocusTrapElement as _;
use gpui_component::button::{Button, ButtonVariants as _};
use tg_types::{PanelSpec, SessionId};
use tg_ui::{Passage, Theme, motion, sizes};

use crate::palette;
use crate::shell::Shell;

/// Lo que se puede contestar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Answer {
    /// Dejarlo todo como está.
    Cancel,
    /// Cerrar el panel. La sesión sigue.
    Close(PanelSpec),
    /// Parar la sesión y cerrar su panel.
    StopAndClose(PanelSpec, SessionId),
    Stop(SessionId),
    Archive(SessionId),
    CloseWindow,
}

/// Una pregunta: lo que dice y lo que se puede contestar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Asked {
    pub(crate) title: SharedString,
    pub(crate) text: SharedString,
    /// Los botones, de izquierda a derecha. El último hace lo que se había pedido, y es el que
    /// se destaca.
    pub(crate) answers: Vec<(&'static str, Answer)>,
    /// Cuál tiene el foco al abrirse, que es el que se pulsa con Intro. El último solo si no
    /// corta nada.
    pub(crate) first: usize,
}

/// La pregunta abierta. Ocupa la ventana entera, para que lo de debajo no reciba el ratón.
pub(crate) struct Question {
    shell: WeakEntity<Shell>,
    asked: Asked,
    focus: FocusHandle,
    /// El foco de cada botón.
    buttons: Vec<FocusHandle>,
    arrival: Passage,
    #[cfg(test)]
    renders: usize,
}

impl Question {
    pub(crate) fn new(shell: WeakEntity<Shell>, asked: Asked, cx: &mut Context<Self>) -> Self {
        let buttons = asked.answers.iter().map(|_| cx.focus_handle());
        let buttons = buttons.collect();
        Self {
            shell,
            asked,
            focus: cx.focus_handle(),
            buttons,
            arrival: Passage::start(motion::DURATION_SLOW, cx),
            #[cfg(test)]
            renders: 0,
        }
    }

    /// Lo que se pregunta ha cambiado, como cuántas trabajan. Los botones son los mismos.
    pub(crate) fn set(&mut self, asked: Asked, cx: &mut Context<Self>) {
        if self.asked != asked {
            self.asked = asked;
            cx.notify();
        }
    }

    fn answer(&self, answer: Answer, window: &mut Window, cx: &mut Context<Self>) {
        // Si la ventana ya no está, no hay nada que contestar.
        _ = (self.shell).update(cx, |shell, cx| shell.answer(answer, None, window, cx));
    }

    /// Un segundo clic seguido no contesta: es la otra mitad del que la ha abierto, y cae en lo
    /// que haya salido debajo del ratón.
    fn on_click(
        answer: Answer,
        cx: &Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |question, event: &ClickEvent, window, cx| {
            if event.click_count() <= 1 {
                question.answer(answer, window, cx);
            }
        })
    }

    /// Escape es «Cancelar». Mientras no se suelte no es para nadie: el agente se interrumpiría.
    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if key.key == "escape" && !key.modifiers.modified() {
            cx.stop_propagation();
            _ = (self.shell).update(cx, |shell, cx| {
                shell.answer(Answer::Cancel, Some("escape"), window, cx);
            });
        }
    }

    /// El cuadro, y lo que es para un lector de pantalla. `left` es lo que le falta para llegar
    /// a su sitio, de 1 a 0.
    fn dialog(&self, left: f32, cx: &Context<Self>) -> Stateful<Div> {
        let theme = Theme::of(cx);
        let Asked {
            title,
            text,
            answers,
            ..
        } = &self.asked;
        let last = answers.len().saturating_sub(1);
        let buttons = answers.iter().zip(&self.buttons).enumerate();
        let buttons = buttons.map(|(at, ((label, answer), focus))| {
            let button = Button::new(("answer", at))
                .debug_selector(move || format!("answer-{at}"))
                .label(*label)
                .track_focus(focus)
                .on_click(Self::on_click(*answer, cx));
            if at == last { button.primary() } else { button }
        });
        let buttons: Vec<_> = buttons.collect();
        div()
            .id("question")
            .debug_selector(|| "question".to_owned())
            .role(Role::AlertDialog)
            .aria_label(title.clone())
            .aria_description(text.clone())
            .occlude()
            .relative()
            .top(motion::DISTANCE_MEDIUM * left)
            .opacity(1. - left)
            .flex()
            .flex_col()
            .gap_2()
            .w_full()
            .max_w(palette::WIDTH)
            .p_4()
            .rounded(sizes::RADIUS_OVERLAY)
            .border(sizes::SEPARATOR)
            .border_color(theme.border.separator)
            .bg(theme.surface.panel)
            .shadow_lg()
            .text_color(theme.text.secondary)
            .text_size(sizes::TEXT.size)
            .line_height(sizes::TEXT.line_height)
            .child(
                div()
                    // Lo que ocupa la más larga, con un nombre entero: la pregunta va al final.
                    .line_clamp(3)
                    .text_color(theme.text.primary)
                    .text_size(sizes::TEXT_HEADING.size)
                    .line_height(sizes::TEXT_HEADING.line_height)
                    .font_weight(sizes::TEXT_HEADING.weight)
                    .child(title.clone()),
            )
            .child(text.clone())
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap_2()
                    .pt_2()
                    .children(buttons),
            )
    }
}

impl Focusable for Question {
    /// El del botón que se pulsa con Intro.
    fn focus_handle(&self, _: &App) -> FocusHandle {
        let first = self.buttons.get(self.asked.first);
        first.unwrap_or(&self.focus).clone()
    }
}

impl Render for Question {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.renders += 1;
        }
        let left = self
            .arrival
            .step(window, cx)
            .map_or(0., |progress| 1. - motion::EASING_ENTER.curve()(progress));
        let question = self
            .dialog(left, cx)
            // El foco da la vuelta entre los botones: fuera de aquí se iría a algo tapado.
            .focus_trap("question-focus", &self.focus);
        div()
            .id("around-question")
            .occlude()
            .on_key_down(cx.listener(Self::on_key_down))
            .flex()
            .flex_col()
            .items_center()
            .size_full()
            .px_4()
            .pt(sizes::BAR_HEIGHT * 2.)
            .pb_4()
            .on_click(Self::on_click(Answer::Cancel, cx))
            .child(question)
    }
}

/// Lo que miran los tests, que están en `src/shell/questions/tests.rs`.
#[cfg(test)]
impl Question {
    pub(crate) fn asked(&self) -> &Asked {
        &self.asked
    }

    /// Lo que oye un lector de pantalla: qué es, cómo se llama y qué más dice.
    pub(crate) fn heard(&self, cx: &Context<Self>) -> (Option<Role>, [Option<String>; 2]) {
        use gpui::Element as _;
        let dialog = self.dialog(0., cx);
        // El tipo es de `accesskit`, que aquí no se nombra: lo decide la llamada.
        let mut node = Default::default();
        dialog.write_a11y_info(&mut node);
        let says = [node.label(), node.description()];
        (dialog.a11y_role(), says.map(|text| text.map(str::to_owned)))
    }

    /// Lo que pone el botón que tiene el foco.
    pub(crate) fn focused(&self, window: &Window) -> Option<&'static str> {
        let mut buttons = self.buttons.iter().zip(&self.asked.answers);
        let focused = buttons.find(|(focus, _)| focus.is_focused(window));
        focused.map(|(_, (label, _))| *label)
    }

    pub(crate) fn renders(&self) -> usize {
        self.renders
    }
}
