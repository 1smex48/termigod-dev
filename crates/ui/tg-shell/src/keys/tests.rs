use gpui::{KeyContext, Keystroke, TestAppContext, Unbind, actions};
use tg_settings::ComboModifiers;

use super::*;

actions!(tests, [FromKit]);

fn combo(keys: &str) -> KeyCombo {
    keys.parse()
        .unwrap_or_else(|error| panic!("{keys}: {error}"))
}

/// Los de un usuario. Sin acción es `false`.
fn user<const N: usize>(entries: [(&str, Option<&str>); N]) -> Keybindings {
    let binding = |action: Option<&str>| {
        action.map_or(Binding::Unbound, |name| {
            Binding::Action(name.parse().unwrap())
        })
    };
    let entries = entries.into_iter();
    entries
        .map(|(keys, action)| (combo(keys), binding(action)))
        .collect()
}

/// Lo que hace una tecla, escrita como en los ajustes: los nombres de las acciones de
/// GPUI, de la que gana a la que pierde.
fn does(keys: &str, contexts: &[&str], cx: &App) -> Vec<&'static str> {
    let text = keystroke(combo(keys));
    let typed = Keystroke::parse_with_os(&text, cx.platform_info().os).unwrap();
    let contexts: Vec<_> = contexts
        .iter()
        .map(|context| KeyContext::parse(context).unwrap())
        .collect();
    let keymap = cx.key_bindings();
    let (bindings, _) = keymap.borrow().bindings_for_input(&[typed], &contexts);
    let actions = bindings.iter().map(|binding| binding.action().name());
    actions.collect()
}

fn entry(name: &str) -> &'static crate::actions::Entry {
    ACTIONS.iter().find(|entry| entry.name == name).unwrap()
}

/// El atajo de serie de una que lo tiene.
fn keys(entry: &crate::actions::Entry) -> &'static str {
    entry.keys().unwrap()
}

/// Las que tienen un atajo de serie.
fn with_keys() -> impl Iterator<Item = &'static crate::actions::Entry> {
    ACTIONS.iter().filter(|entry| entry.keys().is_some())
}

/// La ventana con el foco en un terminal en marcha.
const TYPING: &[&str] = &["Root", "Shell", "Terminal running"];

/// Con el foco en el campo de la paleta.
const SEARCHING: &[&str] = &["Root", "Shell", "Palette", "Input"];

/// Los que dejan quietos Tab y Mayús+Tab en una sesión sin agente.
const STILL: usize = 2;

/// Los que van también para la paleta, cada uno con el que tapa lo del campo.
fn in_palette_too() -> usize {
    2 * with_keys().filter(|entry| !entry.by_view).count()
}

/// Todas las teclas que se pueden escribir en los ajustes las entiende GPUI, y son la
/// misma.
#[gpui::test]
fn todas_las_teclas_se_pueden_poner(cx: &mut TestAppContext) {
    let named = [
        (ComboKey::Enter, "enter"),
        (ComboKey::Tab, "tab"),
        (ComboKey::Backspace, "backspace"),
        (ComboKey::Escape, "escape"),
        (ComboKey::Insert, "insert"),
        (ComboKey::Delete, "delete"),
        (ComboKey::Home, "home"),
        (ComboKey::End, "end"),
        (ComboKey::PageUp, "pageup"),
        (ComboKey::PageDown, "pagedown"),
        (ComboKey::ArrowUp, "up"),
        (ComboKey::ArrowDown, "down"),
        (ComboKey::ArrowLeft, "left"),
        (ComboKey::ArrowRight, "right"),
        (ComboKey::F(1), "f1"),
        (ComboKey::F(24), "f24"),
        (ComboKey::Char(' '), "space"),
    ];
    let mut keys: Vec<_> = named.map(|(key, name)| (key, name.to_owned())).into();
    keys.extend(
        (('!'..='~').chain("ñçºª¡¿´¨€ß中я".chars()))
            // Las mayúsculas se guardan en minúscula.
            .filter(|c| !c.is_uppercase())
            .map(|c| (ComboKey::Char(c), c.to_string())),
    );
    for held in 1..16 {
        let modifiers = ComboModifiers {
            ctrl: held & 1 != 0,
            alt: held & 2 != 0,
            shift: held & 4 != 0,
            super_key: held & 8 != 0,
        };
        for (key, name) in &keys {
            // Mayús con una letra, sola, no es un atajo.
            let Ok(combo) = KeyCombo::new(modifiers, *key) else {
                continue;
            };
            let text = keystroke(combo);
            let binding = cx.update(|cx| {
                KeyBinding::load(&text, Box::new(FromKit), None, false, None, cx)
                    .unwrap_or_else(|error| panic!("{combo}: {error}"))
            });
            let [stroke] = binding.keystrokes() else {
                panic!("{combo} son {} teclas", binding.keystrokes().len());
            };
            let stroke = stroke.inner();
            assert_eq!(stroke.key, *name, "{combo}");
            let found = [
                stroke.modifiers.control,
                stroke.modifiers.alt,
                stroke.modifiers.shift,
                stroke.modifiers.platform,
            ];
            let ComboModifiers {
                ctrl,
                alt,
                shift,
                super_key,
            } = modifiers;
            assert_eq!(found, [ctrl, alt, shift, super_key], "{combo}");
        }
    }
}

#[gpui::test]
fn los_de_serie_y_los_del_usuario(cx: &mut TestAppContext) {
    cx.update(|cx| {
        assert_eq!(bind(&Keybindings::default(), cx), Vec::<String>::new());
        for entry in with_keys() {
            let action = (entry.action)();
            assert_eq!(does(keys(entry), TYPING, cx), [action.name()]);
            // Fuera de la ventana de paneles no hacen nada.
            assert_eq!(does(keys(entry), &["Root"], cx), [""; 0]);
        }

        let (new, close) = (entry("terminal.new"), entry("panel.close"));
        let mine = user([
            // Otra tecla para una acción: las dos valen.
            ("ctrl+alt+f9", Some("terminal.new")),
            // Una de serie con otra acción.
            (keys(close), Some("layout.reset")),
            // Una de serie, quitada.
            (keys(entry("tab.next")), None),
            // Quitar una que no estaba no molesta.
            ("ctrl+shift+f12", None),
        ]);
        assert_eq!(bind(&mine, cx), Vec::<String>::new());
        assert_eq!(does("ctrl+alt+f9", TYPING, cx), ["shell::NewTerminal"]);
        assert_eq!(does(keys(new), TYPING, cx), ["shell::NewTerminal"]);
        let both = does(keys(close), TYPING, cx);
        assert_eq!(both, ["shell::ResetLayout", "shell::ClosePanel"]);
        assert_eq!(does(keys(entry("tab.next")), TYPING, cx), [""; 0]);

        // Al quitarlos vuelven los de serie, y no queda ni rastro.
        let count = |cx: &App| cx.key_bindings().borrow().bindings().len();
        bind(&Keybindings::default(), cx);
        assert_eq!(count(cx), with_keys().count() + in_palette_too() + STILL);
        assert_eq!(does(keys(close), TYPING, cx), ["shell::ClosePanel"]);
        assert_eq!(does("ctrl+alt+f9", TYPING, cx), [""; 0]);
    });
}

#[gpui::test]
fn una_accion_que_no_existe_se_dice(cx: &mut TestAppContext) {
    let new = entry("terminal.new");
    let mine = user([
        (keys(new), Some("terminal.nada")),
        ("ctrl+f9", Some("otra.cosa")),
        ("ctrl+f10", Some("panel.close")),
    ]);
    cx.update(|cx| {
        let mut problems = bind(&mine, cx);
        problems.sort();
        let mut expected = [
            format!(
                "El atajo «{}» pide «terminal.nada», que no existe",
                keys(new)
            ),
            "El atajo «ctrl+f9» pide «otra.cosa», que no existe".to_owned(),
        ];
        expected.sort();
        assert_eq!(problems, expected);
        // La de serie sigue, y lo que vale se pone.
        assert_eq!(does(keys(new), TYPING, cx), ["shell::NewTerminal"]);
        assert_eq!(does("ctrl+f9", TYPING, cx), [""; 0]);
        assert_eq!(does("ctrl+f10", TYPING, cx), ["shell::ClosePanel"]);
    });
}

/// Los de los demás se quedan, con su orden: los de GPUI Kit y lo que quita la vista del
/// terminal. Y `false` también quita uno del kit, para que la tecla llegue al programa.
#[gpui::test]
fn los_de_los_demas_siguen(cx: &mut TestAppContext) {
    let unbind = || Unbind("tests::FromKit".into());
    cx.update(|cx| {
        cx.bind_keys([
            KeyBinding::new("ctrl-c", FromKit, Some("Root")),
            KeyBinding::new("ctrl-k", FromKit, Some("Root")),
            KeyBinding::new("ctrl-c", unbind(), Some("Terminal && running")),
        ]);
        for _ in 0..3 {
            bind(&user([("ctrl+f9", Some("panel.close"))]), cx);
        }
        assert_eq!(
            cx.key_bindings().borrow().bindings().len(),
            3 + with_keys().count() + in_palette_too() + STILL + 1 + 2
        );
        let quiet = &["Root", "Shell", "Terminal"];
        assert_eq!(does("ctrl+c", quiet, cx), ["tests::FromKit"]);
        assert_eq!(does("ctrl+c", TYPING, cx), [""; 0]);
        assert_eq!(does("ctrl+k", TYPING, cx), ["tests::FromKit"]);

        bind(&user([("ctrl+k", None)]), cx);
        assert_eq!(does("ctrl+k", TYPING, cx), [""; 0]);
        assert_eq!(does("ctrl+k", &["Root"], cx), ["tests::FromKit"]);
        bind(&Keybindings::default(), cx);
        assert_eq!(does("ctrl+k", TYPING, cx), ["tests::FromKit"]);
    });
}

/// En el campo de la paleta ganan los que valen en la ventana, y no se hace además lo que el
/// campo haría con esa tecla. En los demás campos gana el campo.
#[gpui::test]
fn los_de_la_ventana_ganan_al_campo_de_la_paleta(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let kit = Rc::new(KeyBindingContextPredicate::Identifier("Input".into()));
        let all = with_keys().map(|entry| combo(keys(entry)));
        let all = all.chain([combo("ctrl+f9"), combo("ctrl+f10")]);
        let field: Vec<_> = all
            .map(|combo| load(combo, Box::new(FromKit), &kit, cx).unwrap())
            .collect();
        cx.bind_keys(field);
        bind(&Keybindings::default(), cx);
        for entry in with_keys() {
            let first = |contexts, cx: &App| does(keys(entry), contexts, cx)[0];
            let action = (entry.action)().name();
            if entry.by_view {
                // Copiar y pegar, con el teclado en el campo, es cosa suya.
                assert_eq!(first(SEARCHING, cx), "tests::FromKit");
            } else {
                assert_eq!(does(keys(entry), SEARCHING, cx), [action]);
            }
            assert_eq!(first(&["Root", "Shell", "Input"], cx), "tests::FromKit");
            assert_eq!(does(keys(entry), TYPING, cx), [action]);
        }

        let (left, right) = (entry("panel.focus_left"), entry("panel.focus_right"));
        let up = entry("panel.focus_up");
        let mine = user([
            ("ctrl+f9", Some("panel.focus_left")),
            // Uno que no estaba.
            ("ctrl+f10", None),
            (keys(left), None),
            (keys(right), Some("panel.close")),
            (keys(up), Some("terminal.copy")),
        ]);
        bind(&mine, cx);
        assert_eq!(does("ctrl+f9", SEARCHING, cx), ["shell::FocusLeft"]);
        assert_eq!(does(keys(right), SEARCHING, cx), ["shell::ClosePanel"]);
        // Los que ya no son de la ventana los tiene el campo.
        for keys in ["ctrl+f10", keys(left), keys(up)] {
            assert_eq!(does(keys, SEARCHING, cx)[0], "tests::FromKit", "{keys}");
        }
        bind(&Keybindings::default(), cx);
        assert_eq!(does("ctrl+f9", SEARCHING, cx), ["tests::FromKit"]);
    });
}

/// Cómo se lee cada tecla de los ajustes, en cada sistema.
#[gpui::test]
fn como_se_lee_una_tecla(cx: &mut TestAppContext) {
    let windows = OperatingSystem::Windows;
    let (linux, mac) = (OperatingSystem::Linux, OperatingSystem::Mac);
    for (keys, os, expected) in [
        ("ctrl+shift+p", windows, "Ctrl+Mayús+P"),
        ("ctrl+alt+shift+super+ñ", linux, "Ctrl+Alt+Mayús+Win+Ñ"),
        ("ctrl+alt+shift+super+ñ", mac, "⌃⌥⇧⌘Ñ"),
        ("super+enter", mac, "⌘Intro"),
        ("alt+left", windows, "Alt+←"),
        ("alt+right", windows, "Alt+→"),
        ("alt+up", windows, "Alt+↑"),
        ("alt+down", windows, "Alt+↓"),
        ("ctrl+pageup", windows, "Ctrl+RePág"),
        ("ctrl+pagedown", windows, "Ctrl+AvPág"),
        ("ctrl+home", windows, "Ctrl+Inicio"),
        ("ctrl+end", windows, "Ctrl+Fin"),
        ("ctrl+insert", windows, "Ctrl+Insertar"),
        ("ctrl+delete", windows, "Ctrl+Supr"),
        ("ctrl+backspace", windows, "Ctrl+Retroceso"),
        ("ctrl+escape", windows, "Ctrl+Esc"),
        ("ctrl+space", windows, "Ctrl+Espacio"),
        ("ctrl+tab", windows, "Ctrl+Tab"),
        ("f12", windows, "F12"),
        ("ctrl+plus", windows, "Ctrl++"),
    ] {
        let binding = cx.update(|cx| {
            let text = keystroke(combo(keys));
            KeyBinding::load(&text, Box::new(FromKit), None, false, None, cx).unwrap()
        });
        assert_eq!(readable(&binding.keystrokes()[0], os), expected, "{keys}");
    }
}

/// Con el teclado de esta máquina, sea el que sea, el número con Mayús y el signo que
/// escribe son la misma tecla, y de dos atajos que se escriben distinto y son el mismo
/// gana el del usuario. Las letras y las teclas con nombre se quedan como están.
///
/// No abre ninguna ventana: solo le pregunta a Windows por su teclado.
#[cfg(windows)]
#[test]
fn con_el_teclado_de_verdad() {
    use gpui::KeybindingKeystroke;

    let mapper = gpui_platform::current_platform(false).keyboard_mapper();
    let mapped = |text: &str| {
        let typed = Keystroke::parse_with_os(text, gpui::OperatingSystem::Windows).unwrap();
        KeybindingKeystroke::new_with_mapper(typed, false, mapper.as_ref())
    };
    let mut signs = 0;
    for digit in '0'..='9' {
        let stroke = mapped(&keystroke(combo(&format!("ctrl+shift+{digit}"))));
        // En los teclados franceses el número es lo que se escribe con Mayús.
        if stroke.key().starts_with(digit) && stroke.inner().key != digit.to_string() {
            signs += 1;
            assert!(!stroke.inner().modifiers.shift, "{digit}");
            let Ok(sign) = format!("ctrl+{}", stroke.inner().key).parse() else {
                // El `+` se escribe `plus`.
                assert_eq!(stroke.inner().key, "+");
                continue;
            };
            assert_eq!(mapped(&keystroke(sign)).inner(), stroke.inner());
        }
    }
    println!("{signs} números escriben un signo con Mayús en este teclado");
    for entry in with_keys() {
        let text = keystroke(combo(keys(entry)));
        let typed = Keystroke::parse_with_os(&text, gpui::OperatingSystem::Windows).unwrap();
        assert_eq!(*mapped(&text).inner(), typed, "{}", entry.name);
    }
}
