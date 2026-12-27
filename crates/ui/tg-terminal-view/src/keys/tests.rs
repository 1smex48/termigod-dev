use super::*;

/// La distribución española de Windows, como la contesta `ToUnicodeEx`.
pub(crate) fn spanish() -> Layout {
    let signs = [
        ('`', '^', 0xBA),
        ('+', '*', 0xBB),
        (',', ';', 0xBC),
        ('-', '_', 0xBD),
        ('.', ':', 0xBE),
        ('ç', 'Ç', 0xBF),
        ('ñ', 'Ñ', 0xC0),
        ('\'', '?', 0xDB),
        ('º', 'ª', 0xDC),
        ('¡', '¿', 0xDD),
        ('´', '¨', 0xDE),
        ('0', '=', 0x30),
        ('1', '!', 0x31),
        ('2', '"', 0x32),
        ('3', '·', 0x33),
        ('4', '$', 0x34),
        ('5', '%', 0x35),
        ('6', '&', 0x36),
        ('7', '/', 0x37),
        ('8', '(', 0x38),
        ('9', ')', 0x39),
        ('<', '>', 0xE2),
    ];
    Layout(
        signs
            .map(|(plain, shifted, vk)| Sign { plain, shifted, vk })
            .into(),
    )
}

/// El teclado español en Windows.
pub(crate) fn windows() -> Keyboard {
    Keyboard {
        os: OperatingSystem::Windows,
        layout: spanish(),
    }
}

fn without_layout(os: OperatingSystem) -> Keyboard {
    Keyboard {
        os,
        layout: Layout::default(),
    }
}

/// Una tecla como la da GPUI. En `keys`, los modificadores y el nombre: `ctrl-shift-a`.
/// `typed` es lo que escribiría, y vacío, nada.
pub(crate) fn stroke(keys: &str, typed: &str) -> Keystroke {
    let mut modifiers = gpui::Modifiers::default();
    let mut key = keys;
    loop {
        let (name, held) = match key.split_once('-') {
            Some(("ctrl", rest)) => (rest, &mut modifiers.control),
            Some(("alt", rest)) => (rest, &mut modifiers.alt),
            Some(("shift", rest)) => (rest, &mut modifiers.shift),
            Some(("cmd", rest)) => (rest, &mut modifiers.platform),
            _ => break,
        };
        *held = true;
        key = name;
    }
    Keystroke {
        modifiers,
        key: key.to_owned(),
        key_char: (!typed.is_empty()).then(|| typed.to_owned()),
    }
}

/// Esa tecla, pulsada. Con AltGr y con una tecla muerta, Windows pide que mande lo que
/// escribe y no los atajos.
pub(crate) fn down(keys: &str, typed: &str) -> KeyDownEvent {
    let keystroke = stroke(keys, typed);
    let alt_gr = keystroke.modifiers.control && keystroke.modifiers.alt && !typed.is_empty();
    let dead = keystroke.key == typed && ["´", "`"].contains(&typed);
    KeyDownEvent {
        prefer_character_input: alt_gr || dead,
        keystroke,
        is_held: false,
    }
}

/// `s`, `c`, `a` y `L`: Mayús, Ctrl, Alt y el bloqueo de mayúsculas.
fn mods(held: &str) -> Modifiers {
    Modifiers {
        shift: held.contains('s'),
        ctrl: held.contains('c'),
        alt: held.contains('a'),
        super_key: false,
        caps_lock: held.contains('L'),
    }
}

/// Una tecla de carácter: la tecla, los modificadores, los gastados, lo que escribe, el
/// punto de código sin Mayús y la tecla virtual.
fn char_key(ch: char, held: &str, consumed: &str, text: &str, plain: char, vk: u16) -> KeyEvent {
    KeyEvent {
        key: Key::Char(ch),
        mods: mods(held),
        consumed_mods: mods(consumed),
        text: (!text.is_empty()).then(|| text.to_owned()),
        unshifted: Some(plain),
        action: KeyAction::Press,
        physical: (vk != 0).then_some(PhysicalKey {
            vk,
            scan: if ch == ' ' { 0x39 } else { 0 },
        }),
    }
}

fn named_key(key: Key, held: &str, vk: u16, scan: u16) -> KeyEvent {
    KeyEvent {
        mods: mods(held),
        physical: Some(PhysicalKey { vk, scan }),
        ..empty(key)
    }
}

use Press::{Accent, Leave, Send, Write};

/// Lo que GPUI da en Windows con un teclado español, y lo que sale. Cada fila va entera:
/// si un campo cambia, falla la suya.
#[test]
fn en_windows_con_teclado_espanol() {
    let write = |ch, held, consumed, text, vk| Write(char_key(ch, held, consumed, text, ch, vk));
    let rows = [
        ("a", "a", write('a', "", "", "a", 0x41)),
        ("shift-a", "A", write('a', "s", "s", "A", 0x41)),
        ("ñ", "ñ", write('ñ', "", "", "ñ", 0xC0)),
        // GPUI dice el signo y quita Mayús.
        ("Ñ", "Ñ", write('ñ', "s", "s", "Ñ", 0xC0)),
        ("ç", "ç", write('ç', "", "", "ç", 0xBF)),
        ("Ç", "Ç", write('ç', "s", "s", "Ç", 0xBF)),
        ("1", "1", write('1', "", "", "1", 0x31)),
        ("\"", "\"", write('2', "s", "s", "\"", 0x32)),
        ("_", "_", write('-', "s", "s", "_", 0xBD)),
        ("<", "<", write('<', "", "", "<", 0xE2)),
        (">", ">", write('<', "s", "s", ">", 0xE2)),
        ("space", " ", write(' ', "", "", " ", 0x20)),
        ("shift-space", " ", write(' ', "s", "s", " ", 0x20)),
        // AltGr llega como Ctrl y Alt, y no va ninguno de los dos.
        ("ctrl-alt-2", "@", write('2', "", "", "@", 0x32)),
        ("ctrl-alt-3", "#", write('3', "", "", "#", 0x33)),
        ("ctrl-alt-1", "|", write('1', "", "", "|", 0x31)),
        ("ctrl-alt-`", "[", write('`', "", "", "[", 0xBA)),
        ("ctrl-alt-+", "]", write('+', "", "", "]", 0xBB)),
        ("ctrl-alt-´", "{", write('´', "", "", "{", 0xDE)),
        ("ctrl-alt-ç", "}", write('ç', "", "", "}", 0xBF)),
        ("ctrl-alt-º", "\\", write('º', "", "", "\\", 0xDC)),
        ("ctrl-alt-e", "€", write('e', "", "", "€", 0x45)),
        // La muerta sola, y lo que hace la siguiente. AltGr y 4 también lo es.
        ("ctrl-alt-4", "~", write('4', "", "", "~", 0x34)),
        ("space", "~", write(' ', "", "", "~", 0x20)),
        ("ctrl-alt-e", "~€", write('e', "", "", "~€", 0x45)),
        ("´", "´", write('´', "", "", "´", 0xDE)),
        ("¨", "¨", write('´', "s", "s", "¨", 0xDE)),
        ("a", "á", write('a', "", "", "á", 0x41)),
        ("shift-a", "Á", write('a', "s", "s", "Á", 0x41)),
        ("u", "ü", write('u', "", "", "ü", 0x55)),
        ("x", "´x", write('x', "", "", "´x", 0x58)),
        ("space", "´", write(' ', "", "", "´", 0x20)),
        (
            "enter",
            "´\r",
            Accent("´".into(), named_key(Key::Enter, "", 13, 28)),
        ),
        (
            "shift-enter",
            "´\r",
            Accent("´".into(), named_key(Key::Enter, "s", 13, 28)),
        ),
        (
            "backspace",
            "´\u{8}",
            Accent("´".into(), named_key(Key::Backspace, "", 8, 14)),
        ),
        // Con nombre.
        ("enter", "", Send(named_key(Key::Enter, "", 13, 28))),
        ("shift-enter", "", Send(named_key(Key::Enter, "s", 13, 28))),
        ("alt-enter", "", Send(named_key(Key::Enter, "a", 13, 28))),
        ("tab", "", Send(named_key(Key::Tab, "", 9, 15))),
        ("shift-tab", "", Send(named_key(Key::Tab, "s", 9, 15))),
        ("backspace", "", Send(named_key(Key::Backspace, "", 8, 14))),
        ("escape", "", Send(named_key(Key::Escape, "", 27, 1))),
        (
            "ctrl-left",
            "",
            Send(named_key(Key::ArrowLeft, "c", 0x25, 0x4B)),
        ),
        ("f5", "", Send(named_key(Key::F(5), "", 0x74, 0x3F))),
        ("f10", "", Send(named_key(Key::F(10), "", 0x79, 0x44))),
        // Con Alt escribe, y va con Alt.
        ("alt-a", "a", Send(char_key('a', "a", "", "a", 'a', 0x41))),
        (
            "alt-shift-a",
            "A",
            Send(char_key('a', "as", "s", "A", 'a', 0x41)),
        ),
        ("alt-ñ", "ñ", Send(char_key('ñ', "a", "", "ñ", 'ñ', 0xC0))),
        ("alt-Ñ", "Ñ", Send(char_key('ñ', "as", "s", "Ñ", 'ñ', 0xC0))),
        ("alt-1", "1", Send(char_key('1', "a", "", "1", '1', 0x31))),
        // La del teclado numérico: Windows no dice que escriba, porque está componiendo un
        // carácter por su número.
        ("alt-1", "", Leave),
        ("alt-0", "", Leave),
        (
            "ctrl-alt-f4",
            "",
            Send(named_key(Key::F(4), "ca", 0x73, 0x3E)),
        ),
        // Lo del sistema y lo que no escribe nada.
        ("alt-f4", "", Leave),
        ("alt-space", " ", Leave),
        ("cmd-a", "a", Leave),
        ("menu", "", Leave),
        ("f25", "", Leave),
        // Ctrl y Pausa: GPUI la llama por su carácter de control.
        ("ctrl-\u{3}", "", Leave),
        ("a", "", Leave),
    ];
    for win32 in [true, false] {
        for (keys, typed, expected) in &rows {
            let press = windows().press(&down(keys, typed), false, win32);
            assert_eq!(press, *expected, "{keys} que escribe {typed:?}");
        }
    }
}

/// Con Ctrl, lo que escribe depende de a quién va. A un programa de Windows, lo mismo
/// que le da Windows: un carácter de control, que `tg-vt` saca de la tecla, o nada. Los
/// otros dos formatos lo hacen ellos, y necesitan la letra.
#[test]
fn con_ctrl_el_texto_depende_del_formato() {
    let rows = [
        // Lo que da GPUI, lo que sale en win32 y lo que sale en los otros.
        ("ctrl-c", "", ('c', "c", "", "", 'c', 0x43), ("", "c")),
        // El acento de una muerta que sigue esperando no es suyo.
        ("ctrl-c", "´\u{3}", ('c', "c", "", "", 'c', 0x43), ("", "c")),
        ("ctrl-i", "", ('i', "c", "", "", 'i', 0x49), ("", "i")),
        (
            "ctrl-shift-a",
            "",
            ('a', "cs", "", "", 'a', 0x41),
            ("s", "A"),
        ),
        ("ctrl--", "", ('-', "c", "", "", '-', 0xBD), ("", "-")),
        (
            "ctrl-_",
            "",
            ('-', "cs", "s", "\u{1f}", '-', 0xBD),
            ("s", "_"),
        ),
        (
            "ctrl-^",
            "",
            ('`', "cs", "s", "\u{1e}", '`', 0xBA),
            ("s", "^"),
        ),
        ("ctrl-&", "", ('6', "cs", "", "", '6', 0x36), ("s", "&")),
        ("ctrl-ñ", "", ('ñ', "c", "", "", 'ñ', 0xC0), ("", "ñ")),
        ("ctrl-space", " ", (' ', "c", "", " ", ' ', 0x20), ("", " ")),
        ("ctrl-alt-a", "", ('a', "ca", "", "", 'a', 0x41), ("", "a")),
    ];
    for (keys, typed, (ch, held, consumed, text, plain, vk), other) in rows {
        let press = |win32| windows().press(&down(keys, typed), false, win32);
        let expected = char_key(ch, held, consumed, text, plain, vk);
        assert_eq!(press(true), Send(expected), "{keys}, win32");
        let (consumed, text) = other;
        let expected = char_key(ch, held, consumed, text, plain, vk);
        assert_eq!(press(false), Send(expected), "{keys}, los demás");
    }
}

/// En macOS las teclas con nombre traen también su carácter, y Option compone.
#[test]
fn en_macos() {
    let mac = without_layout(OperatingSystem::Mac);
    let write = |ch, held, consumed, text, vk| Write(char_key(ch, held, consumed, text, ch, vk));
    let rows = [
        ("enter", "\n", Send(named_key(Key::Enter, "", 13, 28))),
        ("shift-tab", "\t", Send(named_key(Key::Tab, "s", 9, 15))),
        ("space", " ", write(' ', "", "", " ", 0x20)),
        ("ñ", "ñ", write('ñ', "", "", "ñ", 0)),
        ("Ñ", "Ñ", write('ñ', "s", "s", "Ñ", 0)),
        ("alt-2", "@", write('2', "", "", "@", 0x32)),
        ("alt-`", "[", write('`', "", "", "[", 0)),
        ("alt-shift-7", "\\", write('7', "s", "s", "\\", 0x37)),
        ("alt-e", "´", write('e', "", "", "´", 0x45)),
        // Una que no escribe sigue siendo Alt.
        (
            "alt-left",
            "",
            Send(named_key(Key::ArrowLeft, "a", 0x25, 0x4B)),
        ),
        ("alt-enter", "\n", Send(named_key(Key::Enter, "a", 13, 28))),
        ("ctrl-c", "", Send(char_key('c', "c", "", "c", 'c', 0x43))),
        (
            "ctrl-alt-c",
            "",
            Send(char_key('c', "ca", "", "c", 'c', 0x43)),
        ),
        ("cmd-c", "", Leave),
        ("alt-space", "\u{a0}", write(' ', "", "", "\u{a0}", 0x20)),
        // Una letra griega que sale de Option no es la de la tecla.
        ("alt-z", "Ω", write('z', "", "", "Ω", 0x5A)),
    ];
    for (keys, typed, expected) in rows {
        let press = mac.press(&down(keys, typed), false, false);
        assert_eq!(press, expected, "{keys} que escribe {typed:?}");
    }
}

/// En Linux, GPUI nombra una tecla que no es ASCII por su sitio en un teclado de EE. UU.
#[test]
fn en_linux() {
    let linux = without_layout(OperatingSystem::Linux);
    let write =
        |ch, held, consumed, text, plain, vk| Write(char_key(ch, held, consumed, text, plain, vk));
    let rows = [
        ("a", "a", write('a', "", "", "a", 'a', 0x41)),
        (";", "ñ", write('ñ', "", "", "ñ", 'ñ', 0)),
        (":", "Ñ", write('ñ', "s", "s", "Ñ", 'ñ', 0)),
        ("f", "ф", write('f', "", "", "ф", 'ф', 0x46)),
        ("shift-F", "Ф", write('f', "s", "s", "Ф", 'ф', 0x46)),
        ("[", "х", write('[', "", "", "х", 'х', 0)),
        ("{", "Х", write('{', "s", "s", "Х", 'х', 0)),
        // AltGr no se cuenta.
        ("@", "@", write('@', "", "", "@", '@', 0)),
        // Lo que sale de una tecla muerta trae el nombre de la letra.
        ("eacute", "é", Write(text("é"))),
        ("dead_acute", "", Leave),
        // El teclado numérico.
        ("add", "+", write('+', "", "", "+", '+', 0)),
        ("5", "5", write('5', "", "", "5", '5', 0x35)),
        // Con Ctrl y con Alt trae lo que escribiría, y no lo escribe.
        ("ctrl-1", "1", Send(char_key('1', "c", "", "1", '1', 0x31))),
        ("ctrl-;", "ñ", Send(char_key('ñ', "c", "", "ñ", 'ñ', 0))),
        ("ctrl-_", "_", Send(char_key('_', "c", "", "_", '_', 0))),
        ("alt-a", "a", Send(char_key('a', "a", "", "a", 'a', 0x41))),
        // Que no diga qué escribe solo quiere decir algo en Windows.
        ("alt-1", "", Send(char_key('1', "a", "", "1", '1', 0x31))),
        ("alt-f4", "", Send(named_key(Key::F(4), "a", 0x73, 0x3E))),
        ("cmd-a", "a", Leave),
        // Solo Windows da el acento con la tecla de detrás.
        ("enter", "´\r", Send(named_key(Key::Enter, "", 13, 28))),
    ];
    for (keys, typed, expected) in rows {
        let mut event = down(keys, typed);
        event.prefer_character_input = false;
        let press = linux.press(&event, false, false);
        assert_eq!(press, expected, "{keys} que escribe {typed:?}");
    }
    // Una tecla que GPUI vuelve a dar, porque no era el principio de un atajo, lleva
    // siempre la marca de escribir. Con Alt sigue sin escribir.
    let mut again = down("alt-a", "a");
    again.prefer_character_input = true;
    let expected = char_key('a', "a", "", "a", 'a', 0x41);
    assert_eq!(linux.press(&again, false, false), Send(expected));
    let mut again = down("ctrl-alt-a", "a");
    again.prefer_character_input = true;
    let expected = char_key('a', "ca", "", "a", 'a', 0x41);
    assert_eq!(linux.press(&again, false, false), Send(expected));
}

#[test]
fn el_bloqueo_de_mayusculas_es_un_estado_y_no_se_gasta() {
    let caps = |keys, typed, win32| windows().press(&down(keys, typed), true, win32);
    let upper = char_key('a', "L", "", "A", 'a', 0x41);
    assert_eq!(caps("a", "A", true), Write(upper));
    let lower = char_key('a', "Ls", "s", "a", 'a', 0x41);
    assert_eq!(caps("shift-a", "a", true), Write(lower));
    let named = named_key(Key::Enter, "L", 13, 28);
    assert_eq!(caps("enter", "", true), Send(named));
    // Ctrl+C es la misma con él puesto.
    let ctrl_c = char_key('c', "Lc", "", "c", 'c', 0x43);
    assert_eq!(caps("ctrl-c", "", false), Send(ctrl_c));

    // La Ñ que da Linux es de Mayús solo si no es del bloqueo.
    let linux = without_layout(OperatingSystem::Linux);
    let press = |keys, typed| linux.press(&down(keys, typed), true, false);
    let expected = char_key('ñ', "L", "", "Ñ", 'ñ', 0);
    assert_eq!(press(";", "Ñ"), Write(expected));
    let expected = char_key('ñ', "Ls", "s", "ñ", 'ñ', 0);
    assert_eq!(press(":", "ñ"), Write(expected));
    // Una letra sin mayúsculas no dice nada.
    let expected = char_key(';', "L", "", "ك", 'ك', 0);
    assert_eq!(press(";", "ك"), Write(expected));
}

#[test]
fn una_tecla_que_se_queda_pulsada_se_repite() {
    for (keys, typed) in [("a", "a"), ("left", ""), ("enter", "´\r")] {
        let mut event = down(keys, typed);
        event.is_held = true;
        let press = windows().press(&event, false, true);
        let (Send(event) | Write(event) | Accent(_, event)) = press else {
            panic!("{keys}");
        };
        assert_eq!(event.action, KeyAction::Repeat, "{keys}");
    }
}

/// Las teclas con nombre son las que sabe `tg-vt`, y dicen la misma tecla virtual y el
/// mismo código que deduciría él si aquí no se dijera nada.
#[test]
fn las_teclas_con_nombre_son_las_de_tg_vt() {
    let names = [
        "enter",
        "tab",
        "backspace",
        "escape",
        "insert",
        "delete",
        "home",
        "end",
        "pageup",
        "pagedown",
        "up",
        "down",
        "left",
        "right",
    ];
    let functions = (1..=24).map(|number| format!("f{number}"));
    let names = names.into_iter().map(str::to_owned).chain(functions);
    let mut seen = Vec::new();
    for name in names {
        let Send(event) = windows().press(&down(&name, ""), false, true) else {
            panic!("{name}");
        };
        let encode = |event: &KeyEvent| {
            let mut bytes = Vec::new();
            tg_vt::encode_win32_key(event, &mut bytes);
            assert!(!bytes.is_empty(), "{name}");
            bytes
        };
        let deduced = KeyEvent {
            physical: None,
            ..event.clone()
        };
        assert_eq!(encode(&event), encode(&deduced), "{name}");
        assert!(!seen.contains(&event.key), "{name} repite otra");
        seen.push(event.key);
    }
    assert_eq!(seen.len(), 38);
}

/// Las letras y las cifras tampoco se apartan de lo que deduce `tg-vt`.
#[test]
fn las_letras_y_las_cifras_dicen_la_tecla_virtual_de_tg_vt() {
    let nowhere = without_layout(OperatingSystem::Linux);
    for ch in ('a'..='z').chain('0'..='9').chain([' ']) {
        let name = if ch == ' ' {
            "space".to_owned()
        } else {
            ch.to_string()
        };
        for keyboard in [&windows(), &nowhere] {
            let press = keyboard.press(&down(&name, &ch.to_string()), false, true);
            let Write(event) = press else {
                panic!("{name}");
            };
            let mut bytes = (Vec::new(), Vec::new());
            tg_vt::encode_win32_key(&event, &mut bytes.0);
            let deduced = KeyEvent {
                physical: None,
                ..event
            };
            tg_vt::encode_win32_key(&deduced, &mut bytes.1);
            assert_eq!(bytes.0, bytes.1, "{name}");
        }
    }
}

#[test]
fn al_soltarla_es_la_misma_sin_lo_que_ya_se_ha_soltado() {
    let pressed = char_key('a', "Lsc", "s", "A", 'a', 0x41);
    let held = stroke("shift-a", "").modifiers;
    let expected = KeyEvent {
        action: KeyAction::Release,
        ..char_key('a', "Ls", "s", "A", 'a', 0x41)
    };
    assert_eq!(release(pressed.clone(), held), expected);
    let expected = KeyEvent {
        action: KeyAction::Release,
        ..char_key('a', "L", "", "A", 'a', 0x41)
    };
    assert_eq!(release(pressed, gpui::Modifiers::default()), expected);
    let pressed = char_key('a', "a", "", "a", 'a', 0x41);
    for (held, still) in [("alt-a", "a"), ("a", "")] {
        let held = stroke(held, "").modifiers;
        assert_eq!(release(pressed.clone(), held).mods, mods(still));
    }
    // Lo que se pulsa después no era de ella: tampoco AltGr, que no se mandó.
    let pressed = char_key('2', "", "", "@", '2', 0x32);
    let held = stroke("ctrl-alt-2", "").modifiers;
    assert_eq!(release(pressed, held).mods, Modifiers::NONE);
}

/// Mayús cambia cómo se llama una tecla, y al soltarla puede no estar ya pulsada.
#[test]
fn la_tecla_es_la_misma_con_mayus_y_sin_ella() {
    for (one, other, key) in [
        ("shift-a", "a", 'a'),
        ("\"", "2", '2'),
        ("Ñ", "ñ", 'ñ'),
        ("ctrl-_", "-", '-'),
        ("ctrl-alt-2", "2", '2'),
        ("shift-space", "space", ' '),
    ] {
        for keys in [one, other] {
            let found = windows().key(&stroke(keys, ""));
            assert_eq!(found, Some(Key::Char(key)), "{keys}");
        }
    }
    let linux = without_layout(OperatingSystem::Linux);
    assert_eq!(linux.key(&stroke(":", "Ñ")), Some(Key::Char('ñ')));
    assert_eq!(linux.key(&stroke("up", "")), Some(Key::ArrowUp));
    assert_eq!(linux.key(&stroke("dead_acute", "")), None);
}

/// GPUI no dice la tecla virtual, pero sí qué signo hay en el sitio de cada uno de los
/// de EE. UU., que son siempre los de las mismas teclas.
#[test]
fn la_distribucion_sale_de_lo_que_contesta_gpui() {
    // Contesta como GPUI con esa distribución.
    let here = |layout: Layout| {
        move |asked: char| {
            let is_asked = |sign: &&Sign| [sign.plain, sign.shifted].contains(&asked);
            let us = US.iter().find(is_asked)?;
            let sign = layout.0.iter().find(|sign| sign.vk == us.vk)?;
            Some(if asked == us.plain {
                sign.plain
            } else {
                sign.shifted
            })
        }
    };
    let sorted = |layout: Layout| {
        let mut signs = layout.0;
        signs.sort_by_key(|sign| sign.vk);
        signs
    };
    let under = |layout: Layout| {
        move |shifted: char| {
            let sign = layout.0.iter().find(|sign| sign.shifted == shifted)?;
            Some(sign.plain)
        }
    };
    // La tecla de `<` está en España y no en EE. UU., donde `<` es Mayús y la coma.
    let read = Layout::read(here(spanish()), under(spanish()));
    assert_eq!(sorted(read), sorted(spanish()));
    let us = Layout(US.to_vec());
    let read = Layout::read(here(us.clone()), under(us.clone()));
    assert_eq!(sorted(read), sorted(us));
    // En Brasil, la de más es la de `\\` y `|`.
    let brazil = [
        ('ç', 'Ç', 0xBA),
        ('=', '+', 0xBB),
        (',', '<', 0xBC),
        ('-', '_', 0xBD),
        ('.', '>', 0xBE),
        (';', ':', 0xBF),
        ('\'', '"', 0xC0),
        ('´', '`', 0xDB),
        (']', '}', 0xDC),
        ('[', '{', 0xDD),
        ('~', '^', 0xDE),
        ('6', '¨', 0x36),
        ('\\', '|', 0xE2),
    ];
    let brazil = brazil.map(|(plain, shifted, vk)| Sign { plain, shifted, vk });
    let numbers = US.into_iter().filter(|us| us.vk < 0x40 && us.vk != 0x36);
    let brazil = Layout(numbers.chain(brazil).collect());
    let read = Layout::read(here(brazil.clone()), under(brazil.clone()));
    assert_eq!(sorted(read), sorted(brazil));
    // GPUI devuelve el mismo signo si no lo encuentra.
    assert_eq!(Layout::read(|_| None, Some), Layout::default());
}

/// Cómo se escribe un carácter en un teclado español: la tecla, como la quiere [`down`].
/// No están los que necesitan una tecla muerta.
#[cfg(all(windows, target_arch = "x86_64"))]
pub(crate) fn spanish_key(ch: char) -> String {
    const ALT_GR: [(char, char); 9] = [
        ('|', '1'),
        ('@', '2'),
        ('#', '3'),
        ('€', 'e'),
        ('[', '`'),
        (']', '+'),
        ('{', '´'),
        ('}', 'ç'),
        ('\\', 'º'),
    ];
    assert!(!['`', '^', '´', '¨', '~'].contains(&ch), "{ch} es muerta");
    if let Some((_, key)) = ALT_GR.iter().find(|(written, _)| *written == ch) {
        return format!("ctrl-alt-{key}");
    }
    match ch {
        ' ' => "space".into(),
        'A'..='Z' => format!("shift-{}", ch.to_ascii_lowercase()),
        // GPUI llama a un signo por lo que escribe, con Mayús o sin ella.
        _ => ch.into(),
    }
}
