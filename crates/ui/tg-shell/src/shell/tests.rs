//! La vista entera, con paneles de mentira, en una ventana de mentira y con el ratón y el
//! teclado de los tests de GPUI.

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::atomic::{AtomicU32, Ordering};

use gpui::{
    Bounds, EntityId, Focusable, KeyBinding, KeyDownEvent, Modifiers, Pixels, Point, Quad,
    ScaledPixels, Size, TestAppContext, VisualTestContext, WeakEntity, actions, canvas, point, px,
    size,
};
use gpui_component::ActiveTheme as _;
use gpui_component::dock::DockPlacement;
use tg_types::{Axis, LayoutNode, PanelId, PanelKind, preset};
use tg_ui::motion;
use tg_vt::ColorScheme;

use super::*;
use crate::Panel;
use crate::testing::{
    Random, column, deepest, photo, review, row, session, spec, tabs, terminal, three, widest,
};

actions!(tests, [Shortcut]);

/// Lo que miran los tests de los otros módulos.
impl Shell {
    pub(crate) fn current(&self) -> Option<&LayoutSpec> {
        self.layouts.current()
    }

    pub(crate) fn panels(&self) -> &Panels {
        &self.panels
    }

    pub(crate) fn focused_panel(&self, window: &Window, cx: &App) -> Option<PanelSpec> {
        self.focused(window, cx)
    }

    pub(crate) fn notice_texts(&self) -> Vec<String> {
        let texts = self.notices.iter().map(|notice| notice.text.to_string());
        texts.collect()
    }

    /// El núcleo al que se vuelve a suscribir si se pierde el hilo.
    pub(crate) fn set_core(&mut self, core: Arc<CoreHandle>) {
        self.core = Some(core);
    }

    /// Si los ajustes que tiene ponen algún atajo.
    pub(crate) fn has_user_keys(&self) -> bool {
        !self.settings.settings.keybindings.is_empty()
    }

    pub(crate) fn is_listening(&self) -> bool {
        self.events.is_some()
    }
}

/// Un panel de mentira: apunta lo que le llega.
struct Fake {
    panel: PanelSpec,
    focus: FocusHandle,
    /// Algo de dentro que también coge el foco, como un campo de búsqueda.
    inner: FocusHandle,
    log: Rc<Log>,
}

#[derive(Default)]
struct Log {
    sent: RefCell<Vec<Command>>,
    made: RefCell<Vec<(PanelSpec, WeakEntity<Fake>)>>,
    keys: RefCell<Vec<(PanelSpec, String)>>,
    /// Lo que ha medido cada panel, cada vez que se ha pintado.
    painted: RefCell<Vec<(PanelSpec, Size<Pixels>)>>,
    /// El título del panel 1 es larguísimo.
    long: Cell<bool>,
    /// Cuántas veces se ha pedido un título, o sea, pintado una pestaña.
    titles: Cell<usize>,
    shortcuts: Cell<usize>,
}

impl Panel for Fake {
    fn title(&self, _: &App) -> SharedString {
        self.log.titles.set(self.log.titles.get() + 1);
        let id = self.panel.id.get();
        if id == 1 && self.log.long.get() {
            return "Un título larguísimo ".repeat(40).into();
        }
        format!("Panel {id}").into()
    }
}

impl Focusable for Fake {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Fake {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (panel, id) = (self.panel, self.panel.id.get());
        let (log, keys) = (Rc::clone(&self.log), Rc::clone(&self.log));
        div()
            .debug_selector(move || format!("panel-{id}"))
            .track_focus(&self.focus)
            .size_full()
            .on_key_down(move |event: &KeyDownEvent, _, _| {
                let key = event.keystroke.key.clone();
                keys.keys.borrow_mut().push((panel, key));
            })
            .child(div().track_focus(&self.inner))
            .child(
                canvas(
                    move |bounds, _, _| log.painted.borrow_mut().push((panel, bounds.size)),
                    |_, _, _, _| {},
                )
                .size_full(),
            )
    }
}

/// La ventana, con los atajos colgados de un elemento de dentro y no de la raíz, como en
/// el prototipo S1: así solo funcionan si algo de dentro tiene el foco.
struct Host {
    shell: Entity<Shell>,
    /// El de toda la ventana: pulsar donde nadie lo coge no se lo lleva.
    root: FocusHandle,
    /// Algo encima del dock, como lo será la paleta de comandos.
    overlay: Option<FocusHandle>,
    log: Rc<Log>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let log = Rc::clone(&self.log);
        div().track_focus(&self.root).size_full().child(
            div()
                .size_full()
                .on_action(move |_: &Shortcut, _, _| log.shortcuts.set(log.shortcuts.get() + 1))
                .child(self.shell.clone())
                .children(self.overlay.as_ref().map(|focus| div().track_focus(focus))),
        )
    }
}

struct Bench<'a> {
    host: Entity<Host>,
    shell: Entity<Shell>,
    log: Rc<Log>,
    cx: &'a mut VisualTestContext,
}

impl<'a> Bench<'a> {
    /// Sin que haya contestado nadie. Los paneles, sean del tipo que sean, los hace alguien.
    fn loading(cx: &'a mut TestAppContext, surface: Surface) -> Self {
        let review = review(0, 0).kind;
        let kinds = [
            PanelKind::Terminal,
            PanelKind::Editor,
            PanelKind::Agents,
            review,
        ];
        Self::making(cx, surface, &kinds)
    }

    /// Lo mismo, pero solo hay quien haga los de `kinds`: los demás salen como zonas vacías.
    fn making(cx: &'a mut TestAppContext, surface: Surface, kinds: &[PanelKind]) -> Self {
        cx.update(tg_ui::init);
        cx.update(|cx| cx.bind_keys([KeyBinding::new("alt-1", Shortcut, None)]));
        let log = Rc::new(Log::default());
        let (host, cx) = cx.add_window_view(|window, cx| {
            let mut panels = Panels::new();
            for &kind in kinds {
                let log = Rc::clone(&log);
                panels = panels.with(kind, move |panel, _, cx| {
                    let fake = cx.new(|cx| Fake {
                        panel,
                        focus: cx.focus_handle(),
                        inner: cx.focus_handle(),
                        log: Rc::clone(&log),
                    });
                    log.made.borrow_mut().push((panel, fake.downgrade()));
                    fake
                });
            }
            let sent = Rc::clone(&log);
            let send = move |command| sent.sent.borrow_mut().push(command);
            Host {
                shell: cx.new(|cx| Shell::with_sender(send, surface, panels, window, cx)),
                root: cx.focus_handle(),
                overlay: None,
                log: Rc::clone(&log),
            }
        });
        let shell = host.read_with(cx, |host, _| host.shell.clone());
        Self {
            host,
            shell,
            log,
            cx,
        }
    }

    /// Con las tres leídas: `layout` es la que se ve, y las otras, las de [`three`].
    fn with(cx: &'a mut TestAppContext, surface: Surface, layout: LayoutSpec) -> Self {
        let mut bench = Self::loading(cx, surface);
        for other in Surface::ALL {
            let layout = if other == surface {
                layout.clone()
            } else {
                three(other)
            };
            bench.event(Event::LayoutLoaded {
                surface: other,
                layout: Some(layout),
            });
        }
        bench.log.sent.borrow_mut().clear();
        bench
    }

    fn three(cx: &'a mut TestAppContext, surface: Surface) -> Self {
        Self::with(cx, surface, three(surface))
    }

    fn update<R>(
        &mut self,
        change: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) -> R,
    ) -> R {
        let shell = self.shell.clone();
        let result =
            (self.cx).update(|window, cx| shell.update(cx, |shell, cx| change(shell, window, cx)));
        self.cx.run_until_parked();
        result
    }

    fn event(&mut self, event: Event) {
        self.update(|shell, window, cx| shell.on_event(event, window, cx));
    }

    fn show(&mut self, surface: Surface) {
        self.update(|shell, window, cx| shell.show(surface, window, cx));
    }

    fn close(&mut self, panel: PanelSpec) {
        self.update(|shell, window, cx| shell.close(panel, window, cx));
    }

    fn focus(&mut self, panel: PanelSpec) {
        self.update(|shell, window, cx| {
            let focus = shell.panels.get(panel).unwrap().outer().clone();
            focus.focus(window, cx);
        });
    }

    fn layout(&mut self) -> LayoutSpec {
        self.update(|shell, _, _| shell.layouts.current().unwrap().clone())
    }

    /// La que hay en el dock, sin fiarse de la que cree tener la vista.
    fn docked(&mut self) -> LayoutSpec {
        self.update(|shell, _, cx| {
            let state = shell.area.read(cx).dump(cx);
            let known = shell.layouts.current().unwrap();
            let fresh = convert::to_spec(&state, shell.surface(), None).unwrap();
            assert!(tree::same_shape(&fresh, known), "{fresh:?}\n{known:?}");
            convert::to_spec(&state, shell.surface(), Some(known)).unwrap()
        })
    }

    /// Las disposiciones que se han mandado guardar desde la última vez.
    fn saved(&mut self) -> Vec<(Surface, LayoutSpec)> {
        let sent = std::mem::take(&mut *self.log.sent.borrow_mut());
        sent.into_iter()
            .filter_map(|command| match command {
                Command::SaveLayout { surface, layout } => Some((surface, layout)),
                // La que se ve se apunta siempre al cambiar, y de las sesiones se dice siempre
                // cuáles se ven: tienen sus tests.
                Command::SaveSurface { .. } | Command::Session(_) => None,
                other => panic!("{other:?}"),
            })
            .collect()
    }

    fn find(&mut self, selector: String) -> Option<Bounds<Pixels>> {
        self.cx.debug_bounds(selector.leak())
    }

    fn bounds(&mut self, what: &str, panel: PanelSpec) -> Bounds<Pixels> {
        let selector = format!("{what}-{}", panel.id.get());
        self.find(selector.clone()).expect(&selector)
    }

    /// Los rectángulos pintados justo en ese sitio, en el último fotograma.
    fn painted(&mut self, bounds: Bounds<Pixels>) -> Vec<Quad> {
        self.cx.update(|window, _| {
            let bounds = bounds.scale(window.scale_factor());
            let near = |a: ScaledPixels, b: ScaledPixels| (a - b).as_f32().abs() <= 2.;
            let mut quads = window.painted_quads();
            quads.retain(|quad| {
                near(quad.bounds.left(), bounds.left())
                    && near(quad.bounds.top(), bounds.top())
                    && near(quad.bounds.right(), bounds.right())
                    && near(quad.bounds.bottom(), bounds.bottom())
            });
            quads
        })
    }

    fn body(&mut self, panel: PanelSpec) -> Bounds<Pixels> {
        self.bounds("panel", panel)
    }

    /// El título de una pestaña, lejos de la cruz.
    fn title(&mut self, panel: PanelSpec) -> Point<Pixels> {
        let tab = self.bounds("tab", panel);
        point(tab.left() + px(12.), tab.center().y)
    }

    /// El final de la barra del grupo de `panel`, que está a la vista.
    fn rest(&mut self, panel: PanelSpec) -> Point<Pixels> {
        let body = self.body(panel);
        point(body.right() - px(8.), body.top() - px(12.))
    }

    fn drag(&mut self, from: Point<Pixels>, to: Point<Pixels>) {
        self.press(from);
        self.travel(from, to);
        self.release(to);
    }

    fn press(&mut self, at: Point<Pixels>) {
        let cx = &mut *self.cx;
        cx.simulate_mouse_move(at, None, Modifiers::none());
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    }

    fn travel(&mut self, from: Point<Pixels>, to: Point<Pixels>) {
        for step in 1..=10 {
            let step = step as f32 / 10.;
            let at = point(
                from.x + (to.x - from.x) * step,
                from.y + (to.y - from.y) * step,
            );
            (self.cx).simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
        }
    }

    fn release(&mut self, at: Point<Pixels>) {
        (self.cx).simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        self.cx.run_until_parked();
    }

    fn click(&mut self, at: Point<Pixels>) {
        self.press(at);
        self.release(at);
    }

    /// Pasan `count` fotogramas. Devuelve en cuántos había algo pedido.
    fn frames(&mut self, count: usize) -> usize {
        let mut asked = 0;
        for _ in 0..count {
            (self.cx.executor()).advance_clock(std::time::Duration::from_millis(16));
            let waiting = self.cx.update(|window, cx| window.simulate_next_frame(cx));
            self.cx.run_until_parked();
            asked += usize::from(waiting > 0);
        }
        asked
    }

    /// El teclado llega a este panel y a ninguno más, y los atajos funcionan.
    #[track_caller]
    fn assert_typing_into(&mut self, panel: PanelSpec) {
        self.log.keys.borrow_mut().clear();
        self.log.shortcuts.set(0);
        self.cx.simulate_keystrokes("a alt-1");
        assert_eq!(*self.log.keys.borrow(), [(panel, "a".to_owned())]);
        assert_eq!(self.log.shortcuts.get(), 1, "el atajo no llega");
        let focused = self.update(|shell, window, cx| shell.focused(window, cx));
        assert_eq!(focused, Some(panel));
    }

    fn entity(&self, panel: PanelSpec) -> EntityId {
        let made = self.log.made.borrow();
        let all: Vec<_> = made.iter().filter(|(one, _)| *one == panel).collect();
        assert_eq!(all.len(), 1, "se ha hecho más de una vez");
        all[0].1.upgrade().unwrap().entity_id()
    }

    /// Los paneles que siguen vivos, de todos los que se han hecho.
    fn alive(&mut self) -> HashSet<PanelSpec> {
        self.cx.run_until_parked();
        let made = self.log.made.borrow();
        let alive = made.iter().filter(|(_, fake)| fake.upgrade().is_some());
        alive.map(|(panel, _)| *panel).collect()
    }

    fn notices(&mut self) -> Vec<String> {
        self.update(|shell, _, _| shell.notice_texts())
    }
}

const TERMINAL: PanelSpec = PanelSpec::new(PanelId::new(1), PanelKind::Terminal);
const EDITOR: PanelSpec = PanelSpec::new(PanelId::new(2), PanelKind::Editor);
const AGENTS: PanelSpec = PanelSpec::new(PanelId::new(3), PanelKind::Agents);

fn failed(request: Request) -> Event {
    Event::Error(Error {
        request,
        detail: "no queda sitio".to_owned(),
        gone: false,
    })
}

// El arranque, y las tres.

#[gpui::test]
fn no_se_hace_ningun_panel_hasta_tener_las_tres(cx: &mut TestAppContext) {
    let mut bench = Bench::loading(cx, Surface::TerminalFirst);
    let asked = Surface::ALL.map(|surface| Command::LoadLayout { surface });
    assert_eq!(*bench.log.sent.borrow(), asked);

    for surface in [Surface::TerminalFirst, Surface::AgentsFirst] {
        let layout = Some(three(surface));
        bench.event(Event::LayoutLoaded { surface, layout });
        assert!(bench.log.made.borrow().is_empty());
    }
    let only = spec(tabs(0, [7]));
    bench.event(Event::LayoutLoaded {
        surface: Surface::EditorFirst,
        layout: Some(only.clone()),
    });
    // Los de la que se ve, y no los de las otras.
    assert_eq!(bench.alive(), HashSet::from([TERMINAL, EDITOR, AGENTS]));
    assert_eq!(bench.docked(), three(Surface::TerminalFirst));
    bench.assert_typing_into(TERMINAL);

    bench.show(Surface::EditorFirst);
    assert_eq!(bench.docked(), only);
    bench.assert_typing_into(terminal(7));
}

/// Poner una disposición no es cambiarla: no se guarda nada, y vuelve idéntica.
#[gpui::test]
fn ida_y_vuelta_por_el_dock(cx: &mut TestAppContext) {
    let mut layouts: Vec<_> = Surface::ALL.map(three).into();
    layouts.extend([
        spec(tabs(1, [1, 2])),
        spec(tabs(0, [1])),
        spec(deepest()),
        spec(widest()),
        spec(row([(1, tabs(0, [1])), (u16::MAX, tabs(0, [2]))])),
    ]);
    layouts.extend((0..40).map(|seed| Random::new(seed).layout(12)));
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    for layout in layouts {
        bench.update(|shell, window, cx| {
            shell.layouts.change(layout.clone());
            shell.apply(window, cx);
            shell.focus_front(window, cx);
        });
        assert_eq!(bench.docked(), layout);
        assert_eq!(bench.layout(), layout);

        // La ventana cambia de tamaño, también hasta uno en el que no caben, y vuelve.
        for (width, height) in [(1000., 700.), (240., 160.), (2560., 1440.), (1920., 1080.)] {
            bench.cx.simulate_resize(size(px(width), px(height)));
            bench.cx.run_until_parked();
            assert_eq!(bench.docked(), layout);
        }
        assert_eq!(bench.saved(), []);
    }
}

/// Abrir la ventana no quita de lo guardado los paneles de sesión, que hace quien hace los
/// terminales, y no se guarda nada hasta que se mueve algo.
#[gpui::test]
fn los_paneles_de_sesion_no_se_pierden(cx: &mut TestAppContext) {
    let layouts = [
        row([
            (2, LayoutNode::tabs(0, [TERMINAL, session(5, 7)])),
            (1, LayoutNode::tabs(0, [session(6, 8)])),
            (1, LayoutNode::tabs(0, [EDITOR])),
        ]),
        // Sin ningún panel de otra cosa. El de una sesión es el mismo en las tres.
        LayoutNode::tabs(0, [session(5, 7)]),
        column([
            (1, LayoutNode::tabs(0, [session(5, 7)])),
            (1, LayoutNode::tabs(0, [session(10, 9)])),
        ]),
    ]
    .map(spec);
    let mut bench = Bench::loading(cx, Surface::ALL[0]);
    bench.log.sent.borrow_mut().clear();
    for (surface, layout) in Surface::ALL.into_iter().zip(&layouts) {
        let layout = Some(layout.clone());
        bench.event(Event::LayoutLoaded { surface, layout });
    }
    for (surface, layout) in Surface::ALL.into_iter().zip(&layouts) {
        bench.show(surface);
        assert_eq!(bench.saved(), []);
        assert_eq!(bench.docked(), *layout);
    }
    assert!(bench.notices().is_empty());

    bench.show(Surface::ALL[0]);
    let moved = session(6, 8);
    let title = bench.update(|shell, _, cx| shell.panels.get(moved).unwrap().title(cx));
    assert_eq!(title, "Panel 6");
    let (from, to) = (bench.title(moved), bench.body(TERMINAL).center());
    bench.drag(from, to);
    let after = spec(row([
        (1, LayoutNode::tabs(2, [TERMINAL, session(5, 7), moved])),
        (1, LayoutNode::tabs(0, [EDITOR])),
    ]));
    let saved = bench.saved();
    assert_eq!(saved.len(), 1);
    assert!(tree::same_shape(&saved[0].1, &after), "{saved:?}");
    assert_eq!(bench.docked(), saved[0].1);
}

/// Abrir la ventana tampoco quita los de revisión, que todavía no los hace nadie y salen como zonas
/// vacías: ni si los hay de la misma sesión, ni si no hay ninguno de otra cosa. Que la sesión ya no
/// exista no cambia nada. Al mover algo se guardan con lo demás.
#[gpui::test]
fn los_paneles_de_revision_no_se_pierden(cx: &mut TestAppContext) {
    let layouts = [
        row([
            (2, LayoutNode::tabs(0, [TERMINAL, session(5, 7)])),
            (1, LayoutNode::tabs(1, [review(6, 7), review(7, 7)])),
            (1, LayoutNode::tabs(0, [EDITOR])),
        ]),
        LayoutNode::tabs(0, [review(6, 7)]),
        column([
            (1, LayoutNode::tabs(0, [review(6, 7)])),
            (1, LayoutNode::tabs(0, [review(10, u64::MAX)])),
        ]),
    ]
    .map(spec);
    let made = [PanelKind::Terminal, PanelKind::Editor, PanelKind::Agents];
    let mut bench = Bench::making(cx, Surface::ALL[0], &made);
    bench.log.sent.borrow_mut().clear();
    for (surface, layout) in Surface::ALL.into_iter().zip(&layouts) {
        let layout = Some(layout.clone());
        bench.event(Event::LayoutLoaded { surface, layout });
    }
    bench.event(Event::Sessions(photo([]).into()));
    for (surface, layout) in Surface::ALL.into_iter().zip(&layouts) {
        bench.show(surface);
        assert_eq!(bench.saved(), []);
        assert_eq!(bench.docked(), *layout);
    }
    assert!(bench.notices().is_empty());

    bench.show(Surface::ALL[0]);
    let moved = review(6, 7);
    let title = bench.update(|shell, _, cx| shell.panels.get(moved).unwrap().title(cx));
    assert_eq!(title, "Revisión");
    let (from, to) = (bench.title(moved), bench.body(TERMINAL).center());
    bench.drag(from, to);
    let after = spec(row([
        (2, LayoutNode::tabs(2, [TERMINAL, session(5, 7), moved])),
        (1, LayoutNode::tabs(0, [review(7, 7)])),
        (1, LayoutNode::tabs(0, [EDITOR])),
    ]));
    let saved = bench.saved();
    assert_eq!(saved.len(), 1);
    assert!(tree::same_shape(&saved[0].1, &after), "{saved:?}");
    assert_eq!(bench.docked(), saved[0].1);
}

#[gpui::test]
fn un_panel_es_la_misma_entidad_al_ir_y_volver(cx: &mut TestAppContext) {
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    let before = [TERMINAL, EDITOR, AGENTS].map(|panel| bench.entity(panel));
    for surface in [
        Surface::EditorFirst,
        Surface::AgentsFirst,
        Surface::TerminalFirst,
    ] {
        bench.show(surface);
        assert_eq!(bench.docked(), three(surface));
        // `entity` mira además que no se haya hecho dos veces.
        let now = [TERMINAL, EDITOR, AGENTS].map(|panel| bench.entity(panel));
        assert_eq!(now, before);
        let front = [TERMINAL, EDITOR, AGENTS];
        let front = front
            .into_iter()
            .find(|panel| panel.kind == surface.front());
        bench.assert_typing_into(front.unwrap());
    }
    assert_eq!(bench.saved(), []);
}

#[gpui::test]
fn cada_superficie_vuelve_como_se_dejo(cx: &mut TestAppContext) {
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    let (from, to) = (bench.title(EDITOR), bench.rest(TERMINAL));
    bench.drag(from, to);
    let first = bench.layout();
    assert_eq!(bench.saved(), [(Surface::TerminalFirst, first.clone())]);

    bench.show(Surface::AgentsFirst);
    let (from, to) = (bench.title(EDITOR), bench.title(TERMINAL));
    bench.drag(from, to);
    let third = bench.layout();
    assert_eq!(bench.saved(), [(Surface::AgentsFirst, third.clone())]);

    bench.show(Surface::TerminalFirst);
    assert_eq!(bench.docked(), first);
    bench.show(Surface::AgentsFirst);
    assert_eq!(bench.docked(), third);
    bench.show(Surface::EditorFirst);
    assert_eq!(bench.docked(), three(Surface::EditorFirst));
    assert_eq!(bench.saved(), []);
}

/// Un panel que está en otra superficie, y no en la que se ve, sigue vivo.
#[gpui::test]
fn un_panel_que_no_se_ve_no_se_suelta(cx: &mut TestAppContext) {
    let layout = spec(row([(1, tabs(0, [10])), (1, tabs(0, [11]))]));
    let mut bench = Bench::with(cx, Surface::TerminalFirst, layout);
    bench.show(Surface::EditorFirst);
    let all = [terminal(10), terminal(11), TERMINAL, EDITOR, AGENTS];
    assert_eq!(bench.alive(), HashSet::from(all));
    bench.show(Surface::TerminalFirst);
    bench.entity(terminal(10));
    bench.assert_typing_into(terminal(10));
}

/// Un terminal se redimensiona cada vez que cambia su panel: al poner una disposición,
/// cada uno se pinta ya con su tamaño.
#[gpui::test]
fn una_disposicion_se_pone_de_una_vez(cx: &mut TestAppContext) {
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    for step in 0..7 {
        let surface = Surface::ALL[step % 3];
        if step == 3 {
            // Con un aviso debajo, el dock no mide lo que la ventana.
            bench.event(failed(Request::SaveLayout(surface)));
            bench.log.painted.borrow_mut().clear();
            continue;
        }
        bench.show(surface);
        let painted = std::mem::take(&mut *bench.log.painted.borrow_mut());
        for panel in [TERMINAL, EDITOR, AGENTS] {
            let mut sizes: Vec<_> = painted
                .iter()
                .filter(|(one, _)| *one == panel)
                .map(|(_, size)| *size)
                .collect();
            sizes.dedup();
            assert_eq!(sizes, [bench.body(panel).size], "{surface:?} {panel:?}");
        }
    }
}

// Cerrar.

#[gpui::test]
fn lo_que_se_cierra_se_suelta(cx: &mut TestAppContext) {
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    bench.show(Surface::EditorFirst);
    bench.show(Surface::TerminalFirst);
    bench.focus(AGENTS);
    let cross = bench.bounds("close", EDITOR).center();
    bench.click(cross);
    assert_eq!(bench.alive(), HashSet::from([TERMINAL, AGENTS]));
    assert_eq!(bench.saved().len(), 3);
    assert_eq!(bench.docked(), bench.layout());
    // El foco no se ha movido, ni se ha arrastrado nada.
    bench.assert_typing_into(AGENTS);

    // En las otras tampoco está.
    bench.show(Surface::EditorFirst);
    assert_eq!(bench.docked().panels().count(), 2);
    assert_eq!(bench.alive(), HashSet::from([TERMINAL, AGENTS]));
}

/// Un panel se puede cerrar a sí mismo mientras se está cambiando, que es lo que hará un
/// terminal cuando acabe su programa.
#[gpui::test]
fn un_panel_se_cierra_desde_dentro(cx: &mut TestAppContext) {
    let layout = spec(row([(1, tabs(0, [10, 11])), (1, tabs(0, [12]))]));
    let mut bench = Bench::with(cx, Surface::TerminalFirst, layout);
    let shell = bench.shell.clone();
    let close = |bench: &mut Bench, panel: PanelSpec| {
        let made = bench.log.made.borrow();
        let fake = made.iter().find(|(one, _)| *one == panel).unwrap();
        let fake = fake.1.upgrade().unwrap();
        drop(made);
        bench.cx.update(|window, cx| {
            fake.update(cx, |fake, cx| {
                shell.update(cx, |shell, cx| shell.close(fake.panel, window, cx));
            });
        });
        drop(fake);
        bench.cx.run_until_parked();
    };
    // El que tiene el foco, uno que no lo tiene y el último.
    for (closed, now) in [(10, 11), (12, 11), (11, 13)] {
        close(&mut bench, terminal(closed));
        assert!(!bench.alive().contains(&terminal(closed)));
        bench.assert_typing_into(terminal(now));
    }
    assert_eq!(bench.docked(), spec(tabs(0, [13])));
}

/// La cruz de una pestaña tapada la cierra sin ponerla delante.
#[gpui::test]
fn cerrar_una_tapada_no_cambia_la_que_se_ve(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, Surface::TerminalFirst, spec(tabs(0, [1, 2, 3])));
    let cross = bench.bounds("close", terminal(2)).center();
    bench.click(cross);
    let left = spec(tabs(0, [1, 3]));
    assert_eq!(bench.docked(), left);
    assert_eq!(bench.saved(), [(Surface::TerminalFirst, left)]);
    bench.assert_typing_into(terminal(1));
}

/// Pulsar la cruz y soltar en otro sitio ni cierra ni arrastra.
#[gpui::test]
fn la_cruz_no_arrastra_la_pestana(cx: &mut TestAppContext) {
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    let (from, to) = (bench.bounds("close", EDITOR).center(), bench.rest(TERMINAL));
    bench.drag(from, to);
    assert_eq!(bench.docked(), three(Surface::TerminalFirst));
    assert_eq!(bench.saved(), []);
    bench.assert_typing_into(TERMINAL);
}

#[gpui::test]
fn al_cerrar_el_que_tiene_el_foco_pasa_al_vecino(cx: &mut TestAppContext) {
    let layout = spec(row([
        (1, tabs(0, [10])),
        (1, tabs(1, [11, 12])),
        (1, tabs(0, [13])),
    ]));
    let mut bench = Bench::with(cx, Surface::TerminalFirst, layout);
    bench.focus(terminal(12));
    for (closed, now) in [(12, 11), (11, 10), (10, 13)] {
        bench.close(terminal(closed));
        bench.assert_typing_into(terminal(now));
    }
}

/// Cerrar lo que se acaba de dividir devuelve el foco y el sitio al terminal de antes, y no
/// a la zona vacía que tiene al lado. Con la del editor, que tiene uno de cada.
#[gpui::test]
fn cerrar_lo_que_se_acaba_de_dividir(cx: &mut TestAppContext) {
    let mut bench = Bench::three(cx, Surface::EditorFirst);
    bench.focus(TERMINAL);
    let before = [TERMINAL, EDITOR, AGENTS].map(|panel| bench.body(panel));
    for place in [Place::Right, Place::Below] {
        bench.update(|shell, window, cx| shell.open_terminal(place, window, cx));
        let new = bench.update(|shell, window, cx| shell.focused(window, cx));
        assert_ne!(new, Some(TERMINAL));
        bench.close(new.unwrap());
        bench.assert_typing_into(TERMINAL);
        let after = [TERMINAL, EDITOR, AGENTS].map(|panel| bench.body(panel));
        for (before, after) in before.iter().zip(&after) {
            let moved = [
                before.left() - after.left(),
                before.right() - after.right(),
                before.top() - after.top(),
                before.bottom() - after.bottom(),
            ];
            let near = |moved: Pixels| moved.abs() <= px(1.);
            assert!(moved.into_iter().all(near), "{before:?} {after:?}");
        }
    }
}

/// Al cerrar el último queda uno nuevo, y con el foco.
#[gpui::test]
fn no_hay_disposicion_sin_paneles(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, Surface::TerminalFirst, spec(tabs(0, [10])));
    let cross = bench.bounds("close", terminal(10)).center();
    bench.click(cross);
    let new = terminal(11);
    assert_eq!(bench.docked(), spec(tabs(0, [11])));
    assert_eq!(bench.saved(), [(Surface::TerminalFirst, bench.layout())]);
    bench.assert_typing_into(new);
    assert_eq!(bench.alive(), HashSet::from([new]));
}

/// Un panel de otra superficie se puede cerrar sin que se note en la que se ve: es lo que
/// pasa cuando acaba el programa de un terminal que no está a la vista.
#[gpui::test]
fn cerrar_uno_que_no_se_ve_no_toca_lo_que_se_ve(cx: &mut TestAppContext) {
    let layout = spec(row([(1, tabs(0, [10])), (1, tabs(0, [11]))]));
    let mut bench = Bench::with(cx, Surface::TerminalFirst, layout);
    bench.show(Surface::EditorFirst);
    bench.focus(AGENTS);
    bench.close(terminal(10));
    bench.assert_typing_into(AGENTS);
    assert_eq!(bench.docked(), three(Surface::EditorFirst));
    let left = spec(tabs(0, [11]));
    assert_eq!(bench.saved(), [(Surface::TerminalFirst, left)]);

    // Ni corta lo que se está arrastrando.
    let (from, to) = (bench.title(AGENTS), bench.rest(TERMINAL));
    bench.press(from);
    bench.travel(from, to);
    bench.close(terminal(11));
    bench.release(to);
    assert!(!tree::same_shape(
        &bench.docked(),
        &three(Surface::EditorFirst)
    ));
    bench.assert_typing_into(AGENTS);
}

#[gpui::test]
fn al_soltar_la_vista_no_queda_nada_vivo(cx: &mut TestAppContext) {
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    bench.show(Surface::EditorFirst);
    let (shell, log) = (bench.shell.downgrade(), Rc::clone(&bench.log));
    let area = bench.update(|shell, _, _| shell.area.downgrade());
    drop(bench);
    cx.update(|cx| {
        let window = cx.windows()[0];
        window
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
    });
    cx.run_until_parked();
    assert!(shell.upgrade().is_none());
    assert!(area.upgrade().is_none());
    assert_eq!(log.made.borrow().len(), 3);
    assert!(
        log.made
            .borrow()
            .iter()
            .all(|(_, fake)| fake.upgrade().is_none())
    );
}

// Arrastrar pestañas, y el foco.

/// Las formas de soltar una pestaña: encima de otra, detrás de la última y en el cuerpo
/// de un panel, en el centro o en un lado. Siempre se lleva el foco la que se suelta.
#[gpui::test]
fn el_foco_va_con_la_pestana_que_se_suelta(cx: &mut TestAppContext) {
    let start = || {
        spec(row([
            (1, LayoutNode::tabs(0, [TERMINAL, AGENTS])),
            (1, LayoutNode::tabs(1, [EDITOR, terminal(10)])),
        ]))
    };
    let mut bench = Bench::with(cx, Surface::TerminalFirst, start());
    // La activa de su grupo y una tapada.
    for dragged in [TERMINAL, AGENTS] {
        for place in 0..7 {
            bench.update(|shell, window, cx| {
                shell.layouts.change(start());
                shell.apply(window, cx);
            });
            bench.focus(TERMINAL);
            bench.log.sent.borrow_mut().clear();
            let shown = terminal(10);
            let body = bench.body(shown);
            let within = |x: f32, y: f32| {
                let offset = point(body.size.width * x, body.size.height * y);
                body.origin + offset
            };
            let to = match place {
                0 => bench.title(EDITOR),
                1 => bench.rest(shown),
                2 => within(0.5, 0.5),
                3 => within(0.05, 0.5),
                4 => within(0.95, 0.5),
                5 => within(0.5, 0.05),
                _ => within(0.5, 0.95),
            };
            let from = bench.title(dragged);
            bench.drag(from, to);

            bench.assert_typing_into(dragged);
            let now = bench.docked();
            assert!(!tree::same_shape(&now, &start()), "{dragged:?} {place}");
            assert_eq!(bench.saved(), [(Surface::TerminalFirst, now)]);
        }
    }
}

#[gpui::test]
fn ordenar_las_pestanas_de_un_grupo(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, Surface::TerminalFirst, spec(tabs(0, [1, 2, 3])));
    // El grupo está solo: con más de una pestaña se deja arrastrar.
    let (from, to) = (bench.title(terminal(1)), bench.rest(terminal(1)));
    bench.drag(from, to);
    assert_eq!(bench.docked(), spec(tabs(2, [2, 3, 1])));
    bench.assert_typing_into(terminal(1));

    let (from, to) = (bench.title(terminal(3)), bench.title(terminal(2)));
    bench.drag(from, to);
    assert_eq!(bench.docked(), spec(tabs(0, [3, 2, 1])));
    bench.assert_typing_into(terminal(3));
    assert_eq!(bench.saved().len(), 2);

    // Soltar una tapada en su propio sitio la pone delante, y con el foco.
    let (from, to) = (bench.title(terminal(1)), bench.rest(terminal(3)));
    bench.drag(from, to);
    assert_eq!(bench.docked(), spec(tabs(2, [3, 2, 1])));
    bench.assert_typing_into(terminal(1));
    assert_eq!(bench.saved().len(), 1);
}

/// Soltar fuera de la ventana, o donde no cambia nada, deja todo como estaba.
#[gpui::test]
fn soltar_en_ningun_sitio_no_pierde_el_foco(cx: &mut TestAppContext) {
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    let outside = [point(px(-50.), px(400.)), point(px(400.), px(5000.))];
    for to in outside {
        let from = bench.title(EDITOR);
        bench.drag(from, to);
        assert_eq!(bench.docked(), three(Surface::TerminalFirst));
        bench.assert_typing_into(EDITOR);
    }
    // En su sitio, encima de sí misma.
    let from = bench.title(TERMINAL);
    bench.drag(from, from + point(px(20.), px(3.)));
    assert_eq!(bench.docked(), three(Surface::TerminalFirst));
    bench.assert_typing_into(TERMINAL);
    assert_eq!(bench.saved(), []);

    // Un arrastre que no acabó no cuenta después: ni al elegir otra pestaña ni al mover
    // un borde.
    let from = bench.title(EDITOR);
    bench.drag(from, outside[0]);
    bench.focus(AGENTS);
    let edge = bench.body(TERMINAL).left();
    bench.drag(point(edge, px(500.)), point(edge + px(90.), px(500.)));
    assert_eq!(bench.saved().len(), 1);
    bench.assert_typing_into(AGENTS);
}

/// Cambiar de superficie, o cerrar un panel, con una pestaña a medio arrastrar.
#[gpui::test]
fn un_cambio_corta_el_arrastre(cx: &mut TestAppContext) {
    // Un panel que está en las dos: sin cortarlo, al soltar se movería en la nueva.
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    let (from, to) = (bench.title(EDITOR), bench.rest(TERMINAL));
    bench.press(from);
    bench.travel(from, to);
    bench.show(Surface::AgentsFirst);
    let to = bench.rest(AGENTS);
    bench.travel(from, to);
    bench.release(to);
    assert_eq!(bench.docked(), three(Surface::AgentsFirst));
    assert_eq!(bench.saved(), []);
    bench.assert_typing_into(AGENTS);
}

/// Uno que solo está en una, o que se cierra mientras se arrastra.
#[gpui::test]
fn lo_que_ya_no_esta_no_se_suelta(cx: &mut TestAppContext) {
    let layout = spec(row([(1, tabs(0, [10, 11])), (1, tabs(0, [12]))]));
    let mut bench = Bench::with(cx, Surface::TerminalFirst, layout);
    let (from, to) = (bench.title(terminal(11)), bench.rest(terminal(12)));
    bench.press(from);
    bench.travel(from, to);
    bench.show(Surface::EditorFirst);
    bench.release(to);
    assert_eq!(bench.docked(), three(Surface::EditorFirst));
    bench.assert_typing_into(EDITOR);

    bench.show(Surface::TerminalFirst);
    let (from, to) = (bench.title(terminal(11)), bench.rest(terminal(12)));
    bench.press(from);
    bench.travel(from, to);
    bench.saved();
    bench.close(terminal(11));
    bench.release(to);
    let left = spec(row([(1, tabs(0, [10])), (1, tabs(0, [12]))]));
    assert_eq!(bench.docked(), left);
    assert_eq!(bench.saved(), [(Surface::TerminalFirst, left)]);
    bench.assert_typing_into(terminal(10));
}

/// El fallo del prototipo S1, con el aspecto que trae GPUI Kit: sus pestañas tienen foco
/// propio, y al llevarse una a otro grupo la ventana se queda sin ninguno. Si deja de
/// pasar al actualizar GPUI Kit, sobra una de las razones para no usar `DockSkin`.
#[gpui::test]
fn las_pestanas_del_kit_pierden_el_foco(cx: &mut TestAppContext) {
    use gpui_component::dock::{BasePanel, DockLayout, DockSkin, PanelEvent, panel_handle};

    struct Plain(FocusHandle);
    impl BasePanel for Plain {
        fn panel_name(&self) -> &'static str {
            "plain"
        }
    }
    impl gpui_component::dock::Panel for Plain {}
    impl gpui::EventEmitter<PanelEvent> for Plain {}
    impl Focusable for Plain {
        fn focus_handle(&self, _: &App) -> FocusHandle {
            self.0.clone()
        }
    }
    impl Render for Plain {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().track_focus(&self.0).size_full()
        }
    }
    struct Kit(Entity<DockArea>);
    impl Render for Kit {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.0.clone())
        }
    }

    cx.update(tg_ui::init);
    let mut skin = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let (area, kept) = DockSkin::dock_area("kit", None, window, cx);
        skin = Some(kept);
        area.update(cx, |area, cx| {
            let group = |count, cx: &mut Context<DockArea>| {
                (0..count).fold(DockLayout::tabs(), |tabs, _| {
                    let panel = cx.new(|cx| Plain(cx.focus_handle()));
                    tabs.panel_view(panel_handle(panel), cx)
                })
            };
            let layout = DockLayout::h_split()
                .child(group(2, cx), None)
                .child(group(1, cx), None);
            area.set_center(layout, window, cx);
        });
        Kit(area)
    });
    let (tab, to) = (point(px(20.), px(15.)), point(px(1200.), px(15.)));
    let focused = |cx: &mut VisualTestContext| cx.update(|window, cx| window.focused(cx).is_some());
    cx.simulate_mouse_move(tab, None, Modifiers::none());
    cx.simulate_mouse_down(tab, MouseButton::Left, Modifiers::none());
    assert!(focused(cx));
    for x in [40., 600., 1200.] {
        cx.simulate_mouse_move(point(px(x), px(15.)), MouseButton::Left, Modifiers::none());
    }
    assert!(focused(cx));
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert!(!focused(cx), "el kit ya no pierde el foco");
}

/// Algo de fuera del dock, como una paleta de comandos, coge el foco y desaparece.
#[gpui::test]
fn el_foco_que_se_pierde_vuelve_a_un_panel(cx: &mut TestAppContext) {
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    bench.focus(AGENTS);
    bench.update(|_, window, cx| window.blur(cx));
    bench.assert_typing_into(AGENTS);

    let host = bench.host.clone();
    let overlay = |bench: &mut Bench, open: bool| {
        bench.cx.update(|window, cx| {
            host.update(cx, |host, cx| {
                host.overlay = open.then(|| cx.focus_handle());
                if let Some(focus) = &host.overlay {
                    focus.focus(window, cx);
                }
                cx.notify();
            });
        });
        bench.cx.run_until_parked();
    };
    overlay(&mut bench, true);
    let focused = bench.update(|shell, window, cx| shell.focused(window, cx));
    assert_eq!(focused, None);
    // Mientras está, lo que pase en el dock no se lo quita.
    let edge = bench.body(TERMINAL).left();
    bench.drag(point(edge, px(500.)), point(edge + px(90.), px(500.)));
    assert_eq!(bench.saved().len(), 1);
    bench.close(AGENTS);
    let focused = bench.update(|shell, window, cx| shell.focused(window, cx));
    assert_eq!(focused, None);
    overlay(&mut bench, false);
    bench.assert_typing_into(TERMINAL);
}

/// Si lo tiene algo de dentro del panel, ahí se queda.
#[gpui::test]
fn el_foco_de_dentro_de_un_panel_no_se_toca(cx: &mut TestAppContext) {
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    let fake = bench.log.made.borrow()[1].1.upgrade().unwrap();
    let (panel, inner) = fake.read_with(bench.cx, |fake, _| (fake.panel, fake.inner.clone()));
    assert_eq!(panel, TERMINAL);
    bench.update(|_, window, cx| inner.focus(window, cx));
    bench.show(Surface::TerminalFirst);
    bench.close(EDITOR);
    let from = bench.title(TERMINAL);
    let to = bench.rest(AGENTS);
    bench.assert_typing_into(TERMINAL);
    assert!(bench.update(|_, window, _| inner.is_focused(window)));
    // Al llevarse su pestaña, sí: el foco va al panel.
    bench.drag(from, to);
    bench.assert_typing_into(TERMINAL);
}

#[gpui::test]
fn elegir_una_pestana_le_da_el_foco_y_se_guarda(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, Surface::TerminalFirst, spec(tabs(0, [1, 2, 3])));
    let at = bench.title(terminal(3));
    bench.click(at);
    bench.assert_typing_into(terminal(3));
    let now = spec(tabs(2, [1, 2, 3]));
    assert_eq!(bench.saved(), [(Surface::TerminalFirst, now)]);
    // La que ya está delante no cambia nada.
    bench.click(at);
    assert_eq!(bench.saved(), []);
}

// Los bordes, y cuándo se guarda.

#[gpui::test]
fn arrastrar_un_borde_guarda_una_vez_al_soltarlo(cx: &mut TestAppContext) {
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    let edge = bench.body(TERMINAL).left();
    let (from, to) = (point(edge, px(500.)), point(edge + px(100.), px(500.)));
    bench.press(from);
    for _ in 0..5 {
        bench.travel(from, to);
        bench.travel(to, from);
    }
    bench.travel(from, to);
    assert_eq!(bench.saved(), []);
    bench.release(to);
    let moved = bench.body(TERMINAL).left() - edge;
    assert!((moved - px(100.)).abs() <= px(1.), "{moved:?}");
    let layout = bench.layout();
    assert_eq!(bench.saved(), [(Surface::TerminalFirst, layout.clone())]);
    bench.assert_typing_into(TERMINAL);

    // Los pesos nuevos dicen lo que se ve: al volver, los bordes están en el mismo sitio.
    let before = [TERMINAL, EDITOR, AGENTS].map(|panel| bench.body(panel));
    bench.show(Surface::EditorFirst);
    bench.show(Surface::TerminalFirst);
    assert_eq!(bench.docked(), layout);
    for (panel, before) in [TERMINAL, EDITOR, AGENTS].into_iter().zip(before) {
        let now = bench.body(panel);
        assert!((now.left() - before.left()).abs() <= px(1.), "{panel:?}");
        assert!((now.right() - before.right()).abs() <= px(1.), "{panel:?}");
    }
    assert_eq!(bench.saved(), []);
}

/// Tras mover un panel, el volcado del dock no siempre dice lo que pinta. Lo que se
/// guarda, sí: al reabrir, los bordes están donde se veían.
#[gpui::test]
fn lo_guardado_tras_mover_es_lo_que_se_ve(cx: &mut TestAppContext) {
    let both = spec(row([(1, tabs(0, [1])), (1, tabs(0, [2]))]));
    let mut bench = Bench::with(cx, Surface::TerminalFirst, both);
    // Debajo del otro, y después a su izquierda.
    for (x, y) in [(0.5, 0.95), (0.05, 0.5)] {
        let body = bench.body(terminal(1));
        let to = body.origin + point(body.size.width * x, body.size.height * y);
        let from = bench.title(terminal(2));
        bench.drag(from, to);
        assert_eq!(bench.docked(), bench.layout());
        let LayoutNode::Split(root) = bench.layout().root().clone() else {
            panic!("no es una división");
        };
        let total = root.total_weight() as f32;
        for child in &root.children {
            let LayoutNode::Tabs(group) = &child.node else {
                panic!("no son pestañas");
            };
            let size = bench.body(group.panels[0]).size;
            let (seen, whole) = match root.axis {
                Axis::Horizontal => (size.width, px(1920.)),
                Axis::Vertical => (size.height + sizes::BAR_HEIGHT, px(1080.)),
            };
            let saved = whole * (f32::from(child.weight) / total);
            assert!((seen - saved).abs() <= px(1.), "{seen:?} {saved:?}");
        }
    }
}

/// En el prototipo S1, el terminal de «Editor primero» era un dock de alto fijo: al
/// encoger la ventana no encogía, y se comía el editor.
#[gpui::test]
fn el_panel_de_abajo_encoge_con_la_ventana(cx: &mut TestAppContext) {
    let mut bench = Bench::three(cx, Surface::EditorFirst);
    let root = |bench: &mut Bench| {
        bench.update(|shell, _, cx| {
            let center = shell.area.read(cx).layout(DockPlacement::Center);
            center.unwrap().root().id()
        })
    };
    let before = root(&mut bench);
    for height in [1080., 700., 400., 1080.] {
        bench.cx.simulate_resize(size(px(1920.), px(height)));
        bench.cx.run_until_parked();
        let (editor, terminal) = (bench.body(EDITOR), bench.body(TERMINAL));
        // El alto de cada panel lleva encima su barra.
        let share = |body: Bounds<Pixels>| (body.size.height + sizes::BAR_HEIGHT) / px(height);
        assert!((share(editor) - 0.68).abs() < 0.01, "{height}: {editor:?}");
        assert!(
            (share(terminal) - 0.32).abs() < 0.01,
            "{height}: {terminal:?}"
        );
        assert!((terminal.bottom() - px(height)).abs() <= px(1.));
    }
    assert_eq!(bench.saved(), []);
    // Si el reparto no se estropea, no se vuelve a poner nada: las barras de pestañas
    // siguen donde estaban.
    assert_eq!(root(&mut bench), before);
}

/// La ventana crece con un panel en 100 px justos, que es lo que deja llevar su borde
/// hasta el tope. Es la marca que usa GPUI Kit para lo que no ha medido.
#[gpui::test]
fn un_panel_al_minimo_crece_en_proporcion(cx: &mut TestAppContext) {
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    for (surface, last, axis) in [
        (Surface::TerminalFirst, EDITOR, Axis::Horizontal),
        (Surface::EditorFirst, TERMINAL, Axis::Vertical),
        (Surface::AgentsFirst, EDITOR, Axis::Vertical),
    ] {
        bench.cx.simulate_resize(size(px(1280.), px(800.)));
        bench.show(surface);
        let body = bench.body(last);
        let (from, to) = match axis {
            Axis::Horizontal => (
                point(body.left(), body.center().y),
                point(px(1279.), body.center().y),
            ),
            Axis::Vertical => (
                point(body.center().x, body.top() - sizes::BAR_HEIGHT),
                point(body.center().x, px(799.)),
            ),
        };
        bench.drag(from, to);
        let extent = |bench: &mut Bench| match axis {
            Axis::Horizontal => bench.body(last).size.width,
            Axis::Vertical => bench.body(last).size.height + sizes::BAR_HEIGHT,
        };
        assert_eq!(extent(&mut bench), px(100.), "{surface:?}");
        let layout = bench.layout();
        assert_eq!(bench.saved(), [(surface, layout.clone())]);

        for (width, height) in [(1920., 1080.), (2560., 1440.), (1280., 800.)] {
            bench.cx.simulate_resize(size(px(width), px(height)));
            bench.cx.run_until_parked();
            let expected = match axis {
                Axis::Horizontal => px(width * 100. / 1280.),
                Axis::Vertical => px(height * 100. / 800.),
            };
            let now = extent(&mut bench);
            assert!(
                (now - expected).abs() <= px(1.),
                "{surface:?} {width}: {now:?}"
            );
            assert_eq!(bench.docked(), layout, "{surface:?} {width}");
            assert_eq!(bench.saved(), []);
        }
    }
}

/// La barra de sesiones no pasa de 480 px aunque por sus pesos le toquen más: ni al ensanchar la
/// ventana, que no cambia lo guardado, ni al soltar su borde más allá. Con los agentes delante no
/// es una barra, y mide lo que se le deje.
#[gpui::test]
fn la_barra_tiene_un_maximo(cx: &mut TestAppContext) {
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    let bar = |bench: &mut Bench| bench.body(AGENTS).size.width.as_f32();
    for surface in [Surface::TerminalFirst, Surface::EditorFirst] {
        bench.show(surface);
        for (window, expected) in [(1920., 345.6), (3840., 480.), (2560., 460.8), (3840., 480.)] {
            bench.cx.simulate_resize(size(px(window), px(1080.)));
            bench.cx.run_until_parked();
            let now = bar(&mut bench);
            assert!((now - expected).abs() <= 1., "{surface:?} {window}: {now}");
            assert_eq!(bench.docked(), three(surface), "{surface:?} {window}");
        }
        assert_eq!(bench.saved(), []);

        for (to, expected) in [(1500., 480.), (300., 300.), (700., 480.)] {
            let edge = point(px(bar(&mut bench)), px(500.));
            bench.drag(edge, point(px(to), px(500.)));
            let now = bar(&mut bench);
            assert!((now - expected).abs() <= 1., "{surface:?} {to}: {now}");
            let layout = bench.layout();
            assert_eq!(bench.docked(), layout);
            assert_eq!(bench.saved(), [(surface, layout)]);
        }
    }

    bench.show(Surface::AgentsFirst);
    assert!((bar(&mut bench) - 2112.).abs() <= 1.);
    let edge = point(px(bar(&mut bench)), px(500.));
    bench.drag(edge, point(px(1500.), px(500.)));
    assert!((bar(&mut bench) - 1500.).abs() <= 1.);
}

/// En una ventana en la que no caben, el dock mide lo que puede y no lo que se le dice. Elegir
/// una pestaña no vuelve a poner la disposición sin parar, ni la cambia.
#[gpui::test]
fn en_una_ventana_diminuta_no_se_repite(cx: &mut TestAppContext) {
    let layout = |active| {
        spec(row([
            (18, LayoutNode::tabs(0, [AGENTS])),
            (52, LayoutNode::tabs(active, [TERMINAL, terminal(10)])),
            (30, LayoutNode::tabs(0, [EDITOR])),
        ]))
    };
    let mut bench = Bench::with(cx, Surface::TerminalFirst, layout(0));
    bench.cx.simulate_resize(size(px(240.), px(160.)));
    bench.frames(30);
    for (action, active) in [("tab.next", 1), ("tab.previous", 0)] {
        bench.cx.simulate_keystrokes(&crate::testing::keys(action));
        bench.cx.run_until_parked();
        assert_eq!(bench.docked(), layout(active));
        assert_eq!(bench.saved(), [(Surface::TerminalFirst, layout(active))]);
        bench.frames(30);
        assert_eq!(bench.frames(30), 0);
    }
}

/// Lo mismo sin que nadie arrastre nada: la ventana pasa por una medida en la que a un
/// panel le tocan 100 px justos.
#[gpui::test]
fn pasar_por_el_minimo_no_cambia_el_reparto(cx: &mut TestAppContext) {
    let tenth = |inner| row([(9, inner), (1, tabs(0, [9]))]);
    let nested = tenth(tabs(0, [1]));
    let nested = column([(1, nested), (1, tabs(0, [2]))]);
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    for layout in [
        spec(tenth(tabs(0, [1]))),
        // El que mide 100 está dentro de otra división que no es la última: se entera de
        // que la ventana ha crecido un fotograma después.
        spec(row([(1, nested), (1, tabs(0, [3]))])),
    ] {
        bench.update(|shell, window, cx| {
            shell.layouts.change(layout.clone());
            shell.apply(window, cx);
        });
        for width in [1920., 1000., 1920., 2000., 3000., 1000., 2000., 1920.] {
            bench.cx.simulate_resize(size(px(width), px(1080.)));
            bench.cx.run_until_parked();
            assert_eq!(bench.docked(), layout, "{width}");
        }
        assert_eq!(bench.saved(), []);
    }
}

/// Lo que no cabe en una disposición no se puede guardar: se deshace en el momento.
#[gpui::test]
fn un_cambio_que_no_cabe_se_deshace(cx: &mut TestAppContext) {
    // Los dos últimos niveles, con sitio para verse, y una pestaña de más que mover.
    let mut axis = Axis::Horizontal;
    let mut node = LayoutNode::split(
        Axis::Vertical,
        [(1, tabs(0, [100, 101])), (1, tabs(0, [102]))],
    );
    for id in 3..=LayoutSpec::MAX_DEPTH as u64 {
        node = LayoutNode::split(axis, [(40, node), (1, tabs(0, [id]))]);
        axis = match axis {
            Axis::Horizontal => Axis::Vertical,
            Axis::Vertical => Axis::Horizontal,
        };
    }
    let layout = spec(node);
    let mut bench = Bench::with(cx, Surface::TerminalFirst, layout.clone());
    bench.focus(terminal(102));
    let entity = bench.entity(terminal(101));

    // Partir uno de los de más abajo en horizontal añade un nivel.
    let (from, body) = (bench.title(terminal(101)), bench.body(terminal(102)));
    let to = point(body.right() - px(20.), body.center().y);
    bench.drag(from, to);
    assert_eq!(bench.docked(), layout);
    assert_eq!(bench.layout(), layout);
    assert_eq!(bench.saved(), []);
    assert_eq!(bench.entity(terminal(101)), entity);
    let notices = bench.notices();
    assert_eq!(notices.len(), 1);
    assert!(notices[0].starts_with("Se ha deshecho el último cambio: "));
    let focused = bench.update(|shell, window, cx| shell.focused(window, cx));
    bench.assert_typing_into(focused.unwrap());

    // Uno que sí cabe se queda, y quita el aviso.
    let from = bench.title(terminal(101));
    bench.drag(from, body.center());
    assert_ne!(bench.docked(), layout);
    assert_eq!(bench.saved().len(), 1);
    assert!(bench.notices().is_empty());
    bench.assert_typing_into(terminal(101));
}

/// Volver a la de fábrica quita la zona del editor, si ya no la lleva, y si tenía el foco pasa al
/// terminal.
#[gpui::test]
fn la_de_fabrica_quita_la_zona_que_tiene_el_foco(cx: &mut TestAppContext) {
    let surface = Surface::TerminalFirst;
    let mut bench = Bench::three(cx, surface);
    bench.focus(EDITOR);
    bench.assert_typing_into(EDITOR);
    bench.update(|shell, window, cx| shell.reset_layout(window, cx));
    let factory = preset(surface);
    let is_kept = factory.panels().any(|one| *one == EDITOR);
    assert_eq!(bench.docked(), factory);
    bench.assert_typing_into(if is_kept { EDITOR } else { TERMINAL });
}

// Los avisos.

#[gpui::test]
fn si_no_se_puede_leer_se_dice_y_se_usa_la_de_fabrica(cx: &mut TestAppContext) {
    let mut bench = Bench::loading(cx, Surface::EditorFirst);
    for surface in Surface::ALL {
        bench.event(failed(Request::LoadLayout(surface)));
    }
    assert_eq!(bench.docked(), preset(Surface::EditorFirst));
    bench.assert_typing_into(EDITOR);
    let notices = bench.notices();
    assert_eq!(notices.len(), 3);
    assert_eq!(
        notices[0],
        "No se pudo leer la disposición «terminal delante»: no queda sitio. Se usa la de fábrica"
    );
    // Lo que no se ha tocado no se guarda encima de lo que no se pudo leer.
    bench.log.sent.borrow_mut().clear();
    bench.show(Surface::AgentsFirst);
    assert_eq!(bench.saved(), []);

    // Cada aviso ocupa su tira debajo del dock, y se puede quitar.
    let bottom = bench.body(AGENTS).bottom();
    let first = bench.find("notice-0".to_owned()).unwrap();
    assert!(first.top() >= bottom, "{first:?} {bottom:?}");
    let cross = bench.find("dismiss-0".to_owned()).unwrap().center();
    bench.click(cross);
    assert_eq!(bench.notices(), notices[1..]);
    bench.assert_typing_into(AGENTS);
}

#[gpui::test]
fn si_no_se_puede_guardar_se_dice_y_se_vuelve_a_intentar(cx: &mut TestAppContext) {
    let surface = Surface::TerminalFirst;
    let mut bench = Bench::three(cx, surface);
    let (from, to) = (bench.title(EDITOR), bench.rest(TERMINAL));
    bench.drag(from, to);
    let layout = bench.layout();
    assert_eq!(bench.saved(), [(surface, layout.clone())]);
    bench.event(failed(Request::SaveLayout(surface)));
    assert_eq!(
        bench.notices(),
        ["No se pudo guardar la disposición «terminal delante»: no queda sitio"]
    );
    // Dos veces lo mismo es un aviso.
    bench.event(failed(Request::SaveLayout(surface)));
    assert_eq!(bench.notices().len(), 1);
    // Se sigue viendo, y al cambiar de superficie se vuelve a mandar.
    assert_eq!(bench.docked(), layout);
    bench.show(Surface::EditorFirst);
    assert_eq!(bench.saved(), [(surface, layout)]);
    bench.event(Event::LayoutSaved { surface });
    assert!(bench.notices().is_empty());
    bench.show(surface);
    bench.show(Surface::EditorFirst);
    assert_eq!(bench.saved(), []);

    // Lo que se contestó ya no cuenta: el fallo siguiente es de la última.
    bench.show(surface);
    bench.close(AGENTS);
    let layout = bench.layout();
    assert_eq!(bench.saved().len(), 3);
    bench.event(failed(Request::SaveLayout(surface)));
    bench.show(Surface::EditorFirst);
    assert_eq!(bench.saved(), [(surface, layout)]);
}

/// Una respuesta que llega tarde, o que ha pedido otro, no pisa lo que hay.
#[gpui::test]
fn una_lectura_que_llega_tarde_no_cambia_nada(cx: &mut TestAppContext) {
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    for surface in Surface::ALL {
        let layout = Some(spec(tabs(0, [50])));
        bench.event(Event::LayoutLoaded { surface, layout });
        bench.event(failed(Request::LoadLayout(surface)));
    }
    assert_eq!(bench.docked(), three(Surface::TerminalFirst));
    assert!(bench.notices().is_empty());
}

#[gpui::test]
fn si_se_pierde_una_lectura_se_vuelve_a_pedir(cx: &mut TestAppContext) {
    let mut bench = Bench::loading(cx, Surface::TerminalFirst);
    let answer = |surface| Event::LayoutLoaded {
        surface,
        layout: None,
    };
    bench.event(answer(Surface::TerminalFirst));
    bench.log.sent.borrow_mut().clear();
    bench.event(Event::Lost(7));
    let missing = [Surface::EditorFirst, Surface::AgentsFirst];
    let asked = missing.map(|surface| Command::LoadLayout { surface });
    assert_eq!(*bench.log.sent.borrow(), asked);
    for surface in missing {
        bench.event(answer(surface));
    }
    bench.assert_typing_into(TERMINAL);
}

// Los ajustes.

/// Unos ajustes sacados de un archivo de verdad, con sus errores.
fn read_settings(text: &str) -> LoadedSettings {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let name = format!("tg-shell-{}-{number}.toml", std::process::id());
    let file = std::env::temp_dir().join(name);
    std::fs::write(&file, text).unwrap();
    let loaded = tg_settings::SettingsFile::open(&file).loaded().clone();
    std::fs::remove_file(file).unwrap();
    loaded
}

/// Lo que está mal en los ajustes se dice en un solo aviso, que se va al arreglarlo.
#[gpui::test]
fn los_errores_de_los_ajustes(cx: &mut TestAppContext) {
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    let settings = |bench: &mut Bench, text: &str| {
        bench.event(Event::Settings(Arc::new(read_settings(text))));
        bench.notices()
    };
    let unknown = "[keybindings]\n\"alt+n\" = \"no.existe\"\n";
    let text = "El atajo «alt+n» pide «no.existe», que no existe";
    let one = format!("Hay un error en los ajustes. {text}");
    assert_eq!(settings(&mut bench, unknown).concat(), one);
    // Otra vez lo mismo no vuelve a entrar.
    let arrivals = bench.update(|shell, _, _| shell.arrivals);
    assert_eq!(settings(&mut bench, unknown).concat(), one);
    assert_eq!(bench.update(|shell, _, _| shell.arrivals), arrivals);

    let both = format!("{unknown}[font]\nsize = 1\n");
    let notices = settings(&mut bench, &both);
    assert_eq!(notices.len(), 1);
    let start = "Hay 2 errores en los ajustes. El primero: ";
    assert!(notices[0].starts_with(start), "{notices:?}");
    assert!(!notices[0].contains("no.existe"), "{notices:?}");
    assert_eq!(settings(&mut bench, ""), [""; 0]);
}

/// La apariencia se aplica, y qué shells hay se pregunta una vez, y solo si hace falta.
#[gpui::test]
fn lo_que_se_hace_con_los_ajustes(cx: &mut TestAppContext) {
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    let detects = |bench: &mut Bench, text: &str| {
        bench.event(Event::Settings(Arc::new(read_settings(text))));
        let mut sent = std::mem::take(&mut *bench.log.sent.borrow_mut());
        // Con otra letra cambia lo que miden las sesiones: tiene su test.
        sent.retain(|command| !matches!(command, Command::Session(_)));
        assert!(sent.iter().all(|command| *command == Command::DetectShells));
        sent.len()
    };
    let shell = if cfg!(windows) {
        "[shell]\nprogram = 'C:\\nu.exe'\n"
    } else {
        "[shell]\nprogram = '/bin/nu'\n"
    };
    assert_eq!(detects(&mut bench, shell), 0);
    assert_eq!(detects(&mut bench, ""), 1);
    assert_eq!(detects(&mut bench, "[font]\nsize = 20\n"), 0);

    for (name, scheme) in [("light", ColorScheme::Light), ("dark", ColorScheme::Dark)] {
        let text = format!("[appearance]\ntheme = \"{name}\"\n");
        detects(&mut bench, &text);
        assert_eq!(bench.cx.update(|_, cx| Theme::of(cx).scheme), scheme);
    }
}

/// Que no se haya podido apuntar qué superficie se ve deja de importar al ir a otra.
#[gpui::test]
fn si_no_se_apunta_la_superficie_se_dice(cx: &mut TestAppContext) {
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    bench.show(Surface::EditorFirst);
    bench.event(failed(Request::SaveSurface));
    let text = "No se pudo recordar la disposición que se ve: no queda sitio";
    assert_eq!(bench.notices(), [text]);
    // Las pide quien abre la ventana, y ya lo dice él.
    bench.event(failed(Request::LoadSurface));
    bench.event(failed(Request::LoadMainSurface));
    assert_eq!(bench.notices(), [text]);
    bench.show(Surface::AgentsFirst);
    assert_eq!(bench.notices(), [""; 0]);
}

// Lo que se pinta.

/// Con la app quieta no se pinta nada; el subrayado se desliza y para.
#[gpui::test]
fn en_reposo_no_se_pinta_nada(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, Surface::TerminalFirst, spec(tabs(0, [1, 2, 3])));
    let quiet = |bench: &mut Bench| {
        bench.log.titles.set(0);
        bench.log.painted.borrow_mut().clear();
        assert_eq!(bench.frames(100), 0);
        assert_eq!(bench.log.titles.get(), 0);
        assert!(bench.log.painted.borrow().is_empty());
    };
    let underlined = |bench: &mut Bench, id: u64| bench.find(format!("underline-{id}"));
    // El ratón empieza encima de la primera pestaña, que se enciende.
    bench.frames(10);
    quiet(&mut bench);
    assert!(underlined(&mut bench, 1).is_some());

    let at = bench.title(terminal(3));
    bench.click(at);
    // A medio camino no está debajo de ninguna.
    assert!(underlined(&mut bench, 1).is_none() && underlined(&mut bench, 3).is_none());
    bench.log.painted.borrow_mut().clear();
    // Doce fotogramas de 16 ms son 192 ms, y la deslizada dura 180. Mientras, el panel
    // no se vuelve a pintar.
    assert_eq!(bench.frames(30), 12);
    assert!(bench.log.painted.borrow().is_empty());
    quiet(&mut bench);
    let (line, tab) = (
        underlined(&mut bench, 3).unwrap(),
        bench.bounds("tab", terminal(3)),
    );
    assert_eq!((line.left(), line.right()), (tab.left(), tab.right()));
    assert_eq!(line.size.height, sizes::INDICATOR);
}

/// El subrayado va de una pestaña a otra con la curva de lo que cambia de sitio, y no
/// siempre a la misma velocidad.
#[gpui::test]
fn el_subrayado_se_desliza_con_su_curva(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, Surface::TerminalFirst, spec(tabs(0, [1, 2, 3])));
    let (from, to) = (
        bench.bounds("tab", terminal(1)),
        bench.bounds("tab", terminal(3)),
    );
    let at = bench.title(terminal(3));
    bench.click(at);
    let curve = motion::EASING_MOVE.curve();
    let mut farthest = px(0.);
    for frame in 0..12 {
        let time = 16. * frame as f32 / motion::DURATION_NORMAL.as_millis() as f32;
        let along = |progress: f32| from.left() + (to.left() - from.left()) * progress;
        let line = bench.find("underline-slide".to_owned()).unwrap();
        let expected = along(curve(time));
        assert!(
            (line.left() - expected).abs() <= px(1.),
            "{frame}: {line:?}"
        );
        farthest = farthest.max((expected - along(time)).abs());
        bench.frames(1);
    }
    assert!(farthest > px(20.), "no se distingue de una recta");
}

/// Mientras se arrastra una pestaña se ve dónde caerá, y al soltarla ya no.
#[gpui::test]
fn se_ve_donde_caera_la_pestana(cx: &mut TestAppContext) {
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    let mark = |bench: &mut Bench| bench.find("drop-mark".to_owned());
    let (from, body) = (bench.title(EDITOR), bench.body(TERMINAL));
    bench.press(from);
    assert_eq!(mark(&mut bench), None);
    bench.travel(from, body.center());
    let whole = mark(&mut bench).unwrap();
    assert!(
        (whole.size.width - body.size.width).abs() <= px(1.),
        "{whole:?}"
    );
    assert!(
        (whole.size.height - body.size.height).abs() <= px(1.),
        "{whole:?}"
    );
    let color = bench.cx.read(|cx| cx.theme().tokens.drop_target);
    assert!(
        bench
            .painted(whole)
            .iter()
            .any(|quad| quad.background == color.into())
    );

    // Junto a un lado, solo esa mitad.
    let side = point(body.right() - px(20.), body.center().y);
    bench.travel(body.center(), side);
    let half = mark(&mut bench).unwrap();
    assert!(
        (half.size.width - body.size.width / 2.).abs() <= px(1.),
        "{half:?}"
    );
    assert!((half.right() - body.right()).abs() <= px(1.), "{half:?}");
    bench.release(side);
    assert_eq!(mark(&mut bench), None);
}

/// Los fondos y las líneas, en el modo claro y en el oscuro. El color del texto y el de
/// los iconos no los deja mirar GPUI en lo que pinta un test.
#[gpui::test]
fn los_colores_son_los_del_tema(cx: &mut TestAppContext) {
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    bench.event(failed(Request::SaveLayout(Surface::TerminalFirst)));
    bench.frames(30);
    for choice in [tg_settings::Theme::Light, tg_settings::Theme::Dark] {
        let settings = tg_settings::AppearanceSettings {
            theme: choice,
            ..Default::default()
        };
        bench.cx.update(|_, cx| tg_ui::set_appearance(settings, cx));
        bench.cx.run_until_parked();
        let theme = bench.cx.read(Theme::of);
        let (tab, body) = (bench.bounds("tab", TERMINAL), bench.body(TERMINAL));
        let bar = Bounds::new(
            point(body.left(), px(0.)),
            size(body.size.width, sizes::BAR_HEIGHT),
        );
        let notice = bench.find("notice-0".to_owned()).unwrap();
        let line = bench.bounds("underline", TERMINAL);
        // El ratón, encima de la pestaña.
        let at = bench.title(TERMINAL);
        bench.cx.simulate_mouse_move(at, None, Modifiers::none());
        bench.frames(10);
        for (what, bounds, color) in [
            ("la barra", bar, theme.surface.panel),
            ("el aviso", notice, theme.surface.panel),
            ("el subrayado", line, theme.accent.line),
            ("la pestaña bajo el ratón", tab, theme.surface.hover),
        ] {
            let painted = bench.painted(bounds);
            assert!(
                painted.iter().any(|quad| quad.background == color.into()),
                "{what}: {painted:?}"
            );
        }
        for (what, bounds) in [("la barra", bar), ("el aviso", notice)] {
            let painted = bench.painted(bounds);
            let color = theme.border.separator.into();
            assert!(
                painted.iter().any(|quad| quad.border_color == color),
                "{what}: {painted:?}"
            );
        }
    }
}

/// Un aviso entra deslizándose, y los paneles se pintan una vez, con el sitio que les
/// queda: en ellos hay terminales.
#[gpui::test]
fn un_aviso_entra_y_se_queda_quieto(cx: &mut TestAppContext) {
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    bench.frames(1);
    bench.log.painted.borrow_mut().clear();
    bench.event(failed(Request::SaveLayout(Surface::TerminalFirst)));
    let top = |bench: &mut Bench, index: usize| {
        let strip = bench.find(format!("notice-{index}")).unwrap();
        assert_eq!(strip.size.height, sizes::STATUS_BAR_HEIGHT);
        strip.top()
    };
    let opaque = |bench: &mut Bench| {
        let strip = bench.find("notice-0".to_owned()).unwrap();
        let color = bench.cx.read(|cx| Theme::of(cx).surface.panel.into());
        let mut quads = bench.painted(strip).into_iter();
        quads.any(|quad| quad.background == color)
    };
    let rest = px(1080.) - sizes::STATUS_BAR_HEIGHT;
    assert_eq!(top(&mut bench, 0), rest + motion::DISTANCE_MEDIUM);
    assert!(!opaque(&mut bench));
    // Doce fotogramas de 16 ms son 192 ms, y dura 180.
    let curve = motion::EASING_ENTER.curve();
    let mut asked = 0;
    for frame in 1..=30 {
        asked += bench.frames(1);
        let time = 16. * frame as f32 / motion::DURATION_NORMAL.as_millis() as f32;
        let expected = rest + motion::DISTANCE_MEDIUM * (1. - curve(time.min(1.)));
        let now = top(&mut bench, 0);
        assert!((now - expected).abs() <= px(0.5), "{frame}: {now:?}");
    }
    assert_eq!(asked, 12);
    assert!(opaque(&mut bench));
    for panel in [TERMINAL, EDITOR, AGENTS] {
        let painted = bench.log.painted.borrow();
        let mut sizes: Vec<_> = painted.iter().filter(|(one, _)| *one == panel).collect();
        sizes.dedup();
        assert_eq!(sizes.len(), 1, "{sizes:?}");
    }

    // Llega otro: el que ya estaba sube, sin volver a entrar.
    bench.event(failed(Request::SaveLayout(Surface::EditorFirst)));
    assert_eq!(top(&mut bench, 0), rest - sizes::STATUS_BAR_HEIGHT);
    assert_eq!(top(&mut bench, 1), rest + motion::DISTANCE_MEDIUM);
}

/// Un aviso que se quita se va en 120 ms por encima de los paneles, que crecen de una vez.
/// Los que quedan bajan en el acto, y lo que se pulsa es lo de debajo.
#[gpui::test]
fn un_aviso_se_va_con_su_curva(cx: &mut TestAppContext) {
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    let whole = bench.body(TERMINAL).size;
    bench.event(failed(Request::SaveLayout(Surface::TerminalFirst)));
    bench.event(failed(Request::SaveLayout(Surface::EditorFirst)));
    bench.frames(30);
    bench.log.painted.borrow_mut().clear();
    let leaving = |bench: &mut Bench| bench.find("leaving-notice".to_owned());
    let (first, second) = (
        bench.find("notice-0".to_owned()).unwrap(),
        bench.find("notice-1".to_owned()).unwrap(),
    );
    let cross = bench.find("dismiss-0".to_owned()).unwrap().center();
    bench.click(cross);
    assert_eq!(bench.notices().len(), 1);
    assert_eq!(bench.find("notice-0".to_owned()), Some(second));
    let curve = motion::EASING_EXIT.curve();
    for frame in 0..8 {
        let strip = leaving(&mut bench).expect("se ha ido antes");
        assert_eq!(strip.size, first.size);
        let expected = motion::DISTANCE_MEDIUM * curve(16. * frame as f32 / 120.);
        let moved = strip.top() - first.top();
        assert!((moved - expected).abs() <= px(0.5), "{frame}: {moved:?}");
        bench.frames(1);
    }
    assert_eq!(leaving(&mut bench), None);
    let mut sizes = std::mem::take(&mut *bench.log.painted.borrow_mut());
    sizes.retain(|(panel, _)| *panel == TERMINAL);
    sizes.dedup();
    // Con dos avisos y, desde que se quita uno, con uno: un solo cambio.
    let with = |notices: f32| {
        let height = whole.height - sizes::STATUS_BAR_HEIGHT * notices;
        (TERMINAL, size(whole.width, height))
    };
    assert_eq!(sizes, [with(2.), with(1.)]);

    // El último se va por encima del panel que hay ya en su sitio, que recibe el ratón.
    bench.focus(EDITOR);
    let cross = bench.find("dismiss-0".to_owned()).unwrap().center();
    bench.click(cross);
    assert_eq!(bench.body(TERMINAL).size, whole);
    assert!(leaving(&mut bench).is_some());
    let at = point(bench.body(TERMINAL).center().x, second.center().y);
    bench.click(at);
    assert!(leaving(&mut bench).is_some());
    bench.assert_typing_into(TERMINAL);
}

/// Uno que cambia de texto no se va: el nuevo está ya en su sitio. Y con el movimiento
/// reducido, tampoco.
#[gpui::test]
fn un_aviso_que_cambia_no_se_va(cx: &mut TestAppContext) {
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    let detail = |text: &str| {
        Event::Error(Error {
            request: Request::SaveLayout(Surface::TerminalFirst),
            detail: text.to_owned(),
            gone: false,
        })
    };
    bench.event(detail("uno"));
    bench.frames(30);
    bench.event(detail("otro"));
    assert_eq!(bench.notices().len(), 1);
    assert_eq!(bench.find("leaving-notice".to_owned()), None);
    bench.cx.update(|_, cx| cx.set_reduce_motion(true));
    let cross = bench.find("dismiss-0".to_owned()).unwrap().center();
    bench.click(cross);
    assert_eq!(bench.notices(), [""; 0]);
    assert_eq!(bench.find("leaving-notice".to_owned()), None);
}

/// Pinta `Shell` como si el tiempo pasara a mitad: entre mirar qué se ha ido ya y pintar lo que
/// queda. En los demás tests, mientras se pinta el reloj está quieto.
struct Late {
    shell: Entity<Shell>,
    /// Cuántas cosas se guardan todavía, y cuántas se pintan.
    seen: Rc<Cell<(usize, usize)>>,
}

impl Render for Late {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let clock = cx.background_executor().clone();
        let seen = self.shell.update(cx, |shell, cx| {
            shell.forget_moved(window, cx);
            clock.advance_clock(motion::DURATION_SLOW);
            let painted = shell.leaving_others(cx).len();
            (shell.leaving.len(), painted)
        });
        self.seen.set(seen);
        div()
    }
}

/// Lo que se va y se guarda todavía se pinta siempre, aunque se le acabe el tiempo a mitad. Si
/// no, nadie pediría el fotograma en el que se suelta, y se quedaría guardado.
#[gpui::test]
fn lo_que_acaba_a_mitad_de_pintarse_no_se_queda(cx: &mut TestAppContext) {
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    bench.event(failed(Request::SaveLayout(Surface::TerminalFirst)));
    bench.update(|shell, _, cx| shell.dismiss(About::Stored(Surface::TerminalFirst), cx));
    let seen = Rc::new(Cell::default());
    let late = Late {
        shell: bench.shell.clone(),
        seen: Rc::clone(&seen),
    };
    let late = bench.cx.update(|_, cx| cx.new(|_| late));
    let space = size(px(100.), px(100.));
    (bench.cx).draw(point(px(0.), px(0.)), space, |_, _| div().child(late));
    assert_eq!(seen.get(), (1, 1));
}

/// Al pasar el ratón, una pestaña se enciende en 120 ms, y se apaga desde donde esté. Los
/// paneles no se vuelven a pintar.
#[gpui::test]
fn una_pestana_se_enciende_poco_a_poco(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, Surface::TerminalFirst, spec(tabs(0, [1, 2, 3])));
    let hover = bench
        .cx
        .read(|cx| gpui::Hsla::from(Theme::of(cx).surface.hover));
    let lit = |bench: &mut Bench| {
        let tab = bench.bounds("tab", terminal(2));
        let quads = bench.painted(tab).into_iter();
        let seen = quads.filter_map(|quad| quad.background.as_solid());
        let seen = seen.filter(|color| (color.h, color.s, color.l) == (hover.h, hover.s, hover.l));
        seen.map(|color| color.a).fold(0., f32::max)
    };
    let (over, away) = (bench.title(terminal(2)), bench.body(terminal(1)).center());
    bench.cx.simulate_mouse_move(away, None, Modifiers::none());
    bench.frames(10);
    bench.log.painted.borrow_mut().clear();
    assert_eq!(lit(&mut bench), 0.);
    bench.cx.simulate_mouse_move(over, None, Modifiers::none());
    let curve = motion::EASING_MOVE.curve();
    for frame in 0..=8 {
        let expected = curve((16. * frame as f32 / 120.).min(1.));
        let now = lit(&mut bench);
        assert!((now - expected).abs() < 0.01, "{frame}: {now} {expected}");
        bench.frames(1);
    }
    assert_eq!(bench.frames(5), 0);

    // A medio apagar, vuelve a encenderse sin saltos.
    bench.cx.simulate_mouse_move(away, None, Modifiers::none());
    bench.frames(2);
    let half = lit(&mut bench);
    assert!(half > 0.05 && half < 0.95, "{half}");
    bench.cx.simulate_mouse_move(over, None, Modifiers::none());
    assert!((lit(&mut bench) - half).abs() < 0.01);
    bench.frames(10);
    assert_eq!(lit(&mut bench), 1.);
    assert!(bench.log.painted.borrow().is_empty());
}

/// Las cruces, también en 120 ms: la de una pestaña y la de un aviso. El color de un icono no
/// lo deja mirar GPUI, y se cuentan los fotogramas.
#[gpui::test]
fn las_cruces_se_encienden_poco_a_poco(cx: &mut TestAppContext) {
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    bench.event(failed(Request::SaveLayout(Surface::TerminalFirst)));
    bench.frames(30);
    // A su cruz se va desde la propia pestaña, que ya está encendida, y a la del aviso, desde
    // un panel: así solo cambia la cruz.
    let (tab, body) = (bench.title(TERMINAL), bench.body(TERMINAL).center());
    let of_tab = bench.bounds("close", TERMINAL).center();
    let of_notice = bench.find("dismiss-0".to_owned()).unwrap().center();
    for (from, cross) in [(tab, of_tab), (body, of_notice)] {
        bench.cx.simulate_mouse_move(from, None, Modifiers::none());
        bench.frames(30);
        bench.cx.simulate_mouse_move(cross, None, Modifiers::none());
        assert_eq!(bench.frames(20), 8, "{cross:?}");
    }
}

/// Abrir la paleta suelta la pestaña que se estuviera arrastrando: debajo de ella no hay dónde
/// dejarla.
#[gpui::test]
fn la_paleta_corta_el_arrastre(cx: &mut TestAppContext) {
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    let (from, to) = (bench.title(EDITOR), bench.rest(TERMINAL));
    bench.press(from);
    bench.travel(from, to);
    assert!(bench.cx.update(|_, cx| cx.has_active_drag()));
    bench.update(Shell::toggle_palette);
    assert!(!bench.cx.update(|_, cx| cx.has_active_drag()));
    bench.release(to);
    assert_eq!(bench.docked(), three(Surface::TerminalFirst));
}

/// La paleta devuelve el foco a lo que lo tenía, aunque sea algo de dentro de un panel, como
/// un campo de búsqueda.
#[gpui::test]
fn la_paleta_devuelve_el_foco_a_lo_de_dentro(cx: &mut TestAppContext) {
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    let inner = {
        let made = bench.log.made.borrow();
        let fake = made.iter().find(|(panel, _)| *panel == EDITOR).unwrap();
        let fake = fake.1.upgrade().unwrap();
        bench.cx.read(|cx| fake.read(cx).inner.clone())
    };
    bench.update(|_, window, cx| inner.focus(window, cx));
    let open = crate::testing::keys(crate::actions::PALETTE);
    bench.cx.simulate_keystrokes(&open);
    bench.cx.run_until_parked();
    let is_focused = |bench: &mut Bench| bench.update(|_, window, _| inner.is_focused(window));
    assert!(!is_focused(&mut bench));
    let focused = bench.update(|shell, window, cx| shell.focused(window, cx));
    assert_eq!(focused, Some(EDITOR));
    bench.cx.simulate_keystrokes("escape");
    bench.cx.run_until_parked();
    assert!(is_focused(&mut bench));
}

/// Un panel que se abre se pinta siempre con el mismo tamaño, y los demás, una vez.
#[gpui::test]
fn abrir_y_cerrar_cambian_de_tamano_una_vez(cx: &mut TestAppContext) {
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    bench.frames(5);
    let sizes = |bench: &mut Bench, change: &dyn Fn(&mut Bench)| {
        bench.log.painted.borrow_mut().clear();
        change(bench);
        bench.frames(30);
        let mut painted = std::mem::take(&mut *bench.log.painted.borrow_mut());
        painted.sort_by_key(|(panel, _)| panel.id);
        painted.dedup();
        painted
    };
    let opened = sizes(&mut bench, &|bench| {
        bench.update(|shell, window, cx| shell.open_terminal(Place::Below, window, cx));
    });
    let new = bench.update(|shell, window, cx| shell.focused(window, cx));
    let new = new.unwrap();
    for panel in [TERMINAL, new] {
        let mine = opened.iter().filter(|(one, _)| *one == panel);
        let mine: Vec<_> = mine.map(|(_, size)| *size).collect();
        assert_eq!(mine, [bench.body(panel).size], "{panel:?}");
    }
    // Ya ha entrado, y se olvida.
    assert!(bench.update(|shell, _, _| shell.entering.borrow().is_empty()));
    let closed = sizes(&mut bench, &|bench| bench.close(new));
    let mine = closed.iter().filter(|(one, _)| *one == TERMINAL);
    assert_eq!(mine.count(), 1, "{closed:?}");
}

#[gpui::test]
fn las_medidas_son_las_del_tema(cx: &mut TestAppContext) {
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    let (tab, body) = (bench.bounds("tab", TERMINAL), bench.body(TERMINAL));
    assert_eq!(body.top(), sizes::BAR_HEIGHT);
    assert_eq!(tab.size.height, sizes::BAR_HEIGHT - sizes::SEPARATOR);
    let cross = bench.bounds("close", TERMINAL);
    assert_eq!(cross.size, size(sizes::HIT_AREA, sizes::HIT_AREA));
    assert!(tab.right() >= cross.right());
    // Los paneles se tocan, con la línea entre medias, y llenan la ventana.
    let agents = bench.body(AGENTS);
    let gap = body.left() - agents.right();
    assert!(gap >= px(0.) && gap <= sizes::SEPARATOR, "{gap:?}");
    assert!((bench.body(EDITOR).right() - px(1920.)).abs() <= px(1.));
}

/// Con más pestañas de las que caben, la activa se ve; y una con un título más ancho que
/// la barra no pierde su cruz.
#[gpui::test]
fn las_pestanas_que_no_caben(cx: &mut TestAppContext) {
    let all: [u64; 40] = std::array::from_fn(|index| index as u64 + 1);
    // El grupo no empieza en el borde de la ventana.
    let both = spec(row([(1, tabs(0, [99])), (3, tabs(39, all))]));
    let mut bench = Bench::with(cx, Surface::TerminalFirst, both);
    let bar = bench.body(terminal(40));
    let inside = |tab: Bounds<Pixels>| {
        tab.left() >= bar.left() - px(1.) && tab.right() <= bar.right() + px(1.)
    };
    let last = bench.bounds("tab", terminal(40));
    assert!(inside(last), "{last:?}");
    let hidden = bench.bounds("tab", terminal(1));
    assert!(!inside(hidden), "{hidden:?}");

    // Con la barra desplazada, el subrayado sale de una y llega a la otra.
    let at = bench.title(terminal(39));
    bench.click(at);
    let near = |bench: &mut Bench, id: u64| {
        let line = bench.find("underline-slide".to_owned()).unwrap();
        let tab = bench.bounds("tab", terminal(id));
        (line.left() - tab.left()).abs() < px(3.) && (line.right() - tab.right()).abs() < px(3.)
    };
    assert!(near(&mut bench, 40));
    // Once fotogramas de 16 ms son 176 ms de los 180.
    bench.frames(11);
    assert!(near(&mut bench, 39));

    let one = spec(row([(1, tabs(0, [1])), (3, tabs(0, [2]))]));
    bench.log.long.set(true);
    bench.update(|shell, window, cx| {
        shell.layouts.change(one);
        shell.apply(window, cx);
    });
    let (tab, cross) = (
        bench.bounds("tab", terminal(1)),
        bench.bounds("close", terminal(1)),
    );
    let body = bench.body(terminal(1));
    assert!(tab.right() <= body.right() && tab.right() >= cross.right());
    assert_eq!(cross.size, size(sizes::HIT_AREA, sizes::HIT_AREA));
}

/// Sin nadie que los haga, los paneles son zonas vacías, y también cogen el foco.
#[gpui::test]
fn las_zonas_vacias_tambien_son_paneles(cx: &mut TestAppContext) {
    cx.update(tg_ui::init);
    cx.update(|cx| cx.bind_keys([KeyBinding::new("alt-1", Shortcut, None)]));
    let log = Rc::new(Log::default());
    let (host, cx) = cx.add_window_view(|window, cx| Host {
        shell: cx
            .new(|cx| Shell::with_sender(|_| {}, Surface::EditorFirst, Panels::new(), window, cx)),
        root: cx.focus_handle(),
        overlay: None,
        log: Rc::clone(&log),
    });
    let shell = host.read_with(cx, |host, _| host.shell.clone());
    let mut bench = Bench {
        host,
        shell,
        log,
        cx,
    };
    for surface in Surface::ALL {
        let layout = Some(three(surface));
        bench.event(Event::LayoutLoaded { surface, layout });
    }
    for surface in Surface::ALL {
        bench.show(surface);
        bench.cx.simulate_keystrokes("alt-1");
    }
    assert_eq!(bench.log.shortcuts.get(), 3);
    for panel in [TERMINAL, EDITOR, AGENTS] {
        let (from, to) = (bench.title(panel), point(px(960.), px(700.)));
        bench.drag(from, to);
        bench.cx.simulate_keystrokes("alt-1");
    }
    assert_eq!(bench.log.shortcuts.get(), 6);
}

// Todo junto.

/// Órdenes al azar con el ratón y sin él. Después de cada una, el dock y lo que se cree
/// que hay dicen lo mismo, lo mandado guardar es lo último, no falta ni sobra ningún
/// panel y el teclado llega a uno que se ve.
#[gpui::test]
fn al_azar_no_se_pierde_ningun_panel_ni_el_foco(cx: &mut TestAppContext) {
    let mut bench = Bench::three(cx, Surface::TerminalFirst);
    let mut stored: std::collections::HashMap<_, _> =
        Surface::ALL.map(|surface| (surface, three(surface))).into();
    for seed in 4..12 {
        let mut random = Random::new(seed);
        let layout = random.layout(9);
        bench.update(|shell, window, cx| {
            let commands = shell.layouts.change(layout);
            shell.send(commands);
            shell.apply(window, cx);
            shell.focus_front(window, cx);
        });
        for step in 0..25 {
            let before = bench.layout();
            let all: Vec<_> = before.panels().copied().collect();
            let shown: Vec<_> = tree::shown(&before).collect();
            let some = all[random.below(all.len())];
            let target = shown[random.below(shown.len())];
            let mut expected: HashSet<_> = all.iter().copied().collect();
            let op = random.below(9);
            match op {
                0..=4 => {
                    let body = bench.body(target);
                    let part = |random: &mut Random| random.below(101) as f32 / 100.;
                    let (x, y) = (part(&mut random), part(&mut random));
                    // Un poco por encima del cuerpo está su barra.
                    let height = body.size.height + sizes::BAR_HEIGHT;
                    let y = body.top() - sizes::BAR_HEIGHT + height * y;
                    let to = point(body.left() + body.size.width * x, y);
                    if let Some(tab) = bench.find(format!("tab-{}", some.id.get())) {
                        bench.drag(tab.origin + point(px(6.), px(6.)), to);
                    }
                }
                5 if all.len() > 1 => {
                    bench.close(some);
                    expected.remove(&some);
                }
                6 => {
                    // La ventana, también a medidas en las que un panel puede dar 100 px
                    // justos.
                    let width = [1000., 1280., 1920., 2000., 2560.][random.below(5)];
                    let height = [800., 1000., 1080., 1440.][random.below(4)];
                    bench.cx.simulate_resize(size(px(width), px(height)));
                    bench.cx.run_until_parked();
                    assert_eq!(bench.layout(), before, "semilla {seed}, paso {step}");
                }
                7 => {
                    let left = bench.body(target).left();
                    let at = point(left, bench.body(target).center().y);
                    // Un poco, o hasta el tope: los que quedan a la derecha, al mínimo.
                    let to = match random.below(2) {
                        0 => left + px(random.below(400) as f32 - 200.),
                        _ => px(5000.),
                    };
                    bench.drag(at, point(to, at.y));
                }
                _ => {
                    let current = bench.update(|shell, _, _| shell.surface());
                    bench.show(Surface::ALL[random.below(3)]);
                    bench.show(current);
                }
            }
            let context = format!("semilla {seed}, paso {step}: {op}\n{before:?}");
            let now = bench.docked();
            assert_eq!(now, bench.layout(), "{context}");
            assert!(bench.notices().is_empty(), "{context}");
            for (surface, layout) in bench.saved() {
                stored.insert(surface, layout);
            }
            let surface = bench.update(|shell, _, _| shell.surface());
            assert_eq!(stored[&surface], now, "{context}");
            let found: Vec<_> = now.panels().copied().collect();
            assert_eq!(found.len(), expected.len(), "{context}");
            assert_eq!(HashSet::from_iter(found), expected, "{context}");
            let focused = bench.update(|shell, window, cx| shell.focused(window, cx));
            bench.assert_typing_into(focused.expect(&context));
        }
    }
}
