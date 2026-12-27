use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    Bounds, Entity, FocusHandle, Focusable, Hsla, KeyBinding, KeyDownEvent, OperatingSystem,
    Pixels, PlatformInfo, PlatformTarget, TestAppContext, UTF16Selection, actions, div, point, px,
    size,
};
use gpui_component::input::Copy;
use tg_core::{ProgramExit, TermUpdate};
use tg_settings::Settings;
use tg_ui::Theme;
use tg_vt::{ColorScheme, Frame, Key, KeyAction, Modes, PhysicalKey};

use super::*;
use crate::paint::Order;
use crate::testing::{Bench, Fonts, cells, partial, screen, settings};

/// Una pantalla de 20 por 4 con el cursor en la columna 5 de la segunda fila, encima de
/// una «c» y con más texto detrás.
fn prompt() -> Frame {
    let mut frame = screen(20, 4, &[cells("hola"), cells("mundocruel")]);
    frame.cursor.visible = true;
    (frame.cursor.x, frame.cursor.y) = (5, 1);
    frame
}

/// Con el teclado español de Windows y una pantalla escrita.
fn open(cx: &mut TestAppContext) -> Bench {
    let mut bench = Bench::new(cx, prompt());
    bench.use_spanish_keyboard();
    bench
}

/// La tecla, lo que escribe y si se pulsa, se repite o se suelta.
fn sent(bench: &mut Bench) -> Vec<(Key, String, KeyAction)> {
    let keys = bench.keys().into_iter();
    keys.map(|key| (key.key, key.text.unwrap_or_default(), key.action))
        .collect()
}

fn pressed(key: Key, text: &str) -> (Key, String, KeyAction) {
    (key, text.to_owned(), KeyAction::Press)
}

fn compose(bench: &mut Bench, text: &str, caret: Option<usize>) {
    let selected = caret.map(|caret| caret..caret);
    bench.ime(|ime, window, cx| {
        ime.replace_and_mark_text_in_range(None, text, selected, window, cx);
    });
}

fn commit(bench: &mut Bench, text: &str) {
    bench.ime(|ime, window, cx| ime.replace_text_in_range(None, text, window, cx));
}

/// Los caracteres que se pintan encima de lo demás, sin repetir la pantalla: los del
/// cursor o los de la composición.
fn on_top(bench: &mut Bench) -> String {
    let (_, top) = bench.orders();
    let chars = top.iter().filter_map(|order| match order {
        Order::Glyph { glyph, .. } => char::from_u32(glyph.0),
        _ => None,
    });
    chars.collect()
}

/// Los rectángulos que van encima, con su color.
fn quads(bench: &mut Bench) -> Vec<(Bounds<Pixels>, Hsla)> {
    let (_, top) = bench.orders();
    let quads = top.iter().filter_map(|order| match order {
        Order::Quad { bounds, color } => Some((*bounds, *color)),
        _ => None,
    });
    quads.collect()
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds {
        origin: point(px(x), px(y)),
        size: size(px(width), px(height)),
    }
}

use Key::{Char, Unidentified};

/// Por dónde llega cada clase de tecla, y que se manda una sola vez.
#[gpui::test]
fn cada_tecla_se_manda_una_vez(cx: &mut TestAppContext) {
    let mut bench = open(cx);
    // La tecla, lo que escribe, lo que da el sistema si nadie se la queda, lo que se
    // manda y si se la queda la vista.
    type Row<'a> = (&'a str, &'a str, &'a [&'a str], &'a [(Key, &'a str)], bool);
    let rows: &[Row] = &[
        ("a", "a", &["a"], &[(Char('a'), "a")], false),
        ("shift-a", "A", &["A"], &[(Char('a'), "A")], false),
        ("ñ", "ñ", &["ñ"], &[(Char('ñ'), "ñ")], false),
        ("Ç", "Ç", &["Ç"], &[(Char('ç'), "Ç")], false),
        ("space", " ", &[" "], &[(Char(' '), " ")], false),
        ("ctrl-alt-2", "@", &["@"], &[(Char('2'), "@")], false),
        ("ctrl-alt-e", "€", &["€"], &[(Char('e'), "€")], false),
        // Una muerta, y con la letra.
        ("´", "´", &[], &[], false),
        ("a", "á", &["á"], &[(Char('a'), "á")], false),
        // Una muerta con una letra con la que no combina.
        ("`", "`", &[], &[], false),
        (
            "x",
            "`x",
            &["`", "x"],
            &[(Unidentified, "`"), (Char('x'), "x")],
            false,
        ),
        // AltGr y 4 es muerta: `~` sale con Espacio, o delante de lo que venga.
        ("ctrl-alt-4", "~", &[], &[], false),
        ("space", "~", &["~"], &[(Char(' '), "~")], false),
        ("ctrl-alt-4", "~", &[], &[], false),
        (
            "ctrl-alt-e",
            "~€",
            &["~", "€"],
            &[(Unidentified, "~"), (Char('e'), "€")],
            false,
        ),
        // Y con una que no escribe.
        ("´", "´", &[], &[], false),
        (
            "enter",
            "´\r",
            &["´"],
            &[(Unidentified, "´"), (Key::Enter, "")],
            false,
        ),
        ("enter", "", &[], &[(Key::Enter, "")], true),
        ("shift-enter", "", &[], &[(Key::Enter, "")], true),
        ("tab", "", &[], &[(Key::Tab, "")], true),
        ("shift-tab", "", &[], &[(Key::Tab, "")], true),
        ("escape", "", &[], &[(Key::Escape, "")], true),
        ("backspace", "", &[], &[(Key::Backspace, "")], true),
        ("ctrl-c", "", &[], &[(Char('c'), "c")], true),
        ("ctrl--", "", &[], &[(Char('-'), "-")], true),
        ("alt-a", "a", &["a"], &[(Char('a'), "a")], true),
        // Lo que no es para el programa.
        ("cmd-a", "", &[], &[], false),
        ("alt-f4", "", &[], &[], false),
    ];
    for &(keys, typed, gives, expected, handled) in rows {
        assert_eq!(bench.press(keys, typed, gives), handled, "{keys}");
        let expected: Vec<_> = expected
            .iter()
            .map(|&(key, text)| pressed(key, text))
            .collect();
        assert_eq!(sent(&mut bench), expected, "{keys} que escribe {typed:?}");
    }
}

/// Con Alt y tres cifras del teclado numérico, Windows compone un carácter y lo da al
/// soltar Alt, pero solo si nadie se queda las cifras. Las de la fila son del programa.
#[gpui::test]
fn alt_y_el_teclado_numerico_escriben_un_caracter(cx: &mut TestAppContext) {
    let mut bench = open(cx);
    for keys in ["alt-1", "alt-2", "alt-6"] {
        assert!(!bench.press(keys, "", &[]), "{keys}");
        assert!(!bench.release(keys), "{keys}");
    }
    assert_eq!(sent(&mut bench), []);
    commit(&mut bench, "~");
    assert_eq!(sent(&mut bench), [pressed(Unidentified, "~")]);

    assert!(bench.press("alt-1", "1", &["1"]));
    assert_eq!(sent(&mut bench), [pressed(Char('1'), "1")]);
}

/// Lo mismo que [`cada_tecla_se_manda_una_vez`], pero con el `InputHandler` que tiene
/// puesto la ventana y no con uno del test.
#[gpui::test]
fn la_ventana_escribe_en_la_vista(cx: &mut TestAppContext) {
    let mut bench = open(cx);
    bench.cx.simulate_input("ñu 1");
    let expected = ["ñ", "u", " ", "1"].map(|text| {
        let key = text.chars().next().unwrap();
        pressed(Char(key), text)
    });
    assert_eq!(sent(&mut bench), expected);
    bench.cx.simulate_keystrokes("enter ctrl-c tab");
    let expected = [
        pressed(Key::Enter, ""),
        pressed(Char('c'), "c"),
        pressed(Key::Tab, ""),
    ];
    assert_eq!(sent(&mut bench), expected);

    // Sin el foco no hay nadie que escriba.
    bench.cx.update(|window, cx| window.blur(cx));
    bench.cx.run_until_parked();
    bench.keys();
    bench.cx.simulate_input("ñ");
    bench.cx.simulate_keystrokes("enter");
    assert_eq!(sent(&mut bench), []);
}

#[gpui::test]
fn la_tecla_pulsada_se_repite_y_se_suelta(cx: &mut TestAppContext) {
    let mut bench = open(cx);
    for (keys, typed, gives, key) in [
        ("a", "a", &["a"][..], Char('a')),
        ("up", "", &[], Key::ArrowUp),
    ] {
        for held in [false, true, true] {
            let mut event = crate::keys::tests::down(keys, typed);
            event.is_held = held;
            bench.press_event(event, gives);
        }
        assert!(bench.release(keys));
        // La que ya se ha soltado no es de nadie.
        assert!(!bench.release(keys));
        let actions = [
            KeyAction::Press,
            KeyAction::Repeat,
            KeyAction::Repeat,
            KeyAction::Release,
        ];
        let expected = actions.map(|action| (key, typed.to_owned(), action));
        assert_eq!(sent(&mut bench), expected, "{keys}");
    }
    // Con los modificadores que sigan pulsados.
    for (up, shift) in [("shift-up", true), ("up", false)] {
        bench.press("shift-up", "", &[]);
        bench.release(up);
        assert_eq!(bench.keys()[1].mods.shift, shift);
    }
}

/// Con el foco en otro sitio no llega que se sueltan, y un programa que las cuenta se
/// quedaría con ellas pulsadas.
#[gpui::test]
fn al_perder_el_foco_se_sueltan(cx: &mut TestAppContext) {
    let mut bench = open(cx);
    let up = [
        pressed(Key::ArrowUp, ""),
        (Key::ArrowUp, String::new(), KeyAction::Release),
    ];
    bench.press("ctrl-up", "", &[]);
    bench.cx.update(|window, cx| window.blur(cx));
    bench.cx.run_until_parked();
    assert_eq!(sent(&mut bench), up);
    bench.focus();
    // La ventana deja de estar delante.
    bench.press("ctrl-up", "", &[]);
    bench.cx.deactivate_window();
    bench.cx.run_until_parked();
    assert_eq!(sent(&mut bench), up);
}

/// El formato que ha pedido el programa cambia lo que se dice de Ctrl y una letra.
#[gpui::test]
fn el_formato_sale_de_la_pantalla_y_de_los_ajustes(cx: &mut TestAppContext) {
    let mut bench = open(cx);
    let ctrl_c = |bench: &mut Bench| {
        bench.press("ctrl-c", "", &[]);
        let keys = bench.keys();
        assert_eq!(keys.len(), 1);
        keys[0].text.clone()
    };
    assert_eq!(ctrl_c(&mut bench).as_deref(), Some("c"));
    let mut frame = partial(&prompt(), &[]);
    frame.modes = Modes {
        win32_input: true,
        ..Modes::default()
    };
    bench.show(frame.clone());
    assert_eq!(ctrl_c(&mut bench), None);
    let mut settings: Settings = settings();
    settings.input.win32_input = false;
    bench.update(|view, cx| view.set_settings(&settings, cx));
    assert_eq!(ctrl_c(&mut bench).as_deref(), Some("c"));

    // También los de cuando se abre.
    let (fonts, room) = (Arc::new(Fonts::default()), Bench::room_for(20, 4));
    let mut bench = Bench::open_with(cx, fonts, frame, &settings, room);
    bench.settle(1.);
    assert_eq!(ctrl_c(&mut bench).as_deref(), Some("c"));
}

#[gpui::test]
fn el_bloqueo_de_mayusculas_va_en_la_tecla(cx: &mut TestAppContext) {
    let mut bench = open(cx);
    for on in [true, false] {
        bench.cx.simulate_capslock_change(on);
        bench.press("up", "", &[]);
        let keys = bench.keys();
        assert_eq!(keys[0].mods.caps_lock, on);
    }
}

/// Las teclas virtuales salen de la distribución que tenga puesta GPUI. La de los tests
/// es la de EE. UU.
#[gpui::test]
fn el_teclado_es_el_del_sistema(cx: &mut TestAppContext) {
    let mut vk = |os, keys: &str| {
        cx.set_platform_info(PlatformInfo {
            os,
            target: PlatformTarget::Native,
        });
        let mut bench = Bench::new(cx, prompt());
        bench.press(keys, keys, &[keys]);
        bench.keys()[0].physical
    };
    let physical = |vk| Some(PhysicalKey { vk, scan: 0 });
    assert_eq!(vk(OperatingSystem::Windows, ";"), physical(0xBA));
    assert_eq!(vk(OperatingSystem::Linux, ";"), None);
    assert_eq!(vk(OperatingSystem::Linux, "a"), physical(0x41));
}

actions!(prueba, [Ours]);

/// La raíz de una app: la de GPUI Kit, con un botón delante del terminal y otro detrás.
struct Shell {
    terminal: Entity<TerminalView>,
    before: FocusHandle,
    after: FocusHandle,
    /// El terminal no está a la vista.
    hidden: bool,
    /// Lo que ha llegado hasta aquí sin que se lo quedara nadie.
    seen: Rc<RefCell<Vec<String>>>,
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let [seen, ours, copies] = [(); 3].map(|()| Rc::clone(&self.seen));
        div()
            .size_full()
            // Que otra parte de la app diga también `running` no le quita Tab.
            .key_context("Workspace running")
            .on_action(move |_: &Ours, _, _| ours.borrow_mut().push("nuestro".into()))
            .on_action(move |_: &Copy, _, _| copies.borrow_mut().push("copiar".into()))
            .on_key_down(move |event: &KeyDownEvent, _, _| {
                seen.borrow_mut().push(event.keystroke.key.clone());
            })
            .child(div().track_focus(&self.before))
            .when(!self.hidden, |div| div.child(self.terminal.clone()))
            .child(div().track_focus(&self.after))
    }
}

/// La vista dentro de la raíz de GPUI Kit, con el foco.
fn in_app(cx: &mut TestAppContext) -> (Bench, Entity<Shell>) {
    let mut bench = open(cx);
    let terminal = bench.view.clone();
    let app = bench.cx.update(|window, cx| {
        let app = cx.new(|cx| Shell {
            terminal,
            before: cx.focus_handle().tab_stop(true),
            after: cx.focus_handle().tab_stop(true),
            hidden: false,
            seen: Rc::default(),
        });
        let content = app.clone();
        window.replace_root(cx, |window, cx| {
            gpui_component::Root::new(content, window, cx)
        });
        app
    });
    bench.focus();
    bench.sent.borrow_mut().clear();
    (bench, app)
}

/// Quién tiene el foco: el terminal, el de delante o el de detrás.
fn focused(bench: &mut Bench, app: &Entity<Shell>) -> &'static str {
    bench.cx.update(|window, cx| {
        let app = app.read(cx);
        let names = [(&app.before, "delante"), (&app.after, "detrás")];
        let mut names = names.into_iter();
        if app.terminal.focus_handle(cx).is_focused(window) {
            return "terminal";
        }
        names
            .find(|(focus, _)| focus.is_focused(window))
            .map_or("nadie", |(_, name)| name)
    })
}

/// La raíz de GPUI Kit cambia el foco con Tab y copia con Ctrl+C.
#[gpui::test]
fn tab_y_ctrl_c_llegan_al_programa(cx: &mut TestAppContext) {
    let (mut bench, app) = in_app(cx);
    assert!(bench.press("tab", "", &[]));
    assert!(bench.press("shift-tab", "", &[]));
    assert!(bench.press("ctrl-c", "", &[]));
    let keys = bench.keys();
    let keys: Vec<_> = keys.iter().map(|key| (key.key, key.mods.shift)).collect();
    let expected = [(Key::Tab, false), (Key::Tab, true), (Char('c'), false)];
    assert_eq!(keys, expected);
    assert_eq!(focused(&mut bench, &app), "terminal");
    let seen = app.read_with(&bench.cx, |app, _| app.seen.clone());
    assert_eq!(seen.take(), [""; 0]);

    // Fuera del terminal, las tres son de GPUI Kit.
    bench.cx.update(|window, cx| {
        let before = app.read(cx).before.clone();
        before.focus(window, cx);
    });
    bench.cx.run_until_parked();
    bench.keys();
    bench.press("tab", "", &[]);
    assert_eq!(focused(&mut bench, &app), "detrás");
    bench.press("shift-tab", "", &[]);
    assert_eq!(focused(&mut bench, &app), "delante");
    seen.borrow_mut().clear();
    let copy = if cfg!(target_os = "macos") {
        "cmd-c"
    } else {
        "ctrl-c"
    };
    bench.press(copy, "", &[]);
    assert_eq!(seen.take(), ["copiar"]);
    assert_eq!(sent(&mut bench), []);
}

#[gpui::test]
fn cada_vista_no_pone_sus_atajos_otra_vez(cx: &mut TestAppContext) {
    let mut bench = open(cx);
    let count = |bench: &mut Bench| {
        let bindings = bench.cx.update(|_, cx| cx.key_bindings());
        bindings.borrow().bindings().len()
    };
    let before = count(&mut bench);
    bench.cx.update(|window, cx| {
        let send = Box::new(|_| ());
        cx.new(|cx| {
            let terminal = tg_types::TerminalId::new(8);
            TerminalView::with_sender(terminal, prompt(), send, &settings(), window, cx)
        })
    });
    assert_eq!(count(&mut bench), before);
}

/// Un atajo de la app va antes que el programa, aunque sea de los que se le quitan a
/// GPUI Kit, y esté en el contexto que esté.
#[gpui::test]
fn los_atajos_de_la_app_van_antes(cx: &mut TestAppContext) {
    for context in [None, Some("Root"), Some("Workspace"), Some("Terminal")] {
        let (mut bench, app) = in_app(cx);
        let seen = app.read_with(&bench.cx, |app, _| app.seen.clone());
        for keys in ["ctrl-c", "tab", "ctrl-shift-t", "f2"] {
            bench.cx.update(|_, cx| {
                cx.bind_keys([KeyBinding::new(keys, Ours, context)]);
            });
            assert!(bench.press(keys, "", &[]), "{keys}");
            assert_eq!(seen.take(), ["nuestro"], "{keys} en {context:?}");
            assert_eq!(sent(&mut bench), [], "{keys} en {context:?}");
        }
        // Lo demás sigue siendo del programa.
        bench.press("ctrl-d", "", &[]);
        assert_eq!(sent(&mut bench), [pressed(Char('d'), "d")]);
    }
}

/// GPUI se guarda una tecla con la que empieza un atajo de dos. Si la siguiente no lo
/// acaba, da las dos.
#[gpui::test]
fn lo_que_parecia_un_atajo_llega_igual(cx: &mut TestAppContext) {
    let (mut bench, app) = in_app(cx);
    let seen = app.read_with(&bench.cx, |app, _| app.seen.clone());
    bench.cx.update(|_, cx| {
        let two = ["g g", "ctrl-k g"].map(|keys| KeyBinding::new(keys, Ours, None));
        cx.bind_keys(two);
    });
    bench.press("g", "g", &["g"]);
    assert_eq!(sent(&mut bench), []);
    bench.press("x", "x", &["x"]);
    let expected = [pressed(Char('g'), "g"), pressed(Char('x'), "x")];
    assert_eq!(sent(&mut bench), expected);
    bench.press("ctrl-k", "", &[]);
    bench.press("up", "", &[]);
    let expected = [pressed(Char('k'), "k"), pressed(Key::ArrowUp, "")];
    assert_eq!(sent(&mut bench), expected);
    // Y si lo acaba, es de la app.
    seen.borrow_mut().clear();
    bench.press("g", "g", &["g"]);
    bench.press("g", "g", &["g"]);
    assert_eq!(seen.take(), ["nuestro"]);
    assert_eq!(sent(&mut bench), []);
}

#[gpui::test]
fn lo_que_no_usa_la_vista_sigue_su_camino(cx: &mut TestAppContext) {
    let (mut bench, app) = in_app(cx);
    let seen = app.read_with(&bench.cx, |app, _| app.seen.clone());
    assert!(!bench.press("cmd-k", "", &[]));
    assert!(!bench.press("f25", "", &[]));
    assert_eq!(seen.take(), ["k", "f25"]);
    // Lo que se manda al momento no lo ve nadie más. Lo que espera su texto, sí: hay que
    // dejarlo pasar para que el sistema lo dé.
    bench.press("up", "", &[]);
    bench.press("a", "a", &["a"]);
    assert_eq!(seen.take(), ["a"]);
}

#[gpui::test]
fn un_programa_que_ha_acabado_no_recibe_teclas(cx: &mut TestAppContext) {
    for update in [
        TermUpdate {
            exit: Some(ProgramExit::Code(0)),
            ..TermUpdate::default()
        },
        TermUpdate {
            ended: true,
            ..TermUpdate::default()
        },
    ] {
        let (mut bench, app) = in_app(cx);
        let seen = app.read_with(&bench.cx, |app, _| app.seen.clone());
        bench.press("up", "", &[]);
        compose(&mut bench, "に", None);
        bench.sent.borrow_mut().clear();
        bench.update(|view, cx| view.apply(update, cx)).unwrap();
        assert_eq!(on_top(&mut bench), "c");

        assert!(!bench.release("up"));
        assert!(!bench.press("a", "a", &["a"]));
        assert!(!bench.press("enter", "", &[]));
        commit(&mut bench, "日本");
        compose(&mut bench, "に", None);
        assert_eq!(on_top(&mut bench), "c");
        assert!(!bench.ime(|ime, window, cx| ime.accepts_text_input(window, cx)));
        bench.cx.simulate_keystrokes("ñ");
        assert_eq!(seen.take(), ["a", "enter", "ñ"]);
        // Los atajos que la app tenga en el terminal siguen valiendo: con él acabado
        // también se copia y se cierra.
        bench.cx.update(|_, cx| {
            cx.bind_keys([KeyBinding::new("ctrl-shift-w", Ours, Some("Terminal"))]);
        });
        assert!(bench.press("ctrl-shift-w", "", &[]));
        assert_eq!(seen.take(), ["nuestro"]);
        // Tab vuelve a ser de GPUI Kit.
        bench.press("tab", "", &[]);
        assert_eq!(focused(&mut bench, &app), "detrás");
        assert_eq!(sent(&mut bench), []);
    }
}

/// Lo que se escribe se ve cuando lo devuelve el programa, y ni antes ni dos veces.
#[gpui::test]
fn escribir_no_repinta(cx: &mut TestAppContext) {
    let mut bench = open(cx);
    // La primera tecla después de usar el ratón repinta la ventana: es de GPUI.
    bench.press("up", "", &[]);
    let renders = bench.renders_in(|bench| {
        for _ in 0..10 {
            bench.press("a", "a", &["a"]);
            bench.release("a");
            bench.press("enter", "", &[]);
            bench.release("enter");
            bench.press("´", "´", &[]);
            bench.press("a", "á", &["á"]);
            commit(bench, "日本");
        }
        bench.wait(Duration::from_secs(1));
    });
    assert_eq!(renders, 0);
    let echo = partial(&prompt(), &[(1, cells("mundo a"))]);
    assert_eq!(bench.renders_in(|bench| bench.show(echo)), 1);
}

#[gpui::test]
fn lo_que_se_compone_se_pinta_donde_el_cursor(cx: &mut TestAppContext) {
    let mut bench = open(cx);
    let colors = Theme::for_scheme(ColorScheme::Dark).terminal;
    let [text, back, cursor] = [colors.text, colors.background, colors.cursor].map(Hsla::from);
    let before = bench
        .view
        .read_with(&bench.cx, |view, _| view.frame().clone());
    let (content, _) = bench.orders();

    let renders = bench.renders_in(|bench| compose(bench, "にほ", None));
    assert_eq!(renders, 1);
    assert_eq!(on_top(&mut bench), "にほ");
    // El fondo tapa lo que hay debajo; después, el subrayado y el punto de inserción, que
    // es una barra. La celda del cursor es la 5 de la fila 1.
    let expected = [
        (rect(40., 17., 32., 17.), back),
        (rect(40., 32., 32., 1.), text),
        (rect(72., 17., 2., 17.), cursor),
    ];
    assert_eq!(quads(&mut bench), expected);
    // La pantalla no se ha tocado.
    assert_eq!(bench.orders().0, content);
    let after = bench
        .view
        .read_with(&bench.cx, |view, _| view.frame().clone());
    assert_eq!(after, before);
    assert_eq!(sent(&mut bench), []);

    // El punto se mueve. Si el sistema da un trozo, es donde acaba.
    bench.ime(|ime, window, cx| {
        ime.replace_and_mark_text_in_range(None, "にほ", Some(0..1), window, cx);
    });
    assert_eq!(quads(&mut bench)[2], (rect(56., 17., 2., 17.), cursor));
    // Lo mismo otra vez no se repinta.
    let renders = bench.renders_in(|bench| compose(bench, "にほ", Some(1)));
    assert_eq!(renders, 0);

    // Al darlo por bueno se manda, y se quita.
    let renders = bench.renders_in(|bench| commit(bench, "日本"));
    assert_eq!(renders, 1);
    assert_eq!(sent(&mut bench), [pressed(Unidentified, "日本")]);
    assert_eq!(on_top(&mut bench), "c");
}

#[gpui::test]
fn lo_que_se_cancela_no_se_manda(cx: &mut TestAppContext) {
    let mut bench = open(cx);
    let cancels: [fn(&mut Bench); 3] = [
        |bench| compose(bench, "", None),
        |bench| commit(bench, ""),
        |bench| bench.ime(|ime, window, cx| ime.unmark_text(window, cx)),
    ];
    for cancel in cancels {
        compose(&mut bench, "にほ", None);
        assert_eq!(on_top(&mut bench), "にほ");
        assert_eq!(bench.renders_in(cancel), 1);
        assert_eq!(on_top(&mut bench), "c");
        assert_eq!(sent(&mut bench), []);
    }
}

/// Lo que se compone sigue al cursor, y lo de debajo cambia como siempre.
#[gpui::test]
fn si_llega_salida_mientras_se_compone(cx: &mut TestAppContext) {
    let mut bench = open(cx);
    compose(&mut bench, "に", None);
    let mut moved = partial(&prompt(), &[(1, cells("otra cosa"))]);
    (moved.cursor.x, moved.cursor.y) = (2, 3);
    bench.show(moved);
    assert_eq!(on_top(&mut bench), "に");
    assert_eq!(quads(&mut bench)[0].0, rect(16., 51., 16., 17.));

    // Con el cursor escondido se compone igual, donde el programa lo ha dejado.
    let mut hidden = partial(&prompt(), &[]);
    hidden.cursor.visible = false;
    bench.show(hidden);
    assert_eq!(on_top(&mut bench), "に");
    assert_eq!(quads(&mut bench)[0].0, rect(40., 17., 16., 17.));

    // Lo retenido no mueve el sitio, y se puede seguir componiendo.
    let mut held = partial(&prompt(), &[]);
    held.cursor.x = 0;
    held.sync_held = true;
    bench.show(held);
    compose(&mut bench, "にほ", None);
    assert_eq!(on_top(&mut bench), "にほ");
    assert_eq!(quads(&mut bench)[0].0, rect(40., 17., 32., 17.));
}

#[gpui::test]
fn el_punto_no_se_sale_por_la_derecha(cx: &mut TestAppContext) {
    let mut frame = prompt();
    frame.cursor.x = 19;
    let mut bench = Bench::new(cx, frame);
    compose(&mut bench, "に", None);
    let quads = quads(&mut bench);
    assert_eq!(quads[0].0, rect(144., 17., 16., 17.));
    assert_eq!(quads[2].0, rect(158., 17., 2., 17.));
}

#[gpui::test]
fn mientras_se_compone_el_cursor_no_parpadea(cx: &mut TestAppContext) {
    let mut frame = prompt();
    frame.cursor.blinking = true;
    let mut bench = Bench::new(cx, frame);
    assert!(bench.has_clocks());
    compose(&mut bench, "に", None);
    assert!(!bench.has_clocks());
    let still = Duration::from_secs(60);
    assert_eq!(bench.renders_in(|bench| bench.wait(still)), 0);
    assert_eq!(on_top(&mut bench), "に");
    commit(&mut bench, "に");
    assert!(bench.has_clocks());
}

/// Si el foco se va a otro sitio de la app, lo que se componía ya no es de aquí.
#[gpui::test]
fn si_el_foco_se_va_no_queda_nada_a_medias(cx: &mut TestAppContext) {
    let (mut bench, app) = in_app(cx);
    compose(&mut bench, "に", None);
    bench.cx.update(|window, cx| {
        let after = app.read(cx).after.clone();
        after.focus(window, cx);
    });
    bench.cx.run_until_parked();
    assert_eq!(on_top(&mut bench), "");
    assert_eq!(sent(&mut bench), []);
    bench.focus();
    assert_eq!(on_top(&mut bench), "c");

    // Con la ventana detrás de otra, en cambio, el sistema sigue con ello: cuando acabe
    // lo dirá.
    compose(&mut bench, "に", None);
    bench.cx.deactivate_window();
    bench.cx.run_until_parked();
    let marked = bench.ime(|ime, window, cx| ime.marked_text_range(window, cx));
    assert_eq!(marked, Some(0..1));
    // Sin el punto de inserción: solo el fondo y el subrayado.
    assert_eq!(quads(&mut bench).len(), 2);
    assert_eq!(on_top(&mut bench), "に");
    assert_eq!(sent(&mut bench), []);
    bench.focus();
    commit(&mut bench, "日");
    assert_eq!(on_top(&mut bench), "c");
    assert_eq!(sent(&mut bench), [pressed(Unidentified, "日")]);
}

/// La vista se quita a medias, como al cambiar de pestaña o al cerrar el terminal.
#[gpui::test]
fn si_se_quita_la_vista_no_queda_nada_a_medias(cx: &mut TestAppContext) {
    let (mut bench, app) = in_app(cx);
    compose(&mut bench, "に", None);
    let empty = bench
        .cx
        .update(|window, cx| window.replace_root(cx, |_, _| Empty));
    bench.cx.run_until_parked();
    drop(empty);
    assert_eq!(sent(&mut bench), []);
    bench.cx.update(|window, cx| {
        window.replace_root(cx, |window, cx| gpui_component::Root::new(app, window, cx));
    });
    bench.focus();
    assert_eq!(on_top(&mut bench), "c");
}

/// Lo mismo si la app lo esconde y se lleva el foco justo cuando pasa delante otra
/// ventana: esa composición ya no es de aquí, aunque el sistema siga con ella.
#[gpui::test]
fn si_se_esconde_al_irse_la_ventana_no_queda_nada_a_medias(cx: &mut TestAppContext) {
    let (mut bench, app) = in_app(cx);
    compose(&mut bench, "に", None);
    let hides = bench.cx.update(|window, cx| {
        app.update(cx, |_, cx| {
            cx.observe_window_activation(window, |app, window, cx| {
                if !window.is_window_active() {
                    app.hidden = true;
                    app.after.focus(window, cx);
                    cx.notify();
                }
            })
        })
    });
    bench.cx.deactivate_window();
    drop(hides);
    // Vuelve ya con el foco: no llega a pintarse sin él.
    let focus = bench
        .view
        .read_with(&bench.cx, |view, cx| view.focus_handle(cx));
    bench.cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.hidden = false;
            cx.notify();
        });
        window.activate_window();
        focus.focus(window, cx);
    });
    bench.cx.run_until_parked();
    assert_eq!(on_top(&mut bench), "c");
    assert_eq!(sent(&mut bench), []);
}

struct Empty;

impl Render for Empty {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// Lo que pregunta el sistema para poner su ventana de candidatos y seguir la composición.
#[gpui::test]
fn el_sistema_sabe_donde_se_escribe(cx: &mut TestAppContext) {
    let mut bench = open(cx);
    let ask = |bench: &mut Bench| {
        bench.ime(|ime, window, cx| {
            let UTF16Selection { range, reversed } =
                ime.selected_text_range(true, window, cx).unwrap();
            assert!(!reversed && range.is_empty());
            let marked = ime.marked_text_range(window, cx);
            let bounds = ime.bounds_for_range(0..0, window, cx).unwrap();
            assert!(ime.accepts_text_input(window, cx));
            assert!(!ime.apple_press_and_hold_enabled());
            (range.start, marked, bounds)
        })
    };
    // Sin nada a medias, la celda del cursor. En la ventana, que es donde lo pregunta: la
    // rejilla empieza en (8, 4).
    assert_eq!(ask(&mut bench), (0, None, rect(48., 21., 8., 17.)));
    // Con algo, sus celdas. Las cuentas son en UTF-16.
    compose(&mut bench, "𠮷に", Some(2));
    let expected = (2, Some(0..3), rect(48., 21., 32., 17.));
    assert_eq!(ask(&mut bench), expected);
    // También donde se ha tenido que correr.
    let mut edge = partial(&prompt(), &[]);
    edge.cursor.x = 18;
    bench.show(edge);
    assert_eq!(ask(&mut bench).2, rect(136., 21., 32., 17.));

    // Con el cursor sobre un ideograma, el ideograma.
    commit(&mut bench, "");
    let mut wide = partial(&prompt(), &[(2, cells("日本"))]);
    (wide.cursor.x, wide.cursor.y) = (3, 2);
    bench.show(wide);
    assert_eq!(ask(&mut bench).2, rect(24., 38., 16., 17.));
}
