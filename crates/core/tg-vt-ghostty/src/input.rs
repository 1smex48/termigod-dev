//! La entrada del usuario: teclas, ratón, pegado y foco, con los
//! codificadores de libghostty-vt.
//!
//! Viene de `spikes/s3-vt/src/ghostty/mod.rs:796-1007`, del prototipo S3,
//! con estos cambios: la tabla de teclas ya no resta `b'a'` a cualquier
//! carácter (con «ñ» o «1» daba otra tecla o se desbordaba): las letras, las
//! cifras y los signos de un teclado estadounidense van a su tecla, y lo
//! demás va como tecla sin identificar con su texto; se mandan también la
//! acción, los modificadores gastados, el texto y el punto de código sin
//! Mayús que da la vista; se comprueba cada código de resultado; se
//! codifica el ratón, que el prototipo no tenía; y para la biblioteca la
//! tecla Option de macOS es siempre Alt (ver [`Encoders::key`]).

use std::ptr;

use tg_vt::{
    InputConfig, Key, KeyAction, KeyEncoding, KeyEvent, Modes, Modifiers, MouseButton, MouseEvent,
    MouseEventKind, MouseTracking, WheelDirection, key_encoding,
};

use crate::check::check;
use crate::ffi;
use crate::handles::{
    KeyEncoderHandle, KeyEventHandle, MouseEncoderHandle, MouseEventHandle, TerminalHandle,
};

/// Lo que se le dice a la biblioteca de la tecla Option de macOS: que es
/// Alt, las dos (ver [`Encoders::key`]).
const OPTION_AS_ALT: i32 = ffi::OPTION_AS_ALT_TRUE;

/// Los codificadores, creados una vez con el backend.
pub(crate) struct Encoders {
    pub(crate) key_encoder: KeyEncoderHandle,
    pub(crate) key_event: KeyEventHandle,
    pub(crate) mouse_encoder: MouseEncoderHandle,
    pub(crate) mouse_event: MouseEventHandle,
}

impl Encoders {
    pub(crate) fn new() -> tg_vt::Result<Self> {
        Ok(Self {
            key_encoder: KeyEncoderHandle::new()?,
            key_event: KeyEventHandle::new()?,
            mouse_encoder: MouseEncoderHandle::new()?,
            mouse_event: MouseEventHandle::new()?,
        })
    }

    /// Codifica una tecla según la regla de entrada.
    pub(crate) fn key(
        &self,
        terminal: &TerminalHandle,
        modes: &Modes,
        config: InputConfig,
        event: &KeyEvent,
        out: &mut Vec<u8>,
    ) -> tg_vt::Result<()> {
        let encoding = key_encoding(modes, config);
        if encoding == KeyEncoding::Win32 {
            tg_vt::encode_win32_key(event, out);
            return Ok(());
        }
        let Some(code) = key_code(event.key) else {
            return Ok(());
        };
        let encoder = self.key_encoder.raw();
        let key_event = self.key_event.raw();
        let text = event.text.as_deref().unwrap_or("");
        // Con Alt, el formato clásico manda `ESC` y el texto. Pero en macOS,
        // si el texto ocupa varios bytes y la biblioteca sabe qué carácter da
        // la tecla sin Mayús, manda ese (`legacyAltPrefix`, en
        // `src/input/key_encode.zig`): Alt+Mayús+ñ daría `ESC ñ`. Lo hace por
        // si Option compuso el texto, y aquí no puede ser: si lo compuso,
        // Alt está gastado (`consumed_mods`) y no hay `ESC` que poner. Así
        // que no se le dice. Sin Ctrl, el formato clásico no lo usa para nada
        // más, y sin texto hace falta.
        let text_is_enough = encoding == KeyEncoding::Legacy
            && event.mods.alt
            && !event.mods.ctrl
            && !text.is_empty();
        let unshifted = if text_is_enough {
            None
        } else {
            event.unshifted
        };
        // SAFETY: el codificador, el evento y la terminal están vivos. `text`
        // vive hasta después de `encode`; la biblioteca no se lo queda.
        unsafe {
            check(
                ffi::ghostty_key_encoder_set_from_terminal(encoder, terminal.raw()),
                "leer los modos del teclado",
            )?;
            // El Alt de `event.mods` es el Alt lógico: si la tecla Option de
            // macOS cuenta como Alt lo decide la vista, que si no cuenta no
            // pone Alt. Así que para la biblioteca Option es siempre Alt; si
            // no, en macOS Alt+a manda «a» sin el `ESC` delante. La llamada
            // de arriba la vuelve a poner a `FALSE` cada vez
            // (`key/encoder.h`, líneas 208 a 210). En Windows y en Linux no
            // cambia nada.
            check(
                ffi::ghostty_key_encoder_set(
                    encoder,
                    ffi::KEY_ENCODER_OPT_MACOS_OPTION_AS_ALT,
                    ptr::from_ref(&OPTION_AS_ALT).cast(),
                ),
                "decir que la tecla Option de macOS es Alt",
            )?;
            if encoding == KeyEncoding::Legacy {
                // El formato clásico, aunque el programa haya pedido el
                // teclado kitty.
                let none: u8 = 0;
                check(
                    ffi::ghostty_key_encoder_set(
                        encoder,
                        ffi::KEY_ENCODER_OPT_KITTY_FLAGS,
                        ptr::from_ref(&none).cast(),
                    ),
                    "apagar el teclado kitty",
                )?;
            }
            check(
                ffi::ghostty_key_event_set_action(key_event, key_action(event.action)),
                "preparar una tecla",
            )?;
            check(
                ffi::ghostty_key_event_set_key(key_event, code),
                "preparar una tecla",
            )?;
            check(
                ffi::ghostty_key_event_set_mods(key_event, mods(event.mods)),
                "preparar una tecla",
            )?;
            check(
                ffi::ghostty_key_event_set_consumed_mods(key_event, mods(event.consumed_mods)),
                "preparar una tecla",
            )?;
            check(
                ffi::ghostty_key_event_set_utf8(
                    key_event,
                    ffi::GString {
                        ptr: text.as_ptr(),
                        len: text.len(),
                    },
                ),
                "preparar una tecla",
            )?;
            check(
                ffi::ghostty_key_event_set_unshifted_codepoint(
                    key_event,
                    unshifted.map_or(0, u32::from),
                ),
                "preparar una tecla",
            )?;
        }
        encode_with_retry("codificar una tecla", out, |buf, len, written| {
            // SAFETY: el búfer tiene `len` bytes.
            unsafe { ffi::ghostty_key_encoder_encode(encoder, key_event, buf, len, written) }
        })
    }

    /// Codifica un evento de ratón, si el programa pidió alguno.
    pub(crate) fn mouse(
        &self,
        terminal: &TerminalHandle,
        modes: &Modes,
        grid: (u16, u16),
        cell_px: (u32, u32),
        event: &MouseEvent,
        out: &mut Vec<u8>,
    ) -> tg_vt::Result<()> {
        if modes.mouse_tracking == MouseTracking::Off {
            return Ok(());
        }
        let encoder = self.mouse_encoder.raw();
        let mouse_event = self.mouse_event.raw();
        let (cols, rows) = grid;
        let (cell_width, cell_height) = (cell_px.0.max(1), cell_px.1.max(1));
        let size = ffi::MouseEncoderSize {
            size: size_of::<ffi::MouseEncoderSize>(),
            screen_width: u32::from(cols).saturating_mul(cell_width),
            screen_height: u32::from(rows).saturating_mul(cell_height),
            cell_width,
            cell_height,
            ..ffi::MouseEncoderSize::default()
        };
        // El centro de la celda, en píxeles de la superficie.
        let position = ffi::MousePosition {
            x: (f64::from(event.col) * f64::from(cell_width) + f64::from(cell_width) / 2.0) as f32,
            y: (f64::from(event.row) * f64::from(cell_height) + f64::from(cell_height) / 2.0)
                as f32,
        };
        // `held` dice a la biblioteca si hay un botón pulsado, como pide la
        // cabecera. En 1.0.2 no cambia lo que sale en ningún caso probado
        // (medido en P9, con `true` y con `false` siempre): el botón del
        // evento basta.
        let (action, button, held) = match event.kind {
            MouseEventKind::Press(button) => {
                (ffi::MOUSE_ACTION_PRESS, Some(mouse_button(button)), false)
            }
            MouseEventKind::Release(button) => {
                (ffi::MOUSE_ACTION_RELEASE, Some(mouse_button(button)), false)
            }
            MouseEventKind::Move(button) => (
                ffi::MOUSE_ACTION_MOTION,
                button.map(mouse_button),
                button.is_some(),
            ),
            MouseEventKind::Wheel(direction) => (
                ffi::MOUSE_ACTION_PRESS,
                Some(match direction {
                    WheelDirection::Up => ffi::MOUSE_BUTTON_FOUR,
                    WheelDirection::Down => ffi::MOUSE_BUTTON_FIVE,
                    WheelDirection::Left => ffi::MOUSE_BUTTON_SIX,
                    WheelDirection::Right => ffi::MOUSE_BUTTON_SEVEN,
                }),
                false,
            ),
        };
        // SAFETY: el codificador, el evento y la terminal están vivos; las
        // estructuras de entrada viven durante cada llamada y la biblioteca
        // las copia.
        unsafe {
            check(
                ffi::ghostty_mouse_encoder_set_from_terminal(encoder, terminal.raw()),
                "leer los modos del ratón",
            )?;
            check(
                ffi::ghostty_mouse_encoder_set(
                    encoder,
                    ffi::MOUSE_ENCODER_OPT_SIZE,
                    ptr::from_ref(&size).cast(),
                ),
                "dar el tamaño al codificador del ratón",
            )?;
            check(
                ffi::ghostty_mouse_encoder_set(
                    encoder,
                    ffi::MOUSE_ENCODER_OPT_ANY_BUTTON_PRESSED,
                    ptr::from_ref(&held).cast(),
                ),
                "decir si hay un botón pulsado",
            )?;
            check(
                ffi::ghostty_mouse_event_set_action(mouse_event, action),
                "preparar un evento de ratón",
            )?;
            match button {
                Some(button) => check(
                    ffi::ghostty_mouse_event_set_button(mouse_event, button),
                    "preparar un evento de ratón",
                )?,
                None => check(
                    ffi::ghostty_mouse_event_clear_button(mouse_event),
                    "preparar un evento de ratón",
                )?,
            }
            check(
                ffi::ghostty_mouse_event_set_mods(mouse_event, mods(event.mods)),
                "preparar un evento de ratón",
            )?;
            check(
                ffi::ghostty_mouse_event_set_position(mouse_event, position),
                "preparar un evento de ratón",
            )?;
        }
        encode_with_retry("codificar un evento de ratón", out, |buf, len, written| {
            // SAFETY: el búfer tiene `len` bytes.
            unsafe { ffi::ghostty_mouse_encoder_encode(encoder, mouse_event, buf, len, written) }
        })
    }
}

/// Codifica un pegado. `bracketed`: el programa pidió el pegado entre
/// corchetes (`?2004`).
pub(crate) fn paste(text: &str, bracketed: bool, out: &mut Vec<u8>) -> tg_vt::Result<()> {
    // La biblioteca cambia los datos en el sitio (quita lo que no es seguro
    // pegar), así que se le da una copia.
    let mut data = text.as_bytes().to_vec();
    let data_ptr = data.as_mut_ptr().cast::<std::ffi::c_char>();
    let data_len = data.len();
    encode_with_retry("codificar un pegado", out, |buf, len, written| {
        // SAFETY: `data` vive durante la llamada y tiene `data_len` bytes; el
        // búfer tiene `len` bytes.
        unsafe { ffi::ghostty_paste_encode(data_ptr, data_len, bracketed, buf, len, written) }
    })
}

/// Codifica que la ventana ganó (`true`) o perdió el foco.
pub(crate) fn focus(gained: bool, out: &mut Vec<u8>) -> tg_vt::Result<()> {
    let event = if gained {
        ffi::FOCUS_GAINED
    } else {
        ffi::FOCUS_LOST
    };
    encode_with_retry("codificar el foco", out, |buf, len, written| {
        // SAFETY: el búfer tiene `len` bytes.
        unsafe { ffi::ghostty_focus_encode(event, buf, len, written) }
    })
}

/// Llama a un codificador con un búfer y, si no cabe, otra vez con el tamaño
/// que pide. Añade lo escrito al final de `out`.
fn encode_with_retry(
    operation: &str,
    out: &mut Vec<u8>,
    mut encode: impl FnMut(*mut u8, usize, *mut usize) -> ffi::GResult,
) -> tg_vt::Result<()> {
    let mut buffer = vec![0u8; 128];
    for _ in 0..2 {
        let mut written = 0usize;
        let code = encode(buffer.as_mut_ptr(), buffer.len(), &mut written);
        if code == ffi::OUT_OF_SPACE && written > buffer.len() {
            buffer.resize(written, 0);
            continue;
        }
        check(code, operation)?;
        out.extend_from_slice(buffer.get(..written).unwrap_or_default());
        return Ok(());
    }
    Err(tg_vt::Error::new(
        operation,
        "la biblioteca pidió otro búfer más grande dos veces",
    ))
}

/// La tecla de libghostty para una tecla de `tg-vt`. `None` si no manda
/// nada: una tecla de función fuera de la 1 a la 24.
pub(crate) fn key_code(key: Key) -> Option<i32> {
    Some(match key {
        Key::Unidentified => ffi::KEY_UNIDENTIFIED,
        Key::Char(ch) => char_key(ch),
        Key::Enter => ffi::KEY_ENTER,
        Key::Tab => ffi::KEY_TAB,
        Key::Backspace => ffi::KEY_BACKSPACE,
        Key::Escape => ffi::KEY_ESCAPE,
        Key::Insert => ffi::KEY_INSERT,
        Key::Delete => ffi::KEY_DELETE,
        Key::Home => ffi::KEY_HOME,
        Key::End => ffi::KEY_END,
        Key::PageUp => ffi::KEY_PAGE_UP,
        Key::PageDown => ffi::KEY_PAGE_DOWN,
        Key::ArrowUp => ffi::KEY_ARROW_UP,
        Key::ArrowDown => ffi::KEY_ARROW_DOWN,
        Key::ArrowLeft => ffi::KEY_ARROW_LEFT,
        Key::ArrowRight => ffi::KEY_ARROW_RIGHT,
        Key::F(number) if (1..=24).contains(&number) => ffi::KEY_F1 + i32::from(number) - 1,
        Key::F(_) => return None,
    })
}

/// La tecla de un carácter, con la posición que tiene en un teclado
/// estadounidense, que es como libghostty nombra las teclas (`GhosttyKey`
/// sigue el `KeyboardEvent.code` de la W3C). Lo que no está en ese teclado
/// va como tecla sin identificar, y cuenta su texto.
fn char_key(ch: char) -> i32 {
    let lower = ch.to_ascii_lowercase();
    match lower {
        'a'..='z' => ffi::KEY_A + (u32::from(lower) - u32::from('a')) as i32,
        '0'..='9' => ffi::KEY_DIGIT_0 + (u32::from(lower) - u32::from('0')) as i32,
        ' ' => ffi::KEY_SPACE,
        '`' => ffi::KEY_BACKQUOTE,
        '\\' => ffi::KEY_BACKSLASH,
        '[' => ffi::KEY_BRACKET_LEFT,
        ']' => ffi::KEY_BRACKET_RIGHT,
        ',' => ffi::KEY_COMMA,
        '=' => ffi::KEY_EQUAL,
        '-' => ffi::KEY_MINUS,
        '.' => ffi::KEY_PERIOD,
        '\'' => ffi::KEY_QUOTE,
        ';' => ffi::KEY_SEMICOLON,
        '/' => ffi::KEY_SLASH,
        _ => ffi::KEY_UNIDENTIFIED,
    }
}

fn key_action(action: KeyAction) -> i32 {
    match action {
        KeyAction::Press => ffi::KEY_ACTION_PRESS,
        KeyAction::Repeat => ffi::KEY_ACTION_REPEAT,
        KeyAction::Release => ffi::KEY_ACTION_RELEASE,
    }
}

fn mouse_button(button: MouseButton) -> i32 {
    match button {
        MouseButton::Left => ffi::MOUSE_BUTTON_LEFT,
        MouseButton::Middle => ffi::MOUSE_BUTTON_MIDDLE,
        MouseButton::Right => ffi::MOUSE_BUTTON_RIGHT,
    }
}

/// Los modificadores como los cuenta libghostty (`GhosttyMods`).
fn mods(mods: Modifiers) -> u16 {
    let mut bits = 0;
    for (on, bit) in [
        (mods.shift, ffi::MODS_SHIFT),
        (mods.ctrl, ffi::MODS_CTRL),
        (mods.alt, ffi::MODS_ALT),
        (mods.super_key, ffi::MODS_SUPER),
        (mods.caps_lock, ffi::MODS_CAPS_LOCK),
    ] {
        if on {
            bits |= bit;
        }
    }
    bits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_teclas_de_caracter_van_a_su_tecla_y_lo_demas_sin_identificar() {
        assert_eq!(key_code(Key::Char('a')), Some(ffi::KEY_A));
        assert_eq!(key_code(Key::Char('z')), Some(ffi::KEY_A + 25));
        assert_eq!(key_code(Key::Char('Q')), Some(ffi::KEY_A + 16));
        assert_eq!(key_code(Key::Char('0')), Some(ffi::KEY_DIGIT_0));
        assert_eq!(key_code(Key::Char('9')), Some(ffi::KEY_DIGIT_0 + 9));
        assert_eq!(key_code(Key::Char(' ')), Some(ffi::KEY_SPACE));
        assert_eq!(key_code(Key::Char('[')), Some(ffi::KEY_BRACKET_LEFT));
        assert_eq!(key_code(Key::Char('/')), Some(ffi::KEY_SLASH));
        // El prototipo restaba `b'a'` a cualquier carácter: «ñ» y «1» daban
        // otra tecla o se desbordaban.
        assert_eq!(key_code(Key::Char('ñ')), Some(ffi::KEY_UNIDENTIFIED));
        assert_eq!(key_code(Key::Char('€')), Some(ffi::KEY_UNIDENTIFIED));
        assert_eq!(key_code(Key::Char('\u{0}')), Some(ffi::KEY_UNIDENTIFIED));
        assert_eq!(key_code(Key::Unidentified), Some(ffi::KEY_UNIDENTIFIED));
    }

    #[test]
    fn las_teclas_de_funcion_van_de_la_1_a_la_24() {
        assert_eq!(key_code(Key::F(1)), Some(ffi::KEY_F1));
        assert_eq!(key_code(Key::F(24)), Some(ffi::KEY_F1 + 23));
        assert_eq!(key_code(Key::F(0)), None);
        assert_eq!(key_code(Key::F(25)), None);
    }

    #[test]
    fn la_opcion_de_option_como_alt_admite_sus_cuatro_valores_y_rechaza_otros() {
        // La biblioteca no da cómo leer la opción, y fuera de macOS no cambia
        // lo que sale (Alt+a manda `ESC a` con ella y sin ella), así que en
        // Windows y en Linux no se ve si el backend la pone: lo comprueba el
        // corpus en macOS (caso `kitty-apagado`) y la tabla `teclas-con-alt` de
        // `tg-testkit`, que pasa `tests/backend/input.rs`. Lo que sí se ve en
        // los tres es que la opción 7 es la de `GhosttyOptionAsAlt`: admite
        // sus cuatro valores y rechaza uno fuera de rango (`key/encoder.h`,
        // líneas 190 a 193).
        let encoder = KeyEncoderHandle::new().unwrap();
        let set = |value: i32| {
            // SAFETY: el codificador está vivo y el valor es un
            // `GhosttyOptionAsAlt`, del tamaño de un `int`, que la biblioteca
            // copia.
            unsafe {
                ffi::ghostty_key_encoder_set(
                    encoder.raw(),
                    ffi::KEY_ENCODER_OPT_MACOS_OPTION_AS_ALT,
                    ptr::from_ref(&value).cast(),
                )
            }
        };
        for value in [
            ffi::OPTION_AS_ALT_FALSE,
            ffi::OPTION_AS_ALT_TRUE,
            ffi::OPTION_AS_ALT_LEFT,
            ffi::OPTION_AS_ALT_RIGHT,
        ] {
            assert_eq!(set(value), ffi::SUCCESS, "{value}");
        }
        assert_eq!(set(4), ffi::INVALID_VALUE);
        // Y el backend le dice que Option es Alt, las dos.
        assert_eq!(OPTION_AS_ALT, ffi::OPTION_AS_ALT_TRUE);
    }

    #[test]
    fn con_alt_en_el_formato_clasico_la_biblioteca_solo_recibe_el_texto() {
        // Con un texto de varios bytes, en macOS la biblioteca escribe el
        // carácter sin Mayús en vez del texto: Alt+Mayús+ñ daría `ESC ñ`. En
        // Windows y en Linux escribe siempre el texto, así que aquí se mira
        // qué recibió; lo que sale lo comprueba en los tres la tabla
        // `teclas-con-alt` de `tg-testkit`, que pasa `tests/backend/input.rs`.
        let terminal = TerminalHandle::new(20, 3).unwrap();
        let encoders = Encoders::new().unwrap();
        let alt_shift = Modifiers::ALT.union(Modifiers::SHIFT);
        let kitty = Modes {
            kitty_keyboard: tg_vt::KittyKeyboardFlags::from_bits(1),
            ..Modes::default()
        };
        for (modes, mods, text, received) in [
            (Modes::default(), alt_shift, Some("Ñ"), None),
            (Modes::default(), Modifiers::ALT, Some("ñ"), None),
            // Sin texto, es lo único que dice qué carácter es.
            (Modes::default(), Modifiers::ALT, None, Some('ñ')),
            // Con Ctrl, y sin Alt, no cambia nada.
            (
                Modes::default(),
                alt_shift.union(Modifiers::CTRL),
                Some("Ñ"),
                Some('ñ'),
            ),
            (Modes::default(), Modifiers::SHIFT, Some("Ñ"), Some('ñ')),
            // El teclado kitty manda ese carácter y no el texto.
            (kitty, alt_shift, Some("Ñ"), Some('ñ')),
        ] {
            let event = KeyEvent {
                key: Key::Char('ñ'),
                mods,
                consumed_mods: Modifiers::NONE,
                text: text.map(str::to_owned),
                unshifted: Some('ñ'),
                action: KeyAction::Press,
                physical: None,
            };
            let mut out = Vec::new();
            encoders
                .key(&terminal, &modes, InputConfig::ALL, &event, &mut out)
                .unwrap();
            // SAFETY: el evento está vivo.
            let codepoint =
                unsafe { ffi::ghostty_key_event_get_unshifted_codepoint(encoders.key_event.raw()) };
            assert_eq!(codepoint, received.map_or(0, u32::from), "{event:?}");
        }
    }

    #[test]
    fn los_modificadores_van_a_sus_bits() {
        assert_eq!(mods(Modifiers::NONE), 0);
        assert_eq!(
            mods(Modifiers::CTRL.union(Modifiers::SHIFT)),
            ffi::MODS_CTRL | ffi::MODS_SHIFT
        );
        assert_eq!(mods(Modifiers::SUPER), ffi::MODS_SUPER);
        assert_eq!(mods(Modifiers::CAPS_LOCK), ffi::MODS_CAPS_LOCK);
        assert_eq!(mods(Modifiers::ALT), ffi::MODS_ALT);
    }
}
