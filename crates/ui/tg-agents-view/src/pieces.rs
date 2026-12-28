//! Lo que comparten la barra y el cuadro de «nueva sesión»: botones y textos con lo que les
//! falta a los de GPUI Kit, y cómo se cuenta un agente.

use gpui::{
    Div, ElementId, FocusHandle, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Pixels, Role, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _, Window, div,
};
use gpui_component::live_region::LiveRegion;
use tg_core::session::{AgentVersion, DetectError, FoundAgent, VersionCheck};
use tg_ui::names::{self, capitalized, one_line, quoted};
use tg_ui::sizes::TextSize;
use tg_ui::{Tone, sizes};

use crate::new_session::News;
use crate::rows::sentence;

/// Un botón sin el dibujo de GPUI Kit, para lo que va sobre el granate o lleva dos colores.
/// `name` es lo que oye un lector de pantalla. Mientras no se le dé un foco, es solo para el
/// ratón.
pub(crate) fn own_button(id: &'static str, name: impl Into<SharedString>) -> Stateful<Div> {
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
pub(crate) fn ringed(
    button: impl IntoElement,
    focus: &FocusHandle,
    color: Tone,
    window: &Window,
) -> Div {
    ringed_inside(button, Pixels::ZERO, focus, color, window)
}

/// Como [`ringed`], con un botón que se dibuja `margin` más pequeño que la zona en la que se
/// puede pulsar: el anillo va alrededor del dibujo.
pub(crate) fn ringed_inside(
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
pub(crate) fn text_like(element: Div, size: TextSize) -> Div {
    element
        .text_size(size.size)
        .line_height(size.line_height)
        .font_weight(size.weight)
}

/// El texto, para pintarlo: una ruta de Windows que no quepa en una línea se corta detrás de una
/// barra invertida, y no detrás de la unidad ni en mitad de un nombre.
///
/// Unicode no deja cortar al lado de una barra invertida, y sí detrás de los dos puntos: sin esto,
/// de `C:\carpeta` sale `C:` al final de una línea. Lo dicen dos caracteres que no se ven, así que
/// es solo para pintar: a un lector de pantalla le va el texto como está.
pub(crate) fn breakable(text: &str) -> SharedString {
    /// Aquí no se corta (U+2060, `WORD JOINER`).
    const TOGETHER: char = '\u{2060}';
    /// Aquí se puede cortar (U+200B, `ZERO WIDTH SPACE`).
    const APART: char = '\u{200B}';
    let mut shown = String::with_capacity(text.len());
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        shown.push(letter);
        match (letter, letters.peek()) {
            (':', Some('\\')) => shown.push(TOGETHER),
            // Las dos con las que empieza la de un servidor van juntas.
            ('\\', Some(next)) if *next != '\\' => shown.push(APART),
            _ => {}
        }
    }
    shown.into()
}

/// Un texto que le llega también a un lector de pantalla.
pub(crate) fn spoken(id: &'static str, role: Role, text: SharedString) -> Stateful<Div> {
    let element = div().id(id).role(role).child(breakable(&text));
    // El nombre de una etiqueta es su valor: `aria_label` no se leería.
    if role == Role::Label {
        element.aria_value(text)
    } else {
        element.aria_label(text)
    }
}

/// Cómo ha ido una sesión recién creada. Se oye al salir, sin quitarle el foco a nadie.
pub(crate) fn news_line(id: &'static str, news: &News) -> LiveRegion {
    LiveRegion::new(id, format!("{} {}.", quoted(&news.name), news.summary()))
}

/// Lo que dice el núcleo, como una frase: con su mayúscula, su punto y en una línea.
///
/// Las órdenes las pone entre comillas invertidas, que con la letra de la app se montan en la que
/// tienen delante: aquí van entre las demás comillas.
pub(crate) fn told(text: &str) -> String {
    let mut parts = one_line(text);
    if parts.matches('`').count().is_multiple_of(2) {
        while parts.contains('`') {
            parts = parts.replacen('`', "«", 1).replacen('`', "»", 1);
        }
    }
    sentence(capitalized(&parts))
}

/// Cómo está un agente en este equipo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AgentLine {
    pub(crate) mark: Mark,
    /// Su nombre, y la versión si se sabe.
    pub(crate) name: String,
    /// Lo que hay que saber de él, si hay algo.
    pub(crate) note: Option<String>,
}

/// El dibujo de un agente.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mark {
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
    pub(crate) fn of(agent: &FoundAgent) -> Self {
        let name = names::name(&agent.agent.name);
        let (mark, version, note) = Self::parts(agent);
        Self {
            mark,
            name: version.map_or_else(|| name.clone(), |version| format!("{name} {version}")),
            note: note.as_deref().map(capitalized),
        }
    }

    /// Lo mismo, con la versión debajo: siempre dos líneas, para que ocupe igual esté como esté.
    /// Y dice también si no se ha probado, que en [`agents_note`] va de todos juntos.
    pub(crate) fn in_two(agent: &FoundAgent) -> Self {
        let (mark, version, note) = Self::parts(agent);
        let is_untested = mark == Mark::Fine && !agent.agent.verified;
        let untested = is_untested.then(|| "sin probar todavía con Termigod".to_owned());
        let version = version.map(|version| version.to_string());
        let parts: Vec<_> = [version, note, untested].into_iter().flatten().collect();
        Self {
            mark,
            name: names::name(&agent.agent.name),
            note: Some(capitalized(&parts.join(" · "))),
        }
    }

    /// Su dibujo, su versión y qué hay que saber de él.
    fn parts(agent: &FoundAgent) -> (Mark, Option<AgentVersion>, Option<String>) {
        let minimum = agent.agent.minimum_version;
        let unknown = "no se sabe su versión: puede no decir en qué está";
        match &agent.found {
            Ok(installed) => match installed.version {
                VersionCheck::Supported(version) => (Mark::Fine, Some(version), None),
                VersionCheck::Older(version) => {
                    let note = format!("anterior a la {minimum}: puede no decir en qué está");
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
                (mark, None, Some(one_line(&error.to_string())))
            }
        }
    }
}

/// Lo que hay que decir de todos juntos: con cuáles no se ha probado Termigod, o qué hacer si no
/// se puede usar ninguno.
pub(crate) fn agents_note(agents: &[FoundAgent]) -> Option<String> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn una_ruta_se_corta_por_sus_barras() {
        for (text, expected) in [
            (r"Carpeta C:\uno\dos tres", r"Carpeta C:~\|uno\|dos tres"),
            (r"\\servidor\uno", r"\\|servidor\|uno"),
            (r"C:\", r"C:~\"),
            ("/uno/dos: tres", "/uno/dos: tres"),
            ("termigod/arreglar", "termigod/arreglar"),
            ("", ""),
        ] {
            let shown = breakable(text)
                .replace('\u{2060}', "~")
                .replace('\u{200B}', "|");
            assert_eq!(shown, expected);
        }
    }

    #[test]
    fn lo_que_dice_el_nucleo_es_una_frase() {
        for (text, expected) in [
            ("no está", "No está."),
            ("dos\nlíneas…", "Dos líneas…"),
            (
                "pon `git lfs pull` o `x` ahí",
                "Pon «git lfs pull» o «x» ahí.",
            ),
            ("una ` suelta", "Una ` suelta."),
        ] {
            assert_eq!(told(text), expected);
        }
    }
}
