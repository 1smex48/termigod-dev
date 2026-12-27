//! La primera pantalla: qué es esto, cómo se empieza y con qué agentes se puede contar.

use gpui::{
    Context, Div, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, relative,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{Disableable as _, FocusableExt as _, Icon, Sizable as _};
use gpui_kit_assets::IconName;
use tg_core::session::{DetectError, FoundAgent, VersionCheck};
use tg_ui::names::{self, capitalized, one_line};
use tg_ui::{Theme, Tone, sizes};

use super::AgentsView;
use super::hint::NEW_SESSION;
use super::render::{ringed, text_like};
use super::strips::spoken;

/// Cómo está un agente en este equipo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct AgentLine {
    pub(super) mark: Mark,
    /// Su nombre, y la versión si se sabe.
    pub(super) name: String,
    /// Lo que hay que saber de él, si hay algo.
    pub(super) note: Option<String>,
}

/// El dibujo de un agente.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mark {
    /// Se puede usar.
    Fine,
    /// Se puede usar, y puede no ir bien.
    Doubtful,
    /// No está.
    Missing,
    /// Está mal puesto, y se puede arreglar.
    Wrong,
}

impl AgentLine {
    pub(super) fn of(agent: &FoundAgent) -> Self {
        let name = names::name(&agent.agent.name);
        let minimum = agent.agent.minimum_version;
        let unknown = "No se sabe su versión: puede no decir en qué está";
        let (mark, version, note) = match &agent.found {
            Ok(installed) => match installed.version {
                VersionCheck::Supported(version) => (Mark::Fine, Some(version), None),
                VersionCheck::Older(version) => {
                    let note = format!("Anterior a la {minimum}: puede no decir en qué está");
                    (Mark::Doubtful, Some(version), Some(note))
                }
                VersionCheck::Unreadable | VersionCheck::NoAnswer => {
                    (Mark::Doubtful, None, Some(unknown.to_owned()))
                }
            },
            Err(error) => {
                let mark = match error {
                    DetectError::NotInstalled => Mark::Missing,
                    DetectError::ChosenNotFound { .. } | DetectError::NeedsExecutable { .. } => {
                        Mark::Wrong
                    }
                };
                let note = capitalized(&one_line(&error.to_string()));
                (mark, None, Some(note))
            }
        };
        Self {
            mark,
            name: version.map_or_else(|| name.clone(), |version| format!("{name} {version}")),
            note,
        }
    }
}

/// Lo que hay que decir de todos juntos: con cuáles no se ha probado Termigod, o qué hacer si no
/// se puede usar ninguno.
pub(super) fn agents_note(agents: &[FoundAgent]) -> Option<String> {
    let usable = agents.iter().filter(|one| one.found.is_ok());
    if usable.clone().next().is_none() {
        let text = "Instala uno y vuelve a buscar. Si ya lo has hecho, cierra Termigod y vuelve a \
                    abrirlo.";
        return Some(text.to_owned());
    }
    let untested = usable.filter(|one| !one.agent.verified);
    let untested: Vec<_> = untested.map(|one| names::name(&one.agent.name)).collect();
    let (last, others) = untested.split_last()?;
    let names = if others.is_empty() {
        last.clone()
    } else {
        format!("{} y {last}", others.join(", "))
    };
    Some(format!("Sin probar todavía con Termigod: {names}."))
}

impl AgentsView {
    pub(super) fn first_screen(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = Theme::of(cx);
        let new = Button::new("start")
            .debug_selector(|| "start".to_owned())
            .label(NEW_SESSION)
            .primary()
            .focus_ring(false)
            .track_focus(&self.buttons.start)
            .disabled(!self.can_start())
            .on_click(cx.listener(|view, click, window, cx| view.new_session(click, window, cx)));
        let find = Button::new("find")
            .debug_selector(|| "find".to_owned())
            .label(if self.is_finding {
                "Buscando…"
            } else {
                "Volver a buscar"
            })
            .small()
            .focus_ring(false)
            .track_focus(&self.buttons.find)
            .disabled(self.is_finding)
            .on_click(cx.listener(|view, _, _, cx| view.find_agents(cx)));
        let ring = theme.focus.ring;
        let about = "Cada sesión es un agente con una tarea, en su carpeta y su rama. Aquí ves en \
                     qué está cada una y cuál te necesita.";
        let secondary = theme.text.secondary;
        let column = div()
            .flex()
            .flex_col()
            .items_start()
            .gap_3()
            .w_full()
            .max_w(sizes::SIDEBAR_MAX_WIDTH)
            .mx_auto()
            .flex_none()
            .p(sizes::PANEL_PADDING)
            .child(text_like(div(), sizes::TEXT_HEADING).child(
                spoken("title", Role::Heading, "Varios agentes a la vez".into()).aria_level(1),
            ))
            .child(
                div()
                    .text_color(secondary)
                    .child(spoken("about", Role::Label, about.into())),
            )
            .child(ringed(new, &self.buttons.start, ring, window))
            .child(self.found_agents(cx))
            .child(ringed(find, &self.buttons.find, ring, window));
        // El hueco de encima no depende de lo que haya debajo: centrado, el botón cambiaría de
        // sitio al saberse qué agentes hay, que puede ser justo al ir a pulsarlo.
        let above = div().flex_basis(relative(0.2)).flex_shrink(1.);
        // En una barra baja se desplaza.
        div()
            .id("first-screen")
            .debug_selector(|| "first-screen".to_owned())
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .child(above)
            .child(column)
    }

    fn found_agents(&self, cx: &Context<Self>) -> Div {
        let text = Theme::of(cx).text;
        let column = text_like(div(), sizes::TEXT_SMALL)
            .flex()
            .flex_col()
            .gap_2()
            .w_full()
            .text_color(text.secondary);
        let Some(agents) = &self.agents else {
            // Si no se están buscando, es que no se ha podido, y de eso avisa la ventana.
            let text = "Buscando agentes…";
            let looking = self
                .is_finding
                .then(|| spoken("looking", Role::Status, text.into()));
            return column.children(looking);
        };
        let lines = agents.iter().map(|agent| agent_line(agent, cx));
        let note = agents_note(agents);
        column
            .child(spoken(
                "agents-title",
                Role::Label,
                "Agentes en este equipo".into(),
            ))
            .child(
                div()
                    .id("found-agents")
                    .role(Role::List)
                    .aria_label("Agentes en este equipo")
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(lines),
            )
            .children(note.map(|note| spoken("agents-note", Role::Label, note.into())))
    }
}

pub(super) fn agent_line(agent: &FoundAgent, cx: &Context<AgentsView>) -> impl IntoElement + use<> {
    let theme = Theme::of(cx);
    let line = AgentLine::of(agent);
    let (icon, color): (_, Tone) = match line.mark {
        Mark::Fine => (IconName::CircleCheck, theme.status.success),
        Mark::Doubtful => (IconName::TriangleAlert, theme.status.warning),
        Mark::Missing => (IconName::CircleDashed, theme.text.tertiary),
        Mark::Wrong => (IconName::CircleX, theme.status.error),
    };
    let heard = std::iter::once(line.name.clone()).chain(line.note.clone());
    let heard = heard.collect::<Vec<_>>().join(". ");
    let icon = Icon::new(icon)
        .with_size(sizes::ICON_SMALL)
        .flex_none()
        .text_color(Hsla::from(color));
    div()
        .id(SharedString::from(agent.agent.id.to_string()))
        .debug_selector(|| format!("agent-{}", agent.agent.id))
        .role(Role::ListItem)
        .aria_label(heard)
        .flex()
        .gap_2()
        // Los iconos miden 14 px, y la línea, 16.
        .child(
            div()
                .flex()
                .items_center()
                .h(sizes::TEXT_SMALL.line_height)
                .child(icon),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().text_color(theme.text.primary).child(line.name))
                .children(line.note),
        )
}
