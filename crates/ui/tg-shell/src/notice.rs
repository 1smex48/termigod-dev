//! La tira de un aviso, debajo del dock o dentro de un panel.
//!
//! Es una propuesta que falta que vea el usuario (nota 0013).

use gpui::{
    Animation, AnimationElement, AnimationExt as _, App, Div, ElementId, Hsla,
    InteractiveElement as _, ParentElement as _, Role, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, div,
};
use gpui_component::{Icon, IconName, Sizable as _};
use tg_ui::{Theme, motion, sizes};

/// La tira, sin nada dentro ni alto.
pub(crate) fn strip(cx: &App) -> Div {
    let theme = Theme::of(cx);
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .bg(theme.surface.panel)
        .border_t(sizes::SEPARATOR)
        .border_color(theme.border.separator)
        .text_size(sizes::TEXT_SMALL.size)
        .line_height(sizes::TEXT_SMALL.line_height)
        .text_color(theme.text.primary)
}

/// El texto, con su primera letra en mayúscula.
pub(crate) fn capitalized(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// El dibujo de delante.
pub(crate) fn mark(icon: IconName, color: impl Into<Hsla>) -> Icon {
    Icon::new(icon)
        .with_size(sizes::ICON_SMALL)
        .flex_none()
        .text_color(color.into())
}

/// Un texto suelto que también le llega a un lector de pantalla: GPUI solo cuenta lo que
/// lleva identificador y papel. `id` no se repite dentro de lo que lo contiene.
pub(crate) fn spoken(
    id: impl Into<ElementId>,
    role: Role,
    text: impl Into<SharedString>,
) -> Stateful<Div> {
    let text = text.into();
    let spoken = div().id(id).role(role);
    // El nombre de una etiqueta es su valor: `aria_label` no se leería.
    let spoken = match role {
        Role::Label => spoken.aria_value(text.clone()),
        _ => spoken.aria_label(text.clone()),
    };
    spoken.child(text)
}

/// Cómo entra. Su sitio lo tiene desde el primer fotograma, y lo que se desliza es ella:
/// lo que tiene encima cambia de tamaño una sola vez.
pub(crate) fn arrive(strip: Div, id: impl Into<ElementId>) -> AnimationElement<Div> {
    strip.with_animation(
        id,
        Animation::new(motion::DURATION_NORMAL).with_easing(motion::EASING_ENTER.curve()),
        |strip, progress| {
            strip
                .opacity(progress)
                .top(motion::DISTANCE_MEDIUM * (1. - progress))
        },
    )
}

#[cfg(test)]
mod tests {
    use gpui::Element as _;

    use super::*;

    #[test]
    fn un_texto_suelto_se_puede_leer_en_voz_alta() {
        // El nombre de una etiqueta suelta, para un lector, es su valor.
        for (role, is_label) in [
            (Role::Alert, true),
            (Role::Status, true),
            (Role::Label, false),
        ] {
            let text = spoken("aviso", role, "Algo ha ido mal");
            assert_eq!(text.a11y_role(), Some(role));
            // El tipo es de `accesskit`, que aquí no se nombra: lo decide la llamada.
            let mut node = Default::default();
            text.write_a11y_info(&mut node);
            let read = if is_label { node.label() } else { node.value() };
            assert_eq!(read, Some("Algo ha ido mal"), "{role:?}");
        }
    }
}
