//! La salida grande de `flood` y su comprobación.
//!
//! Son líneas de 64 cifras hexadecimales, cada una con su número y un relleno
//! que sale de él: quien las recibe las comprueba según llegan, sin guardar
//! nada y sin que haya que decirle un hash. Es el contenido del volcado del
//! prototipo S4 (`spikes/s4-conpty/src/flood.rs`).

use std::fmt;
use std::io;

use super::report::reports;
use super::scan::{Piece, Scanner};
use crate::show::show_short;

/// Lo que mide una línea, sin el salto. El terminal tiene que ser más ancho.
pub const FLOOD_LINE_LEN: usize = 64;

/// Con su `\r\n`.
const LINE_BYTES: usize = FLOOD_LINE_LEN + 2;

/// Lo que va en cada escritura, en líneas: algo menos de 64 KiB.
const BLOCK_LINES: u64 = 990;

/// Cuántas líneas lleva una salida de `mebibytes` MiB: las que hacen falta
/// para llegar, contando los saltos.
pub fn flood_lines(mebibytes: u32) -> u64 {
    (u64::from(mebibytes) * 1024 * 1024).div_ceil(LINE_BYTES as u64)
}

/// splitmix64.
fn mix(seed: u64) -> u64 {
    let mut x = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// La línea número `index`, con su `\r\n`: ocho cifras con el número y 56 de
/// relleno.
fn line(index: u64) -> [u8; LINE_BYTES] {
    let mut out = [b'\r'; LINE_BYTES];
    out[LINE_BYTES - 1] = b'\n';
    // Con 1024 MiB el número cabe en 32 bits de sobra.
    let first = (index << 32) | (mix(index) >> 32);
    let words = [first, mix(first), mix(first ^ 1), mix(first ^ 2)];
    for (digits, word) in out.as_chunks_mut::<16>().0.iter_mut().zip(words) {
        for (position, digit) in digits.iter_mut().enumerate() {
            let nibble = (word >> (60 - 4 * position)) & 0xf;
            *digit = b"0123456789abcdef"[nibble as usize];
        }
    }
    out
}

/// Escribe la salida entera por bloques de algo menos de 64 KiB, cada uno con
/// líneas completas y en una llamada a `write`, que tiene que escribirlo todo.
///
/// Es lo que hace la orden `flood`. Sirve además para dejar el mismo contenido
/// en un archivo y volcarlo desde un shell.
pub fn write_flood(
    mebibytes: u32,
    mut write: impl FnMut(&[u8]) -> io::Result<()>,
) -> io::Result<()> {
    let total = flood_lines(mebibytes);
    let mut block = Vec::with_capacity(BLOCK_LINES as usize * LINE_BYTES);
    let mut next = 0;
    while next < total {
        let end = total.min(next + BLOCK_LINES);
        block.clear();
        for index in next..end {
            block.extend_from_slice(&line(index));
        }
        write(&block)?;
        next = end;
    }
    Ok(())
}

/// Recibe la salida de un terminal por trozos y comprueba el `flood` que lleva
/// dentro. No guarda más que la línea que está a medias.
///
/// Se salta las secuencias de escape. Una que mueve el cursor a otro sitio
/// acaba la línea, igual que un salto.
///
/// ```
/// use tg_testkit::fake_agent::{FloodCheck, write_flood};
///
/// let mut check = FloodCheck::default();
/// check.feed(b"fake-agent guion.txt\r\n");
/// write_flood(1, |block| Ok(check.feed(block))).unwrap();
/// assert_eq!(check.finish().problem(1), None);
/// ```
#[derive(Debug, Clone)]
pub struct FloodCheck {
    scanner: Scanner,
    /// La línea que está a medias.
    partial: Vec<u8>,
    /// La línea que toca, ya escrita.
    expected: [u8; LINE_BYTES],
    /// Cuántas ajenas, sin contar los avisos, van desde la última del `flood`.
    /// `None` antes de la primera.
    strays: Option<u64>,
    summary: FloodSummary,
}

/// Lo que encontró [`FloodCheck`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FloodSummary {
    /// Cuántas líneas del `flood` llegaron bien.
    pub lines: u64,
    /// El número que toca detrás de la última.
    pub next: u64,
    /// Cuántas faltan entre las que llegaron: saltos en la numeración.
    pub missing: u64,
    /// Cuántas llegaron repetidas o tarde.
    pub repeated: u64,
    /// Cuántas líneas con texto no son del `flood`: las de un shell, un aviso
    /// o una línea estropeada.
    pub other: u64,
    /// Cuántas de esas van entre dos del `flood` y no son un aviso: algo se
    /// estropeó, o se repitió un trozo de menos de una línea.
    pub inside: u64,
    /// Las primeras de esas, para el mensaje.
    pub samples: Vec<Vec<u8>>,
}

impl Default for FloodCheck {
    fn default() -> Self {
        Self {
            scanner: Scanner::default(),
            partial: Vec::with_capacity(LINE_BYTES),
            expected: line(0),
            strays: None,
            summary: FloodSummary::default(),
        }
    }
}

impl FloodCheck {
    /// Recibe el trozo siguiente.
    pub fn feed(&mut self, mut bytes: &[u8]) {
        while let Some(&first) = bytes.first() {
            // Lo normal: toca una línea y es la esperada, entera.
            if self.partial.is_empty()
                && self.scanner.at_text()
                && let Some(rest) = bytes.strip_prefix(&self.expected)
            {
                self.accept(self.summary.next);
                bytes = rest;
                continue;
            }
            match self.scanner.feed(first) {
                Some(Piece::Text(byte)) => {
                    // Más larga ya no es una línea del `flood`; se guarda lo
                    // justo para verlo.
                    if self.partial.len() <= FLOOD_LINE_LEN {
                        self.partial.push(byte);
                    }
                }
                Some(Piece::Break | Piece::Sequence { moves: true }) => self.end_line(),
                Some(Piece::Sequence { moves: false }) | None => {}
            }
            bytes = &bytes[1..];
        }
    }

    /// Lo que encontró, con lo que quedara a medias.
    pub fn finish(mut self) -> FloodSummary {
        self.end_line();
        self.summary
    }

    /// Lo que encontró hasta ahora.
    pub fn summary(&self) -> &FloodSummary {
        &self.summary
    }

    fn end_line(&mut self) {
        if self.partial.is_empty() {
            return;
        }
        let index = str::from_utf8(&self.partial)
            .ok()
            .and_then(|text| text.get(..8))
            .and_then(|digits| u64::from_str_radix(digits, 16).ok())
            .filter(|&index| line(index)[..FLOOD_LINE_LEN] == self.partial);
        match index {
            Some(index) => self.accept(index),
            None => {
                self.summary.other += 1;
                if let Some(strays) = &mut self.strays
                    && reports(&self.partial).is_empty()
                {
                    *strays += 1;
                }
                if self.summary.samples.len() < 4 {
                    self.summary.samples.push(self.partial.clone());
                }
            }
        }
        self.partial.clear();
    }

    /// Cuenta la línea `index`, que llegó bien.
    fn accept(&mut self, index: u64) {
        let summary = &mut self.summary;
        summary.inside += self.strays.replace(0).unwrap_or(0);
        if index < summary.next {
            summary.repeated += 1;
            return;
        }
        summary.lines += 1;
        summary.missing += index - summary.next;
        summary.next = index + 1;
        self.expected = line(summary.next);
    }
}

impl FloodSummary {
    /// Qué le pasa a un `flood` de `mebibytes` MiB, o `None` si llegó entero,
    /// en orden y sin repetir nada.
    ///
    /// Las líneas ajenas de antes de la primera y de después de la última no
    /// son un problema, porque pueden ser de un shell. Por eso un trozo de
    /// menos de una línea que se repita justo detrás de la última solo se ve
    /// en [`other`](Self::other).
    pub fn problem(&self, mebibytes: u32) -> Option<String> {
        let total = flood_lines(mebibytes);
        (self.lines != total || self.next != total || self.repeated != 0 || self.inside != 0)
            .then(|| format!("de {total} líneas, {self}"))
    }
}

impl fmt::Display for FloodSummary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "llegaron bien {}, la última la {}; faltan {} entre medias, {} repetidas o tarde y {} ajenas, {} en medio",
            self.lines,
            self.next.wrapping_sub(1) as i64,
            self.missing,
            self.repeated,
            self.other,
            self.inside
        )?;
        for sample in &self.samples {
            write!(f, "\n  «{}»", show_short(sample, 80))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Las primeras `count` líneas.
    fn lines(count: u64) -> Vec<Vec<u8>> {
        (0..count).map(|index| line(index).to_vec()).collect()
    }

    fn check(output: &[u8]) -> FloodSummary {
        let mut check = FloodCheck::default();
        check.feed(output);
        check.finish()
    }

    #[test]
    fn las_lineas_son_ascii_distintas_y_con_su_numero() {
        let all: Vec<u8> = lines(300).concat();
        let text = str::from_utf8(&all).unwrap();
        let mut seen = std::collections::HashSet::new();
        for (index, line) in text.split_terminator("\r\n").enumerate() {
            assert_eq!(line.len(), FLOOD_LINE_LEN);
            assert_eq!(usize::from_str_radix(&line[..8], 16), Ok(index));
            assert!(seen.insert(&line[8..]), "relleno repetido en la {index}");
            // Los cuatro trozos del relleno cambian.
            assert!(seen.insert(&line[16..32]) && seen.insert(&line[48..]));
        }
        assert_eq!(seen.len(), 900);
        // Fija el contenido: si cambia, un archivo guardado deja de valer.
        assert_eq!(&line(0)[..], FIRST_LINE);
    }

    const FIRST_LINE: &[u8] =
        b"00000000e220a839431a4ed3196e65543344bf1e9baeccb81f5d6b1d1cdccf38\r\n";

    #[test]
    fn la_salida_mide_lo_que_dice_y_va_en_bloques_de_lineas_enteras() {
        let mut blocks = Vec::new();
        write_flood(1, |block| {
            blocks.push(block.to_vec());
            Ok(())
        })
        .unwrap();
        for block in &blocks {
            assert!(block.len() <= 64 * 1024 && block.ends_with(b"\r\n"));
            assert_eq!(block.len() % LINE_BYTES, 0);
        }
        let all = blocks.concat();
        assert_eq!(all.len() as u64, flood_lines(1) * LINE_BYTES as u64);
        assert!((1024 * 1024..1024 * 1024 + LINE_BYTES).contains(&all.len()));
        assert_eq!(check(&all).problem(1), None);
        assert_eq!(flood_lines(100), 1_588_752);
    }

    #[test]
    fn se_comprueba_igual_en_trozos_de_cualquier_tamano() {
        let mut output = b"PS> fake-agent guion.txt\r\n\x1b[?2026h".to_vec();
        output.extend(lines(20).concat());
        output.extend(b"\x1b]2;titulo\x07PS> ");
        let whole = check(&output);
        assert_eq!((whole.lines, whole.next), (20, 20));
        assert_eq!((whole.missing, whole.repeated, whole.other), (0, 0, 2));
        assert_eq!(whole.samples, [&b"PS> fake-agent guion.txt"[..], b"PS> "]);
        for size in 1..150 {
            let mut check = FloodCheck::default();
            output.chunks(size).for_each(|chunk| check.feed(chunk));
            assert_eq!(check.finish(), whole, "trozos de {size}");
        }
    }

    #[test]
    fn el_cursor_que_se_mueve_acaba_la_linea_y_lo_demas_no() {
        let [first, second] = [line(0), line(1)];
        let mut output = first[..64].to_vec();
        output.extend(b"\x1b[2;1H");
        output.extend(&second[..30]);
        output.extend(b"\x1b[0m\x1b]2;t\x1b\\");
        output.extend(&second[30..64]);
        let summary = check(&output);
        assert_eq!((summary.lines, summary.other), (2, 0));

        // Una línea dentro de un título no se ve en la pantalla.
        let title = [b"\x1b]2;", &first[..], b"\x07"].concat();
        let summary = check(&title);
        assert_eq!((summary.lines, summary.other), (0, 0));
    }

    #[test]
    fn se_ve_lo_que_falta_lo_que_se_repite_y_lo_que_llega_roto() {
        let total = flood_lines(1);
        let good = lines(total);
        type Spoil = fn(&mut Vec<Vec<u8>>);
        let table: [(Spoil, &str); 12] = [
            (|l| drop(l.remove(5)), "faltan 1 entre medias, 0 repetidas"),
            (|l| drop(l.pop()), "la última la 15886; faltan 0"),
            (|l| l.insert(5, l[4].clone()), "1 repetidas"),
            (|l| l.swap(5, 6), "faltan 1 entre medias, 1 repetidas"),
            (
                |l| l[5][40] ^= 1,
                "faltan 1 entre medias, 0 repetidas o tarde y 1 ajenas",
            ),
            (|l| l[5].truncate(63), "1 ajenas"),
            (|l| l[5].insert(40, b'0'), "1 ajenas"),
            (
                |l| l.push(line(l.len() as u64).to_vec()),
                "faltan 0 entre medias, 0",
            ),
            // Tantas como tiene que haber, pero no las que tocan.
            (
                |l| {
                    l.push(line(l.len() as u64).to_vec());
                    l.remove(5);
                },
                "faltan 1 entre medias",
            ),
            // Trozos repetidos de menos de una línea: el final de una, uno a
            // caballo entre dos y dos en sitios distintos.
            (
                |l| l.insert(6, l[5][26..].to_vec()),
                "0 repetidas o tarde y 1 ajenas, 1 en medio",
            ),
            (
                |l| l.insert(6, [&l[6][..10], &l[5][54..]].concat()),
                "0 repetidas o tarde y 1 ajenas, 1 en medio",
            ),
            (
                |l| {
                    l.insert(9, l[8][60..].to_vec());
                    l.insert(6, l[5][1..].to_vec());
                },
                "2 ajenas, 2 en medio",
            ),
        ];
        assert_eq!(check(&good.concat()).problem(1), None);
        for (index, (spoil, expected)) in table.into_iter().enumerate() {
            let mut bad = good.clone();
            spoil(&mut bad);
            let problem = check(&bad.concat()).problem(1).unwrap();
            assert!(problem.contains(expected), "defecto {index}: {problem}");
        }
        assert!(check(b"").problem(1).unwrap().contains("bien 0"));
    }

    /// Lo que escribe un shell antes y después, y un aviso de Ctrl+C, que cae
    /// donde cae.
    #[test]
    fn lo_ajeno_que_puede_estar_ahi_no_es_un_problema() {
        let mut output = lines(flood_lines(1));
        output.insert(700, b"<<0:ctrl-c:1>>\r\n".to_vec());
        output.insert(0, b"PS> fake-agent guion.txt\r\n".to_vec());
        output.push(b"PS> ".to_vec());
        let summary = check(&output.concat());
        assert_eq!((summary.other, summary.inside), (3, 0));
        assert_eq!(summary.problem(1), None);
    }
}
