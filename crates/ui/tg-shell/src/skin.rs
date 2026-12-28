//! El aspecto del dock: la barra de pestañas y las marcas al arrastrar una.
//!
//! No se usa el que trae GPUI Kit (`DockSkin`) porque no es el del documento de
//! identidad: la cabecera de un panel solo mide 30 px y no 32, lleva un menú en inglés y
//! no subraya la pestaña activa. Y porque sus pestañas se quedan con el foco al
//! pulsarlas y lo pierden al soltarlas en otro grupo (ver [`Group::tab`]).
//!
//! La línea que separa dos paneles sí es la del kit, con los colores de nuestro tema.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    Animation, AnimationExt as _, AnyElement, AnyView, App, AppContext as _, Context, Div, Hsla,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Pixels, Render, Role,
    ScrollHandle, SharedString, Stateful, StatefulInteractiveElement as _, StyleRefinement,
    Styled as _, WeakEntity, Window, div,
};
use gpui_component::dock::{
    DockAreaRenderer, DragPanel, DropIndicator, TabGroupContext, TabGroupRenderer,
};
use gpui_component::tooltip::Tooltip;
use gpui_component::{ActiveTheme as _, Icon, IconName, Sizable as _};
use tg_types::PanelSpec;
use tg_ui::{Fade, Passage, Theme, motion, sizes};

use crate::panel::PanelHandle;
use crate::shell::Shell;
use crate::terminal::SessionTab;

/// El panel que se está arrastrando. Lo pone la pestaña al empezar, y [`Shell`] lo mira
/// cuando el dock cambia.
pub(crate) type Dragged = Rc<Cell<Option<PanelSpec>>>;

/// Los paneles que están entrando. Los pone [`Shell`] al abrirlos.
pub(crate) type Entering = Rc<RefCell<HashMap<PanelSpec, Passage>>>;

pub(crate) struct Skin {
    pub(crate) shell: WeakEntity<Shell>,
    pub(crate) dragged: Dragged,
    pub(crate) entering: Entering,
}

impl DockAreaRenderer for Skin {
    fn tab_group_renderer(&self) -> Rc<dyn TabGroupRenderer> {
        Rc::new(Group {
            shell: self.shell.clone(),
            dragged: Rc::clone(&self.dragged),
            entering: Rc::clone(&self.entering),
            scroll: ScrollHandle::new(),
            underline: RefCell::default(),
            hovers: Rc::default(),
        })
    }
}

/// Lo que cambia al pasar el ratón por él: una pestaña o su cruz.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Spot {
    Tab(u64),
    Cross(u64),
}

/// El aspecto de un grupo de pestañas. Hay uno por grupo.
struct Group {
    shell: WeakEntity<Shell>,
    dragged: Dragged,
    entering: Entering,
    scroll: ScrollHandle,
    underline: RefCell<Underline>,
    hovers: Rc<RefCell<HashMap<Spot, Fade>>>,
}

/// El subrayado de la pestaña activa, que se desliza de una a otra.
///
/// Las pestañas de un grupo son siempre las mismas: al mover o cerrar una, [`Shell`] pone
/// grupos nuevos.
#[derive(Default)]
struct Underline {
    /// La activa, en el último fotograma.
    active: Option<usize>,
    slide: Option<Slide>,
    /// Cuántas veces se ha deslizado: cada una es una animación distinta.
    slides: usize,
}

#[derive(Clone, Copy)]
struct Slide {
    from: Span,
    to: Span,
    started: Instant,
}

/// Un tramo de la barra: dónde empieza y lo que mide.
#[derive(Clone, Copy)]
struct Span {
    left: Pixels,
    width: Pixels,
}

impl Underline {
    /// Mira si la activa ha cambiado. Devuelve la deslizada que esté a medias, y si ha
    /// cambiado.
    fn follow(
        &mut self,
        active: usize,
        scroll: &ScrollHandle,
        now: Instant,
    ) -> (Option<Slide>, bool) {
        let before = self.active.replace(active);
        let changed = before != Some(active);
        if changed {
            let span = |index| {
                let tab = scroll.bounds_for_item(index)?;
                Some(Span {
                    left: tab.left() - scroll.bounds().left(),
                    width: tab.size.width,
                })
            };
            self.slides += 1;
            let ends = before.and_then(span).zip(span(active));
            self.slide = ends.map(|(from, to)| Slide {
                from,
                to,
                started: now,
            });
        }
        self.slide
            .take_if(|slide| now.duration_since(slide.started) >= motion::DURATION_NORMAL);
        (self.slide, changed)
    }
}

/// La línea, sin decir dónde.
fn underline(cx: &App) -> Div {
    div()
        .absolute()
        .bottom_0()
        .h(sizes::INDICATOR)
        .bg(Theme::of(cx).accent.line)
}

/// Lo que se ve del anillo de una sesión que pide respuesta, según cuánto lleva: aparece entero,
/// y en cada pulso se apaga y vuelve. Cuando acaban, y con el movimiento reducido desde el
/// principio, está fijo.
fn ring_opacity(progress: Option<f32>) -> f32 {
    progress.map_or(1., |progress| {
        let pulse = (progress * motion::ATTENTION_PULSES as f32).fract();
        let faded = 1. - (2. * pulse - 1.).abs();
        1. - motion::EASING_ATTENTION.curve()(faded)
    })
}

/// Lo que le dice una pestaña a un lector de pantalla. El punto y el anillo siguen aunque la
/// sesión haya dejado de esperar sola, y no es lo mismo.
fn spoken_title(title: &SharedString, session: Option<&SessionTab>) -> SharedString {
    match session {
        Some(session) if session.waits => format!("{title}, necesita respuesta").into(),
        Some(session) if session.ring.is_some() => {
            format!("{title}, sin ver desde que pidió respuesta").into()
        }
        _ => title.clone(),
    }
}

impl Group {
    /// Lo que se nota el ratón en `spot`, de 0 a 1.
    fn hover(&self, spot: Spot, window: &Window, cx: &App) -> f32 {
        let hover = self.hovers.borrow().get(&spot).copied();
        hover.unwrap_or_default().step(window, cx)
    }

    /// Lo que hay que hacer cuando el ratón entra en `spot` o sale de él. El cambio de estilo
    /// de GPUI (`hover`) es de golpe.
    fn on_hover(
        &self,
        spot: Spot,
        window: &Window,
    ) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
        let hovers = Rc::clone(&self.hovers);
        // El grupo de pestañas, que es quien tiene que volver a pintarse.
        let view = window.current_view();
        move |is_over, _, cx| {
            let mut hovers = hovers.borrow_mut();
            let hover = hovers.entry(spot).or_default();
            hover.turn(*is_over, motion::DURATION_FAST, cx);
            cx.notify(view);
        }
    }

    /// Una pestaña.
    ///
    /// No tiene un foco suyo. La del kit sí: al pulsarla se lo queda, y al llevársela a
    /// otro grupo deja de existir, GPUI suelta su foco y la ventana se queda sin ninguno.
    /// Entonces las teclas solo llegan a la raíz de la ventana, y ni los atajos ni el
    /// terminal se enteran hasta el clic siguiente. Al pulsar esta, el foco va al panel
    /// que se ve en su grupo.
    fn tab(
        &self,
        group: &TabGroupContext,
        index: usize,
        panel: &PanelHandle,
        underlined: bool,
        window: &Window,
        cx: &App,
    ) -> Stateful<Div> {
        let theme = Theme::of(cx);
        let active = index == group.active_ix();
        let title = panel.title(cx);
        let session = panel.session_tab(cx);
        let agent = session.as_ref().and_then(|session| session.agent.clone());
        let is_ringing = session
            .as_ref()
            .is_some_and(|session| session.ring.is_some());
        let spec = panel.spec;
        let id = spec.id.get();
        let drag = (group.is_draggable())
            .then(|| group.drag_panel(index, cx))
            .flatten();

        div()
            .id(("tab", id))
            .debug_selector(move || format!("tab-{id}"))
            .role(Role::Tab)
            .aria_label(spoken_title(&title, session.as_ref()))
            .aria_selected(active)
            // Con el agente en marcha, su nombre no está en ningún otro sitio del panel.
            .when_some(agent, |tab, agent| {
                tab.aria_description(agent.clone())
                    .tooltip_show_delay(motion::DELAY_TOOLTIP)
                    .tooltip(move |window, cx| Tooltip::new(agent.clone()).build(window, cx))
            })
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .h_full()
            .max_w_full()
            .pl(sizes::ROW_PADDING_X)
            .pr_1()
            .rounded(sizes::RADIUS_CONTROL)
            .text_color(if active {
                theme.text.primary
            } else {
                theme.text.secondary
            })
            .bg(Hsla::from(theme.surface.hover).opacity(self.hover(Spot::Tab(id), window, cx)))
            .on_hover(self.on_hover(Spot::Tab(id), window))
            .when(session.is_some(), |tab| {
                let icon = Icon::new(IconName::SquareTerminal).with_size(sizes::ICON);
                tab.child(icon.flex_none())
            })
            .child(div().min_w_0().truncate().child(title.clone()))
            // Si la tapa otra, el anillo no se ve, y esto sí. No se mueve.
            .when(is_ringing, |tab| {
                tab.child(
                    div()
                        .debug_selector(move || format!("attention-{id}"))
                        .flex_none()
                        .size(sizes::ATTENTION_DOT)
                        .rounded(sizes::radius_full(sizes::ATTENTION_DOT))
                        .bg(theme.accent.line),
                )
            })
            .child(self.close_button(spec, &title, window, cx))
            .when(underlined, |tab| {
                tab.child(
                    underline(cx)
                        .debug_selector(move || format!("underline-{id}"))
                        .left_0()
                        .w_full(),
                )
            })
            .on_click({
                let group = group.clone();
                move |_, window, cx| group.select_tab(index, window, cx)
            })
            .when_some(drag, |tab, drag| {
                let dragged = Rc::clone(&self.dragged);
                tab.on_drag(drag, move |_, _, _, cx| {
                    cx.stop_propagation();
                    dragged.set(Some(spec));
                    cx.new(|_| Preview(title.clone()))
                })
            })
            .when(group.is_droppable(), |tab| {
                let group = group.clone();
                tab.drag_over::<DragPanel>(|style, _, _, cx| {
                    style.bg(cx.theme().tokens.drop_target)
                })
                .on_drop(move |drag: &DragPanel, window, cx| {
                    group.drop_panel(drag.clone(), Some(index), true, window, cx);
                })
            })
    }

    fn close_button(
        &self,
        panel: PanelSpec,
        title: &str,
        window: &Window,
        cx: &App,
    ) -> Stateful<Div> {
        let theme = Theme::of(cx);
        let shell = self.shell.clone();
        let id = panel.id.get();
        let hover = self.hover(Spot::Cross(id), window, cx);
        let (quiet, lit) = (
            Hsla::from(theme.text.secondary),
            Hsla::from(theme.text.primary),
        );
        div()
            .id(("close", id))
            .debug_selector(move || format!("close-{id}"))
            .role(Role::Button)
            .aria_label(SharedString::from(format!("Cerrar {title}")))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(sizes::HIT_AREA)
            .text_color(quiet.blend(lit.opacity(hover)))
            .on_hover(self.on_hover(Spot::Cross(id), window))
            .child(Icon::new(IconName::Close).with_size(sizes::ICON))
            // La pestaña no se entera: ni se arrastra, ni se elige, ni mueve el foco. Si no lo
            // tiene el que se cierra, se queda donde está.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, window, cx| {
                // Si la ventana ya no está, no hay nada que cerrar.
                _ = shell.update(cx, |shell, cx| shell.request_close(panel, window, cx));
            })
    }

    /// Lo que queda de barra detrás de la última pestaña: soltar ahí un panel lo pone el
    /// último.
    fn rest(&self, group: &TabGroupContext) -> Stateful<Div> {
        let rest = div().id("rest").h_full().flex_1().min_w(sizes::HIT_AREA);
        if !group.is_droppable() {
            return rest;
        }
        let group = group.clone();
        rest.drag_over::<DragPanel>(|style, _, _, cx| style.bg(cx.theme().tokens.drop_target))
            .on_drop(move |drag: &DragPanel, window, cx| {
                // Con el sitio puesto, uno de este mismo grupo también se mueve.
                let last = group.panels().len();
                group.drop_panel(drag.clone(), Some(last), true, window, cx);
            })
    }
}

impl TabGroupRenderer for Group {
    fn render_tab_bar(
        &self,
        group: &TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let theme = Theme::of(cx);
        let active = group.active_ix();
        let now = cx.background_executor().now();
        let mut state = self.underline.borrow_mut();
        let (slide, changed) = state.follow(active, &self.scroll, now);
        if changed {
            self.scroll.scroll_to_item(active);
        }
        let handles = group.panels().iter().map(PanelHandle::of);
        let tabs = handles.enumerate().filter_map(|(index, panel)| {
            let underlined = index == active && slide.is_none();
            Some(self.tab(group, index, panel?, underlined, window, cx))
        });

        div()
            .id("tabs")
            .role(Role::TabList)
            .relative()
            .flex()
            .flex_none()
            .w_full()
            .h(sizes::BAR_HEIGHT)
            .overflow_x_scroll()
            .track_scroll(&self.scroll)
            .bg(theme.surface.panel)
            .border_b(sizes::SEPARATOR)
            .border_color(theme.border.separator)
            .children(tabs)
            .child(self.rest(group))
            .when_some(slide, |bar, Slide { from, to, .. }| {
                let animation = Animation::new(motion::DURATION_NORMAL)
                    .with_easing(motion::EASING_MOVE.curve());
                let line = underline(cx).debug_selector(|| "underline-slide".to_owned());
                bar.child(line.with_animation(
                    ("underline", state.slides),
                    animation,
                    move |line, progress| {
                        line.left(from.left + (to.left - from.left) * progress)
                            .w(from.width + (to.width - from.width) * progress)
                    },
                ))
            })
            .into_any_element()
    }

    /// La vista se guarda pintada: cambiar de pestaña o deslizar el subrayado de un grupo
    /// no vuelve a pintar los terminales de los demás.
    ///
    /// Uno que se acaba de abrir entra deslizándose por dentro de su sitio, que mide desde el
    /// primer fotograma lo que va a medir. Lo que todavía se sale por debajo lo recorta el dock.
    /// Los elementos son los mismos mientras entra y después: solo así la vista sigue siendo la
    /// que era.
    ///
    /// El anillo de una sesión va encima y no dentro: ni le quita sitio al terminal, ni lo
    /// repinta en cada fotograma de sus pulsos. Cae en su margen, y no recibe el ratón.
    fn render_active_panel(
        &self,
        panel: AnyView,
        group: &TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let active = group.active_panel().and_then(PanelHandle::of);
        let left = active.map_or(0., |panel| {
            let entering = self.entering.borrow();
            let passage = entering.get(&panel.spec);
            let progress = passage.and_then(|passage| passage.step(window, cx));
            progress.map_or(0., |progress| 1. - motion::EASING_ENTER.curve()(progress))
        });
        let ring = active.and_then(|panel| panel.session_tab(cx)?.ring);
        let ring = ring.map(|ring| {
            let line = Hsla::from(Theme::of(cx).accent.line);
            div()
                .debug_selector(|| "ring".to_owned())
                .absolute()
                .inset_0()
                .border(sizes::INDICATOR)
                .border_color(line.opacity(ring_opacity(ring.step(window, cx))))
        });
        div()
            .absolute()
            .left_0()
            .top(motion::DISTANCE_MEDIUM * left)
            .size_full()
            .opacity(1. - left)
            .child(panel.cached(StyleRefinement::default().absolute().size_full()))
            .children(ring)
            .into_any_element()
    }

    fn render_drop_indicator(
        &self,
        indicator: DropIndicator,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let to = indicator.to();
        let mark = div()
            .debug_selector(|| "drop-mark".to_owned())
            .absolute()
            .left(to.origin().x)
            .top(to.origin().y)
            .w(to.size().width)
            .h(to.size().height)
            .bg(cx.theme().tokens.drop_target);
        Some(mark.into_any_element())
    }
}

/// Lo que va con el ratón mientras se arrastra una pestaña.
struct Preview(SharedString);

impl Render for Preview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(cx);
        div()
            .flex()
            .items_center()
            .h(sizes::BAR_HEIGHT)
            .px(sizes::ROW_PADDING_X)
            .bg(theme.surface.panel)
            .border(sizes::SEPARATOR)
            .border_color(theme.border.separator)
            .text_color(theme.text.primary)
            .text_size(sizes::TEXT.size)
            .line_height(sizes::TEXT.line_height)
            .child(self.0.clone())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui::{Element, Entity, Hsla, TestAppContext, px, size};
    use gpui_component::dock::DockArea;
    use tg_types::{LayoutNode, PanelId, PanelKind, SessionState, Surface};

    use super::*;
    use crate::terminal::TerminalPanel;
    use crate::testing::{agent, photo, review, session, spec, stopped_core};
    use crate::{Panels, convert};

    /// Lo que un lector de pantalla sabe de un elemento, y el color de su texto.
    #[derive(Debug, Clone, PartialEq)]
    struct Seen {
        role: Option<Role>,
        label: Option<String>,
        description: Option<String>,
        selected: Option<bool>,
        color: Option<Hsla>,
    }

    impl Seen {
        fn of(mut element: Stateful<Div>) -> Self {
            // El tipo es de `accesskit`, que aquí no se nombra: lo decide la llamada.
            let mut node = Default::default();
            element.write_a11y_info(&mut node);
            Self {
                role: element.a11y_role(),
                label: node.label().map(str::to_owned),
                description: node.description().map(str::to_owned),
                selected: node.is_selected(),
                color: element.style().text.color,
            }
        }
    }

    type Found = Rc<RefCell<Vec<[Seen; 2]>>>;

    /// El aspecto de verdad, que apunta cada pestaña y su cruz al hacerlas.
    struct Probe {
        skin: Rc<Group>,
        found: Found,
    }

    impl DockAreaRenderer for Probe {
        fn tab_group_renderer(&self) -> Rc<dyn TabGroupRenderer> {
            Rc::new(Self {
                skin: Rc::clone(&self.skin),
                found: Rc::clone(&self.found),
            })
        }
    }

    impl TabGroupRenderer for Probe {
        fn render_tab_bar(
            &self,
            group: &TabGroupContext,
            window: &mut Window,
            cx: &mut App,
        ) -> AnyElement {
            let panels = group.panels().iter().enumerate();
            *self.found.borrow_mut() = panels
                .map(|(index, panel)| {
                    let panel = PanelHandle::of(panel).unwrap();
                    let title = panel.title(cx);
                    [
                        self.skin.tab(group, index, panel, false, window, cx),
                        self.skin.close_button(panel.spec, &title, window, cx),
                    ]
                    .map(Seen::of)
                })
                .collect();
            div().into_any_element()
        }
    }

    struct Host(Entity<DockArea>);

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.0.clone())
        }
    }

    /// Aparece entero, se apaga del todo y vuelve, dos veces, y se queda.
    #[test]
    fn el_anillo_se_apaga_y_vuelve_dos_veces() {
        for (progress, opacity) in [(0., 1.), (0.25, 0.), (0.5, 1.), (0.75, 0.)] {
            let now = ring_opacity(Some(progress));
            assert!((now - opacity).abs() < 1e-3, "{progress}: {now}");
        }
        // Con curva, y no en línea recta.
        let near = ring_opacity(Some(0.05));
        assert!(near > 0.85 && near < 1., "{near}");
        assert_eq!(ring_opacity(None), 1.);
    }

    /// El anillo puede seguir cuando la sesión ya no espera: no se dice que necesita respuesta.
    #[gpui::test]
    fn lo_que_se_oye_de_una_sesion(cx: &mut TestAppContext) {
        let ring = cx.read(|cx| Passage::start(motion::DURATION_ATTENTION, cx));
        let name = SharedString::from("Arreglar el menú");
        for (waits, ring, spoken) in [
            (false, None, "Arreglar el menú"),
            (true, None, "Arreglar el menú, necesita respuesta"),
            (true, Some(ring), "Arreglar el menú, necesita respuesta"),
            (
                false,
                Some(ring),
                "Arreglar el menú, sin ver desde que pidió respuesta",
            ),
        ] {
            let agent = Some("Claude Code".into());
            let session = SessionTab { agent, waits, ring };
            assert_eq!(spoken_title(&name, Some(&session)), spoken);
        }
        assert_eq!(spoken_title(&name, None), name);
    }

    /// Cada pestaña dice qué es, cómo se llama y si es la activa, y esa va en el texto
    /// principal. Las de las zonas vacías llevan el nombre de lo que irá en ellas. La de una
    /// sesión, el suyo y si necesita respuesta, y además qué agente es.
    #[gpui::test]
    fn cada_pestana_dice_lo_que_es(cx: &mut TestAppContext) {
        cx.update(tg_ui::init);
        let kinds = [PanelKind::Terminal, PanelKind::Editor, PanelKind::Agents];
        let ids = [1, 2, 3].map(PanelId::new);
        let mut panels: Vec<_> = std::iter::zip(ids, kinds)
            .map(|(id, kind)| PanelSpec::new(id, kind))
            .collect();
        panels.push(session(4, 7));
        panels.push(review(5, 7));
        let waits = photo([agent(7, SessionState::NeedsAnswer { reason: None })]);
        let core = stopped_core();
        let found = Found::default();
        let (_, cx) = cx.add_window_view(|window, cx| {
            let probe = Probe {
                skin: Rc::new(Group {
                    shell: WeakEntity::new_invalid(),
                    dragged: Dragged::default(),
                    entering: Entering::default(),
                    scroll: ScrollHandle::new(),
                    underline: RefCell::default(),
                    hovers: Rc::default(),
                }),
                found: Rc::clone(&found),
            };
            // Hace los de terminal y los de sesión.
            let make = move |spec, _: &mut Window, cx: &mut App| {
                let core = Arc::clone(&core);
                cx.new(|cx| TerminalPanel::with_sender(spec, core, |_| {}, cx))
            };
            let mut live = Panels::new().with(PanelKind::Terminal, make);
            for (_, panel) in live.ensure(panels.iter().copied(), window, cx) {
                panel.update(cx, |panel, cx| panel.follow(Some(&waits), window, cx));
            }
            let layout = spec(LayoutNode::tabs(1, panels.clone()));
            let state = convert::to_dock(&layout, Surface::TerminalFirst, size(px(800.), px(600.)));
            let layout = convert::layout(&state.center, live.live(), cx);
            Host(cx.new(|cx| {
                let mut area =
                    DockArea::new("probe", None, window, cx).with_renderer(Rc::new(probe));
                area.set_center(layout, window, cx);
                area
            }))
        });
        cx.run_until_parked();

        let theme = cx.read(Theme::of);
        let expected = ["Terminal", "Editor", "Agentes", "Tarea 7", "Revisión"].map(|title| {
            let active = title == "Editor";
            let (label, description) = match title {
                "Tarea 7" => (
                    "Tarea 7, necesita respuesta",
                    Some("Claude Code".to_owned()),
                ),
                _ => (title, None),
            };
            let color = if active {
                theme.text.primary
            } else {
                theme.text.secondary
            };
            [
                Seen {
                    role: Some(Role::Tab),
                    label: Some(label.to_owned()),
                    description,
                    selected: Some(active),
                    color: Some(color.into()),
                },
                Seen {
                    role: Some(Role::Button),
                    label: Some(format!("Cerrar {title}")),
                    description: None,
                    selected: None,
                    color: Some(theme.text.secondary.into()),
                },
            ]
        });
        assert_eq!(*found.borrow(), expected);
    }
}
