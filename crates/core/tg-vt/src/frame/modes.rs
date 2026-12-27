//! Los modos del terminal que la vista y la entrada necesitan conocer.

use serde::{Deserialize, Serialize};

/// Modos del terminal que cambian cómo se pinta o cómo se manda la entrada.
///
/// Los pone el programa con secuencias de escape, y viajan en cada
/// [`Frame`](crate::Frame). No están todos los modos de un terminal: solo los
/// que alguien de fuera del núcleo tiene que mirar. La vista decide con ellos
/// qué hace con el ratón y con la rueda; la regla de entrada de este crate,
/// en qué formato van las teclas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Modes {
    /// La pantalla activa es la alternativa (`?1049`, `?1047` o `?47`), la
    /// que usan los programas a pantalla completa. No tiene historial.
    pub alt_screen: bool,
    /// Teclas de cursor en modo de aplicación (`?1`, DECCKM).
    pub app_cursor: bool,
    /// Pegado entre corchetes (`?2004`).
    pub bracketed_paste: bool,
    /// El programa quiere saber cuándo la ventana gana y pierde el foco
    /// (`?1004`).
    pub focus_events: bool,
    /// Qué quiere saber el programa del ratón (`?9`, `?1000`, `?1002` y
    /// `?1003`).
    pub mouse_tracking: MouseTracking,
    /// En la pantalla alternativa, la rueda manda flechas (`?1007`).
    pub alternate_scroll: bool,
    /// El modo de salida sincronizada (`?2026`) está puesto. No dice si el
    /// fotograma se está reteniendo: eso es
    /// [`Frame::sync_held`](crate::Frame::sync_held), que deja de valer
    /// cuando vence el plazo aunque el modo siga puesto.
    pub sync_output: bool,
    /// Agrupamiento de grafemas (`?2027`): el núcleo mide la anchura por
    /// grafema y no por punto de código.
    pub grapheme_cluster: bool,
    /// El programa quiere saber cuándo cambia el tema entre claro y oscuro
    /// (`?2031`).
    pub color_scheme_reports: bool,
    /// El programa quiere que se le avise cada vez que cambia el tamaño del
    /// terminal (`?2048`). El aviso lo escribe quien llama a
    /// [`TerminalBackend::resize`](crate::TerminalBackend::resize), con los
    /// bytes de [`in_band_size_report`](crate::in_band_size_report).
    pub in_band_size_reports: bool,
    /// El programa pidió las teclas en win32-input-mode (`?9001`). En
    /// Windows lo pide ConPTY al arrancar. Si se usa lo dice la regla de
    /// entrada, [`key_encoding`](crate::key_encoding).
    pub win32_input: bool,
    /// Flags del teclado kitty que el programa tiene activos. Sin ninguno,
    /// el protocolo está apagado. Si se usa lo dice la regla de entrada,
    /// [`key_encoding`](crate::key_encoding).
    pub kitty_keyboard: KittyKeyboardFlags,
}

/// Qué eventos de ratón quiere recibir el programa.
///
/// Cada variante incluye lo de las anteriores. Con [`Off`](Self::Off) el
/// ratón es de la vista: selecciona texto y mueve el historial.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum MouseTracking {
    /// Nada.
    #[default]
    Off,
    /// Solo cuándo se pulsa un botón (`?9`).
    X10,
    /// Cuándo se pulsa y cuándo se suelta un botón, y la rueda (`?1000`).
    Normal,
    /// Además, el movimiento con un botón pulsado (`?1002`).
    Button,
    /// Además, el movimiento sin ningún botón pulsado (`?1003`).
    Any,
}

/// Flags del protocolo de teclado de kitty, como bits.
///
/// Son los cinco de su especificación, con sus mismos valores. Se serializa
/// como su número. Un número con otros bits se conserva al deserializar, y
/// [`Frame::validate`](crate::Frame::validate) lo rechaza.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct KittyKeyboardFlags(u8);

impl KittyKeyboardFlags {
    /// El protocolo está apagado.
    pub const NONE: Self = Self(0);
    /// Distinguir las teclas que el formato clásico confunde (1).
    pub const DISAMBIGUATE: Self = Self(1 << 0);
    /// Avisar también de repetir y soltar (2).
    pub const REPORT_EVENTS: Self = Self(1 << 1);
    /// Mandar las teclas alternativas (4).
    pub const REPORT_ALTERNATES: Self = Self(1 << 2);
    /// Mandar todas las teclas como secuencias de escape (8).
    pub const REPORT_ALL: Self = Self(1 << 3);
    /// Mandar el texto asociado a la tecla (16).
    pub const REPORT_ASSOCIATED: Self = Self(1 << 4);

    /// Los bits de todos los flags que existen.
    const KNOWN: u8 = (1 << 5) - 1;

    /// Los flags que corresponden a esos bits, sin comprobarlos.
    pub const fn from_bits(bits: u8) -> Self {
        Self(bits)
    }

    /// Los bits.
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// `true` si el programa tiene activo el protocolo, es decir, si hay
    /// algún flag.
    pub const fn is_active(self) -> bool {
        self.0 != 0
    }

    /// `true` si están todos los flags de `other`.
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Los flags de los dos juntos.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Los bits que no son de ningún flag. Cero si todos se conocen.
    pub const fn unknown_bits(self) -> u8 {
        self.0 & !Self::KNOWN
    }
}
