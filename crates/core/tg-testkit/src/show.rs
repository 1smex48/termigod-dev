//! Cómo se escriben unos bytes en un mensaje.

use std::path::Path;

/// Escribe bytes de forma legible: `ESC` para 0x1b, `\r`, `\n` y `\t` para
/// esos tres, y `\xNN` para el resto de controles y para los bytes que no son
/// UTF-8 válido. Sin bytes, `(nada)`.
///
/// ```
/// assert_eq!(tg_testkit::show(b"\x1b[?2026;2$y"), "ESC[?2026;2$y");
/// assert_eq!(tg_testkit::show(b"a\r\n\xff"), "a\\r\\n\\xff");
/// assert_eq!(tg_testkit::show(b""), "(nada)");
/// ```
pub fn show(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in bytes.utf8_chunks() {
        for ch in chunk.valid().chars() {
            match ch {
                '\x1b' => out.push_str("ESC"),
                '\r' => out.push_str("\\r"),
                '\n' => out.push_str("\\n"),
                '\t' => out.push_str("\\t"),
                c if c.is_control() => out.push_str(&format!("\\x{:02x}", u32::from(c))),
                c => out.push(c),
            }
        }
        for byte in chunk.invalid() {
            out.push_str(&format!("\\x{byte:02x}"));
        }
    }
    if out.is_empty() {
        "(nada)".to_owned()
    } else {
        out
    }
}

/// Una ruta, o un nombre de archivo que puede haber elegido otro. Es como [`show`],
/// y además se escribe con su número (`\u{202e}`) lo que no se ve y puede cambiar
/// cómo se lee lo de al lado.
pub(crate) fn show_path(path: &Path) -> String {
    let mut out = String::new();
    for ch in show(path.as_os_str().as_encoded_bytes()).chars() {
        if ch.is_ascii() {
            // Sin tocar las barras de una ruta de Windows.
            out.push(ch);
        } else {
            out.extend(ch.escape_debug());
        }
    }
    out
}

/// Como [`show`], pero corta a `max` caracteres y dice cuántos bytes había.
pub(crate) fn show_short(bytes: &[u8], max: usize) -> String {
    let full = show(bytes);
    if full.chars().count() <= max {
        return full;
    }
    let cut: String = full.chars().take(max).collect();
    format!("{cut}… ({} bytes)", bytes.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escribe_los_controles_con_nombre_y_los_demas_en_hexadecimal() {
        assert_eq!(show(b"\x1b[6n"), "ESC[6n");
        assert_eq!(show(b"\x07\x00"), "\\x07\\x00");
        assert_eq!(show("añ\u{85}".as_bytes()), "añ\\x85");
        assert_eq!(show(b"\xc3"), "\\xc3");
    }

    #[test]
    fn una_ruta_se_lee_igual_y_no_le_manda_nada_al_terminal() {
        let shown = |path: &str| show_path(Path::new(path));
        assert_eq!(shown(r"D:\mis sesiones\ñ 漢.x"), r"D:\mis sesiones\ñ 漢.x");
        assert_eq!(shown("/a'b\"c"), "/a'b\"c");
        assert_eq!(shown("\x1b[2J\n\u{9b}m"), r"ESC[2J\n\x9bm");
        assert_eq!(shown("a\u{202e}b\u{200b}"), r"a\u{202e}b\u{200b}");
    }

    #[test]
    fn la_version_corta_dice_cuantos_bytes_habia() {
        assert_eq!(show_short(b"abc", 3), "abc");
        assert_eq!(show_short(b"abcdef", 3), "abc… (6 bytes)");
    }
}
