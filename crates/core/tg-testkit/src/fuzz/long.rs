//! Las vueltas de la pasada larga: cada semilla da un guion que lleva, además de
//! lo de la corta, lo que ella no toca.
//!
//! - Las opciones del núcleo: cuánto historial guarda, si agrupa grafemas y si
//!   trae filas al crecer.
//! - Trozos largos, con varias secuencias, partidos por cualquier byte y dados
//!   seguidos: «juntando» los recibe de una vez.
//! - Lo que sube muchas filas con pocos bytes.
//! - Moverse por el historial y leer texto de él, por medio de todo lo demás.
//!
//! El generador es otro que el de la pasada corta, para no cambiarle a ella ni un
//! byte.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

use serde::Serialize;
use tg_vt::contract::snapshot_reflects_script;
use tg_vt::{CellPos, GridSize, Scroll, TerminalBackend, TerminalOptions, TextSpan};

use super::script::{Op, Rng, arbitrary, grid_cols, grid_rows, piece, push_op};
use super::{FuzzSummary, Lanes, describe, grid};
use crate::corpus::{CORPUS_INPUT, CORPUS_OPTIONS};
use crate::runner::panic_message;
use crate::suite::NewBackend;

/// Una operación de un guion largo.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum LongOp {
    /// Una de las de la pasada corta.
    Op(Op),
    /// Mueve por el historial lo que se ve.
    Scroll(Scroll),
    /// Lleva arriba una de las líneas que se conserven en ese momento: la que
    /// salga contando así desde la más antigua, y dando la vuelta.
    ScrollTo(u64),
    /// Lee el texto entre dos celdas.
    Read {
        /// La línea de la primera, contada como en [`ScrollTo`](Self::ScrollTo), y
        /// su columna, que puede no existir.
        from: (u64, u16),
        /// Cuántas líneas más abajo está la otra, y su columna.
        to: (u64, u16),
    },
}

/// Un guion largo.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LongScript {
    /// Columnas y filas iniciales.
    pub size: (u16, u16),
    /// Con qué opciones se crean los núcleos.
    pub options: TerminalOptions,
    /// Las operaciones, en orden.
    pub ops: Vec<LongOp>,
}

/// Lo que mueve muchas filas, o las cambia de sitio, con pocos bytes.
const HEAVY: [&str; 30] = [
    "\x1b[60000b",
    "\x1b[500b",
    "\x1b[9999S",
    "\x1b[999T",
    "\x1b[999L",
    "\x1b[999M",
    "\x1b[999H\nx\x1b[22J",
    "\x1b[999H\nx\x1b[2J",
    "\x1b]133;A\x07\x1b[999H\nx\x1b[2J",
    "\x1b[3J",
    "\x1b[H\x1b[2J\x1b[3J",
    "\x1bc",
    "\x1b[!p",
    "\x1b#8",
    "\x1b[?1049h",
    "\x1b[?1049l",
    "\x1b[?47h",
    "\x1b[?47l",
    "\x1b[2;4r",
    "\x1b[r",
    "\x1b[?69h\x1b[2;8s",
    "\x1b[?69l",
    "\x1b[?1045h",
    "\x1b[3g",
    "\x1b[?7l",
    "\x1b[?7h",
    "\x1b[4h",
    "\x1b[4l",
    "\x1b[9999G漢",
    "\x1b_Ga=T,f=24,s=1,v=1,c=1,r=9999;AAAA\x1b\\",
];

/// Cuántos `feed` de cada guion se pasan por `snapshot_reflects_script`, cuyo
/// coste crece con el cuadrado.
const CONTRACT_CHUNKS: usize = 12;

/// El guion largo de la semilla `seed`, siempre el mismo.
pub fn long_script(seed: u64) -> LongScript {
    let mut rng = Rng::new(seed);
    let size = (grid_cols(&mut rng), grid_rows(&mut rng));
    let options = TerminalOptions {
        scrollback_lines: rng
            .pick(&[10_000, 10_000, 1_000, 40, 3, 1, 0])
            .copied()
            .unwrap_or(0),
        grapheme_clustering: !rng.chance(1, 4),
        resize_pulls_scrollback: rng.chance(1, 2),
        // La app no las enciende; con ellas, el núcleo hace más cosas.
        kitty_image_storage_limit: if rng.chance(1, 4) { 1 << 20 } else { 0 },
        ..CORPUS_OPTIONS
    };
    // En uno de cada cuatro no se mueve lo que se ve: ver `Lanes::look`.
    let moves = !rng.chance(1, 4);
    let count = 40 + rng.index(260);
    let mut ops = Vec::with_capacity(count + 8);
    while ops.len() < count {
        match rng.below(100) {
            0..=49 => {
                let mut base = Vec::new();
                push_op(&mut rng, &mut base);
                ops.extend(base.into_iter().map(LongOp::Op));
            }
            50..=72 => {
                let bytes = blob(&mut rng);
                cut(&mut rng, &bytes, &mut ops);
            }
            73..=75 => ops.push(LongOp::Op(Op::Resize {
                cols: grid_cols(&mut rng),
                rows: grid_rows(&mut rng),
            })),
            76..=84 if moves => ops.push(match rng.below(6) {
                0 => LongOp::Scroll(Scroll::Bottom),
                1 => LongOp::ScrollTo(rng.next_u64()),
                _ => LongOp::Scroll(Scroll::By(by(&mut rng))),
            }),
            85..=92 => ops.push(LongOp::Read {
                from: (rng.next_u64(), column(&mut rng)),
                to: (rng.below(60), column(&mut rng)),
            }),
            _ => ops.push(LongOp::Op(Op::Checkpoint)),
        }
    }
    LongScript { size, options, ops }
}

/// De 18 líneas hacia arriba a 11 hacia abajo.
fn by(rng: &mut Rng) -> i64 {
    i64::try_from(rng.below(30)).unwrap_or(0) - 18
}

fn column(rng: &mut Rng) -> u16 {
    u16::try_from(rng.below(90)).unwrap_or(0)
}

/// Unos cuantos trozos seguidos: de los de la pasada corta, bytes cualesquiera y
/// de los de [`HEAVY`], alguno sin acabar.
fn blob(rng: &mut Rng) -> Vec<u8> {
    let mut bytes = Vec::new();
    for _ in 0..2 + rng.below(9) {
        let mut next = match rng.below(8) {
            0 => arbitrary(rng),
            1 => rng.pick(&HEAVY).copied().unwrap_or("").as_bytes().to_vec(),
            _ => piece(rng),
        };
        if rng.chance(1, 8) {
            next.truncate(rng.index(next.len()));
        }
        bytes.extend(next);
    }
    bytes
}

/// Añade `bytes` partidos por donde salga: uno a uno, si son pocos, o en hasta
/// ocho `feed`.
fn cut(rng: &mut Rng, bytes: &[u8], ops: &mut Vec<LongOp>) {
    let mut feed = |bytes: &[u8]| {
        if !bytes.is_empty() {
            ops.push(LongOp::Op(Op::Feed(bytes.to_vec())));
        }
    };
    if bytes.len() <= 40 && rng.chance(1, 4) {
        bytes.chunks(1).for_each(feed);
        return;
    }
    let mut cuts: Vec<usize> = (0..rng.below(8)).map(|_| rng.index(bytes.len())).collect();
    cuts.push(bytes.len());
    cuts.sort_unstable();
    let mut start = 0;
    for end in cuts {
        feed(bytes.get(start..end).unwrap_or_default());
        start = end;
    }
}

/// Da una vuelta con el guion de `seed`: lo pasa por los tres núcleos, y sus
/// primeros `feed`, por el contrato.
pub(super) fn round(seed: u64, new_backend: &mut NewBackend) -> Result<FuzzSummary, String> {
    let script = long_script(seed);
    let options = script.options;
    let mut new_backend = |size: GridSize| -> tg_vt::Result<Box<dyn TerminalBackend>> {
        new_backend(size, options, CORPUS_INPUT)
    };
    let mut summary = FuzzSummary {
        seeds: 1,
        ops: u64::try_from(script.ops.len()).unwrap_or(u64::MAX),
        ..FuzzSummary::default()
    };
    let size = grid(script.size)?;
    let at = Cell::new(None);
    guarded(|| {
        let mut lanes = Lanes::new(size, &mut new_backend)?;
        for (index, op) in script.ops.iter().enumerate() {
            at.set(Some((index, op)));
            apply(&mut lanes, op, &mut summary)?;
        }
        at.set(None);
        lanes.finish(&mut summary)
    })
    .map_err(|error| {
        let place = at.get().map_or_else(String::new, |(index, op)| {
            format!(
                "operación {index} de {} ({}), ",
                script.ops.len(),
                describe_long(op)
            )
        });
        let (cols, rows) = script.size;
        format!("{place}en un terminal que empezó a {cols}x{rows}, {options:?}: {error}")
    })?;
    let chunks: Vec<&[u8]> = script
        .ops
        .iter()
        .filter_map(|op| match op {
            LongOp::Op(Op::Feed(bytes)) => Some(bytes.as_slice()),
            _ => None,
        })
        .take(CONTRACT_CHUNKS)
        .collect();
    guarded(|| {
        snapshot_reflects_script(&mut new_backend, size, &chunks)
            .map_err(|violation| violation.to_string())
    })
    .map_err(|error| {
        format!(
            "con los primeros {} feed del guion, sin nada más, {options:?}: {error}",
            chunks.len()
        )
    })?;
    Ok(summary)
}

/// Lo que diga `run`, o que el núcleo entró en pánico.
fn guarded(run: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    catch_unwind(AssertUnwindSafe(run)).unwrap_or_else(|payload| {
        Err(format!(
            "el backend entró en pánico: {}",
            panic_message(payload.as_ref())
        ))
    })
}

fn apply(lanes: &mut Lanes, op: &LongOp, summary: &mut FuzzSummary) -> Result<(), String> {
    match op {
        LongOp::Op(op) => lanes.apply(op, summary),
        LongOp::Scroll(to) => lanes.scroll(*to),
        LongOp::ScrollTo(raw) => {
            let line = kept_line(lanes, *raw);
            lanes.scroll(Scroll::To(line))
        }
        LongOp::Read { from, to } => {
            let line = kept_line(lanes, from.0);
            lanes.read(TextSpan::new(
                CellPos::new(line, from.1),
                CellPos::new(line.saturating_add(to.0), to.1),
            ))
        }
    }
}

/// La línea que le toca a `raw` entre las que se conservan y dos más, que no están.
fn kept_line(lanes: &Lanes, raw: u64) -> u64 {
    let bounds = lanes.stepped.backend.line_bounds();
    let count = bounds.last.saturating_sub(bounds.first).saturating_add(3);
    bounds.first.saturating_add(raw % count)
}

fn describe_long(op: &LongOp) -> String {
    match op {
        LongOp::Op(op) => describe(Some(op)),
        LongOp::Scroll(to) => format!("scroll {to:?}"),
        LongOp::ScrollTo(_) => "scroll a una de las líneas que hay".to_owned(),
        LongOp::Read { .. } => "leer texto".to_owned(),
    }
}
