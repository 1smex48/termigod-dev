//! Quitar de lo que escribe el programa las consultas que se quieran esconder.

use std::mem;

use serde::{Deserialize, Serialize};

/// Consultas que se le esconden al núcleo: ni las ve ni las contesta, y el
/// programa se queda sin respuesta, como en un terminal que no las conociera.
/// Todo lo demás le llega igual. Con las cuatro apagadas no se mira nada.
///
/// **Es solo para medir** qué hace un programa cuando nadie le contesta. Se
/// quitan escritas como las escriben los programas, también si llegan partidas por
/// cualquier sitio. Hay formas raras que el núcleo entiende y que pasan: con un
/// control o un byte que no es ASCII en medio, empezadas o acabadas por un control
/// de 8 bits (salvo el que acaba una cadena) o con más de medio kilobyte antes de
/// que se sepa qué son.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct HiddenQueries {
    /// El nombre y la versión del terminal: `CSI > q`, con o sin números.
    pub version: bool,
    /// Lo que mide una celda en píxeles: `CSI 16 t`.
    pub cell_size: bool,
    /// Si se conoce `OSC 7501`, por donde los programas dicen qué están haciendo:
    /// `OSC 7501 ; ?`. Lo que digan con él sí llega.
    pub program_status: bool,
    /// Si hay imágenes de kitty: `APC G` con `a=q`. Las imágenes sí llegan.
    pub kitty_images: bool,
}

/// Lo que se retiene de una secuencia, como mucho, mientras puede ser una de las
/// que se esconden. La de las imágenes, que es la larga, no pasa de cien bytes.
const HELD_MAX: usize = 512;

const BEL: u8 = 0x07;
const CAN: u8 = 0x18;
const SUB: u8 = 0x1a;
const ESC: u8 = 0x1b;
/// El final de una cadena, en 8 bits. Con 7 es `ESC \`.
const ST: u8 = 0x9c;

pub(crate) struct QueryFilter {
    hidden: HiddenQueries,
    /// Lo que ha dejado a medias lo que ya ha pasado.
    open: Open,
    /// Un `ESC` y lo que le sigue, mientras puede ser una consulta.
    held: Vec<u8>,
    /// El `ESC` retenido ha acabado una consulta, y puede que solo sirva para eso.
    ends_query: bool,
    /// Lo que llega son los datos de una consulta que ya se ha quitado.
    dropping: bool,
}

/// Lo que se puede dejar a medias.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Open {
    Nothing,
    /// Un carácter al que le faltan esos bytes.
    Char(u8),
    Escape,
    Csi,
    Osc,
    /// Las demás cadenas. Y lo que lleve un control de 8 bits, que no se sigue:
    /// aquí vale con creer que hay algo a medias.
    Text,
}

impl Open {
    fn after(self, byte: u8) -> Self {
        match (self, byte) {
            (_, ESC) => Self::Escape,
            (Self::Nothing | Self::Char(_), _) => match (self, byte) {
                (Self::Char(left @ 2..), 0x80..=0xbf) => Self::Char(left - 1),
                (_, 0xc2..=0xdf) => Self::Char(1),
                (_, 0xe0..=0xef) => Self::Char(2),
                (_, 0xf0..=0xf4) => Self::Char(3),
                _ => Self::Nothing,
            },
            (_, CAN | SUB) => Self::Nothing,
            (Self::Osc, BEL) => Self::Nothing,
            (Self::Osc | Self::Text, _) => self,
            (_, 0x80..=0x9f) => Self::Text,
            (Self::Escape, b'[') => Self::Csi,
            (Self::Escape, b']') => Self::Osc,
            (Self::Escape, b'P' | b'X' | b'^' | b'_') => Self::Text,
            (Self::Escape, 0x30..=0x7e) | (Self::Csi, 0x40..=0x7e) => Self::Nothing,
            _ => self,
        }
    }
}

/// Qué es lo que se tiene retenido.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Held {
    /// No se sabe todavía.
    Unknown,
    /// Una consulta entera.
    Query,
    /// Una consulta, y detrás van sus datos.
    QueryWithData,
    /// Otra cosa.
    Other,
}

impl QueryFilter {
    /// `None` si no hay nada que esconder.
    pub(crate) fn new(hidden: HiddenQueries) -> Option<Self> {
        (hidden != HiddenQueries::default()).then(|| Self {
            hidden,
            open: Open::Nothing,
            held: Vec::new(),
            ends_query: false,
            dropping: false,
        })
    }

    /// Lo que hay que darle al núcleo de `bytes`, que siguen a los de antes.
    pub(crate) fn pass(&mut self, bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.held.len() + bytes.len());
        for &byte in bytes {
            if byte == ESC {
                self.escape(&mut out);
            } else if self.dropping {
                match byte {
                    CAN | SUB | ST => self.dropping = false,
                    // Los demás controles de 8 bits acaban la cadena y además hacen lo
                    // suyo, pero el núcleo solo los entiende dentro de una.
                    0x80..=0x9f => {
                        self.dropping = false;
                        self.open = Open::Text;
                        out.extend_from_slice(&[ESC, b'_', byte]);
                    }
                    _ => {}
                }
            } else if self.held.is_empty() {
                self.open = self.open.after(byte);
                out.push(byte);
            } else {
                self.held.push(byte);
                self.decide(&mut out);
            }
        }
        out
    }

    /// Lo que quedaba retenido, cuando ya no va a llegar nada más.
    pub(crate) fn finish(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        self.release(&mut out);
        out
    }

    /// Un `ESC` acaba lo que hubiera: una cadena está entera aunque detrás no
    /// venga la barra, y cualquier otra cosa se queda a medias.
    fn escape(&mut self, out: &mut Vec<u8>) {
        let ended = mem::take(&mut self.dropping)
            || match self.held.get(1..) {
                Some([b']', rest @ ..]) => self.hidden.program_status && rest == STATUS_QUERY,
                Some([b'_', b'G', keys @ ..]) => self.hidden.kitty_images && is_image_query(keys),
                _ => false,
            };
        if ended {
            self.remove(out);
        } else {
            self.release(out);
        }
        self.held.push(ESC);
        self.ends_query = ended;
    }

    fn decide(&mut self, out: &mut Vec<u8>) {
        match self.judge() {
            Held::Unknown if self.held.len() < HELD_MAX => {}
            Held::Unknown | Held::Other => self.release(out),
            Held::Query => self.remove(out),
            Held::QueryWithData => {
                self.remove(out);
                self.dropping = true;
            }
        }
    }

    fn judge(&self) -> Held {
        let hidden = self.hidden;
        match self.held.get(1..).unwrap_or_default() {
            [] => Held::Unknown,
            // La barra con la que acaba una consulta que se ha quitado.
            b"\\" if self.ends_query => Held::Query,
            [b'[', rest @ ..] => match rest {
                [] if hidden.version || hidden.cell_size => Held::Unknown,
                [b'>', numbers @ ..] if hidden.version => version_query(numbers),
                _ if hidden.cell_size => cell_size_query(rest),
                _ => Held::Other,
            },
            [b']', rest @ ..] if hidden.program_status => match rest.split_last() {
                Some((&BEL, before)) if before == STATUS_QUERY => Held::Query,
                _ if STATUS_QUERY.starts_with(rest) => Held::Unknown,
                _ => Held::Other,
            },
            [b'_'] if hidden.kitty_images => Held::Unknown,
            [b'_', b'G', keys @ ..] if hidden.kitty_images => match keys.split_last() {
                Some((b';', keys)) if is_image_query(keys) => Held::QueryWithData,
                Some((&ST, keys)) if is_image_query(keys) => Held::Query,
                // Las claves son texto: con otra cosa no se sabe qué entiende.
                Some((b';' | ..b' ' | 0x7f.., _)) => Held::Other,
                _ => Held::Unknown,
            },
            _ => Held::Other,
        }
    }

    /// Lo retenido no era una consulta: pasa.
    fn release(&mut self, out: &mut Vec<u8>) {
        self.open = self.held.iter().fold(self.open, |open, &b| open.after(b));
        out.append(&mut self.held);
    }

    /// Lo retenido era una consulta: se tira.
    ///
    /// Si había algo a medias, la consulta lo ha cortado al empezar. Para que lo
    /// siga cortando se deja en su sitio un final de cadena, que no hace nada más.
    fn remove(&mut self, out: &mut Vec<u8>) {
        self.held.clear();
        if self.open != Open::Nothing {
            self.open = Open::Nothing;
            out.extend_from_slice(b"\x1b\\");
        }
    }
}

/// Lo que va detrás de `OSC` en la consulta del estado del programa.
const STATUS_QUERY: &[u8] = b"7501;?";

fn version_query(numbers: &[u8]) -> Held {
    match numbers.last() {
        None | Some(b'0'..=b'9' | b';') => Held::Unknown,
        Some(b'q') => Held::Query,
        Some(_) => Held::Other,
    }
}

fn cell_size_query(rest: &[u8]) -> Held {
    let zeros = rest.iter().take_while(|&&byte| byte == b'0').count();
    match &rest[zeros..] {
        b"" | b"1" | b"16" | b"16;" => Held::Unknown,
        b"16t" | b"16;t" => Held::Query,
        _ => Held::Other,
    }
}

/// Si esas son las claves de una consulta. De una repetida vale la última.
fn is_image_query(keys: &[u8]) -> bool {
    let mut keys = keys.rsplit(|&byte| byte == b',');
    keys.find_map(|key| key.strip_prefix(b"a=")) == Some(b"q")
}

#[cfg(test)]
pub(crate) mod tests {
    use tg_testkit::{Rng, show};

    use super::*;

    pub(crate) const ALL: HiddenQueries = HiddenQueries {
        version: true,
        cell_size: true,
        program_status: true,
        kitty_images: true,
    };

    /// Las cuatro, en las formas que contesta libghostty (medido).
    const QUERIES: &[(HiddenQueries, &[&[u8]])] = &[
        (
            HiddenQueries {
                version: true,
                ..NONE
            },
            &[
                b"\x1b[>q",
                b"\x1b[>0q",
                b"\x1b[>1q",
                b"\x1b[>00q",
                b"\x1b[>;q",
                b"\x1b[>0;1q",
            ],
        ),
        (
            HiddenQueries {
                cell_size: true,
                ..NONE
            },
            &[b"\x1b[16t", b"\x1b[016t", b"\x1b[16;t"],
        ),
        (
            HiddenQueries {
                program_status: true,
                ..NONE
            },
            &[b"\x1b]7501;?\x07", b"\x1b]7501;?\x1b\\"],
        ),
        (
            HiddenQueries {
                kitty_images: true,
                ..NONE
            },
            &[
                b"\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\",
                b"\x1b_Ga=q,i=1,s=1,v=1,f=24;AAAA\x9c",
                b"\x1b_Ga=q,i=1\x1b\\",
                b"\x1b_Ga=q,i=1\x9c",
                b"\x1b_Ga=q;\x1b\\",
                b"\x1b_Ga=t,a=q,i=1,s=1,v=1,f=24;AAAA\x1b\\",
                // Un BEL no la acaba.
                b"\x1b_Ga=q,i=1;AA\x07AA\x1b\\",
                // Esta la cancela el programa: no hay nada que contestar.
                b"\x1b_Ga=q,i=1;AAAA\x18",
            ],
        ),
    ];

    /// Lo que se parece y no lo es, o está cancelado: el núcleo no contesta, o
    /// contesta a otra cosa.
    const OTHERS: &[&[u8]] = &[
        b"\x1b[>c",
        b"\x1b[>0 q",
        b"\x1b[>0:0q",
        b"\x1b[>4;1m",
        b"\x1b[>1u",
        b"\x1b[ q",
        b"\x1b[2 q",
        b"\x1b[q",
        b"\x1b[?16t",
        b"\x1b[>16t",
        b"\x1b[14t",
        b"\x1b[18t",
        b"\x1b[1t",
        b"\x1b[6t",
        b"\x1b[116t",
        b"\x1b[160t",
        b"\x1b[16;1t",
        b"\x1b[;16t",
        b"\x1b[16:t",
        b"\x1b[16 t",
        b"\x1b[16m",
        b"\x1b[16\x18t",
        b"\x1b[>\x1aq",
        b"\x1b[16\x1b[6n",
        b"\x1b[>\x1b\\q",
        b"\x1b]7501;state=working\x07",
        b"\x1b]7501;?:id=a\x07",
        b"\x1b]7501;??\x1b\\",
        b"\x1b]7501;\x1b\\",
        b"\x1b]7501\x07",
        b"\x1b]7501;?\x18",
        b"\x1b]7501;?\x9c\x07",
        b"\x1b]750;?\x07",
        b"\x1b]10;?\x07",
        b"\x1b]0;7501;?\x07",
        b"\x1b_Ga=t,i=2,s=1,v=1,f=24;AAAA\x1b\\",
        b"\x1b_Ga=q,a=t,i=2,s=1,v=1,f=24;AAAA\x1b\\",
        b"\x1b_Ga=p,i=2\x1b\\",
        b"\x1b_Gi=2,q=2;AAAA\x1b\\",
        b"\x1b_Gm=0;a=q\x1b\\",
        b"\x1b_Ga=q,i=1\x18",
        // La cancela un control de 8 bits, y lo que sigue ya no es suyo.
        b"\x1b_Ga=q,i=1\x9b1mb",
        b"\x1b_Ga=q\x85b;AAAA\x1b\\",
        // El núcleo se salta ese byte, y entonces es una imagen de verdad.
        b"\x1b_Ga=q,\xffa=t,i=2,s=1,v=1,f=24;AAAA\x1b\\",
        b"\x1b_Xa=q;AAAA\x1b\\",
        b"\x1bPGa=q;AAAA\x1b\\",
        b"\x1b\\",
        b"\x1bc",
        b"\x1b\x1b[c",
        "¿sí? \x1b[1mé\x1b[m\r\n".as_bytes(),
    ];

    const NONE: HiddenQueries = HiddenQueries {
        version: false,
        cell_size: false,
        program_status: false,
        kitty_images: false,
    };

    /// Lo que deja pasar de `chunks`, que llegan uno detrás de otro.
    pub(crate) fn filter<'a>(
        hidden: HiddenQueries,
        chunks: impl IntoIterator<Item = &'a [u8]>,
    ) -> Vec<u8> {
        let mut filter = QueryFilter::new(hidden).unwrap();
        let mut out = Vec::new();
        for chunk in chunks {
            out.extend(filter.pass(chunk));
        }
        out.extend(filter.finish());
        out
    }

    /// Comprueba qué pasa de `bytes`, partidos por cada sitio, y de uno en uno.
    #[track_caller]
    fn check(hidden: HiddenQueries, bytes: &[u8], expected: &[u8]) {
        for cut in 0..=bytes.len() {
            let (first, second) = bytes.split_at(cut);
            let seen = filter(hidden, [first, second]);
            let what = || format!("{} por {cut}: {}", show(bytes), show(&seen));
            assert!(seen == expected, "{}", what());
        }
        let seen = filter(hidden, bytes.chunks(1));
        assert_eq!(show(&seen), show(expected));
    }

    #[test]
    fn cada_consulta_se_quita_se_parta_por_donde_se_parta() {
        for (only, queries) in QUERIES {
            for query in *queries {
                let among = [b"a\x1b[1m", *query, b"b\x1b[m"].concat();
                let twice = [b"a", *query, *query, b"b"].concat();
                for hidden in [*only, ALL] {
                    check(hidden, query, b"");
                    check(hidden, &among, b"a\x1b[1mb\x1b[m");
                    check(hidden, &twice, b"ab");
                }
            }
        }
    }

    #[test]
    fn solo_se_quitan_las_que_se_piden() {
        for (own, queries) in QUERIES {
            let others = HiddenQueries {
                version: !own.version,
                cell_size: !own.cell_size,
                program_status: !own.program_status,
                kitty_images: !own.kitty_images,
            };
            for query in *queries {
                check(others, query, query);
            }
        }
        assert!(QueryFilter::new(NONE).is_none());
    }

    #[test]
    fn lo_que_se_parece_pasa_entero() {
        for other in OTHERS {
            check(ALL, other, other);
            check(ALL, &[b"\x1b[16t", *other].concat(), other);
        }
    }

    /// Una consulta corta lo que hubiera a medias, y quitarla no lo deja abierto:
    /// lo de detrás se convertiría en otra cosa.
    #[test]
    fn al_quitarla_lo_que_habia_a_medias_se_queda_cortado() {
        for open in [
            &b"\x1b"[..],
            b"\x1b(",
            b"\x1b[1",
            b"\x1b]0;t\xc3\xadtulo",
            b"\x1bPq",
            b"\x1b_Ga=t",
            b"\x1b[16",
            b"\x1b]7501;",
            b"\xc3",
            b"\xe6\xbc",
        ] {
            for query in [
                &b"\x1b[16t"[..],
                b"\x1b]7501;?\x1b\\",
                b"\x1b_Ga=q;AAAA\x1b\\",
            ] {
                check(
                    ALL,
                    &[open, query, b"c"].concat(),
                    &[open, b"\x1b\\c"].concat(),
                );
            }
        }
        for whole in [
            &b"\x1b(B"[..],
            b"\x1b[1m",
            b"\x1b]0;a\x07",
            b"\x1bPq\x18",
            "漢".as_bytes(),
        ] {
            check(ALL, &[whole, b"\x1b[>q"].concat(), whole);
        }
    }

    /// Un control de 8 bits entre los datos de una imagen también la acaba, y lo que
    /// venga detrás no se pierde: le llega al núcleo como si fuera dentro de una cadena,
    /// que es donde lo entiende.
    #[test]
    fn lo_que_corta_los_datos_de_una_consulta_pasa() {
        for (cut, passed) in [
            (&b"\x9b1mb"[..], &b"\x1b_\x9b1mb"[..]),
            (b"\x84b", b"\x1b_\x84b"),
            (b"\x9d0;b\x07", b"\x1b_\x9d0;b\x07"),
            // Otros bytes altos son datos, aunque estén mal.
            (b"\xa0\xff\xc3\xa9\x1b\\b", b"b"),
        ] {
            check(
                ALL,
                &[b"a\x1b_Ga=q,i=1;AA", cut].concat(),
                &[b"a", passed].concat(),
            );
        }
        // Y sigue abierto para la consulta siguiente.
        check(ALL, b"\x1b_Ga=q;A\x9b1\x1b[16tb", b"\x1b_\x9b1\x1b\\b");
    }

    /// Lo que no puede ser una consulta sale en el acto, y lo que puede serlo no se
    /// guarda sin límite.
    #[test]
    fn no_se_retiene_mas_de_lo_que_hace_falta() {
        let mut filter = QueryFilter::new(ALL).unwrap();
        for (chunk, passed) in [
            (&b"a\x1b"[..], &b"a"[..]),
            (b"[", b""),
            (b"1", b""),
            (b"8", b"\x1b[18"),
            (b"t\x1b", b"t"),
            (b"]0", b"\x1b]0"),
            (b";a\x07\x1b_Gi=1,a=t", b";a\x07"),
            (b";", b"\x1b_Gi=1,a=t;"),
            (b"AAAA", b"AAAA"),
            (b"\x1b", b""),
            (b"\\", b"\x1b\\"),
        ] {
            assert_eq!(show(&filter.pass(chunk)), show(passed));
        }
        for endless in [&b"\x1b[>"[..], b"\x1b[0", b"\x1b_G"] {
            let mut bytes = endless.to_vec();
            bytes.resize(100_000, b'0');
            let passed = filter.pass(&bytes);
            assert_eq!(passed.len(), bytes.len());
            assert!(filter.held.capacity() <= 2 * HELD_MAX);
            filter.pass(b"\x18");
        }
        // Los datos de una que ya se ha quitado, tampoco.
        assert_eq!(filter.pass(b"\x1b_Ga=q;"), b"");
        assert_eq!(filter.pass(&[b'A'; 100_000]), b"");
        assert!(filter.held.is_empty());
        assert_eq!(filter.pass(b"\x1b\\b"), b"b");
    }

    /// Lo mismo, dicho de otra forma: se parte todo por los `ESC` y se mira cada
    /// parte entera.
    fn simple(bytes: &[u8]) -> Vec<u8> {
        let mut starts: Vec<usize> = (0..bytes.len()).filter(|&at| bytes[at] == ESC).collect();
        starts.insert(0, 0);
        starts.push(bytes.len());
        let mut out = Vec::new();
        // Lo último que ha pasado, desde su `ESC`.
        let mut last = Vec::new();
        let mut ends_query = false;
        for (at, ends) in starts.windows(2).enumerate() {
            let part = &bytes[ends[0]..ends[1]];
            let more = at + 2 < starts.len();
            let query = if ends_query && part.starts_with(b"\x1b\\") {
                Some((2, false))
            } else {
                query_len(part, more)
            };
            ends_query = false;
            if let Some((len, by_next)) = query {
                if is_open(&last) {
                    out.extend_from_slice(b"\x1b\\");
                }
                last = part[len..].to_vec();
                if last.first().is_some_and(is_c1) {
                    last.splice(..0, *b"\x1b_");
                }
                ends_query = by_next;
            } else {
                last = part.to_vec();
            }
            out.extend_from_slice(&last);
        }
        out
    }

    /// Un control de 8 bits que no es el final de una cadena.
    fn is_c1(byte: &u8) -> bool {
        matches!(byte, 0x80..=0x9f) && *byte != ST
    }

    /// Lo que ocupa la consulta con la que empieza `part`, y si la acaba lo que
    /// viene detrás. `more` dice si ahí hay otro `ESC`.
    fn query_len(part: &[u8], more: bool) -> Option<(usize, bool)> {
        let digits = |bytes: &[u8]| bytes.iter().all(u8::is_ascii_digit);
        if let Some(rest) = part.strip_prefix(b"\x1b[") {
            let end = rest.iter().position(|byte| matches!(byte, 0x40..=0x7e))?;
            let numbers = &rest[..end];
            let is_query = match rest[end] {
                b'q' => numbers
                    .strip_prefix(b">")
                    .is_some_and(|numbers| numbers.split(|&byte| byte == b';').all(digits)),
                b't' => {
                    let number = numbers.strip_suffix(b";").unwrap_or(numbers);
                    digits(number) && str::from_utf8(number).unwrap().parse() == Ok(16)
                }
                _ => false,
            };
            return is_query.then_some((2 + end + 1, false));
        }
        if let Some(rest) = part.strip_prefix(b"\x1b]7501;?") {
            let len = part.len() - rest.len();
            return match rest.first() {
                Some(&BEL) => Some((len + 1, false)),
                None if more => Some((len, true)),
                _ => None,
            };
        }
        let rest = part.strip_prefix(b"\x1b_G")?;
        let end = rest
            .iter()
            .position(|&byte| matches!(byte, CAN | SUB | 0x80..=0x9f));
        let body = &rest[..end.unwrap_or(rest.len())];
        let keys = body.split(|&byte| byte == b';').next()?;
        let ends = keys.len() < body.len()
            || match end {
                Some(end) => rest[end] == ST,
                None => more,
            };
        let whole = ends && keys.iter().all(|byte| matches!(byte, b' '..=b'~'));
        let action = keys
            .split(|&byte| byte == b',')
            .rfind(|key| key.starts_with(b"a="));
        // El control de 8 bits no es suyo.
        let len = 3 + match end {
            Some(end) => end + usize::from(!is_c1(&rest[end])),
            None => rest.len(),
        };
        (whole && action == Some(b"a=q")).then_some((len, end.is_none()))
    }

    /// Si `last`, que empieza por un `ESC` o no lleva ninguno, deja algo a medias.
    fn is_open(last: &[u8]) -> bool {
        let Some(rest) = last.strip_prefix(b"\x1b") else {
            return last
                .utf8_chunks()
                .last()
                .and_then(|chunk| str::from_utf8(chunk.invalid()).err())
                .is_some_and(|error| error.error_len().is_none());
        };
        let start = rest
            .iter()
            .position(|&byte| matches!(byte, 0x30..=0x7e | CAN | SUB));
        let Some(start) = start else {
            return true;
        };
        let body = &rest[start + 1..];
        let end = match rest[start] {
            b'[' => body
                .iter()
                .position(|&byte| matches!(byte, 0x40..=0x7e | CAN | SUB)),
            b']' => body
                .iter()
                .position(|&byte| matches!(byte, BEL | CAN | SUB)),
            b'P' | b'X' | b'^' | b'_' => body.iter().position(|&byte| matches!(byte, CAN | SUB)),
            _ => return is_open(body),
        };
        end.is_none_or(|end| is_open(&body[end + 1..]))
    }

    /// Trozos de todo lo de arriba, enteros y cortados, uno detrás de otro.
    pub(crate) fn noise(rng: &mut Rng) -> Vec<u8> {
        let mut pieces: Vec<&[u8]> = OTHERS.to_vec();
        for (_, queries) in QUERIES {
            // Más que de las otras.
            pieces.extend(queries.iter().chain(*queries).chain(*queries));
        }
        // El final de una cadena en 8 bits no se sigue en otro sitio, y esa imagen,
        // cortada antes de decir que es una consulta, no lo es.
        pieces.retain(|piece| !piece.contains(&ST) && !piece.starts_with(b"\x1b_Gi=31"));
        pieces.extend([
            &b"abc"[..],
            b"\n",
            "é漢".as_bytes(),
            b"\x1b_Ga=q,i=1,s=1,v=1,f=24;AAAA\x9b1mb",
            b"\x1b_Ga=q,i=1,s=1,v=1,f=24;AAAA\x84b\x9ab",
            b"\x1b_Ga=q,i=1,s=1,v=1,f=24;AAAA\x9d0;b\x07",
        ]);
        let mut below = |bound: usize| rng.below(bound as u64) as usize;
        let mut bytes = Vec::new();
        for _ in 0..=below(12) {
            let piece = pieces[below(pieces.len())];
            let end = if below(3) == 0 {
                below(piece.len() + 1)
            } else {
                piece.len()
            };
            bytes.extend_from_slice(&piece[..end]);
        }
        bytes
    }

    /// Parte `bytes` al azar.
    pub(crate) fn split<'a>(rng: &mut Rng, mut bytes: &'a [u8]) -> Vec<&'a [u8]> {
        let mut chunks = Vec::new();
        while !bytes.is_empty() {
            let len = 1 + rng.below(bytes.len().min(20) as u64) as usize;
            let (chunk, rest) = bytes.split_at(len);
            chunks.push(chunk);
            bytes = rest;
        }
        chunks
    }

    #[test]
    fn con_entrada_al_azar_hace_lo_mismo_que_la_version_simple() {
        let mut rng = Rng::new(7501);
        let mut removed = 0;
        for _ in 0..20_000 {
            let bytes = noise(&mut rng);
            let expected = simple(&bytes);
            let seen = filter(ALL, split(&mut rng, &bytes));
            assert_eq!(show(&seen), show(&expected), "de {}", show(&bytes));
            removed += usize::from(expected != bytes);
        }
        assert!(removed > 5_000, "{removed}");
    }
}
