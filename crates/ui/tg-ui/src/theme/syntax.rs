//! El resaltado de sintaxis: un color y un estilo por captura de tree-sitter.

use super::Tone;

/// Los colores del resaltado. Se busca por el nombre de la captura.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Syntax {
    tones: SyntaxTones,
}

/// Cómo se pinta una captura.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyntaxStyle {
    /// El color.
    pub color: Tone,
    /// En cursiva.
    pub italic: bool,
    /// En negrita.
    pub bold: bool,
    /// Subrayado.
    pub underline: bool,
}

/// Los pocos tonos que se reparten las capturas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SyntaxTones {
    pub(super) text: Tone,
    pub(super) secondary: Tone,
    pub(super) comment: Tone,
    pub(super) property: Tone,
    pub(super) rose: Tone,
    pub(super) sage: Tone,
    pub(super) ochre: Tone,
    pub(super) blue: Tone,
    pub(super) teal: Tone,
    pub(super) mauve: Tone,
    pub(super) terracotta: Tone,
}

impl Syntax {
    /// Las capturas que tienen color propio.
    pub const CAPTURES: [&str; 41] = [
        "attribute",
        "boolean",
        "comment",
        "comment.doc",
        "constant",
        "constructor",
        "embedded",
        "emphasis",
        "emphasis.strong",
        "enum",
        "function",
        "hint",
        "keyword",
        "label",
        "link_text",
        "link_uri",
        "number",
        "operator",
        "predictive",
        "preproc",
        "primary",
        "property",
        "punctuation",
        "punctuation.bracket",
        "punctuation.delimiter",
        "punctuation.list_marker",
        "punctuation.special",
        "string",
        "string.escape",
        "string.regex",
        "string.special",
        "string.special.symbol",
        "tag",
        "tag.doctype",
        "text.code.span",
        "text.literal",
        "title",
        "type",
        "variable",
        "variable.special",
        "variant",
    ];

    pub(super) const fn new(tones: SyntaxTones) -> Self {
        Self { tones }
    }

    /// Cómo se pinta una captura. Una sin color propio lleva el de la que tiene su
    /// nombre hasta el último punto: `keyword.modifier` se pinta como `keyword`.
    /// `None` si tampoco lo hay: va con el color del texto.
    pub fn style(&self, capture: &str) -> Option<SyntaxStyle> {
        let mut name = capture;
        loop {
            if let Some(style) = self.own_style(name) {
                return Some(style);
            }
            name = name.rsplit_once('.')?.0;
        }
    }

    fn own_style(&self, capture: &str) -> Option<SyntaxStyle> {
        let tones = &self.tones;
        let color = match capture {
            "embedded" | "emphasis" | "emphasis.strong" | "primary" | "title" | "variable" => {
                tones.text
            }
            "comment.doc"
            | "operator"
            | "punctuation"
            | "punctuation.bracket"
            | "punctuation.delimiter" => tones.secondary,
            "comment" | "hint" | "predictive" => tones.comment,
            "property" => tones.property,
            "keyword" | "punctuation.special" | "variable.special" => tones.rose,
            "string" | "string.special.symbol" | "text.code.span" | "text.literal" => tones.sage,
            "boolean" | "constant" | "number" | "punctuation.list_marker" => tones.ochre,
            "constructor" | "enum" | "link_text" | "type" | "variant" => tones.blue,
            "function" | "link_uri" | "string.escape" => tones.teal,
            "attribute" | "label" | "preproc" | "tag.doctype" => tones.mauve,
            "string.regex" | "string.special" | "tag" => tones.terracotta,
            _ => return None,
        };
        Some(SyntaxStyle {
            color,
            italic: matches!(
                capture,
                "comment" | "comment.doc" | "emphasis" | "predictive" | "variable.special"
            ),
            bold: matches!(capture, "emphasis.strong" | "title"),
            underline: matches!(capture, "link_text" | "link_uri"),
        })
    }
}

#[cfg(test)]
mod tests {
    use tg_vt::ColorScheme;

    use crate::Theme;

    #[test]
    fn una_captura_sin_color_lleva_el_de_su_prefijo() {
        let syntax = &Theme::for_scheme(ColorScheme::Dark).syntax;
        for (capture, same_as) in [
            ("keyword.modifier", "keyword"),
            ("function.method.builtin", "function"),
            // El prefijo más largo que tenga color, no el primero.
            ("string.special.symbol.ruby", "string.special.symbol"),
            ("string.special.url", "string.special"),
        ] {
            assert_eq!(syntax.style(capture), syntax.style(same_as), "{capture}");
            assert!(syntax.style(capture).is_some(), "{capture}");
        }
        assert_ne!(syntax.style("string.escape"), syntax.style("string"));
        for unknown in ["", ".", "nada", "nada.keyword", "text", "keywords"] {
            assert_eq!(syntax.style(unknown), None, "{unknown:?}");
        }
    }
}
