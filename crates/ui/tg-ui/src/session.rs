//! Cómo se enseña el estado de una sesión: el icono, el texto y el color
//! (`docs/identidad-visual.md`, punto 7).

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ElementId, FontWeight, InteractiveElement as _, IntoElement, ParentElement,
    RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
};
use gpui_component::tooltip::Tooltip;
use gpui_component::{Icon, Sizable as _};
use gpui_kit_assets::IconName;
use tg_types::{SessionState, WaitReason};

use crate::working::WorkingDots;
use crate::{Theme, Tone, motion, sizes};

/// El estado de una sesión, en una línea: su icono y su nombre. Es la misma pieza en la
/// barra de sesiones y en los paneles.
///
/// Lo que se le añade va detrás, en el color de lo secundario:
///
/// ```no_run
/// # use gpui::{IntoElement, ParentElement};
/// # use tg_types::{SessionId, SessionState};
/// # use tg_ui::SessionStatus;
/// # fn example(session: SessionId, state: SessionState, is_chosen: bool) -> impl IntoElement {
/// SessionStatus::new(("status", session.get()), state)
///     .on_accent(is_chosen)
///     .child("desde 14:32")
/// # }
/// ```
///
/// Al pasar el ratón dice [lo que se sabe de más](session_detail). A un lector de pantalla
/// le llegan el nombre y eso mismo, y no el icono ni lo añadido: eso lo cuenta quien lo
/// pone. Dentro de una fila que ya lo cuenta todo, con [`silent`](Self::silent).
#[derive(IntoElement)]
pub struct SessionStatus {
    id: ElementId,
    state: SessionState,
    label: Option<SharedString>,
    on_accent: bool,
    silent: bool,
    children: Vec<AnyElement>,
}

impl SessionStatus {
    /// La línea de ese estado. `id` no se repite dentro de lo que la contiene.
    pub fn new(id: impl Into<ElementId>, state: SessionState) -> Self {
        Self {
            id: id.into(),
            state,
            label: None,
            on_accent: false,
            silent: false,
            children: Vec::new(),
        }
    }

    /// Si va sobre `accent.fill`, como en una fila seleccionada con foco. De serie, no.
    pub fn on_accent(mut self, on_accent: bool) -> Self {
        self.on_accent = on_accent;
        self
    }

    /// Otras palabras en lugar del nombre del estado, para cuando lo que hay que decir no es uno:
    /// que se está creando, por ejemplo. El icono y los colores siguen siendo los del estado.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Solo se ve: ni dice nada al pasar el ratón, ni le llega a un lector de pantalla. Es para
    /// una fila que cuenta ella todo lo suyo.
    pub fn silent(mut self) -> Self {
        self.silent = true;
        self
    }

    /// De qué color va lo que se le añade, para quien lo ponga fuera: en una línea que se parte
    /// donde no cabe, por ejemplo.
    pub fn rest_tone(state: SessionState, on_accent: bool, cx: &App) -> Tone {
        Colors::of(state, Theme::of(cx), on_accent).rest
    }
}

impl ParentElement for SessionStatus {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for SessionStatus {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = Colors::of(self.state, Theme::of(cx), self.on_accent);
        let icon = match icon(self.state) {
            Some(icon) => Icon::new(icon)
                .with_size(sizes::ICON_SMALL)
                .text_color(colors.icon)
                .into_any_element(),
            None => WorkingDots {
                id: "working".into(),
                lit: colors.icon,
                unlit: colors.unlit,
            }
            .into_any_element(),
        };
        // Con otras palabras, lo que se sabe del estado no viene a cuento.
        let detail = session_detail(self.state).filter(|_| self.label.is_none());
        let label = self.label.unwrap_or_else(|| session_label(self.state));
        div()
            .id(self.id)
            .when(!self.silent, |line| {
                // El nombre de una etiqueta es su valor: `aria_label` no se leería.
                line.role(Role::Label).aria_value(label.clone()).when_some(
                    detail,
                    |line, detail| {
                        line.aria_description(detail)
                            .tooltip_show_delay(motion::DELAY_TOOLTIP)
                            .tooltip(move |window, cx| Tooltip::new(detail).build(window, cx))
                    },
                )
            })
            .flex()
            .items_center()
            .gap_1()
            .min_w_0()
            .text_size(sizes::TEXT_SMALL.size)
            .line_height(sizes::TEXT_SMALL.line_height)
            .text_color(colors.rest)
            .child(icon)
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(colors.name)
                    .when(is_bold(self.state), |name| {
                        name.font_weight(FontWeight::SEMIBOLD)
                    })
                    .child(label),
            )
            .children(self.children)
    }
}

/// El nombre de un estado, con las palabras que se le enseñan al usuario.
pub fn session_label(state: SessionState) -> SharedString {
    let label = match state {
        SessionState::Unknown => "sin estado",
        SessionState::Working => "trabajando",
        SessionState::NeedsAnswer { .. } => "necesita respuesta",
        SessionState::ReadyForReview { failed: false } => "lista para revisar",
        SessionState::ReadyForReview { failed: true } => "acabó con un error",
        SessionState::Idle => "inactiva",
        SessionState::Ended {
            exit_code: None | Some(0),
        } => "terminada",
        SessionState::Ended {
            exit_code: Some(code @ 1..),
        } => return format!("terminada (código {code})").into(),
        // Los de Windows que dicen que algo ha ido muy mal se conocen así.
        SessionState::Ended {
            exit_code: Some(code),
        } => return format!("terminada (código {code:#010X})").into(),
    };
    label.into()
}

/// Lo que se sabe de un estado además de su nombre: qué espera una sesión que necesita
/// respuesta, o por qué no se sabe en qué está.
pub fn session_detail(state: SessionState) -> Option<&'static str> {
    let detail = match state {
        SessionState::Unknown => {
            "El agente no ha dicho todavía en qué está. Algunas versiones no lo dicen nunca"
        }
        SessionState::NeedsAnswer { reason } => match reason? {
            WaitReason::Permission => "Espera permiso para hacer algo",
            WaitReason::Question => "Espera que contestes a una pregunta",
            WaitReason::Auth => "Espera que te identifiques",
        },
        SessionState::Working
        | SessionState::ReadyForReview { .. }
        | SessionState::Idle
        | SessionState::Ended { .. } => return None,
    };
    Some(detail)
}

/// El icono de un estado. «Trabajando» no tiene: lleva los tres puntos.
pub(crate) fn icon(state: SessionState) -> Option<IconName> {
    match state {
        SessionState::Unknown => Some(IconName::CircleQuestionMark),
        SessionState::Working => None,
        SessionState::NeedsAnswer { .. } => Some(IconName::MessageCircleQuestionMark),
        SessionState::ReadyForReview { .. } => Some(IconName::CircleCheck),
        SessionState::Idle => Some(IconName::CircleDashed),
        SessionState::Ended { .. } => Some(IconName::Square),
    }
}

/// Si el nombre va en seminegrita.
pub(crate) fn is_bold(state: SessionState) -> bool {
    matches!(state, SessionState::NeedsAnswer { .. })
}

/// Los colores de la línea de un estado.
pub(crate) struct Colors {
    /// El del icono, y el del punto resaltado de «trabajando».
    pub(crate) icon: Tone,
    /// El de los otros dos puntos.
    pub(crate) unlit: Tone,
    /// El del nombre.
    pub(crate) name: Tone,
    /// El de lo que va detrás.
    pub(crate) rest: Tone,
}

impl Colors {
    pub(crate) fn of(state: SessionState, theme: &Theme, on_accent: bool) -> Self {
        let text = theme.text;
        // El terciario y el granate de línea no se ven bien sobre el relleno granate.
        if on_accent {
            return Self {
                icon: text.on_accent,
                unlit: text.on_accent_secondary,
                name: text.on_accent,
                rest: text.on_accent_secondary,
            };
        }
        let (icon, name) = match state {
            SessionState::Working => (text.primary, text.secondary),
            SessionState::NeedsAnswer { .. } => (theme.accent.line, text.secondary),
            SessionState::ReadyForReview { .. } => (theme.status.success, text.secondary),
            SessionState::Unknown | SessionState::Idle | SessionState::Ended { .. } => {
                (text.tertiary, text.tertiary)
            }
        };
        Self {
            icon,
            unlit: text.tertiary,
            name,
            rest: name,
        }
    }
}

/// Todos los estados, con lo que cambia lo que se enseña de cada uno.
#[cfg(test)]
pub(crate) const ALL: [SessionState; 12] = [
    SessionState::Unknown,
    SessionState::Working,
    SessionState::NeedsAnswer { reason: None },
    SessionState::NeedsAnswer {
        reason: Some(WaitReason::Permission),
    },
    SessionState::NeedsAnswer {
        reason: Some(WaitReason::Question),
    },
    SessionState::NeedsAnswer {
        reason: Some(WaitReason::Auth),
    },
    SessionState::ReadyForReview { failed: false },
    SessionState::ReadyForReview { failed: true },
    SessionState::Idle,
    SessionState::Ended { exit_code: None },
    SessionState::Ended { exit_code: Some(0) },
    SessionState::Ended {
        exit_code: Some(137),
    },
];

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use gpui::{
        AssetSource as _, Context, Corners, Element as _, Hsla, Modifiers, Pixels, Render,
        TestAppContext, VisualTestContext, point, px,
    };

    use super::*;
    use crate::icons::Icons;

    /// Una línea en una ventana, dentro de algo de ese ancho.
    struct Line {
        state: SessionState,
        on_accent: bool,
        width: Pixels,
    }

    impl Render for Line {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let line = SessionStatus::new("status", self.state).on_accent(self.on_accent);
            let since = div()
                .debug_selector(|| "since".to_owned())
                .child("desde 14:32");
            div().flex().items_start().underline().child(
                div()
                    .debug_selector(|| "line".to_owned())
                    .w(self.width)
                    .child(line.child(since)),
            )
        }
    }

    fn open(line: Line, cx: &mut TestAppContext) -> VisualTestContext {
        cx.update(|cx| {
            if !cx.has_global::<gpui_component::Theme>() {
                crate::init(cx);
            }
        });
        let window = cx.add_window(|_, _| line);
        cx.run_until_parked();
        VisualTestContext::from_window(window.into(), cx)
    }

    /// De qué color es cada texto, de izquierda a derecha, y de cuáles son los puntos. El de
    /// un texto lo dice su subrayado, que es lo que GPUI enseña de él.
    fn painted(cx: &mut VisualTestContext) -> (Vec<Tone>, HashSet<Tone>) {
        cx.update(|window, cx| {
            let theme = Theme::of(cx);
            let text = theme.text;
            let tones = [
                text.primary,
                text.secondary,
                text.tertiary,
                text.on_accent,
                text.on_accent_secondary,
            ];
            let tone = |color: Hsla| {
                let tone = tones.into_iter().find(|tone| Hsla::from(*tone) == color);
                tone.unwrap_or_else(|| panic!("{color:?} no es un color de texto"))
            };
            let mut texts = window.painted_underlines();
            texts.sort_by(|a, b| a.bounds.origin.x.partial_cmp(&b.bounds.origin.x).unwrap());
            let texts = texts.iter().map(|text| text.color);
            let quads = window.painted_quads();
            let dots = quads.iter().filter_map(|quad| quad.background.as_solid());
            (texts.map(tone).collect(), dots.map(tone).collect())
        })
    }

    #[gpui::test]
    fn pinta_los_colores_que_dice(cx: &mut TestAppContext) {
        for state in ALL {
            for on_accent in [false, true] {
                let line = Line {
                    state,
                    on_accent,
                    width: px(300.),
                };
                let mut cx = open(line, cx);
                let (texts, dots) = painted(&mut cx);
                let theme = cx.update(|_, cx| Theme::of(cx));
                let colors = Colors::of(state, theme, on_accent);
                assert_eq!(texts, [colors.name, colors.rest], "{state:?}");
                let expected = match state {
                    SessionState::Working => HashSet::from([colors.icon, colors.unlit]),
                    _ => HashSet::new(),
                };
                assert_eq!(dots, expected, "{state:?}");
            }
        }
    }

    /// Si no cabe, se corta el nombre: lo de detrás se ve, y la fila no cambia de alto.
    #[gpui::test]
    fn si_no_cabe_se_corta_el_nombre(cx: &mut TestAppContext) {
        for state in ALL {
            for width in [px(300.), px(120.)] {
                let line = Line {
                    state,
                    on_accent: false,
                    width,
                };
                let mut cx = open(line, cx);
                let [line, since] = ["line", "since"].map(|name| cx.debug_bounds(name).unwrap());
                let height = sizes::SESSION_STATUS_HEIGHT;
                assert_eq!(line.size.height, height, "{state:?}, {width}");
                assert!(since.right() <= line.right(), "{state:?}, {width}");
            }
        }
    }

    /// Los nombres quedan en columna, lleven un icono o los tres puntos.
    #[gpui::test]
    fn los_puntos_ocupan_lo_que_un_icono(cx: &mut TestAppContext) {
        // Sus nombres miden lo mismo, así que lo de detrás empieza en el mismo sitio.
        let since = [SessionState::Working, SessionState::Unknown].map(|state| {
            let line = Line {
                state,
                on_accent: false,
                width: px(300.),
            };
            let mut cx = open(line, cx);
            let texts = [cx.debug_bounds("line"), cx.debug_bounds("since")];
            let [line, since] = texts.map(Option::unwrap);
            since.left() - line.left()
        });
        assert_eq!(since[0], since[1]);
    }

    /// Ni se encogen si falta sitio, ni salen cuadrados.
    #[gpui::test]
    fn los_puntos_son_redondos_y_no_se_encogen(cx: &mut TestAppContext) {
        let line = Line {
            state: SessionState::Working,
            on_accent: false,
            width: px(120.),
        };
        let mut cx = open(line, cx);
        let (dots, scale) = cx.update(|window, _| (window.painted_quads(), window.scale_factor()));
        let radius = sizes::radius_full(sizes::WORKING_DOT).scale(scale);
        // GPUI parte uno redondo en trozos, y el de dentro es un rectángulo.
        let is_round = dots
            .iter()
            .any(|dot| dot.corner_radii == Corners::all(radius));
        assert!(is_round);
        let whole = dots.iter().map(|dot| dot.bounds);
        let whole = whole.reduce(|all, dot| all.union(&dot)).unwrap();
        assert_eq!(whole.size.width, sizes::ICON_SMALL.scale(scale));
    }

    #[gpui::test]
    fn al_pasar_el_raton_dice_lo_que_sabe_de_mas(cx: &mut TestAppContext) {
        for state in ALL {
            let line = Line {
                state,
                on_accent: false,
                width: px(300.),
            };
            let mut cx = open(line, cx);
            // Lo único que lleva fondo es el tooltip.
            let quads = |cx: &mut VisualTestContext| {
                cx.run_until_parked();
                cx.update(|window, _| window.painted_quads().len())
            };
            let before = quads(&mut cx);
            cx.simulate_mouse_move(point(px(20.), px(8.)), None, Modifiers::none());
            cx.executor().advance_clock(motion::DELAY_TOOLTIP * 9 / 10);
            assert_eq!(quads(&mut cx), before, "{state:?}");
            cx.executor().advance_clock(motion::DELAY_TOOLTIP / 5);
            let has_tooltip = quads(&mut cx) > before;
            assert_eq!(has_tooltip, session_detail(state).is_some(), "{state:?}");
        }
    }

    /// Lo que le llega a un lector de pantalla: el nombre y la descripción.
    fn spoken(state: SessionState, cx: &mut TestAppContext) -> (String, Option<String>) {
        let window = cx.add_empty_window();
        window.update(|window, cx| {
            let line = SessionStatus::new("status", state).render(window, cx);
            let line = line.into_element();
            assert_eq!(line.a11y_role(), Some(Role::Label));
            // El tipo es de `accesskit`, que aquí no se nombra: lo decide la llamada.
            let mut node = Default::default();
            line.write_a11y_info(&mut node);
            // AccessKit saca el nombre de una etiqueta de su valor, y no de `label`.
            let name = node.value().unwrap().to_owned();
            (name, node.description().map(str::to_owned))
        })
    }

    #[gpui::test]
    fn cada_estado_se_lee_y_se_oye_con_sus_palabras(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let words = [
            (
                "sin estado",
                Some(
                    "El agente no ha dicho todavía en qué está. Algunas versiones no lo dicen nunca",
                ),
            ),
            ("trabajando", None),
            ("necesita respuesta", None),
            ("necesita respuesta", Some("Espera permiso para hacer algo")),
            (
                "necesita respuesta",
                Some("Espera que contestes a una pregunta"),
            ),
            ("necesita respuesta", Some("Espera que te identifiques")),
            ("lista para revisar", None),
            ("acabó con un error", None),
            ("inactiva", None),
            ("terminada", None),
            ("terminada", None),
            ("terminada (código 137)", None),
        ];
        for (state, (label, detail)) in ALL.into_iter().zip(words) {
            assert_eq!(session_label(state), label, "{state:?}");
            assert_eq!(session_detail(state), detail, "{state:?}");
            let expected = (label.to_owned(), detail.map(str::to_owned));
            assert_eq!(spoken(state, cx), expected, "{state:?}");
        }
        // El de cerrar la consola en Windows, y el de matar un proceso.
        for (code, label) in [
            (1, "terminada (código 1)"),
            (-1_073_741_510, "terminada (código 0xC000013A)"),
            (-1, "terminada (código 0xFFFFFFFF)"),
        ] {
            let state = SessionState::Ended {
                exit_code: Some(code),
            };
            assert_eq!(session_label(state), label);
        }
    }

    /// Con otras palabras no se dice nada del estado, y en silencio, nada de nada.
    #[gpui::test]
    fn se_le_pueden_cambiar_las_palabras_y_callarlo(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let window = cx.add_empty_window();
        window.update(|window, cx| {
            let mut heard = |line: SessionStatus| {
                let line = line.render(window, cx).into_element();
                let mut node = Default::default();
                line.write_a11y_info(&mut node);
                let texts = [node.value(), node.description()];
                (line.a11y_role(), texts.map(|text| text.map(str::to_owned)))
            };
            let line = || SessionStatus::new("status", SessionState::Unknown);
            let expected = [Some("creando".to_owned()), None];
            assert_eq!(
                heard(line().label("creando")),
                (Some(Role::Label), expected)
            );
            assert_eq!(heard(line().silent()), (None, [None, None]));
        });
    }

    #[gpui::test]
    fn lo_de_fuera_va_del_color_de_lo_de_detras(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let theme = cx.read(Theme::of);
        for state in ALL {
            for on_accent in [false, true] {
                let tone = cx.read(|cx| SessionStatus::rest_tone(state, on_accent, cx));
                assert_eq!(tone, Colors::of(state, theme, on_accent).rest);
            }
        }
    }

    /// Ni en gris se confunden: cada estado tiene su icono, y los que comparten uno se
    /// llaman de otra forma.
    #[test]
    fn se_distinguen_sin_el_color() {
        let path = |state| icon(state).map(IconName::path);
        let by_icon = [
            SessionState::Unknown,
            SessionState::Working,
            SessionState::NeedsAnswer { reason: None },
            SessionState::ReadyForReview { failed: false },
            SessionState::Idle,
            SessionState::Ended { exit_code: None },
        ];
        assert_eq!(HashSet::from(by_icon.map(path)).len(), by_icon.len());
        let labels = ALL.map(session_label);
        assert_eq!(HashSet::from(labels).len(), 8);

        let bold = ALL.into_iter().filter(|state| is_bold(*state));
        assert!(bold.eq(ALL[2..=5].iter().copied()));
    }

    /// GPUI no dice nada de un icono que no encuentra: deja el hueco.
    #[test]
    fn los_iconos_van_dentro_del_programa() {
        for icon in ALL.into_iter().filter_map(icon) {
            let path = icon.path();
            let svg = Icons.load(&path).unwrap();
            assert!(svg.is_some_and(|svg| svg.starts_with(b"<svg")), "{path}");
        }
    }
}
