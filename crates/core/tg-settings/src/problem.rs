//! Lo que se le dice al usuario de su archivo.

use std::fmt;

/// Qué se deja de usar por un [`Problem`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProblemKind {
    /// El archivo entero: no se puede leer o no es TOML. Sigue la
    /// configuración de antes.
    FileRejected,
    /// Una entrada: una clave desconocida, un valor que no vale o un atajo mal
    /// escrito. Lo demás del archivo se usa.
    EntryIgnored,
}

/// Un sitio del archivo, contado como lo cuenta un editor: desde 1, y la
/// columna en caracteres.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Position {
    /// La línea.
    pub line: usize,
    /// La columna.
    pub column: usize,
}

impl Position {
    /// El sitio del byte `offset` de `text`. Uno que cae fuera, o dentro de un
    /// carácter, va al carácter más cercano por delante.
    pub(crate) fn of(text: &str, offset: usize) -> Self {
        let before = &text[..text.floor_char_boundary(offset)];
        let line_start = before.rfind('\n').map_or(0, |newline| newline + 1);
        Self {
            line: before.matches('\n').count() + 1,
            column: before[line_start..].chars().count() + 1,
        }
    }
}

/// Un problema del archivo de configuración, escrito para el usuario.
///
/// Se muestra entero con `Display`: «línea 3, columna 8: `font.size` tiene que
/// ser un número de 6 a 72; se usa 14». Dice el sitio y qué vale, y nunca
/// repite un valor del archivo, que puede ser privado; de una clave cita como
/// mucho cuarenta caracteres. Tampoco dice la ruta del archivo: quien lo
/// muestra la conoce.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    kind: ProblemKind,
    position: Option<Position>,
    message: String,
}

impl Problem {
    pub(crate) fn new(
        kind: ProblemKind,
        position: Option<Position>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            position,
            message: message.into(),
        }
    }

    /// Qué se deja de usar.
    pub fn kind(&self) -> ProblemKind {
        self.kind
    }

    /// Dónde está. `None` si no es de un sitio concreto, como un archivo que
    /// no se puede leer.
    pub fn position(&self) -> Option<Position> {
        self.position
    }

    /// Qué pasa, sin el sitio.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(Position { line, column }) = self.position {
            write!(f, "línea {line}, columna {column}: ")?;
        }
        f.write_str(&self.message)?;
        match self.kind {
            ProblemKind::FileRejected => f.write_str("; el archivo no se usa hasta que se corrija"),
            ProblemKind::EntryIgnored => Ok(()),
        }
    }
}

/// `true` si el carácter no se ve: son los de formato, como el espacio de ancho
/// cero o los que cambian la dirección del texto, y los que Unicode deja en
/// blanco. Llegan al pegar desde una web. No cuenta los de control, que tienen
/// su función en `char`, ni pretende tenerlos todos.
pub(crate) fn is_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{ad}'
            | '\u{34f}'
            | '\u{61c}'
            | '\u{115f}'..='\u{1160}'
            | '\u{17b4}'..='\u{17b5}'
            | '\u{180b}'..='\u{180f}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{3164}'
            | '\u{fe00}'..='\u{fe0f}'
            | '\u{feff}'
            | '\u{ffa0}'
            | '\u{fff9}'..='\u{fffb}'
            | '\u{e0000}'..='\u{e0fff}'
    )
}

/// Un trozo del archivo que se puede citar en un mensaje: sin caracteres de
/// control ni invisibles, y de cuarenta caracteres como mucho.
pub(crate) fn excerpt(text: &str) -> String {
    const MAX: usize = 40;
    let mut cited: String = text
        .chars()
        .take(MAX)
        .map(|c| {
            if c.is_control() || is_invisible(c) {
                '\u{fffd}'
            } else {
                c
            }
        })
        .collect();
    if text.chars().nth(MAX).is_some() {
        cited.push('…');
    }
    cited
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_posicion_cuenta_lineas_y_caracteres_desde_1() {
        let text = "añ\r\n\nb€c";
        for (offset, line, column) in [
            (0, 1, 1),
            (1, 1, 2),
            // En medio de la ñ.
            (2, 1, 2),
            (3, 1, 3),
            (5, 2, 1),
            (6, 3, 1),
            (7, 3, 2),
            (10, 3, 3),
            (11, 3, 4),
            (999, 3, 4),
        ] {
            assert_eq!(
                Position::of(text, offset),
                Position { line, column },
                "{offset}"
            );
        }
        assert_eq!(Position::of("", 0), Position { line: 1, column: 1 });
    }

    #[test]
    fn se_cita_recortado_y_sin_controles() {
        assert_eq!(excerpt("ctrl+ñ"), "ctrl+ñ");
        assert_eq!(excerpt("a\nb\u{1b}"), "a\u{fffd}b\u{fffd}");
        // Ni caracteres que no se ven, como el que da la vuelta al texto. Un
        // acento suelto sí se ve: es como macOS escribe a veces una ñ.
        assert_eq!(excerpt("a\u{200b}\u{202e}b"), "a\u{fffd}\u{fffd}b");
        assert_eq!(excerpt("n\u{303}"), "n\u{303}");
        let forty = "ñ".repeat(40);
        assert_eq!(excerpt(&forty), forty);
        assert_eq!(excerpt(&"ñ".repeat(41)), format!("{forty}…"));
    }

    #[test]
    fn se_muestra_con_su_sitio_y_lo_que_se_deja_de_usar() {
        let position = Some(Position { line: 3, column: 8 });
        let ignored = Problem::new(ProblemKind::EntryIgnored, position, "algo");
        assert_eq!(ignored.to_string(), "línea 3, columna 8: algo");
        assert_eq!(ignored.message(), "algo");
        let rejected = Problem::new(ProblemKind::FileRejected, None, "algo");
        assert_eq!(
            rejected.to_string(),
            "algo; el archivo no se usa hasta que se corrija"
        );
    }
}
