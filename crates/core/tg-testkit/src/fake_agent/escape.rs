//! Los escapes de los guiones y de los avisos: `\e`, `\r`, `\n`, `\t`, `\\` y
//! `\xNN`.

use std::fmt::Write;

/// Añade `bytes` a `out` en ASCII visible. Pasa tal cual lo que diga
/// `literal`, que recibe la posición y el byte y solo se pregunta por un
/// espacio o un ASCII visible distinto de `\`; lo demás va como `\xNN`.
pub(super) fn escape(bytes: &[u8], out: &mut String, literal: impl Fn(usize, u8) -> bool) {
    for (index, &byte) in bytes.iter().enumerate() {
        let visible = byte == b' ' || (byte.is_ascii_graphic() && byte != b'\\');
        if visible && literal(index, byte) {
            out.push(char::from(byte));
        } else {
            // Escribir en un `String` no falla.
            let _ = write!(out, "\\x{byte:02x}");
        }
    }
}

/// Deshace los escapes de `text`. Lo que no es un escape pasa tal cual, en
/// UTF-8.
pub(super) fn unescape(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
            continue;
        }
        out.push(match chars.next() {
            Some('e') => 0x1b,
            Some('r') => b'\r',
            Some('n') => b'\n',
            Some('t') => b'\t',
            Some('\\') => b'\\',
            Some('x') => {
                let mut digit = || chars.next().and_then(|ch| ch.to_digit(16));
                match (digit(), digit()) {
                    // Dos cifras hexadecimales caben siempre en un byte.
                    (Some(high), Some(low)) => (high * 16 + low) as u8,
                    _ => return Err("detrás de `\\x` van dos cifras hexadecimales".to_owned()),
                }
            }
            Some(other) => {
                return Err(format!(
                    "no hay ningún escape `\\{other}`: están `\\e`, `\\r`, `\\n`, `\\t`, `\\\\` y `\\xNN`"
                ));
            }
            None => {
                return Err("acaba en una barra invertida suelta: se escribe `\\\\`".to_owned());
            }
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cada_escape_da_su_byte() {
        assert_eq!(unescape(r"\e[6n").unwrap(), b"\x1b[6n");
        assert_eq!(unescape(r"\r\n\t\\\x00\xfF").unwrap(), b"\r\n\t\\\x00\xff");
        assert_eq!(unescape("añ 😀").unwrap(), "añ 😀".as_bytes());
        assert_eq!(unescape("").unwrap(), b"");
    }

    #[test]
    fn un_escape_mal_escrito_se_dice() {
        for (text, reason) in [
            (r"a\q", r"`\q`"),
            (r"a\x", "dos cifras"),
            (r"a\x1", "dos cifras"),
            (r"a\x1g", "dos cifras"),
            (r"a\x+1", "dos cifras"),
            (r"a\", "suelta"),
        ] {
            let error = unescape(text).unwrap_err();
            assert!(error.contains(reason), "{text}: {error}");
        }
    }

    #[test]
    fn todos_los_bytes_van_y_vuelven() {
        let all: Vec<u8> = (0..=255).collect();
        for keep_spaces in [true, false] {
            let mut text = String::new();
            escape(&all, &mut text, |_, byte| keep_spaces || byte != b' ');
            assert!(text.bytes().all(|b| b == b' ' || b.is_ascii_graphic()));
            assert_eq!(text.contains(' '), keep_spaces);
            assert_eq!(unescape(&text).unwrap(), all);
        }
    }
}
