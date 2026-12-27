//! Los textos que escribe cualquiera: el nombre de una sesión, el de una rama, el de un archivo.
//!
//! Pueden traer un salto de línea, que rompe una fila, o caracteres que no se ven y cambian el
//! orden en el que se lee lo que hay alrededor. Aquí se dejan en algo que se puede enseñar en
//! una línea, dentro de otra frase.

use unicode_segmentation::UnicodeSegmentation as _;

/// Lo que se guarda de un nombre. Más no cabe en ninguna línea.
const NAME_LENGTH: usize = 200;
/// Lo que se enseña de uno dentro de una frase: unas dos líneas de una barra estrecha.
const QUOTED_LENGTH: usize = 60;

/// Lo de dentro no cambia el orden de lo de fuera (U+2068, `FIRST STRONG ISOLATE`).
const ISOLATE: char = '\u{2068}';
/// Hasta aquí (U+2069, `POP DIRECTIONAL ISOLATE`).
const END_ISOLATE: char = '\u{2069}';

/// El texto en una línea: sin saltos ni controles, sin los caracteres que cambian el sentido
/// de lectura y sin los que no se ven. Los espacios seguidos se quedan en uno.
///
/// De los que no se ven, se quedan los que hacen algo con la letra que tienen delante: los que
/// unen los emojis o separan dos letras, los que eligen su forma, y las etiquetas de una
/// bandera. Solos no: si no queda nada que se vea, el texto queda vacío.
pub fn one_line(text: &str) -> String {
    let words = text.split(|letter: char| is_blank(letter) || letter.is_control());
    let words = words.map(visible).filter(|word| !word.is_empty());
    words.collect::<Vec<_>>().join(" ")
}

/// Un nombre en una línea, cortado si es larguísimo. El que está en blanco, o hecho de
/// caracteres que no se ven, sale como «sin nombre».
pub fn name(text: &str) -> String {
    cut(text, NAME_LENGTH)
}

/// Un nombre entre comillas, para una frase: «Arreglar el menú». Se corta antes que con
/// [`name`], y si se lee de derecha a izquierda no desordena el resto.
pub fn quoted(text: &str) -> String {
    let name = cut(text, QUOTED_LENGTH);
    format!("«{ISOLATE}{name}{END_ISOLATE}»")
}

/// La primera letra en mayúscula, como al empezar una frase.
pub fn capitalized(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

fn cut(text: &str, length: usize) -> String {
    let line = one_line(text);
    if line.is_empty() {
        return "sin nombre".to_owned();
    }
    let Some((most, _)) = line.char_indices().nth(length) else {
        return line;
    };
    // Lo que se lee como una letra pueden ser varios caracteres, y no se parte. Menos si ella
    // sola ya no cabe: puede llevar encima todas las tildes que se quiera.
    let starts = line.grapheme_indices(true).map(|(start, _)| start);
    let end = starts.take_while(|start| *start <= most).last();
    let end = end.filter(|end| *end > 0).unwrap_or(most);
    let is_loose = |letter: char| letter.is_whitespace() || is_joiner(letter);
    format!("{}…", line[..end].trim_end_matches(is_loose))
}

/// Lo que se ve de una palabra.
fn visible(word: &str) -> String {
    let mut before = None;
    let letters = word.chars().filter(|&letter| {
        let stays = match letter {
            _ if is_joiner(letter) => before.is_some_and(|before| !is_joiner(before)),
            _ if is_selector(letter) => {
                before.is_some_and(|before| !is_joiner(before) && !is_selector(before))
            }
            _ if is_tag(letter) => before.is_some_and(|before| before == FLAG || is_tag(before)),
            _ => !is_hidden(letter),
        };
        if stays {
            before = Some(letter);
        }
        stays
    });
    letters.collect()
}

/// La bandera negra: con unas etiquetas detrás es la de una región, como Escocia.
const FLAG: char = '\u{1F3F4}';

/// Los que unen las letras de los lados, o las separan.
fn is_joiner(letter: char) -> bool {
    matches!(letter, '\u{200C}' | '\u{200D}')
}

/// Los que eligen con qué forma se dibuja la letra de delante.
fn is_selector(letter: char) -> bool {
    matches!(
        letter,
        '\u{180B}'..='\u{180D}'
            | '\u{180F}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{E0100}'..='\u{E01EF}'
    )
}

/// Las etiquetas que dicen de dónde es una bandera.
fn is_tag(letter: char) -> bool {
    matches!(letter, '\u{E0020}'..='\u{E007F}')
}

/// Los que cambian el sentido de lectura, y los demás que Unicode manda no dibujar
/// (`Default_Ignorable_Code_Point`) o que solo dan formato (U+FFF9 a U+FFFB). También los que no son
/// caracteres: con U+FFFE o U+FFFF en el texto, Windows no enseña un aviso.
fn is_hidden(letter: char) -> bool {
    // Los dos últimos de cada plano.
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
            | '\u{180E}'
            | '\u{200B}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{FDD0}'..='\u{FDEF}'
            | '\u{FEFF}'
            | '\u{FFF0}'..='\u{FFFB}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0000}'..='\u{E0FFF}'
    )
}

/// Los que dejan un hueco. Los últimos no son espacios para Unicode, y se ven igual.
fn is_blank(letter: char) -> bool {
    letter.is_whitespace()
        || matches!(
            letter,
            '\u{115F}' | '\u{1160}' | '\u{2800}' | '\u{3164}' | '\u{FFA0}'
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cualquier_texto_queda_en_una_linea() {
        for (text, expected) in [
            ("Arreglar el menú", "Arreglar el menú"),
            ("  dos\r\n\tlíneas  ", "dos líneas"),
            (
                "uno\u{2028}dos\u{2029}tres\u{85}cuatro",
                "uno dos tres cuatro",
            ),
            ("a\u{0}b\u{1B}[31mc", "a b [31mc"),
            ("fin\u{202E}txt.exe\u{202C}", "fintxt.exe"),
            ("\u{2067}uno\u{2069}\u{200F}\u{61C}dos", "unodos"),
            ("in\u{200B}vi\u{FEFF}si\u{2060}ble", "invisible"),
            ("修正メニュー", "修正メニュー"),
            ("شجرة", "شجرة"),
            // Una familia y una bandera, que son varios caracteres.
            ("👨\u{200D}👩\u{200D}👧 🇪🇸", "👨\u{200D}👩\u{200D}👧 🇪🇸"),
        ] {
            assert_eq!(one_line(text), expected, "{text:?}");
        }
    }

    #[test]
    fn el_que_no_tiene_nada_que_ver_lo_dice() {
        for text in ["", "  \n ", "\u{200B}\u{202E}", "\u{3164}\u{2800} \u{FFA0}"] {
            assert_eq!(one_line(text), "", "{text:?}");
            assert_eq!(name(text), "sin nombre", "{text:?}");
            assert_eq!(quoted(text), "«\u{2068}sin nombre\u{2069}»", "{text:?}");
        }
    }

    #[test]
    fn uno_larguisimo_se_corta_entre_dos_letras() {
        let long = "ñ".repeat(5_000);
        assert_eq!(name(&long), format!("{}…", "ñ".repeat(200)));
        assert_eq!(name(&"ñ".repeat(200)), "ñ".repeat(200));
        let long = format!("{} y más", "ñ".repeat(60));
        assert_eq!(
            quoted(&long),
            format!("«\u{2068}{}…\u{2069}»", "ñ".repeat(60))
        );
        // Ni con un espacio delante de los puntos.
        let words = format!("{} b", "a".repeat(59));
        assert_eq!(
            quoted(&words),
            format!("«\u{2068}{}…\u{2069}»", "a".repeat(59))
        );
    }

    /// Los que Unicode manda no dibujar y los que no son caracteres: ni entre dos letras ni solos.
    #[test]
    fn lo_que_no_se_ve_no_queda() {
        for letter in [
            '\u{AD}',
            '\u{34F}',
            '\u{61C}',
            '\u{17B4}',
            '\u{17B5}',
            '\u{180E}',
            '\u{200B}',
            '\u{200E}',
            '\u{202E}',
            '\u{2060}',
            '\u{2061}',
            '\u{2065}',
            '\u{206A}',
            '\u{FEFF}',
            '\u{FFF0}',
            '\u{FFF9}',
            '\u{FFFB}',
            '\u{FFFE}',
            '\u{FFFF}',
            '\u{FDD0}',
            '\u{FDEF}',
            '\u{1FFFE}',
            '\u{10FFFF}',
            '\u{1BCA0}',
            '\u{1D173}',
            '\u{E0000}',
            '\u{E0001}',
            '\u{E0041}',
            '\u{E007F}',
            '\u{E01F0}',
            '\u{E0FFF}',
        ] {
            assert_eq!(one_line(&format!("a{letter}b")), "ab", "{letter:?}");
            assert_eq!(name(&letter.to_string()), "sin nombre", "{letter:?}");
        }
        // Sus vecinos sí se ven.
        for text in ["\u{FFFD}", "\u{FDCF}", "\u{FDF0}", "\u{20000}"] {
            assert_eq!(one_line(text), text, "{text:?}");
        }
    }

    /// Los que cambian la letra de delante, o la unen a la siguiente: sin ninguna, sobran.
    #[test]
    fn lo_que_va_con_una_letra_no_se_queda_solo() {
        for letter in [
            '\u{200C}',
            '\u{200D}',
            '\u{180B}',
            '\u{180F}',
            '\u{FE00}',
            '\u{FE0F}',
            '\u{E0100}',
            '\u{E01EF}',
        ] {
            let beside = format!("a{letter}b");
            assert_eq!(one_line(&beside), beside, "{letter:?}");
            for alone in [
                format!("{letter}"),
                format!(" {letter}{letter}\u{AD}{letter} "),
            ] {
                assert_eq!(name(&alone), "sin nombre", "{letter:?}");
            }
            // Ni detrás de un espacio, ni dos veces.
            let many = format!("a {letter}b{letter}{letter}c");
            assert_eq!(one_line(&many), format!("a b{letter}c"), "{letter:?}");
        }
        // Detrás de uno que une ya no hay letra a la que cambiarle la forma.
        assert_eq!(one_line("a\u{200D}\u{FE0F}b"), "a\u{200D}b");
        for text in [
            // Un corazón en llamas y un pirata: el que une va detrás de un selector.
            "❤\u{FE0F}\u{200D}🔥",
            "🏴\u{200D}☠\u{FE0F}",
            // La bandera de Escocia, que son una negra y seis etiquetas.
            "🏴\u{E0067}\u{E0062}\u{E0073}\u{E0063}\u{E0074}\u{E007F} ya",
            "1\u{FE0F}\u{20E3}",
            // «Quiero», en persa, y una letra del canarés.
            "می\u{200C}خواهم",
            "ರ\u{200D}\u{CCD}ಕ",
        ] {
            assert_eq!(one_line(text), text);
        }
    }

    /// Un emoji de varios caracteres no se queda a medias, y lo que lo unía, colgando.
    #[test]
    fn no_se_corta_en_mitad_de_una_letra() {
        let family = "👨\u{200D}👩\u{200D}👧";
        let inside = |text: &str| quoted(text).replace(['«', '»', ISOLATE, END_ISOLATE], "");
        let text = format!("{}{family}", "a".repeat(58));
        assert_eq!(inside(&text), format!("{}…", "a".repeat(58)));
        let text = format!("{}{family}", "a".repeat(55));
        assert_eq!(inside(&text), text);
        assert_eq!(inside(&format!("{text}b")), format!("{text}…"));
        // Una tilde que va aparte.
        let text = format!("{}e\u{301}", "a".repeat(59));
        assert_eq!(inside(&text), format!("{}…", "a".repeat(59)));
        // Una sola letra con miles de tildes se corta, y una unión sin fin también.
        let marks = "\u{301}".repeat(5_000);
        assert_eq!(name(&format!("e{marks}")).chars().count(), 201);
        let chain = "👨\u{200D}".repeat(5_000);
        assert_eq!(name(&chain), format!("{}👨…", "👨\u{200D}".repeat(99)));
    }

    #[test]
    fn una_frase_empieza_en_mayuscula() {
        for (text, expected) in [
            ("", ""),
            ("no está", "No está"),
            ("ñu", "Ñu"),
            ("«a»", "«a»"),
        ] {
            assert_eq!(capitalized(text), expected);
        }
    }
}
