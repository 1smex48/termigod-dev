//! Separa el texto de las secuencias de escape en un flujo de terminal.

/// Lo que cierra un byte del flujo, si cierra algo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Piece {
    /// Un byte de texto, o un control que no es un salto.
    Text(u8),
    /// Un retorno de carro o un salto de línea.
    Break,
    /// El último byte de una secuencia de escape.
    Sequence {
        /// Si mueve el cursor a otra fila, o a otro sitio de la pantalla.
        moves: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum State {
    #[default]
    Text,
    /// Tras ESC.
    Escape,
    /// Dentro de `ESC[`.
    Csi,
    /// Dentro de una cadena: OSC, DCS, APC, PM o SOS.
    String,
    /// Tras un ESC dentro de una cadena, que puede ser su final, `ESC \`.
    StringEscape,
}

/// Recorre un flujo byte a byte. No interpreta nada: solo sabe dónde acaba
/// cada secuencia, aunque llegue partida.
///
/// Los controles de un solo byte de ocho bits (C1) no cuentan como
/// secuencias, porque en UTF-8 son parte de otros caracteres.
#[derive(Debug, Clone, Default)]
pub struct Scanner {
    state: State,
}

impl Scanner {
    /// Fuera de cualquier secuencia: lo siguiente es texto o empieza una.
    pub fn at_text(&self) -> bool {
        self.state == State::Text
    }

    /// Da el byte siguiente del flujo.
    pub fn feed(&mut self, byte: u8) -> Option<Piece> {
        let (state, piece) = match (self.state, byte) {
            // Dentro de una cadena, ESC puede ser el principio de su final;
            // en cualquier otro sitio empieza una secuencia nueva.
            (State::String, 0x1b) => (State::StringEscape, None),
            (_, 0x1b) => (State::Escape, None),
            (State::Text, b'\r' | b'\n') => (State::Text, Some(Piece::Break)),
            (State::Text, _) => (State::Text, Some(Piece::Text(byte))),
            (State::String, 0x07) => (State::Text, Some(Piece::Sequence { moves: false })),
            (State::String, _) => (State::String, None),
            (State::Escape, b'[') => (State::Csi, None),
            (State::Escape, b']' | b'P' | b'X' | b'^' | b'_') => (State::String, None),
            // Bytes intermedios, como el `(` de `ESC(B`.
            (State::Escape, 0x20..=0x2f) => (State::Escape, None),
            // Aquí cae también `ESC \` detrás de una cadena.
            (State::Escape | State::StringEscape, _) => {
                (State::Text, Some(Piece::Sequence { moves: false }))
            }
            (State::Csi, 0x40..=0x7e) => {
                let moves = matches!(byte, b'A' | b'B' | b'E' | b'F' | b'H' | b'd' | b'f');
                (State::Text, Some(Piece::Sequence { moves }))
            }
            (State::Csi, _) => (State::Csi, None),
        };
        self.state = state;
        piece
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// El texto del flujo, con `|` en cada salto y `*` donde acaba cada
    /// secuencia (`!` si mueve el cursor).
    fn sketch(bytes: &[u8]) -> String {
        let mut scanner = Scanner::default();
        let mut out = String::new();
        for &byte in bytes {
            match scanner.feed(byte) {
                Some(Piece::Text(byte)) => out.push(char::from(byte)),
                Some(Piece::Break) => out.push('|'),
                Some(Piece::Sequence { moves: true }) => out.push('!'),
                Some(Piece::Sequence { moves: false }) => out.push('*'),
                None => {}
            }
        }
        if !scanner.at_text() {
            out.push('…');
        }
        out
    }

    #[test]
    fn cada_forma_de_secuencia_acaba_donde_debe() {
        for (bytes, expected) in [
            (&b"a\x1b[1;1Rb"[..], "a*b"),
            (b"a\x1b[?2026hb", "a*b"),
            (b"a\x1b[?2026;2$yb", "a*b"),
            (b"a\x1b[23;80Hb\x1b[2Ac", "a!b!c"),
            (b"a\x1b]2;titulo\x07b", "a*b"),
            (b"a\x1b]2;titulo\x1b\\b", "a*b"),
            (b"a\x1bP>|nombre\x1b\\b", "a*b"),
            (b"a\x1b_Gi=1;OK\x1b\\b", "a*b"),
            (b"a\x1b(Bb\x1b7c", "a*b*c"),
            // Un ESC corta la secuencia que estuviera a medias.
            (b"a\x1b[1\x1b[1;1Rb", "a*b"),
            (b"a\r\nb", "a||b"),
            // A medias.
            (b"a\x1b", "a…"),
            (b"a\x1b[1;", "a…"),
            (b"a\x1b]2;tit\r\nulo", "a…"),
            (b"a\x1b]2;titulo\x1b", "a…"),
        ] {
            assert_eq!(sketch(bytes), expected, "{}", crate::show(bytes));
        }
    }
}
