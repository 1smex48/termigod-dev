//! La paleta dentro de la ventana, con un núcleo de mentira. Con un programa escribiendo
//! debajo está en `src/programs.rs`.

use gpui::{
    Bounds, Element as _, EntityInputHandler as _, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers,
    MouseButton, OperatingSystem, PlatformInfo, PlatformInput, PlatformTarget, Point, Quad,
    TestAppContext, point,
};
use tg_core::{Command, Event, ProgramExit, TermUpdate};
use tg_types::{LayoutNode, LayoutSpec, PanelId, PanelKind, PanelSpec, Surface, preset};
use tg_vt::{ColorScheme, Frame};

use super::*;
use crate::TerminalPanel;
use crate::actions::{ACTIONS, PALETTE};
use crate::terminal::tests::{Bench, LONG, ONE, exits, with_keys};
use crate::testing::{column, keys, repeat, row, spec, tabs, terminal, three};

/// Un fotograma de los tests.
const FRAME: std::time::Duration = std::time::Duration::from_millis(16);

/// Lo que se le pide a la paleta desde los tests, también desde los de otros módulos.
impl Palette {
    /// Las acciones que enseña, en orden.
    pub(crate) fn names(&self) -> Vec<&'static str> {
        self.rows.iter().map(|row| row.entry.name).collect()
    }

    fn keys(&self, name: &str) -> Option<String> {
        let row = self.rows.iter().find(|row| row.entry.name == name);
        row.expect("no sale").keys.clone()
    }

    pub(crate) fn renders(&self) -> usize {
        self.renders
    }

    pub(crate) fn query(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    /// Las que salen sin ningún atajo.
    fn without_keys(&self) -> Vec<&'static str> {
        let rows = self.rows.iter().filter(|row| row.keys.is_none());
        rows.map(|row| row.entry.name).collect()
    }
}

impl Bench<'_> {
    pub(crate) fn open_palette(&mut self) -> Entity<Palette> {
        self.press(&keys(PALETTE));
        self.release("p");
        self.palette().expect("no se ha abierto")
    }

    pub(crate) fn palette(&mut self) -> Option<Entity<Palette>> {
        self.update(|shell, _, _| shell.open_palette())
    }

    pub(crate) fn names(&mut self) -> Vec<&'static str> {
        let palette = self.palette().expect("no está abierta");
        self.cx.read(|cx| palette.read(cx).names())
    }

    fn chosen(&mut self) -> Option<&'static str> {
        let palette = self.palette().expect("no está abierta");
        let row = |palette: &Palette| Some(palette.rows.get(palette.chosen_row())?.entry.name);
        self.cx.read(|cx| row(palette.read(cx)))
    }

    /// Tres clics en medio de la ventana, donde está el terminal: selecciona una línea.
    fn select_line(&mut self) {
        let middle = self.cx.update(|window, _| window.viewport_size() / 2.);
        let position = gpui::point(middle.width, middle.height);
        (self.cx).simulate_mouse_move(position, None, Modifiers::none());
        self.cx.simulate_event(gpui::MouseDownEvent {
            position,
            button: MouseButton::Left,
            click_count: 3,
            ..Default::default()
        });
        (self.cx).simulate_mouse_up(position, MouseButton::Left, Modifiers::none());
        self.cx.run_until_parked();
    }

    /// Cambia lo escrito por `text`.
    pub(crate) fn search(&mut self, text: &str) {
        let select_all = if cfg!(target_os = "macos") {
            "cmd-a"
        } else {
            "ctrl-a"
        };
        self.press(select_all);
        self.press("backspace");
        self.cx.simulate_input(text);
        self.cx.run_until_parked();
    }

    pub(crate) fn release(&mut self, key: &str) {
        let os = self.cx.read(|cx| cx.platform_info().os);
        let keystroke = Keystroke::parse_with_os(key, os).unwrap();
        self.cx.simulate_event(KeyUpEvent { keystroke });
        self.cx.run_until_parked();
    }

    /// Una tecla, la primera vez o repetida. Devuelve si alguien se la ha quedado: si no, el
    /// sistema escribe su texto.
    pub(crate) fn takes(&mut self, key: &str, is_held: bool) -> bool {
        let os = self.cx.read(|cx| cx.platform_info().os);
        let event = PlatformInput::KeyDown(KeyDownEvent {
            keystroke: Keystroke::parse_with_os(key, os).unwrap(),
            is_held,
            prefer_character_input: false,
        });
        let result = (self.cx).update(|window, cx| window.dispatch_event(event, cx));
        self.cx.run_until_parked();
        !result.propagate
    }

    /// Repite una tecla que ya estaba apretada.
    pub(crate) fn hold_on(&mut self, key: &str) {
        for _ in 0..3 {
            self.cx.update(|window, cx| repeat(key, window, cx));
            self.cx.run_until_parked();
        }
    }

    fn click(&mut self, at: Point<Pixels>) {
        let none = Modifiers::none();
        self.cx.simulate_mouse_move(at, None, none);
        self.cx.simulate_mouse_down(at, MouseButton::Left, none);
        self.cx.simulate_mouse_up(at, MouseButton::Left, none);
        self.cx.run_until_parked();
    }

    fn find(&mut self, what: &str, name: &str) -> Bounds<Pixels> {
        let selector = format!("{what}-{name}");
        self.bounds(selector.clone()).expect(&selector)
    }

    /// Pasan `count` fotogramas. Devuelve en cuántos había algo pedido.
    pub(crate) fn frames(&mut self, count: usize) -> usize {
        let mut asked = 0;
        for _ in 0..count {
            self.cx.executor().advance_clock(FRAME);
            let waiting = self.cx.update(|window, cx| window.simulate_next_frame(cx));
            self.cx.run_until_parked();
            asked += usize::from(waiting > 0);
        }
        asked
    }

    /// Los rectángulos que se han pintado justo ahí.
    pub(crate) fn painted(&mut self, bounds: Bounds<Pixels>) -> Vec<Quad> {
        self.cx.update(|window, _| {
            let bounds = bounds.scale(window.scale_factor());
            let mut quads = window.painted_quads();
            quads.retain(|quad| {
                let (one, other) = (quad.bounds, bounds);
                let apart = [
                    one.left() - other.left(),
                    one.top() - other.top(),
                    one.right() - other.right(),
                    one.bottom() - other.bottom(),
                ];
                apart.into_iter().all(|apart| apart.as_f32().abs() <= 1.)
            });
            quads
        })
    }

    #[track_caller]
    fn assert_closed(&mut self, panel: PanelSpec) {
        assert!(self.palette().is_none(), "sigue abierta");
        self.assert_view_focused(panel);
    }
}

fn panel(id: u64, kind: PanelKind) -> PanelSpec {
    PanelSpec::new(PanelId::new(id), kind)
}

/// Se abre con su atajo, se busca, y con Intro se hace lo que se ha elegido desde el panel
/// que tenía el foco. El nuevo se queda con él.
#[gpui::test]
fn se_busca_y_se_hace(cx: &mut TestAppContext) {
    let layout = spec(row([(1, tabs(0, [1])), (1, tabs(0, [2]))]));
    let mut bench = Bench::new(cx, layout);
    bench.press(&keys("panel.focus_right"));
    bench.opens();
    let palette = bench.open_palette();
    assert!(bench.bounds("palette".to_owned()).is_some());
    bench.cx.simulate_input("ABAJO divi");
    bench.cx.run_until_parked();
    assert_eq!(bench.names(), ["panel.split_down"]);
    assert_eq!(bench.cx.read(|cx| palette.read(cx).query(cx)), "ABAJO divi");
    bench.press("enter");
    let new = bench.focused().unwrap();
    bench.assert_closed(new);
    let stack = column([(1, tabs(0, [2])), (1, LayoutNode::tabs(0, [new]))]);
    assert_eq!(bench.layout(), spec(row([(1, tabs(0, [1])), (1, stack)])));
    assert_eq!(bench.opens().len(), 1);
}

/// Salen las que se pueden hacer desde el panel que tenía el foco, y ninguna más.
#[gpui::test]
fn salen_las_que_se_pueden_hacer(cx: &mut TestAppContext) {
    const ALWAYS: [&str; 4] = [
        "terminal.new",
        "panel.close",
        "panel.split_right",
        "panel.split_down",
    ];
    let mut bench = Bench::new(cx, three(Surface::TerminalFirst));
    let id = bench.open_one();
    let expect = |bench: &mut Bench, what: &str, more: &[&str]| {
        let mut names = bench.names();
        // Cuándo sale tiene su test.
        names.retain(|name| *name != "layout.reset");
        let mut expected: Vec<_> = ALWAYS.into_iter().chain(more.iter().copied()).collect();
        // En el orden de la lista.
        expected.sort_by_key(|name| ACTIONS.iter().position(|entry| entry.name == *name));
        assert_eq!(names, expected, "{what}");
        bench.press("escape");
        bench.release("escape");
    };
    // Los agentes a la izquierda, el terminal en medio y el editor.
    bench.open_palette();
    expect(
        &mut bench,
        "en el terminal",
        &[
            "terminal.paste",
            "panel.focus_left",
            "panel.focus_right",
            "layout.agents_first",
        ],
    );
    // En una zona vacía no hay qué copiar, y se puede volver al terminal.
    bench.press(&keys("panel.focus_right"));
    bench.open_palette();
    expect(
        &mut bench,
        "en el editor",
        &[
            "panel.focus_left",
            "layout.terminal_first",
            "layout.agents_first",
        ],
    );
    // Con el programa acabado no se puede pegar. Con dos pestañas, se puede ir de una a otra.
    bench.press(&keys("panel.focus_left"));
    bench.press(&keys("terminal.new"));
    bench.press(&keys("tab.previous"));
    bench.tell(id, exits(ProgramExit::Code(3)));
    bench.open_palette();
    expect(
        &mut bench,
        "con el programa acabado",
        &[
            "tab.next",
            "tab.previous",
            "panel.focus_left",
            "panel.focus_right",
            "layout.agents_first",
        ],
    );
    // Debajo hay otro: a ese sí se puede ir.
    bench.press(&keys("panel.split_down"));
    bench.open_palette();
    expect(
        &mut bench,
        "con uno encima",
        &[
            "terminal.paste",
            "panel.focus_left",
            "panel.focus_right",
            "panel.focus_up",
            "layout.terminal_first",
            "layout.agents_first",
        ],
    );
}

/// «delante», que es lo que manda buscar el selector de pantalla principal, encuentra las otras que
/// se pueden poner delante. El editor no, porque todavía no hay: su atajo sigue, y desde él se vuelve.
#[gpui::test]
fn cambiar_lo_que_va_delante(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, three(Surface::TerminalFirst));
    let search = |bench: &mut Bench| {
        bench.open_palette();
        bench.cx.simulate_input("delante");
        bench.names()
    };
    assert_eq!(search(&mut bench), ["layout.agents_first"]);
    bench.press("enter");
    bench.release("enter");
    let surface = |bench: &mut Bench| bench.update(|shell, _, _| shell.surface());
    assert_eq!(surface(&mut bench), Surface::AgentsFirst);
    assert_eq!(search(&mut bench), ["layout.terminal_first"]);
    bench.press("escape");
    bench.release("escape");

    bench.press(&keys("layout.editor_first"));
    assert_eq!(surface(&mut bench), Surface::EditorFirst);
    let both = ["layout.terminal_first", "layout.agents_first"];
    assert_eq!(search(&mut bench), both);
}

/// Volver a la de fábrica sale si cambiaría algo. Un terminal más en una pestaña no lo cambia.
#[gpui::test]
fn con_la_de_fabrica_no_sale_volver_a_ella(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, preset(Surface::TerminalFirst));
    for (action, is_offered) in [("terminal.new", false), ("panel.split_down", true)] {
        bench.press(&keys(action));
        bench.open_palette();
        let is_there = bench.names().contains(&"layout.reset");
        assert_eq!(is_there, is_offered, "{action}");
        bench.press("escape");
        bench.release("escape");
    }
}

/// Lo que no cabe tampoco sale.
#[gpui::test]
fn no_sale_abrir_otro_si_no_cabe(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, spec(crate::testing::widest()));
    bench.open_palette();
    let names = bench.names();
    for name in ["terminal.new", "panel.split_right", "layout.reset"] {
        assert!(!names.contains(&name), "{name}");
    }
    assert!(names.contains(&"panel.close"));
    // Un nombre que no sale por eso no parece que no exista.
    bench.search("dividir");
    assert_eq!(bench.names(), [""; 0]);
    assert_eq!(bench.chosen(), None);
    bench.press("enter");
    assert!(bench.palette().is_some(), "sin nada elegido no se cierra");
}

/// Con las flechas se va de una a otra, y de la última a la primera. Al escribir se vuelve a
/// la primera.
#[gpui::test]
fn las_flechas(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, spec(tabs(0, [1])));
    bench.open_palette();
    let names = bench.names();
    assert!(names.len() > 3);
    assert_eq!(bench.chosen(), Some(names[0]));
    for expected in names[1..].iter().chain(&names[..2]) {
        bench.press("down");
        assert_eq!(bench.chosen(), Some(*expected));
    }
    for expected in [names[0], names[names.len() - 1], names[names.len() - 2]] {
        bench.press("up");
        assert_eq!(bench.chosen(), Some(expected));
    }
    bench.search("dividir");
    let found = bench.names();
    assert!(found.len() > 1);
    assert_eq!(bench.chosen(), Some(found[0]));
    bench.press("down");
    assert_eq!(bench.chosen(), Some(found[1]));
    // Si la elegida sigue saliendo, también se empieza otra vez.
    bench.cx.simulate_input(" a");
    bench.cx.run_until_parked();
    assert_eq!(bench.chosen(), Some(found[0]));
}

/// La elegida se ve siempre, aunque la lista no quepa.
#[gpui::test]
fn la_lista_sigue_a_la_elegida(cx: &mut TestAppContext) {
    let stack = column([(1, tabs(0, [1, 2])), (1, tabs(0, [4]))]);
    let layout = spec(row([(1, stack), (1, tabs(0, [3]))]));
    let mut bench = Bench::new(cx, layout);
    bench.open_palette();
    let names = bench.names();
    assert!(names.len() as f32 > ROWS, "caben todas: {}", names.len());
    let palette = bench.bounds("palette".to_owned()).unwrap();
    let is_seen = |bench: &mut Bench, name: &str| {
        let row = bench.find("action", name);
        row.top() >= palette.top() + sizes::CONTROL && row.bottom() <= palette.bottom()
    };
    let last = names[names.len() - 1];
    assert!(is_seen(&mut bench, names[0]) && !is_seen(&mut bench, last));
    bench.press("up");
    assert_eq!(bench.chosen(), Some(last));
    assert!(is_seen(&mut bench, last) && !is_seen(&mut bench, names[0]));
    // Al buscar se vuelve arriba.
    bench.search("p");
    let first = bench.names()[0];
    assert!(is_seen(&mut bench, first));

    // En una ventana pequeña caben menos, y la paleta no se sale de ella.
    bench.search("");
    bench.cx.simulate_resize(gpui::size(px(300.), px(200.)));
    bench.press("up");
    let palette = bench.bounds("palette".to_owned()).unwrap();
    assert!(
        palette.bottom() <= px(200.) && palette.right() < px(300.),
        "{palette:?}"
    );
    let row = bench.find("action", last);
    assert!(row.bottom() <= palette.bottom() && row.top() > palette.top());
    // Desde abajo, al buscar algo que tampoco cabe entero, se ve la primera.
    bench.cx.simulate_input("a");
    bench.cx.run_until_parked();
    assert!(bench.names().len() > 4);
    let first = bench.names()[0];
    let first = bench.find("action", first);
    let palette = bench.bounds("palette".to_owned()).unwrap();
    assert!(
        first.top() >= palette.top() + sizes::CONTROL,
        "{first:?} {palette:?}"
    );
}

/// Todas las formas de cerrarla sin elegir nada, y el foco vuelve al terminal.
#[gpui::test]
fn se_cierra_sin_hacer_nada(cx: &mut TestAppContext) {
    let layout = spec(row([(1, tabs(0, [1])), (1, tabs(0, [2]))]));
    let mut bench = Bench::new(cx, layout.clone());
    bench.press(&keys("panel.focus_right"));
    bench.sent();
    let ways: [fn(&mut Bench); 4] = [
        |bench| bench.press("escape"),
        // Con algo escrito, también de una vez.
        |bench| {
            bench.search("di");
            bench.press("escape");
        },
        |bench| bench.press(&keys(PALETTE)),
        |bench| bench.click(point(px(20.), px(600.))),
    ];
    for (index, close) in ways.into_iter().enumerate() {
        bench.open_palette();
        assert_eq!(bench.focused(), Some(terminal(2)), "{index}");
        close(&mut bench);
        bench.assert_closed(terminal(2));
        bench.release("escape");
        bench.release(&keys(PALETTE));
    }
    assert_eq!(bench.layout(), layout);
    assert_eq!(bench.sent(), []);
}

/// Con el ratón: pasar por encima no elige, pulsar en el campo o entre las filas no cierra
/// ni le quita el foco, y pulsar una fila la hace.
#[gpui::test]
fn con_el_raton(cx: &mut TestAppContext) {
    let (mut bench, _) = Bench::running(cx);
    let palette = bench.open_palette();
    let whole = bench.bounds("palette".to_owned()).unwrap();
    let row = bench.find("action", "panel.split_right");
    bench
        .cx
        .simulate_mouse_move(row.center(), None, Modifiers::none());
    assert_eq!(bench.chosen(), Some("terminal.new"));
    let edge = point(whole.left() + px(2.), row.center().y);
    let field = point(whole.center().x, whole.top() + px(16.));
    for at in [edge, field] {
        bench.click(at);
        assert!(bench.palette().is_some());
        let focused = (bench.cx).update(|window, cx| palette.focus_handle(cx).is_focused(window));
        assert!(focused, "{at:?}");
    }
    bench.click(row.center());
    let new = bench.focused().unwrap();
    assert_ne!(new, ONE);
    bench.assert_closed(new);
    let halves = row_of(ONE, new);
    assert_eq!(bench.layout(), halves);
}

fn row_of(one: PanelSpec, other: PanelSpec) -> LayoutSpec {
    spec(row(
        [one, other].map(|panel| (1, LayoutNode::tabs(0, [panel])))
    ))
}

/// Lo de debajo no se entera del ratón: ni al arrastrar un borde ni al pulsar una pestaña. Ya
/// cerrada, sí, aunque todavía se esté yendo. La rueda está en `src/programs.rs`.
#[gpui::test]
fn lo_de_debajo_no_recibe_el_raton(cx: &mut TestAppContext) {
    let layout = spec(row([(1, tabs(0, [1, 2])), (1, tabs(0, [3]))]));
    let mut bench = Bench::new(cx, layout.clone());
    let edge = bench.bounds("tab-3".to_owned()).unwrap().left();
    let drag = |bench: &mut Bench| {
        let none = Modifiers::none();
        // Por debajo de la paleta: más arriba le daría a una fila.
        let at = |by: f32| point(edge + px(by), px(900.));
        bench.cx.simulate_mouse_move(at(0.), None, none);
        (bench.cx).simulate_mouse_down(at(0.), MouseButton::Left, none);
        for step in 1..=10 {
            let to = at(10. * step as f32);
            (bench.cx).simulate_mouse_move(to, MouseButton::Left, none);
        }
        (bench.cx).simulate_mouse_up(at(100.), MouseButton::Left, none);
        bench.cx.run_until_parked();
    };
    let tab = |bench: &mut Bench| {
        let tab = bench.bounds("tab-2".to_owned()).unwrap();
        bench.click(tab.center());
    };
    for press in [&drag as &dyn Fn(&mut Bench), &tab] {
        bench.open_palette();
        press(&mut bench);
        assert_eq!(bench.layout(), layout);
        bench.assert_closed(ONE);
    }
    assert!(bench.bounds("palette".to_owned()).is_some(), "ya se ha ido");
    tab(&mut bench);
    let other = bench.layout();
    assert_ne!(other, layout);
    drag(&mut bench);
    assert_ne!(bench.layout(), other);
}

/// Ninguna tecla sale de la paleta: Tab no cambia el foco, y las que la abren o la cierran no
/// siguen contando mientras estén apretadas.
#[gpui::test]
fn las_teclas_no_salen_de_ella(cx: &mut TestAppContext) {
    let (mut bench, _) = Bench::running(cx);
    bench.press(&keys(PALETTE));
    let palette = bench.palette().unwrap();
    // Se suelta antes Ctrl, y la letra se sigue repitiendo.
    bench.hold_on("p");
    bench.hold_on(&keys(PALETTE));
    let query = |bench: &mut Bench| bench.cx.read(|cx| palette.read(cx).query(cx));
    assert_eq!(query(&mut bench), "");
    assert_eq!(bench.palette().as_ref(), Some(&palette));
    bench.release("p");
    bench.cx.simulate_input("p");
    bench.cx.run_until_parked();
    assert_eq!(query(&mut bench), "p");

    // Lo que atiende la paleta no lo ve nadie más. Lo que se escribe sigue, y lo da el sistema.
    bench.search("no hay ninguna");
    for key in ["up", "down", "tab", "shift-tab", "enter"] {
        assert!(bench.takes(key, false), "{key}");
        assert!(bench.palette().is_some(), "{key}");
    }
    assert!(!bench.takes("a", false));

    // Cerrada con su atajo, en el terminal tampoco se escribe lo que queda de la tecla.
    bench.press(&keys(PALETTE));
    assert!(bench.takes("p", true));
    assert!(bench.palette().is_none());
    // Con otra ya no cuenta, ni con la misma pulsada de nuevo.
    assert!(!bench.takes("a", true));
    assert!(!bench.takes("p", true));

    // Con Escape y con Intro, igual.
    bench.release("p");
    bench.open_palette();
    assert!(bench.takes("escape", false));
    assert!(bench.palette().is_none());
    assert!(bench.takes("escape", true));
    bench.release("escape");
    bench.open_palette();
    bench.search("poner agentes");
    assert!(bench.takes("enter", false));
    let surface = bench.update(|shell, _, _| shell.surface());
    assert_eq!(surface, Surface::AgentsFirst);
    assert!(bench.takes("enter", true));
    bench.release("enter");
    assert!(!bench.takes("enter", true));
}

/// Donde GPUI sí dice que una tecla se repite, la misma pulsada otra vez vale, aunque no se
/// haya sabido que se soltaba: macOS no lo dice de las que van con Cmd.
#[gpui::test]
fn la_misma_tecla_otra_vez(cx: &mut TestAppContext) {
    cx.set_platform_info(PlatformInfo {
        os: OperatingSystem::Windows,
        target: PlatformTarget::Native,
    });
    let (mut bench, _) = Bench::running(cx);
    bench.press(&keys(PALETTE));
    assert!(bench.palette().is_some());
    assert!(!bench.takes("p", false), "no se escribe");
}

/// En X11, GPUI no dice que una tecla se repite: cuenta como la misma hasta que se suelta. Con
/// su atajo apretado no se abre y se cierra sin parar, y el Intro que elige no sigue.
#[gpui::test]
fn sin_saber_si_una_tecla_se_repite(cx: &mut TestAppContext) {
    cx.set_platform_info(PlatformInfo {
        os: OperatingSystem::Linux,
        target: PlatformTarget::Native,
    });
    let (mut bench, id) = Bench::running(cx);
    let open = keys(PALETTE);
    for _ in 0..4 {
        bench.press(&open);
        assert!(bench.palette().is_some());
    }
    bench.release("p");
    bench.press(&open);
    assert!(bench.palette().is_none());
    bench.release("p");

    // Con el programa acabado, el Intro lo volvería a abrir.
    bench.tell(id, exits(ProgramExit::Code(3)));
    bench.select_line();
    bench.press(&open);
    bench.release("p");
    bench.search("copiar");
    bench.press("enter");
    bench.press("enter");
    assert_eq!(bench.id(ONE), id);
    bench.release("enter");
    bench.press("enter");
    assert_ne!(bench.id(ONE), id);
}

/// Cada atajo de serie de la ventana hace con la paleta abierta lo mismo que sin ella, y la
/// cierra. También los que el campo del kit usa para otra cosa, como seleccionar lo escrito.
#[gpui::test]
fn todos_los_atajos_valen_con_ella_abierta(cx: &mut TestAppContext) {
    // Desde la pestaña de en medio del panel de en medio, todas cambian algo.
    let middle = column([
        (1, tabs(0, [2])),
        (1, tabs(1, [3, 4, 5])),
        (1, tabs(0, [6])),
    ]);
    let layout = spec(row([(1, tabs(0, [1])), (1, middle), (1, tabs(0, [7]))]));
    let state = |bench: &mut Bench| {
        let surface = bench.update(|shell, _, _| shell.surface());
        (surface, bench.layout(), bench.focused())
    };
    for entry in ACTIONS {
        // Los de las sesiones, que aquí no hay, tienen su test (`shell::sessions`).
        let is_session = entry.name.starts_with("session.");
        if entry.by_view || entry.name == PALETTE || is_session {
            continue;
        }
        let name = entry.name;
        let mut after = Vec::new();
        for query in [None, Some("ir al")] {
            let mut bench = Bench::new(cx, layout.clone());
            bench.press(&keys("panel.focus_right"));
            bench.press(&keys("panel.focus_down"));
            let before = state(&mut bench);
            assert_eq!(before.2, Some(terminal(4)));
            if let Some(query) = query {
                bench.open_palette();
                bench.cx.simulate_input(query);
                bench.cx.run_until_parked();
            }
            bench.press(&keys(name));
            assert!(
                bench.palette().is_none(),
                "{name}, con {query:?}: sigue abierta"
            );
            let now = state(&mut bench);
            assert_ne!(now, before, "{name}: no cambia nada");
            after.push(now);
            // Con muchas ventanas a la vez, cada una tarda más.
            bench.cx.update(|window, _| window.remove_window());
        }
        assert_eq!(after[0], after[1], "{name}");
    }
}

/// Los que el usuario ha cambiado o quitado, también: la tecla de uno quitado es del campo.
#[gpui::test]
fn los_atajos_del_usuario_con_ella_abierta(cx: &mut TestAppContext) {
    let layout = spec(row([(1, tabs(0, [1])), (1, tabs(0, [2]))]));
    let mut bench = Bench::new(cx, layout);
    let entry = |name: &str| ACTIONS.iter().find(|entry| entry.name == name).unwrap();
    // Lo que el campo hace con cada una: seleccionar todo, y desde el cursor en adelante.
    let (all, gone) = if cfg!(target_os = "macos") {
        ("super+a", "tab.next")
    } else {
        ("ctrl+a", "panel.focus_right")
    };
    let typed = |combo: &str| combo.replace("super", "cmd").replace('+', "-");
    bench.settings(with_keys([
        (all, Some("panel.split_down")),
        (entry(gone).keys().unwrap(), None),
    ]));
    // El que ha quitado: se escribe encima de lo que ha seleccionado.
    let palette = bench.open_palette();
    bench.cx.simulate_input("dividir");
    bench.press("home");
    bench.press(&keys(gone));
    assert!(bench.palette().is_some());
    bench.cx.simulate_input("x");
    bench.cx.run_until_parked();
    let query = bench.cx.read(|cx| palette.read(cx).query(cx));
    assert!(
        query.starts_with('x') && query.len() < "xdividir".len(),
        "{query}"
    );
    // El que ha puesto, aunque el campo use esa tecla. Apretada, se hace una vez.
    bench.hold(&typed(all), 3);
    assert!(bench.palette().is_none());
    assert_eq!(bench.panels().len(), 3);
    bench.release("a");
    // También si es el de la propia paleta: no se abre y se cierra sin parar.
    bench.settings(with_keys([(all, Some(PALETTE))]));
    bench.hold(&typed(all), 3);
    assert!(bench.palette().is_some());
    bench.release("a");
    bench.press(&typed(all));
    assert!(bench.palette().is_none());
}

/// Los atajos valen también con la paleta abierta: la cierran, y se hace lo de siempre.
#[gpui::test]
fn un_atajo_con_la_paleta_abierta(cx: &mut TestAppContext) {
    let (mut bench, _) = Bench::running(cx);
    bench.open_palette();
    bench.press(&keys("panel.split_right"));
    let new = bench.focused().unwrap();
    bench.assert_closed(new);
    assert_eq!(bench.layout(), row_of(ONE, new));
    bench.open_palette();
    bench.press(&keys("layout.editor_first"));
    assert!(bench.palette().is_none());
    let surface = bench.update(|shell, _, _| shell.surface());
    assert_eq!(surface, Surface::EditorFirst);
    // Copiar es cosa del terminal, que ahora no tiene el foco: no hace nada.
    bench.open_palette();
    bench.press(&keys("terminal.copy"));
    assert!(bench.palette().is_some());
}

/// El atajo que se ve es el que vale: el de serie, el que pone el usuario, y ninguno si lo
/// ha quitado.
#[gpui::test]
fn cada_una_con_su_atajo(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, spec(row([(1, tabs(0, [1, 3])), (1, tabs(0, [2]))])));
    let palette = bench.open_palette();
    let shown = |bench: &mut Bench, name: &str| bench.cx.read(|cx| palette.read(cx).keys(name));
    let mac = cfg!(target_os = "macos");
    for (name, other, on_mac) in [
        ("terminal.new", "Ctrl+Mayús+T", "⌘T"),
        ("panel.split_down", "Ctrl+Mayús+A", "⇧⌘D"),
        ("panel.focus_right", "Alt+Mayús+→", "⌥⌘→"),
        ("tab.next", "Ctrl+Mayús+AvPág", "⇧⌘→"),
        ("layout.agents_first", "Ctrl+Mayús+F3", "⌘3"),
    ] {
        let expected = if mac { on_mac } else { other };
        assert_eq!(shown(&mut bench, name).as_deref(), Some(expected), "{name}");
    }
    let default = |name: &str| {
        let entry = ACTIONS.iter().find(|entry| entry.name == name);
        entry.unwrap().keys().unwrap()
    };
    bench.settings(with_keys([
        ("ctrl+alt+f9", Some("terminal.new")),
        (default("panel.split_down"), None),
        // La de otra, que se queda sin ninguna.
        (default("panel.split_right"), Some("tab.next")),
    ]));
    let new = if mac { "⌃⌥F9" } else { "Ctrl+Alt+F9" };
    assert_eq!(shown(&mut bench, "terminal.new").as_deref(), Some(new));
    assert_eq!(shown(&mut bench, "panel.split_down"), None);
    assert_eq!(shown(&mut bench, "panel.split_right"), None);
    let next = if mac { "⌘D" } else { "Ctrl+Mayús+D" };
    assert_eq!(shown(&mut bench, "tab.next").as_deref(), Some(next));
}

/// Un lector de pantalla sabe qué es cada fila, cómo se llama y si es la elegida.
#[gpui::test]
fn cada_fila_dice_lo_que_es(cx: &mut TestAppContext) {
    let (mut bench, _) = Bench::running(cx);
    let palette = bench.open_palette();
    for (index, is_chosen) in [(0, true), (1, false)] {
        bench.cx.update(|window, cx| {
            palette.update(cx, |palette, cx| {
                let row = &palette.rows[index];
                let element = palette.row(row, is_chosen, window, cx);
                assert_eq!(element.a11y_role(), Some(Role::ListBoxOption));
                // El tipo es de `accesskit`, que aquí no se nombra: lo decide la llamada.
                let mut node = Default::default();
                element.write_a11y_info(&mut node);
                assert_eq!(node.label(), Some(row.entry.title));
                assert_eq!(node.is_selected(), Some(is_chosen));
                assert_eq!(node.keyboard_shortcut(), row.keys.as_deref());
                assert!(row.keys.is_some());
            });
        });
    }
}

/// Mientras está abierta pasan cosas, y cuentan: si el terminal que tenía el foco se cierra
/// solo, se hace desde su heredero, y a él vuelve.
#[gpui::test]
fn el_panel_se_cierra_debajo(cx: &mut TestAppContext) {
    let layout = spec(row([(1, tabs(0, [1])), (1, tabs(0, [2]))]));
    let mut bench = Bench::new(cx, layout);
    let opens = bench.opens();
    for open in &opens {
        bench.answer(open);
    }
    let first = bench.id(ONE);
    bench.wait(LONG);
    bench.open_palette();
    assert!(bench.names().contains(&"panel.focus_right"));
    // Se elige una que deja de salir: la elegida es la primera, y se ve que lo es.
    bench.press("down down");
    while bench.chosen() != Some("panel.focus_right") {
        bench.press("down");
    }
    bench.press("down");
    bench.press("up");
    bench.frames(20);
    bench.tell(first, exits(ProgramExit::Code(0)));
    assert_eq!(bench.panels(), [terminal(2)]);
    assert!(!bench.names().contains(&"panel.focus_right"));
    assert_eq!(bench.chosen(), Some("terminal.new"));
    let row = bench.find("choice", "terminal.new");
    let fill = bench.cx.read(|cx| Theme::of(cx).accent.fill.into());
    let painted = bench.painted(row);
    assert!(painted.iter().any(|quad| quad.background == fill));
    // La paleta sigue teniendo el teclado.
    bench.cx.simulate_input("nuevo");
    bench.cx.run_until_parked();
    assert_eq!(bench.names(), ["terminal.new"]);
    bench.press("escape");
    bench.assert_closed(terminal(2));
}

/// Si el terminal se vuelve a abrir debajo, el foco es para el nuevo; y si todavía no se ha
/// abierto, para él en cuanto lo haga.
#[gpui::test]
fn el_terminal_cambia_debajo(cx: &mut TestAppContext) {
    let two = terminal(2);
    let mut bench = Bench::new(cx, spec(row([(1, tabs(0, [1])), (1, tabs(0, [2]))])));
    let opens = bench.opens();
    for open in &opens {
        bench.answer(open);
    }
    let id = bench.id(two);
    bench.press(&keys("panel.focus_right"));
    bench.open_palette();
    assert!(bench.names().contains(&"terminal.paste"));
    bench.tell(id, exits(ProgramExit::Code(3)));
    assert!(!bench.names().contains(&"terminal.paste"));
    let panel = bench.panel(two);
    bench
        .cx
        .update(|_, cx| panel.update(cx, TerminalPanel::restart));
    bench.cx.run_until_parked();
    assert_ne!(bench.id(two), id);
    bench.press("escape");
    bench.assert_closed(two);

    // Se abre antes de que quepa.
    bench.release("escape");
    bench.cx.simulate_resize(gpui::size(px(300.), px(20.)));
    bench.press(&keys("terminal.new"));
    let new = bench.focused().unwrap();
    bench.open_palette();
    assert!(!bench.names().contains(&"terminal.copy"), "no hay de dónde");
    bench.cx.simulate_resize(gpui::size(px(900.), px(600.)));
    bench.cx.run_until_parked();
    bench.press("escape");
    bench.assert_closed(new);
}

/// Si quien abre la ventana cambia de superficie con ella abierta, se sigue desde el panel de
/// delante de la que se ve.
#[gpui::test]
fn cambiar_de_superficie_desde_fuera(cx: &mut TestAppContext) {
    let (mut bench, _) = Bench::running(cx);
    bench.open_palette();
    bench.update(|shell, window, cx| shell.show(Surface::EditorFirst, window, cx));
    let editor = panel(2, PanelKind::Editor);
    assert_eq!(bench.focused(), Some(editor));
    assert!(!bench.names().contains(&"terminal.copy"));
    bench.press("escape");
    assert!(bench.palette().is_none());
    assert_eq!(bench.focused(), Some(editor));
}

/// Si cambia lo de debajo con la paleta quieta, las filas siguen llevando su atajo: en cuanto
/// se ha pintado lo nuevo, ella se pinta otra vez, y solo una.
#[gpui::test]
fn los_atajos_siguen_si_cambia_lo_de_debajo(cx: &mut TestAppContext) {
    type Change = fn(&mut Bench);
    // Con movimiento, la salida de un panel la repinta, y no se vería.
    cx.update(|cx| cx.set_reduce_motion(true));
    let changes: [(&str, Change); 3] = [
        ("acaba solo", |bench| {
            let id = bench.id(ONE);
            bench.tell(id, exits(ProgramExit::Code(0)));
        }),
        ("se vuelve a abrir", |bench| {
            let panel = bench.panel(ONE);
            (bench.cx).update(|_, cx| panel.update(cx, TerminalPanel::restart));
            bench.cx.run_until_parked();
        }),
        ("otra superficie", |bench| {
            bench.update(|shell, window, cx| shell.show(Surface::EditorFirst, window, cx));
        }),
    ];
    for (what, change) in changes {
        let mut bench = Bench::new(cx, spec(tabs(0, [1, 2])));
        bench.open_one();
        // La otra pestaña, abierta también: si no, la primera no se cerraría sola.
        bench.press(&keys("tab.next"));
        bench.open_one();
        bench.press(&keys("tab.previous"));
        bench.wait(LONG);
        let palette = bench.open_palette();
        // El cursor del campo parpadea unos segundos y se para.
        bench.frames(400);
        let look = |bench: &mut Bench| {
            let look = |palette: &Palette| (palette.renders(), palette.without_keys());
            bench.cx.read(|cx| look(palette.read(cx)))
        };
        assert_eq!(look(&mut bench).1, [""; 0], "{what}");
        change(&mut bench);
        let (before, _) = look(&mut bench);
        bench.frames(5);
        let (after, without) = look(&mut bench);
        assert_eq!((after - before, without), (1, vec![]), "{what}");
    }
    // En una ventana en la que no cabe nada tampoco pide uno tras otro.
    let mut bench = Bench::new(cx, spec(tabs(0, [1, 2])));
    bench.cx.simulate_resize(gpui::size(px(1.), px(1.)));
    bench.press(&keys("terminal.new"));
    bench.open_palette();
    bench.frames(400);
    assert_eq!(bench.frames(5), 0);
}

/// Un acento que se compone, como hacen los métodos de entrada: mientras tanto ya se busca,
/// y al acabar queda lo que tiene que quedar.
#[gpui::test]
fn con_un_metodo_de_entrada(cx: &mut TestAppContext) {
    let (mut bench, _) = Bench::running(cx);
    let palette = bench.open_palette();
    bench.cx.simulate_input("volver a la disposici");
    let input = bench.cx.read(|cx| palette.read(cx).input.clone());
    bench.cx.update(|window, cx| {
        input.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, "´", None, window, cx);
        });
    });
    bench.cx.run_until_parked();
    assert!(bench.palette().is_some());
    bench.cx.update(|window, cx| {
        input.update(cx, |input, cx| {
            input.replace_text_in_range(None, "ó", window, cx);
        });
    });
    bench.cx.simulate_input("n");
    bench.cx.run_until_parked();
    let query = bench.cx.read(|cx| palette.read(cx).query(cx));
    assert_eq!(query, "volver a la disposición");
    assert_eq!(bench.names(), ["layout.reset"]);
}

/// Abierta y quieta no se pinta; y con un terminal escribiendo debajo, tampoco.
#[gpui::test]
fn quieta_no_se_pinta(cx: &mut TestAppContext) {
    let (mut bench, id) = Bench::running(cx);
    let palette = bench.open_palette();
    let renders = |bench: &mut Bench| bench.cx.read(|cx| palette.read(cx).renders());
    // El cursor del campo parpadea unos segundos y se para.
    bench.frames(400);
    let before = renders(&mut bench);
    assert_eq!(bench.frames(400), 0);
    assert_eq!(renders(&mut bench), before);

    let size = {
        let panel = bench.panel(ONE);
        bench.cx.read(|cx| panel.read(cx).screen(cx).unwrap().size)
    };
    let view = {
        let panel = bench.panel(ONE);
        bench.cx.read(|cx| panel.read(cx).last_seen().unwrap().0)
    };
    let drawn = |bench: &mut Bench| bench.cx.read(|cx| view.read(cx).renders());
    let first = drawn(&mut bench);
    for step in 0..50 {
        let mut frame = Frame::blank(size);
        frame.cursor.x = step;
        bench.tell(
            id,
            TermUpdate {
                frame: Some(frame),
                ..TermUpdate::default()
            },
        );
        bench.frames(1);
    }
    assert!(drawn(&mut bench) - first >= 49, "no escribe");
    assert_eq!(renders(&mut bench), before, "se repinta con el terminal");
    bench.cx.simulate_input("cerrar");
    bench.cx.run_until_parked();
    assert_eq!(bench.names(), ["panel.close"]);
}

/// Entra bajando un poco y se va subiendo, cada cosa con su curva y su duración, y lo de
/// debajo no se vuelve a pintar por eso.
#[gpui::test]
fn entra_y_se_va_con_su_curva(cx: &mut TestAppContext) {
    let (mut bench, _) = Bench::running(cx);
    let below = {
        let panel = bench.panel(ONE);
        bench.cx.read(|cx| panel.read(cx).last_seen().unwrap().0)
    };
    let drawn = |bench: &mut Bench| bench.cx.read(|cx| below.read(cx).renders());
    let top = |bench: &mut Bench| Some(bench.bounds("palette".to_owned())?.top());
    let rest = sizes::BAR_HEIGHT * 2.;
    bench.open_palette();
    let before = drawn(&mut bench);
    let (enter, exit) = (motion::EASING_ENTER.curve(), motion::EASING_EXIT.curve());
    for frame in 0..=14 {
        let time = 16. * frame as f32 / 180.;
        let expected = rest - px(4.) * (1. - enter(time.min(1.)));
        let now = top(&mut bench).unwrap();
        assert!((now - expected).abs() <= px(0.5), "{frame}: {now:?}");
        // Aparece a la vez que baja.
        let whole = bench.bounds("palette".to_owned()).unwrap();
        let color = bench.cx.read(|cx| Hsla::from(Theme::of(cx).surface.panel));
        let quads = bench.painted(whole).into_iter();
        let seen = quads.filter_map(|quad| quad.background.as_solid());
        let seen = seen.filter(|one| (one.h, one.s, one.l) == (color.h, color.s, color.l));
        let alpha = seen.map(|one| one.a).fold(0., f32::max);
        assert!(
            (alpha - enter(time.min(1.))).abs() < 0.01,
            "{frame}: {alpha}"
        );
        bench.frames(1);
    }
    assert_eq!(drawn(&mut bench), before);
    bench.search("dividir");
    let size = bench.bounds("palette".to_owned()).unwrap().size;
    bench.press("escape");
    // Se ha pintado al recuperar el foco, y ya está.
    let before = drawn(&mut bench);
    for frame in 0..8 {
        let time = 16. * frame as f32 / 120.;
        let expected = rest - px(4.) * exit(time);
        let now = top(&mut bench).expect("se ha ido antes");
        assert!((now - expected).abs() <= px(0.5), "{frame}: {now:?}");
        // Con lo que tenía.
        assert_eq!(bench.bounds("palette".to_owned()).unwrap().size, size);
        bench.find("action", "panel.split_down");
        // El foco ya ha vuelto.
        bench.assert_closed(ONE);
        bench.frames(1);
    }
    assert_eq!(top(&mut bench), None);
    assert_eq!(drawn(&mut bench), before);
}

#[gpui::test]
fn con_el_movimiento_reducido_no_se_mueve(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (mut bench, _) = Bench::running(cx);
    bench.open_palette();
    let palette = bench.bounds("palette".to_owned()).unwrap();
    assert_eq!(palette.top(), sizes::BAR_HEIGHT * 2.);
    bench.press("down");
    let choice = bench.find("choice", "terminal.paste");
    let color = bench.cx.read(|cx| Theme::of(cx).accent.fill.into());
    let painted = bench.painted(choice);
    assert!(painted.iter().any(|quad| quad.background == color));
    // Uno lo pide el campo al ponerse.
    bench.frames(1);
    assert_eq!(bench.frames(5), 0);
    bench.press("escape");
    assert_eq!(bench.bounds("palette".to_owned()), None);
}

/// La elegida lleva el relleno granate y la barra; la que tiene el ratón encima, el fondo de
/// siempre; y las medidas son las de las listas. En los dos modos.
#[gpui::test]
fn los_colores_y_las_medidas(cx: &mut TestAppContext) {
    let (mut bench, _) = Bench::running(cx);
    bench.open_palette();
    bench.press("down");
    let hovered = bench.find("action", "panel.split_right");
    (bench.cx).simulate_mouse_move(hovered.center(), None, Modifiers::none());
    bench.frames(20);
    let hovered = bench.find("action", "panel.split_right");
    for (choice, scheme) in [
        (tg_settings::Theme::Light, ColorScheme::Light),
        (tg_settings::Theme::Dark, ColorScheme::Dark),
    ] {
        let settings = tg_settings::AppearanceSettings {
            theme: choice,
            ..Default::default()
        };
        bench.cx.update(|_, cx| tg_ui::set_appearance(settings, cx));
        bench.cx.run_until_parked();
        let theme = Theme::for_scheme(scheme);
        let whole = bench.bounds("palette".to_owned()).unwrap();
        assert_eq!(whole.size.width, WIDTH);
        let painted = bench.painted(whole);
        // Con las esquinas redondas, GPUI pinta el fondo y el borde por separado.
        let panel = theme.surface.panel.into();
        assert!(painted.iter().any(|quad| quad.background == panel));
        let border = theme.border.separator.into();
        assert!(painted.iter().any(|quad| quad.border_color == border));

        let chosen = bench.find("choice", "terminal.paste");
        assert_eq!(chosen.size.height, sizes::ROW_HEIGHT);
        let painted = bench.painted(chosen);
        let fill = |quad: &Quad| quad.background == theme.accent.fill.into();
        let bar = |quad: &Quad| {
            quad.border_color == theme.accent.line.into()
                && quad.border_widths.left.as_f32() == 2. * f32::from(sizes::INDICATOR)
                && quad.border_widths.right.as_f32() == 0.
        };
        assert!(
            painted.iter().any(fill) && painted.iter().any(bar),
            "{painted:?}"
        );
        let other = bench.find("choice", "terminal.new");
        let painted = bench.painted(other);
        assert!(
            !painted.iter().any(fill) && !painted.iter().any(bar),
            "{painted:?}"
        );

        let painted = bench.painted(hovered);
        let hover = |quad: &Quad| quad.background == theme.surface.hover.into();
        assert!(painted.iter().any(hover), "{painted:?}");
        assert!(!bench.painted(chosen).iter().any(hover));
    }
}

/// Pasar el ratón por una fila la enciende en 120 ms.
#[gpui::test]
fn el_raton_enciende_la_fila(cx: &mut TestAppContext) {
    let (mut bench, _) = Bench::running(cx);
    bench.open_palette();
    // El cursor del campo pide los suyos hasta que se para.
    bench.frames(400);
    let row = bench.find("action", "panel.close");
    (bench.cx).simulate_mouse_move(row.center(), None, Modifiers::none());
    assert_eq!(bench.frames(20), 8);
}

/// La elección pasa de una fila a otra encendiéndose, en 180 ms.
#[gpui::test]
fn la_eleccion_se_enciende(cx: &mut TestAppContext) {
    let (mut bench, _) = Bench::running(cx);
    bench.open_palette();
    bench.frames(20);
    let fill = bench.cx.read(|cx| Hsla::from(Theme::of(cx).accent.fill));
    let lit = |bench: &mut Bench, name: &str| {
        let row = bench.find("choice", name);
        let quads = bench.painted(row).into_iter();
        let seen = quads.filter_map(|quad| quad.background.as_solid());
        let seen = seen.filter(|color| (color.h, color.s, color.l) == (fill.h, fill.s, fill.l));
        seen.map(|color| color.a).fold(0., f32::max)
    };
    assert_eq!(lit(&mut bench, "terminal.new"), 1.);
    bench.press("down");
    let curve = motion::EASING_MOVE.curve();
    for frame in 0..13 {
        let expected = curve((16. * frame as f32 / 180.).min(1.));
        let (out, on) = (
            lit(&mut bench, "terminal.new"),
            lit(&mut bench, "terminal.paste"),
        );
        assert!((on - expected).abs() < 0.02, "{frame}: {on} {expected}");
        assert!((out - (1. - expected)).abs() < 0.02, "{frame}: {out}");
        bench.frames(1);
    }
    // Al buscar no se enciende nada: la primera lo está ya.
    bench.search("pe");
    assert_eq!(bench.chosen(), Some("terminal.paste"));
    assert_eq!(lit(&mut bench, "terminal.paste"), 1.);
}

/// Copiar sale solo si hay algo seleccionado, aunque el programa haya acabado. Lo que hace,
/// con un programa, está en `src/programs.rs`.
#[gpui::test]
fn copiar_sale_si_hay_algo_seleccionado(cx: &mut TestAppContext) {
    let (mut bench, id) = Bench::running(cx);
    let offers = |bench: &mut Bench| {
        bench.open_palette();
        let offers = bench.names().contains(&"terminal.copy");
        bench.press("escape");
        bench.release("escape");
        offers
    };
    assert!(!offers(&mut bench));
    bench.select_line();
    assert!(offers(&mut bench));
    // Abrirla y cerrarla no quita lo seleccionado, y que acabe el programa, tampoco.
    bench.tell(id, exits(ProgramExit::Code(3)));
    assert!(offers(&mut bench));
}

/// Lo mandado es lo de siempre: abrir la paleta no le dice nada a nadie.
#[gpui::test]
fn abrirla_no_manda_nada(cx: &mut TestAppContext) {
    let (mut bench, _) = Bench::running(cx);
    bench.sent();
    bench.open_palette();
    bench.press("down down up");
    bench.press("escape");
    assert_eq!(bench.sent(), [] as [Command; 0]);
}

/// Sin las disposiciones leídas no se abre.
#[gpui::test]
fn sin_paneles_no_se_abre(cx: &mut TestAppContext) {
    let (mut bench, _) = Bench::running(cx);
    let (shell, _) = bench.cx.update(|window, cx| {
        let shell = cx.new(|cx| {
            Shell::with_sender(
                |_| {},
                Surface::TerminalFirst,
                crate::Panels::new(),
                window,
                cx,
            )
        });
        shell.update(cx, |shell, cx| shell.toggle_palette(window, cx));
        (shell, ())
    });
    let open = bench
        .cx
        .update(|_, cx| shell.update(cx, |shell, _| shell.open_palette()));
    assert!(open.is_none());
    bench.event(Event::Stopped);
}
