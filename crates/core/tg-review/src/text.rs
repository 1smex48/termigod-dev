//! Dejar un texto en lo que se ve de él.
//!
//! Lo que va en un lote lo lee el usuario en la vista previa y lo recibe el agente. Si llevara algo
//! que no se ve, el agente leería lo que el usuario no ha visto: en una línea de código que se cita
//! cabe una frase entera escrita con las etiquetas de Unicode, y un cambio de sentido de lectura
//! enseña el texto en otro orden. Se quita antes de componer, y no al pintar, para que en los dos
//! sitios sea el mismo.

use unicode_segmentation::UnicodeSegmentation as _;

/// El texto con saltos de línea corrientes, un espacio en el sitio de cada carácter de control y de
/// cada hueco raro, y sin lo que no se ve.
///
/// Se quedan los que unen dos letras y los que eligen cómo se dibuja un emoji, de uno en uno y
/// detrás de algo que se vea, sea lo que sea: no se mira si ahí hacen algo.
pub(crate) fn clean(text: &str) -> String {
    let mut clean = String::with_capacity(text.len());
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        let letter = match letter {
            '\r' if letters.peek() == Some(&'\n') => continue,
            '\n' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}' => '\n',
            _ if is_blank(letter) || letter.is_control() => ' ',
            _ if is_loose(letter) => {
                let before = clean.chars().next_back();
                if before.is_none_or(|before| before.is_whitespace() || is_loose(before)) {
                    continue;
                }
                letter
            }
            _ if is_hidden(letter) => continue,
            _ => letter,
        };
        clean.push(letter);
    }
    clean
}

/// Lo mismo, en una sola línea y sin huecos a los lados.
pub(crate) fn one_line(text: &str) -> String {
    clean(text).replace('\n', " ").trim().to_owned()
}

/// El principio, si pasa de `most` caracteres, con unos puntos suspensivos. No parte una letra
/// hecha de varios, salvo que ella sola ya no quepa.
pub(crate) fn cut(text: &str, most: usize) -> String {
    let Some((limit, _)) = text.char_indices().nth(most) else {
        return text.to_owned();
    };
    let starts = text.grapheme_indices(true).map(|(start, _)| start);
    let end = starts.take_while(|start| *start <= limit).last();
    let end = end.filter(|end| *end > 0).unwrap_or(limit);
    format!("{}…", text[..end].trim_end())
}

/// Los que hacen algo con la letra de delante: unir dos, separarlas, o elegir entre un emoji y su
/// dibujo en blanco y negro.
fn is_loose(letter: char) -> bool {
    matches!(letter, '\u{200C}' | '\u{200D}' | '\u{FE0E}' | '\u{FE0F}')
}

/// Los que dejan un hueco. Los últimos no son espacios para Unicode, y se ven igual.
fn is_blank(letter: char) -> bool {
    letter.is_whitespace()
        || matches!(
            letter,
            '\u{115F}' | '\u{1160}' | '\u{2800}' | '\u{3164}' | '\u{FFA0}'
        )
}

/// Los que cambian el sentido de lectura y los demás que no se dibujan. La lista es la de
/// `tg_ui::names`, que un crate del núcleo no puede usar, y además los selectores que allí se
/// quedan y las etiquetas de las banderas: con unos y con otras se puede esconder un texto.
fn is_hidden(letter: char) -> bool {
    // Los dos últimos de cada plano no son caracteres.
    if u32::from(letter) & 0xFFFE == 0xFFFE {
        return true;
    }
    matches!(
        letter,
        '\u{AD}'
            | '\u{34F}'
            | '\u{61C}'
            | '\u{17B4}'
            | '\u{17B5}'
            | '\u{180B}'..='\u{180F}'
            | '\u{200B}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{FDD0}'..='\u{FDEF}'
            | '\u{FE00}'..='\u{FE0D}'
            | '\u{FEFF}'
            | '\u{FFF0}'..='\u{FFFB}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0000}'..='\u{E0FFF}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_queda_nada_que_no_se_vea() {
        for (text, expected) in [
            ("dos\r\nlíneas\ry otra", "dos\nlíneas\ny otra"),
            ("a\u{85}b\u{2028}c\u{2029}d", "a\nb\nc\nd"),
            ("\tcon\u{b}huecos\u{a0}raros\u{3164}", " con huecos raros "),
            ("\u{1b}[31mrojo\u{7}\u{9b}0m\u{7f}", " [31mrojo  0m "),
            ("fin\u{202e}txt.exe\u{202c}", "fintxt.exe"),
            ("no\u{fffe}s\u{1ffff}on\u{fdd0}", "noson"),
            ("in\u{200b}vi\u{feff}si\u{2060}ble", "invisible"),
            // Una frase escrita con etiquetas, y otra con selectores.
            ("a\u{e0062}\u{e006f}\u{e0072}\u{e0072}\u{e0061}b", "ab"),
            ("a\u{e0102}\u{fe03}\u{e0155}b", "ab"),
            // Los que unen un emoji se quedan, de uno en uno y detrás de algo.
            ("👩\u{200d}👧 ❤\u{fe0f}", "👩\u{200d}👧 ❤\u{fe0f}"),
            (
                "\u{200d}a\u{200d}\u{200d}\u{fe0f}b \u{fe0f}c",
                "a\u{200d}b c",
            ),
            ("修正メニュー, شجرة, ñandú", "修正メニュー, شجرة, ñandú"),
            ("", ""),
        ] {
            assert_eq!(clean(text), expected, "{text:?}");
            assert_eq!(clean(expected), expected, "{expected:?}");
        }
        assert_eq!(one_line(" a\n b\t"), "a  b");
    }

    /// Las listas van escritas aquí otra vez, y no salen del código que se prueba: si a él le falta
    /// uno, se nota.
    #[test]
    fn de_todos_los_caracteres_se_van_los_que_no_se_ven() {
        // Los que Unicode 16 manda no dibujar (`Default_Ignorable_Code_Point`), entre los que están
        // todos los que cambian el sentido de lectura (`Bidi_Control`), menos los de las otras dos
        // listas; los que solo dan formato, y los que no son caracteres.
        const HIDDEN: [(u32, u32); 17] = [
            (0xAD, 0xAD),
            (0x34F, 0x34F),
            (0x61C, 0x61C),
            (0x17B4, 0x17B5),
            (0x180B, 0x180F),
            (0x200B, 0x200B),
            (0x200E, 0x200F),
            (0x202A, 0x202E),
            (0x2060, 0x206F),
            (0xFE00, 0xFE0D),
            (0xFEFF, 0xFEFF),
            (0xFFF0, 0xFFF8),
            (0x1BCA0, 0x1BCA3),
            (0x1D173, 0x1D17A),
            (0xE0000, 0xE0FFF),
            (0xFFF9, 0xFFFB),
            (0xFDD0, 0xFDEF),
        ];
        // Los que se ven como un hueco: los espacios, y cinco que para Unicode son letras o signos.
        const BLANK: [(u32, u32); 11] = [
            (0x20, 0x20),
            (0xA0, 0xA0),
            (0x115F, 0x1160),
            (0x1680, 0x1680),
            (0x2000, 0x200A),
            (0x202F, 0x202F),
            (0x205F, 0x205F),
            (0x2800, 0x2800),
            (0x3000, 0x3000),
            (0x3164, 0x3164),
            (0xFFA0, 0xFFA0),
        ];
        let is_in = |list: &[(u32, u32)], letter: char| {
            let mut ranges = list.iter();
            ranges.any(|(first, last)| (*first..=*last).contains(&u32::from(letter)))
        };
        for letter in '\0'..=char::MAX {
            let code = u32::from(letter);
            // De los que no son caracteres hay dos al final de cada plano.
            let is_hidden = is_in(&HIDDEN, letter) || code % 0x10000 >= 0xFFFE;
            let is_control = code < 0x20 || (0x7F..0xA0).contains(&code);
            let expected = match letter {
                '\n' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}' => "a\nb".to_owned(),
                _ if is_hidden => "ab".to_owned(),
                _ if is_control || is_in(&BLANK, letter) => "a b".to_owned(),
                // Lo demás se queda, también los cuatro que van sueltos detrás de una letra.
                _ => format!("a{letter}b"),
            };
            assert_eq!(clean(&format!("a{letter}b")), expected, "U+{code:04X}");
        }
        // Esos cuatro, de uno en uno: con varios seguidos se podría escribir algo.
        let loose = ['\u{200C}', '\u{200D}', '\u{FE0E}', '\u{FE0F}'];
        for (one, other) in loose.iter().flat_map(|one| loose.map(|other| (one, other))) {
            let text = format!("{one}a{one}{other}b {other}c");
            assert_eq!(clean(&text), format!("a{one}b c"), "{text:?}");
        }
    }

    #[test]
    fn cortar_no_parte_una_letra() {
        for (text, most, expected) in [
            ("abcd", 4, "abcd"),
            ("abcde", 4, "abcd…"),
            ("abc de", 4, "abc…"),
            ("ñandú", 3, "ñan…"),
            // La familia son cinco caracteres, y no cabe.
            ("ab👩\u{200d}👧\u{200d}👦", 4, "ab…"),
            // Una letra con más tildes de las que caben se parte: algo hay que enseñar.
            ("e\u{301}\u{301}\u{301}\u{301}", 3, "e\u{301}\u{301}…"),
        ] {
            assert_eq!(cut(text, most), expected);
        }
    }
}
