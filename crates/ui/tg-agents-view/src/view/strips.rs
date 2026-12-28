//! Lo que va debajo de la lista: los avisos y la pregunta.

use gpui::{
    AnimationExt as _, AnyElement, ClickEvent, Context, Div, InteractiveElement as _,
    IntoElement as _, ParentElement as _, Role, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, div, relative,
};
use gpui_component::button::Button;
use gpui_component::{FocusableExt as _, Icon, Sizable as _};
use gpui_kit_assets::IconName;
use tg_ui::{Theme, Tone, motion, sizes};

use super::{AgentsView, Asked};
use crate::pieces::{breakable, news_line, ringed, spoken, text_like};
use crate::rows::Notice;

/// Lo que puede ocupar una pregunta, o los avisos, del alto de la barra: con más, su texto se
/// desplaza y los botones siguen a la vista. Es una propuesta.
const MOST_OF_THE_BAR: f32 = 0.6;

/// Un aviso, como se ve y como se oye.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct NoticeLook {
    pub(super) id: &'static str,
    icon: IconName,
    pub(super) color: Tone,
    pub(super) role: Role,
    pub(super) text: SharedString,
}

impl NoticeLook {
    pub(super) fn of(notice: &Notice, theme: &Theme) -> Self {
        let (id, icon, color, role, text) = match notice {
            Notice::Down => (
                "down",
                IconName::CircleX,
                theme.status.error,
                Role::Alert,
                "Las sesiones han dejado de funcionar. Cierra Termigod y vuelve a abrirlo.".into(),
            ),
            Notice::OtherApp => (
                "other-app",
                IconName::Info,
                theme.text.secondary,
                Role::Status,
                "Las sesiones las lleva otra ventana de Termigod. Aquí solo se ven.".into(),
            ),
            Notice::Problem(text) => (
                "problem",
                IconName::CircleX,
                theme.status.error,
                Role::Alert,
                text.clone(),
            ),
            Notice::NotRestored => (
                "not-restored",
                IconName::TriangleAlert,
                theme.status.warning,
                Role::Alert,
                "No se ha reanudado ninguna sesión, porque las dos últimas veces Termigod se \
                 cerró nada más hacerlo. Reanúdalas de una en una."
                    .into(),
            ),
        };
        Self {
            id,
            icon,
            color,
            role,
            text,
        }
    }
}

impl AgentsView {
    /// Lo que hay que decir de todas las sesiones. El texto va entero, aunque ocupe varias
    /// líneas: es lo que hay que leer para arreglarlo.
    ///
    /// Con una pregunta abierta no se ven: en una barra baja no caben los dos, y hay que poder
    /// contestarla. Siguen ahí sin ocupar nada, como lo que se anuncia, para que al volver a verse
    /// no se oigan otra vez.
    pub(super) fn notices(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
        if self.rows.notices.is_empty() {
            return None;
        }
        let notices = self.rows.notices.iter().map(|notice| {
            let NoticeLook {
                id,
                icon,
                color,
                role,
                text,
            } = NoticeLook::of(notice, Theme::of(cx));
            let icon = Icon::new(icon)
                .with_size(sizes::ICON_SMALL)
                .flex_none()
                .text_color(gpui::Hsla::from(color));
            text_like(strip(cx), sizes::TEXT_SMALL)
                .debug_selector(move || id.to_owned())
                .flex()
                .items_center()
                .gap_2()
                .min_h(sizes::STATUS_BAR_HEIGHT)
                .px(sizes::ROW_PADDING_X)
                .py(sizes::ROW_PADDING_Y)
                .child(icon)
                .child(spoken(id, role, text).flex_1().min_w_0())
        });
        let most = if self.asked.is_some() {
            0.
        } else {
            MOST_OF_THE_BAR
        };
        let notices = div()
            .id("notices")
            .debug_selector(|| "notices".to_owned())
            .flex_none()
            .w_full()
            .max_h(relative(most))
            .overflow_y_scroll()
            .children(notices);
        Some(notices)
    }

    /// Que una que se ha creado con el cuadro cerrado tiene avisos. Va aquí, y no encima de la
    /// ventana, porque llega mientras se hace otra cosa.
    pub(super) fn untold(&self, window: &Window, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let news = self.untold.read(cx).first()?;
        if self.asked.is_some() {
            return None;
        }
        let theme = Theme::of(cx);
        let button = |id: &'static str, label, focus, is_shown| {
            let button = Button::new(id)
                .debug_selector(move || id.to_owned())
                .label(label)
                .small()
                .focus_ring(false)
                .track_focus(focus)
                .on_click(cx.listener(move |view, click: &ClickEvent, _, cx| {
                    // El segundo de uno doble sería para la siguiente.
                    if click.click_count() <= 1 {
                        (view.untold).update(cx, |untold, cx| untold.answer(is_shown, cx));
                    }
                }));
            ringed(button, focus, theme.focus.ring, window)
        };
        let icon = Icon::new(IconName::TriangleAlert)
            .with_size(sizes::ICON_SMALL)
            .flex_none()
            .text_color(gpui::Hsla::from(theme.status.warning));
        let strip = text_like(strip(cx), sizes::TEXT_SMALL)
            .id(("untold", news.session.get()))
            .debug_selector(|| "untold".to_owned())
            .flex()
            .flex_col()
            .gap_2()
            .p(sizes::PANEL_PADDING)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(icon)
                    .child(news_line("untold-text", news).flex_1().min_w_0()),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap_2()
                    .child(button("hush", "Quitar", &self.buttons.hush, false))
                    .child(button("show", "Ver", &self.buttons.show, true)),
            );
        Some(strip)
    }

    /// La pregunta abierta, que llega poco a poco.
    pub(super) fn question(&self, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        let asked = self.asked.as_ref()?;
        let arrival =
            gpui::Animation::new(motion::DURATION_NORMAL).with_easing(motion::EASING_ENTER.curve());
        // Su sitio lo tiene desde el primer fotograma: la lista cambia de alto una sola vez. Y lleva
        // su número: los botones de otra son otros, y apretar en una y soltar en otra no es pulsar.
        let question = question_strip(asked, window, cx).with_animation(
            ("question-arrives", asked.number),
            arrival,
            |question, progress| {
                question
                    .opacity(progress)
                    .top(motion::DISTANCE_MEDIUM * (1. - progress))
            },
        );
        Some(question.into_any_element())
    }
}

/// Una pregunta con sus botones.
pub(super) fn question_strip(
    asked: &Asked,
    window: &Window,
    cx: &Context<AgentsView>,
) -> Stateful<Div> {
    let number = asked.number;
    let losses = asked.words.losses.iter();
    let losses = losses.map(|loss| {
        text_like(div(), sizes::TEXT_SMALL)
            .text_color(Theme::of(cx).text.secondary)
            .child(loss.clone())
    });
    let text = div()
        .id("text")
        .debug_selector(|| "question-text".to_owned())
        .flex()
        .flex_col()
        .gap_1()
        .min_h_0()
        .overflow_y_scroll()
        .child(breakable(&asked.words.question))
        .children(losses);
    let answers = std::iter::zip(&asked.words.answers, &asked.focuses);
    let answers = answers
        .enumerate()
        .map(|(index, ((answer, label), focus))| {
            let answer = *answer;
            let button = Button::new(("answer", index))
                .debug_selector(move || format!("answer-{answer:?}"))
                .label(*label)
                .small()
                .focus_ring(false)
                .track_focus(focus)
                .on_click(cx.listener(move |view, click: &ClickEvent, window, cx| {
                    view.on_answer(number, answer, click, window, cx);
                }));
            // Una respuesta más larga que la barra se corta, y no se sale.
            ringed(button, focus, Theme::of(cx).focus.ring, window).max_w_full()
        });
    strip(cx)
        .id("question")
        .debug_selector(|| "question".to_owned())
        .role(asked.role())
        .aria_label(asked.words.aloud())
        .relative()
        .flex()
        .flex_col()
        .gap_2()
        .max_h(relative(MOST_OF_THE_BAR))
        .p(sizes::PANEL_PADDING)
        .child(text)
        .child(
            div()
                .flex()
                .flex_none()
                .flex_wrap()
                .justify_end()
                .gap_2()
                .children(answers),
        )
}

impl Asked {
    /// La que coge el foco es un diálogo; la que llega mientras se hace otra cosa, un aviso.
    pub(super) fn role(&self) -> Role {
        if self.took_focus {
            Role::AlertDialog
        } else {
            Role::Alert
        }
    }
}

/// Una tira, con la línea que la separa de lo de encima.
fn strip(cx: &Context<AgentsView>) -> Div {
    let theme = Theme::of(cx);
    div()
        .flex_none()
        .w_full()
        .bg(theme.surface.panel)
        .border_t(sizes::SEPARATOR)
        .border_color(theme.border.separator)
        .text_color(theme.text.primary)
}
