//! Las tablas de entrada: qué bytes salen de cada tecla y de cada evento de
//! ratón según los modos del programa y la regla de entrada.
//!
//! El corpus codifica teclas sueltas, siempre con la regla entera
//! ([`CORPUS_INPUT`](super::CORPUS_INPUT)); aquí está lo que le falta: el
//! ratón, Alt con caracteres de varios bytes, win32-input-mode y la regla con
//! un formato apagado. Cada tabla es un [`Case`], que ejecuta el mismo arnés,
//! con la regla con la que se crea su backend. No tienen archivo esperado:
//! toda entrada dice sus bytes.

use tg_vt::{
    InputConfig, InputEvent, Key, KeyAction, KeyEvent, Modifiers, MouseButton, MouseEvent,
    MouseEventKind, WheelDirection, encode_win32_key,
};

use super::{Builder, expect, feed, mode, s3_key_event};
use crate::case::{Case, InputExpect, InputProbe, Source, Step};

/// Una tabla de entrada.
pub struct InputTable {
    /// La regla de entrada con la que se crea el backend.
    pub config: InputConfig,
    /// Los pasos que ponen los modos y las entradas, con sus bytes.
    pub case: Case,
}

/// Todas las tablas de entrada. Los bytes del ratón, los de Alt y los de la
/// regla son los que manda libghostty-vt 1.0.2, medidos en el paquete P9.
pub fn input_tables() -> Vec<InputTable> {
    let without_kitty = InputConfig {
        kitty_keyboard: false,
        ..InputConfig::ALL
    };
    let without_win32 = InputConfig {
        win32_input: false,
        ..InputConfig::ALL
    };
    type Add = fn(&mut Builder);
    let groups: [(InputConfig, Add); 5] = [
        (InputConfig::ALL, mouse),
        (InputConfig::ALL, alt),
        (InputConfig::ALL, whole_rule),
        (without_kitty, rule_without_kitty),
        (without_win32, rule_without_win32),
    ];
    let mut tables = Vec::new();
    for (config, add) in groups {
        let mut builder = Builder::new(Source::P9);
        add(&mut builder);
        tables.extend(
            builder
                .cases
                .into_iter()
                .map(|case| InputTable { config, case }),
        );
    }
    tables
}

fn probe(label: impl Into<String>, event: InputEvent, expect: InputExpect) -> InputProbe {
    InputProbe {
        label: label.into(),
        event,
        expect,
    }
}

// --- Ratón -----------------------------------------------------------------

/// Los diez eventos de cada tabla del ratón, en este orden.
fn mouse_events() -> [(&'static str, MouseEventKind, (u16, u16)); 10] {
    use MouseEventKind::{Move, Press, Release, Wheel};
    let left = MouseButton::Left;
    [
        ("pulsar el izquierdo en (2,3)", Press(left), (2, 3)),
        ("soltar el izquierdo en (2,3)", Release(left), (2, 3)),
        (
            "pulsar el central en (0,0)",
            Press(MouseButton::Middle),
            (0, 0),
        ),
        (
            "pulsar el derecho en (0,0)",
            Press(MouseButton::Right),
            (0, 0),
        ),
        ("rueda arriba en (1,1)", Wheel(WheelDirection::Up), (1, 1)),
        ("rueda abajo en (1,1)", Wheel(WheelDirection::Down), (1, 1)),
        (
            "rueda a la izquierda en (1,1)",
            Wheel(WheelDirection::Left),
            (1, 1),
        ),
        (
            "rueda a la derecha en (1,1)",
            Wheel(WheelDirection::Right),
            (1, 1),
        ),
        ("mover a (4,2) con el izquierdo", Move(Some(left)), (4, 2)),
        ("mover a (4,2) sin botón", Move(None), (4, 2)),
    ]
}

/// Lo que sale de los ocho primeros [`mouse_events`] con `?1000`, `?1002` y
/// `?1003`, en el formato X11: `CSI M` y tres bytes.
const X11_BUTTONS: [&str; 8] = [
    "\x1b[M #$",
    "\x1b[M##$",
    "\x1b[M!!!",
    "\x1b[M\"!!",
    "\x1b[M`\"\"",
    "\x1b[Ma\"\"",
    "\x1b[Mb\"\"",
    "\x1b[Mc\"\"",
];

/// Lo mismo en SGR (`?1006`): la columna y la fila contando desde 1, en
/// decimal, y la `m` final al soltar.
const SGR_BUTTONS: [&str; 8] = [
    "\x1b[<0;3;4M",
    "\x1b[<0;3;4m",
    "\x1b[<1;1;1M",
    "\x1b[<2;1;1M",
    "\x1b[<64;2;2M",
    "\x1b[<65;2;2M",
    "\x1b[<66;2;2M",
    "\x1b[<67;2;2M",
];

/// Una tabla del ratón: con los modos `modes`, lo que sale de los ocho
/// primeros [`mouse_events`] (`buttons`) y de los dos de mover (`moves`).
fn mouse_table(
    b: &mut Builder,
    name: &'static str,
    modes: &str,
    buttons: [&str; 8],
    moves: [&str; 2],
) {
    // Un `feed` sin bytes no vale como paso.
    let steps = if modes.is_empty() {
        Vec::new()
    } else {
        vec![feed(modes)]
    };
    let probes = mouse_events()
        .into_iter()
        .zip(buttons.into_iter().chain(moves))
        .map(|((label, kind, (col, row)), bytes)| {
            let event = MouseEvent {
                kind,
                mods: Modifiers::NONE,
                col,
                row,
            };
            probe(label, InputEvent::Mouse(event), expect(Some(bytes)))
        })
        .collect();
    b.case_with_input(name, steps, probes, Vec::new());
}

fn mouse(b: &mut Builder) {
    // X10 (`?9`) solo manda las pulsaciones, sin la rueda.
    let x10 = |[press, _, middle, right, ..]: [&'static str; 8]| {
        [press, "", middle, right, "", "", "", ""]
    };
    let still = ["", ""];
    b.group("ratón");
    mouse_table(b, "raton-sin-modo", "", [""; 8], still);

    let drag = "\x1b[M@%#";
    let all = [drag, "\x1b[MC%#"];
    mouse_table(b, "raton-x10", "\x1b[?9h", x10(X11_BUTTONS), still);
    mouse_table(b, "raton-1000", "\x1b[?1000h", X11_BUTTONS, still);
    mouse_table(b, "raton-1002", "\x1b[?1002h", X11_BUTTONS, [drag, ""]);
    mouse_table(b, "raton-1003", "\x1b[?1003h", X11_BUTTONS, all);

    let drag = "\x1b[<32;5;3M";
    let all = [drag, "\x1b[<35;5;3M"];
    for (name, modes, buttons, moves) in [
        (
            "raton-x10-sgr",
            "\x1b[?9h\x1b[?1006h",
            x10(SGR_BUTTONS),
            still,
        ),
        (
            "raton-1000-sgr",
            "\x1b[?1000h\x1b[?1006h",
            SGR_BUTTONS,
            still,
        ),
        (
            "raton-1002-sgr",
            "\x1b[?1002h\x1b[?1006h",
            SGR_BUTTONS,
            [drag, ""],
        ),
        ("raton-1003-sgr", "\x1b[?1003h\x1b[?1006h", SGR_BUTTONS, all),
    ] {
        mouse_table(b, name, modes, buttons, moves);
    }
}

// --- Teclas ----------------------------------------------------------------

/// Una tecla de carácter como la da la vista: con Mayús, su texto va en
/// mayúscula también si no es ASCII, que es lo que no hace [`s3_key_event`].
fn char_key(ch: char, mods: Modifiers) -> InputEvent {
    let mut event = s3_key_event(Key::Char(ch), mods);
    if mods.shift {
        event.text = Some(ch.to_uppercase().to_string());
    }
    InputEvent::Key(event)
}

/// Alt pone un `ESC` delante, y con el teclado kitty va en el número de
/// modificadores.
///
/// El Alt de `KeyEvent` es el Alt lógico: si la tecla Option de macOS cuenta
/// como Alt lo decide la vista. En macOS, a libghostty hay que decírselo, y
/// se le olvida cada vez que su codificador toma los modos de la terminal:
/// por eso cada tecla va dos veces. Allí, además, con un carácter de varios
/// bytes mandaba el de sin Mayús si se le decía cuál es (nota 0004,
/// «Decisiones (2026-12-20), paquete P9, arreglo del CI de macOS»).
fn alt(b: &mut Builder) {
    let alt = Modifiers::ALT;
    let alt_shift = alt.union(Modifiers::SHIFT);
    let twice = |keys: &[(&str, char, Modifiers, &str)]| -> Vec<Step> {
        ["", ", otra vez"]
            .iter()
            .flat_map(|again| {
                keys.iter().map(move |(label, ch, mods, bytes)| {
                    let label = format!("{label}{again}");
                    Step::Input(probe(label, char_key(*ch, *mods), expect(Some(bytes))))
                })
            })
            .collect()
    };
    let mut steps = twice(&[
        ("Alt+a", 'a', alt, "\x1ba"),
        ("Alt+Shift+a", 'a', alt_shift, "\x1bA"),
        ("Alt+.", '.', alt, "\x1b."),
        ("Alt+1", '1', alt, "\x1b1"),
        ("Alt+ñ", 'ñ', alt, "\x1bñ"),
        ("Alt+Shift+ñ", 'ñ', alt_shift, "\x1bÑ"),
        ("Alt+Shift+я", 'я', alt_shift, "\x1bЯ"),
    ]);
    steps.push(feed("\x1b[>1u"));
    steps.extend(twice(&[
        ("Alt+a con kitty", 'a', alt, "\x1b[97;3u"),
        ("Alt+Shift+ñ con kitty", 'ñ', alt_shift, "\x1b[241;4u"),
    ]));
    b.group("teclas con Alt");
    b.case_with_input("teclas-con-alt", steps, Vec::new(), Vec::new());
}

const RULE: &str = "regla de entrada";
const ASK_KITTY: &str = "\x1b[>1u";
const ASK_WIN32: &str = "\x1b[?9001h";

fn escape(label: &str, bytes: &str) -> InputProbe {
    let event = InputEvent::Key(s3_key_event(Key::Escape, Modifiers::NONE));
    probe(label, event, expect(Some(bytes)))
}

/// La regla entera: el teclado kitty si el programa lo activó; si no,
/// win32-input-mode si lo pidió.
fn whole_rule(b: &mut Builder) {
    b.group(RULE);
    b.case_with_input(
        "regla-kitty",
        vec![
            Step::Input(escape("Esc antes de pedirlo", "\x1b")),
            feed(ASK_KITTY),
        ],
        vec![escape("Esc", "\x1b[27u")],
        Vec::new(),
    );
    b.case_with_input(
        "regla-win32",
        vec![feed(ASK_WIN32)],
        win32_keys(),
        vec![mode("win32-input-mode", |m| m.win32_input)],
    );
    b.case_with_input(
        "regla-kitty-y-win32",
        vec![feed(ASK_WIN32), feed(ASK_KITTY)],
        vec![escape("Esc", "\x1b[27u")],
        Vec::new(),
    );
}

/// Las teclas con win32-input-mode. Mayús+Intro, con los bytes que midió S4;
/// las demás, con los de [`encode_win32_key`], que tiene su propia tabla en
/// `tg-vt`: lo que se ve aquí es que el backend las manda por ahí, también al
/// soltarlas.
fn win32_keys() -> Vec<InputProbe> {
    let release = |event: KeyEvent| KeyEvent {
        action: KeyAction::Release,
        ..event
    };
    let shift_enter = s3_key_event(Key::Enter, Modifiers::SHIFT);
    let mut probes = vec![
        probe(
            "Shift+Intro",
            InputEvent::Key(shift_enter.clone()),
            expect(Some("\x1b[13;28;13;1;16;1_")),
        ),
        probe(
            "soltar Shift+Intro",
            InputEvent::Key(release(shift_enter)),
            expect(Some("\x1b[13;28;13;0;16;1_")),
        ),
    ];
    for (label, event) in [
        ("Intro", s3_key_event(Key::Enter, Modifiers::NONE)),
        ("Ctrl+Intro", s3_key_event(Key::Enter, Modifiers::CTRL)),
        ("Tab", s3_key_event(Key::Tab, Modifiers::NONE)),
        ("Shift+Tab", s3_key_event(Key::Tab, Modifiers::SHIFT)),
        ("Esc", s3_key_event(Key::Escape, Modifiers::NONE)),
        ("Retroceso", s3_key_event(Key::Backspace, Modifiers::NONE)),
        ("Arriba", s3_key_event(Key::ArrowUp, Modifiers::NONE)),
        ("Supr", s3_key_event(Key::Delete, Modifiers::NONE)),
        ("F5", s3_key_event(Key::F(5), Modifiers::NONE)),
        ("a", s3_key_event(Key::Char('a'), Modifiers::NONE)),
        ("Shift+a", s3_key_event(Key::Char('a'), Modifiers::SHIFT)),
        ("Ctrl+c", s3_key_event(Key::Char('c'), Modifiers::CTRL)),
        ("Alt+x", s3_key_event(Key::Char('x'), Modifiers::ALT)),
        ("ñ", s3_key_event(Key::Char('ñ'), Modifiers::NONE)),
        (
            "soltar a",
            release(s3_key_event(Key::Char('a'), Modifiers::NONE)),
        ),
    ] {
        let mut bytes = Vec::new();
        encode_win32_key(&event, &mut bytes);
        probes.push(probe(
            label,
            InputEvent::Key(event),
            InputExpect::Bytes(bytes),
        ));
    }
    probes
}

/// Sin el teclado kitty en la regla, el formato clásico aunque el programa lo
/// active.
fn rule_without_kitty(b: &mut Builder) {
    b.group(RULE);
    b.case_with_input(
        "regla-sin-kitty",
        vec![feed(ASK_KITTY)],
        vec![escape("Esc", "\x1b")],
        vec![mode("el programa activó el teclado kitty", |m| {
            m.kitty_keyboard.is_active()
        })],
    );
}

/// Sin win32-input-mode en la regla, el formato clásico aunque el programa lo
/// pida.
fn rule_without_win32(b: &mut Builder) {
    b.group(RULE);
    b.case_with_input(
        "regla-sin-win32",
        vec![feed(ASK_WIN32)],
        vec![probe(
            "Shift+Intro",
            InputEvent::Key(s3_key_event(Key::Enter, Modifiers::SHIFT)),
            InputExpect::KnownDifference {
                expected: b"\x1b[27;2;13~".to_vec(),
                xterm: b"\r".to_vec(),
            },
        )],
        vec![mode("el programa pidió win32-input-mode", |m| {
            m.win32_input
        })],
    );
}
