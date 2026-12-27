//! Una celda del fotograma: su texto, su anchura y su estilo.

use std::ops::BitOr;

use serde::{Deserialize, Serialize};

/// Color de una celda, tal como lo pidió el programa.
///
/// El fotograma no resuelve los colores: dice qué pidió el programa, y la
/// vista pone el RGB con la paleta de su tema. Así el mismo fotograma se
/// pinta bien en modo claro y en modo oscuro.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Color {
    /// El color por defecto del terminal: el de texto o el de fondo, según
    /// el campo. En el color del subrayado, el mismo que el del texto.
    #[default]
    Default,
    /// Índice en la paleta de 256 colores.
    Indexed(u8),
    /// Color directo: rojo, verde y azul.
    Rgb(u8, u8, u8),
}

/// Atributos de una celda que se encienden o se apagan, como bits.
///
/// Son los del estilo SGR que no llevan valor. El subrayado no está aquí
/// porque tiene variantes: va en [`Cell::underline`].
///
/// ```
/// use tg_vt::CellAttrs;
///
/// let attrs = CellAttrs::BOLD | CellAttrs::ITALIC;
/// assert!(attrs.contains(CellAttrs::BOLD));
/// assert!(!attrs.contains(CellAttrs::INVERSE));
/// ```
///
/// Se serializa como su número. Un número con bits que no son de ningún
/// atributo se conserva al deserializar, y
/// [`Frame::validate`](crate::Frame::validate) lo rechaza.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CellAttrs(u16);

impl CellAttrs {
    /// Ningún atributo.
    pub const NONE: Self = Self(0);
    /// Negrita (SGR 1).
    pub const BOLD: Self = Self(1 << 0);
    /// Cursiva (SGR 3).
    pub const ITALIC: Self = Self(1 << 1);
    /// Atenuado (SGR 2).
    pub const FAINT: Self = Self(1 << 2);
    /// Parpadeo (SGR 5).
    pub const BLINK: Self = Self(1 << 3);
    /// Texto y fondo intercambiados (SGR 7).
    pub const INVERSE: Self = Self(1 << 4);
    /// Texto oculto (SGR 8).
    pub const INVISIBLE: Self = Self(1 << 5);
    /// Tachado (SGR 9).
    pub const STRIKETHROUGH: Self = Self(1 << 6);
    /// Línea por encima (SGR 53).
    pub const OVERLINE: Self = Self(1 << 7);

    /// Los bits de todos los atributos que existen.
    const KNOWN: u16 = (1 << 8) - 1;

    /// Los atributos que corresponden a esos bits, sin comprobarlos.
    pub const fn from_bits(bits: u16) -> Self {
        Self(bits)
    }

    /// Los bits.
    pub const fn bits(self) -> u16 {
        self.0
    }

    /// `true` si están todos los atributos de `other`.
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Los atributos de los dos juntos.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Los bits que no son de ningún atributo. Cero si todos se conocen.
    pub const fn unknown_bits(self) -> u16 {
        self.0 & !Self::KNOWN
    }
}

impl BitOr for CellAttrs {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        self.union(other)
    }
}

/// Cuánto ocupa una celda.
///
/// Un carácter ancho, como un ideograma o casi todos los emoji, ocupa dos
/// columnas: la primera celda lleva el texto y es [`Wide`](Self::Wide), y la
/// segunda es su [`SpacerTail`](Self::SpacerTail).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum CellWidth {
    /// Una columna.
    #[default]
    Narrow,
    /// La primera mitad de un carácter de dos columnas. Lleva el texto.
    Wide,
    /// La segunda mitad de un carácter de dos columnas. No lleva texto y no
    /// se pinta aparte.
    SpacerTail,
    /// Hueco al final de una fila en la que no cabía un carácter ancho, que
    /// pasó a la fila siguiente. No lleva texto.
    ///
    /// Un núcleo lo pone en la última columna, pero el fotograma no lo
    /// exige y [`Frame::validate`](crate::Frame::validate) no lo mira: no
    /// está medido dónde lo deja cada núcleo tras un cambio de tamaño. Se
    /// pinta como una celda vacía, esté donde esté.
    SpacerHead,
}

/// Subrayado de una celda.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Underline {
    /// Sin subrayado.
    #[default]
    None,
    /// Una línea (SGR 4).
    Single,
    /// Dos líneas (SGR 21 o `4:2`).
    Double,
    /// Ondulado (SGR `4:3`).
    Curly,
    /// De puntos (SGR `4:4`).
    Dotted,
    /// De rayas (SGR `4:5`).
    Dashed,
}

/// Una celda de la rejilla.
///
/// Se copia por valor y no tiene punteros. Lo que no cabe en ella, el grafema
/// de más de un punto de código y la dirección de un enlace, va en las tablas
/// de su fila ([`FrameRow::graphemes`](crate::FrameRow::graphemes) y
/// [`FrameRow::links`](crate::FrameRow::links)), y aquí queda un índice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Cell {
    /// Primer punto de código de la celda. Un espacio si está vacía o si es
    /// una de las dos celdas de relleno de [`CellWidth`].
    pub ch: char,
    /// 0 si el texto de la celda es solo `ch`. Si no, el puesto del grafema
    /// completo en [`FrameRow::graphemes`](crate::FrameRow::graphemes),
    /// contando desde 1. Se lee con
    /// [`FrameRow::grapheme_of`](crate::FrameRow::grapheme_of).
    pub grapheme: u16,
    /// Cuánto ocupa.
    pub width: CellWidth,
    /// Color del texto.
    pub fg: Color,
    /// Color del fondo.
    pub bg: Color,
    /// Negrita, cursiva y los demás atributos de encender y apagar.
    pub attrs: CellAttrs,
    /// Subrayado.
    pub underline: Underline,
    /// Color del subrayado. [`Color::Default`] es el color del texto.
    pub underline_color: Color,
    /// 0 si la celda no es parte de un enlace (OSC 8). Si no, el puesto de
    /// su dirección en [`FrameRow::links`](crate::FrameRow::links), contando
    /// desde 1. Se lee con [`FrameRow::link_of`](crate::FrameRow::link_of).
    pub link: u16,
}

impl Cell {
    /// Una celda vacía, sin estilo: un espacio de una columna.
    pub const BLANK: Self = Self::narrow(' ');

    /// Una celda de una columna con el carácter `ch` y sin estilo.
    pub const fn narrow(ch: char) -> Self {
        Self {
            ch,
            grapheme: 0,
            width: CellWidth::Narrow,
            fg: Color::Default,
            bg: Color::Default,
            attrs: CellAttrs::NONE,
            underline: Underline::None,
            underline_color: Color::Default,
            link: 0,
        }
    }
}

/// La celda por defecto es [`Cell::BLANK`].
impl Default for Cell {
    fn default() -> Self {
        Self::BLANK
    }
}
