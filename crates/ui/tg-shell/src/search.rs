//! Buscar una acción por su nombre: la paleta enseña las que encuentra lo que se escribe.

/// Si `query` encuentra `title`: cada palabra escrita es el principio de alguna de las
/// suyas, en cualquier orden. No cuentan los acentos, las mayúsculas ni los signos, y sin
/// nada escrito las encuentra todas.
///
/// Solo el principio, y no cualquier trozo: así con una letra ya quedan pocas, y las que
/// quedan se entiende por qué.
pub(crate) fn finds(query: &str, title: &str) -> bool {
    let title = words(title);
    words(query)
        .iter()
        .all(|word| title.iter().any(|one| one.starts_with(word)))
}

/// Las palabras de `text`, en minúsculas y sin acentos.
fn words(text: &str) -> Vec<String> {
    let plain: String = text
        .to_lowercase()
        .chars()
        // Un acento puede ir aparte, detrás de su letra: así lo escriben macOS y algún
        // método de entrada.
        .filter(|c| !('\u{300}'..='\u{36F}').contains(c))
        .map(without_accent)
        .collect();
    plain
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// La letra sin su acento. Las de los idiomas de al lado también: se teclean sin querer.
fn without_accent(letter: char) -> char {
    match letter {
        'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' => 'a',
        'é' | 'è' | 'ë' | 'ê' => 'e',
        'í' | 'ì' | 'ï' | 'î' => 'i',
        'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
        'ú' | 'ù' | 'ü' | 'û' => 'u',
        'ñ' => 'n',
        'ç' => 'c',
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sin_acentos_ni_mayusculas() {
        for query in [
            "división",
            "division",
            "DIVISIÓN",
            "Divisi\u{f3}n",
            "Divisio\u{301}n",
        ] {
            assert!(finds(query, "Quitar la división"), "{query}");
            assert!(finds(query, "QUITAR LA DIVISION"), "{query}");
        }
        assert!(finds("pinguino nino", "El niño y el pingüino"));
        assert!(finds("NIN\u{303}O", "El niño"));
    }

    /// Las palabras valen en cualquier orden y sin acabar, pero solo desde el principio.
    #[test]
    fn varias_palabras_en_cualquier_orden() {
        let title = "Dividir a la derecha";
        for query in [
            "derecha dividir",
            "dividir derecha",
            "der div",
            "d",
            "  div   ",
            "a la",
        ] {
            assert!(finds(query, title), "{query}");
        }
        for query in ["izquierda", "dividir abajo", "vidir", "derechas", "x"] {
            assert!(!finds(query, title), "{query}");
        }
    }

    #[test]
    fn sin_nada_escrito_salen_todas() {
        for query in ["", "   ", "\t", "¿?", "-"] {
            assert!(finds(query, "Copiar"), "{query:?}");
        }
        assert!(!finds("copiar", ""));
    }

    #[test]
    fn los_signos_separan_palabras() {
        assert!(finds("ctrl+c", "Copiar con Ctrl-C"));
        assert!(finds(
            "fábrica: volver",
            "Volver a la disposición de fábrica"
        ));
    }
}
