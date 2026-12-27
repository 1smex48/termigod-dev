//! La barra dentro de una ventana, al lado de algo que hace de terminal, con un núcleo de
//! mentira: las órdenes se apuntan y los eventos se le dan a mano.

use std::cell::{Cell, RefCell};
use std::time::Duration;

use gpui::{
    AppContext as _, Bounds, Element as _, Entity, Hsla, InteractiveElement as _, IntoElement,
    KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent,
    ParentElement as _, PlatformInput, Quad, Render, Role, Styled as _, TestAppContext,
    VisualContext as _, VisualTestContext, div, px,
};
use tg_core::Removing;
use tg_core::session::{
    AgentVersion, Can, DetectError, Distance, GitInfo, Losses, Phase, Removal, RemoveMode, Resume,
    Seen, SessionInfo, State, VersionCheck,
};
use tg_settings::AppearanceSettings;
use tg_ui::{Theme, Tone};

use super::*;
use crate::testing::{
    CLOSED, IDLE, STOPPED, WAITING, WORKING, agent, id, leftover, losses, not_saved, photo,
    session, worktree,
};
use crate::when::tests::{moment, time};

mod heard;
mod hint;
mod looks;
mod notices;

/// Un fotograma de los tests.
const FRAME: Duration = Duration::from_millis(16);
const NOW: &str = "2026-12-27T14:35:00";

/// La ventana: algo que hace de terminal y, a su lado, la barra.
struct Host {
    bar: Entity<AgentsView>,
    terminal: FocusHandle,
    /// Las teclas que le han llegado al terminal.
    typed: Rc<RefCell<Vec<String>>>,
    width: Pixels,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let typed = Rc::clone(&self.typed);
        let terminal = div()
            .debug_selector(|| "terminal".to_owned())
            .track_focus(&self.terminal)
            .on_key_down(move |event: &KeyDownEvent, _, _| {
                typed.borrow_mut().push(event.keystroke.key.clone());
            })
            .flex_1()
            .h_full();
        // De una letra, en los tests solo se puede mirar lo que la subraya, que va de su color.
        let bar = div().flex_none().w(self.width).h_full().underline();
        div()
            .flex()
            .size_full()
            .child(terminal)
            .child(bar.child(self.bar.clone()))
    }
}

struct Bench<'a> {
    host: Entity<Host>,
    bar: Entity<AgentsView>,
    sent: Rc<RefCell<Vec<Command>>>,
    gone_to: Rc<RefCell<Vec<SessionId>>>,
    created: Rc<Cell<usize>>,
    cx: &'a mut VisualTestContext,
}

impl<'a> Bench<'a> {
    /// Recién abierta, sin saber nada, con el foco en el terminal.
    fn new(cx: &'a mut TestAppContext) -> Self {
        cx.update(|cx| {
            if !cx.has_global::<gpui_component::Theme>() {
                tg_ui::init(cx);
            }
        });
        let sent = Rc::new(RefCell::new(Vec::new()));
        let gone_to = Rc::new(RefCell::new(Vec::new()));
        let created = Rc::new(Cell::new(0));
        let (host, cx) = cx.add_window_view(|window, cx| {
            let log = Rc::clone(&sent);
            let send = move |command| log.borrow_mut().push(command);
            let (log, count) = (Rc::clone(&gone_to), Rc::clone(&created));
            let outside = Outside {
                go_to: Rc::new(move |session, _, _| log.borrow_mut().push(session)),
                new_session: Rc::new(move |_, _| count.set(count.get() + 1)),
            };
            let bar = cx.new(|cx| {
                let mut view = AgentsView::with_sender(send, outside, window, cx);
                view.moment = Box::new(|| moment(NOW));
                view
            });
            let terminal = cx.focus_handle();
            terminal.focus(window, cx);
            Host {
                bar,
                terminal,
                typed: Rc::default(),
                width: sizes::SIDEBAR_WIDTH,
            }
        });
        let bar = host.read_with(cx, |host, _| host.bar.clone());
        let bench = Self {
            host,
            bar,
            sent,
            gone_to,
            created,
            cx,
        };
        bench.cx.update(|window, _| window.activate_window());
        bench.cx.run_until_parked();
        bench
    }

    /// Con esas sesiones.
    fn with(cx: &'a mut TestAppContext, sessions: impl IntoIterator<Item = SessionInfo>) -> Self {
        let mut bench = Self::new(cx);
        bench.photo(photo(sessions));
        bench.rest();
        bench.sent();
        bench
    }

    fn update<R>(
        &mut self,
        change: impl FnOnce(&mut AgentsView, &mut Window, &mut Context<AgentsView>) -> R,
    ) -> R {
        let bar = self.bar.clone();
        let result =
            (self.cx).update(|window, cx| bar.update(cx, |bar, cx| change(bar, window, cx)));
        self.cx.run_until_parked();
        result
    }

    fn event(&mut self, event: Event) {
        self.update(|bar, window, cx| bar.on_event(event, window, cx));
    }

    fn photo(&mut self, photo: Sessions) {
        self.event(Event::Sessions(Arc::new(photo)));
    }

    /// Cambia algo de la última foto.
    fn change(&mut self, change: impl FnOnce(&mut Sessions)) {
        let mut photo = self.update(|bar, _, _| (*bar.photo).clone());
        change(&mut photo);
        self.photo(photo);
    }

    /// Se cae quien lleva las sesiones.
    fn go_down(&mut self) {
        self.event(Event::Error(Error {
            request: Request::LoadSessions,
            detail: "ha fallado".to_owned(),
            gone: false,
        }));
    }

    fn would_lose(&mut self, session: u64, losses: Losses) {
        let what = Removing::Session(id(session));
        self.event(Event::WouldLose { what, losses });
    }

    /// Lo que se ha mandado desde la última vez.
    fn sent(&mut self) -> Vec<SessionCommand> {
        self.cx.run_until_parked();
        let sent = self.sent.take().into_iter();
        let sent = sent.map(|command| match command {
            Command::Session(command) => command,
            other => panic!("no es de las sesiones: {other:?}"),
        });
        sent.collect()
    }

    fn gone_to(&mut self) -> Vec<u64> {
        self.cx.run_until_parked();
        self.gone_to
            .take()
            .into_iter()
            .map(SessionId::get)
            .collect()
    }

    /// Pasa ese tiempo, y se pintan los fotogramas que se hayan pedido.
    fn wait(&mut self, time: Duration) {
        self.cx.executor().advance_clock(time);
        self.cx.run_until_parked();
        self.cx.update(|window, cx| window.simulate_next_frame(cx));
        self.cx.run_until_parked();
    }

    /// Espera a que acabe todo lo que se mueve.
    fn rest(&mut self) {
        for _ in 0..3 {
            self.wait(motion::DURATION_SLOW);
        }
    }

    /// Cuántas veces se ha pintado y cuántas filas se han hecho desde la última vez.
    fn painted(&mut self) -> [usize; 2] {
        self.cx.run_until_parked();
        self.update(|bar, _, _| std::mem::take(&mut bar.painted))
    }

    fn press(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.cx.run_until_parked();
    }

    fn key(&mut self, key: &str, is_held: bool) {
        let os = self.cx.read(|cx| cx.platform_info().os);
        let event = PlatformInput::KeyDown(KeyDownEvent {
            keystroke: Keystroke::parse_with_os(key, os).unwrap(),
            is_held,
            prefer_character_input: false,
        });
        self.cx
            .update(|window, cx| window.dispatch_event(event, cx));
        self.cx.run_until_parked();
    }

    fn release(&mut self, key: &str) {
        let os = self.cx.read(|cx| cx.platform_info().os);
        let keystroke = Keystroke::parse_with_os(key, os).unwrap();
        self.cx.simulate_event(KeyUpEvent { keystroke });
        self.cx.run_until_parked();
    }

    /// Una tecla, apretada y soltada.
    fn stroke(&mut self, key: &str) {
        self.key(key, false);
        self.release(key);
    }

    fn bounds(&mut self, name: &str) -> Option<Bounds<Pixels>> {
        self.cx.debug_bounds(name.to_owned().leak())
    }

    #[track_caller]
    fn find(&mut self, name: &str) -> Bounds<Pixels> {
        self.bounds(name)
            .unwrap_or_else(|| panic!("no se ve {name}"))
    }

    /// El clic número `count` de los seguidos en el mismo sitio.
    fn click_at(&mut self, at: Point<Pixels>, count: usize) {
        self.cx.simulate_mouse_move(at, None, Modifiers::none());
        self.cx.simulate_event(MouseDownEvent {
            position: at,
            button: MouseButton::Left,
            click_count: count,
            ..MouseDownEvent::default()
        });
        self.cx.run_until_parked();
        self.cx.simulate_event(MouseUpEvent {
            position: at,
            button: MouseButton::Left,
            click_count: count,
            ..MouseUpEvent::default()
        });
        self.cx.run_until_parked();
    }

    #[track_caller]
    fn click(&mut self, name: &str) {
        let at = self.find(name).center();
        self.click_at(at, 1);
    }

    #[track_caller]
    fn right_click(&mut self, name: &str) {
        let at = self.find(name).center();
        self.cx.simulate_mouse_move(at, None, Modifiers::none());
        (self.cx).simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
        (self.cx).simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
        self.cx.run_until_parked();
    }

    /// Pulsa la opción `index` del menú abierto. Son del kit y no tienen nombre: se cuentan los
    /// píxeles, con una raya después de la primera.
    fn choose_with_mouse(&mut self, index: usize) {
        let at = self.update(|bar, _, _| bar.menu.as_ref().unwrap().at);
        let line = if index > 0 { 8. } else { 0. };
        let down = 18. + 28. * index as f32 + line;
        self.click_at(at + point(px(20.), px(down)), 1);
        assert!(
            self.update(|bar, _, _| bar.menu.is_none()),
            "no se ha pulsado"
        );
    }

    fn focus_bar(&mut self) {
        self.cx.update(|window, _| window.refresh());
        self.update(|bar, window, cx| bar.focus.clone().focus(window, cx));
        self.rest();
    }

    fn focus_terminal(&mut self) {
        let terminal = self
            .host
            .read_with(self.cx, |host, _| host.terminal.clone());
        self.cx.update(|window, cx| terminal.focus(window, cx));
        self.rest();
    }

    /// Quién tiene el foco.
    fn focused(&mut self) -> &'static str {
        let terminal = self
            .host
            .read_with(self.cx, |host, _| host.terminal.clone());
        self.update(|bar, window, cx| {
            let answers = bar.asked.iter().flat_map(|asked| &asked.focuses);
            let answers: Vec<_> = answers.cloned().collect();
            let is_last = answers.last().is_some_and(|one| one.is_focused(window));
            let menu = bar.menu.as_ref();
            for (name, is_it) in [
                ("terminal", terminal.is_focused(window)),
                ("barra", bar.focus.is_focused(window)),
                ("contador", bar.buttons.waiting.is_focused(window)),
                ("nueva", bar.buttons.new.is_focused(window)),
                ("empezar", bar.buttons.start.is_focused(window)),
                ("más", bar.buttons.more.is_focused(window)),
                ("buscar", bar.buttons.find.is_focused(window)),
                ("menú", menu.is_some_and(|menu| menu.has_focus(window, cx))),
                ("cancelar", is_last),
                (
                    "respuesta",
                    answers.iter().any(|one| one.is_focused(window)),
                ),
            ] {
                if is_it {
                    return name;
                }
            }
            "nada"
        })
    }

    /// La fila marcada, y si va con el color de lo que tiene el foco.
    fn marked(&mut self) -> (Option<RowId>, bool) {
        self.update(|bar, window, cx| bar.marked(window, cx))
    }

    fn marked_session(&mut self) -> Option<u64> {
        match self.marked().0? {
            RowId::Session(session) => Some(session.get()),
            other => panic!("no es una sesión: {other:?}"),
        }
    }

    fn question(&mut self) -> Option<String> {
        let words = self.update(|bar, _, _| bar.asked.as_ref().map(|asked| asked.words.clone()));
        words.map(|words| words.question.replace(['\u{2068}', '\u{2069}'], ""))
    }

    fn set_current(&mut self, current: Option<u64>) {
        self.update(|bar, _, cx| bar.set_current(current.map(id), cx));
    }

    fn width(&mut self, width: Pixels) {
        self.host.update(self.cx, |host, cx| {
            host.width = width;
            cx.notify();
        });
        self.rest();
    }

    /// Los textos que se ven y de qué color, línea a línea.
    fn texts(&mut self) -> Vec<(Hsla, Bounds<Pixels>)> {
        self.cx.update(|window, _| {
            let scale = window.scale_factor();
            let lines = window.painted_underlines().into_iter();
            let lines = lines.map(|line| {
                let place = line.bounds.map(|side| px(side.as_f32() / scale));
                (line.color, place)
            });
            lines.collect()
        })
    }

    /// Los de dentro de algo, de arriba abajo y de izquierda a derecha.
    #[track_caller]
    fn text_colors(&mut self, name: &str) -> Vec<Hsla> {
        let around = self.find(name);
        let inside = self.texts().into_iter();
        let inside = inside.filter(|(_, place)| around.contains(&place.center()));
        inside.map(|(color, _)| color).collect()
    }

    /// De qué color son las barras que lleva una fila al borde, si se ven.
    fn side_bars(&mut self, row: Bounds<Pixels>) -> Vec<Hsla> {
        self.cx.update(|window, _| {
            let scale = window.scale_factor();
            let quads = window.painted_quads().into_iter();
            let bars = quads.filter(|quad| {
                let place = quad.bounds.map(|side| px(side.as_f32() / scale));
                let width = quad.border_widths.left.as_f32() / scale;
                place == row && px(width) == sizes::INDICATOR && quad.border_color.a > 0.
            });
            // Cada borde se pinta en varios trozos.
            let mut colors: Vec<_> = bars.map(|quad| quad.border_color).collect();
            colors.dedup();
            colors
        })
    }

    fn hint(&mut self) -> Option<Bounds<Pixels>> {
        self.bounds("hint")
    }

    /// Lo que le llega a un lector de pantalla de algo ya hecho: qué es, cómo se llama y qué más
    /// se dice.
    fn heard<E: gpui::Element>(element: &E) -> (Option<Role>, String, String) {
        // El tipo es de `accesskit`, que aquí no se nombra: lo decide la llamada.
        let mut node = Default::default();
        element.write_a11y_info(&mut node);
        let name = node.label().or(node.value()).unwrap_or_default().to_owned();
        let description = node.description().unwrap_or_default().to_owned();
        (element.a11y_role(), name, description)
    }

    /// De qué color se han pintado los fondos lisos, sin repetir.
    fn fills(&mut self) -> Vec<(Hsla, Bounds<Pixels>)> {
        self.cx.update(|window, _| {
            let scale = window.scale_factor();
            let place = |quad: &Quad| quad.bounds.map(|side| px(side.as_f32() / scale));
            let quads = window.painted_quads();
            let fills = quads.iter().filter_map(|quad| {
                let color = quad.background.as_solid()?;
                (color.a > 0.).then(|| (color, place(quad)))
            });
            fills.collect()
        })
    }
}

/// Tantas sesiones inactivas de un proyecto.
fn many(count: u64) -> Vec<SessionInfo> {
    (1..=count).map(|at| session(at, "/a/web", IDLE)).collect()
}

fn remove(session: u64, removal: Removal) -> SessionCommand {
    let session = id(session);
    SessionCommand::Remove { session, removal }
}

fn safely(session: u64) -> SessionCommand {
    remove(session, Removal::Folder(RemoveMode::Safe))
}

// Nacer, y la primera pantalla.

#[gpui::test]
fn nace_pidiendo_las_sesiones_y_no_dice_que_no_hay(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    assert_eq!(bench.sent(), [SessionCommand::Load]);
    assert!(bench.bounds("new-session").is_some());
    for name in ["first-screen", "sessions"] {
        assert!(bench.bounds(name).is_none(), "{name}");
    }
    // Con el «+» apagado, pulsarlo no hace nada.
    bench.click("new-session");
    assert_eq!(bench.created.get(), 0);
    // Ni Intro.
    bench.focus_bar();
    bench.stroke("enter");
    assert_eq!((bench.created.get(), bench.gone_to()), (0, vec![]));
}

#[gpui::test]
fn sin_sesiones_busca_los_agentes_una_vez(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    bench.sent();
    for _ in 0..3 {
        bench.photo(photo([]));
    }
    assert_eq!(bench.sent(), [SessionCommand::FindAgents]);
    bench.event(Event::Agents(vec![agent(
        "Codex",
        Err(DetectError::NotInstalled),
    )]));
    bench.photo(photo([session(1, "/a", IDLE)]));
    bench.photo(photo([]));
    assert_eq!(bench.sent(), []);
    bench.click("find");
    assert_eq!(bench.sent(), [SessionCommand::FindAgents]);
    // Mientras busca está apagado, y si se pierde la respuesta se vuelve a pedir.
    bench.click("find");
    assert_eq!(bench.sent(), []);
    bench.event(Event::Lost(3));
    assert_eq!(bench.sent(), [SessionCommand::FindAgents]);
    // Si se cae quien las lleva no va a contestar nadie, y si vuelve se puede pedir otra vez.
    bench.go_down();
    bench.photo(photo([]));
    bench.click("find");
    assert_eq!(bench.sent(), [SessionCommand::FindAgents]);
}

/// Los que ha encontrado salen, con lo que les falta, y se oyen.
#[gpui::test]
fn la_primera_pantalla_ensena_los_agentes(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, []);
    let version = VersionCheck::Supported(AgentVersion::new(2, 1, 3));
    let found = vec![
        agent("Codex", Ok(version)),
        agent("opencode", Err(DetectError::NotInstalled)),
    ];
    let screen = bench.find("first-screen");
    assert!(bench.bounds("agent-codex").is_none());
    // El botón no se mueve al llegar la lista: quien fuera a pulsarlo le daría a otra cosa.
    let start = bench.find("start");
    bench.event(Event::Agents(found.clone()));
    assert_eq!(bench.find("start"), start);
    let theme = bench.cx.read(Theme::of);
    let (name, note) = (theme.text.primary.into(), theme.text.secondary.into());
    for (line, colors) in [
        ("agent-codex", vec![name]),
        ("agent-opencode", vec![name, note]),
    ] {
        assert!(screen.contains(&bench.find(line).center()), "{line}");
        assert_eq!(bench.text_colors(line), colors, "{line}");
    }
    let heard = bench.update(|_, _, cx| {
        let lines = found.iter().map(|one| empty::agent_line(one, cx));
        lines
            .map(|line| Bench::heard(&line.into_element()))
            .collect::<Vec<_>>()
    });
    let names = ["Codex 2.1.3", "opencode. No está en el PATH"];
    let expected = names.map(|name| (Some(Role::ListItem), name.to_owned(), String::new()));
    assert_eq!(heard, expected);
}

/// Con el teclado, el foco de la barra va a su botón, y el Intro crea una al soltarlo.
#[gpui::test]
fn la_primera_pantalla_se_usa_con_el_teclado(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, []);
    bench.focus_bar();
    assert_eq!(bench.focused(), "empezar");
    bench.key("enter", false);
    bench.key("enter", true);
    assert_eq!(bench.created.get(), 0);
    bench.release("enter");
    assert_eq!(bench.created.get(), 1);
    assert!(bench.bounds("ring").is_some());

    // Mientras busca, no hay a dónde ir.
    bench.press("tab");
    assert_eq!(bench.focused(), "empezar");
    let version = VersionCheck::Supported(AgentVersion::new(2, 1, 3));
    bench.event(Event::Agents(vec![agent("Codex", Ok(version))]));
    bench.press("tab");
    assert_eq!(bench.focused(), "buscar");
    bench.stroke("enter");
    assert_eq!(bench.sent(), [SessionCommand::FindAgents]);
    // El botón que se apaga no se queda con el foco.
    assert_eq!(bench.focused(), "empezar");

    // Sin ningún agente que se pueda usar no se puede crear.
    bench.event(Event::Agents(vec![agent(
        "Codex",
        Err(DetectError::NotInstalled),
    )]));
    assert_eq!(bench.focused(), "barra");
    bench.stroke("enter");
    bench.click("start");
    assert_eq!(bench.created.get(), 1);
}

/// La ventana pone el foco en la barra sin saber qué enseña, también dos veces seguidas antes de
/// que se pinte.
#[gpui::test]
fn el_foco_acaba_en_el_boton_lo_ponga_quien_lo_ponga(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    bench.update(|bar, window, cx| {
        bar.focus.clone().focus(window, cx);
        bar.on_event(Event::Sessions(Arc::new(photo([]))), window, cx);
        bar.focus.clone().focus(window, cx);
    });
    assert_eq!(bench.focused(), "empezar");
    bench.update(|bar, window, cx| bar.focus.clone().focus(window, cx));
    assert_eq!(bench.focused(), "empezar");
}

#[gpui::test]
fn al_llegar_la_primera_el_foco_pasa_a_la_lista(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, []);
    bench.focus_bar();
    bench.photo(photo([session(1, "/a", Phase::Creating)]));
    assert_eq!(bench.focused(), "barra");
    assert_eq!(bench.marked(), (Some(RowId::Session(id(1))), true));
    assert!(bench.bounds("first-screen").is_none());
}

/// Lo que se dice de cada agente, y de todos.
#[test]
fn cada_agente_dice_lo_que_le_falta() {
    use crate::pieces::{AgentLine, Mark, agents_note};
    let version = AgentVersion::new(2, 0, 9);
    let missing = |program: &str| program.into();
    let agents = [
        (
            Ok(VersionCheck::Supported(version)),
            Mark::Fine,
            "Codex 2.0.9",
            None,
        ),
        (
            Ok(VersionCheck::Older(version)),
            Mark::Doubtful,
            "Codex 2.0.9",
            Some("Anterior a la 2.1.0: puede no decir en qué está"),
        ),
        (
            Ok(VersionCheck::Unreadable),
            Mark::Doubtful,
            "Codex",
            Some("No se sabe su versión: puede no decir en qué está"),
        ),
        (
            Ok(VersionCheck::NoAnswer),
            Mark::Doubtful,
            "Codex",
            Some("No se sabe su versión: puede no decir en qué está"),
        ),
        (
            Err(DetectError::NotInstalled),
            Mark::Missing,
            "Codex",
            Some("No está en el PATH"),
        ),
        (
            Err(DetectError::ChosenNotFound {
                program: missing("mi codex"),
            }),
            Mark::Wrong,
            "Codex",
            Some("No hay ningún programa en «mi codex»"),
        ),
        (
            Err(DetectError::NeedsExecutable {
                found: missing("codex.cmd"),
            }),
            Mark::Wrong,
            "Codex",
            Some(
                "«codex.cmd» es un archivo de órdenes, y Termigod necesita el ejecutable del \
                 agente",
            ),
        ),
    ];
    for (found, mark, name, note) in agents {
        let line = AgentLine::of(&agent("Codex", found));
        assert_eq!((line.mark, line.name.as_str()), (mark, name));
        assert_eq!(line.note.as_deref(), note);
    }
    // En dos líneas, que es como sale en el cuadro.
    for (found, expected) in [
        (
            Ok(VersionCheck::NoAnswer),
            "No se sabe su versión: puede no decir en qué está",
        ),
        (
            Ok(VersionCheck::Older(AgentVersion::new(2, 0, 9))),
            "2.0.9 · anterior a la 2.1.0: puede no decir en qué está",
        ),
        (Err(DetectError::NotInstalled), "No está en el PATH"),
    ] {
        let line = AgentLine::in_two(&agent("Codex", found));
        assert_eq!(
            (&*line.name, line.note.as_deref()),
            ("Codex", Some(expected))
        );
    }

    let fine = || Ok(VersionCheck::Supported(version));
    let none = [agent("Codex", Err(DetectError::NotInstalled))];
    assert!(agents_note(&none).unwrap().starts_with("Instala uno"));
    assert!(agents_note(&[]).unwrap().starts_with("Instala uno"));
    let mut some = vec![
        agent("Claude Code", fine()),
        agent("Codex", fine()),
        agent("opencode", fine()),
        agent("otro", Err(DetectError::NotInstalled)),
    ];
    let note = "Sin probar todavía con Termigod: Claude Code, Codex y opencode.";
    assert_eq!(agents_note(&some).unwrap(), note);
    some[0].agent.verified = true;
    some[1].agent.verified = true;
    let note = "Sin probar todavía con Termigod: opencode.";
    assert_eq!(agents_note(&some).unwrap(), note);
    some[2].agent.verified = true;
    assert_eq!(agents_note(&some), None);
}

/// Con uno doble se abrirían dos cuadros para crearla.
#[gpui::test]
fn un_doble_clic_crea_una_sola(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, []);
    let version = VersionCheck::Supported(AgentVersion::new(2, 1, 3));
    bench.event(Event::Agents(vec![agent("Codex", Ok(version))]));
    for (at, name) in ["start", "new-session"].into_iter().enumerate() {
        let place = bench.find(name).center();
        bench.click_at(place, 1);
        bench.click_at(place, 2);
        assert_eq!(bench.created.get(), at + 1, "{name}");
        bench.photo(photo(many(2)));
    }
}

// Ir a una sesión.

#[gpui::test]
fn un_clic_va_a_la_sesion_y_no_se_lleva_el_foco(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, many(3));
    bench.click("session-2");
    assert_eq!(bench.gone_to(), [2]);
    assert_eq!(bench.focused(), "terminal");
    // Uno doble es ir una vez.
    let at = bench.find("session-3").center();
    bench.click_at(at, 1);
    bench.click_at(at, 2);
    assert_eq!(bench.gone_to(), [3]);
}

/// Quien recibe la petición lee la barra y le dice cuál es la elegida, sin pánicos.
#[gpui::test]
fn al_pedir_ir_ya_no_se_esta_cambiando(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, many(3));
    let bar = bench.bar.clone();
    bench.update(|view, _, _| {
        view.outside.go_to = Rc::new(move |session, _, cx| {
            assert_eq!(bar.read(cx).current, None);
            bar.update(cx, |bar, cx| bar.set_current(Some(session), cx));
        });
    });
    bench.click("session-2");
    assert_eq!(bench.marked(), (Some(RowId::Session(id(2))), false));
}

#[gpui::test]
fn las_flechas_inicio_y_fin(cx: &mut TestAppContext) {
    let sessions = [
        session(1, "/a", IDLE),
        session(2, "/a", IDLE),
        session(3, "/b", IDLE),
        SessionInfo {
            archived: true,
            ..session(4, "/b", CLOSED)
        },
    ];
    let mut bench = Bench::with(cx, sessions);
    bench.focus_bar();
    let row = |number| Some(RowId::Session(id(number)));
    let fold = Some(RowId::Fold(Fold::Archived));
    for (key, expected) in [
        ("up", row(1)),
        ("down", row(2)),
        // Los proyectos se saltan, y no se da la vuelta.
        ("down", row(3)),
        ("down", fold.clone()),
        ("down", fold.clone()),
        ("home", row(1)),
        ("end", fold.clone()),
        ("up", row(3)),
        ("ctrl-up", row(3)),
        ("shift-down", row(3)),
        ("a", row(3)),
    ] {
        bench.press(key);
        assert_eq!(bench.marked(), (expected, true), "{key}");
    }
    assert_eq!(bench.gone_to(), [0; 0]);
}

/// Apretar Intro no hace nada, repetirlo tampoco, y soltarlo va una sola vez: si fuera al
/// apretarlo, las repeticiones llegarían al agente.
#[gpui::test]
fn intro_va_al_soltarlo(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, many(3));
    bench.focus_bar();
    bench.press("down");
    bench.key("enter", false);
    for _ in 0..3 {
        bench.key("enter", true);
    }
    assert_eq!(bench.gone_to(), [0; 0]);
    bench.release("enter");
    assert_eq!(bench.gone_to(), [2]);
    bench.release("enter");
    assert_eq!(bench.gone_to(), [0; 0]);

    // Uno que se apretó en otro sitio no es para aquí.
    bench.key("enter", true);
    bench.release("enter");
    assert_eq!(bench.gone_to(), [0; 0]);
    // Con otra tecla por medio tampoco.
    bench.key("enter", false);
    bench.press("up");
    bench.release("enter");
    assert_eq!(bench.gone_to(), [0; 0]);
    bench.key("enter", false);
    bench.press("a");
    bench.release("enter");
    assert_eq!(bench.gone_to(), [0; 0]);
    // Ni si el foco se ha ido.
    bench.key("enter", false);
    bench.focus_terminal();
    bench.focus_bar();
    bench.release("enter");
    assert_eq!(bench.gone_to(), [0; 0]);
}

/// Entre apretar y soltar llega una foto sin esa sesión: no se va a la que ocupa su sitio.
#[gpui::test]
fn intro_y_clic_son_para_la_que_se_ve_al_apretar(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, many(3));
    bench.focus_bar();
    bench.key("enter", false);
    bench.change(|photo| {
        photo.list.remove(0);
    });
    bench.release("enter");
    assert_eq!(bench.gone_to(), [0; 0]);
    assert_eq!(bench.marked_session(), Some(2));

    let at = bench.find("session-2").center();
    let none = Modifiers::none();
    bench.cx.simulate_mouse_move(at, None, none);
    bench.cx.simulate_mouse_down(at, MouseButton::Left, none);
    bench.change(|photo| {
        photo.list.remove(0);
    });
    assert!(bench.find("session-3").contains(&at));
    bench.cx.simulate_mouse_up(at, MouseButton::Left, none);
    assert_eq!(bench.gone_to(), [0; 0]);
}

/// El tabulador da la vuelta por lo que hay, y el Intro de un botón no va a ninguna sesión.
#[gpui::test]
fn el_tabulador_pasa_por_todo(cx: &mut TestAppContext) {
    let sessions = [session(1, "/a", WAITING), session(2, "/a", IDLE)];
    let mut bench = Bench::with(cx, sessions);
    bench.focus_bar();
    for expected in ["contador", "nueva", "más", "barra"] {
        bench.press("tab");
        assert_eq!(bench.focused(), expected);
        let has_ring = bench.bounds("ring").is_some();
        assert_eq!(has_ring, expected != "barra", "{expected}");
        // La fila va con el color del foco si es con ella con la que se va a hacer algo.
        let is_active = bench.marked().1;
        assert_eq!(
            is_active,
            ["más", "barra"].contains(&expected),
            "{expected}"
        );
    }
    for expected in ["más", "nueva"] {
        bench.press("shift-tab");
        assert_eq!(bench.focused(), expected);
    }
    bench.stroke("enter");
    assert_eq!((bench.created.get(), bench.gone_to()), (1, vec![]));
    // Con el ratón no hay anillo.
    let at = bench.find("sessions").center();
    bench.cx.simulate_mouse_move(at, None, Modifiers::none());
    bench.cx.update(|window, _| window.refresh());
    bench.cx.run_until_parked();
    assert!(bench.bounds("ring").is_none());
}

// La que tiene el foco, y dónde está el teclado.

#[gpui::test]
fn da_igual_en_que_orden_lleguen_el_foco_y_que_ya_no_hay_ninguna(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, many(4));
    for is_before in [true, false] {
        bench.focus_terminal();
        bench.set_current(Some(3));
        assert_eq!(bench.marked(), (Some(RowId::Session(id(3))), false));
        if is_before {
            bench.set_current(None);
            assert_eq!(bench.marked(), (None, false));
        }
        bench.focus_bar();
        bench.set_current(None);
        assert_eq!(bench.marked(), (Some(RowId::Session(id(3))), true));
    }
    // Y al irse el foco a un shell, no se marca ninguna.
    bench.focus_terminal();
    assert_eq!(bench.marked(), (None, false));
}

#[gpui::test]
fn la_elegida_se_deja_a_la_vista_tambien_si_llega_antes_que_su_foto(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, many(50));
    assert!(bench.bounds("session-50").is_none());
    bench.set_current(Some(50));
    let list = bench.find("sessions");
    assert!(bench.find("session-50").bottom() <= list.bottom());

    bench.set_current(Some(1));
    bench.set_current(Some(60));
    assert!(bench.bounds("session-1").is_some());
    assert_eq!(bench.marked(), (None, false));
    bench.change(|photo| {
        photo.list[40].phase = WORKING;
    });
    bench.change(|photo| photo.list.push(session(60, "/a/web", IDLE)));
    assert_eq!(bench.marked_session(), Some(60));
    assert!(bench.find("session-60").bottom() <= list.bottom());
}

#[gpui::test]
fn si_se_va_la_elegida_se_elige_la_que_ocupa_su_sitio(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, many(4));
    bench.focus_bar();
    bench.press("down down");
    bench.change(|photo| {
        photo.list.remove(2);
    });
    assert_eq!(bench.marked(), (Some(RowId::Session(id(4))), true));
}

/// Al volver a la primera se ve también de qué proyecto es.
#[gpui::test]
fn al_subir_del_todo_se_ve_el_proyecto(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, many(50));
    bench.focus_bar();
    bench.press("end");
    bench.rest();
    let project = "project-/a/web";
    assert!(bench.bounds(project).is_none());
    bench.press("home");
    assert!(bench.find(project).top() >= bench.find("sessions").top());
}

#[gpui::test]
fn la_de_un_panel_archivada_marca_lo_que_la_guarda(cx: &mut TestAppContext) {
    let archived = SessionInfo {
        archived: true,
        ..session(2, "/a", CLOSED)
    };
    let mut bench = Bench::with(cx, [session(1, "/a", IDLE), archived]);
    bench.set_current(Some(2));
    let fold = Some(RowId::Fold(Fold::Archived));
    assert_eq!(bench.marked(), (fold.clone(), false));
    // Al venir a la barra no se salta a otra, y el Intro la despliega.
    bench.focus_bar();
    bench.set_current(None);
    assert_eq!(bench.marked(), (fold.clone(), true));
    bench.stroke("enter");
    assert_eq!(bench.gone_to(), [0; 0]);
    assert_eq!(bench.marked(), (fold, true));
    bench.press("down");
    assert_eq!(bench.marked_session(), Some(2));
    // Y con ella plegada otra vez, un clic.
    bench.press("up");
    bench.stroke("enter");
    bench.focus_terminal();
    bench.set_current(Some(2));
    bench.click("archived");
    assert_eq!(bench.marked_session(), Some(2));
}

/// Lo mismo si la archivan mientras se está en ella. Si la quitan, la que ocupa su sitio.
#[gpui::test]
fn si_archivan_la_del_panel_la_eleccion_se_va_con_ella(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, many(3));
    bench.set_current(Some(2));
    bench.change(|photo| photo.list[1].archived = true);
    let fold = Some(RowId::Fold(Fold::Archived));
    assert_eq!(bench.marked(), (fold.clone(), false));
    bench.focus_bar();
    bench.set_current(None);
    assert_eq!(bench.marked(), (fold, true));

    bench.photo(photo(many(3)));
    bench.focus_terminal();
    bench.set_current(Some(2));
    bench.change(|photo| {
        photo.list.remove(1);
    });
    bench.focus_bar();
    bench.set_current(None);
    assert_eq!(bench.marked(), (Some(RowId::Session(id(3))), true));

    // Si la archiva él desde aquí, sigue por donde iba.
    bench.press("up");
    bench.change(|photo| photo.list[0].archived = true);
    assert_eq!(bench.marked(), (Some(RowId::Session(id(3))), true));
}

#[gpui::test]
fn el_contador_va_pasando_por_las_que_esperan(cx: &mut TestAppContext) {
    let sessions = [
        session(1, "/a", WAITING),
        session(2, "/a", IDLE),
        session(3, "/b", WAITING),
        session(4, "/b", WAITING),
    ];
    let mut bench = Bench::with(cx, sessions);
    // En el orden en que se pusieron a esperar, y no en el de la lista.
    bench.change(|photo| photo.waiting = [4, 1, 3].map(id).to_vec());
    // Desde la barra, `current` es siempre `None`: se cuenta desde la última.
    for expected in [4, 1, 3, 4] {
        bench.focus_bar();
        bench.press("tab");
        bench.stroke("enter");
        assert_eq!(bench.gone_to(), [expected]);
        bench.set_current(Some(expected));
        bench.focus_terminal();
        bench.set_current(None);
    }
    // Uno doble no se salta ninguna.
    let at = bench.find("waiting").center();
    bench.click_at(at, 1);
    bench.set_current(Some(1));
    bench.click_at(at, 2);
    assert_eq!(bench.gone_to(), [1]);
    // Con una sola, a esa, aunque se esté ya en ella.
    bench.change(|photo| photo.waiting = vec![id(1)]);
    bench.click("waiting");
    assert_eq!(bench.gone_to(), [1]);
    bench.change(|photo| photo.waiting.clear());
    assert!(bench.bounds("waiting").is_none());
}

/// El botón que tiene el foco se va: el foco no se pierde.
#[gpui::test]
fn si_se_va_el_contador_el_foco_pasa_a_la_barra(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, [session(1, "/a", WAITING)]);
    bench.focus_bar();
    bench.press("tab");
    assert_eq!(bench.focused(), "contador");
    bench.photo(photo([session(1, "/a", IDLE)]));
    assert_eq!(bench.focused(), "barra");
}

// El menú.

#[gpui::test]
fn el_boton_derecho_marca_la_fila_y_el_foco_vuelve(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, many(3));
    bench.set_current(Some(1));
    bench.right_click("session-2");
    assert_eq!(bench.focused(), "menú");
    // También en el fotograma en el que se abre.
    assert_eq!(bench.marked(), (Some(RowId::Session(id(2))), true));
    assert_eq!(bench.gone_to(), [0; 0]);

    // Un clic fuera lo cierra, y el foco se va a donde se pulse.
    let outside = bench.find("sessions").bottom_right() - point(px(20.), px(20.));
    bench.click_at(outside, 1);
    assert!(bench.update(|bar, _, _| bar.menu.is_none()));
    assert_eq!(bench.focused(), "barra");
    bench.right_click("session-2");
    bench.click("terminal");
    assert!(bench.update(|bar, _, _| bar.menu.is_none()));
    assert_eq!(bench.focused(), "terminal");
    assert_eq!(bench.marked(), (Some(RowId::Session(id(1))), false));

    // Con otra fila se cambia de menú.
    bench.right_click("session-3");
    bench.right_click("session-2");
    assert_eq!(bench.marked().0, Some(RowId::Session(id(2))));
    assert_eq!(bench.focused(), "menú");
    bench.press("escape");
    // Con el teclado se queda en la barra: la tecla puede seguir apretada.
    assert_eq!(bench.focused(), "barra");
    assert!(bench.update(|bar, _, _| bar.menu.is_none()));
}

/// Lo que no pregunta se manda, y el foco vuelve a donde lo cogió el ratón.
#[gpui::test]
fn elegir_con_el_raton_devuelve_el_foco(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, many(3));
    bench.right_click("session-2");
    bench.choose_with_mouse(1);
    let session = id(2);
    assert_eq!(bench.sent(), [SessionCommand::Archive { session }]);
    assert_eq!((bench.focused(), bench.question()), ("terminal", None));
    // Con el foco ya en la barra, ahí se queda.
    bench.focus_bar();
    bench.right_click("session-2");
    bench.choose_with_mouse(0);
    assert_eq!(bench.sent(), [SessionCommand::Stop { session }]);
    assert_eq!(bench.focused(), "barra");
}

/// Con el teclado: se abre, se elige con las flechas y se manda.
#[gpui::test]
fn el_menu_se_usa_entero_con_el_teclado(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, many(3));
    for open in ["menu", "shift-f10"] {
        bench.focus_bar();
        bench.press("home down");
        bench.press(open);
        assert_eq!(bench.focused(), "menú", "{open}");
        // El primero es «Parar».
        bench.press("down");
        bench.key("enter", false);
        assert_eq!(bench.sent(), [SessionCommand::Stop { session: id(2) }]);
        assert_eq!(bench.focused(), "barra");
        // Lo que quede de ese Intro no va a ninguna sesión.
        bench.key("enter", true);
        bench.release("enter");
        assert_eq!(bench.gone_to(), [0; 0]);
    }
    // Desde el botón de la fila.
    bench.press("tab tab");
    assert_eq!(bench.focused(), "más");
    bench.stroke("enter");
    assert_eq!(bench.focused(), "menú");
}

/// Con el teclado sale al pie de su fila, también con la lista desplazada.
#[gpui::test]
fn el_menu_sale_al_pie_de_su_fila(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, many(50));
    bench.focus_bar();
    for (keys, row) in [("home down", "session-2"), ("end", "session-50")] {
        bench.press(keys);
        bench.rest();
        bench.press("menu");
        let at = bench.update(|bar, _, _| bar.menu.as_ref().unwrap().at);
        assert_eq!(at, bench.find(row).bottom_left(), "{row}");
        bench.press("escape");
    }
}

#[gpui::test]
fn el_boton_de_mas_sale_en_la_elegida_y_bajo_el_raton(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, many(3));
    assert!(bench.bounds("more").is_none());
    let agent = bench.find("beside");
    let row = bench.find("session-2");
    bench
        .cx
        .simulate_mouse_move(row.center(), None, Modifiers::none());
    bench.rest();
    let more = bench.find("more");
    assert!(row.contains(&more.center()));
    assert_eq!(bench.find("beside"), agent, "nada se mueve");
    bench.click("more");
    assert_eq!(bench.focused(), "menú");
    assert_eq!(bench.gone_to(), [0; 0], "no es un clic en la fila");
    bench.press("escape");

    let away = bench.find("terminal").center();
    bench.cx.simulate_mouse_move(away, None, Modifiers::none());
    bench.focus_terminal();
    assert!(bench.bounds("more").is_none());
    bench.set_current(Some(3));
    assert!(
        bench
            .find("session-3")
            .contains(&bench.find("more").center())
    );
}

#[gpui::test]
fn el_menu_se_cierra_si_cambia_lo_que_ofrece(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, many(2));
    bench.right_click("session-1");
    // Lo de otra sesión, y lo que no cambia el menú, da igual.
    bench.change(|photo| {
        photo.list[1] = session(2, "/a/web", CLOSED);
        photo.list[0].phase = WORKING;
    });
    assert_eq!(bench.focused(), "menú");
    bench.change(|photo| photo.list[0] = session(1, "/a/web", CLOSED));
    assert!(bench.update(|bar, _, _| bar.menu.is_none()));
    assert_ne!(bench.focused(), "menú");
}

#[gpui::test]
fn el_menu_de_una_carpeta_se_cierra_si_ya_no_esta(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, many(1));
    bench.change(|photo| photo.leftovers = vec![leftover("menu", State::Ready)]);
    bench.focus_bar();
    bench.press("end");
    bench.stroke("enter");
    bench.press("down menu");
    assert_eq!(bench.focused(), "menú");
    bench.change(|photo| photo.leftovers.push(leftover("otra", State::Ready)));
    assert_eq!(bench.focused(), "menú");
    bench.change(|photo| photo.leftovers.clear());
    assert!(bench.update(|bar, _, _| bar.menu.is_none()));
    assert_ne!(bench.focused(), "menú");
}

/// Algo le quita el foco sin cerrarlo, como la paleta: no se queda encima.
#[gpui::test]
fn el_menu_se_cierra_si_pierde_el_foco(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, many(2));
    bench.right_click("session-1");
    bench.focus_terminal();
    assert!(bench.update(|bar, _, _| bar.menu.is_none()));
    assert_eq!(bench.focused(), "terminal");
}

/// Lo que no tiene nada que ofrecer ni abre menú ni lleva el botón.
#[gpui::test]
fn sin_nada_que_ofrecer_no_hay_menu(cx: &mut TestAppContext) {
    let busy = SessionInfo {
        can: Can::default(),
        ..session(1, "/a", WORKING)
    };
    let mut bench = Bench::with(cx, [busy]);
    bench.right_click("session-1");
    assert!(bench.update(|bar, _, _| bar.menu.is_none()));
    assert_eq!(bench.focused(), "terminal");
    bench.focus_bar();
    bench.press("menu");
    assert_eq!(bench.focused(), "barra");
    assert!(bench.bounds("more").is_none());
}

// Las preguntas.

/// Con el ratón, el foco vuelve al terminal; mientras tanto, empieza en «Cancelar».
#[gpui::test]
fn una_pregunta_pedida_coge_el_foco_y_lo_devuelve(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, [session(1, "/a", WORKING)]);
    bench.right_click("session-1");
    bench.choose_with_mouse(0);
    let question = "«sesión 1» está trabajando. ¿La paro?";
    assert_eq!(bench.question().unwrap(), question);
    assert_eq!(bench.focused(), "cancelar");
    assert_eq!(bench.sent(), []);
    bench.rest();
    bench.click("answer-Yes");
    assert_eq!(bench.sent(), [SessionCommand::Stop { session: id(1) }]);
    assert_eq!(bench.question(), None);
    assert_eq!(bench.focused(), "terminal");
}

/// La pregunta deja la lista más baja: la fila de la que habla se sigue viendo.
#[gpui::test]
fn al_preguntar_la_fila_se_sigue_viendo(cx: &mut TestAppContext) {
    let sessions = many(50).into_iter();
    let mut bench = Bench::with(
        cx,
        sessions.map(|one| SessionInfo {
            is_working: true,
            ..one
        }),
    );
    bench.focus_bar();
    bench.press("end menu down");
    bench.key("enter", false);
    assert!(bench.question().unwrap().starts_with("«sesión 50»"));
    let (list, row) = (bench.find("sessions"), bench.find("session-50"));
    assert!(row.bottom() <= list.bottom());
    assert!(bench.find("question").top() >= list.bottom());
}

#[gpui::test]
fn una_pregunta_se_contesta_con_el_teclado(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, [session(1, "/a", WORKING)]);
    bench.focus_bar();
    let ask = |bench: &mut Bench| {
        bench.press("menu down");
        bench.key("enter", false);
        assert_eq!(bench.focused(), "cancelar");
        // Ese Intro sigue apretado, y al soltarlo no contesta nada.
        bench.key("enter", true);
        bench.release("enter");
        assert!(bench.question().is_some());
    };
    ask(&mut bench);
    bench.stroke("enter");
    assert_eq!((bench.question(), bench.sent()), (None, vec![]));
    assert_eq!(bench.focused(), "barra");
    ask(&mut bench);
    bench.press("escape");
    assert_eq!((bench.question(), bench.sent()), (None, vec![]));
    ask(&mut bench);
    bench.press("shift-tab");
    assert_eq!(bench.focused(), "respuesta");
    bench.stroke("enter");
    assert_eq!(bench.sent(), [SessionCommand::Stop { session: id(1) }]);
    assert_eq!(bench.focused(), "barra");
    assert_eq!(bench.gone_to(), [0; 0]);
}

/// «Quitar» y «Quitar y perderlo» salen en el mismo sitio, y lo segundo llega enseguida: el
/// segundo clic de uno doble no confirma algo que nadie ha leído.
#[gpui::test]
fn un_doble_clic_no_confirma_lo_que_llega_despues(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, [session(1, "/a", CLOSED)]);
    bench.right_click("session-1");
    bench.choose_with_mouse(2);
    bench.rest();
    let at = bench.find("answer-Yes").center();
    bench.click_at(at, 1);
    assert_eq!(bench.sent(), [safely(1)]);
    bench.would_lose(1, losses(1));
    bench.rest();
    let yes = bench.find("answer-Yes").center();
    for at in [at, yes] {
        bench.click_at(at, 2);
        assert_eq!(bench.sent(), []);
        assert!(bench.question().unwrap().starts_with("Esto solo está"));
    }
    bench.click_at(yes, 1);
    let discard = Removal::Folder(RemoveMode::Discard(losses(1)));
    assert_eq!(bench.sent(), [remove(1, discard)]);
}

/// Se aprieta en una pregunta y, antes de soltar, hay otra en su sitio.
#[gpui::test]
fn apretar_en_una_pregunta_y_soltar_en_otra_no_es_contestar(cx: &mut TestAppContext) {
    let sessions = [session(1, "/a", WORKING), session(2, "/a", WORKING)];
    let mut bench = Bench::with(cx, sessions);
    for number in [1, 2] {
        bench.update(|bar, window, cx| bar.act(Act::Stop, id(number), window, cx));
    }
    bench.rest();
    assert!(bench.question().unwrap().starts_with("«sesión 1»"));
    let at = bench.find("answer-Yes").center();
    let none = Modifiers::none();
    bench.cx.simulate_mouse_move(at, None, none);
    bench.cx.simulate_mouse_down(at, MouseButton::Left, none);
    bench.change(|photo| photo.list[0] = session(1, "/a", CLOSED));
    assert!(bench.question().unwrap().starts_with("«sesión 2»"));
    assert!(bench.find("answer-Yes").contains(&at));
    bench.cx.simulate_mouse_up(at, MouseButton::Left, none);
    assert_eq!(bench.sent(), []);
    assert!(bench.question().is_some());
}

/// La que llega mientras se teclea en un terminal no se lleva las teclas.
#[gpui::test]
fn una_pregunta_que_llega_sola_no_roba_el_teclado(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, [session(1, "/a", CLOSED)]);
    bench.right_click("session-1");
    bench.choose_with_mouse(2);
    bench.rest();
    bench.click("answer-Yes");
    assert_eq!(bench.sent(), [safely(1)]);
    assert_eq!(bench.focused(), "terminal");
    bench.would_lose(1, losses(3));
    assert!(bench.question().is_some());
    assert_eq!(bench.focused(), "terminal");
    let role = |bench: &mut Bench| bench.update(|bar, _, _| bar.asked.as_ref().unwrap().role());
    assert_eq!(role(&mut bench), Role::Alert);
    bench.stroke("enter");
    assert_eq!(bench.sent(), []);
    let typed = bench.host.read_with(bench.cx, |host, _| host.typed.take());
    assert_eq!(typed, ["enter"]);

    // Si se contesta con el ratón, el foco sigue donde estaba.
    bench.rest();
    bench.click("answer-No");
    assert_eq!(bench.focused(), "terminal");

    // Con el foco en la barra, sí lo coge: es donde se está mirando.
    bench.focus_bar();
    bench.press("menu down down down");
    bench.stroke("enter");
    bench.press("shift-tab");
    bench.stroke("enter");
    assert_eq!(bench.sent(), [safely(1)]);
    assert_eq!(bench.focused(), "barra");
    bench.would_lose(1, losses(3));
    assert_eq!(bench.focused(), "cancelar");
    assert_eq!(role(&mut bench), Role::AlertDialog);
}

/// Ni se lo quita a un menú abierto: la siguiente flecha movería otra cosa.
#[gpui::test]
fn una_pregunta_que_llega_sola_no_tapa_un_menu(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, [session(1, "/a", CLOSED), session(2, "/a", IDLE)]);
    bench.focus_bar();
    bench.press("menu down down down");
    bench.stroke("enter");
    bench.press("shift-tab");
    bench.stroke("enter");
    assert_eq!(bench.sent(), [safely(1)]);
    bench.press("down menu");
    bench.would_lose(1, losses(1));
    assert_eq!(bench.focused(), "menú");
    assert!(bench.question().is_some());
}

/// El terminal del que vino el foco ya no cuenta si después se ha venido a la barra a propósito.
#[gpui::test]
fn el_foco_no_vuelve_a_un_sitio_de_hace_rato(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, [session(1, "/a", WORKING)]);
    bench.right_click("session-1");
    bench.choose_with_mouse(0);
    bench.focus_terminal();
    bench.focus_bar();
    bench.press("shift-tab");
    assert_eq!(bench.focused(), "cancelar");
    bench.click("answer-No");
    assert_eq!(bench.focused(), "barra");
}

/// Se cierra sola con el foco dentro: un Intro que iba para «Cancelar» no acaba en un agente.
#[gpui::test]
fn si_la_pregunta_se_cierra_sola_el_foco_se_queda_en_la_barra(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, [session(1, "/a", WORKING)]);
    bench.right_click("session-1");
    bench.choose_with_mouse(0);
    assert_eq!(bench.focused(), "cancelar");
    bench.photo(photo([session(1, "/a", CLOSED)]));
    assert_eq!(bench.question(), None);
    assert_eq!(bench.focused(), "barra");
}

/// Con una pregunta sin contestar, pedir otra cosa que pregunta lleva a la que hay.
#[gpui::test]
fn pedir_algo_con_otra_pregunta_abierta_lleva_a_ella(cx: &mut TestAppContext) {
    let sessions = [session(1, "/a", WORKING), session(2, "/a", WORKING)];
    let mut bench = Bench::with(cx, sessions);
    bench.right_click("session-1");
    bench.choose_with_mouse(0);
    bench.focus_terminal();
    bench.right_click("session-2");
    bench.choose_with_mouse(0);
    assert!(bench.question().unwrap().starts_with("«sesión 1»"));
    assert_eq!(bench.focused(), "cancelar");
    bench.rest();
    bench.click("answer-No");
    // La otra llega ahora, sin quitarle el foco al terminal.
    assert!(bench.question().unwrap().starts_with("«sesión 2»"));
    assert_eq!(bench.focused(), "terminal");
}

/// Un nombre larguísimo, muchas pérdidas, avisos y una barra estrecha y baja: los botones se
/// ven, y la fila de la que se habla también.
#[gpui::test]
fn los_botones_de_una_pregunta_caben_siempre(cx: &mut TestAppContext) {
    for has_notices in [false, true] {
        for width in [200., 230., 260.] {
            // Lo que le queda en la ventana más pequeña, y algo más.
            for height in [392., 480.] {
                let mut bench = Bench::new(cx);
                bench.width(px(width));
                let window = bench.cx.window_handle();
                let size = gpui::size(px(640.), px(height));
                bench.cx.simulate_window_resize(window, size);
                check_the_buttons(&mut bench, has_notices);
            }
        }
    }
}

fn check_the_buttons(bench: &mut Bench, has_notices: bool) {
    let long = SessionInfo {
        name: "M".repeat(300),
        ..session(1, "/a", CLOSED)
    };
    bench.photo(Sessions {
        restore_skipped: has_notices,
        problem: has_notices.then(not_saved),
        ..photo([long])
    });
    bench.update(|bar, window, cx| bar.act(Act::Remove, id(1), window, cx));
    bench.rest();
    let check = |bench: &mut Bench, answers: &[&str]| {
        let bar = bench.find("agents");
        let (list, row) = (bench.find("sessions"), bench.find("session-1"));
        assert!(row.bottom() <= list.bottom(), "{row:?}, {list:?}");
        assert!(bench.find("question").top() >= list.bottom());
        for answer in answers {
            let button = bench.find(answer);
            assert!(button.left() >= bar.left(), "{answer}: {button:?}, {bar:?}");
            assert!(
                button.right() <= bar.right(),
                "{answer}: {button:?}, {bar:?}"
            );
            assert!(
                button.bottom() <= bar.bottom(),
                "{answer}: {button:?}, {bar:?}"
            );
        }
    };
    check(bench, &["answer-Yes", "answer-No"]);
    bench.click("answer-Yes");
    bench.would_lose(1, losses(9));
    bench.rest();
    check(bench, &["answer-Yes", "answer-No"]);
    bench.click("answer-Yes");
    let why = "un programa tiene abierto algo de «".to_owned() + &"carpeta/".repeat(40) + "»";
    bench.event(Event::Error(Error {
        request: Request::RemoveSession(id(1)),
        detail: why,
        gone: false,
    }));
    bench.rest();
    check(bench, &["answer-Again", "answer-Yes", "answer-No"]);
}

/// Llega poco a poco y acaba viéndose del todo: la pregunta y lo que se perdería.
#[gpui::test]
fn una_pregunta_acaba_viendose(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, [session(1, "/a", CLOSED)]);
    bench.update(|bar, window, cx| bar.act(Act::Remove, id(1), window, cx));
    bench.click("answer-Yes");
    bench.would_lose(1, losses(2));
    let theme = bench.cx.read(Theme::of);
    let see = |bench: &mut Bench| {
        let mut colors = bench.text_colors("question-text");
        colors.dedup();
        colors
    };
    let (primary, secondary) = (theme.text.primary.into(), theme.text.secondary.into());
    let whole: [Hsla; 2] = [primary, secondary];
    assert_ne!(see(&mut bench), whole);
    bench.rest();
    assert_eq!(see(&mut bench), whole);
}

// Lo plegado.

#[gpui::test]
fn lo_archivado_se_despliega_y_se_reanuda(cx: &mut TestAppContext) {
    let archived = SessionInfo {
        archived: true,
        can: Can {
            archive: false,
            ..STOPPED
        },
        ..session(2, "/a", CLOSED)
    };
    let mut bench = Bench::with(cx, [session(1, "/a", IDLE), archived]);
    assert!(bench.bounds("session-2").is_none());
    let at = bench.find("archived").center();
    bench.click_at(at, 1);
    // El segundo clic de uno doble no lo vuelve a plegar.
    bench.click_at(at, 2);
    bench.right_click("session-2");
    bench.press("down");
    bench.key("enter", false);
    let session = id(2);
    let what = Resume::Previous;
    assert_eq!(bench.sent(), [SessionCommand::Resume { session, what }]);

    // Y con el teclado.
    bench.focus_bar();
    bench.press("home down");
    assert_eq!(bench.marked().0, Some(RowId::Fold(Fold::Archived)));
    bench.stroke("enter");
    assert!(bench.bounds("session-2").is_none());
    assert_eq!(bench.marked().0, Some(RowId::Fold(Fold::Archived)));
    bench.stroke("enter");
    assert!(bench.bounds("session-2").is_some());
}

/// Un clic o un Intro en una carpeta no pregunta si se borra: enseña su menú.
#[gpui::test]
fn una_carpeta_suelta_abre_su_menu_y_se_quita(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, []);
    bench.change(|photo| photo.leftovers = vec![leftover("menu", State::Ready)]);
    bench.click("folders");
    let folder = std::path::Path::new("wt/menu").display();
    bench.click(&format!("folder-{folder}"));
    assert_eq!((bench.question(), bench.focused()), (None, "menú"));
    bench.press("escape");
    assert_eq!(bench.focused(), "barra");
    bench.stroke("enter");
    assert_eq!((bench.question(), bench.focused()), (None, "menú"));
    bench.press("down");
    bench.key("enter", false);
    let question = "¿Borro la carpeta «menu»? La rama se queda.";
    assert_eq!(bench.question().unwrap(), question);
    bench.sent();
    bench.press("shift-tab");
    bench.stroke("enter");
    let command = SessionCommand::RemoveLeftover {
        folder: worktree("menu"),
        mode: RemoveMode::Safe,
    };
    assert_eq!(bench.sent(), [command]);
}

// La lista: no salta, y no cuesta más por tener más.

#[gpui::test]
fn lo_que_se_ve_no_salta_al_llegar_o_irse_otras(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, many(50));
    bench.focus_bar();
    bench.set_current(Some(30));
    bench.rest();
    let before = bench.find("session-28");
    let steps: [fn(&mut Sessions); 4] = [
        |photo| {
            photo.list.remove(3);
        },
        |photo| photo.list.push(session(90, "/a/ajo", IDLE)),
        |photo| photo.list[5].archived = true,
        |photo| photo.list.iter_mut().for_each(|one| one.phase = WORKING),
    ];
    for (at, step) in steps.into_iter().enumerate() {
        bench.change(step);
        assert_eq!(bench.find("session-28"), before, "paso {at}");
        assert_eq!(bench.marked_session(), Some(30), "paso {at}");
    }
}

#[gpui::test]
fn con_cincuenta_se_hacen_las_mismas_filas_que_con_quinientas(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, many(50));
    let paint = |bench: &mut Bench, count| {
        bench.photo(photo(many(count)));
        bench.rest();
        bench.painted();
        bench.update(|_, _, cx| cx.notify());
        bench.painted()
    };
    let [renders, rows] = paint(&mut bench, 50);
    assert_eq!(renders, 1);
    // Las que caben, y poco más.
    let fit = bench.find("sessions").size.height / sizes::SESSION_ROW_HEIGHT;
    assert!((rows as f32) < fit + 5., "{rows} filas, y caben {fit}");
    assert_eq!(paint(&mut bench, 500), [renders, rows]);
}

// El reposo.

/// Lo que no cambia nada a la vista no repinta.
#[gpui::test]
fn lo_que_no_se_ve_no_repinta(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, many(50));
    bench.painted();
    bench.change(|_| {});
    bench.change(|photo| photo.list[45].phase = WORKING);
    bench.change(|photo| {
        photo.list[0].git.changes = Some(Seen {
            value: 0,
            at: time(NOW),
        });
    });
    bench.change(|photo| {
        photo.list[0].version = Some(VersionCheck::NoAnswer);
    });
    bench.event(Event::Agents(Vec::new()));
    bench.event(Event::Stopped);
    bench.event(Event::Lost(1));
    bench.would_lose(1, losses(1));
    bench.set_current(None);
    assert_eq!(bench.painted()[0], 0);

    // Y lo que se ve, una vez.
    bench.change(|photo| photo.list[1].name = "otra".to_owned());
    assert_eq!(bench.painted()[0], 1);
    bench.change(|photo| {
        photo.list[45].phase = WAITING;
        photo.waiting = vec![id(46)];
    });
    assert_eq!(bench.painted()[0], 1, "la cabecera");
}

/// Sin ninguna trabajando no hay reloj; con una a la vista, dos veces por segundo; y si está
/// fuera de la vista, ninguna.
#[gpui::test]
fn en_reposo_no_se_pinta(cx: &mut TestAppContext) {
    let hour = Duration::from_secs(60 * 60);
    for count in [0, 1, 10, 50] {
        let mut bench = Bench::with(cx, many(count));
        bench.painted();
        bench.wait(hour);
        assert_eq!(bench.painted()[0], 0, "{count}");
    }
    let mut bench = Bench::with(cx, many(50));
    bench.change(|photo| photo.list[45].phase = WORKING);
    bench.painted();
    let seconds = Duration::from_secs(10);
    bench.cx.executor().advance_clock(seconds);
    assert_eq!(bench.painted()[0], 0);
    bench.change(|photo| photo.list[1].phase = WORKING);
    bench.painted();
    bench.cx.executor().advance_clock(seconds);
    assert_eq!(bench.painted()[0], 20);
    bench.change(|photo| photo.list[1].phase = IDLE);
    bench.painted();
    bench.wait(hour);
    assert_eq!(bench.painted()[0], 0);
}

/// De una fila que se va con el ratón encima no queda nada: ni al volver.
#[gpui::test]
fn una_fila_que_se_va_no_deja_rastro(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, many(3));
    let at = bench.find("session-3").center();
    bench.cx.simulate_mouse_move(at, None, Modifiers::none());
    bench.rest();
    assert!(bench.bounds("more").is_some());
    bench.change(|photo| {
        photo.list.pop();
    });
    let is_clean = |bar: &mut AgentsView| {
        let lights = &bar.lights;
        lights.hovered.is_none() && lights.hovers.is_empty()
    };
    assert!(bench.update(|bar, _, _| is_clean(bar)));
}

/// Lo que se mueve acaba, y con el movimiento reducido no se mueve.
#[gpui::test]
fn mover_la_eleccion_se_anima_y_acaba(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, many(5));
    bench.focus_bar();
    bench.painted();
    bench.press("down");
    let mut frames = 0;
    for _ in 0..60 {
        bench.wait(FRAME);
        frames += bench.painted()[0];
    }
    // Uno es el de lo que sale al quedarse quieto.
    let most = motion::DURATION_NORMAL.as_millis() / FRAME.as_millis();
    assert!(frames > 5 && frames <= most as usize + 4, "{frames}");
    assert!(bench.update(|bar, _, _| bar.lights.marks.len() == 1));

    bench.cx.update(|_, cx| cx.set_reduce_motion(true));
    bench.rest();
    bench.painted();
    bench.press("down");
    bench.painted();
    bench.wait(FRAME);
    assert_eq!(bench.painted()[0], 0);
}

/// Los iconos que usa la barra y no pone `tg-ui` vienen con el kit: GPUI no dice nada de uno que
/// no encuentra, y deja el hueco.
#[test]
fn los_iconos_van_dentro_del_programa() {
    use gpui::AssetSource as _;
    use gpui_kit_assets::{Assets, IconName};
    for icon in [
        IconName::Plus,
        IconName::Ellipsis,
        IconName::ChevronDown,
        IconName::ChevronRight,
        IconName::CircleCheck,
        IconName::CircleX,
        IconName::TriangleAlert,
        IconName::Info,
    ] {
        let svg = Assets.load(&icon.path()).unwrap();
        assert!(svg.is_some_and(|svg| svg.starts_with(b"<svg")), "{icon:?}");
    }
}
