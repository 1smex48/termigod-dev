//! El panel dentro de la ventana de verdad, con un núcleo de mentira: las órdenes se
//! apuntan y los eventos se le dan a mano. Con programas está en `src/programs.rs`.

use std::cell::RefCell;
use std::collections::HashSet;

use gpui::{
    Bounds, Keystroke, Modifiers, MouseButton, PlatformInput, TestAppContext, VisualTestContext,
    point, px, size,
};
use gpui_component::Root;
use tg_core::{Event, SessionCommand};
use tg_settings::{Binding, LoadedSettings};
use tg_types::{LayoutNode, LayoutSpec, PanelId, PanelKind, PanelSpec, Surface, preset};
use tg_vt::{CellPixels, CellPos, GridSize};

use super::*;
use crate::actions::{ACTIONS, ClosePanel};
use crate::testing::{
    column, factory, keys, repeat, row, spec, stopped_core, tabs, terminal, three,
};
use crate::{Panels, Shell, tree};

type Sent = Rc<RefCell<Vec<Command>>>;
type Orders = Rc<RefCell<Vec<SessionCommand>>>;

/// Lo que miran los tests de los otros módulos.
impl TerminalPanel {
    /// Cómo dice que ha acabado, si ha acabado.
    pub(crate) fn end_text(&self) -> Option<String> {
        self.program.as_ref()?.end.as_ref().map(End::text)
    }

    pub(crate) fn screen<'a>(&self, cx: &'a App) -> Option<&'a Frame> {
        let program = self.program.as_ref()?;
        Some(program.view.read(cx).frame())
    }

    /// Si el núcleo ya ha dicho que está abierto.
    pub(crate) fn is_open(&self) -> bool {
        let program = self.program.as_ref();
        program.is_some_and(|program| program.opened.is_some())
    }
}

/// La ventana: los paneles, y encima lo que pueda poner quien la abre, como una barra de
/// título.
struct Host {
    shell: Entity<Shell>,
    above: Pixels,
    /// Algo a lo que se va con el tabulador, como una fila de la barra de sesiones.
    stop: FocusHandle,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let shell = div().flex_1().min_h_0().child(self.shell.clone());
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(div().flex_none().h(self.above).track_focus(&self.stop))
            .child(shell)
    }
}

pub(crate) struct Bench<'a> {
    host: Entity<Host>,
    pub(crate) shell: Entity<Shell>,
    /// Las órdenes, menos las de las sesiones.
    sent: Sent,
    orders: Orders,
    /// Lo que ya se ha mirado de `sent`.
    seen: usize,
    pub(crate) cx: &'a mut VisualTestContext,
}

/// Una pantalla con ese título.
fn titled(size: GridSize, title: &str) -> Frame {
    Frame {
        title: title.to_owned(),
        ..Frame::blank(size)
    }
}

pub(crate) fn exits(exit: ProgramExit) -> TermUpdate {
    TermUpdate {
        exit: Some(exit),
        ..TermUpdate::default()
    }
}

fn says(event: TermEvent) -> TermUpdate {
    TermUpdate {
        events: vec![event],
        ..TermUpdate::default()
    }
}

fn failed(request: Request, detail: &str) -> Event {
    Event::Error(Error {
        request,
        detail: detail.to_owned(),
        gone: matches!(request, Request::Open(_)),
    })
}

/// Una carpeta de este sistema, y como la dice un programa.
fn somewhere(name: &str) -> (PathBuf, TermEvent) {
    if cfg!(windows) {
        let url = format!("file://equipo/C:/a/{name}");
        (format!(r"C:\a\{name}").into(), TermEvent::Cwd(url))
    } else {
        let url = format!("file://equipo/a/{name}");
        (format!("/a/{name}").into(), TermEvent::Cwd(url))
    }
}

impl<'a> Bench<'a> {
    /// Con `layout` en la primera superficie y las de [`three`] en las otras.
    pub(crate) fn new(cx: &'a mut TestAppContext, layout: LayoutSpec) -> Self {
        cx.update(tg_ui::init);
        let sent = Sent::default();
        let orders = Orders::default();
        let core = stopped_core();
        // Dentro de la raíz del kit, como en la app: Tab y Mayús+Tab son cosa suya.
        let mut host = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let log = Rc::clone(&sent);
            let panels = Panels::new().with(PanelKind::Terminal, move |spec, _, cx| {
                let log = Rc::clone(&log);
                let send = move |command| log.borrow_mut().push(command);
                cx.new(|cx| TerminalPanel::with_sender(spec, Arc::clone(&core), send, cx))
            });
            let (log, orders) = (Rc::clone(&sent), Rc::clone(&orders));
            let send = move |command| match command {
                Command::Session(order) => orders.borrow_mut().push(order),
                command => log.borrow_mut().push(command),
            };
            let surface = Surface::TerminalFirst;
            let shell = cx.new(|cx| Shell::with_sender(send, surface, panels, window, cx));
            let above = px(0.);
            let stop = cx.focus_handle().tab_stop(true);
            let made = cx.new(|_| Host { shell, above, stop });
            host = Some(made.clone());
            Root::new(made, window, cx)
        });
        let host = host.unwrap();
        let shell = host.read_with(cx, |host, _| host.shell.clone());
        let mut bench = Self {
            host,
            shell,
            sent,
            orders,
            seen: 0,
            cx,
        };
        for surface in Surface::ALL {
            let layout = if surface == Surface::TerminalFirst {
                layout.clone()
            } else {
                three(surface)
            };
            bench.event(Event::LayoutLoaded {
                surface,
                layout: Some(layout),
            });
        }
        bench
    }

    /// Con un solo panel, y su terminal abierto y en marcha.
    pub(crate) fn running(cx: &'a mut TestAppContext) -> (Self, TerminalId) {
        let mut bench = Self::new(cx, spec(tabs(0, [1])));
        let id = bench.open_one();
        (bench, id)
    }

    pub(crate) fn update<R>(
        &mut self,
        change: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) -> R,
    ) -> R {
        let shell = self.shell.clone();
        let result =
            (self.cx).update(|window, cx| shell.update(cx, |shell, cx| change(shell, window, cx)));
        self.cx.run_until_parked();
        result
    }

    pub(crate) fn event(&mut self, event: Event) {
        self.update(|shell, window, cx| shell.on_event(event, window, cx));
    }

    pub(crate) fn tell(&mut self, terminal: TerminalId, update: TermUpdate) {
        self.event(Event::Updated { terminal, update });
    }

    /// Lo que se ha mandado desde la última vez.
    pub(crate) fn sent(&mut self) -> Vec<Command> {
        self.cx.run_until_parked();
        let sent = self.sent.borrow();
        let new = sent[self.seen..].to_vec();
        self.seen = sent.len();
        new
    }

    /// Lo que se ha mandado de las sesiones desde la última vez.
    pub(crate) fn orders(&mut self) -> Vec<SessionCommand> {
        self.cx.run_until_parked();
        std::mem::take(&mut self.orders.borrow_mut())
    }

    /// Los que se han pedido abrir desde la última vez.
    pub(crate) fn opens(&mut self) -> Vec<OpenTerminal> {
        let sent = self.sent().into_iter();
        let opens = sent.filter_map(|command| match command {
            Command::Open(open) => Some(open),
            _ => None,
        });
        opens.collect()
    }

    /// Los que se han pedido cerrar desde la última vez.
    pub(crate) fn closes(&mut self) -> Vec<TerminalId> {
        let sent = self.sent().into_iter();
        let closes = sent.filter_map(|command| match command {
            Command::Close { terminal } => Some(terminal),
            _ => None,
        });
        closes.collect()
    }

    pub(crate) fn answer(&mut self, open: &OpenTerminal) -> TerminalId {
        let terminal = open.terminal;
        let screen = Frame::blank(open.size);
        self.event(Event::Opened { terminal, screen });
        terminal
    }

    /// El único que se ha pedido desde la última vez, ya abierto.
    pub(crate) fn open_one(&mut self) -> TerminalId {
        let opens = self.opens();
        let [open] = opens.as_slice() else {
            panic!("se han pedido {}", opens.len());
        };
        self.answer(open)
    }

    /// Pasa ese tiempo, y se pinta un fotograma, si alguien lo ha pedido.
    pub(crate) fn wait(&mut self, time: Duration) {
        self.cx.executor().advance_clock(time);
        self.cx.run_until_parked();
        (self.cx).update(|window, cx| window.simulate_next_frame(cx));
        self.cx.run_until_parked();
    }

    pub(crate) fn press(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.cx.run_until_parked();
    }

    /// Una tecla apretada: la primera vez y `repeats` repeticiones.
    pub(crate) fn hold(&mut self, keys: &str, repeats: usize) {
        self.press(keys);
        for _ in 0..repeats {
            self.cx.update(|window, cx| repeat(keys, window, cx));
            self.cx.run_until_parked();
        }
    }

    /// Con el foco fuera de los paneles, si el tabulador lo mete en alguno.
    pub(crate) fn tab_goes_in(&mut self) -> bool {
        let stop = self.host.read_with(self.cx, |host, _| host.stop.clone());
        self.cx.update(|window, cx| stop.focus(window, cx));
        self.press("tab");
        !self.cx.update(|window, _| stop.is_focused(window))
    }

    pub(crate) fn layout(&mut self) -> LayoutSpec {
        self.update(|shell, _, _| shell.current().unwrap().clone())
    }

    pub(crate) fn panels(&mut self) -> Vec<PanelSpec> {
        self.layout().panels().copied().collect()
    }

    pub(crate) fn focused(&mut self) -> Option<PanelSpec> {
        self.update(|shell, window, cx| shell.focused_panel(window, cx))
    }

    pub(crate) fn panel(&mut self, panel: PanelSpec) -> Entity<TerminalPanel> {
        let handle = |shell: &mut Shell| {
            let handle = shell.panels().get(panel).unwrap();
            handle.terminal().unwrap().clone()
        };
        self.update(|shell, _, _| handle(shell))
    }

    /// El terminal que hay en un panel.
    pub(crate) fn id(&mut self, panel: PanelSpec) -> TerminalId {
        let panel = self.panel(panel);
        self.cx.read(|cx| panel.read(cx).terminal()).unwrap()
    }

    pub(crate) fn title(&mut self, panel: PanelSpec) -> String {
        let panel = self.panel(panel);
        self.cx.read(|cx| panel.read(cx).title(cx).to_string())
    }

    /// Cómo dice el panel que ha acabado, si ha acabado.
    pub(crate) fn ended(&mut self, panel: PanelSpec) -> Option<String> {
        let panel = self.panel(panel);
        self.cx.read(|cx| panel.read(cx).end_text())
    }

    /// La vista que hay en un panel tiene el foco, y no el panel.
    #[track_caller]
    pub(crate) fn assert_view_focused(&mut self, panel: PanelSpec) {
        assert_eq!(self.focused(), Some(panel));
        let panel = self.panel(panel);
        self.cx.update(|window, cx| {
            let panel = panel.read(cx);
            let view = &panel.program.as_ref().unwrap().view;
            assert!(view.focus_handle(cx).is_focused(window));
        });
    }

    pub(crate) fn bounds(&mut self, selector: String) -> Option<Bounds<Pixels>> {
        self.cx.debug_bounds(selector.leak())
    }

    pub(crate) fn settings(&mut self, settings: Settings) {
        self.event(Event::Settings(Arc::new(LoadedSettings {
            settings,
            ..LoadedSettings::default()
        })));
    }
}

pub(crate) const ONE: PanelSpec = PanelSpec::new(PanelId::new(1), PanelKind::Terminal);
pub(crate) const LONG: Duration = Duration::from_secs(3);

// Nacer.

/// Nace con lo que cabe en su sitio y con la letra de los ajustes, y una sola vez.
#[gpui::test]
fn nace_con_lo_que_cabe(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, spec(row([(1, tabs(0, [1])), (1, tabs(0, [2]))])));
    let opens = bench.opens();
    assert_eq!(opens.len(), 2);
    let window = bench.cx.update(|window, _| window.viewport_size());
    // En los tests de GPUI una letra mide 0,6 veces su tamaño, que de serie es 14, y la
    // pantalla, dos píxeles por punto.
    let scale = bench.cx.update(|window, _| window.scale_factor());
    let font = Settings::default().font.size.get();
    let width = (font * 0.6 * scale).round();
    let height = (font * 1.2 * scale).round();
    let cols = (f32::from(window.width) / 2. - 16.) * scale / width;
    let rows = (f32::from(window.height) - 32. - 8.) * scale / height;
    for open in &opens {
        // La línea que los separa le quita como mucho una columna.
        let found = [open.size.cols(), open.size.rows()].map(f32::from);
        assert!(cols - found[0] < 1.2 && found[0] <= cols, "{found:?}");
        assert_eq!(found[1], rows.floor());
        let cell = CellPixels::new(width as u16, height as u16).unwrap();
        assert_eq!(open.cell_px, cell);
        assert_eq!((&open.cwd, &open.shell), (&None, &None));
    }
    assert_ne!(opens[0].terminal, opens[1].terminal);
    for open in &opens {
        bench.answer(open);
    }
    bench.wait(LONG);
    assert_eq!(bench.opens(), []);
}

/// A cada tamaño de la ventana le tocan las suyas, sin una de más.
#[gpui::test]
fn las_filas_y_las_columnas_justas(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, spec(tabs(0, [1])));
    bench.opens();
    for step in 0..20 {
        let window = size(px(300. + step as f32), px(200. + step as f32));
        bench.cx.simulate_resize(window);
        bench.press(&keys("terminal.new"));
        let open = bench.opens()[0].clone();
        let scale = bench.cx.update(|window, _| window.scale_factor());
        let fits = |length: Pixels, around: f32, cell: u16| {
            ((f32::from(length) - around) * scale / f32::from(cell)).floor() as u16
        };
        // La barra de pestañas, y el margen a cada lado.
        let rows = fits(window.height, 32. + 8., open.cell_px.height());
        let cols = fits(window.width, 16., open.cell_px.width());
        assert_eq!((open.size.cols(), open.size.rows()), (cols, rows));
    }
}

/// Con la letra más grande caben menos.
#[gpui::test]
fn nace_con_la_letra_de_los_ajustes(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, spec(tabs(0, [1, 2])));
    let before = bench.opens()[0].clone();
    let mut settings = Settings::default();
    settings.font.size = tg_settings::FontSize::new(28.).unwrap();
    bench.settings(settings);
    // Uno nuevo, y uno que ya estaba sin abrir.
    for action in ["terminal.new", "tab.next"] {
        bench.press(&keys(action));
        let after = bench.opens()[0].clone();
        assert_eq!(after.cell_px.width(), before.cell_px.width() * 2);
        assert!(after.size.cols().abs_diff(before.size.cols() / 2) <= 1);
    }
}

/// Uno que está detrás de otra pestaña no sabe lo que mide: abre al elegirla.
#[gpui::test]
fn uno_tapado_abre_al_ensenarse(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, spec(tabs(0, [1, 2, 3])));
    let first = bench.opens();
    assert_eq!(first.len(), 1);
    bench.wait(LONG);
    assert_eq!(bench.opens(), []);
    bench.press(&keys("tab.next"));
    let second = bench.opens();
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].size, first[0].size);
    // Al volver, el primero es el mismo.
    bench.press(&keys("tab.previous"));
    bench.press(&keys("tab.next"));
    assert_eq!(bench.sent.borrow().iter().filter(is_open).count(), 2);
}

fn is_open(command: &&Command) -> bool {
    matches!(command, Command::Open(_))
}

/// Si no cabe ni una letra, espera a que quepa.
#[gpui::test]
fn sin_sitio_no_abre(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, spec(tabs(0, [1])));
    bench.opens();
    bench.cx.simulate_resize(size(px(300.), px(45.)));
    bench.press(&keys("terminal.new"));
    assert_eq!(bench.opens(), []);
    bench.cx.simulate_resize(size(px(300.), px(200.)));
    assert_eq!(bench.opens().len(), 1);
}

/// La vista está desde que se pide el terminal, y con el foco: lo que se teclee mientras
/// se abre va al programa.
#[gpui::test]
fn la_vista_no_espera_a_que_este_abierto(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, spec(tabs(0, [1])));
    bench.assert_view_focused(ONE);
    bench.open_one();
    bench.assert_view_focused(ONE);
}

/// Al pulsar la pestaña, el foco va a la vista y no se queda en el panel.
#[gpui::test]
fn pulsar_la_pestana_da_el_foco_a_la_vista(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, spec(row([(1, tabs(0, [1])), (1, tabs(0, [2]))])));
    for open in bench.opens() {
        bench.answer(&open);
    }
    bench.assert_view_focused(ONE);
    for panel in [2, 1, 2] {
        let tab = bench.bounds(format!("tab-{panel}")).unwrap();
        let at = point(tab.left() + px(12.), tab.center().y);
        bench.cx.simulate_mouse_move(at, None, Modifiers::none());
        (bench.cx).simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        (bench.cx).simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        bench.assert_view_focused(terminal(panel));
    }
}

// Cerrar.

#[gpui::test]
fn cerrar_el_panel_cierra_su_terminal(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, spec(row([(1, tabs(0, [1])), (1, tabs(0, [2]))])));
    let opens = bench.opens();
    let ids = [&opens[0], &opens[1]].map(|open| bench.answer(open));
    bench.press(&keys("panel.close"));
    let closed = bench.closes();
    assert_eq!(closed.len(), 1);
    // Se ha cerrado el que tenía el foco, y queda el otro, con el foco.
    let left = bench.id(terminal(2));
    assert_eq!(HashSet::from([closed[0], left]), HashSet::from(ids));
    bench.assert_view_focused(terminal(2));
}

/// Cerrar la ventana los cierra todos, también los que no se ven.
#[gpui::test]
fn cerrar_la_ventana_cierra_todos(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, spec(row([(1, tabs(0, [1])), (1, tabs(0, [2]))])));
    let ids: Vec<_> = (bench.opens().iter())
        .map(|open| bench.answer(open))
        .collect();
    bench.press(&keys("layout.editor_first"));
    let sent = Rc::clone(&bench.sent);
    let Bench {
        host, shell, cx, ..
    } = bench;
    drop((host, shell));
    cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
    let sent = sent.borrow();
    let mut closed: Vec<_> = sent
        .iter()
        .filter_map(|command| match command {
            Command::Close { terminal } => Some(*terminal),
            _ => None,
        })
        .collect();
    closed.sort();
    // Y ninguno de los que se habían abierto se queda: los dos y el de la segunda, que es
    // el 1, el mismo.
    assert_eq!(closed, ids);
    let opened = sent.iter().filter(is_open).count();
    assert_eq!(opened, closed.len());
}

/// Cambiar de superficie no cierra ni abre nada, y a la vuelta es la misma vista.
#[gpui::test]
fn cambiar_de_superficie_no_toca_los_terminales(cx: &mut TestAppContext) {
    let (mut bench, _) = Bench::running(cx);
    let view = |bench: &mut Bench| {
        let panel = bench.panel(ONE);
        (bench.cx).read(|cx| panel.read(cx).program.as_ref().unwrap().view.entity_id())
    };
    let before = view(&mut bench);
    for action in [
        "layout.agents_first",
        "layout.editor_first",
        "layout.terminal_first",
    ] {
        bench.press(&keys(action));
        assert_eq!(view(&mut bench), before);
    }
    let sent = bench.sent();
    let surfaces = [
        Surface::AgentsFirst,
        Surface::EditorFirst,
        Surface::TerminalFirst,
    ];
    // Lo único que se manda es cuál se ve.
    assert_eq!(
        sent,
        surfaces.map(|surface| Command::SaveSurface { surface })
    );
    bench.assert_view_focused(ONE);
}

// Acabar.

/// Con código 0 el panel se cierra solo, y el foco pasa al vecino.
#[gpui::test]
fn el_que_acaba_bien_se_cierra(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, spec(row([(1, tabs(0, [1])), (1, tabs(0, [2]))])));
    let ids: Vec<_> = (bench.opens().iter())
        .map(|open| bench.answer(open))
        .collect();
    bench.wait(LONG);
    let one = bench.id(ONE);
    assert!(ids.contains(&one));
    bench.tell(one, exits(ProgramExit::Code(0)));
    assert_eq!(bench.panels(), [terminal(2)]);
    assert_eq!(bench.closes(), [one]);
    bench.assert_view_focused(terminal(2));
    bench.wait(LONG);
    assert_eq!(bench.opens(), []);
}

/// Lo que ha durado se cuenta desde que se abrió la primera vez que se supo, y uno que
/// acaba antes de saberse no ha durado nada.
#[gpui::test]
fn cuanto_ha_durado(cx: &mut TestAppContext) {
    let layout = spec(row([(1, tabs(0, [1])), (1, tabs(0, [2]))]));
    let mut bench = Bench::new(cx, layout);
    let opens = bench.opens();
    bench.answer(&opens[0]);
    bench.wait(LONG);
    bench.tell(opens[1].terminal, exits(ProgramExit::Code(0)));
    assert_eq!(bench.panels().len(), 2);
    // Llega otra vez al volver a suscribirse.
    bench.answer(&opens[0]);
    bench.tell(opens[0].terminal, exits(ProgramExit::Code(0)));
    assert_eq!(bench.panels().len(), 1);
}

/// Dos segundos, ni un poco menos. Van escritos aquí para que cambiarlos haga fallar esto.
#[gpui::test]
fn dos_segundos_para_cerrarse_solo(cx: &mut TestAppContext) {
    let layout = spec(row([(1, tabs(0, [1])), (1, tabs(0, [2]))]));
    let mut bench = Bench::new(cx, layout);
    for open in bench.opens() {
        bench.answer(&open);
    }
    let [one, two] = [ONE, terminal(2)].map(|panel| bench.id(panel));
    bench.wait(Duration::from_millis(1999));
    bench.tell(one, exits(ProgramExit::Code(0)));
    assert_eq!(bench.panels(), [ONE, terminal(2)]);
    assert!(bench.ended(ONE).is_some());
    bench.wait(Duration::from_millis(1));
    bench.tell(two, exits(ProgramExit::Code(0)));
    assert_eq!(bench.panels(), [ONE]);
}

/// Uno que acaba no abre los que hay detrás en pestañas que nadie ha elegido todavía: con
/// un shell que se muere solo se abrirían todos, uno detrás de otro, y se perderían de la
/// disposición guardada.
#[gpui::test]
fn las_pestanas_guardadas_no_se_abren_en_cadena(cx: &mut TestAppContext) {
    let layout = spec(tabs(0, [1, 2, 3, 4, 5]));
    let mut bench = Bench::new(cx, layout.clone());
    let mut total = 0;
    for _ in 0..10 {
        for open in bench.opens() {
            total += 1;
            let id = bench.answer(&open);
            bench.wait(LONG);
            bench.tell(id, exits(ProgramExit::Code(0)));
        }
    }
    assert_eq!(total, 1);
    assert_eq!(bench.layout(), layout);
    assert!(bench.ended(ONE).is_some());

    // Con el siguiente ya abierto no se abre nada, y se cierra.
    bench.press(&keys("tab.next"));
    bench.open_one();
    bench.press(&keys("tab.previous"));
    bench.press("enter");
    let id = bench.open_one();
    bench.wait(LONG);
    bench.tell(id, exits(ProgramExit::Code(0)));
    assert_eq!(bench.layout(), spec(tabs(0, [2, 3, 4, 5])));
    assert_eq!(bench.opens(), []);
}

/// Si el usuario ha tecleado algo en él, como `exit`, el panel se cierra, y el que sale
/// detrás se abre: uno, y no los demás.
#[gpui::test]
fn el_que_cierra_el_usuario_abre_el_de_detras(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, spec(tabs(0, [1, 2, 3])));
    let one = bench.open_one();
    bench.press("e x i t enter");
    bench.wait(LONG);
    bench.tell(one, exits(ProgramExit::Code(0)));
    assert_eq!(bench.layout(), spec(tabs(0, [2, 3])));
    let two = bench.open_one();
    bench.assert_view_focused(terminal(2));
    bench.wait(LONG);
    bench.tell(two, exits(ProgramExit::Code(0)));
    assert_eq!(bench.layout(), spec(tabs(0, [2, 3])));
    assert_eq!(bench.opens(), []);

    // Un atajo no es teclear en él, y el Intro que lo vuelve a abrir tampoco, aunque siga
    // apretado.
    bench.press("enter");
    let two = bench.open_one();
    bench.cx.update(|window, cx| repeat("enter", window, cx));
    bench.press(&keys("panel.focus_left"));
    bench.wait(LONG);
    bench.tell(two, exits(ProgramExit::Code(0)));
    assert_eq!(bench.layout(), spec(tabs(0, [2, 3])));
}

/// Uno que acaba mientras se ve otra superficie se cierra igual, aunque en esa haya un
/// panel solo o un terminal que aún no ha podido abrirse. A la vuelta queda el otro, con
/// el foco.
#[gpui::test]
fn el_que_acaba_en_otra_superficie_se_cierra(cx: &mut TestAppContext) {
    let columns = [4, 5, 6].map(|id| (1, tabs(0, [id])));
    let mut bench = Bench::new(cx, spec(row(columns)));
    for open in bench.opens() {
        bench.answer(&open);
    }
    let ids = [4, 5].map(|panel| bench.id(terminal(panel)));
    bench.wait(LONG);

    bench.press(&keys("layout.agents_first"));
    let agents = PanelSpec::new(PanelId::new(3), PanelKind::Agents);
    for panel in bench.panels() {
        if panel != agents {
            bench.update(|shell, window, cx| shell.close(panel, window, cx));
        }
    }
    assert_eq!(bench.panels(), [agents]);
    bench.sent();
    bench.tell(ids[0], exits(ProgramExit::Code(0)));
    assert_eq!(bench.closes(), [ids[0]]);
    assert_eq!(bench.panels(), [agents]);

    // En la del editor, sin sitio para el terminal que hay delante.
    bench.cx.simulate_resize(size(px(300.), px(45.)));
    bench.press(&keys("layout.editor_first"));
    bench.press(&keys("terminal.new"));
    assert_eq!(bench.opens(), []);
    bench.tell(ids[1], exits(ProgramExit::Code(0)));
    assert_eq!(bench.closes(), [ids[1]]);

    bench.press(&keys("layout.terminal_first"));
    assert_eq!(bench.panels(), [terminal(6)]);
    bench.assert_view_focused(terminal(6));
    assert_eq!(bench.opens(), []);
}

/// El último que queda no se cierra, porque sería poner otro en su sitio.
#[gpui::test]
fn el_ultimo_se_queda_parado(cx: &mut TestAppContext) {
    let (mut bench, id) = Bench::running(cx);
    bench.wait(LONG);
    bench.sent();
    bench.tell(id, exits(ProgramExit::Code(0)));
    assert_eq!(bench.panels(), [ONE]);
    let text = "El programa ha acabado. Intro lo vuelve a abrir";
    assert_eq!(bench.ended(ONE).as_deref(), Some(text));
    bench.wait(LONG);
    assert_eq!(bench.sent(), []);
}

#[gpui::test]
fn el_que_acaba_mal_se_queda_y_lo_dice(cx: &mut TestAppContext) {
    let layout = spec(row([(1, tabs(0, [1])), (1, tabs(0, [2]))]));
    let mut bench = Bench::new(cx, layout.clone());
    for open in bench.opens() {
        bench.answer(&open);
    }
    bench.wait(LONG);
    let panel = bench.panel(ONE);
    let id = bench.id(ONE);
    assert_eq!(bench.bounds("ended".to_owned()), None);
    let view = |bench: &mut Bench| {
        let views = (bench.cx).read(|cx| panel.read(cx).program.as_ref().unwrap().view.clone());
        views.entity_id()
    };
    let before = view(&mut bench);
    bench.tell(id, exits(ProgramExit::Code(3)));
    assert_eq!(bench.layout(), layout);
    // Con lo último que se veía encima.
    assert_eq!(view(&mut bench), before);
    let text = "El programa ha acabado con el código 3. Intro lo vuelve a abrir";
    assert_eq!(bench.ended(ONE).as_deref(), Some(text));
    bench.wait(motion::DURATION_NORMAL);
    let strip = bench.bounds("ended".to_owned()).unwrap();
    let window = bench.cx.update(|window, _| window.viewport_size());
    assert_eq!(strip.bottom(), window.height);
    assert!(strip.size.height >= sizes::STATUS_BAR_HEIGHT);

    // Vale lo primero que se dijo: el final del terminal no lo cambia.
    let ended = TermUpdate {
        ended: true,
        ..TermUpdate::default()
    };
    bench.tell(id, ended);
    assert_eq!(bench.ended(ONE).as_deref(), Some(text));
}

/// Cada forma de acabar se dice con sus palabras, y sin dos puntos seguidos.
#[test]
fn como_se_dice_cada_final() {
    let broken = "se ha roto la tubería.".to_owned();
    for (end, text, fine) in [
        (
            End::Exited(ProgramExit::Code(0)),
            "El programa ha acabado",
            true,
        ),
        (
            End::Exited(ProgramExit::Code(127)),
            "El programa ha acabado con el código 127",
            false,
        ),
        (
            End::Exited(ProgramExit::Code(0xC000_013A_u32 as i32)),
            "El programa ha acabado con el código 0xC000013A",
            false,
        ),
        (
            End::Exited(ProgramExit::Signal(9)),
            "Al programa lo ha parado la señal 9",
            false,
        ),
        (
            End::Exited(ProgramExit::Unknown),
            "El programa ha acabado y no se sabe cómo",
            false,
        ),
        (
            End::Broken(broken.clone()),
            "El terminal ha dejado de funcionar: se ha roto la tubería",
            false,
        ),
        (
            End::Refused(broken.clone()),
            "No se ha podido abrir el terminal: se ha roto la tubería",
            false,
        ),
        (
            End::Unseen(broken),
            "No se puede ver el terminal: se ha roto la tubería",
            false,
        ),
    ] {
        assert_eq!(end.text(), format!("{text}. Intro lo vuelve a abrir"));
        assert_eq!(end.is_fine(), fine, "{text}");
    }
}

/// Un fallo del terminal se dice con su motivo, y gana al código con el que acabe el
/// programa.
#[gpui::test]
fn si_falla_el_terminal_se_dice_por_que(cx: &mut TestAppContext) {
    let (mut bench, id) = Bench::running(cx);
    let failure = TermUpdate {
        failure: Some("se ha roto la tubería".to_owned()),
        ..TermUpdate::default()
    };
    bench.tell(id, failure);
    assert_eq!(bench.ended(ONE), None);
    bench.tell(id, exits(ProgramExit::Code(1)));
    let text = bench.ended(ONE).unwrap();
    assert!(text.contains("se ha roto la tubería"), "{text}");
}

/// Un shell que se muere nada más nacer deja un panel parado y ninguno más, sea el único o
/// no, y acabe como acabe.
#[gpui::test]
fn uno_que_nace_muerto_no_abre_mas(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, spec(tabs(0, [1])));
    let ends = |open: &OpenTerminal, round: usize| match round % 3 {
        0 => vec![exits(ProgramExit::Code(0))],
        1 => vec![exits(ProgramExit::Code(1))],
        _ => {
            let ended = TermUpdate {
                ended: true,
                ..TermUpdate::default()
            };
            vec![says(TermEvent::Title(open.terminal.to_string())), ended]
        }
    };
    let mut total = 0;
    for round in 0..6 {
        // Todos los que se pidan se mueren, y así hasta que no se pidan más.
        for turn in 0..10 {
            let opens = bench.opens();
            if opens.is_empty() {
                break;
            }
            assert!(turn == 0, "se siguen abriendo");
            for open in opens {
                total += 1;
                bench.answer(&open);
                for update in ends(&open, round) {
                    bench.tell(open.terminal, update);
                }
            }
            bench.wait(LONG);
        }
        assert_eq!(total, round + 1);
        assert_eq!(bench.panels().len(), round / 2 + 1);
        // Una vez se vuelve a abrir el mismo, y otra se pide uno nuevo.
        let next = ["enter", &keys("terminal.new")][round % 2].to_owned();
        bench.press(&next);
    }
}

/// Si no se puede abrir se dice por qué, y no se intenta más hasta que lo pida el usuario.
#[gpui::test]
fn el_que_no_se_puede_abrir_lo_dice(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, spec(tabs(0, [1])));
    let id = bench.opens()[0].terminal;
    let detail = "el shell de los ajustes, «nada», no está en ninguna carpeta del `PATH`";
    bench.event(failed(Request::Open(id), detail));
    let text = format!("No se ha podido abrir el terminal: {detail}. Intro lo vuelve a abrir");
    assert_eq!(bench.ended(ONE), Some(text));
    bench.wait(LONG);
    assert_eq!(bench.opens(), []);
    bench.press("enter");
    assert_eq!(bench.opens().len(), 1);
    assert_eq!(bench.ended(ONE), None);
}

/// Intro, y solo Intro, y una vez por pulsación.
#[gpui::test]
fn intro_lo_vuelve_a_abrir(cx: &mut TestAppContext) {
    let (mut bench, id) = Bench::running(cx);
    // En marcha, Intro es del programa, aunque la vista no se la quede.
    bench.press("enter");
    let panel = bench.panel(ONE);
    let enter = KeyDownEvent {
        keystroke: Keystroke::parse("enter").unwrap(),
        is_held: false,
        prefer_character_input: false,
    };
    (bench.cx).update(|window, cx| {
        panel.update(cx, |panel, cx| panel.on_key_down(&enter, window, cx));
    });
    assert_eq!(bench.sent(), []);
    let (path, cwd) = somewhere("proyecto");
    bench.tell(id, says(cwd));
    bench.tell(id, exits(ProgramExit::Code(3)));
    bench.press("a ctrl-enter shift-enter alt-enter space escape");
    bench.cx.update(|window, cx| repeat("enter", window, cx));
    assert_eq!(bench.sent(), []);

    // Es del panel, y no sigue hasta nadie más.
    let enter = PlatformInput::KeyDown(enter);
    let result = (bench.cx).update(|window, cx| window.dispatch_event(enter, cx));
    assert!(!result.propagate);
    let sent = bench.sent();
    let [Command::Close { terminal }, Command::Open(open)] = sent.as_slice() else {
        panic!("{sent:?}");
    };
    assert_eq!(*terminal, id);
    // Otro terminal, en la misma carpeta y en el mismo panel.
    assert_ne!(open.terminal, id);
    assert_eq!(open.cwd, Some(path));
    assert_eq!(bench.panels(), [ONE]);
    bench.assert_view_focused(ONE);
    // Mide lo mismo que antes de que saliera el aviso.
    let first = bench
        .sent
        .borrow()
        .iter()
        .find_map(|command| match command {
            Command::Open(open) => Some(open.size),
            _ => None,
        });
    assert_eq!(Some(open.size), first);
    // Lo que aún llegue del viejo no cuenta.
    bench.tell(id, exits(ProgramExit::Code(9)));
    assert_eq!(bench.ended(ONE), None);
}

// La carpeta y el título.

/// Uno nuevo empieza donde está el que tiene el foco, si se sabe.
#[gpui::test]
fn uno_nuevo_empieza_en_la_misma_carpeta(cx: &mut TestAppContext) {
    let (mut bench, id) = Bench::running(cx);
    for action in ["terminal.new", "panel.split_right", "panel.split_down"] {
        bench.press(&keys(action));
        assert_eq!(bench.opens()[0].cwd, None, "{action}");
        bench.press(&keys("panel.close"));
        assert_eq!(bench.focused(), Some(ONE));
    }
    let (path, cwd) = somewhere("con espacio");
    bench.tell(id, says(cwd));
    for action in ["terminal.new", "panel.split_right", "panel.split_down"] {
        bench.press(&keys(action));
        assert_eq!(bench.opens()[0].cwd, Some(path.clone()), "{action}");
        let new = bench.focused().unwrap();
        assert_eq!(bench.title(new), "con espacio");
        bench.press(&keys("panel.close"));
    }
}

/// Una carpeta que ya no está, o que es de otro equipo, no deja sin terminal: se prueba
/// otra vez sin ella, y solo una.
#[gpui::test]
fn si_la_carpeta_no_vale_se_abre_en_la_del_usuario(cx: &mut TestAppContext) {
    let (mut bench, id) = Bench::running(cx);
    let (path, cwd) = somewhere("borrada");
    bench.tell(id, says(cwd));
    bench.press(&keys("terminal.new"));
    let first = bench.opens()[0].clone();
    assert_eq!(first.cwd, Some(path));
    let new = bench.focused().unwrap();
    bench.event(failed(
        Request::Open(first.terminal),
        "no existe la carpeta",
    ));
    let second = bench.opens();
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].cwd, None);
    assert_eq!(bench.ended(new), None);
    bench.assert_view_focused(new);

    bench.event(failed(Request::Open(second[0].terminal), "no hay shell"));
    assert_eq!(bench.opens(), []);
    assert!(bench.ended(new).unwrap().contains("no hay shell"));
}

/// También con la ventana detrás de otra: al volver a ella se puede escribir.
#[gpui::test]
fn volver_a_abrir_con_la_ventana_detras(cx: &mut TestAppContext) {
    let (mut bench, id) = Bench::running(cx);
    bench.tell(id, says(somewhere("borrada").1));
    bench.press(&keys("terminal.new"));
    let new = bench.focused().unwrap();
    let first = bench.opens()[0].terminal;
    bench.cx.deactivate_window();
    bench.event(failed(Request::Open(first), "no existe la carpeta"));
    assert_eq!(bench.opens().len(), 1);
    (bench.cx).update(|window, _| window.activate_window());
    bench.assert_view_focused(new);
}

/// Una carpeta que no es de este sistema, como la de un equipo al que se ha entrado por
/// SSH, sirve de título y no para abrir otro.
#[gpui::test]
fn la_carpeta_de_otro_sistema_no_se_hereda(cx: &mut TestAppContext) {
    let (mut bench, id) = Bench::running(cx);
    let far = if cfg!(windows) {
        "file://lejos/home/ana"
    } else {
        r"D:\ana"
    };
    bench.tell(id, says(TermEvent::Cwd(far.to_owned())));
    bench.wait(LONG);
    assert_ne!(bench.title(ONE), "Terminal");
    bench.press(&keys("terminal.new"));
    assert_eq!(bench.opens()[0].cwd, None);
    let new = bench.focused().unwrap();
    assert_eq!(bench.title(new), "Terminal");
}

/// Dos fotogramas seguidos sin que dé tiempo a poner la vista abren un solo terminal.
#[gpui::test]
fn medir_dos_veces_abre_uno(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, spec(tabs(0, [1, 2])));
    bench.opens();
    let panel = bench.panel(terminal(2));
    let area = size(px(400.), px(300.));
    bench.cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.measured(area, window, cx);
            panel.measured(area, window, cx);
        });
    });
    assert_eq!(bench.opens().len(), 1);
}

/// El título: el del programa; si no, la carpeta; si no, el shell.
#[gpui::test]
fn de_donde_sale_el_titulo(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, spec(tabs(0, [1])));
    assert_eq!(bench.title(ONE), "Terminal");
    let id = bench.open_one();
    let settled = motion::DURATION_SLOW * 2;

    let shell = |name: &str| tg_core::Shell {
        name: name.to_owned(),
        program: PathBuf::new(),
        args: Vec::new(),
        version: None,
    };
    bench.event(Event::Shells(vec![shell("PowerShell 7"), shell("cmd")]));
    bench.wait(settled);
    assert_eq!(bench.title(ONE), "PowerShell 7");
    let mut settings = Settings::default();
    let program = if cfg!(windows) {
        r"C:\a\nu.exe"
    } else {
        "/usr/bin/nu"
    };
    settings.shell = Some(tg_settings::ShellCommand::new(program, Vec::new()).unwrap());
    bench.settings(settings);
    bench.wait(settled);
    assert_eq!(bench.title(ONE), "nu");

    bench.tell(id, says(somewhere("proyecto").1));
    bench.wait(settled);
    assert_eq!(bench.title(ONE), "proyecto");
    let size = bench
        .sent
        .borrow()
        .iter()
        .find_map(|command| match command {
            Command::Open(open) => Some(open.size),
            _ => None,
        });
    let title = |title: &str| TermUpdate {
        frame: Some(titled(size.unwrap(), title)),
        ..TermUpdate::default()
    };
    bench.tell(id, title("vim"));
    bench.wait(settled);
    assert_eq!(bench.title(ONE), "vim");
    bench.tell(id, title("  "));
    bench.wait(settled);
    assert_eq!(bench.title(ONE), "proyecto");

    // Al volver a abrirlo, el que puso el programa ya no vale, aunque no se pueda.
    bench.tell(id, title("vim"));
    bench.tell(id, exits(ProgramExit::Code(3)));
    bench.wait(settled);
    assert_eq!(bench.title(ONE), "vim");
    bench.sent();
    bench.press("enter");
    for _ in 0..2 {
        let next = bench.opens()[0].terminal;
        bench.event(failed(Request::Open(next), "no"));
    }
    bench.wait(settled);
    assert!(bench.ended(ONE).is_some());
    assert_eq!(bench.title(ONE), "nu");
}

/// La ruta del shell que pone Windows cuando acaba un programa no es un título.
#[test]
fn la_ruta_del_shell_no_es_un_titulo() {
    for (title, shown) in [
        (r"C:\Program Files\PowerShell\7\pwsh.exe", ""),
        (r" c:\windows\SYSTEM32\CMD.EXE ", ""),
        (
            r"C:\Windows\System32\cmd.exe - ping  -n 1 ::1",
            "ping  -n 1 ::1",
        ),
        (r"C:\a.exe\notas.txt", r"C:\a.exe\notas.txt"),
        (r"C:\Users", r"C:\Users"),
        ("pwsh.exe", "pwsh.exe"),
        ("/opt/x.exe", "/opt/x.exe"),
        ("ñ:\\x.exe", "ñ:\\x.exe"),
        (" vim ", "vim"),
        ("", ""),
        // En una consola con permisos de administrador, Windows pone esa palabra delante.
        (r"Administrador: C:\Windows\System32\cmd.exe", ""),
        (
            r"Administrator:  C:\Windows\System32\cmd.exe - ping x",
            "ping x",
        ),
        (r"Administrador: vim", "Administrador: vim"),
        (r"error: C:\cosas\texto.txt", r"error: C:\cosas\texto.txt"),
    ] {
        assert_eq!(given(title), shown, "{title}");
    }
}

/// Un título que cambia sin parar se enseña cada poco, y el último siempre. Ni uno que va y
/// vuelve ni ninguno vuelve a pintar el terminal.
#[gpui::test]
fn el_titulo_no_da_saltos(cx: &mut TestAppContext) {
    let (mut bench, id) = Bench::running(cx);
    let size = GridSize::new(80, 24).unwrap();
    let title = |title: String| TermUpdate {
        frame: Some(Frame {
            full: false,
            rows: Vec::new(),
            ..titled(size, &title)
        }),
        ..TermUpdate::default()
    };
    let whole = TermUpdate {
        frame: Some(titled(size, "vim")),
        ..TermUpdate::default()
    };
    bench.tell(id, whole);
    bench.wait(LONG);
    let panel = bench.panel(ONE);
    let view = bench
        .cx
        .read(|cx| panel.read(cx).program.as_ref().unwrap().view.clone());
    let renders = bench.cx.read(|cx| view.read(cx).renders());
    let short = bench.bounds("tab-1".to_owned()).unwrap().size.width;

    // Mil cambios en unos dos segundos.
    let mut shown = vec![bench.title(ONE)];
    for step in 0..1000 {
        bench.tell(id, title(format!("paso {step}")));
        bench.wait(Duration::from_millis(2));
        shown.push(bench.title(ONE));
    }
    bench.wait(motion::DURATION_SLOW);
    shown.push(bench.title(ONE));
    shown.dedup();
    assert_eq!(shown.last().unwrap(), "paso 999");
    let most = 2000 / motion::DURATION_SLOW.as_millis() as usize + 3;
    assert!((4..=most).contains(&shown.len()), "{shown:?}");
    assert_eq!(bench.cx.read(|cx| view.read(cx).renders()), renders);
    // La pestaña sí se ha pintado otra vez: mide lo que su título.
    assert!(bench.bounds("tab-1".to_owned()).unwrap().size.width > short);

    // Uno que va y vuelve no se ve.
    bench.tell(id, title("otro".to_owned()));
    bench.wait(Duration::from_millis(50));
    bench.tell(id, title("paso 999".to_owned()));
    for _ in 0..20 {
        assert_eq!(bench.title(ONE), "paso 999");
        bench.wait(Duration::from_millis(50));
    }
}

// Las acciones.

/// Abrir, y dónde cae.
#[gpui::test]
fn abrir_al_lado_y_debajo(cx: &mut TestAppContext) {
    let (mut bench, _) = Bench::running(cx);
    let next = |bench: &mut Bench, action: &str| {
        bench.press(&keys(action));
        let new = bench.focused().unwrap();
        assert_eq!(bench.opens().len(), 1);
        bench.assert_view_focused(new);
        new
    };
    let tab = next(&mut bench, "terminal.new");
    let both = |active| LayoutNode::tabs(active, [ONE, tab]);
    assert_eq!(bench.layout(), spec(both(1)));
    let right = next(&mut bench, "panel.split_right");
    let one = |panel| LayoutNode::tabs(0, [panel]);
    let halves = row([(1, both(1)), (1, one(right))]);
    assert_eq!(bench.layout(), spec(halves));
    let below = next(&mut bench, "panel.split_down");
    let stack = column([(1, one(right)), (1, one(below))]);
    assert_eq!(bench.layout(), spec(row([(1, both(1)), (1, stack)])));
    // Y se guarda.
    let saved = bench
        .sent
        .borrow()
        .iter()
        .rev()
        .find_map(|command| match command {
            Command::SaveLayout { layout, .. } => Some(layout.clone()),
            _ => None,
        });
    assert_eq!(saved, Some(bench.layout()));
}

/// Ir de un panel a otro y de una pestaña a otra, con el teclado.
#[gpui::test]
fn ir_de_un_panel_a_otro(cx: &mut TestAppContext) {
    let right = column([(1, tabs(0, [2])), (1, tabs(0, [3]))]);
    let layout = spec(row([(1, tabs(0, [1, 4])), (1, right)]));
    let mut bench = Bench::new(cx, layout);
    assert_eq!(bench.focused(), Some(terminal(1)));
    for (action, panel) in [
        ("panel.focus_left", 1),
        ("panel.focus_right", 2),
        ("panel.focus_down", 3),
        ("panel.focus_down", 3),
        ("panel.focus_up", 2),
        ("panel.focus_left", 1),
        ("tab.next", 4),
        ("tab.next", 1),
        ("tab.previous", 4),
        ("panel.focus_right", 2),
        ("tab.next", 2),
        ("panel.focus_left", 4),
    ] {
        bench.press(&keys(action));
        bench.assert_view_focused(terminal(panel));
    }
    // La pestaña que se ve también se guarda.
    let saved = bench
        .sent()
        .into_iter()
        .rev()
        .find_map(|command| match command {
            Command::SaveLayout { layout, .. } => Some(layout),
            _ => None,
        });
    assert_eq!(saved, Some(bench.layout()));
}

/// Lo que abre o cierra algo se hace una vez por pulsación: con la tecla apretada se
/// cerrarían todos los paneles y, al llegar al último, se abrirían programas sin parar.
#[gpui::test]
fn una_tecla_apretada_no_abre_ni_cierra_mas_de_uno(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, spec(tabs(0, [1])));
    bench.open_one();
    for (step, action) in ["terminal.new", "panel.split_right", "panel.split_down"]
        .into_iter()
        .enumerate()
    {
        bench.hold(&keys(action), 20);
        assert_eq!(bench.opens().len(), 1, "{action}");
        assert_eq!(bench.panels().len(), step + 2, "{action}");
    }
    for left in [3, 2, 1] {
        bench.hold(&keys("panel.close"), 20);
        assert_eq!(bench.panels().len(), left);
    }
    // El último deja uno nuevo, y solo uno.
    bench.sent();
    let last = bench.panels();
    bench.hold(&keys("panel.close"), 20);
    assert_eq!(bench.opens().len(), 1);
    assert_ne!(bench.panels(), last);
}

/// Moverse, en cambio, se repite.
#[gpui::test]
fn una_tecla_apretada_pasa_de_pestana_en_pestana(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, spec(tabs(0, [1, 2, 3])));
    bench.hold(&keys("tab.next"), 4);
    assert_eq!(bench.focused(), Some(terminal(3)));
}

/// Una acción se puede pedir sin tecla, como desde un menú, y también se hace una vez.
#[gpui::test]
fn una_accion_sin_tecla(cx: &mut TestAppContext) {
    let layout = spec(row([(1, tabs(0, [1])), (1, tabs(0, [2]))]));
    let mut bench = Bench::new(cx, layout);
    bench.cx.dispatch_action(ClosePanel);
    assert_eq!(bench.panels(), [terminal(2)]);
}

/// Con la tecla de otra acción de serie se hace la del usuario, y la de serie no, se
/// repitan o no.
#[gpui::test]
fn un_atajo_del_usuario_con_la_tecla_de_otro(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, spec(tabs(0, [1])));
    let default = |name: &str| {
        let entry = ACTIONS.iter().find(|entry| entry.name == name);
        entry.unwrap().keys().unwrap()
    };
    bench.settings(with_keys([
        (default("layout.editor_first"), Some("terminal.new")),
        (default("panel.split_right"), Some("terminal.new")),
        (default("terminal.new"), Some("tab.next")),
    ]));
    bench.press(&keys("layout.editor_first"));
    bench.press(&keys("panel.split_right"));
    let surface = bench.update(|shell, _, _| shell.surface());
    assert_eq!(surface, Surface::TerminalFirst);
    let panels = bench.panels();
    assert_eq!(panels.len(), 3);
    assert_eq!(bench.layout(), spec(LayoutNode::tabs(2, panels.clone())));
    bench.press(&keys("terminal.new"));
    assert_eq!(bench.layout(), spec(LayoutNode::tabs(0, panels)));
}

/// Volver a la de fábrica no cierra ningún terminal.
#[gpui::test]
fn la_de_fabrica_conserva_los_terminales(cx: &mut TestAppContext) {
    let (mut bench, id) = Bench::running(cx);
    bench.press(&keys("panel.split_right"));
    let second = bench.focused().unwrap();
    let other = bench.open_one();
    bench.press(&keys("layout.reset"));
    let agents = PanelSpec::new(PanelId::new(3), PanelKind::Agents);
    let editor = PanelSpec::new(PanelId::new(2), PanelKind::Editor);
    let expected = factory(Surface::TerminalFirst, |kind| match kind {
        PanelKind::Agents => LayoutNode::tabs(0, [agents]),
        PanelKind::Editor => LayoutNode::tabs(0, [editor]),
        _ => LayoutNode::tabs(1, [ONE, second]),
    });
    assert_eq!(bench.layout(), expected);
    bench.assert_view_focused(second);
    let sent = bench.sent();
    assert!(
        !sent
            .iter()
            .any(|command| matches!(command, Command::Close { .. } | Command::Open(_))),
        "{sent:?}"
    );
    assert_eq!([ONE, second].map(|panel| bench.id(panel)), [id, other]);
}

/// La barra de sesiones a la izquierda y ese panel, como de fábrica.
fn bar_and(panel: PanelSpec) -> LayoutSpec {
    let agents = PanelSpec::new(PanelId::new(3), PanelKind::Agents);
    let [bar, one] = [agents, panel].map(|panel| LayoutNode::tabs(0, [panel]));
    spec(row([(260, bar), (1020, one)]))
}

/// `exit` en el único terminal lo deja parado aunque al lado esté la barra de sesiones: cerrarlo
/// abriría otro. Y cerrarlo a propósito lo abre en su sitio, con el foco.
#[gpui::test]
fn el_unico_terminal_junto_a_la_barra(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, bar_and(ONE));
    let id = bench.open_one();
    bench.press("a");
    bench.wait(LONG);
    bench.tell(id, exits(ProgramExit::Code(0)));
    assert_eq!(bench.layout(), bar_and(ONE));
    assert!(bench.ended(ONE).is_some());

    bench.press(&keys("panel.close"));
    let new = terminal(4);
    assert_eq!(bench.layout(), bar_and(new));
    bench.assert_view_focused(new);
    assert_eq!(bench.opens().len(), 1);
}

/// Con los agentes delante, la barra sí se queda sola, y `exit` cierra el panel. En la otra
/// superficie, que no se ve, hay uno nuevo en su sitio, que no se abre hasta que se va a ella.
#[gpui::test]
fn con_los_agentes_delante_la_barra_se_queda_sola(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, bar_and(ONE));
    let id = bench.open_one();
    bench.press(&keys("layout.agents_first"));
    let editor = PanelSpec::new(PanelId::new(2), PanelKind::Editor);
    bench.update(|shell, window, cx| shell.close(editor, window, cx));
    bench.wait(LONG);
    bench.tell(id, exits(ProgramExit::Code(0)));
    let agents = PanelSpec::new(PanelId::new(3), PanelKind::Agents);
    assert_eq!(bench.panels(), [agents]);
    assert_eq!(bench.focused(), Some(agents));
    assert_eq!(bench.opens(), []);

    bench.press(&keys("layout.terminal_first"));
    assert_eq!(bench.layout(), bar_and(terminal(4)));
    assert_eq!(bench.opens().len(), 1);
}

/// Desde la barra de sesiones, un terminal nuevo no la tapa: va junto a otro o, si no hay ninguno,
/// a su derecha. Dividir, en cambio, parte el sitio de lo que tenga el foco.
#[gpui::test]
fn un_terminal_nuevo_no_tapa_la_barra(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, bar_and(ONE));
    let agents = PanelSpec::new(PanelId::new(3), PanelKind::Agents);
    let bar = || LayoutNode::tabs(0, [agents]);
    let id = bench.open_one();
    bench.tell(id, says(somewhere("proyecto").1));
    bench.press(&keys("panel.focus_left"));
    assert_eq!(bench.focused(), Some(agents));
    bench.press(&keys("terminal.new"));
    let beside = spec(row([(260, bar()), (1020, tabs(1, [1, 4]))]));
    assert_eq!(bench.layout(), beside);
    bench.assert_view_focused(terminal(4));
    // En la carpeta de siempre: la del terminal de al lado no la ha elegido nadie.
    assert_eq!(bench.opens()[0].cwd, None);

    let mut bench = Bench::new(cx, spec(bar()));
    bench.press(&keys("terminal.new"));
    let layout = bench.layout();
    let panels: Vec<_> = tree::shown(&layout).collect();
    assert_eq!(panels, [agents, terminal(4)]);
    bench.assert_view_focused(terminal(4));
    assert!(tree::same_shape(&layout, &bar_and(terminal(4))));

    bench.press(&keys("panel.focus_left"));
    bench.press(&keys("panel.split_down"));
    let stack = column([(1, bar()), (1, tabs(0, [5]))]);
    let split = spec(row([(1, stack), (1, tabs(0, [4]))]));
    assert!(tree::same_shape(&bench.layout(), &split));
}

/// Con dos terminales uno al lado del otro, el nuevo va detrás del que tiene el foco, sea cual sea.
#[gpui::test]
fn un_terminal_nuevo_va_junto_al_que_tiene_el_foco(cx: &mut TestAppContext) {
    let layout = spec(row([(1, tabs(0, [1])), (1, tabs(0, [2]))]));
    let mut bench = Bench::new(cx, layout);
    bench.press(&keys("panel.focus_right"));
    assert_eq!(bench.focused(), Some(terminal(2)));
    bench.press(&keys("terminal.new"));
    let second = spec(row([(1, tabs(0, [1])), (1, tabs(1, [2, 4]))]));
    assert_eq!(bench.layout(), second);
    bench.assert_view_focused(terminal(4));

    bench.press(&keys("panel.focus_left"));
    bench.press(&keys("terminal.new"));
    let both = spec(row([(1, tabs(1, [1, 5])), (1, tabs(1, [2, 4]))]));
    assert_eq!(bench.layout(), both);
}

/// Lo que no cabe se dice, y no cambia nada.
#[gpui::test]
fn si_no_cabe_otro_se_dice(cx: &mut TestAppContext) {
    let layout = spec(crate::testing::widest());
    let mut bench = Bench::new(cx, layout.clone());
    bench.opens();
    bench.press(&keys("terminal.new"));
    assert_eq!(bench.layout(), layout);
    assert_eq!(bench.opens(), []);
    let notices = bench.update(|shell, _, _| shell.notice_texts());
    assert_eq!(notices.len(), 1);
    assert!(notices[0].starts_with("No se puede, porque no cabe: "));

    // El aviso se va con el siguiente que sí cabe.
    let notices = |bench: &mut Bench| bench.update(|shell, _, _| shell.notice_texts().len());
    bench.press(&keys("panel.close"));
    assert_eq!(notices(&mut bench), 1);
    bench.press(&keys("terminal.new"));
    assert_eq!(notices(&mut bench), 0);
    // En la de fábrica van también los agentes, que tampoco caben.
    bench.press(&keys("layout.reset"));
    assert_eq!(notices(&mut bench), 1);
    let factory = preset(Surface::TerminalFirst);
    for _ in factory
        .panels()
        .filter(|panel| panel.kind != PanelKind::Terminal)
    {
        bench.press(&keys("panel.close"));
    }
    bench.press(&keys("layout.reset"));
    assert_eq!(notices(&mut bench), 0);
    assert_eq!(bench.panels().len(), LayoutSpec::MAX_PANELS);
}

/// Si el foco no está en ningún panel, cerrar no cierra ninguno, y lo demás se hace desde
/// el de delante.
#[gpui::test]
fn sin_foco_no_se_cierra_nada(cx: &mut TestAppContext) {
    let layout = spec(row([(1, tabs(0, [1])), (1, tabs(0, [2]))]));
    let mut bench = Bench::new(cx, layout.clone());
    bench.update(|shell, window, cx| {
        window.blur(cx);
        shell.close_focused(window, cx);
        assert_eq!(shell.current(), Some(&layout));
        shell.open_terminal(crate::tree::Place::Tab, window, cx);
    });
    let expected = row([(1, tabs(1, [1, 4])), (1, tabs(0, [2]))]);
    assert_eq!(bench.layout(), spec(expected));
}

/// El foco se sabe dónde está aunque la vista que lo tiene no se haya pintado todavía, como
/// al salir de detrás de una pestaña que se cierra.
#[gpui::test]
fn el_foco_de_una_vista_sin_pintar(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, spec(row([(1, tabs(0, [3])), (1, tabs(0, [1, 2]))])));
    bench.press(&keys("panel.focus_right"));
    bench.press(&keys("tab.next"));
    bench.press(&keys("tab.previous"));
    bench.assert_view_focused(ONE);
    bench.update(|shell, window, cx| {
        shell.close(ONE, window, cx);
        assert_eq!(shell.focused_panel(window, cx), Some(terminal(2)));
    });
}

// Los atajos del usuario.

pub(crate) fn with_keys<const N: usize>(entries: [(&str, Option<&str>); N]) -> Settings {
    let binding = |action: Option<&str>| {
        action.map_or(Binding::Unbound, |name| {
            Binding::Action(name.parse().unwrap())
        })
    };
    let entries = entries.into_iter();
    Settings {
        keybindings: entries
            .map(|(keys, action)| (keys.parse().unwrap(), binding(action)))
            .collect(),
        ..Settings::default()
    }
}

/// Los del usuario valen en cuanto cambia el archivo, sin reiniciar, y al quitarlos
/// vuelven los de serie.
#[gpui::test]
fn los_atajos_cambian_con_el_archivo(cx: &mut TestAppContext) {
    let (mut bench, _) = Bench::running(cx);
    let new = ACTIONS[0].keys().unwrap();
    let count = |bench: &mut Bench, press: &str| {
        let before = bench.panels().len();
        bench.press(press);
        bench.panels().len() - before
    };
    assert_eq!(count(&mut bench, "alt-n"), 0);
    bench.settings(with_keys([("alt+n", Some("terminal.new")), (new, None)]));
    assert_eq!(count(&mut bench, "alt-n"), 1);
    assert_eq!(count(&mut bench, &keys("terminal.new")), 0);
    bench.settings(Settings::default());
    assert_eq!(count(&mut bench, "alt-n"), 0);
    assert_eq!(count(&mut bench, &keys("terminal.new")), 1);
}

/// AltGr es Ctrl+Alt en Windows. Con el foco en un programa, la tecla que escribe `@` lo
/// escribe aunque el usuario tenga un atajo con ella.
#[gpui::test]
fn altgr_escribe_y_no_dispara_atajos(cx: &mut TestAppContext) {
    let (mut bench, id) = Bench::running(cx);
    bench.settings(with_keys([("ctrl+alt+2", Some("terminal.new"))]));
    let alt_gr = || {
        PlatformInput::KeyDown(KeyDownEvent {
            keystroke: Keystroke {
                key_char: Some("@".to_owned()),
                ..Keystroke::parse("ctrl-alt-2").unwrap()
            },
            is_held: false,
            prefer_character_input: true,
        })
    };
    (bench.cx).update(|window, cx| window.dispatch_event(alt_gr(), cx));
    assert_eq!(bench.panels(), [ONE]);
    // Con Ctrl y Alt de verdad no escribe nada, y sí es el atajo.
    bench.press("ctrl-alt-2");
    assert_eq!(bench.panels().len(), 2);
    bench.press(&keys("panel.close"));

    // Con el programa acabado no hay dónde escribirlo.
    bench.tell(id, exits(ProgramExit::Code(3)));
    (bench.cx).update(|window, cx| window.dispatch_event(alt_gr(), cx));
    assert_eq!(bench.panels().len(), 2);
}

/// Los atajos de serie funcionan también con el programa acabado y desde una zona vacía.
#[gpui::test]
fn los_atajos_funcionan_sin_programa(cx: &mut TestAppContext) {
    let (mut bench, id) = Bench::running(cx);
    bench.tell(id, exits(ProgramExit::Code(3)));
    bench.press(&keys("layout.agents_first"));
    let agents = PanelSpec::new(PanelId::new(3), PanelKind::Agents);
    assert_eq!(bench.focused(), Some(agents));
    bench.press(&keys("panel.focus_right"));
    assert_eq!(bench.focused(), Some(ONE));
    bench.press(&keys("terminal.new"));
    assert_eq!(bench.panels().len(), 4);
}

// Los errores.

/// Lo que no se pudo hacer en un terminal se dice una vez, y se quita al cerrarlo. De uno
/// que ya no está, o que es de otra ventana, nada.
#[gpui::test]
fn los_errores_de_un_terminal(cx: &mut TestAppContext) {
    let (mut bench, id) = Bench::running(cx);
    bench.press(&keys("terminal.new"));
    let other = bench.open_one();
    let notices = |bench: &mut Bench| bench.update(|shell, _, _| shell.notice_texts());
    let input = failed(Request::Input(other), "la cola está llena");
    bench.event(input.clone());
    bench.event(input);
    let text = format!("No se pudo escribir en {other}: la cola está llena");
    assert_eq!(notices(&mut bench), [text]);
    bench.event(failed(Request::Input(TerminalId::new(9999)), "no está"));
    bench.event(Event::Error(Error {
        request: Request::Resize(id),
        detail: "ya está cerrado".to_owned(),
        gone: true,
    }));
    assert_eq!(notices(&mut bench).len(), 1);
    bench.press(&keys("panel.close"));
    assert_eq!(notices(&mut bench), [""; 0]);
}

/// Si no se puede leer lo que se quería copiar, se dice, y se quita cuando se copia algo.
/// La vista deja de esperar ese texto.
#[gpui::test]
fn si_no_se_puede_copiar_se_dice(cx: &mut TestAppContext) {
    let (mut bench, id) = Bench::running(cx);
    let notices = |bench: &mut Bench| bench.update(|shell, _, _| shell.notice_texts());
    bench.event(failed(Request::ReadText(id), "se ha parado"));
    let text = format!("No se pudo leer el texto de {id}: se ha parado");
    assert_eq!(notices(&mut bench), [text]);
    let read = |terminal| Event::TextRead {
        terminal,
        span: TextSpan {
            from: CellPos { line: 0, col: 0 },
            to: CellPos { line: 0, col: 1 },
        },
        text: "a".to_owned(),
    };
    bench.event(read(TerminalId::new(9999)));
    assert_eq!(notices(&mut bench).len(), 1);
    bench.event(read(id));
    assert_eq!(notices(&mut bench), [""; 0]);
    // No lo había pedido la vista.
    assert!(bench.cx.read_from_clipboard().is_none());
}

/// El error de algo que ha pedido quien abre la ventana se enseña igual que los demás.
#[gpui::test]
fn avisar_desde_fuera(cx: &mut TestAppContext) {
    let (mut bench, _) = Bench::running(cx);
    let error = Error {
        request: Request::LoadSurface,
        detail: "el archivo está dañado".to_owned(),
        gone: false,
    };
    // Si llega por el núcleo no se enseña: lo ha pedido otro.
    bench.event(Event::Error(error.clone()));
    let notices = |bench: &mut Bench| bench.update(|shell, _, _| shell.notice_texts());
    assert_eq!(notices(&mut bench), [""; 0]);
    bench.update(|shell, _, cx| shell.tell(&error, cx));
    let texts = notices(&mut bench);
    assert_eq!(texts.len(), 1);
    assert!(texts[0].starts_with("No se pudo "), "{texts:?}");
    assert!(texts[0].ends_with(": el archivo está dañado"), "{texts:?}");
}

/// El aviso se quita de la ventana, y no solo de la lista, también si su terminal acaba
/// mientras se ve otra superficie.
#[gpui::test]
fn el_aviso_de_un_terminal_se_va_con_el(cx: &mut TestAppContext) {
    let layout = spec(row([(1, tabs(0, [4])), (1, tabs(0, [5]))]));
    let mut bench = Bench::new(cx, layout);
    for open in bench.opens() {
        bench.answer(&open);
    }
    bench.wait(LONG);
    let id = bench.id(terminal(4));
    bench.event(failed(Request::Input(id), "la cola está llena"));
    bench.press(&keys("layout.editor_first"));
    bench.wait(LONG);
    assert!(bench.bounds("notice-0".to_owned()).is_some());
    bench.tell(id, exits(ProgramExit::Code(0)));
    assert_eq!(bench.bounds("notice-0".to_owned()), None);
}

/// Si no se puede ver, el panel lo dice, y Intro abre otro.
#[gpui::test]
fn el_que_no_se_puede_ver_lo_dice(cx: &mut TestAppContext) {
    let (mut bench, id) = Bench::running(cx);
    bench.event(failed(Request::Watch(id), "no contesta"));
    let text = "No se puede ver el terminal: no contesta. Intro lo vuelve a abrir";
    assert_eq!(bench.ended(ONE).as_deref(), Some(text));
    bench.press("enter");
    assert_eq!(bench.closes(), [id]);
}

/// Si un fotograma no encaja, se vuelve a pedir todo, y el terminal sigue.
#[gpui::test]
fn si_un_fotograma_no_encaja_se_pide_otra_vez(cx: &mut TestAppContext) {
    let (mut bench, id) = Bench::running(cx);
    let core = stopped_core();
    bench.update(|shell, _, _| shell.set_core(Arc::clone(&core)));
    let bad = TermUpdate {
        frame: Some(Frame {
            full: false,
            ..Frame::blank(GridSize::new(3, 3).unwrap())
        }),
        ..TermUpdate::default()
    };
    // Lo que se estaba guardando se vuelve a mandar en cuanto se pueda: entre lo que se
    // tira puede estar que falló.
    bench.press(&keys("terminal.new"));
    let saves = |bench: &mut Bench| {
        let sent = bench.sent().into_iter();
        sent.filter(|command| matches!(command, Command::SaveLayout { .. }))
            .count()
    };
    assert_eq!(saves(&mut bench), 1);
    assert!(!bench.update(|shell, _, _| shell.is_listening()));
    bench.tell(id, bad);
    assert!(bench.update(|shell, _, _| shell.is_listening()));
    bench.press(&keys("layout.editor_first"));
    assert_eq!(saves(&mut bench), 1);
    bench.press(&keys("layout.terminal_first"));
    bench.press(&keys("tab.next"));
    // Llega la pantalla entera, y cómo está.
    let size = GridSize::new(80, 24).unwrap();
    let screen = titled(size, "vim");
    bench.event(Event::Opened {
        terminal: id,
        screen: screen.clone(),
    });
    let panel = bench.panel(ONE);
    let view = bench
        .cx
        .read(|cx| panel.read(cx).program.as_ref().unwrap().view.clone());
    assert_eq!(bench.cx.read(|cx| view.read(cx).frame().clone()), screen);
    bench.assert_view_focused(ONE);
    bench.wait(motion::DURATION_SLOW);
    assert_eq!(bench.title(ONE), "vim");
}

// Entrar y salir.

/// Lo que se ha movido hacia abajo lo que entra, según su curva, a los `frame` fotogramas.
fn entering(frame: usize) -> Pixels {
    let time = 16. * frame as f32 / 280.;
    px(8.) * (1. - motion::EASING_ENTER.curve()(time.min(1.)))
}

impl Bench<'_> {
    /// Dónde se ha pintado la vista de un panel.
    fn place(&mut self, panel: PanelSpec) -> Bounds<Pixels> {
        let panel = self.panel(panel);
        self.cx
            .read(|cx| panel.read(cx).last_seen())
            .expect("no se ha pintado")
            .1
    }

    /// Lo que se nota el fondo de un terminal pintado justo ahí.
    fn alpha(&mut self, place: Bounds<Pixels>) -> f32 {
        let color = self
            .cx
            .read(|cx| gpui::Hsla::from(Theme::of(cx).terminal.background));
        let quads = self.painted(place).into_iter();
        let seen = quads.filter_map(|quad| quad.background.as_solid());
        let seen = seen.filter(|one| (one.h, one.s, one.l) == (color.h, color.s, color.l));
        seen.map(|one| one.a).fold(0., f32::max)
    }

    /// Lo pintado en `place` no se ve por fuera de `inside`, con 1 px de margen por los
    /// redondeos.
    #[track_caller]
    fn assert_clipped(&mut self, place: Bounds<Pixels>, inside: Bounds<Pixels>) {
        let scale = self.cx.update(|window, _| window.scale_factor());
        let quads = self.painted(place);
        assert!(!quads.is_empty(), "no se ha pintado nada");
        let inside = inside.scale(scale);
        for quad in quads {
            let seen = quad.bounds.intersect(&quad.content_mask.bounds);
            let out = (inside.top() - seen.top()).max(seen.bottom() - inside.bottom());
            assert!(out.as_f32() <= 2., "{seen:?} se sale de {inside:?}");
        }
    }

    fn leaving(&mut self) -> Option<Bounds<Pixels>> {
        self.bounds("leaving-terminal".to_owned())
    }
}

/// El que se abre entra subiendo desde 8 px más abajo, con su curva, y mide desde el primer
/// fotograma lo que va a medir. El de al lado encoge de una vez y no se mueve.
#[gpui::test]
fn el_que_se_abre_entra_deslizandose(cx: &mut TestAppContext) {
    // Con otro debajo: en el borde de la ventana no se podría salir de su sitio.
    let layout = spec(column([(1, tabs(0, [1])), (1, tabs(0, [2]))]));
    let mut bench = Bench::new(cx, layout);
    assert_eq!(bench.focused(), Some(ONE));
    for action in ["panel.split_right", "terminal.new", "panel.split_down"] {
        let before = bench.focused().unwrap();
        bench.press(&keys(action));
        let new = bench.focused().unwrap();
        // El de una pestaña que se queda tapada no cambia.
        let beside = bench.place(before);
        let mut places = Vec::new();
        for frame in 0..30 {
            let place = bench.place(new);
            places.push((place, entering(frame)));
            // Aparece a la vez que sube.
            let expected = 1. - entering(frame) / px(8.);
            let alpha = bench.alpha(place);
            assert!(
                (alpha - expected).abs() < 0.01,
                "{action}, {frame}: {alpha}"
            );
            // Lo que está más abajo de su sitio no se ve. En el primero no se ve nada.
            if frame > 0 {
                let corner = point(place.left(), place.top() - entering(frame));
                bench.assert_clipped(place, Bounds::new(corner, place.size));
            }
            assert_eq!(bench.place(before), beside, "{action}, {frame}");
            bench.frames(1);
        }
        let (rest, _) = places[29];
        for (frame, (place, expected)) in places.into_iter().enumerate() {
            assert_eq!(place.size, rest.size, "{action}, {frame}");
            assert_eq!(place.left(), rest.left(), "{action}, {frame}");
            let moved = place.top() - rest.top();
            assert!(
                (moved - expected).abs() <= px(0.5),
                "{action}, {frame}: {moved:?}"
            );
        }
        assert_eq!(bench.frames(5), 0, "{action}");
    }
}

/// Lo que ya estaba no entra otra vez: ni al arrancar, ni al ir a otra pestaña, ni al cambiar
/// de superficie, aunque ahí haya paneles nuevos.
#[gpui::test]
fn lo_que_ya_estaba_no_entra(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, spec(tabs(0, [1, 2])));
    let rest = bench.place(ONE);
    bench.press(&keys("tab.next"));
    assert_eq!(bench.place(terminal(2)), rest);
    bench.press(&keys("layout.editor_first"));
    let there = bench.place(ONE);
    bench.frames(30);
    assert_eq!(bench.place(ONE), there);
    // Uno a medio entrar está ya en su sitio al volver.
    bench.press(&keys("layout.terminal_first"));
    bench.press(&keys("terminal.new"));
    let new = bench.focused().unwrap();
    assert_ne!(bench.place(new), rest);
    bench.press(&keys("layout.editor_first"));
    bench.press(&keys("layout.terminal_first"));
    assert_eq!(bench.place(new), rest);
}

/// El que se cierra se ve irse, con su curva, encima del que ocupa ya su sitio. Su programa se
/// ha mandado cerrar y su panel se ha soltado antes de empezar.
#[gpui::test]
fn el_que_se_cierra_se_ve_irse(cx: &mut TestAppContext) {
    // Con otro debajo: en el borde de la ventana no se podría salir de su sitio.
    let layout = spec(column([(1, tabs(0, [1])), (1, tabs(0, [2]))]));
    let mut bench = Bench::new(cx, layout);
    let id = bench.id(ONE);
    for open in bench.opens() {
        bench.answer(&open);
    }
    let whole = bench.place(ONE);
    bench.press(&keys("panel.split_right"));
    let new = bench.focused().unwrap();
    let other = bench.open_one();
    bench.frames(30);
    let place = bench.place(new);
    // Sin retener ninguno de los dos.
    let (panel, view) = {
        let panel = bench.panel(new);
        let view = bench.cx.read(|cx| panel.read(cx).last_seen().unwrap().0);
        (panel.downgrade(), view.downgrade())
    };
    bench.sent();

    bench.press(&keys("panel.close"));
    assert_eq!(bench.closes(), [other]);
    assert!(panel.upgrade().is_none(), "el panel sigue vivo");
    assert_eq!(bench.place(ONE).size, whole.size);
    bench.assert_view_focused(ONE);
    let curve = motion::EASING_EXIT.curve();
    for frame in 0..12 {
        let time = 16. * frame as f32 / 180.;
        let leaving = bench.leaving().expect("se ha ido antes");
        assert_eq!(leaving.size, place.size, "{frame}");
        let moved = leaving.top() - place.top();
        assert!(
            (moved - px(8.) * curve(time)).abs() <= px(0.5),
            "{frame}: {moved:?}"
        );
        // Sin salirse por debajo de su sitio.
        bench.assert_clipped(leaving, place);
        // Se pinta, y se va fundiendo.
        let quads = bench.painted(leaving).into_iter();
        let mut alphas = quads.filter_map(|quad| Some(quad.background.as_solid()?.a));
        let faded = |alpha: f32| (alpha - (1. - curve(time))).abs() < 0.01;
        assert!(alphas.any(faded), "{frame}");
        assert!(view.upgrade().is_some());
        bench.frames(1);
    }
    assert_eq!(bench.leaving(), None);
    assert!(view.upgrade().is_none(), "la vista sigue viva");
    assert_eq!(bench.frames(5), 0);
    assert_eq!(bench.id(ONE), id);
    assert_eq!(bench.closes(), []);
}

/// Se va desde donde estaba, también si los paneles no empiezan en la esquina de la ventana.
#[gpui::test]
fn el_que_se_cierra_se_va_desde_su_sitio(cx: &mut TestAppContext) {
    let (mut bench, _) = Bench::running(cx);
    let host = bench.host.clone();
    bench.cx.update(|_, cx| {
        host.update(cx, |host, cx| {
            host.above = px(40.);
            cx.notify();
        });
    });
    bench.press(&keys("panel.split_down"));
    bench.frames(30);
    let new = bench.focused().unwrap();
    let place = bench.place(new);
    assert!(place.top() > px(40.) + sizes::BAR_HEIGHT);
    bench.press(&keys("panel.close"));
    assert_eq!(bench.leaving(), Some(place));
}

/// Mientras se va no recibe nada: pulsar encima le da el foco al que está debajo.
#[gpui::test]
fn el_que_se_va_no_recibe_el_raton(cx: &mut TestAppContext) {
    let layout = spec(row([
        (1, tabs(0, [1])),
        (1, tabs(0, [2])),
        (1, tabs(0, [3])),
    ]));
    let mut bench = Bench::new(cx, layout);
    bench.press(&keys("panel.focus_right"));
    let at = bench.place(terminal(2)).center();
    bench.press(&keys("panel.close"));
    bench.press(&keys("panel.focus_right"));
    assert_eq!(bench.focused(), Some(terminal(3)));
    assert!(bench.leaving().is_some());
    bench.cx.simulate_mouse_move(at, None, Modifiers::none());
    bench.cx.simulate_click(at, Modifiers::none());
    bench.cx.run_until_parked();
    assert!(bench.leaving().is_some());
    bench.assert_view_focused(ONE);
}

/// Al cerrar el único que hay, se va él y entra el nuevo.
#[gpui::test]
fn el_ultimo_se_va_y_entra_otro(cx: &mut TestAppContext) {
    let (mut bench, _) = Bench::running(cx);
    let place = bench.place(ONE);
    bench.press(&keys("panel.close"));
    let new = bench.focused().unwrap();
    assert_eq!(bench.leaving().unwrap().size, place.size);
    let moved = bench.place(new).top() - place.top();
    assert_eq!(moved, px(8.));
    bench.frames(30);
    assert_eq!(bench.place(new), place);
}

/// Lo que no se veía no se ve irse, y al cambiar de superficie no queda nada a medias.
#[gpui::test]
fn lo_que_no_se_veia_no_se_va(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, spec(tabs(0, [1, 2, 3])));
    bench.press(&keys("tab.next"));
    bench.press(&keys("tab.previous"));
    bench.update(|shell, window, cx| shell.close(terminal(2), window, cx));
    assert_eq!(bench.leaving(), None);
    bench.press(&keys("panel.close"));
    assert!(bench.leaving().is_some());
    bench.press(&keys("layout.editor_first"));
    assert_eq!(bench.leaving(), None);
}

/// Del que ya había acabado se va lo que se veía de su pantalla, sin la tira de debajo.
#[gpui::test]
fn el_que_habia_acabado_tambien_se_va(cx: &mut TestAppContext) {
    let (mut bench, id) = Bench::running(cx);
    bench.press(&keys("panel.split_right"));
    bench.press(&keys("panel.focus_left"));
    bench.tell(id, exits(ProgramExit::Code(3)));
    bench.frames(30);
    let place = bench.place(ONE);
    let strip = bench.bounds("ended".to_owned()).unwrap();
    assert_eq!(place.bottom(), strip.top());
    bench.press(&keys("panel.close"));
    assert_eq!(bench.leaving(), Some(place));
}

#[gpui::test]
fn con_el_movimiento_reducido_no_entra_ni_se_va(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (mut bench, _) = Bench::running(cx);
    let place = bench.place(ONE);
    bench.press(&keys("terminal.new"));
    let new = bench.focused().unwrap();
    assert_eq!(bench.place(new), place);
    bench.press(&keys("panel.close"));
    assert_eq!(bench.leaving(), None);
    bench.assert_view_focused(ONE);
}
