//! El cuadro en una ventana, encima de algo que hace de terminal, con un núcleo de mentira: las
//! órdenes se apuntan y los eventos se le dan a mano.

use std::cell::{Cell, RefCell};

use gpui::{
    Bounds, Element as _, Empty, Hsla, InteractiveElement as _, IntoElement, Keystroke, Modifiers,
    MouseButton, MouseDownEvent, MouseUpEvent, ParentElement as _, PlatformInput, Point, Render,
    Role, StatefulInteractiveElement as _, StyleRefinement, Styled as _, TestAppContext,
    VisualTestContext, div, px, size,
};
use gpui_component::Root;
use tg_core::session::{
    AgentId, AgentVersion, DetectError, FoundAgent, PrepareEnd, Prepared, SessionError,
    SessionInfo, Stopped, VersionCheck, Warning,
};
use tg_ui::Theme;

use super::*;
use crate::testing::{IDLE, agent, id, loose_folder, no_git, photo, repository, session, settings};
use crate::view::{AgentsView, Outside};

mod creating;
mod looks;
mod typing;

/// Un fotograma de los tests.
const FRAME: Duration = Duration::from_millis(16);

/// La ventana: algo que hace de terminal, la barra a su lado y el cuadro encima.
struct Host {
    new: Entity<NewSession>,
    bar: Entity<AgentsView>,
    terminal: FocusHandle,
    /// Las teclas que le han llegado al terminal.
    typed: Rc<RefCell<Vec<String>>>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let typed = Rc::clone(&self.typed);
        let terminal = div()
            .id("terminal")
            .debug_selector(|| "terminal".to_owned())
            .on_drag((), |(), _, _, cx| cx.new(|_| Empty))
            .track_focus(&self.terminal)
            .on_key_down(move |event: &KeyDownEvent, _, _| {
                typed.borrow_mut().push(event.keystroke.key.clone());
            })
            .flex_1()
            .h_full();
        let whole = StyleRefinement::default().absolute().top_0().left_0();
        // De una letra, en los tests solo se puede mirar lo que la subraya, que va de su color.
        div()
            .relative()
            .flex()
            .size_full()
            .underline()
            .child(terminal)
            .child(
                div()
                    .flex_none()
                    .w(px(260.))
                    .h_full()
                    .child(self.bar.clone()),
            )
            .child(self.new.clone().cached(whole.size_full()))
    }
}

/// Mientras vive, alguien escucha.
struct Ear(Rc<Cell<usize>>);

impl Drop for Ear {
    fn drop(&mut self) {
        self.0.set(self.0.get() - 1);
    }
}

struct Bench<'a> {
    host: Entity<Host>,
    new: Entity<NewSession>,
    sent: Rc<RefCell<Vec<Command>>>,
    gone_to: Rc<RefCell<Vec<(u64, &'static str)>>>,
    listening: Rc<Cell<usize>>,
    cx: &'a mut VisualTestContext,
}

impl<'a> Bench<'a> {
    /// Cerrado, con el foco en el terminal.
    fn new(cx: &'a mut TestAppContext) -> Self {
        cx.update(tg_ui::init);
        let sent: Rc<RefCell<Vec<Command>>> = Rc::default();
        let gone_to: Rc<RefCell<Vec<(u64, &'static str)>>> = Rc::default();
        let listening: Rc<Cell<usize>> = Rc::default();
        let slot: Rc<RefCell<Option<Entity<Host>>>> = Rc::default();
        let (_, cx) = cx.add_window_view(|window, cx| {
            let host = cx.new(|cx| {
                // Que el tabulador pudiera ir a parar ahí.
                let terminal = cx.focus_handle().tab_stop(true);
                terminal.focus(window, cx);
                let (log, ears, next) = (Rc::clone(&sent), Rc::clone(&listening), Cell::new(100));
                let core = Core {
                    send: Box::new(move |command| log.borrow_mut().push(command)),
                    new_id: Box::new(move || id(next.replace(next.get() + 1))),
                    listen: Box::new(move |_, cx| {
                        ears.set(ears.get() + 1);
                        let ear = Ear(Rc::clone(&ears));
                        cx.spawn(async move |_, _| {
                            let _ear = ear;
                            std::future::pending::<()>().await;
                        })
                    }),
                };
                let (log, focus) = (Rc::clone(&gone_to), terminal.clone());
                let go_to: GoTo = Rc::new(move |session, window, _| {
                    let is_back = focus.is_focused(window);
                    let from = if is_back { "terminal" } else { "otro" };
                    log.borrow_mut().push((session.get(), from));
                });
                let new = cx.new(|cx| {
                    let mut new = NewSession::with_core(core, go_to, window, cx);
                    // Que lo que se prueba no dependa del sistema.
                    new.is_unsure = |_| false;
                    new
                });
                let outside = Outside {
                    go_to: Rc::new(|_, _, _| {}),
                    new_session: Rc::new(|_, _| {}),
                };
                let bar = cx.new(|cx| AgentsView::with_sender(|_| {}, outside, window, cx));
                Host {
                    new,
                    bar,
                    terminal,
                    typed: Rc::default(),
                }
            });
            slot.replace(Some(host.clone()));
            Root::new(host, window, cx)
        });
        let host = slot.take().unwrap();
        let new = host.read_with(cx, |host, _| host.new.clone());
        let mut bench = Self {
            host,
            new,
            sent,
            gone_to,
            listening,
            cx,
        };
        bench.cx.simulate_resize(size(px(1280.), px(800.)));
        bench.cx.update(|window, _| window.activate_window());
        bench.rest();
        bench
    }

    /// Abierto y con todo contestado: la última sesión fue de Claude Code en `/web`, en su propia
    /// carpeta.
    fn ready(cx: &'a mut TestAppContext) -> Self {
        let mut bench = Self::new(cx);
        bench.open_with([session(1, "/web", IDLE)]);
        bench.agents(three());
        bench.looked("/web", repository(&["refs/heads/dev"]));
        bench.sent();
        assert_eq!(bench.blocked(), None);
        bench
    }

    /// Lo abre y le da lo primero que llega siempre: los ajustes y la foto.
    fn open_with(&mut self, sessions: impl IntoIterator<Item = SessionInfo>) {
        self.open();
        self.event(Event::Settings(Arc::default()));
        self.photo(photo(sessions));
        self.rest();
    }

    /// Como lo abre la app con su atajo: la tecla se suelta después.
    fn open(&mut self) {
        self.update(NewSession::open);
    }

    fn update<R>(
        &mut self,
        change: impl FnOnce(&mut NewSession, &mut Window, &mut Context<NewSession>) -> R,
    ) -> R {
        let new = self.new.clone();
        let result =
            (self.cx).update(|window, cx| new.update(cx, |new, cx| change(new, window, cx)));
        self.cx.run_until_parked();
        result
    }

    #[track_caller]
    fn event(&mut self, event: Event) {
        assert_eq!(self.listening.get(), 1, "no escucha nadie");
        self.update(|new, window, cx| new.on_event(event, window, cx));
    }

    #[track_caller]
    fn photo(&mut self, photo: Sessions) {
        self.event(Event::Sessions(Arc::new(photo)));
    }

    #[track_caller]
    fn agents(&mut self, agents: Vec<FoundAgent>) {
        self.event(Event::Agents(agents));
    }

    #[track_caller]
    fn looked(&mut self, folder: &str, info: FolderInfo) {
        let (folder, found) = (folder.into(), Ok(info));
        self.event(Event::FolderLooked { folder, found });
    }

    #[track_caller]
    fn created(&mut self, session: u64, created: Created) {
        let session = id(session);
        self.event(Event::SessionCreated { session, created });
    }

    #[track_caller]
    fn failed(&mut self, request: Request, detail: &str) {
        self.event(Event::Error(Error {
            request,
            detail: detail.to_owned(),
            gone: false,
        }));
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

    /// La sesión que se ha pedido, que es lo único que se ha mandado.
    #[track_caller]
    fn order(&mut self) -> Order {
        match self.sent().as_slice() {
            [SessionCommand::Create(order)] => order.clone(),
            other => panic!("no se ha pedido una: {other:?}"),
        }
    }

    fn gone_to(&mut self) -> Vec<(u64, &'static str)> {
        self.cx.run_until_parked();
        self.gone_to.take()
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

    fn painted(&mut self) -> usize {
        self.cx.run_until_parked();
        self.update(|new, _, _| std::mem::take(&mut new.painted))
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

    fn write(&mut self, text: &str) {
        self.cx.simulate_input(text);
        self.cx.run_until_parked();
    }

    fn bounds(&mut self, name: &str) -> Option<Bounds<Pixels>> {
        self.cx.debug_bounds(name.to_owned().leak())
    }

    #[track_caller]
    fn find(&mut self, name: &str) -> Bounds<Pixels> {
        self.bounds(name)
            .unwrap_or_else(|| panic!("no se ve {name}"))
    }

    fn click_at(&mut self, at: Point<Pixels>) {
        self.cx.simulate_mouse_move(at, None, Modifiers::none());
        self.cx.simulate_event(MouseDownEvent {
            position: at,
            button: MouseButton::Left,
            click_count: 1,
            ..MouseDownEvent::default()
        });
        self.cx.run_until_parked();
        self.cx.simulate_event(MouseUpEvent {
            position: at,
            button: MouseButton::Left,
            click_count: 1,
            ..MouseUpEvent::default()
        });
        self.cx.run_until_parked();
    }

    #[track_caller]
    fn click(&mut self, name: &str) {
        let at = self.find(name).center();
        self.click_at(at);
    }

    /// Quién tiene el foco.
    fn focused(&mut self) -> &'static str {
        let terminal = self.terminal();
        self.update(|new, window, cx| {
            let is_on = |focus: &FocusHandle| focus.is_focused(window);
            let buttons = &new.buttons;
            for (name, is_it) in [
                ("terminal", is_on(&terminal)),
                ("nombre", is_on(&new.name.focus_handle(cx))),
                ("agente", is_on(&new.agents.focus)),
                ("carpeta", is_on(&new.folder.focus_handle(cx))),
                ("elegir", is_on(&buttons.choose)),
                ("volver a mirar", is_on(&buttons.look_again)),
                ("dónde", is_on(&new.places.focus)),
                ("rama", new.branch_has_focus(window, cx)),
                ("cerrar", is_on(&buttons.close)),
                ("crear", is_on(&buttons.create)),
                ("ir", is_on(&buttons.go)),
                ("orden", is_on(&new.runs[0].focus)),
                ("argumentos", is_on(&new.runs[1].focus)),
                ("error", is_on(&new.mishap.focus)),
                ("salida", is_on(&new.output.focus)),
                ("cuadro", is_on(&new.focus)),
            ] {
                if is_it {
                    return name;
                }
            }
            "nada"
        })
    }

    fn terminal(&mut self) -> FocusHandle {
        self.host
            .read_with(self.cx, |host, _| host.terminal.clone())
    }

    /// Las teclas que le han llegado al terminal.
    fn typed(&mut self) -> Vec<String> {
        let typed = self
            .host
            .read_with(self.cx, |host, _| Rc::clone(&host.typed));
        typed.take()
    }

    fn is_open(&mut self) -> bool {
        self.update(|new, _, _| new.is_open())
    }

    fn name(&mut self) -> String {
        self.update(|new, _, cx| new.name.read(cx).value().to_string())
    }

    fn folder(&mut self) -> String {
        self.update(|new, _, cx| new.folder.read(cx).value().to_string())
    }

    fn shown(&mut self) -> Shown {
        self.update(|new, _, _| new.shown.clone())
    }

    fn blocked(&mut self) -> Option<String> {
        self.shown().blocker.map(|blocker| blocker.text)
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

    /// Los de dentro de algo, de arriba abajo.
    #[track_caller]
    fn text_colors(&mut self, name: &str) -> Vec<Hsla> {
        let around = self.find(name);
        let inside = self.texts().into_iter();
        let inside = inside.filter(|(_, place)| around.contains(&place.center()));
        inside.map(|(color, _)| color).collect()
    }
}

/// Lo que le llega a un lector de pantalla de algo ya hecho: qué es, cómo se llama y qué más se
/// dice.
fn heard<E: gpui::Element>(element: &E) -> (Option<Role>, String, String) {
    // El tipo es de `accesskit`, que aquí no se nombra: lo decide la llamada.
    let mut node = Default::default();
    element.write_a11y_info(&mut node);
    let name = node.label().or(node.value()).unwrap_or_default().to_owned();
    let description = node.description().unwrap_or_default().to_owned();
    (element.a11y_role(), name, description)
}

/// Los que hay en este equipo: dos que se pueden usar y uno que no está.
fn three() -> Vec<FoundAgent> {
    let version = VersionCheck::Supported(AgentVersion::new(2, 1, 3));
    vec![
        agent("Claude Code", Ok(version)),
        agent("Codex", Ok(version)),
        agent("opencode", Err(DetectError::NotInstalled)),
    ]
}

fn claude() -> AgentId {
    AgentId::new("claude-code").unwrap()
}

fn warned() -> Created {
    Created {
        warnings: vec![Warning::LfsPointers],
        prepared: None,
    }
}

/// La que se está creando, en esa fase.
fn going(number: u64, phase: Phase) -> [SessionInfo; 2] {
    [session(1, "/web", IDLE), session(number, "/web", phase)]
}
