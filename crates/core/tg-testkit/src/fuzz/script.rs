//! El generador de guiones aleatorios, con su propio generador de números.

use serde::Serialize;
use tg_vt::{
    InputEvent, Key, KeyAction, KeyEvent, Modifiers, MouseButton, MouseEvent, MouseEventKind,
    WheelDirection,
};

/// Generador de números pseudoaleatorios SplitMix64 (Steele, Lea y Flood,
/// 2014), sin dependencias.
///
/// Solo usa sumas, multiplicaciones y desplazamientos de enteros de 64 bits
/// que dan la vuelta al desbordarse, así que la misma semilla da la misma
/// secuencia en todos los sistemas y en todas las arquitecturas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rng {
    state: u64,
}

impl Rng {
    /// Un generador que empieza en `seed`.
    pub const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// El siguiente número.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Un número de `0` a `bound - 1`. Con `bound` 0, da 0.
    pub fn below(&mut self, bound: u64) -> u64 {
        if bound == 0 {
            return 0;
        }
        self.next_u64() % bound
    }

    /// Un índice de `0` a `len - 1`. Con `len` 0, da 0.
    pub(super) fn index(&mut self, len: usize) -> usize {
        let len = u64::try_from(len).unwrap_or(u64::MAX);
        usize::try_from(self.below(len)).unwrap_or(0)
    }

    /// Un elemento de `items`, que no puede estar vacío.
    pub(super) fn pick<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
        items.get(self.index(items.len()))
    }

    /// `true` con probabilidad `numerator / denominator`.
    pub(super) fn chance(&mut self, numerator: u64, denominator: u64) -> bool {
        self.below(denominator) < numerator
    }

    fn small(&mut self, bound: u64) -> u64 {
        self.below(bound)
    }
}

/// Una operación de un guion aleatorio.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum Op {
    /// Bytes para `feed`.
    Feed(Vec<u8>),
    /// Un cambio de tamaño.
    Resize {
        /// Columnas.
        cols: u16,
        /// Filas.
        rows: u16,
    },
    /// Adelanta el reloj tantos milisegundos y llama a `tick`.
    Tick(u64),
    /// Una entrada para `encode_input`.
    Input(InputEvent),
    /// Un punto en el que se comparan los backends.
    Checkpoint,
}

/// Un guion: el tamaño inicial y las operaciones.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Script {
    /// Columnas y filas iniciales.
    pub size: (u16, u16),
    /// Las operaciones, en orden.
    pub ops: Vec<Op>,
}

/// El guion de la semilla `seed`, con `ops` operaciones. Siempre el mismo
/// para la misma semilla y el mismo número de operaciones.
pub fn script(seed: u64, ops: usize) -> Script {
    let mut rng = Rng::new(seed);
    let size = (grid_cols(&mut rng), grid_rows(&mut rng));
    let mut out = Vec::with_capacity(ops + 1);
    while out.len() < ops {
        push_op(&mut rng, &mut out);
    }
    out.truncate(ops);
    Script { size, ops: out }
}

/// Añade a `out` la operación que toque o, si es un carácter partido, las dos.
pub(super) fn push_op(rng: &mut Rng, out: &mut Vec<Op>) {
    match rng.below(100) {
        0..=37 => {
            let mut bytes = Vec::new();
            for _ in 0..=rng.small(3) {
                bytes.extend(piece(rng));
            }
            out.push(Op::Feed(bytes));
        }
        38..=45 => out.push(Op::Feed(arbitrary(rng))),
        46..=53 => {
            let mut bytes = piece(rng);
            let keep = rng.index(bytes.len().max(1));
            bytes.truncate(keep.max(1));
            out.push(Op::Feed(bytes));
        }
        54..=59 => {
            // Un carácter de varios bytes, partido entre dos `feed`.
            let text = rng.pick(UNICODE).copied().unwrap_or("é");
            let bytes = text.as_bytes();
            let cut = 1 + rng.index(bytes.len().saturating_sub(1).max(1));
            let (first, second) = bytes.split_at(cut.min(bytes.len()));
            out.push(Op::Feed(first.to_vec()));
            if !second.is_empty() {
                out.push(Op::Feed(second.to_vec()));
            }
        }
        60..=65 => out.push(Op::Resize {
            cols: grid_cols(rng),
            rows: grid_rows(rng),
        }),
        66..=76 => {
            let ms = match rng.below(4) {
                0 => 0,
                1 => 150,
                _ => rng.small(200),
            };
            out.push(Op::Tick(ms));
        }
        77..=85 => out.push(Op::Input(input(rng))),
        86..=93 => out.push(Op::Checkpoint),
        _ => {
            let lines = 1 + rng.small(30);
            let mut bytes = Vec::new();
            for line in 0..lines {
                bytes.extend(format!("línea {line} {}\r\n", rng.small(1000)).into_bytes());
            }
            out.push(Op::Feed(bytes));
        }
    }
}

pub(super) fn grid_cols(rng: &mut Rng) -> u16 {
    let choices: [u16; 7] = [1, 2, 3, 10, 20, 40, 80];
    if rng.chance(1, 3) {
        rng.pick(&choices).copied().unwrap_or(20)
    } else {
        u16::try_from(1 + rng.small(80)).unwrap_or(20)
    }
}

pub(super) fn grid_rows(rng: &mut Rng) -> u16 {
    let choices: [u16; 5] = [1, 2, 3, 6, 24];
    if rng.chance(1, 3) {
        rng.pick(&choices).copied().unwrap_or(6)
    } else {
        u16::try_from(1 + rng.small(24)).unwrap_or(6)
    }
}

/// Texto que no es ASCII: anchos, combinantes, emoji, y caracteres de anchura
/// dudosa.
const UNICODE: &[&str] = &[
    "é",
    "e\u{301}",
    "漢字",
    "かな",
    "한",
    "Ａ",
    "😀",
    "👩\u{200d}💻",
    "❤\u{fe0f}",
    "👍\u{1f3fd}",
    "🇪🇸",
    "\u{200b}",
    "\u{200d}",
    "क्ष",
    "ที่",
    "─█⣿",
    "\u{a0}",
];

/// Modos que el generador enciende y apaga.
const MODES: &[u16] = &[
    1, 6, 7, 12, 25, 47, 1000, 1002, 1003, 1004, 1006, 1007, 1016, 1047, 1048, 1049, 2004, 2026,
    2027, 2031, 2048, 9001,
];

/// Un trozo válido: texto, un control o una secuencia completa.
pub(super) fn piece(rng: &mut Rng) -> Vec<u8> {
    let n = |rng: &mut Rng, bound: u64| rng.small(bound);
    let text = match rng.below(30) {
        0..=4 => {
            let len = 1 + rng.small(20);
            (0..len)
                .map(|_| {
                    let letters = b"abcxyzABC 0123456789.-_";
                    char::from(rng.pick(letters).copied().unwrap_or(b'a'))
                })
                .collect()
        }
        5..=7 => rng.pick(UNICODE).copied().unwrap_or("é").to_owned(),
        8 => rng
            .pick(&["\r", "\n", "\r\n", "\t", "\x08", "\x07", "\x0b", "\x0c"])
            .copied()
            .unwrap_or("\n")
            .to_owned(),
        9 => {
            let dir = rng.pick(b"ABCDEFGd").copied().unwrap_or(b'A');
            format!("\x1b[{}{}", n(rng, 40), char::from(dir))
        }
        10 => format!("\x1b[{};{}H", n(rng, 30), n(rng, 90)),
        11 => {
            let op = rng.pick(b"JKJK@PLMXST").copied().unwrap_or(b'K');
            format!("\x1b[{}{}", n(rng, 5), char::from(op))
        }
        12 | 13 => {
            let params = [
                "0",
                "1",
                "2",
                "3",
                "4",
                "4:3",
                "5",
                "7",
                "8",
                "9",
                "21",
                "22",
                "23",
                "24",
                "27",
                "29",
                "31",
                "39",
                "42",
                "49",
                "53",
                "93",
                "104",
                "38;5;200",
                "48;2;1;2;3",
                "58;5;9",
                "",
            ];
            let count = 1 + rng.small(3);
            let list: Vec<&str> = (0..count)
                .map(|_| rng.pick(&params).copied().unwrap_or("0"))
                .collect();
            format!("\x1b[{}m", list.join(";"))
        }
        14 | 15 => {
            let mode = rng.pick(MODES).copied().unwrap_or(1);
            let set = if rng.chance(1, 2) { 'h' } else { 'l' };
            format!("\x1b[?{mode}{set}")
        }
        16 => format!("\x1b[?{}$p", rng.pick(MODES).copied().unwrap_or(2026)),
        17 => rng
            .pick(&[
                "\x1b[c",
                "\x1b[>c",
                "\x1b[6n",
                "\x1b[5n",
                "\x1b[>0q",
                "\x1b[16t",
                "\x1b[18t",
                "\x1b[14t",
                "\x1b[?u",
                "\x1b[?996n",
                "\x1b[?6n",
            ])
            .copied()
            .unwrap_or("\x1b[c")
            .to_owned(),
        18 => match rng.below(3) {
            0 => format!("\x1b[>{}u", n(rng, 32)),
            1 => format!("\x1b[<{}u", n(rng, 4)),
            _ => format!("\x1b[={};{}u", n(rng, 32), 1 + n(rng, 3)),
        },
        19 => {
            let terminator = if rng.chance(1, 2) { "\x07" } else { "\x1b\\" };
            let body = rng
                .pick(&[
                    "0;título",
                    "2;otro",
                    "7;file://equipo/ruta",
                    "8;;https://e.com",
                    "8;id=x;https://e.com/b",
                    "8;;",
                    "133;A",
                    "133;B",
                    "133;C",
                    "133;D;1",
                    "9;aviso",
                    "9;9;C:\\ruta",
                    "9;4;1;50",
                    "777;notify;t;c",
                    "99;;hola",
                    "7501;state=working:app=x",
                    "7501;?",
                    "7400;desconocido",
                    "52;c;?",
                ])
                .copied()
                .unwrap_or("0;t");
            format!("\x1b]{body}{terminator}")
        }
        20 => rng
            .pick(&[
                "\x1b7", "\x1b8", "\x1bM", "\x1bD", "\x1bE", "\x1b(B", "\x1b=", "\x1b>", "\x1bc",
            ])
            .copied()
            .unwrap_or("\x1b7")
            .to_owned(),
        21 => format!("\x1b[{};{}r", n(rng, 10), n(rng, 30)),
        22 => rng
            .pick(&[
                "\x1bP$qm\x1b\\",
                "\x1bP+q544e\x1b\\",
                "\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\",
                "\x1b^privado\x1b\\",
            ])
            .copied()
            .unwrap_or("\x1bP$qm\x1b\\")
            .to_owned(),
        23 => "\x1b[?2026h".to_owned(),
        24 => "\x1b[?2026l".to_owned(),
        _ => {
            let len = 1 + rng.small(60);
            let ch = char::from(b'a' + u8::try_from(rng.small(26)).unwrap_or(0));
            std::iter::repeat_n(ch, usize::try_from(len).unwrap_or(1)).collect()
        }
    };
    text.into_bytes()
}

/// Bytes cualesquiera, con más probabilidad para los que tienen significado:
/// ESC, los controles C1 en bytes sueltos, las continuaciones de UTF-8 y los
/// primeros bytes de un carácter de varios.
pub(super) fn arbitrary(rng: &mut Rng) -> Vec<u8> {
    let len = 1 + rng.small(12);
    (0..len)
        .map(|_| match rng.below(8) {
            0 => 0x1b,
            1 => 0x80 + u8::try_from(rng.small(32)).unwrap_or(0),
            2 => 0x80 + u8::try_from(rng.small(64)).unwrap_or(0),
            3 => 0xc0 + u8::try_from(rng.small(64)).unwrap_or(0),
            4 => u8::try_from(rng.small(32)).unwrap_or(0),
            _ => u8::try_from(rng.small(256)).unwrap_or(0),
        })
        .collect()
}

fn mods(rng: &mut Rng) -> Modifiers {
    Modifiers {
        shift: rng.chance(1, 4),
        ctrl: rng.chance(1, 4),
        alt: rng.chance(1, 6),
        super_key: rng.chance(1, 12),
        caps_lock: rng.chance(1, 12),
    }
}

/// Una entrada cualquiera: una tecla, el pegado, el foco o el ratón.
fn input(rng: &mut Rng) -> InputEvent {
    match rng.below(10) {
        0..=6 => {
            let keys = [
                Key::Enter,
                Key::Tab,
                Key::Backspace,
                Key::Escape,
                Key::Insert,
                Key::Delete,
                Key::Home,
                Key::End,
                Key::PageUp,
                Key::PageDown,
                Key::ArrowUp,
                Key::ArrowDown,
                Key::ArrowLeft,
                Key::ArrowRight,
                Key::Unidentified,
            ];
            let mods = mods(rng);
            let key = match rng.below(3) {
                0 => rng.pick(&keys).copied().unwrap_or(Key::Enter),
                1 => Key::F(u8::try_from(rng.small(26)).unwrap_or(1)),
                _ => Key::Char(
                    rng.pick(&['a', 'z', 'q', '1', ' ', '[', '/', 'ñ'])
                        .copied()
                        .unwrap_or('a'),
                ),
            };
            let (text, unshifted) = match key {
                Key::Char(ch) if mods.shift => (Some(ch.to_uppercase().collect()), Some(ch)),
                Key::Char(ch) => (Some(ch.to_string()), Some(ch)),
                Key::Unidentified => (Some("ñ".to_owned()), None),
                _ => (None, None),
            };
            let action = match rng.below(6) {
                0 => KeyAction::Release,
                1 => KeyAction::Repeat,
                _ => KeyAction::Press,
            };
            InputEvent::Key(KeyEvent {
                key,
                mods,
                consumed_mods: if mods.shift && text.is_some() {
                    Modifiers::SHIFT
                } else {
                    Modifiers::NONE
                },
                text,
                unshifted,
                action,
                physical: None,
            })
        }
        7 => {
            let texts = ["hola", "a\nb", "x\x1b[201~y", "\r\n", "漢😀"];
            InputEvent::Paste(rng.pick(&texts).copied().unwrap_or("hola").to_owned())
        }
        8 => InputEvent::Focus(rng.chance(1, 2)),
        _ => {
            let buttons = [MouseButton::Left, MouseButton::Middle, MouseButton::Right];
            let button = rng.pick(&buttons).copied().unwrap_or(MouseButton::Left);
            let kind = match rng.below(4) {
                0 => MouseEventKind::Press(button),
                1 => MouseEventKind::Release(button),
                2 => MouseEventKind::Move(Some(button)),
                _ => MouseEventKind::Wheel(WheelDirection::Up),
            };
            InputEvent::Mouse(MouseEvent {
                kind,
                mods: mods(rng),
                col: u16::try_from(rng.small(100)).unwrap_or(0),
                row: u16::try_from(rng.small(30)).unwrap_or(0),
            })
        }
    }
}
