//! Cómo se pinta el cuadro. Los colores, las medidas y los tiempos son los del tema.

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, FontFeatures, HighlightStyle, Hsla,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Pixels, Render, Role,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, StyledText, Window, div,
    px, relative,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::Input;
use gpui_component::live_region::LiveRegion;
use gpui_component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_component::select::Select;
use gpui_component::{
    ActiveTheme as _, Disableable as _, FocusTrapElement as _, FocusableExt as _, Icon,
    Sizable as _,
};
use gpui_kit_assets::IconName;
use tg_ui::{Theme, Tone, Untouchable, motion, sizes};

use super::choices::{Line, Which};
use super::form::{AgentOption, Mood, PlaceOption, Run};
use super::long::LongText;
use super::{NewSession, News, Screen, Stage};
use crate::pieces::{Mark, news_line, ringed, spoken, text_like};
use crate::rows::project_names;

/// Los agentes que conoce Termigod. Si no fueran estos, al encontrarlos se movería lo de debajo:
/// lo mira un test con el núcleo de verdad.
const AGENTS: usize = 3;

/// Lo que mide de ancho: lo mismo que la paleta y que las preguntas de la ventana. Es una
/// propuesta, porque el documento no lo dice.
const WIDTH: Pixels = px(480.);

/// Las líneas que se ven a la vez de lo que se va a ejecutar, de un error y de lo que ha escrito
/// la orden de preparación. Con más se desplaza: los botones no se van de la vista.
const RUN_LINES: f32 = 4.;
const ERROR_LINES: f32 = 3.;
const OUTPUT_LINES: f32 = 8.;

/// Lo que ocupa la etiqueta de lo que se va a ejecutar, del ancho del pie, y las letras que caben
/// en una línea a su lado. Con más, la etiqueta va encima, y en cada línea cabe el doble.
const LABEL: f32 = 0.45;
const BESIDE: usize = 30;

/// Las carpetas que salen en el menú de «Elegir…».
const PROJECTS: usize = 8;

/// Lo que le falta al cuadro para llegar a su sitio, y al revés, lo que se ha ido.
#[derive(Clone, Copy)]
pub(super) struct Off(pub(super) f32);

impl Render for NewSession {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.painted += 1;
        }
        let (off, is_leaving) = match &self.stage {
            Stage::Closed => (None, false),
            Stage::Open { arrival, .. } => {
                let progress = arrival.step(window, cx).unwrap_or(1.);
                let off = 1. - motion::EASING_ENTER.curve()(progress);
                (Some(Off(off)), false)
            }
            Stage::Leaving(passage) => {
                let progress = passage.step(window, cx);
                let off = progress.map(|progress| Off(motion::EASING_EXIT.curve()(progress)));
                (off, true)
            }
        };
        let Some(off) = off else {
            self.stage = Stage::Closed;
            // Cerrado no ocupa nada, ni recibe el ratón.
            return div().absolute().into_any_element();
        };
        self.follow(window, cx);
        // Si un texto cabe no se sabe hasta que se ha pintado.
        cx.defer_in(window, |view, _, cx| {
            let texts = view.runs.iter_mut();
            let texts = texts.chain([&mut view.mishap, &mut view.output]);
            // Con `|`, y no con `||`: hay que mirarlos todos, aunque el primero ya haya cambiado.
            if texts.fold(false, |is_new, text| is_new | text.measure()) {
                cx.notify();
            }
        });
        let whole = self.whole(off, window, cx);
        if is_leaving {
            Untouchable::new(whole).into_any_element()
        } else {
            whole.into_any_element()
        }
    }
}

impl NewSession {
    /// Pone al día lo que se enciende y se apaga, y deja a la vista lo que tiene el foco.
    fn follow(&mut self, window: &Window, cx: &mut Context<Self>) {
        let (agent, agents) = (self.shown.agent, self.shown.agents.len());
        self.agents.follow(agent, agents, window, cx);
        let (place, places) = (self.shown.place, self.shown.places.len());
        self.places.follow(place, places, window, cx);
        let group = self.focused_group(window, cx);
        if self.group != group {
            self.group = group;
            if let Some(group) = group {
                self.scroll.scroll_to_item(group);
            }
        }
    }

    /// La ventana entera, para que lo de debajo no reciba el ratón. Pulsar fuera no cierra: se
    /// perdería de vista lo que se ha escrito por un clic mal dado.
    fn whole(&self, off: Off, window: &Window, cx: &Context<Self>) -> Div {
        let panel = self.panel(off, window, cx);
        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .flex_col()
            .items_center()
            .px_4()
            .pt(sizes::BAR_HEIGHT * 2.)
            .pb_4()
            // El tabulador da la vuelta: fuera de aquí se iría a algo tapado.
            .child(panel.focus_trap("new-session-focus", &self.focus))
    }

    pub(super) fn panel(
        &self,
        Off(off): Off,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let theme = Theme::of(cx);
        let title = self.title();
        let panel = div()
            .id("new-session-dialog")
            .debug_selector(|| "dialog".to_owned())
            .role(Role::Dialog)
            .aria_label(title)
            .capture_key_down(cx.listener(Self::capture_key_down))
            .on_key_down(cx.listener(Self::on_key_down))
            .capture_key_up(cx.listener(Self::capture_key_up))
            // Pulsar en lo vacío no se lleva el foco de donde esté.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .relative()
            .top(motion::DISTANCE_MEDIUM * off)
            .opacity(1. - off)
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
            .child(self.announced().absolute().size_0().overflow_hidden())
            .child(
                text_like(div(), sizes::TEXT_HEADING)
                    .flex_none()
                    .px_4()
                    .pt_4()
                    .pb_2()
                    .child(spoken("dialog-title", Role::Heading, title.into()).aria_level(1)),
            );
        match &self.screen {
            Screen::Form => panel
                .child(self.form(window, cx))
                .child(self.foot(window, cx)),
            Screen::News(news) => panel
                .child(self.news(news, window, cx))
                .child(self.news_foot(news, window, cx)),
        }
    }

    /// Por dónde va o qué falta, para un lector de pantalla: se oye sin estar en ello. Aparte de
    /// lo que se ve, que lleva detrás una frase que sería la misma cada vez.
    pub(super) fn announced(&self) -> LiveRegion {
        let blocker = self.shown.blocker.as_ref();
        let text = (self.shown.progress.clone())
            .or_else(|| blocker.map(|blocker| blocker.text.clone()))
            .filter(|_| self.screen == Screen::Form);
        LiveRegion::new(("announced", self.refusals), text.unwrap_or_default())
    }

    /// Por qué no se ha podido la última vez. Interrumpe lo que se esté leyendo: el foco acaba de
    /// volver a un campo, y si no, se oiría solo su nombre.
    pub(super) fn error(&self) -> Option<LiveRegion> {
        let text = self.shown.error.clone()?;
        Some(LiveRegion::new(("error", self.failures), text).assertive())
    }

    pub(super) fn title(&self) -> &'static str {
        match &self.screen {
            Screen::Form => "Nueva sesión",
            Screen::News(News {
                failure: Some(_), ..
            }) => "El agente no ha arrancado",
            Screen::News(_) => "Sesión creada, con avisos",
        }
    }

    /// Los grupos, en el orden de [`NewSession::focused_group`].
    fn form(&self, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let is_creating = self.shown.is_creating();
        // Mientras se crea no se cambia nada.
        let settled = |line: Line| Line {
            can_be_chosen: line.can_be_chosen && !is_creating,
            ..line
        };
        let agents = self.shown.agents.iter();
        let agents: Vec<_> = agents.map(|one| settled(agent_line(one, cx))).collect();
        let places = self.shown.places.iter();
        let places: Vec<_> = places.map(|one| settled(place_line(one))).collect();
        let name = Input::new(&self.name)
            .aria_label("Nombre de la tarea")
            .disabled(is_creating);
        let agents_note = self.shown.agents_note;
        let agents_note = agents_note.map(|note| quiet("agents-note", Role::Status, note, cx));
        // El sitio de todos se guarda mientras se buscan: si no, al llegar bajaría lo que hay
        // debajo, que puede ser justo al ir a pulsarlo.
        let room = if self.shown.is_searching {
            let lines = sizes::TEXT.line_height + sizes::TEXT_SMALL.line_height;
            (lines + sizes::ROW_PADDING_Y * 2.) * AGENTS as f32
        } else {
            Pixels::ZERO
        };
        let branches = self.shown.branches.as_ref().map(|_| {
            let branch = Select::new(&self.branch)
                .accessibility_label("Sale de la rama")
                .search_placeholder("Buscar una rama")
                .empty(|_, cx| {
                    let text = div().text_color(Theme::of(cx).text.secondary);
                    let text = text.p_2().child("Ninguna se llama así");
                    text.into_any_element()
                })
                .disabled(is_creating);
            group("Sale de la rama", cx)
                .child(div().debug_selector(|| "branch".to_owned()).child(branch))
        });
        div()
            .id("form")
            .debug_selector(|| "form".to_owned())
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_4()
            .px_4()
            .pt_1()
            .pb_4()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(
                group("Nombre de la tarea", cx)
                    .child(div().debug_selector(|| "name-field".to_owned()).child(name)),
            )
            .child(
                group(Which::Agents.name(), cx).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .min_h(room)
                        .when(!agents.is_empty(), |found| {
                            let chosen = self.shown.agent;
                            let list = self.choice_list(Which::Agents, &agents, chosen, window, cx);
                            found.child(list)
                        })
                        .children(agents_note),
                ),
            )
            .child(self.folder_group(window, cx))
            .child(group(Which::Places.name(), cx).child(self.choice_list(
                Which::Places,
                &places,
                self.shown.place,
                window,
                cx,
            )))
            .children(branches)
    }

    fn folder_group(&self, window: &Window, cx: &Context<Self>) -> Div {
        let theme = Theme::of(cx);
        let is_creating = self.shown.is_creating();
        let field = Input::new(&self.folder)
            .aria_label("Carpeta del proyecto")
            .disabled(is_creating);
        let choose = self.choose_button(is_creating, cx);
        let choose = ringed(choose, &self.buttons.choose, theme.focus.ring, window);
        let note = self.shown.folder_note.as_ref().map(|note| {
            let color = match note.mood {
                Mood::Fine => theme.text.secondary,
                Mood::Doubtful => theme.status.warning,
                Mood::Wrong => theme.status.error,
            };
            let icon = match note.mood {
                Mood::Fine => None,
                Mood::Doubtful => Some(IconName::TriangleAlert),
                Mood::Wrong => Some(IconName::CircleX),
            };
            let text: SharedString = note.text.clone().into();
            // Lo que va bien no hace falta oírlo sin estar en ello.
            let text = match note.mood {
                Mood::Fine => spoken("folder-note", Role::Status, text).into_any_element(),
                Mood::Doubtful | Mood::Wrong => {
                    LiveRegion::new("folder-note", text).into_any_element()
                }
            };
            small_line(icon.map(|icon| (icon, color)), theme.text.secondary, text)
        });
        let look_again = self.shown.can_look_again.then(|| {
            let button = Button::new("look-again")
                .debug_selector(|| "look-again".to_owned())
                .label("Volver a mirar")
                .small()
                .focus_ring(false)
                .track_focus(&self.buttons.look_again)
                .disabled(is_creating || self.known.is_looking)
                .on_click(cx.listener(|view, _, window, cx| view.look_again(window, cx)));
            let ring = theme.focus.ring;
            div().child(ringed(button, &self.buttons.look_again, ring, window).w_auto())
        });
        group("Carpeta del proyecto", cx)
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        div()
                            .debug_selector(|| "folder-field".to_owned())
                            .flex_1()
                            .min_w_0()
                            .child(field),
                    )
                    .child(choose),
            )
            .children(note)
            .children(look_again.map(|button| button.flex()))
    }

    /// Con sesiones, un menú con sus carpetas; sin ninguna, el cuadro del sistema.
    fn choose_button(&self, is_creating: bool, cx: &Context<Self>) -> AnyElement {
        let button = Button::new("choose")
            .debug_selector(|| "choose".to_owned())
            .label("Elegir…")
            .focus_ring(false)
            .track_focus(&self.buttons.choose)
            .disabled(is_creating);
        let projects = self.known.projects();
        if projects.is_empty() || is_creating {
            let button =
                button.on_click(cx.listener(|view, _, window, cx| view.ask_folder(window, cx)));
            return button.into_any_element();
        }
        let view = cx.weak_entity();
        let menu = move |menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
            let names = project_names(projects.iter().map(|path| &**path));
            let menu = menu.accessibility_label("Carpetas de las sesiones");
            let menu = projects.iter().take(PROJECTS).fold(menu, |menu, path| {
                let name = names.get(&**path).cloned().unwrap_or_default();
                let (view, path) = (view.clone(), path.clone());
                menu.item(PopupMenuItem::new(name).on_click(move |_, window, cx| {
                    let path = path.clone();
                    // Si el cuadro ya no está, no hay nada que elegir.
                    _ = view.update(cx, |view, cx| view.pick_folder(path, window, cx));
                }))
            });
            let view = view.clone();
            menu.separator()
                .item(
                    PopupMenuItem::new("Otra carpeta…").on_click(move |_, window, cx| {
                        _ = view.update(cx, |view, cx| view.ask_folder(window, cx));
                    }),
                )
        };
        button.dropdown_menu(menu).into_any_element()
    }

    /// Lo que está siempre a la vista: qué se va a ejecutar, qué ha ido mal, qué falta y los
    /// botones.
    fn foot(&self, window: &Window, cx: &Context<Self>) -> Div {
        let theme = Theme::of(cx);
        let runs = self.shown.runs.iter().zip(&self.runs).enumerate();
        let runs = runs.map(|(index, (run, long))| run_lines(index, run, long, window, cx));
        let error = self.error().map(|text| {
            let text = div()
                .id("mishap")
                .debug_selector(|| "error".to_owned())
                .role(Role::Group)
                .aria_label("Lo que ha ido mal")
                .child(text);
            let most = sizes::TEXT_SMALL.line_height * ERROR_LINES;
            let text = div()
                .flex()
                .flex_col()
                .gap_1()
                .child(self.mishap.boxed(text, most, window, cx))
                .children(self.mishap.cue(cx));
            let icon = (IconName::CircleX, theme.status.error);
            small_line(Some(icon), theme.text.primary, text)
        });
        let caution = self.shown.caution.map(|text| {
            let text = LiveRegion::new("caution", text);
            let text = div().debug_selector(|| "caution".to_owned()).child(text);
            let icon = (IconName::TriangleAlert, theme.status.warning);
            small_line(Some(icon), theme.text.primary, text)
        });
        let state = self.state_text();
        let state = state.map(|text| {
            text_like(div(), sizes::TEXT_SMALL)
                .debug_selector(|| "state".to_owned())
                .text_color(theme.text.secondary)
                .child(spoken("state", Role::Status, text.into()))
        });
        let is_creating = self.shown.is_creating();
        let create = Button::new("create")
            .debug_selector(|| "create".to_owned())
            .label(if is_creating { "Creando…" } else { "Crear" })
            .primary()
            .focus_ring(false)
            .track_focus(&self.buttons.create)
            .disabled(!self.shown.can_create())
            .on_click(cx.listener(|view, click: &ClickEvent, window, cx| {
                if click.click_count() <= 1 {
                    view.create(window, cx);
                }
            }));
        let close = if is_creating { "Cerrar" } else { "Cancelar" };
        let ring = theme.focus.ring;
        strip(cx)
            .debug_selector(|| "foot".to_owned())
            .children(runs)
            .children(error)
            .children(caution)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().children(state))
                    .child(self.close_button(close, window, cx))
                    .child(ringed(create, &self.buttons.create, ring, window)),
            )
    }

    /// Por dónde va o qué falta.
    pub(super) fn state_text(&self) -> Option<String> {
        if let Some(progress) = &self.shown.progress {
            // Siempre: quien pulsa Escape puede creer que la cancela.
            return Some(format!(
                "{progress} Si cierras, se sigue creando: la verás en la barra de sesiones."
            ));
        }
        let blocker = self.shown.blocker.as_ref();
        blocker.map(|blocker| blocker.text.clone())
    }

    fn close_button(&self, label: &'static str, window: &Window, cx: &Context<Self>) -> Div {
        let button = Button::new("close")
            .debug_selector(|| "close".to_owned())
            .label(label)
            .focus_ring(false)
            .track_focus(&self.buttons.close)
            .on_click(cx.listener(|view, _, window, cx| view.close(true, window, cx)));
        let ring = Theme::of(cx).focus.ring;
        ringed(button, &self.buttons.close, ring, window)
    }

    /// Lo que hay que contar de una ya creada. Lo que más importa, lo primero.
    fn news(&self, news: &News, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let theme = Theme::of(cx);
        let failure = news.failure.iter();
        let failure = failure.map(|text| (IconName::CircleX, theme.status.error, text));
        let warnings = news.warnings.iter();
        let warnings = warnings.map(|text| (IconName::TriangleAlert, theme.status.warning, text));
        let lines = failure.chain(warnings).enumerate();
        let lines = lines.map(|(index, (icon, color, text))| {
            let text = div()
                .id(("news-line", index))
                .role(Role::ListItem)
                .aria_label(text.clone())
                .child(text.clone());
            small_line(Some((icon, color)), theme.text.primary, text)
        });
        let output = (!news.output.is_empty()).then(|| {
            let title = "Lo último que ha escrito";
            let lines = news.output.iter().map(|line| div().child(line.clone()));
            let text = code(cx)
                .id("output")
                .debug_selector(|| "output".to_owned())
                .role(Role::Label)
                .aria_value(news.output.join("\n"))
                .aria_description(title)
                .children(lines);
            let text = self.output.boxed(text, high(OUTPUT_LINES), window, cx);
            titled(
                quiet("output-title", Role::Label, title, cx),
                &self.output,
                cx,
            )
            .child(text)
        });
        div()
            .id("news")
            .debug_selector(|| "news".to_owned())
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_2()
            .px_4()
            .pt_1()
            .pb_4()
            .overflow_y_scroll()
            .child(news_line("news-about", news))
            .children(lines)
            .children(output)
    }

    fn news_foot(&self, news: &News, window: &Window, cx: &Context<Self>) -> Div {
        let session = news.session;
        let go = Button::new("go")
            .debug_selector(|| "go".to_owned())
            .label("Ir a la sesión")
            .primary()
            .focus_ring(false)
            .track_focus(&self.buttons.go)
            .on_click(cx.listener(move |view, _, window, cx| view.go(session, window, cx)));
        let ring = Theme::of(cx).focus.ring;
        strip(cx).child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(self.close_button("Cerrar", window, cx))
                .child(ringed(go, &self.buttons.go, ring, window)),
        )
    }
}

/// Un grupo del formulario, con su etiqueta. Un lector la oye en el control, que lleva su nombre.
fn group(label: &'static str, cx: &App) -> Div {
    let label = text_like(div(), sizes::TEXT_SMALL)
        .text_color(Theme::of(cx).text.secondary)
        .child(label);
    div().flex().flex_col().flex_none().gap_1().child(label)
}

/// La parte de abajo, separada de lo que se desplaza.
fn strip(cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap_3()
        .p_4()
        .border_t(sizes::SEPARATOR)
        .border_color(Theme::of(cx).border.separator)
}

/// Un texto pequeño y secundario.
fn quiet(id: &'static str, role: Role, text: impl Into<SharedString>, cx: &App) -> Div {
    text_like(div(), sizes::TEXT_SMALL)
        .debug_selector(move || id.to_owned())
        .text_color(Theme::of(cx).text.secondary)
        .child(spoken(id, role, text.into()))
}

/// Un texto pequeño, con un icono si lo lleva.
fn small_line(icon: Option<(IconName, Tone)>, color: Tone, text: impl IntoElement) -> Div {
    let icon = icon.map(|(icon, color)| {
        // Los iconos miden 14 px, y la línea, 16.
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(sizes::TEXT_SMALL.line_height)
            .child(
                Icon::new(icon)
                    .with_size(sizes::ICON_SMALL)
                    .text_color(Hsla::from(color)),
            )
    });
    text_like(div(), sizes::TEXT_SMALL)
        .flex()
        .gap_2()
        .text_color(color)
        .children(icon)
        .child(div().flex_1().min_w_0().child(text))
}

/// Donde va lo que es de un programa y no nuestro.
fn code(cx: &App) -> Div {
    text_like(div(), sizes::TEXT_SMALL)
        .px_2()
        .py_1()
        .rounded(sizes::RADIUS_CONTROL)
        .bg(Theme::of(cx).surface.base)
        .font_family(cx.theme().mono_font_family.clone())
        // Con ellas, lo que se ve no es lo que se escribe.
        .font_features(FontFeatures::disable_ligatures())
}

/// Lo que miden como mucho tantas líneas de un programa, con lo que las rodea.
fn high(lines: f32) -> Pixels {
    sizes::TEXT_SMALL.line_height * lines + sizes::SPACES[1] * 2.
}

/// Donde va un texto largo, con su etiqueta encima y, si no cabe, que hay más.
fn titled(label: Div, long: &LongText, cx: &App) -> Div {
    let label = div()
        .flex()
        .gap_2()
        .child(label.flex_1().min_w_0())
        .children(long.cue(cx));
    div().flex().flex_col().gap_1().child(label)
}

/// Lo que se va a ejecutar, como se ve y como se oye.
pub(super) fn run_text(index: usize, run: &Run, cx: &App) -> Stateful<Div> {
    // Lo que no se ve lleva su código de otro color: si no, se leería como escrito así.
    let color = Hsla::from(Theme::of(cx).status.warning);
    let codes = run.codes.iter().cloned();
    let codes = codes.map(|code| (code, HighlightStyle::color(color)));
    code(cx)
        .id(("run-text", index))
        .debug_selector(move || format!("run-{index}"))
        .role(Role::Label)
        .aria_value(run.text.clone())
        .aria_description(run.label.clone())
        .child(StyledText::new(run.text.clone()).with_highlights(codes))
}

fn run_lines(
    index: usize,
    run: &Run,
    long: &LongText,
    window: &Window,
    cx: &Context<NewSession>,
) -> Div {
    let label = quiet("run", Role::Label, run.label.clone(), cx);
    let text = long.boxed(run_text(index, run, cx), high(RUN_LINES), window, cx);
    if run.text.chars().count() > BESIDE {
        return titled(label, long, cx).child(text);
    }
    div()
        .flex()
        .items_start()
        .gap_2()
        // Las dos etiquetas miden lo mismo, para que lo de al lado empiece en el mismo sitio.
        .child(label.flex_none().w(relative(LABEL)).py_1())
        .child(text.flex_1().min_w_0())
}

/// Un agente que se puede usar lleva el icono de todos; el que no, o el que puede no ir bien, el
/// de lo que le pasa.
pub(super) fn agent_line(agent: &AgentOption, cx: &App) -> Line {
    let theme = Theme::of(cx);
    let icon = match agent.line.mark {
        Mark::Fine => (IconName::SquareTerminal, theme.text.secondary),
        Mark::Doubtful => (IconName::TriangleAlert, theme.status.warning),
        Mark::Missing => (IconName::CircleDashed, theme.text.tertiary),
        Mark::Wrong => (IconName::CircleX, theme.status.error),
    };
    Line {
        icon: Some(icon),
        title: agent.line.name.clone().into(),
        note: agent.line.note.clone().map(Into::into),
        can_be_chosen: agent.can_be_chosen,
    }
}

pub(super) fn place_line(place: &PlaceOption) -> Line {
    Line {
        icon: None,
        title: place.title.into(),
        note: Some(place.note.into()),
        can_be_chosen: place.can_be_chosen,
    }
}
