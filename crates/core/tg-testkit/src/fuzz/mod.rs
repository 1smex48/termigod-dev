//! Entrada aleatoria con semilla.
//!
//! Cada semilla da un guion ([`script`]): bytes cualesquiera, secuencias
//! válidas e incompletas, caracteres UTF-8 partidos entre dos `feed`,
//! cambios de tamaño, avances del reloj, entradas y puntos de comparación.
//! El guion se da a la vez a tres backends nuevos:
//!
//! - **paso a paso**: tras cada operación se le pide un fotograma
//!   `SinceLast`, que se suma a los anteriores;
//! - **por lotes**: solo se le piden fotogramas `Full` en los puntos de
//!   comparación;
//! - **juntando**: los `feed` seguidos se le dan en uno solo, y también da
//!   fotogramas `Full` en los puntos de comparación.
//!
//! Se comprueba que ninguno entra en pánico ni da un error; que todos los
//! fotogramas cumplen las invariantes de `Frame::validate` y miden lo último
//! que se pidió con `resize`; que en cada punto de comparación los tres
//! coinciden en si retienen (modo 2026) y, si ninguno retiene, pintan lo
//! mismo y dan las mismas líneas y el mismo texto guardado; que al final,
//! tras darles la hora del último plazo que tengan, ninguno retiene y los
//! tres pintan lo mismo; y que han dado las mismas respuestas, los mismos
//! eventos y los mismos bytes de entrada. Después se pasan los primeros
//! `feed` del guion por `contract::snapshot_reflects_script`, que compara
//! cinco formas de pedir fotogramas con un backend al que se le da todo de
//! una vez.
//!
//! Hay dos pasadas. La corta, [`FuzzConfig::short`], va en `cargo xtask check`. Un
//! fallo dice la semilla y cómo repetirla sola con la variable [`SEED_VAR`], que solo
//! lee el test que construya su configuración con [`FuzzConfig::with_seed_from_env`],
//! como los de cada backend y el de los tests de este crate.
//!
//! La larga ([`LongRun`]) es la del binario `vt-fuzz`: dura lo que se le pida, cada vez
//! con otras semillas, y sus guiones ([`long_script`]) tocan más cosas. Se lanza con
//! `cargo xtask vt-fuzz`, y no va en `check`.

mod long;
mod long_run;
mod script;

use std::cell::Cell;
use std::ffi::OsStr;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};

use tg_vt::contract::snapshot_reflects_script;
use tg_vt::{
    Frame, GridSize, LineRange, Scroll, SnapshotKind, TermEvent, TerminalBackend, TextSpan,
};

pub use long::{LongOp, LongScript, long_script};
pub use long_run::{LongRun, Until, watch_long, work_long};
pub use script::{Op, Rng, Script, script};

use crate::corpus::CELL_PX;
use crate::record::{FrameRecord, frame_difference};
use crate::runner::{panic_message, take_frame};
use crate::show::show_short;

/// La variable de entorno que pide una sola semilla.
pub const SEED_VAR: &str = "TG_TESTKIT_SEED";

/// Qué semillas se prueban y con cuántas operaciones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FuzzConfig {
    /// La primera semilla.
    pub first_seed: u64,
    /// Cuántas semillas, seguidas desde la primera.
    pub seeds: u64,
    /// Operaciones de cada guion.
    pub ops: usize,
    /// Cuántos `feed` de cada guion se pasan por
    /// `contract::snapshot_reflects_script`. Su coste crece con el cuadrado.
    pub contract_chunks: usize,
}

impl FuzzConfig {
    /// La pasada corta, para `cargo xtask check`: 24 semillas, de la 0 a la
    /// 23, con 160 operaciones cada una. Con el backend de juguete de los
    /// tests de este crate tarda menos de un segundo en modo de desarrollo.
    pub fn short() -> Self {
        Self {
            first_seed: 0,
            seeds: 24,
            ops: 160,
            contract_chunks: 12,
        }
    }

    /// Esta configuración, o solo la semilla que pida [`SEED_VAR`], con las
    /// mismas operaciones.
    pub fn with_seed_from_env(self) -> Result<Self, String> {
        self.with_seed(std::env::var_os(SEED_VAR).as_deref())
    }

    /// Esta configuración, o solo la semilla que diga `value`, el valor de
    /// [`SEED_VAR`]. Sin valor o vacío, no cambia nada.
    pub fn with_seed(self, value: Option<&OsStr>) -> Result<Self, String> {
        let Some(value) = value.filter(|value| !value.is_empty()) else {
            return Ok(self);
        };
        let seed = value
            .to_str()
            .and_then(|text| text.trim().parse::<u64>().ok())
            .ok_or_else(|| {
                format!(
                    "{SEED_VAR} vale «{}»: tiene que ser un número entero de 0 a {}",
                    value.to_string_lossy(),
                    u64::MAX
                )
            })?;
        Ok(Self {
            first_seed: seed,
            seeds: 1,
            ..self
        })
    }
}

/// Las cuentas de una pasada.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FuzzSummary {
    /// Semillas probadas.
    pub seeds: u64,
    /// Operaciones dadas, sumando las de todas las semillas.
    pub ops: u64,
    /// Puntos de comparación en los que los tres backends no retenían y se
    /// compararon.
    pub compared: u64,
    /// Puntos de comparación que se saltaron porque alguno retenía.
    pub skipped_held: u64,
}

/// Un fallo de la entrada aleatoria.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FuzzFailure {
    /// La semilla.
    pub seed: u64,
    /// Las operaciones del guion.
    pub ops: usize,
    /// La operación en la que falló, si fue en una, con su descripción.
    pub op: Option<(usize, String)>,
    /// Lo que pasó.
    pub detail: String,
}

impl fmt::Display for FuzzFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "entrada aleatoria, semilla {}", self.seed)?;
        if let Some((index, op)) = &self.op {
            write!(f, ", operación {index} ({op})")?;
        }
        write!(
            f,
            ": {}\nPara repetir solo esta semilla, con sus {} operaciones, pon {SEED_VAR}={} (en PowerShell, $env:{SEED_VAR} = '{}') y vuelve a ejecutar el test; la variable solo la lee un test que construya su configuración con FuzzConfig::with_seed_from_env, como la pasada corta de tg-testkit.",
            self.detail, self.ops, self.seed, self.seed
        )
    }
}

impl std::error::Error for FuzzFailure {}

/// Pasa los guiones de `config` por backends que crea `new_backend`. Para
/// en el primer fallo.
///
/// No lee [`SEED_VAR`]: para que un fallo se pueda repetir con una sola
/// semilla, el test construye `config` con
/// [`FuzzConfig::with_seed_from_env`].
pub fn fuzz<F>(config: &FuzzConfig, new_backend: &mut F) -> Result<FuzzSummary, FuzzFailure>
where
    F: FnMut(GridSize) -> tg_vt::Result<Box<dyn TerminalBackend>> + ?Sized,
{
    let mut summary = FuzzSummary::default();
    for offset in 0..config.seeds {
        let Some(seed) = config.first_seed.checked_add(offset) else {
            break;
        };
        let script = script(seed, config.ops);
        let progress = Cell::new(None);
        let fail = |detail: String, op: Option<usize>| FuzzFailure {
            seed,
            ops: config.ops,
            op: op.map(|index| (index, describe(script.ops.get(index)))),
            detail,
        };
        let run = catch_unwind(AssertUnwindSafe(|| {
            run_script(&script, new_backend, &progress, &mut summary)
        }));
        match run {
            Ok(Ok(())) => {}
            Ok(Err(detail)) => return Err(fail(detail, progress.get())),
            Err(payload) => {
                return Err(fail(
                    format!(
                        "el backend entró en pánico: {}",
                        panic_message(payload.as_ref())
                    ),
                    progress.get(),
                ));
            }
        }
        progress.set(None);
        let chunks: Vec<&[u8]> = script
            .ops
            .iter()
            .filter_map(|op| match op {
                Op::Feed(bytes) => Some(bytes.as_slice()),
                _ => None,
            })
            .take(config.contract_chunks)
            .collect();
        let size = grid(script.size).map_err(|detail| fail(detail, None))?;
        let contract = catch_unwind(AssertUnwindSafe(|| {
            snapshot_reflects_script(&mut *new_backend, size, &chunks)
        }));
        match contract {
            Ok(Ok(())) => {}
            Ok(Err(violation)) => {
                return Err(fail(
                    format!(
                        "con los primeros {} feed del guion, sin cambios de tamaño ni reloj: {violation}",
                        chunks.len()
                    ),
                    None,
                ));
            }
            Err(payload) => {
                return Err(fail(
                    format!(
                        "el backend entró en pánico en snapshot_reflects_script: {}",
                        panic_message(payload.as_ref())
                    ),
                    None,
                ));
            }
        }
        summary.seeds += 1;
        summary.ops += u64::try_from(script.ops.len()).unwrap_or(u64::MAX);
    }
    Ok(summary)
}

fn grid((cols, rows): (u16, u16)) -> Result<GridSize, String> {
    GridSize::new(cols, rows).map_err(|error| error.to_string())
}

/// Una operación en un mensaje.
fn describe(op: Option<&Op>) -> String {
    match op {
        None => "ninguna".to_owned(),
        Some(Op::Feed(bytes)) => format!("feed {}", show_short(bytes, 60)),
        Some(Op::Resize { cols, rows }) => format!("resize a {cols}x{rows}"),
        Some(Op::Tick(ms)) => format!("tick +{ms}ms"),
        Some(Op::Input(event)) => format!("entrada {event:?}"),
        Some(Op::Checkpoint) => "punto de comparación".to_owned(),
    }
}

/// Uno de los tres backends, con lo que ha dado.
struct Lane {
    name: &'static str,
    backend: Box<dyn TerminalBackend>,
    replies: Vec<u8>,
    events: Vec<TermEvent>,
    inputs: Vec<u8>,
    /// Solo el de «juntando»: los bytes que esperan al siguiente `feed`.
    pending: Vec<u8>,
}

impl Lane {
    fn new<F>(name: &'static str, size: GridSize, new_backend: &mut F) -> Result<Self, String>
    where
        F: FnMut(GridSize) -> tg_vt::Result<Box<dyn TerminalBackend>> + ?Sized,
    {
        let mut backend =
            new_backend(size).map_err(|error| format!("no se pudo crear el backend: {error}"))?;
        backend
            .resize(size, CELL_PX)
            .map_err(|error| format!("{name}: resize inicial: {error}"))?;
        Ok(Self {
            name,
            backend,
            replies: Vec::new(),
            events: Vec::new(),
            inputs: Vec::new(),
            pending: Vec::new(),
        })
    }

    fn feed(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.backend
            .feed(bytes, &mut self.replies)
            .map_err(|error| format!("{}: feed: {error}", self.name))
    }

    /// Da al de «juntando» lo que esperaba.
    fn flush(&mut self) -> Result<(), String> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let pending = std::mem::take(&mut self.pending);
        self.feed(&pending)
    }

    fn drain(&mut self) {
        self.events.extend(self.backend.drain_events());
    }

    fn full(&mut self) -> Result<Frame, String> {
        let frame = self
            .backend
            .snapshot(SnapshotKind::Full)
            .map_err(|error| format!("{}: snapshot(Full): {error}", self.name))?;
        frame.validate().map_err(|error| {
            format!(
                "{}: el fotograma no cumple sus invariantes: {error}",
                self.name
            )
        })?;
        if !frame.full {
            return Err(format!(
                "{}: snapshot(Full) dio un fotograma parcial",
                self.name
            ));
        }
        Ok(frame)
    }
}

/// Ejecuta un guion en los tres backends. `progress` dice por qué operación
/// va, para el mensaje de un pánico.
fn run_script<F>(
    script: &Script,
    new_backend: &mut F,
    progress: &Cell<Option<usize>>,
    summary: &mut FuzzSummary,
) -> Result<(), String>
where
    F: FnMut(GridSize) -> tg_vt::Result<Box<dyn TerminalBackend>> + ?Sized,
{
    let mut lanes = Lanes::new(grid(script.size)?, new_backend)?;
    for (index, op) in script.ops.iter().enumerate() {
        progress.set(Some(index));
        lanes.apply(op, summary)?;
    }
    progress.set(None);
    lanes.finish(summary)
}

/// Los tres backends a los que se da lo mismo.
struct Lanes {
    stepped: Lane,
    batched: Lane,
    joined: Lane,
    /// Lo que suman los fotogramas parciales de «paso a paso».
    screen: Option<Frame>,
    /// El último tamaño que se pidió.
    requested: GridSize,
    origin: Instant,
    elapsed: Duration,
    /// Se ha movido alguna vez lo que se ve.
    moved: bool,
}

impl Lanes {
    fn new<F>(size: GridSize, new_backend: &mut F) -> Result<Self, String>
    where
        F: FnMut(GridSize) -> tg_vt::Result<Box<dyn TerminalBackend>> + ?Sized,
    {
        Ok(Self {
            stepped: Lane::new("paso a paso", size, new_backend)?,
            batched: Lane::new("por lotes", size, new_backend)?,
            joined: Lane::new("juntando", size, new_backend)?,
            screen: None,
            requested: size,
            origin: Instant::now(),
            elapsed: Duration::ZERO,
            moved: false,
        })
    }

    fn all(&mut self) -> [&mut Lane; 3] {
        [&mut self.stepped, &mut self.batched, &mut self.joined]
    }

    /// Da una operación a los tres.
    fn apply(&mut self, op: &Op, summary: &mut FuzzSummary) -> Result<(), String> {
        if !matches!(op, Op::Feed(_)) {
            self.joined.flush()?;
        }
        match op {
            Op::Feed(bytes) => {
                self.stepped.feed(bytes)?;
                self.batched.feed(bytes)?;
                self.joined.pending.extend_from_slice(bytes);
            }
            Op::Resize { cols, rows } => {
                let size = grid((*cols, *rows))?;
                self.look()?;
                for lane in self.all() {
                    lane.backend
                        .resize(size, CELL_PX)
                        .map_err(|error| format!("{}: resize: {error}", lane.name))?;
                }
                self.requested = size;
                self.look()?;
            }
            Op::Tick(ms) => {
                self.elapsed = self.elapsed.saturating_add(Duration::from_millis(*ms));
                let now = self
                    .origin
                    .checked_add(self.elapsed)
                    .ok_or_else(|| "la hora no cabe en un Instant".to_owned())?;
                for lane in self.all() {
                    lane.backend.tick(now);
                }
            }
            Op::Input(event) => {
                for lane in self.all() {
                    lane.backend
                        .encode_input(event, &mut lane.inputs)
                        .map_err(|error| format!("{}: encode_input: {error}", lane.name))?;
                }
            }
            Op::Checkpoint => {}
        }
        let frame = self.step()?;
        if matches!(op, Op::Checkpoint) {
            self.compare(&frame, summary, false)?;
        }
        Ok(())
    }

    /// Si se ha movido alguna vez lo que se ve, los tres miran la pantalla en este
    /// mismo punto. Una retención abierta vence antes, porque mientras dura no se
    /// lee nada.
    ///
    /// Mirar el historial cambia algo, y se sabe: la biblioteca de libghostty deja
    /// una referencia suya en la segunda línea más antigua del último fotograma que
    /// se leyó con la vista subida, y al rehacer las columnas quita una fila en
    /// blanco que sigue a una partida, salvo si la señala una referencia (nota
    /// 0004, «Lo que encontró la revisión de encoger (2026-12-25)», punto 1). Sin
    /// esto, los tres no la tendrían en el mismo sitio. Los guiones que no se mueven
    /// no lo necesitan.
    fn look(&mut self) -> Result<(), String> {
        if !self.moved {
            return Ok(());
        }
        self.expire();
        self.step()?;
        self.batched.full()?;
        self.joined.full()?;
        Ok(())
    }

    /// Da a los tres la hora del último plazo que tenga alguno, y así vence
    /// cualquier retención.
    fn expire(&mut self) {
        let lanes = self.all();
        let deadline = lanes.iter().filter_map(|lane| lane.backend.next_deadline());
        if let Some(deadline) = deadline.max() {
            for lane in lanes {
                lane.backend.tick(deadline);
            }
            self.elapsed = self.elapsed.max(deadline.duration_since(self.origin));
        }
    }

    /// Mueve por el historial lo que se ve en los tres.
    fn scroll(&mut self, to: Scroll) -> Result<(), String> {
        self.joined.flush()?;
        self.moved = true;
        self.look()?;
        for lane in self.all() {
            lane.backend
                .scroll(to)
                .map_err(|error| format!("{}: scroll: {error}", lane.name))?;
        }
        self.look()
    }

    /// Lee en los tres el texto entre dos celdas y el de esas líneas enteras, y
    /// los compara.
    fn read(&mut self, span: TextSpan) -> Result<(), String> {
        self.joined.flush()?;
        let lines = span.ordered();
        let lines = LineRange::new(lines.from.line, lines.to.line.saturating_add(1));
        let mut read = Vec::new();
        for lane in self.all() {
            let text = lane.backend.text(span);
            let text = text.map_err(|error| format!("{}: text: {error}", lane.name))?;
            read.push((lane.name, text, lane.backend.scrollback_text(lines)));
        }
        let [stepped, others @ ..] = read.as_slice() else {
            return Ok(());
        };
        for (name, text, whole) in others {
            for (what, theirs, ours) in [
                ("el texto entre dos celdas", text, &stepped.1),
                ("el texto de esas líneas", whole, &stepped.2),
            ] {
                if theirs != ours {
                    return Err(format!(
                        "{what} de «{name}» no es el de «paso a paso»: {} frente a {}",
                        show_short(theirs.as_bytes(), 60),
                        show_short(ours.as_bytes(), 60)
                    ));
                }
            }
        }
        Ok(())
    }

    /// Pide a «paso a paso» el fotograma que le toca tras cada operación.
    fn step(&mut self) -> Result<Frame, String> {
        let backend = self.stepped.backend.as_mut();
        let frame = take_frame(backend, &mut self.screen, self.requested)
            .map_err(|error| format!("paso a paso: {error}"))?;
        self.stepped.drain();
        Ok(frame)
    }

    fn compare(
        &mut self,
        frame: &Frame,
        summary: &mut FuzzSummary,
        at_end: bool,
    ) -> Result<(), String> {
        compare(
            frame,
            &mut self.batched,
            &mut self.joined,
            &self.stepped,
            summary,
            at_end,
        )
    }

    /// Lo que se compara cuando ya no hay más operaciones.
    fn finish(mut self, summary: &mut FuzzSummary) -> Result<(), String> {
        self.joined.flush()?;
        // Así los tres se comparan siempre.
        self.expire();
        let at_end = |error| format!("al final: {error}");
        let frame = self.step().map_err(at_end)?;
        self.compare(&frame, summary, true).map_err(at_end)?;
        let Self {
            stepped,
            mut batched,
            mut joined,
            ..
        } = self;
        batched.drain();
        joined.drain();
        for other in [&batched, &joined] {
            same_bytes(
                ("las respuestas al PTY", "las"),
                &stepped.replies,
                &other.replies,
                other.name,
            )?;
            same_bytes(
                ("los bytes de entrada", "los"),
                &stepped.inputs,
                &other.inputs,
                other.name,
            )?;
            if stepped.events != other.events {
                let index = stepped
                    .events
                    .iter()
                    .zip(&other.events)
                    .position(|(a, b)| a != b)
                    .unwrap_or(stepped.events.len().min(other.events.len()));
                return Err(format!(
                    "los eventos de «{}» se apartan de los de «paso a paso» en el {index}: {:?} frente a {:?}",
                    other.name,
                    other.events.get(index),
                    stepped.events.get(index)
                ));
            }
        }
        Ok(())
    }
}

/// Compara los tres backends en un punto de comparación. Tienen que
/// coincidir en si retienen; si retienen, no se compara lo que pintan, que
/// es lo del último fotograma que entregó cada uno, salvo `at_end`, cuando
/// ya no puede retener ninguno.
fn compare(
    stepped_frame: &Frame,
    batched: &mut Lane,
    joined: &mut Lane,
    stepped: &Lane,
    summary: &mut FuzzSummary,
    at_end: bool,
) -> Result<(), String> {
    let batched_frame = batched.full()?;
    let joined_frame = joined.full()?;
    batched.drain();
    joined.drain();
    let held = [
        (stepped.name, stepped_frame.sync_held),
        (batched.name, batched_frame.sync_held),
        (joined.name, joined_frame.sync_held),
    ];
    if held
        .iter()
        .any(|(_, lane_held)| *lane_held != stepped_frame.sync_held)
    {
        let lanes: Vec<String> = held
            .iter()
            .map(|(name, lane_held)| format!("«{name}» {}", if *lane_held { "sí" } else { "no" }))
            .collect();
        return Err(format!(
            "no coinciden en si retienen (sync_held): {}",
            lanes.join(", ")
        ));
    }
    if stepped_frame.sync_held {
        if at_end {
            return Err(
                "cada uno sigue reteniendo después de recibir la hora del último plazo que daba next_deadline"
                    .to_owned(),
            );
        }
        summary.skipped_held += 1;
        return Ok(());
    }
    summary.compared += 1;
    let reference = FrameRecord::new(stepped_frame);
    for (lane, frame) in [(&*batched, &batched_frame), (&*joined, &joined_frame)] {
        if let Some(detail) = frame_difference(&reference, &FrameRecord::new(frame)) {
            return Err(format!(
                "«{}» no pinta lo mismo que «paso a paso» (los parciales sumados); primera diferencia, con «paso a paso» como esperado: {detail}",
                lane.name
            ));
        }
        let bounds = (stepped.backend.line_bounds(), lane.backend.line_bounds());
        if bounds.0 != bounds.1 {
            return Err(format!(
                "line_bounds de «{}» es {:?} y el de «paso a paso», {:?}",
                lane.name, bounds.1, bounds.0
            ));
        }
        let range = bounds.0.range();
        let texts = (
            stepped.backend.scrollback_text(range),
            lane.backend.scrollback_text(range),
        );
        if texts.0 != texts.1 {
            return Err(format!(
                "el texto guardado de «{}» no es el de «paso a paso»",
                lane.name
            ));
        }
    }
    Ok(())
}

/// Compara los bytes de un carril con los de «paso a paso». `what` es lo
/// que son, con su artículo, y el artículo solo.
fn same_bytes(
    (what, article): (&str, &str),
    reference: &[u8],
    other: &[u8],
    name: &str,
) -> Result<(), String> {
    if reference == other {
        return Ok(());
    }
    let index = reference
        .iter()
        .zip(other)
        .position(|(a, b)| a != b)
        .unwrap_or(reference.len().min(other.len()));
    let from = index.saturating_sub(8);
    Err(format!(
        "{what} de «{name}» se apartan de {article} de «paso a paso» en el byte {index}: {} frente a {}",
        show_short(other.get(from..).unwrap_or_default(), 40),
        show_short(reference.get(from..).unwrap_or_default(), 40)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_semilla_de_la_variable_sustituye_a_las_de_la_configuracion() {
        let short = FuzzConfig::short();
        assert_eq!(short.clone().with_seed(None).unwrap(), short);
        assert_eq!(
            short.clone().with_seed(Some(OsStr::new(""))).unwrap(),
            short
        );
        let one = short.clone().with_seed(Some(OsStr::new("1234"))).unwrap();
        assert_eq!((one.first_seed, one.seeds, one.ops), (1234, 1, short.ops));
        for value in ["-1", "uno", "18446744073709551616"] {
            let error = short
                .clone()
                .with_seed(Some(OsStr::new(value)))
                .unwrap_err();
            assert!(error.contains(SEED_VAR) && error.contains(value), "{error}");
        }
    }

    #[test]
    fn el_mensaje_de_un_fallo_dice_como_repetirlo() {
        let failure = FuzzFailure {
            seed: 42,
            ops: 160,
            op: Some((7, "tick +3ms".to_owned())),
            detail: "algo".to_owned(),
        };
        let text = failure.to_string();
        assert!(
            text.contains("semilla 42, operación 7 (tick +3ms): algo"),
            "{text}"
        );
        assert!(text.contains("TG_TESTKIT_SEED=42"), "{text}");
        assert!(text.contains("$env:TG_TESTKIT_SEED = '42'"), "{text}");
    }
}
