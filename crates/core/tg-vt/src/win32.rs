//! El codificador de win32-input-mode, común a los núcleos.
//!
//! Con win32-input-mode (`ESC [ ? 9001 h`), cada tecla viaja como el registro
//! de teclado de la consola de Windows (`KEY_EVENT_RECORD`), en una secuencia
//! de seis números:
//!
//! ```text
//! ESC [ Vk ; Sc ; Uc ; Kd ; Cs ; Rc _
//! ```
//!
//! `Vk` es la tecla virtual; `Sc`, el código de exploración; `Uc`, el
//! carácter, como una unidad de UTF-16 en decimal; `Kd`, 1 al pulsar y 0 al
//! soltar; `Cs`, el estado de los modificadores (`dwControlKeyState`); y
//! `Rc`, cuántas veces se repite.
//!
//! **Medido** (prototipo S4, `spikes/s4-conpty/src/cases.rs:590` y `:856`,
//! y sus resultados, `spikes/s4-conpty/resultados/ultima-ejecucion.md` y
//! `par-1.25.md`, caso `shift-enter-win32`): Mayús+Intro es
//! `ESC [ 13 ; 28 ; 13 ; 1 ; 16 ; 1 _` al pulsar y
//! `ESC [ 13 ; 28 ; 13 ; 0 ; 16 ; 1 _` al soltar, y un programa que lee los
//! registros de la consola lo recibe como tecla virtual `0x0d`, carácter
//! `0x0d` y Mayús (`0x10`), al pulsar y al soltar, con pwsh, cmd y bash, a
//! través del ConPTY de Windows y del par 1.24 y 1.25. Ningún otro valor de
//! este módulo está medido: las demás teclas virtuales, los códigos de
//! exploración y los bits de `Cs` son los de la documentación de Windows,
//! deducidos y sin probar contra un programa.

use crate::{Key, KeyAction, KeyEvent, Modifiers};

/// `RIGHT_ALT_PRESSED` de `dwControlKeyState`.
const RIGHT_ALT_PRESSED: u16 = 0x0001;
/// `LEFT_ALT_PRESSED`.
const LEFT_ALT_PRESSED: u16 = 0x0002;
/// `LEFT_CTRL_PRESSED`.
const LEFT_CTRL_PRESSED: u16 = 0x0008;
/// `SHIFT_PRESSED`. Medido en S4 con Mayús+Intro.
const SHIFT_PRESSED: u16 = 0x0010;
/// `CAPSLOCK_ON`.
const CAPSLOCK_ON: u16 = 0x0080;
/// `ENHANCED_KEY`: las flechas, Inicio, Fin, Re Pág, Av Pág, Insertar y
/// Suprimir del bloque propio, no las del teclado numérico.
const ENHANCED_KEY: u16 = 0x0100;

/// La tecla física deducida de una tecla lógica, cuando se puede.
struct Deduced {
    /// Tecla virtual. 0 si no se sabe.
    vk: u16,
    /// Código de exploración. 0 si depende de la distribución del teclado.
    scan: u16,
}

/// Añade a `out` la tecla `event` en win32-input-mode: una secuencia
/// `ESC [ Vk ; Sc ; Uc ; Kd ; Cs ; Rc _` por cada unidad de UTF-16 de su
/// carácter.
///
/// Cómo sale cada número:
///
/// - **`Vk` y `Sc`** salen de [`KeyEvent::physical`] si lo trae. Si no, se
///   deducen de [`KeyEvent::key`] con las tablas de Windows: Intro (13 y
///   28, medido), tabulador (9 y 15), retroceso (8 y 14), Escape (27 y 1),
///   barra espaciadora (32 y 57), las flechas, Inicio, Fin, Re Pág, Av Pág,
///   Insertar y Suprimir, y de F1 a F12 con su código de exploración; de F13
///   a F24 con código 0; las letras y las cifras con su tecla virtual (la
///   de la letra en mayúscula, o la de la cifra) y código 0, porque dónde
///   está cada una depende de la distribución del teclado; y cualquier otro
///   carácter, o una tecla sin identificar, con tecla virtual 0 y código 0.
///   Es la forma de Windows para el texto que no viene de una tecla, como
///   el de un método de entrada.
/// - **`Uc`** es el carácter: el de [`KeyEvent::text`] si trae alguno. Si
///   no, el que da Windows con esa tecla: 13 con Intro (10 con Ctrl), 9 con
///   el tabulador, 8 con el retroceso (127 con Ctrl), 27 con Escape, el
///   carácter de control con Ctrl más una letra (1 con la A, 26 con la Z) o
///   más `[`, `\`, `]`, `^` o `_` (de 27 a 31; Ctrl+[ es el Escape de vim),
///   y el carácter de la tecla con [`Key::Char`] (en mayúscula si es una
///   letra y Mayús o el bloqueo de mayúsculas, uno solo, están puestos). Las
///   demás teclas van con 0, y Ctrl con cualquier otro carácter, también:
///   Ctrl+@, el carácter nulo, o Ctrl con `-`, `/` o `.`, sin tecla física,
///   no tienen nada que mandar. GPUI no da el carácter de control de ninguna
///   de estas teclas (lo quita del texto) ni la tecla física, así que estos
///   caracteres salen de aquí.
/// - **Un carácter fuera del plano básico** no cabe en una unidad de UTF-16:
///   sale en dos secuencias iguales salvo en `Uc`, una por cada mitad del
///   par sustituto, que es como la consola de Windows entrega esos
///   caracteres en dos registros seguidos. Un texto de varios caracteres
///   sale igual, una secuencia por unidad.
/// - **`Kd`** es 1 al pulsar y al repetirse, y 0 al soltar.
/// - **`Cs`**: Mayús es `SHIFT_PRESSED` (0x10, medido); Ctrl,
///   `LEFT_CTRL_PRESSED` (0x08), y Alt, `LEFT_ALT_PRESSED` (0x02), porque
///   [`Modifiers`] no dice el lado y el izquierdo es el que se usa para los
///   atajos; Ctrl y Alt gastados en el texto
///   ([`KeyEvent::consumed_mods`]) son AltGr, que Windows da como
///   `RIGHT_ALT_PRESSED` más `LEFT_CTRL_PRESSED` (0x01 y 0x08); el bloqueo de
///   mayúsculas es `CAPSLOCK_ON` (0x80); y las flechas, Inicio, Fin, Re Pág,
///   Av Pág, Insertar y Suprimir llevan `ENHANCED_KEY` (0x100). La tecla de
///   Windows no tiene bit. El bloqueo del teclado numérico (`NUMLOCK_ON`,
///   0x20) no se manda nunca, porque GPUI no lo da.
/// - **`Rc`** es siempre 1: Windows entrega cada repetición del teclado como
///   un registro de pulsar más.
///
/// No añade nada si la tecla no se puede mandar: una tecla de función fuera
/// de F1 a F24, o una tecla sin tecla virtual y sin carácter.
///
/// ```
/// use tg_vt::{Key, KeyAction, KeyEvent, Modifiers, encode_win32_key};
///
/// let shift_enter = KeyEvent {
///     key: Key::Enter,
///     mods: Modifiers::SHIFT,
///     consumed_mods: Modifiers::NONE,
///     text: None,
///     unshifted: None,
///     action: KeyAction::Press,
///     physical: None,
/// };
/// let mut out = Vec::new();
/// encode_win32_key(&shift_enter, &mut out);
/// assert_eq!(out, b"\x1b[13;28;13;1;16;1_");
/// ```
pub fn encode_win32_key(event: &KeyEvent, out: &mut Vec<u8>) {
    if let Key::F(number) = event.key
        && !(1..=24).contains(&number)
    {
        return;
    }
    let (vk, scan) = match event.physical {
        Some(physical) => (physical.vk, physical.scan),
        None => {
            let deduced = deduce(event.key);
            (deduced.vk, deduced.scan)
        }
    };
    let text = match &event.text {
        Some(text) if !text.is_empty() => Some(text.clone()),
        _ => fallback_char(event.key, event.mods).map(String::from),
    };
    let mut units: Vec<u16> = text.iter().flat_map(|text| text.encode_utf16()).collect();
    if units.is_empty() {
        if vk == 0 {
            return;
        }
        units.push(0);
    }
    let down = u8::from(event.action != KeyAction::Release);
    let state = control_state(event);
    for unit in units {
        let sequence = format!("\x1b[{vk};{scan};{unit};{down};{state};1_");
        out.extend_from_slice(sequence.as_bytes());
    }
}

/// La tecla virtual y el código de exploración de una tecla lógica, según
/// las tablas de Windows. Deducido: solo Intro está medido.
fn deduce(key: Key) -> Deduced {
    let (vk, scan) = match key {
        Key::Enter => (0x0d, 0x1c),
        Key::Tab => (0x09, 0x0f),
        Key::Backspace => (0x08, 0x0e),
        Key::Escape => (0x1b, 0x01),
        Key::Char(' ') => (0x20, 0x39),
        Key::Insert => (0x2d, 0x52),
        Key::Delete => (0x2e, 0x53),
        Key::Home => (0x24, 0x47),
        Key::End => (0x23, 0x4f),
        Key::PageUp => (0x21, 0x49),
        Key::PageDown => (0x22, 0x51),
        Key::ArrowUp => (0x26, 0x48),
        Key::ArrowDown => (0x28, 0x50),
        Key::ArrowLeft => (0x25, 0x4b),
        Key::ArrowRight => (0x27, 0x4d),
        Key::F(number @ 1..=10) => (0x6f + u16::from(number), 0x3a + u16::from(number)),
        Key::F(11) => (0x7a, 0x57),
        Key::F(12) => (0x7b, 0x58),
        Key::F(number @ 13..=24) => (0x6f + u16::from(number), 0),
        Key::Char(letter) if letter.is_ascii_alphabetic() => {
            (u16::from(letter.to_ascii_uppercase() as u8), 0)
        }
        Key::Char(digit) if digit.is_ascii_digit() => (u16::from(digit as u8), 0),
        Key::Char(_) | Key::F(_) | Key::Unidentified => (0, 0),
    };
    Deduced { vk, scan }
}

/// El carácter que da Windows con una tecla que no trae texto.
fn fallback_char(key: Key, mods: Modifiers) -> Option<char> {
    let control = mods.ctrl && !mods.alt;
    match key {
        Key::Enter if control => Some('\n'),
        Key::Enter => Some('\r'),
        Key::Tab => Some('\t'),
        Key::Backspace if control => Some('\u{7f}'),
        Key::Backspace => Some('\u{8}'),
        Key::Escape => Some('\u{1b}'),
        Key::Char(letter) if letter.is_ascii_alphabetic() && control => {
            Some(char::from(letter.to_ascii_uppercase() as u8 - b'@'))
        }
        // Los signos de la columna de las mayúsculas en ASCII dan el carácter
        // de control de su posición, como las letras: Ctrl+[ es Escape.
        // Ctrl+@ daría el carácter nulo, y con tecla virtual 0 el registro
        // no diría nada: se queda fuera.
        Key::Char(sign @ ('[' | '\\' | ']' | '^' | '_')) if control => {
            Some(char::from(sign as u8 - b'@'))
        }
        // Ctrl y Alt sin AltGr, o Ctrl con otra cosa: sin texto, Windows no
        // da carácter.
        Key::Char(_) if mods.ctrl => None,
        Key::Char(letter) if letter.is_ascii_alphabetic() && mods.shift != mods.caps_lock => {
            Some(letter.to_ascii_uppercase())
        }
        Key::Char(letter) if letter.is_ascii_alphabetic() => Some(letter.to_ascii_lowercase()),
        Key::Char(ch) => Some(ch),
        _ => None,
    }
}

/// `dwControlKeyState` de la tecla.
fn control_state(event: &KeyEvent) -> u16 {
    let mods = event.mods;
    let mut state = 0;
    if mods.shift {
        state |= SHIFT_PRESSED;
    }
    let alt_gr = event.consumed_mods.ctrl && event.consumed_mods.alt;
    if alt_gr {
        state |= RIGHT_ALT_PRESSED | LEFT_CTRL_PRESSED;
    } else {
        if mods.ctrl {
            state |= LEFT_CTRL_PRESSED;
        }
        if mods.alt {
            state |= LEFT_ALT_PRESSED;
        }
    }
    if mods.caps_lock {
        state |= CAPSLOCK_ON;
    }
    let enhanced = matches!(
        event.key,
        Key::Insert
            | Key::Delete
            | Key::Home
            | Key::End
            | Key::PageUp
            | Key::PageDown
            | Key::ArrowUp
            | Key::ArrowDown
            | Key::ArrowLeft
            | Key::ArrowRight
    );
    if enhanced {
        state |= ENHANCED_KEY;
    }
    state
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PhysicalKey;

    /// Una tecla pulsada, sin modificadores, sin texto y sin tecla física.
    fn key(key: Key) -> KeyEvent {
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

    fn with_mods(event: KeyEvent, mods: Modifiers) -> KeyEvent {
        KeyEvent { mods, ..event }
    }

    fn with_text(event: KeyEvent, text: &str) -> KeyEvent {
        KeyEvent {
            text: Some(text.to_owned()),
            ..event
        }
    }

    fn with_action(event: KeyEvent, action: KeyAction) -> KeyEvent {
        KeyEvent { action, ..event }
    }

    fn encode(event: &KeyEvent) -> String {
        let mut out = Vec::new();
        encode_win32_key(event, &mut out);
        String::from_utf8(out).unwrap()
    }

    /// Una secuencia, sin el ESC del principio.
    fn seq(numbers: &str) -> String {
        format!("\x1b[{numbers}_")
    }

    /// Lo medido en S4: Mayús+Intro, al pulsar y al soltar
    /// (`spikes/s4-conpty/src/cases.rs:590` y el caso de las teclas del
    /// mismo archivo).
    #[test]
    fn mayus_intro_sale_como_lo_midio_s4() {
        let shift_enter = with_mods(key(Key::Enter), Modifiers::SHIFT);
        assert_eq!(encode(&shift_enter), "\x1b[13;28;13;1;16;1_");
        let release = with_action(shift_enter, KeyAction::Release);
        assert_eq!(encode(&release), "\x1b[13;28;13;0;16;1_");
    }

    /// Lo demás, deducido de la documentación de Windows. Cada fila es una
    /// tecla y lo que sale.
    #[test]
    fn la_tabla_de_teclas() {
        let shift = Modifiers::SHIFT;
        let ctrl = Modifiers::CTRL;
        let alt = Modifiers::ALT;
        let table: Vec<(&str, KeyEvent, String)> = vec![
            // Letras: tecla virtual de la mayúscula, código 0.
            (
                "a",
                with_text(key(Key::Char('a')), "a"),
                seq("65;0;97;1;0;1"),
            ),
            (
                "Mayús+a",
                with_mods(with_text(key(Key::Char('a')), "A"), shift),
                seq("65;0;65;1;16;1"),
            ),
            ("z sin texto", key(Key::Char('z')), seq("90;0;122;1;0;1")),
            (
                "Mayús+z sin texto",
                with_mods(key(Key::Char('z')), shift),
                seq("90;0;90;1;16;1"),
            ),
            (
                "bloqueo de mayúsculas y q, sin texto",
                with_mods(key(Key::Char('q')), Modifiers::CAPS_LOCK),
                seq("81;0;81;1;128;1"),
            ),
            (
                "bloqueo de mayúsculas, Mayús y q, sin texto",
                with_mods(key(Key::Char('q')), Modifiers::CAPS_LOCK.union(shift)),
                seq("81;0;113;1;144;1"),
            ),
            (
                "una letra con su tecla física",
                KeyEvent {
                    physical: Some(PhysicalKey {
                        vk: 0x41,
                        scan: 0x1e,
                    }),
                    ..with_text(key(Key::Char('a')), "a")
                },
                seq("65;30;97;1;0;1"),
            ),
            // Cifras y barra espaciadora.
            (
                "7",
                with_text(key(Key::Char('7')), "7"),
                seq("55;0;55;1;0;1"),
            ),
            (
                "barra espaciadora",
                with_text(key(Key::Char(' ')), " "),
                seq("32;57;32;1;0;1"),
            ),
            // Las teclas con nombre.
            ("Intro", key(Key::Enter), seq("13;28;13;1;0;1")),
            (
                "Ctrl+Intro",
                with_mods(key(Key::Enter), ctrl),
                seq("13;28;10;1;8;1"),
            ),
            ("Tab", key(Key::Tab), seq("9;15;9;1;0;1")),
            (
                "Mayús+Tab",
                with_mods(key(Key::Tab), shift),
                seq("9;15;9;1;16;1"),
            ),
            ("Esc", key(Key::Escape), seq("27;1;27;1;0;1")),
            ("Retroceso", key(Key::Backspace), seq("8;14;8;1;0;1")),
            (
                "Ctrl+Retroceso",
                with_mods(key(Key::Backspace), ctrl),
                seq("8;14;127;1;8;1"),
            ),
            ("flecha arriba", key(Key::ArrowUp), seq("38;72;0;1;256;1")),
            ("flecha abajo", key(Key::ArrowDown), seq("40;80;0;1;256;1")),
            (
                "flecha izquierda",
                key(Key::ArrowLeft),
                seq("37;75;0;1;256;1"),
            ),
            (
                "flecha derecha",
                key(Key::ArrowRight),
                seq("39;77;0;1;256;1"),
            ),
            (
                "Mayús+flecha arriba",
                with_mods(key(Key::ArrowUp), shift),
                seq("38;72;0;1;272;1"),
            ),
            ("Inicio", key(Key::Home), seq("36;71;0;1;256;1")),
            ("Fin", key(Key::End), seq("35;79;0;1;256;1")),
            ("Re Pág", key(Key::PageUp), seq("33;73;0;1;256;1")),
            ("Av Pág", key(Key::PageDown), seq("34;81;0;1;256;1")),
            ("Insertar", key(Key::Insert), seq("45;82;0;1;256;1")),
            ("Suprimir", key(Key::Delete), seq("46;83;0;1;256;1")),
            // Teclas de función.
            ("F1", key(Key::F(1)), seq("112;59;0;1;0;1")),
            ("F5", key(Key::F(5)), seq("116;63;0;1;0;1")),
            ("F10", key(Key::F(10)), seq("121;68;0;1;0;1")),
            ("F11", key(Key::F(11)), seq("122;87;0;1;0;1")),
            ("F12", key(Key::F(12)), seq("123;88;0;1;0;1")),
            ("F13", key(Key::F(13)), seq("124;0;0;1;0;1")),
            ("F24", key(Key::F(24)), seq("135;0;0;1;0;1")),
            // Ctrl, Alt y AltGr.
            (
                "Ctrl+c",
                with_mods(key(Key::Char('c')), ctrl),
                seq("67;0;3;1;8;1"),
            ),
            (
                "Ctrl+a",
                with_mods(key(Key::Char('a')), ctrl),
                seq("65;0;1;1;8;1"),
            ),
            (
                "Ctrl+Mayús+z",
                with_mods(key(Key::Char('z')), ctrl.union(shift)),
                seq("90;0;26;1;24;1"),
            ),
            // Ctrl con los signos de la columna de `@` a `_` de ASCII: el
            // carácter de control, como con las letras. Sin tecla física,
            // la tecla virtual de un signo depende de la distribución, y va
            // 0.
            (
                "Ctrl+[: el Escape de vim",
                with_mods(key(Key::Char('[')), ctrl),
                seq("0;0;27;1;8;1"),
            ),
            (
                "Ctrl+\\",
                with_mods(key(Key::Char('\\')), ctrl),
                seq("0;0;28;1;8;1"),
            ),
            (
                "Ctrl+]",
                with_mods(key(Key::Char(']')), ctrl),
                seq("0;0;29;1;8;1"),
            ),
            (
                "Ctrl+^",
                with_mods(key(Key::Char('^')), ctrl),
                seq("0;0;30;1;8;1"),
            ),
            (
                "Ctrl+_",
                with_mods(key(Key::Char('_')), ctrl),
                seq("0;0;31;1;8;1"),
            ),
            (
                "Ctrl+[ con su tecla física en la distribución de EE. UU.",
                KeyEvent {
                    physical: Some(PhysicalKey {
                        vk: 0xdb,
                        scan: 0x1a,
                    }),
                    ..with_mods(key(Key::Char('[')), ctrl)
                },
                seq("219;26;27;1;8;1"),
            ),
            (
                "Ctrl+Mayús+[: el mismo carácter de control",
                with_mods(key(Key::Char('[')), ctrl.union(shift)),
                seq("0;0;27;1;24;1"),
            ),
            (
                "Alt+x",
                with_mods(with_text(key(Key::Char('x')), "x"), alt),
                seq("88;0;120;1;2;1"),
            ),
            (
                "Alt+x sin texto",
                with_mods(key(Key::Char('x')), alt),
                seq("88;0;120;1;2;1"),
            ),
            (
                "Ctrl+Alt+x sin texto",
                with_mods(key(Key::Char('x')), ctrl.union(alt)),
                seq("88;0;0;1;10;1"),
            ),
            (
                "AltGr+2 con distribución española: @",
                KeyEvent {
                    consumed_mods: ctrl.union(alt),
                    ..with_mods(with_text(key(Key::Char('2')), "@"), ctrl.union(alt))
                },
                seq("50;0;64;1;9;1"),
            ),
            (
                "Alt gastado en el texto sin Ctrl no es AltGr",
                KeyEvent {
                    consumed_mods: alt,
                    ..with_mods(with_text(key(Key::Char('x')), "≈"), alt)
                },
                seq("88;0;8776;1;2;1"),
            ),
            (
                "Ctrl gastado en el texto sin Alt no es AltGr",
                KeyEvent {
                    consumed_mods: ctrl,
                    ..with_mods(with_text(key(Key::Char('x')), "x"), ctrl)
                },
                seq("88;0;120;1;8;1"),
            ),
            (
                "la tecla de Windows no tiene bit",
                with_mods(with_text(key(Key::Char('e')), "e"), Modifiers::SUPER),
                seq("69;0;101;1;0;1"),
            ),
            // Un texto vacío es como no traer texto.
            (
                "Intro con un texto vacío",
                with_text(key(Key::Enter), ""),
                seq("13;28;13;1;0;1"),
            ),
            // Caracteres sin tecla virtual: la de Windows para el texto.
            (
                "ñ",
                with_text(key(Key::Char('ñ')), "ñ"),
                seq("0;0;241;1;0;1"),
            ),
            ("ñ sin texto", key(Key::Char('ñ')), seq("0;0;241;1;0;1")),
            (
                "un método de entrada",
                KeyEvent {
                    physical: Some(PhysicalKey { vk: 0, scan: 0 }),
                    ..with_text(key(Key::Unidentified), "é")
                },
                seq("0;0;233;1;0;1"),
            ),
        ];
        let mut wrong = Vec::new();
        for (name, event, expected) in &table {
            let got = encode(event);
            if &got != expected {
                wrong.push(format!(
                    "{name}: se esperaba {} y sale {}",
                    expected.escape_debug(),
                    got.escape_debug()
                ));
            }
        }
        assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    }

    /// Al soltar sale lo mismo con `Kd` a 0; al repetirse, lo mismo que al
    /// pulsar.
    #[test]
    fn soltar_y_repetir() {
        let a = with_text(key(Key::Char('a')), "a");
        assert_eq!(encode(&a), seq("65;0;97;1;0;1"));
        assert_eq!(
            encode(&with_action(a.clone(), KeyAction::Repeat)),
            seq("65;0;97;1;0;1")
        );
        assert_eq!(
            encode(&with_action(a, KeyAction::Release)),
            seq("65;0;97;0;0;1")
        );
        let up = key(Key::ArrowUp);
        assert_eq!(
            encode(&with_action(up, KeyAction::Release)),
            seq("38;72;0;0;256;1")
        );
        let ctrl_c = with_mods(key(Key::Char('c')), Modifiers::CTRL);
        assert_eq!(
            encode(&with_action(ctrl_c, KeyAction::Release)),
            seq("67;0;3;0;8;1")
        );
    }

    /// Un carácter fuera del plano básico va en dos secuencias, una por
    /// cada mitad del par sustituto, con lo demás igual.
    #[test]
    fn un_caracter_fuera_del_plano_basico_va_en_dos_secuencias() {
        // U+1F600 es D83D DE00 en UTF-16: 55357 y 56832.
        let emoji = KeyEvent {
            physical: Some(PhysicalKey { vk: 0, scan: 0 }),
            ..with_text(key(Key::Unidentified), "\u{1F600}")
        };
        assert_eq!(
            encode(&emoji),
            seq("0;0;55357;1;0;1") + &seq("0;0;56832;1;0;1")
        );
        assert_eq!(
            encode(&with_action(emoji, KeyAction::Release)),
            seq("0;0;55357;0;0;1") + &seq("0;0;56832;0;0;1")
        );
        // Lo mismo si llega como la tecla, sin texto.
        assert_eq!(
            encode(&key(Key::Char('\u{1F600}'))),
            seq("0;0;55357;1;0;1") + &seq("0;0;56832;1;0;1")
        );
    }

    /// Un texto de varios caracteres va en una secuencia por unidad.
    #[test]
    fn un_texto_de_varios_caracteres_va_en_una_secuencia_por_unidad() {
        let text = with_text(key(Key::Unidentified), "ñandú");
        let expected: String = [241, 97, 110, 100, 250]
            .iter()
            .map(|unit| seq(&format!("0;0;{unit};1;0;1")))
            .collect();
        assert_eq!(encode(&text), expected);
    }

    /// Lo que no se puede mandar no añade nada, y lo que ya hubiera en `out`
    /// no se toca.
    #[test]
    fn lo_que_no_se_puede_mandar_no_anade_nada() {
        for event in [
            key(Key::Unidentified),
            KeyEvent {
                physical: Some(PhysicalKey { vk: 0, scan: 0 }),
                ..key(Key::Unidentified)
            },
            key(Key::F(0)),
            key(Key::F(25)),
            with_text(key(Key::F(30)), "x"),
            with_text(key(Key::Unidentified), ""),
            // Ctrl con un carácter que no es una letra ni un signo de la
            // columna de `[` a `_` no da carácter, y sin tecla virtual no hay
            // nada que mandar.
            with_mods(key(Key::Char('ñ')), Modifiers::CTRL),
            with_mods(key(Key::Char('-')), Modifiers::CTRL),
            with_mods(key(Key::Char('/')), Modifiers::CTRL),
            with_mods(key(Key::Char('.')), Modifiers::CTRL),
            // Ctrl+@ es el carácter nulo: con tecla virtual 0 y carácter 0,
            // el registro no dice nada.
            with_mods(key(Key::Char('@')), Modifiers::CTRL),
            // Con Alt, Ctrl no da carácter de control.
            with_mods(key(Key::Char('[')), Modifiers::CTRL.union(Modifiers::ALT)),
        ] {
            let mut out = b"antes".to_vec();
            encode_win32_key(&event, &mut out);
            assert_eq!(out, b"antes", "{event:?}");
        }
    }

    /// La tecla física, si la trae, manda sobre la deducida, también con una
    /// tecla que no sabe deducir.
    #[test]
    fn la_tecla_fisica_manda_sobre_la_deducida() {
        let enter = KeyEvent {
            physical: Some(PhysicalKey { vk: 0x0d, scan: 0 }),
            ..key(Key::Enter)
        };
        assert_eq!(encode(&enter), seq("13;0;13;1;0;1"));
        // Una tecla sin identificar con tecla física y sin carácter: va con
        // `Uc` 0.
        let unknown = KeyEvent {
            physical: Some(PhysicalKey {
                vk: 0xad,
                scan: 0x20,
            }),
            ..key(Key::Unidentified)
        };
        assert_eq!(encode(&unknown), seq("173;32;0;1;0;1"));
    }

    /// Lo que se añade va al final de `out`.
    #[test]
    fn se_anade_al_final() {
        let mut out = b"antes".to_vec();
        encode_win32_key(&key(Key::Tab), &mut out);
        assert_eq!(out, b"antes\x1b[9;15;9;1;0;1_");
    }
}
