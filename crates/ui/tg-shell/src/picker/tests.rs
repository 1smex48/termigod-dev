//! El selector en una ventana de mentira, con el ratón y el teclado de los tests de GPUI.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AppContext as _, Bounds, Element as _, Entity, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers,
    Point, Quad, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, size,
};
use gpui_component::Root;
use tg_settings::Theme as Scheme;
use tg_vt::ColorScheme;

use super::*;
use crate::search::finds;
use crate::terminal::tests::with_keys;
use crate::testing::{column, keys, review, row, session, spec, tabs, three};

type Chosen = Rc<RefCell<Vec<Surface>>>;

/// Un fotograma de los tests.
const FRAME: Duration = Duration::from_millis(16);
/// La ventana de serie.
const WINDOW: (f32, f32) = (1280., 800.);

/// Lo de dentro, con los textos subrayados: el subrayado es lo que GPUI enseña de un texto, y lleva
/// su color.
struct Underlined(Entity<SurfacePicker>);

impl Render for Underlined {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().underline().child(self.0.clone())
    }
}

struct Bench<'a> {
    picker: Entity<SurfacePicker>,
    chosen: Chosen,
    cx: &'a mut VisualTestContext,
}

impl<'a> Bench<'a> {
    /// Con la primera señalada y sin nada del usuario.
    fn new(cx: &'a mut TestAppContext) -> Self {
        let keys = Keybindings::default();
        Self::with(cx, Surface::TerminalFirst, HashMap::new(), &keys)
    }

    fn with(
        cx: &'a mut TestAppContext,
        current: Surface,
        saved: HashMap<Surface, LayoutSpec>,
        keybindings: &Keybindings,
    ) -> Self {
        cx.update(tg_ui::init);
        let chosen = Chosen::default();
        let mut made = None;
        // Dentro de la raíz del kit, como en la app: Tab y Mayús+Tab son cosa suya.
        let (_, cx) = cx.add_window_view(|window, cx| {
            let log = Rc::clone(&chosen);
            let choose = move |surface, _: &mut Window, _: &mut App| log.borrow_mut().push(surface);
            let picker =
                cx.new(|cx| SurfacePicker::new(current, saved, keybindings, choose, window, cx));
            made = Some(picker.clone());
            Root::new(cx.new(|_| Underlined(picker)), window, cx)
        });
        let mut bench = Self {
            picker: made.unwrap(),
            chosen,
            cx,
        };
        bench.resize(WINDOW);
        bench
    }

    fn resize(&mut self, (width, height): (f32, f32)) {
        self.cx.simulate_resize(size(px(width), px(height)));
        self.cx.run_until_parked();
    }

    /// Cuál está señalada.
    fn marked(&mut self) -> Option<usize> {
        let picker = self.picker.clone();
        self.cx.update(|window, cx| {
            let mut cards = picker.read(cx).cards.iter();
            cards.position(|card| card.focus.is_focused(window))
        })
    }

    fn chosen(&self) -> Vec<Surface> {
        self.chosen.borrow().clone()
    }

    fn down(&mut self, key: &'static str, is_held: bool) {
        self.cx.simulate_event(KeyDownEvent {
            keystroke: Keystroke::parse(key).unwrap(),
            is_held,
            prefer_character_input: false,
        });
    }

    fn up(&mut self, key: &'static str) {
        let keystroke = Keystroke::parse(key).unwrap();
        self.cx.simulate_event(KeyUpEvent { keystroke });
    }

    fn press(&mut self, key: &'static str) {
        self.down(key, false);
        self.up(key);
    }

    fn click(&mut self, at: Point<Pixels>) {
        self.cx.simulate_click(at, Modifiers::none());
    }

    fn bounds(&mut self, selector: &str) -> Bounds<Pixels> {
        let found = self.cx.debug_bounds(selector.to_owned().leak());
        found.unwrap_or_else(|| panic!("no está «{selector}»"))
    }

    /// Pasan `count` fotogramas. Devuelve en cuántos había algo pedido.
    fn frames(&mut self, count: usize) -> usize {
        let mut asked = 0;
        for _ in 0..count {
            self.cx.executor().advance_clock(FRAME);
            let waiting = self.cx.update(|window, cx| window.simulate_next_frame(cx));
            self.cx.run_until_parked();
            asked += usize::from(waiting > 0);
        }
        asked
    }

    fn renders(&mut self) -> usize {
        self.picker.read_with(self.cx, |picker, _| picker.renders)
    }

    /// Los rectángulos que se han pintado justo ahí.
    fn painted(&mut self, selector: &str) -> Vec<Quad> {
        let bounds = self.bounds(selector);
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

    /// De qué color son los renglones de dentro de algo, de arriba abajo. Los seguidos del mismo
    /// cuentan como uno.
    fn text_colors(&mut self, selector: &str) -> Vec<Hsla> {
        let around = self.bounds(selector);
        self.cx.update(|window, _| {
            let around = around.scale(window.scale_factor());
            let mut lines = window.painted_underlines();
            lines.retain(|line| around.contains(&line.bounds.center()));
            lines.sort_by(|one, other| {
                one.bounds
                    .top()
                    .as_f32()
                    .total_cmp(&other.bounds.top().as_f32())
            });
            let mut colors: Vec<_> = lines.iter().map(|line| line.color).collect();
            colors.dedup();
            colors
        })
    }

    /// Lo encendido que está el anillo de cada una, de 0 a 1.
    fn rings(&mut self) -> [f32; 2] {
        [0, 1].map(|at| {
            let quads = self.painted(&format!("ring-{at}")).into_iter();
            quads.map(|quad| quad.border_color.a).fold(0., f32::max)
        })
    }

    fn how_to_change(&mut self) -> String {
        let picker = &self.picker;
        picker.read_with(self.cx, |picker, _| picker.how_to_change().to_string())
    }
}

/// Las flechas van a la de al lado sin dar la vuelta, y Tab, que es de la raíz, la da.
#[gpui::test]
fn las_flechas_y_tab(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    assert_eq!(bench.marked(), Some(0));
    for (key, marked) in [
        ("left", 0),
        ("right", 1),
        ("right", 1),
        ("left", 0),
        ("down", 1),
        ("up", 0),
        ("tab", 1),
        ("tab", 0),
        ("shift-tab", 1),
        // Con otra tecla es otra cosa.
        ("alt-left", 1),
        ("escape", 1),
        ("a", 1),
    ] {
        bench.press(key);
        assert_eq!(bench.marked(), Some(marked), "{key}");
    }
    assert_eq!(bench.chosen(), []);
}

/// Se elige al soltar la tecla, y una sola vez: así no le llega a un agente que esté esperando un
/// permiso.
#[gpui::test]
fn intro_y_espacio_eligen_al_soltarlos(cx: &mut TestAppContext) {
    for key in ["enter", "space"] {
        let cx = &mut TestAppContext::build(cx.dispatcher.clone(), None);
        let mut bench = Bench::new(cx);
        // Con la que se ha abierto la app, que sigue apretada.
        bench.down(key, true);
        bench.down(key, true);
        bench.up(key);
        assert_eq!(bench.chosen(), [], "{key}");

        bench.press("right");
        bench.down(key, false);
        bench.down(key, true);
        assert_eq!(bench.chosen(), [], "{key}");
        bench.up(key);
        assert_eq!(bench.chosen(), [Surface::AgentsFirst], "{key}");
        bench.press("left");
        bench.press(key);
        assert_eq!(bench.chosen(), [Surface::AgentsFirst], "{key}");
    }
}

/// Un clic elige. En la que no se puede y en el fondo no hace nada, tampoco llevarse el foco.
#[gpui::test]
fn el_raton(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    bench.press("right");
    let later = bench.bounds("later").center();
    for at in [point(px(5.), px(5.)), later] {
        bench.click(at);
        assert_eq!((bench.marked(), bench.chosen()), (Some(1), vec![]));
    }
    // Pasar por encima no cambia la señalada.
    let first = bench.bounds("offer-0").center();
    (bench.cx).simulate_mouse_move(first, None, Modifiers::none());
    assert_eq!(bench.marked(), Some(1));
    bench.click(first);
    bench.click(first);
    assert_eq!(bench.chosen(), [Surface::TerminalFirst]);
}

/// Sale señalada la que se veía, y si es el editor, la primera. Ya encendida: no entra nada.
#[gpui::test]
fn sale_senalada_la_que_se_veia(cx: &mut TestAppContext) {
    for (current, marked) in [
        (Surface::TerminalFirst, 0),
        (Surface::AgentsFirst, 1),
        (Surface::EditorFirst, 0),
    ] {
        let cx = &mut TestAppContext::build(cx.dispatcher.clone(), None);
        let keys = Keybindings::default();
        let mut bench = Bench::with(cx, current, HashMap::new(), &keys);
        assert_eq!(bench.marked(), Some(marked), "{current:?}");
        let mut rings = [0., 0.];
        rings[marked] = 1.;
        assert_eq!(bench.rings(), rings, "{current:?}");
    }
}

/// Lo que dice el pie es verdad: el atajo es el que vale, y lo que manda buscar encuentra las
/// acciones que ponen delante cada una de las que se ofrecen.
#[gpui::test]
fn dice_como_se_cambia_despues(cx: &mut TestAppContext) {
    let default = keys("palette.open").replace("cmd", "super");
    let default = default.replace('-', "+");
    let palette = Some("palette.open");
    let (usual, other) = if cfg!(target_os = "macos") {
        ("⇧⌘P", "⌃⇧K")
    } else {
        ("Ctrl+Mayús+P", "Ctrl+Mayús+K")
    };
    let with = |keys: &str| format!("Para cambiarlo después, pulsa {keys} y busca «delante».");
    let without = "Para cambiarlo después, busca «delante» en la paleta de acciones.";
    let removed = with_keys([(&*default, None)]).keybindings;
    let changed = with_keys([(&*default, None), ("ctrl+shift+k", palette)]).keybindings;
    for (keys, said) in [
        (Keybindings::default(), with(usual)),
        (removed, without.to_owned()),
        (changed, with(other)),
    ] {
        let cx = &mut TestAppContext::build(cx.dispatcher.clone(), None);
        let mut bench = Bench::with(cx, Surface::TerminalFirst, HashMap::new(), &keys);
        assert_eq!(bench.how_to_change(), said);
    }

    let found = ACTIONS.iter().filter(|entry| finds("delante", entry.title));
    let found: Vec<_> = found.map(|entry| entry.name).collect();
    for name in ["layout.terminal_first", "layout.agents_first"] {
        assert!(found.contains(&name), "{found:?}");
    }
}

/// Cada dibujo reparte el sitio como la disposición que se va a ver: la guardada, si la hay, y si
/// no la de fábrica.
#[gpui::test]
fn los_dibujos_son_lo_que_se_va_a_ver(cx: &mut TestAppContext) {
    /// La parte del dibujo que le toca a cada panel a la vista: dónde empieza y dónde acaba.
    fn areas(node: &LayoutNode, area: [f32; 4], found: &mut Vec<(PanelSpec, [f32; 4])>) {
        let [left, top, right, bottom] = area;
        match node {
            LayoutNode::Tabs(tabs) => found.push((tabs.panels[tabs.active], area)),
            LayoutNode::Split(split) => {
                let total = split.total_weight() as f32;
                let mut from = 0.;
                for child in &split.children {
                    let to = from + f32::from(child.weight) / total;
                    let across = |at: f32| left + (right - left) * at;
                    let down = |at: f32| top + (bottom - top) * at;
                    let own = match split.axis {
                        Axis::Horizontal => [across(from), top, across(to), bottom],
                        Axis::Vertical => [left, down(from), right, down(to)],
                    };
                    areas(&child.node, own, found);
                    from = to;
                }
            }
        }
    }
    // Uno tapado por otra pestaña no se dibuja, y una sesión es un terminal más.
    let sessions = LayoutNode::tabs(1, [session(8, 7), session(9, 8)]);
    let mine = spec(row([
        (1, column([(3, tabs(0, [1])), (2, sessions)])),
        (2, tabs(1, [4, 5])),
    ]));
    let factory = Surface::ALL.map(preset);
    let [terminal, _, agents] = &factory;
    for (saved, drawn) in [
        (vec![], [terminal, agents]),
        (
            vec![(Surface::AgentsFirst, mine.clone())],
            [terminal, &mine],
        ),
        (
            vec![(Surface::TerminalFirst, three(Surface::TerminalFirst))],
            [&three(Surface::TerminalFirst), agents],
        ),
    ] {
        let cx = &mut TestAppContext::build(cx.dispatcher.clone(), None);
        let keys = Keybindings::default();
        let saved = saved.into_iter().collect();
        let mut bench = Bench::with(cx, Surface::TerminalFirst, saved, &keys);
        let [_, editor, _] = &factory;
        for (at, layout) in [drawn[0], drawn[1], editor].into_iter().enumerate() {
            let mut found = Vec::new();
            areas(layout.root(), [0., 0., 1., 1.], &mut found);
            let zones: Vec<_> = found
                .iter()
                .map(|(panel, _)| bench.bounds(&format!("sketch-{at}-{}", panel.id.get())))
                .collect();
            let whole = zones.iter().copied().reduce(|one, other| one.union(&other));
            let whole = whole.unwrap();
            let shape = whole.size.width / whole.size.height;
            assert!((shape - SHAPE).abs() < 0.02, "{shape}");
            for (zone, (panel, [left, top, right, bottom])) in zones.iter().zip(&found) {
                let expected = [
                    whole.left() + whole.size.width * *left,
                    whole.top() + whole.size.height * *top,
                    whole.left() + whole.size.width * *right,
                    whole.top() + whole.size.height * *bottom,
                ];
                let seen = [zone.left(), zone.top(), zone.right(), zone.bottom()];
                // La línea que las separa mide un píxel, y es de una de las dos.
                let near = |(one, other): (Pixels, Pixels)| (one - other).abs() <= px(1.1);
                let is_there = seen.into_iter().zip(expected).all(near);
                assert!(is_there, "{at} {panel:?}: {seen:?} {expected:?}");
            }
        }
    }
}

/// Lo que lleva cada zona: renglones, y en la barra, una sesión elegida. La del editor y la de una
/// revisión están vacías en una disposición guardada, como se van a ver. En la apagada, todo a
/// medias.
#[gpui::test]
fn lo_que_hay_en_cada_zona(cx: &mut TestAppContext) {
    let first = Surface::TerminalFirst;
    let keys = Keybindings::default();
    let reviewed = LayoutNode::tabs(0, [review(4, 7)]);
    let mine = spec(column([(1, three(first).into_root()), (1, reviewed)]));
    let mut bench = Bench::with(cx, first, [(first, mine)].into(), &keys);
    let (line, chosen) = bench.cx.read(|cx| {
        let theme = Theme::of(cx);
        (theme.text.tertiary, theme.accent.fill)
    });
    for (selector, tone, count, seen) in [
        ("sketch-0-1", line, 3, 1.),
        ("sketch-0-2", line, 0, 1.),
        ("sketch-0-4", line, 0, 1.),
        ("sketch-2-2", line, 6, OFF),
        ("sketch-0-3", chosen, 1, 1.),
        ("sketch-2-3", chosen, 1, OFF),
    ] {
        let zone = bench.bounds(selector);
        let found = bench.cx.update(|window, _| {
            let zone = zone.scale(window.scale_factor());
            let color = Hsla::from(tone).opacity(seen);
            let quads = window.painted_quads().into_iter();
            let quads = quads.filter(|quad| {
                quad.background == color.into() && zone.contains(&quad.bounds.center())
            });
            // Con las esquinas redondas, cada uno son varios: se cuentan los sitios.
            let places = quads.map(|quad| quad.bounds.center().y.as_f32() as i32);
            places.collect::<HashSet<_>>().len()
        });
        assert_eq!(found, count, "{selector}");
    }
}

/// Lo que oye un lector de pantalla: la pregunta y cómo se cambia después, dos botones de dos, y el
/// editor, que es solo un texto.
#[gpui::test]
fn lo_que_oye_un_lector(cx: &mut TestAppContext) {
    let bench = Bench::new(cx);
    let picker = bench.picker.clone();
    bench.cx.update(|_, cx| {
        picker.update(cx, |picker, cx| {
            let whole = picker.whole();
            assert_eq!(whole.a11y_role(), Some(Role::Group));
            // El tipo es de `accesskit`, que aquí no se nombra: lo decide la llamada.
            let mut node = Default::default();
            whole.write_a11y_info(&mut node);
            assert_eq!(node.label(), Some("¿Qué quieres tener delante?"));
            assert_eq!(node.description(), Some(&*picker.how_to_change()));
            for (at, title) in ["El terminal delante", "Los agentes delante"]
                .into_iter()
                .enumerate()
            {
                let button = picker.button(at, 0., cx);
                assert_eq!(button.a11y_role(), Some(Role::Button));
                let mut node = Default::default();
                button.write_a11y_info(&mut node);
                assert_eq!(node.label(), Some(title));
                assert_eq!(node.description(), Some(OFFERS[at].about));
                let set = (node.position_in_set(), node.size_of_set());
                assert_eq!(set, (Some(at + 1), Some(2)));
            }
            let later = later(cx);
            assert_eq!(later.a11y_role(), Some(Role::Label));
            let mut node = Default::default();
            later.write_a11y_info(&mut node);
            let said = "El editor delante. Todavía no se puede elegir: llegará con el editor.";
            assert_eq!(node.value(), Some(said));
        });
    });
}

/// Quieto no se pinta nada, y lo que se mueve acaba: el anillo en 180 ms y el ratón en 120.
#[gpui::test]
fn quieto_no_se_pinta(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    bench.frames(1);
    let before = bench.renders();
    assert_eq!(bench.frames(60), 0);
    for x in [2., 6., 9.] {
        let at = point(px(x), px(2.));
        (bench.cx).simulate_mouse_move(at, None, Modifiers::none());
    }
    assert_eq!(bench.frames(20), 0);
    assert_eq!(bench.renders(), before);

    bench.press("right");
    let half = {
        bench.frames(4);
        bench.rings()
    };
    assert!(
        half.iter().all(|lit| (0.05..0.95).contains(lit)),
        "{half:?}"
    );
    // Los que caben en 180 ms: 12, contando los cuatro de antes.
    assert_eq!(bench.frames(40), 8);
    assert_eq!(bench.rings(), [0., 1.]);
    let first = bench.bounds("offer-0").center();
    (bench.cx).simulate_mouse_move(first, None, Modifiers::none());
    assert_eq!(bench.frames(40), 8);
}

/// Con el movimiento reducido, todo está en su sitio desde el principio.
#[gpui::test]
fn con_el_movimiento_reducido(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let mut bench = Bench::new(cx);
    bench.frames(1);
    bench.press("right");
    assert_eq!(bench.rings(), [0., 1.]);
    assert_eq!(bench.frames(10), 0);
}

/// Los colores salen del tema, en los dos modos, y la apagada se distingue sin mirar el dibujo.
#[gpui::test]
fn los_colores(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    let second = bench.bounds("offer-1").center();
    (bench.cx).simulate_mouse_move(second, None, Modifiers::none());
    bench.frames(20);
    for (choice, scheme) in [
        (Scheme::Light, ColorScheme::Light),
        (Scheme::Dark, ColorScheme::Dark),
    ] {
        let settings = tg_settings::AppearanceSettings {
            theme: choice,
            ..Default::default()
        };
        bench.cx.update(|_, cx| tg_ui::set_appearance(settings, cx));
        bench.cx.run_until_parked();
        let theme = Theme::for_scheme(scheme);
        let ground = |bench: &mut Bench, selector: &str, tone: Tone| {
            let mut quads = bench.painted(selector).into_iter();
            quads.any(|quad| quad.background == tone.into())
        };
        let edge = |bench: &mut Bench, selector: &str, tone: Tone| {
            let mut quads = bench.painted(selector).into_iter();
            quads.any(|quad| quad.border_color == tone.into())
        };
        assert!(ground(&mut bench, "picker", theme.surface.base));
        assert!(ground(&mut bench, "offer-0", theme.surface.panel));
        assert!(ground(&mut bench, "offer-1", theme.surface.hover));
        assert!(!ground(&mut bench, "later", theme.surface.panel));
        for at in 0..OFFERS.len() {
            // El dibujo es una ventana: lleva su fondo, y no el de la tarjeta.
            let selector = format!("sketch-{at}");
            assert!(ground(&mut bench, &selector, theme.surface.base));
        }
        let [first, second] = [theme.text.primary, theme.text.secondary].map(Hsla::from);
        assert_eq!(bench.text_colors("offer-0"), [first, second]);
        assert_eq!(bench.text_colors("later"), [second]);
        // El título y, al pie, cómo se cambia después.
        let all = bench.text_colors("column");
        assert_eq!((all.first(), all.last()), (Some(&first), Some(&second)));
        for (selector, tone) in [
            ("offer-0", theme.border.control),
            ("offer-1", theme.border.control),
            ("later", theme.border.separator),
            ("ring-0", theme.focus.ring),
        ] {
            assert!(edge(&mut bench, selector, tone), "{selector}");
        }
    }
}

/// Las tres miden lo mismo, sin pasar de su ancho, y en la ventana más pequeña cabe todo.
#[gpui::test]
fn cabe_en_la_ventana_mas_pequena(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    for (window, card) in [
        (WINDOW, 280.),
        ((1920., 1080.), 280.),
        ((640., 480.), 186.6),
    ] {
        bench.resize(window);
        let column = bench.bounds("column");
        assert!(column.size.height <= px(window.1), "{column:?}");
        assert!((column.center().y - px(window.1 / 2.)).abs() <= px(1.));
        let cards = ["offer-0", "offer-1", "later"].map(|selector| bench.bounds(selector));
        for one in &cards {
            assert!((one.size.width - px(card)).abs() < px(0.5), "{one:?}");
            assert_eq!(one.size.height, cards[0].size.height);
            assert_eq!(one.top(), cards[0].top());
        }
        assert!((cards[1].center().x - px(window.0 / 2.)).abs() <= px(1.));
    }
    // Donde no cabe se ve desde arriba, y con la rueda se llega al final.
    bench.resize((640., 200.));
    assert_eq!(bench.bounds("column").top(), px(0.));
    bench.cx.simulate_event(ScrollEvent {
        position: point(px(320.), px(100.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-2000.))),
        ..Default::default()
    });
    let column = bench.bounds("column");
    assert!(column.top() < px(0.), "{column:?}");
    assert!((column.bottom() - px(200.)).abs() <= px(1.), "{column:?}");
}
