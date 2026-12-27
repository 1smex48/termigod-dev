//! Lo que recibe el programa por cada tecla de un teclado español, con el núcleo de
//! verdad y en los formatos que puede pedir.

// Los sistemas en los que `tg-vt-ghostty` no está vacío.
#![cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64"),
))]

use tg_testkit::{CORPUS_OPTIONS, Step, input_tables};
use tg_vt::{GridSize, InputConfig, InputEvent, Key, KeyEvent, TerminalBackend};
use tg_vt_ghostty::GhosttyBackend;

use super::tests::{down, stroke, windows};
use super::{Keyboard, Layout, Press, US, release, text};

/// Los cuatro formatos, con lo que los pide un programa. Del de kitty, lo mínimo, que es
/// lo que usan los agentes, y todo.
const FORMATS: [(&str, &str); 4] = [
    ("clásico", ""),
    ("kitty 1", "\x1b[>1u"),
    ("kitty 31", "\x1b[>31u"),
    ("win32", "\x1b[?9001h"),
];

fn backend(asked: &str) -> GhosttyBackend {
    let size = GridSize::new(20, 4).unwrap();
    let mut backend = GhosttyBackend::new(size, CORPUS_OPTIONS, InputConfig::ALL).unwrap();
    backend.feed(asked.as_bytes(), &mut Vec::new()).unwrap();
    backend
}

fn encode(backend: &mut GhosttyBackend, event: KeyEvent) -> String {
    let mut bytes = Vec::new();
    backend
        .encode_input(&InputEvent::Key(event), &mut bytes)
        .unwrap();
    String::from_utf8(bytes).unwrap()
}

/// La tecla que se manda, cuando el sistema da lo que se esperaba.
fn event(keys: &str, typed: &str, win32: bool) -> KeyEvent {
    match windows().press(&down(keys, typed), false, win32) {
        Press::Send(event) | Press::Write(event) => event,
        other => panic!("{keys}: {other:?}"),
    }
}

/// Cada fila: la tecla, lo que escribe y lo que sale en cada formato, con `^` en lugar de
/// Escape. Lo esperado sale de la especificación de cada uno; donde libghostty-vt hace
/// otra cosa va lo que hace, y está en la nota 0012.
#[test]
fn los_bytes_de_cada_tecla() {
    #[rustfmt::skip]
    let rows: &[(&str, &str, [&str; 4])] = &[
        ("a", "a", ["a", "a", "^[97;;97u", "^[65;0;97;1;0;1_"]),
        ("shift-a", "A", ["A", "A", "^[97:65;2;65u", "^[65;0;65;1;16;1_"]),
        ("ñ", "ñ", ["ñ", "ñ", "^[241;;241u", "^[192;0;241;1;0;1_"]),
        ("Ñ", "Ñ", ["Ñ", "Ñ", "^[241:209;2;209u", "^[192;0;209;1;16;1_"]),
        ("ç", "ç", ["ç", "ç", "^[231;;231u", "^[191;0;231;1;0;1_"]),
        ("\"", "\"", ["\"", "\"", "^[50:34;2;34u", "^[50;0;34;1;16;1_"]),
        ("space", " ", [" ", " ", "^[32;;32u", "^[32;57;32;1;0;1_"]),
        ("shift-space", " ", [" ", " ", "^[32;2;32u", "^[32;57;32;1;16;1_"]),
        // AltGr no lleva ningún modificador, en ninguno.
        ("ctrl-alt-2", "@", ["@", "@", "^[50;;64u", "^[50;0;64;1;0;1_"]),
        ("ctrl-alt-3", "#", ["#", "#", "^[51;;35u", "^[51;0;35;1;0;1_"]),
        ("ctrl-alt-1", "|", ["|", "|", "^[49;;124u", "^[49;0;124;1;0;1_"]),
        ("ctrl-alt-`", "[", ["[", "[", "^[96;;91u", "^[186;0;91;1;0;1_"]),
        ("ctrl-alt-´", "{", ["{", "{", "^[180;;123u", "^[222;0;123;1;0;1_"]),
        ("ctrl-alt-º", "\\", ["\\", "\\", "^[186;;92u", "^[220;0;92;1;0;1_"]),
        ("ctrl-alt-e", "€", ["€", "€", "^[101;;8364u", "^[69;0;8364;1;0;1_"]),
        // Detrás de una muerta: AltGr y 4, y el acento.
        ("space", "~", ["~", "~", "^[32;;126u", "^[32;57;126;1;0;1_"]),
        ("a", "á", ["á", "á", "^[97;;225u", "^[65;0;225;1;0;1_"]),
        ("ctrl-c", "", ["\u{3}", "^[99;5u", "^[99;5u", "^[67;0;3;1;8;1_"]),
        ("ctrl-_", "", ["\u{1f}", "^[45;6u", "^[45:95;6u", "^[189;0;31;1;24;1_"]),
        ("ctrl-space", " ", ["\0", "^[32;5u", "^[32;5u", "^[32;57;32;1;8;1_"]),
        // En el clásico serían Tab, Intro y nada: libghostty-vt usa la forma larga.
        ("ctrl-i", "", ["^[105;5u", "^[105;5u", "^[105;5u", "^[73;0;9;1;8;1_"]),
        ("ctrl-m", "", ["^[109;5u", "^[109;5u", "^[109;5u", "^[77;0;13;1;8;1_"]),
        ("ctrl-ñ", "", ["^[241;5u", "^[241;5u", "^[241;5u", "^[192;0;0;1;8;1_"]),
        ("alt-a", "a", ["^a", "^[97;3u", "^[97;3u", "^[65;0;97;1;2;1_"]),
        ("alt-ñ", "ñ", ["^ñ", "^[241;3u", "^[241;3u", "^[192;0;241;1;2;1_"]),
        ("enter", "", ["\r", "\r", "^[13u", "^[13;28;13;1;0;1_"]),
        ("shift-enter", "", ["^[27;2;13~", "^[13;2u", "^[13;2u", "^[13;28;13;1;16;1_"]),
        ("tab", "", ["\t", "\t", "^[9u", "^[9;15;9;1;0;1_"]),
        ("shift-tab", "", ["^[Z", "^[9;2u", "^[9;2u", "^[9;15;9;1;16;1_"]),
        ("backspace", "", ["\u{7f}", "\u{7f}", "^[127u", "^[8;14;8;1;0;1_"]),
        ("ctrl-backspace", "", ["\u{8}", "^[127;5u", "^[127;5u", "^[8;14;127;1;8;1_"]),
        ("escape", "", ["^", "^[27u", "^[27u", "^[27;1;27;1;0;1_"]),
        ("up", "", ["^[A", "^[A", "^[1;1:1A", "^[38;72;0;1;256;1_"]),
        ("ctrl-left", "", ["^[1;5D", "^[1;5D", "^[1;5:1D", "^[37;75;0;1;264;1_"]),
        ("delete", "", ["^[3~", "^[3~", "^[3~", "^[46;83;0;1;256;1_"]),
        ("f5", "", ["^[15~", "^[15~", "^[15~", "^[116;63;0;1;0;1_"]),
    ];
    let mut wrong = Vec::new();
    for (keys, typed, expected) in rows {
        for ((name, asked), expected) in FORMATS.into_iter().zip(expected) {
            let event = event(keys, typed, name == "win32");
            let bytes = encode(&mut backend(asked), event).replace('\x1b', "^");
            if bytes != *expected {
                wrong.push(format!(
                    "{keys} ({typed:?}), {name}: {bytes:?}, no {expected:?}"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Con un teclado de EE. UU., estos signos no piden Mayús, y con Ctrl tampoco escriben.
#[test]
fn los_signos_con_ctrl_de_un_teclado_de_estados_unidos() {
    let keyboard = Keyboard {
        os: gpui::OperatingSystem::Windows,
        layout: Layout(US.to_vec()),
    };
    for (keys, vk, control, classic) in [
        // En el clásico sería Escape: libghostty-vt usa la forma larga.
        ("ctrl-[", 219, 27, "\x1b[91;5u"),
        ("ctrl-\\", 220, 28, "\x1c"),
        ("ctrl-]", 221, 29, "\x1d"),
    ] {
        let bytes = |asked, win32| {
            let Press::Send(event) = keyboard.press(&down(keys, ""), false, win32) else {
                panic!("{keys}");
            };
            encode(&mut backend(asked), event)
        };
        let expected = format!("\x1b[{vk};0;{control};1;8;1_");
        assert_eq!(bytes("\x1b[?9001h", true), expected, "{keys}");
        assert_eq!(bytes("", false), classic, "{keys}");
    }
}

/// El texto de un método de entrada: tal cual, y en win32 un carácter detrás de otro con
/// la tecla virtual 0.
#[test]
fn los_bytes_de_un_texto_suelto() {
    let all = "^[0;0;26085;1;0;1_^[0;0;26412;1;0;1_";
    for ((name, asked), expected) in FORMATS.into_iter().zip(["日本", "日本", "日本", all]) {
        let bytes = encode(&mut backend(asked), text("日本")).replace('\x1b', "^");
        assert_eq!(bytes, expected, "{name}");
    }
}

#[test]
fn los_bytes_de_repetir_y_de_soltar() {
    // De la «a» y de la flecha: repetir y soltar.
    #[rustfmt::skip]
    let rows = [
        ("a", "a", [["a", ""], ["a", ""], ["^[97;1:2;97u", "^[97;1:3u"],
            ["^[65;0;97;1;0;1_", "^[65;0;97;0;0;1_"]]),
        ("up", "", [["^[A", ""], ["^[A", ""], ["^[1;1:2A", "^[1;1:3A"],
            ["^[38;72;0;1;256;1_", "^[38;72;0;0;256;1_"]]),
    ];
    for (keys, typed, expected) in rows {
        for ((name, asked), expected) in FORMATS.into_iter().zip(expected) {
            let mut held = down(keys, typed);
            held.is_held = true;
            let press = windows().press(&held, false, name == "win32");
            let (Press::Send(event) | Press::Write(event)) = press else {
                panic!("{keys}");
            };
            let up = release(event.clone(), gpui::Modifiers::default());
            let mut backend = backend(asked);
            let bytes = [event, up].map(|event| encode(&mut backend, event).replace('\x1b', "^"));
            assert_eq!(bytes, expected, "{keys}, {name}");
        }
    }
}

/// Las teclas de las tablas de `tg-testkit`, que son las que comprueban a `tg-vt`, salen
/// iguales de aquí, y con los mismos bytes.
#[test]
fn las_teclas_de_tg_testkit_salen_iguales() {
    let mut seen = 0;
    for table in input_tables() {
        let size = GridSize::new(20, 4).unwrap();
        let mut backend = GhosttyBackend::new(size, CORPUS_OPTIONS, table.config).unwrap();
        for step in &table.case.steps {
            let probe = match step {
                Step::Feed(bytes) => {
                    backend.feed(bytes, &mut Vec::new()).unwrap();
                    continue;
                }
                Step::Input(probe) => probe,
                _ => continue,
            };
            let InputEvent::Key(expected) = &probe.event else {
                continue;
            };
            seen += 1;
            let (keys, typed) = as_gpui(expected);
            // Las tablas dan siempre la letra, también con Ctrl. Con win32 aquí no va: es
            // lo que se comprueba arriba.
            let pressed = event(&keys, &typed, false);
            let event = match expected.action {
                tg_vt::KeyAction::Release => release(pressed, stroke(&keys, "").modifiers),
                _ => pressed,
            };
            // La tecla virtual, las tablas la dejan para que la deduzca `tg-vt`.
            let physical = expected.physical;
            let same = KeyEvent {
                physical,
                ..event.clone()
            };
            assert_eq!(same, *expected, "{}: {}", table.case.name, probe.label);
            // La de la ñ no la puede deducir, y aquí sí se sabe.
            let bytes = encode(&mut backend, event).into_bytes();
            let by_table = probe.expect.expected().unwrap();
            if probe.label == "ñ" && table.case.name.contains("win32") {
                assert_eq!(bytes, b"\x1b[192;0;241;1;0;1_");
            } else {
                assert_eq!(bytes, by_table, "{}: {}", table.case.name, probe.label);
            }
        }
    }
    assert!(seen >= 38, "{seen}");
}

/// Cómo da GPUI en Windows, con el teclado español, la tecla de una de las tablas.
fn as_gpui(event: &KeyEvent) -> (String, String) {
    let held = event.mods;
    let (name, shift) = match event.key {
        Key::Enter => ("enter".to_owned(), held.shift),
        Key::Tab => ("tab".to_owned(), held.shift),
        Key::Escape => ("escape".to_owned(), held.shift),
        Key::Backspace => ("backspace".to_owned(), held.shift),
        Key::ArrowUp => ("up".to_owned(), held.shift),
        Key::Delete => ("delete".to_owned(), held.shift),
        Key::F(number) => (format!("f{number}"), held.shift),
        // Una letra que no es ASCII: en la tecla de un signo, GPUI dice lo que escribe y
        // quita Mayús.
        Key::Char('ñ') if held.shift => ("Ñ".to_owned(), false),
        Key::Char(ch) => (ch.to_string(), held.shift),
        other => panic!("{other:?}"),
    };
    let prefix = [(held.ctrl, "ctrl-"), (held.alt, "alt-"), (shift, "shift-")];
    let held: String = prefix
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect();
    // Con Ctrl, Windows no da ninguna letra.
    let typed = event.text.clone().filter(|_| !event.mods.ctrl);
    (held + &name, typed.unwrap_or_default())
}
