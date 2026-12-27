//! La regla de entrada: en qué formato van las teclas al programa.
//!
//! Hay tres formatos. El teclado kitty, si el programa lo activó; si no,
//! win32-input-mode, si lo pidió con `ESC [ ? 9001 h` (en Windows lo pide
//! ConPTY al arrancar); y si no, el formato clásico del codificador del
//! núcleo. La regla es configurable, porque está sin probar con un agente
//! real: [`InputConfig`] apaga el teclado kitty y win32-input-mode por
//! separado.
//!
//! La aplica cada backend en
//! [`encode_input`](crate::TerminalBackend::encode_input), con los modos que
//! tiene su núcleo en ese momento: quien llama solo ve los del último
//! fotograma, que pueden ir por detrás. La configuración se le da al
//! construirlo, junto a [`TerminalOptions`](crate::TerminalOptions).

use serde::{Deserialize, Serialize};

use crate::Modes;

/// Qué formatos de teclado puede usar la regla de entrada.
///
/// Con uno apagado, la regla hace como si el programa no lo hubiera pedido.
/// Por defecto están los dos encendidos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct InputConfig {
    /// Usar el teclado kitty si el programa lo activa.
    pub kitty_keyboard: bool,
    /// Usar win32-input-mode si el programa lo pide (`?9001`).
    pub win32_input: bool,
}

impl InputConfig {
    /// Los dos formatos encendidos: la regla tal cual.
    pub const ALL: Self = Self {
        kitty_keyboard: true,
        win32_input: true,
    };
}

impl Default for InputConfig {
    fn default() -> Self {
        Self::ALL
    }
}

/// En qué formato van las teclas al programa.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KeyEncoding {
    /// El teclado kitty, con los flags que tiene activos el programa
    /// ([`Modes::kitty_keyboard`]). Lo codifica el núcleo.
    Kitty,
    /// win32-input-mode: [`encode_win32_key`](crate::encode_win32_key), el
    /// codificador de este crate, común a los núcleos.
    Win32,
    /// El formato clásico del codificador del núcleo, como si el teclado
    /// kitty estuviera apagado aunque el programa lo haya activado.
    Legacy,
}

/// La regla de entrada: el formato de las teclas con los modos `modes` del
/// programa y la configuración `config`.
///
/// Teclado kitty si el programa lo activó y la configuración lo deja; si
/// no, win32-input-mode si el programa lo pidió y la configuración lo deja;
/// si no, el formato clásico.
///
/// Solo decide las teclas. El pegado, el ratón y el foco van siempre por el
/// codificador del núcleo, con sus propios modos.
///
/// ```
/// use tg_vt::{InputConfig, KeyEncoding, Modes, key_encoding};
///
/// let modes = Modes {
///     win32_input: true,
///     ..Modes::default()
/// };
/// assert_eq!(key_encoding(&modes, InputConfig::ALL), KeyEncoding::Win32);
/// let no_win32 = InputConfig {
///     win32_input: false,
///     ..InputConfig::ALL
/// };
/// assert_eq!(key_encoding(&modes, no_win32), KeyEncoding::Legacy);
/// ```
pub fn key_encoding(modes: &Modes, config: InputConfig) -> KeyEncoding {
    if config.kitty_keyboard && modes.kitty_keyboard.is_active() {
        KeyEncoding::Kitty
    } else if config.win32_input && modes.win32_input {
        KeyEncoding::Win32
    } else {
        KeyEncoding::Legacy
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::KittyKeyboardFlags;

    /// Todas las combinaciones: el programa activó el teclado kitty o no,
    /// pidió win32-input-mode o no, y la configuración deja cada uno o no.
    #[test]
    fn la_regla_con_todas_las_combinaciones() {
        use KeyEncoding::{Kitty, Legacy, Win32};
        // (kitty activo, ?9001 pedido, kitty permitido, win32 permitido)
        let table = [
            ((false, false, false, false), Legacy),
            ((false, false, false, true), Legacy),
            ((false, false, true, false), Legacy),
            ((false, false, true, true), Legacy),
            ((false, true, false, false), Legacy),
            ((false, true, false, true), Win32),
            ((false, true, true, false), Legacy),
            ((false, true, true, true), Win32),
            ((true, false, false, false), Legacy),
            ((true, false, false, true), Legacy),
            ((true, false, true, false), Kitty),
            ((true, false, true, true), Kitty),
            ((true, true, false, false), Legacy),
            ((true, true, false, true), Win32),
            ((true, true, true, false), Kitty),
            ((true, true, true, true), Kitty),
        ];
        for ((kitty, win32, allow_kitty, allow_win32), expected) in table {
            let modes = Modes {
                kitty_keyboard: if kitty {
                    KittyKeyboardFlags::DISAMBIGUATE
                } else {
                    KittyKeyboardFlags::NONE
                },
                win32_input: win32,
                ..Modes::default()
            };
            let config = InputConfig {
                kitty_keyboard: allow_kitty,
                win32_input: allow_win32,
            };
            assert_eq!(
                key_encoding(&modes, config),
                expected,
                "kitty activo {kitty}, ?9001 {win32}, {config:?}"
            );
        }
    }

    /// Cualquier flag de kitty cuenta como activado, no solo el primero.
    #[test]
    fn cualquier_flag_de_kitty_lo_activa() {
        for flags in [
            KittyKeyboardFlags::DISAMBIGUATE,
            KittyKeyboardFlags::REPORT_EVENTS,
            KittyKeyboardFlags::REPORT_ALTERNATES,
            KittyKeyboardFlags::REPORT_ALL,
            KittyKeyboardFlags::REPORT_ASSOCIATED,
        ] {
            let modes = Modes {
                kitty_keyboard: flags,
                win32_input: true,
                ..Modes::default()
            };
            assert_eq!(
                key_encoding(&modes, InputConfig::ALL),
                KeyEncoding::Kitty,
                "{flags:?}"
            );
        }
    }

    /// Los demás modos no cuentan.
    #[test]
    fn los_demas_modos_no_cambian_la_regla() {
        let modes = Modes {
            alt_screen: true,
            app_cursor: true,
            bracketed_paste: true,
            focus_events: true,
            sync_output: true,
            ..Modes::default()
        };
        assert_eq!(key_encoding(&modes, InputConfig::ALL), KeyEncoding::Legacy);
    }

    #[test]
    fn por_defecto_estan_los_dos_formatos() {
        assert_eq!(InputConfig::default(), InputConfig::ALL);
        assert_eq!(
            InputConfig::ALL,
            InputConfig {
                kitty_keyboard: true,
                win32_input: true,
            }
        );
    }

    #[test]
    fn la_configuracion_va_y_vuelve_por_json() {
        let config = InputConfig {
            kitty_keyboard: false,
            win32_input: true,
        };
        let json = serde_json::to_string(&config).unwrap();
        assert_eq!(json, r#"{"kitty_keyboard":false,"win32_input":true}"#);
        assert_eq!(serde_json::from_str::<InputConfig>(&json).unwrap(), config);
        for (encoding, json) in [
            (KeyEncoding::Kitty, r#""Kitty""#),
            (KeyEncoding::Win32, r#""Win32""#),
            (KeyEncoding::Legacy, r#""Legacy""#),
        ] {
            assert_eq!(serde_json::to_string(&encoding).unwrap(), json);
            assert_eq!(serde_json::from_str::<KeyEncoding>(json).unwrap(), encoding);
        }
    }
}
