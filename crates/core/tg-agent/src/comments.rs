//! Cómo le llegan a un agente los comentarios de una revisión, que se escriben en su
//! terminal.

use std::ops::RangeInclusive;

use serde::Deserialize;

use crate::AgentAdapter;

/// Cómo se le dan a un agente los comentarios de una revisión.
///
/// Es una sola elección, y no un «se pega» y un «se pulsa Intro» por separado: pulsarlo sin
/// haber pegado mandaría lo que hubiera en su cuadro.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommentMode {
    /// Se pegan y, cuando se ve su [`PasteSign`], se pulsa Intro.
    Send,
    /// Se pegan, y el Intro lo pulsa el usuario.
    Paste,
    /// No se escribe nada en su terminal.
    Off,
}

/// Lo que enseña un agente en su cuadro en lugar de un texto largo que se le pega, como
/// `[Pasted text`.
///
/// Verlo dice que el texto lo tiene él en su cuadro, y no un menú o un diálogo que hubiera
/// delante, donde un Intro elegiría una opción. **Sin señal no se pulsa Intro.**
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasteSign {
    text: String,
    over_chars: usize,
}

impl PasteSign {
    /// Cuántos caracteres puede tener. Las tres que se conocen tienen 9, 12 y 15.
    const LENGTH: RangeInclusive<usize> = 5..=40;

    /// Una señal que sale al pegar un texto de más de `over_chars` caracteres. Con 0, al pegar
    /// cualquiera.
    ///
    /// Basta con un trozo de lo que enseña el agente, el que no cambie de una vez a otra. `None`
    /// si no son de 5 a 40 caracteres ASCII de los que se ven, sin espacios a los lados. Una más
    /// corta podría salir en el propio texto que se pega, y se pulsaría Intro sin que el agente
    /// lo tuviera; una más larga puede no caber en una fila; y fuera del ASCII hay caracteres que
    /// no se ven, y no se encontraría nunca.
    pub fn new(text: impl Into<String>, over_chars: usize) -> Option<Self> {
        let text = text.into();
        let is_drawn = |c: char| c == ' ' || c.is_ascii_graphic();
        let is_searchable =
            Self::LENGTH.contains(&text.len()) && text.chars().all(is_drawn) && text.trim() == text;
        is_searchable.then_some(Self { text, over_chars })
    }

    /// Qué hay que buscar en la pantalla después de pegar `pasted` de una vez.
    ///
    /// `None` si es tan corto que el agente lo enseña tal cual: entonces lo que se ve es el
    /// propio texto, y hay que buscar su final.
    pub fn shown_for(&self, pasted: &str) -> Option<&str> {
        let is_shown = pasted.chars().count() > self.over_chars;
        is_shown.then_some(self.text.as_str())
    }
}

/// Qué se hace con los comentarios de una revisión, contando con lo que haya puesto el usuario.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommentDelivery<'a> {
    /// Se pegan y, cuando se ve esa señal, se pulsa Intro.
    Send(&'a PasteSign),
    /// Se pegan, y el Intro lo pulsa el usuario.
    Paste {
        /// Se había pedido pulsar Intro y no se puede, porque de este agente no se sabe qué
        /// enseña al recibirlos. **Hay que decírselo al usuario.**
        sign_missing: bool,
    },
    /// No se escribe nada en su terminal.
    Off,
}

impl<'a> CommentDelivery<'a> {
    /// Lo de ese agente. `chosen` es lo que haya puesto el usuario en sus ajustes, y manda más
    /// que lo que diga el agente ([`AgentCaps::review_comments`](crate::AgentCaps)). Lo único
    /// que no puede es que se pulse Intro donde no hay señal.
    pub fn of(agent: &'a dyn AgentAdapter, chosen: Option<CommentMode>) -> Self {
        let mode = chosen.unwrap_or_else(|| agent.capabilities().review_comments);
        match (mode, &agent.descriptor().paste_sign) {
            (CommentMode::Send, Some(sign)) => Self::Send(sign),
            (CommentMode::Send, None) => Self::Paste { sign_missing: true },
            (CommentMode::Paste, _) => Self::Paste {
                sign_missing: false,
            },
            (CommentMode::Off, _) => Self::Off,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn una_senal_es_algo_que_cabe_en_una_fila() {
        let (longest, too_long) = ("x".repeat(40), "x".repeat(41));
        for text in ["[Pasted text", "[Pasted ~", "[Pas~", &longest] {
            assert!(PasteSign::new(text, 0).is_some(), "no se aceptó «{text}»");
        }
        for text in [
            "",
            " ",
            // Tan corta que puede salir en el propio texto que se pega.
            "[",
            "[Pas",
            // Tan larga que no cabe en la fila de un panel estrecho.
            &too_long,
            // Lo que no se ve, o cambia cómo se ve lo de al lado.
            "\u{200b}\u{200b}\u{200b}\u{200b}\u{200b}",
            "[Pasted\u{2028}text",
            "\u{202e}[Pasted text",
            "[Pasted text…",
            "[Pasted ",
            " [Pasted",
            "[Pasted\ntext",
            "[Pasted\ttext",
            "[Pasted\u{1b}[1m",
        ] {
            assert_eq!(PasteSign::new(text, 0), None, "se aceptó {text:?}");
        }
    }

    /// Lo que se cuenta son caracteres, y no bytes, también los saltos de línea.
    #[test]
    fn la_senal_sale_al_pasar_de_un_largo() {
        let sign = PasteSign::new("[Pegado", 3).unwrap();
        for (pasted, is_shown) in [
            ("", false),
            ("abc", false),
            ("ñ€ñ", false),
            ("a\nb", false),
            ("abcd", true),
            ("a\nb\n", true),
        ] {
            let expected = is_shown.then_some("[Pegado");
            assert_eq!(sign.shown_for(pasted), expected, "{pasted:?}");
        }
        let always = PasteSign::new("[Pegado", 0).unwrap();
        assert_eq!(always.shown_for("a"), Some("[Pegado"));
    }
}
