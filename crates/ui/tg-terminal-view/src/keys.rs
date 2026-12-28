//! De una tecla de GPUI a la que entiende el núcleo.
//!
//! GPUI da el nombre de la tecla, los modificadores y lo que escribiría, y cada sistema
//! lo cuenta a su manera. Lo que falta aquí es lo que piden los tres formatos de `tg-vt`:
//! qué tecla es sin Mayús, qué modificadores se gastaron en escribir, y la tecla virtual
//! de Windows, que GPUI no da.
//!
//! No sabe nada de la vista ni manda nada: dice qué hay que hacer con la tecla.

use gpui::{App, KeyDownEvent, Keystroke, OperatingSystem};
use tg_vt::{Key, KeyAction, KeyEvent, Modifiers, PhysicalKey};

/// Qué hacer con una tecla que se pulsa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Press {
    /// No es para el programa: sigue su camino.
    Leave,
    /// Se manda ya, y nadie más la ve.
    Send(KeyEvent),
    /// Escribe [`KeyEvent::text`]. Se deja pasar, y el sistema dará ese texto, o no: es
    /// quien sabe si la tecla es muerta o es para un método de entrada.
    Write(KeyEvent),
    /// Una tecla que se manda ya, con una muerta delante que se ha quedado sin letra:
    /// antes va su acento. Se deja pasar, para que Windows olvide la muerta, y Windows
    /// dará el acento otra vez.
    Accent(String, KeyEvent),
}

/// El teclado de quien usa la app.
pub(crate) struct Keyboard {
    pub os: OperatingSystem,
    pub layout: Layout,
}

impl Keyboard {
    pub fn new(cx: &App) -> Self {
        let os = cx.platform_info().os;
        let mapper = cx.keyboard_mapper();
        let ask = |ch: char, by_place| {
            let stroke = Keystroke {
                key: ch.to_string(),
                ..Keystroke::default()
            };
            mapper.map_key_equivalent(stroke, by_place)
        };
        Self {
            os,
            // En los demás, GPUI no sabe de la distribución nada que sirva aquí.
            layout: match os {
                OperatingSystem::Windows => Layout::read(
                    |us| only_char(&ask(us, true).inner().key),
                    |shifted| only_char(ask(shifted, false).key()),
                ),
                _ => Layout::default(),
            },
        }
    }

    /// Lo que hay que hacer con una tecla pulsada, con las mayúsculas bloqueadas o no.
    /// `win32`: el programa recibe las teclas como las da Windows.
    pub fn press(&self, event: &KeyDownEvent, caps: bool, win32: bool) -> Press {
        let stroke = &event.keystroke;
        let held = stroke.modifiers;
        if held.platform || self.is_for_system(stroke) {
            return Press::Leave;
        }
        let action = if event.is_held {
            KeyAction::Repeat
        } else {
            KeyAction::Press
        };
        let mods = Modifiers {
            shift: held.shift,
            ctrl: held.control,
            alt: held.alt,
            super_key: false,
            caps_lock: caps,
        };
        let typed = stroke.key_char.as_deref();

        if let Some((key, physical)) = named(&stroke.key) {
            let event = KeyEvent {
                mods,
                action,
                physical: Some(physical),
                ..empty(key)
            };
            // Detrás de una muerta, Windows dice el acento con el carácter de control.
            let accent = typed.filter(|_| self.is_windows()).map(visible);
            return match accent {
                Some(accent) if !accent.is_empty() => Press::Accent(accent, event),
                _ => Press::Send(event),
            };
        }

        let typed = typed.filter(|typed| !typed.is_empty() && !typed.contains(char::is_control));
        let writes = match self.os {
            _ if !held.control && !held.alt => true,
            // AltGr, que Windows cuenta como Ctrl y Alt. Solo lo es si escribe algo que
            // sin ellos no.
            OperatingSystem::Windows => held.control && held.alt && event.prefer_character_input,
            // Option compone.
            OperatingSystem::Mac => !held.control,
            _ => false,
        };
        let Some(Pressed { sign, shift }) = self.pressed(stroke, caps) else {
            // Linux nombra así lo que sale de una tecla muerta.
            return match typed.filter(|_| writes) {
                Some(typed) => Press::Write(text(typed)),
                None => Press::Leave,
            };
        };
        // Lo que se escribe con AltGr o con Option no es la letra de la tecla.
        let is_composed = writes && (held.control || held.alt);
        let foreign = typed.and_then(only_char);
        let foreign = foreign.filter(|ch| !is_composed && is_beyond_latin(*ch));
        let event = KeyEvent {
            mods: Modifiers { shift, ..mods },
            unshifted: Some(foreign.map_or(sign.plain, lower)),
            action,
            physical: (sign.vk != 0).then_some(PhysicalKey {
                vk: sign.vk,
                scan: if sign.plain == ' ' { 0x39 } else { 0 },
            }),
            ..empty(Key::Char(sign.plain))
        };
        let with_text = |event: KeyEvent, text: Option<String>| KeyEvent {
            consumed_mods: Modifiers {
                shift: event.mods.shift && text.is_some(),
                ..Modifiers::NONE
            },
            text,
            ..event
        };

        let written = if shift { sign.shifted } else { sign.plain };
        if writes {
            let Some(typed) = typed else {
                return Press::Leave;
            };
            let mods = Modifiers {
                ctrl: false,
                alt: false,
                ..event.mods
            };
            Press::Write(with_text(KeyEvent { mods, ..event }, Some(typed.into())))
        } else if !held.control {
            // Con Alt, la tecla que en Windows no escribe es una cifra del teclado
            // numérico: Windows compone un carácter por su número y lo da al soltar Alt,
            // pero solo si nadie se queda las cifras.
            if self.is_windows() && typed.is_none() {
                return Press::Leave;
            }
            let typed = typed.and_then(only_char).unwrap_or(written);
            Press::Send(with_text(event, Some(typed.into())))
        } else if !win32 {
            Press::Send(with_text(event, Some(written.into())))
        } else {
            // Un programa de Windows espera el carácter que da Windows con Ctrl. El de una
            // letra lo pone `tg-vt`; aquí, el de los signos, que pueden pedir Mayús.
            let control = match written {
                '['..='_' => Some(char::from(written as u8 & 0x1F)),
                _ => None,
            };
            let text = typed.map(str::to_owned).or(control.map(String::from));
            Press::Send(with_text(event, text))
        }
    }

    /// Qué tecla es, la escriba lo que la escriba. Es la misma al pulsarla y al soltarla.
    pub fn key(&self, stroke: &Keystroke) -> Option<Key> {
        named(&stroke.key).map(|(key, _)| key).or_else(|| {
            let pressed = self.pressed(stroke, false)?;
            Some(Key::Char(pressed.sign.plain))
        })
    }

    fn is_windows(&self) -> bool {
        self.os == OperatingSystem::Windows
    }

    /// Alt+F4 y el menú de la ventana los hace Windows si nadie se queda la tecla.
    fn is_for_system(&self, stroke: &Keystroke) -> bool {
        let held = stroke.modifiers;
        let is_menu = held.alt && !held.control && ["f4", "space"].contains(&&*stroke.key);
        self.is_windows() && is_menu
    }

    /// La tecla de carácter que hay detrás de un nombre de GPUI, y si va con Mayús: GPUI
    /// quita Mayús de los signos y los llama por lo que escriben.
    fn pressed(&self, stroke: &Keystroke, caps: bool) -> Option<Pressed> {
        let shift = stroke.modifiers.shift;
        let typed = stroke.key_char.as_deref().and_then(only_char);
        if stroke.key == "space" {
            return Some(Pressed::letter(' ', shift));
        }
        let name = only_char(&stroke.key);
        // Windows llama a Ctrl+Pausa por su carácter de control, y no es una tecla de
        // carácter: `tg-vt` no tiene cómo decirla.
        if name.is_some_and(char::is_control) {
            return None;
        }
        let Some(name) = name else {
            // El teclado numérico de Linux: `add` y los demás.
            let typed = typed.filter(char::is_ascii_graphic)?;
            return Some(Pressed::letter(typed, shift));
        };
        if let Some(sign) = self.layout.0.iter().find(|sign| sign.plain == name) {
            return Some(Pressed { sign: *sign, shift });
        }
        if let Some(sign) = self.layout.0.iter().find(|sign| sign.shifted == name) {
            let sign = *sign;
            return Some(Pressed { sign, shift: true });
        }
        // macOS llama por su mayúscula a una letra con Mayús que no es ASCII, y se la quita.
        let shift = shift || (!self.is_windows() && name.is_uppercase());
        // Linux llama a la ñ por el signo que hay en su sitio en EE. UU.
        let is_elsewhere = name.is_ascii() && !name.is_ascii_alphabetic();
        match typed.filter(|ch| is_elsewhere && ch.is_alphabetic()) {
            Some(letter) => {
                let shift = shift || letter.is_uppercase() != (caps && has_case(letter));
                let name = if is_beyond_latin(letter) {
                    name
                } else {
                    letter
                };
                Some(Pressed::letter(name, shift))
            }
            None => Some(Pressed::letter(name, shift)),
        }
    }
}

/// Una tecla de carácter que se ha pulsado.
struct Pressed {
    sign: Sign,
    shift: bool,
}

impl Pressed {
    /// Una letra, o un signo del que no se sabe qué más hay en su tecla.
    fn letter(ch: char, shift: bool) -> Self {
        let plain = lower(ch);
        let mut upper = plain.to_uppercase();
        let shifted = match (upper.next(), upper.next()) {
            (Some(upper), None) => upper,
            _ => plain,
        };
        // En Windows, la tecla virtual de una letra y de una cifra es su carácter.
        let vk = match shifted {
            'A'..='Z' | '0'..='9' | ' ' => shifted as u16,
            _ => 0,
        };
        Self {
            sign: Sign { plain, shifted, vk },
            shift,
        }
    }
}

/// Texto que no viene de ninguna tecla: de un método de entrada o de una tecla muerta.
pub(crate) fn text(text: &str) -> KeyEvent {
    KeyEvent {
        text: Some(text.to_owned()),
        // En win32, la tecla virtual 0 es la de un carácter que llega solo.
        physical: Some(PhysicalKey { vk: 0, scan: 0 }),
        ..empty(Key::Unidentified)
    }
}

/// Una flecha de arriba o de abajo que se pulsa y se suelta: una línea de la rueda.
pub(crate) fn arrow(up: bool) -> impl Iterator<Item = KeyEvent> {
    let named = named(if up { "up" } else { "down" });
    let actions = [KeyAction::Press, KeyAction::Release];
    actions.into_iter().filter_map(move |action| {
        let (key, physical) = named?;
        Some(KeyEvent {
            action,
            physical: Some(physical),
            ..empty(key)
        })
    })
}

/// La tecla `pressed` cuando se suelta, con los modificadores que sigan pulsados.
pub(crate) fn release(pressed: KeyEvent, held: gpui::Modifiers) -> KeyEvent {
    let still = |mods: Modifiers| Modifiers {
        shift: mods.shift && held.shift,
        ctrl: mods.ctrl && held.control,
        alt: mods.alt && held.alt,
        ..mods
    };
    KeyEvent {
        mods: still(pressed.mods),
        consumed_mods: still(pressed.consumed_mods),
        action: KeyAction::Release,
        ..pressed
    }
}

/// Lo que se ve de un texto: sin los caracteres de control.
pub(crate) fn visible(text: &str) -> String {
    text.chars().filter(|ch| !ch.is_control()).collect()
}

fn empty(key: Key) -> KeyEvent {
    KeyEvent {
        key,
        mods: Modifiers::NONE,
        consumed_mods: Modifiers::NONE,
        text: None,
        unshifted: None,
        action: KeyAction::Press,
        physical: None,
    }
}

/// Las teclas que tienen nombre en `tg-vt`, con su tecla virtual y su código de
/// exploración en Windows. Los de las que no escriben no dependen de la distribución.
fn named(name: &str) -> Option<(Key, PhysicalKey)> {
    let (key, vk, scan) = match name {
        "enter" => (Key::Enter, 0x0D, 0x1C),
        "tab" => (Key::Tab, 0x09, 0x0F),
        "backspace" => (Key::Backspace, 0x08, 0x0E),
        "escape" => (Key::Escape, 0x1B, 0x01),
        "insert" => (Key::Insert, 0x2D, 0x52),
        "delete" => (Key::Delete, 0x2E, 0x53),
        "home" => (Key::Home, 0x24, 0x47),
        "end" => (Key::End, 0x23, 0x4F),
        "pageup" => (Key::PageUp, 0x21, 0x49),
        "pagedown" => (Key::PageDown, 0x22, 0x51),
        "up" => (Key::ArrowUp, 0x26, 0x48),
        "down" => (Key::ArrowDown, 0x28, 0x50),
        "left" => (Key::ArrowLeft, 0x25, 0x4B),
        "right" => (Key::ArrowRight, 0x27, 0x4D),
        _ => {
            let number: u8 = name.strip_prefix('f')?.parse().ok()?;
            let scan = match number {
                1..=10 => 0x3A + u16::from(number),
                11 => 0x57,
                12 => 0x58,
                13..=24 => 0,
                _ => return None,
            };
            (Key::F(number), 0x6F + u16::from(number), scan)
        }
    };
    Some((key, PhysicalKey { vk, scan }))
}

fn only_char(text: &str) -> Option<char> {
    let mut chars = text.chars();
    chars.next().filter(|_| chars.next().is_none())
}

fn lower(ch: char) -> char {
    let mut lower = ch.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(lower), None) => lower,
        _ => ch,
    }
}

fn has_case(ch: char) -> bool {
    ch.is_lowercase() || ch.is_uppercase()
}

/// Una letra de otro alfabeto: cirílico, griego y los demás.
fn is_beyond_latin(ch: char) -> bool {
    ch.is_alphabetic() && ch > '\u{24F}'
}

/// Los signos y las cifras de un teclado de Windows, cada uno con su tecla virtual.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Layout(pub Vec<Sign>);

/// Una tecla: lo que escribe sola y con Mayús.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Sign {
    pub plain: char,
    pub shifted: char,
    pub vk: u16,
}

const fn sign(plain: char, shifted: char, vk: u16) -> Sign {
    Sign { plain, shifted, vk }
}

/// Los de un teclado de EE. UU. Es la tabla con la que GPUI traduce los atajos
/// (`gpui_platform_windows`, `keyboard.rs`), así que se le puede preguntar por cada uno.
pub(crate) const US: [Sign; 21] = [
    sign('0', ')', 0x30),
    sign('1', '!', 0x31),
    sign('2', '@', 0x32),
    sign('3', '#', 0x33),
    sign('4', '$', 0x34),
    sign('5', '%', 0x35),
    sign('6', '^', 0x36),
    sign('7', '&', 0x37),
    sign('8', '*', 0x38),
    sign('9', '(', 0x39),
    sign(';', ':', 0xBA),
    sign('=', '+', 0xBB),
    sign(',', '<', 0xBC),
    sign('-', '_', 0xBD),
    sign('.', '>', 0xBE),
    sign('/', '?', 0xBF),
    sign('`', '~', 0xC0),
    sign('[', '{', 0xDB),
    sign('\\', '|', 0xDC),
    sign(']', '}', 0xDD),
    sign('\'', '"', 0xDE),
];

/// La tecla de más que tienen los teclados de Europa, entre Mayús y la Z.
const OEM_102: u16 = 0xE2;

impl Layout {
    /// La distribución de ahora. `at` dice qué hay donde un teclado de EE. UU. tiene un
    /// signo, y `under`, qué escribe sin Mayús la tecla que con ella escribe ese signo.
    pub fn read(at: impl Fn(char) -> Option<char>, under: impl Fn(char) -> Option<char>) -> Self {
        let signs = US
            .iter()
            .filter_map(|us| Some(sign(at(us.plain)?, at(us.shifted)?, us.vk)));
        let mut signs: Vec<Sign> = signs.collect();
        for shifted in ['>', '|'] {
            let plain = under(shifted).filter(|plain| *plain != shifted);
            let plain = plain.filter(|plain| signs.iter().all(|sign| sign.plain != *plain));
            signs.extend(plain.map(|plain| sign(plain, shifted, OEM_102)));
        }
        Self(signs)
    }
}

#[cfg(test)]
mod bytes;
#[cfg(test)]
pub(crate) mod tests;
