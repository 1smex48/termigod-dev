//! Las entradas con las que se mide. Se generan aquí, siempre con los mismos
//! bytes: el único azar es [`Rng`], con una semilla fija por carga.
//!
//! [`ascii`], [`mixed`] y [`tui`] son las tres cargas de caudal del prototipo
//! S3 (nota 0004, «Caudal sin interfaz»), con su generador y sus semillas. El
//! código es el de `spikes/s3-vt/src/bench.rs`, copiado sin cambiar nada de lo
//! que decide los bytes, para que las cifras se puedan comparar: por eso las
//! palabras siguen nombrando versiones de entonces. **Cambiar un byte de una
//! carga deja sin valor lo que se midió antes con ella**; un test fija su
//! SHA-256 y las longitudes que apuntó S3.

/// Una carga: qué bytes recibe el terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Load {
    /// Líneas de texto ASCII, como un registro. De S3.
    Ascii,
    /// Lo que escriben un compilador y un agente. De S3.
    Mixed,
    /// Una interfaz a pantalla completa, con bloques 2026. De S3.
    Tui,
    /// Borrar la pantalla y escribir dos líneas cortas, muy seguido.
    Clear,
    /// Un indicador de progreso que vuelve atrás con retrocesos.
    Backspace,
    /// Repeticiones cortas del último carácter (REP).
    Repeat,
}

/// `CSI H`, `CSI 2 J` y dos líneas: los 33 bytes que midió la revisión de la
/// numeración (nota 0004, «Decisiones (2026-12-22)», punto 7).
const CLEAR: &[u8] = b"\x1b[H\x1b[2Jhola que tal estas\r\nbien\r\n";
/// Cuatro letras y cuatro retrocesos.
const BACKSPACE: &[u8] = b" 42%\x08\x08\x08\x08";
/// Dos filas, cada una con un carácter y su repetición.
const REPEAT: &[u8] = b"\x1b[2;1Hx\x1b[70b\x1b[3;1Hy\x1b[20b";

impl Load {
    /// Al menos `target` bytes de la carga, sin cortar su última línea, su
    /// último fotograma ni su última repetición.
    pub(crate) fn bytes(self, target: usize) -> Vec<u8> {
        let repeated = |unit: &[u8]| unit.repeat(target.div_ceil(unit.len()));
        match self {
            Self::Ascii => ascii(target),
            Self::Mixed => mixed(target),
            Self::Tui => tui(target, 120, 40),
            Self::Clear => repeated(CLEAR),
            Self::Backspace => repeated(BACKSPACE),
            Self::Repeat => repeated(REPEAT),
        }
    }
}

/// Lo que enciende la pantalla alternativa, con lo que empieza [`tui`].
const TUI_START: usize = b"\x1b[?1049h".len();

/// Dos pantallas enteras distintas, los dos primeros fotogramas de [`tui`],
/// para ir de una a otra. La primera enciende antes la pantalla alternativa.
pub(crate) struct Screens {
    first: Vec<u8>,
    second: Vec<u8>,
}

impl Screens {
    pub(crate) fn new(cols: u16, rows: u16) -> Self {
        // Un byte más de lo que ocupa un fotograma da dos.
        let first = tui(1, cols, rows);
        let mut both = tui(first.len() + 1, cols, rows);
        let second = both.split_off(first.len());
        Self { first, second }
    }

    /// La primera pantalla, para un terminal nuevo.
    pub(crate) fn start(&self) -> &[u8] {
        &self.first
    }

    /// La pantalla que toca en la vuelta `index`: distinta de la anterior,
    /// también en la vuelta 0, que sigue a [`start`](Self::start).
    pub(crate) fn turn(&self, index: usize) -> &[u8] {
        if index.is_multiple_of(2) {
            &self.second
        } else {
            self.first.get(TUI_START..).unwrap_or_default()
        }
    }
}

/// xorshift64*: suficiente para variar el contenido y repetible.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, limit: u64) -> u64 {
        self.next() % limit
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len() as u64) as usize]
    }
}

const WORDS: &[&str] = &[
    "compilando",
    "crate",
    "tg-vt",
    "src/lib.rs",
    "warning:",
    "unused",
    "variable",
    "error[E0308]",
    "mismatched",
    "types",
    "expected",
    "found",
    "running",
    "test",
    "ok",
    "FAILED",
    "finished",
    "target/debug",
    "note:",
    "help:",
    "consider",
    "borrowing",
    "here",
    "-->",
    "fn",
    "main()",
    "let",
    "mut",
    "impl",
    "trait",
    "TerminalBackend",
    "snapshot",
    "feed",
    "resize",
    "0.26.0",
    "1.98.0",
    "in",
    "12.34s",
    "passed;",
    "filtered",
    "out",
    "git",
    "diff",
    "--stat",
    "HEAD~1",
];

/// Texto no ASCII cuya anchura no depende del modo de medir: letras con
/// acento, CJK, emoji de un solo punto de código y caracteres de caja. Nada de
/// ZWJ ni selectores de variación: eso se mide aparte, en la tabla de anchuras.
const UNICODE: &[&str] = &[
    "compilación",
    "añadido",
    "según",
    "línea",
    "función",
    "漢字",
    "日本語",
    "テスト",
    "한국어",
    "中文测试",
    "😀",
    "🚀",
    "✅",
    "📦",
    "🔧",
    "│",
    "├──",
    "└──",
    "─────",
    "█████",
    "▓▓▒▒░░",
    "→",
    "•",
];

fn push_words(out: &mut Vec<u8>, rng: &mut Rng, count: u64) {
    for index in 0..count {
        if index > 0 {
            out.push(b' ');
        }
        out.extend_from_slice(rng.pick(WORDS).as_bytes());
    }
}

/// Líneas de texto ASCII, como el volcado de un registro.
fn ascii(target: usize) -> Vec<u8> {
    let mut rng = Rng::new(0x5EED_A5C1);
    let mut out = Vec::with_capacity(target + 256);
    while out.len() < target {
        let words = 6 + rng.below(9);
        push_words(&mut out, &mut rng, words);
        out.extend_from_slice(b"\r\n");
    }
    out
}

/// Salida mixta: lo que escriben un compilador y un agente en un terminal.
/// Proporciones aproximadas por línea: 50 % texto llano, 25 % con colores,
/// 8 % no ASCII, 7 % barras de progreso que se repintan, 3 % títulos y
/// enlaces, 4 % escritura con el cursor colocado y 3 % bloques 2026.
fn mixed(target: usize) -> Vec<u8> {
    let mut rng = Rng::new(0x5EED_31A7);
    let mut out = Vec::with_capacity(target + 1024);
    while out.len() < target {
        match rng.below(100) {
            0..50 => {
                let words = 5 + rng.below(10);
                push_words(&mut out, &mut rng, words);
                out.extend_from_slice(b"\r\n");
            }
            50..75 => colored_line(&mut out, &mut rng),
            75..83 => {
                for index in 0..(4 + rng.below(8)) {
                    if index > 0 {
                        out.push(b' ');
                    }
                    let word = if rng.below(3) == 0 {
                        rng.pick(WORDS)
                    } else {
                        rng.pick(UNICODE)
                    };
                    out.extend_from_slice(word.as_bytes());
                }
                out.extend_from_slice(b"\r\n");
            }
            83..90 => {
                let steps = 3 + rng.below(6);
                for step in 0..steps {
                    let percent = (step + 1) * 100 / steps;
                    let filled = (percent / 5) as usize;
                    out.extend_from_slice(b"\r\x1b[K[");
                    out.extend(std::iter::repeat_n(b'#', filled));
                    out.extend(std::iter::repeat_n(b' ', 20 - filled));
                    out.extend_from_slice(format!("] {percent:3}% ").as_bytes());
                    out.extend_from_slice(rng.pick(WORDS).as_bytes());
                }
                out.extend_from_slice(b"\r\n");
            }
            90..93 => {
                if rng.below(2) == 0 {
                    out.extend_from_slice(b"\x1b]0;");
                    push_words(&mut out, &mut rng, 3);
                    out.extend_from_slice(b"\x07");
                } else {
                    let line = 1 + rng.below(400);
                    out.extend_from_slice(
                        format!(
                            "\x1b]8;;file:///c/proyecto/src/lib.rs#L{line}\x1b\\src/lib.rs:{line}\x1b]8;;\x1b\\ "
                        )
                        .as_bytes(),
                    );
                    push_words(&mut out, &mut rng, 4);
                    out.extend_from_slice(b"\r\n");
                }
            }
            93..97 => {
                let row = 1 + rng.below(30);
                let col = 1 + rng.below(80);
                out.extend_from_slice(format!("\x1b7\x1b[{row};{col}H\x1b[7m").as_bytes());
                push_words(&mut out, &mut rng, 2);
                out.extend_from_slice(b"\x1b[0m\x1b8");
            }
            _ => {
                let lines = 3 + rng.below(8);
                out.extend_from_slice(b"\x1b[?2026h");
                for _ in 0..lines {
                    out.extend_from_slice(b"\x1b[2K\x1b[36m>\x1b[0m ");
                    push_words(&mut out, &mut rng, 6);
                    out.extend_from_slice(b"\r\n");
                }
                out.extend_from_slice(b"\x1b[?2026l");
            }
        }
    }
    out
}

fn colored_line(out: &mut Vec<u8>, rng: &mut Rng) {
    let segments = 2 + rng.below(4);
    for _ in 0..segments {
        match rng.below(4) {
            0 => out.extend_from_slice(format!("\x1b[{}m", 30 + rng.below(8)).as_bytes()),
            1 => out.extend_from_slice(format!("\x1b[1;{}m", 90 + rng.below(8)).as_bytes()),
            2 => out.extend_from_slice(format!("\x1b[38;5;{}m", rng.below(256)).as_bytes()),
            _ => out.extend_from_slice(
                format!(
                    "\x1b[38;2;{};{};{}m",
                    rng.below(256),
                    rng.below(256),
                    rng.below(256)
                )
                .as_bytes(),
            ),
        }
        let words = 1 + rng.below(4);
        push_words(out, rng, words);
        out.extend_from_slice(b"\x1b[0m ");
    }
    out.extend_from_slice(b"\r\n");
}

/// Interfaz de texto a pantalla completa: fotogramas enteros en la pantalla
/// alternativa, cada uno dentro de un bloque de salida sincronizada.
fn tui(target: usize, cols: u16, rows: u16) -> Vec<u8> {
    let mut rng = Rng::new(0x5EED_7017);
    let mut out = Vec::with_capacity(target + 16 * 1024);
    out.extend_from_slice(b"\x1b[?1049h");
    // Al menos un fotograma, aunque `target` sea menor que la cabecera.
    let mut frames = 0;
    while frames == 0 || out.len() < target {
        frames += 1;
        out.extend_from_slice(b"\x1b[?2026h\x1b[H");
        for row in 0..rows {
            let start = out.len();
            match rng.below(5) {
                0 => out.extend_from_slice(
                    format!("\x1b[48;5;{}m\x1b[97m", 17 + rng.below(40)).as_bytes(),
                ),
                1 => out.extend_from_slice(b"\x1b[2m"),
                2 => out.extend_from_slice(format!("\x1b[38;5;{}m", rng.below(256)).as_bytes()),
                _ => {}
            }
            let width_budget = usize::from(cols) - 2;
            let text_start = out.len();
            while out.len() - text_start < width_budget.saturating_sub(16) {
                out.extend_from_slice(rng.pick(WORDS).as_bytes());
                out.push(b' ');
            }
            out.truncate(text_start + (out.len() - text_start).min(width_budget));
            out.extend_from_slice(b"\x1b[0m\x1b[K");
            if row + 1 < rows {
                out.extend_from_slice(b"\r\n");
            }
            debug_assert!(out.len() > start);
        }
        out.extend_from_slice(b"\x1b[?2026l");
    }
    out
}

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha256};

    use super::*;

    fn sha256(bytes: &[u8]) -> String {
        let digest = Sha256::digest(bytes);
        digest.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// Las longitudes de 2 MiB son las de
    /// `spikes/s3-vt/resultados/datos/volumen.json`, y las de 8 MiB, las de
    /// `caudal.json` entre los 16 bloques que dio cada muestra. Los hashes los
    /// calculó también un programa aparte, en perl, que lee las palabras del
    /// código de S3 (nota 0004, «Decisiones (2026-12-24), paquete P19»).
    #[test]
    fn las_cargas_de_s3_tienen_los_mismos_bytes_que_alli() {
        for (load, two_mib, eight_mib, hash) in [
            (
                Load::Ascii,
                2_097_198,
                134_218_016 / 16,
                "c792343db65058f4f95d3910aceec525ce34cceb264216b461d1e024de0e8046",
            ),
            (
                Load::Mixed,
                2_097_190,
                134_218_976 / 16,
                "8672d749a27fe53a578d8e69845606e7d35f3322d983726d5adba0197ade87ba",
            ),
            (
                Load::Tui,
                2_100_091,
                134_261_152 / 16,
                "a7270be65ea39457729e8260981941f1619a27333cf65dcc7f4b5ad8bb26523b",
            ),
        ] {
            let small = load.bytes(2 << 20);
            assert_eq!(small.len(), two_mib, "{load:?}");
            assert_eq!(sha256(&small), hash, "{load:?}");
            // La carga larga es la corta y lo que sigue.
            let large = load.bytes(8 << 20);
            assert_eq!(large.len(), eight_mib, "{load:?}");
            assert!(large.starts_with(&small), "{load:?}");
        }
    }

    #[test]
    fn las_entradas_que_se_vigilan_son_su_unidad_repetida_y_sin_cortar() {
        // Los bytes de cada una por vuelta, escritos otra vez.
        for (load, unit) in [
            (
                Load::Clear,
                &b"\x1b[H\x1b[2Jhola que tal estas\r\nbien\r\n"[..],
            ),
            (Load::Backspace, b" 42%\x08\x08\x08\x08"),
            (Load::Repeat, b"\x1b[2;1Hx\x1b[70b\x1b[3;1Hy\x1b[20b"),
        ] {
            let bytes = load.bytes(1000);
            assert!(bytes.len() >= 1000 && bytes.len() < 1000 + unit.len());
            assert!(bytes.chunks(unit.len()).all(|chunk| chunk == unit));
        }
        assert_eq!(CLEAR.len(), 33);
    }

    #[test]
    fn las_dos_pantallas_son_los_dos_primeros_fotogramas_de_la_interfaz() {
        for (cols, rows) in [(120, 40), (200, 60)] {
            let screens = Screens::new(cols, rows);
            let mut both = screens.start().to_vec();
            both.extend_from_slice(screens.turn(0));
            assert_eq!(both, tui(both.len(), cols, rows));
            assert_eq!(screens.turn(0), screens.turn(2));
            assert_eq!(screens.turn(1), &screens.start()[TUI_START..]);
            for turn in [0, 1] {
                assert!(screens.turn(turn).starts_with(b"\x1b[?2026h\x1b[H"));
                assert!(screens.turn(turn).ends_with(b"\x1b[?2026l"));
            }
            assert_ne!(screens.turn(0), screens.turn(1));
        }
    }
}
