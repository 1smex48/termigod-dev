//! El arnés: ejecuta un caso en un backend y dice qué no se cumple.

use std::any::Any;
use std::collections::HashSet;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};

use tg_vt::{Frame, GridSize, InputConfig, SnapshotKind, TerminalBackend};

use crate::case::{Case, Step};
use crate::corpus::{CELL_PX, InputTable};
use crate::expected::{Expectations, Mismatch};
use crate::outcome::{Outcome, StepOutcome};
use crate::record::{FrameRecord, frame_difference};
use crate::show::show;

/// El nombre que lleva una [`KnownFailure`] para excusar el archivo esperado
/// de un caso, y no una de sus comprobaciones.
pub const FILE_CHECK: &str = "coincide con su archivo esperado";

/// Un caso que no se pudo ejecutar hasta el final: el backend dio un error,
/// un fotograma que no cumple sus invariantes, o uno parcial que no se puede
/// aplicar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunError {
    /// El caso.
    pub case: String,
    /// El paso, si fue en uno ([`Case::step_names`]).
    pub step: Option<String>,
    /// Lo que pasó.
    pub detail: String,
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.step {
            Some(step) => write!(f, "caso «{}», paso «{step}»: {}", self.case, self.detail),
            None => write!(f, "caso «{}»: {}", self.case, self.detail),
        }
    }
}

impl std::error::Error for RunError {}

/// Ejecuta `case` en un backend que crea `new_backend`.
///
/// Crea el backend con el tamaño del caso y le da ese mismo tamaño con
/// celdas de [`CELL_PX`], para que sepa cuánto mide una celda desde el
/// principio. Después da los pasos en orden; tras cada uno lee los eventos
/// (`drain_events`) y el plazo (`next_deadline`). Al acabar pide el
/// fotograma final con `SinceLast`, lo aplica sobre los anteriores,
/// comprueba que coincide con uno `Full`, y lee `line_bounds` y el texto de
/// todas las líneas conservadas. Cada fotograma tiene que medir lo último
/// que se pidió: el tamaño del caso o el de su último [`Step::Resize`].
///
/// El reloj es falso: una hora de origen, t0, leída una vez, más los
/// milisegundos que sumen los pasos [`Step::Tick`]. No se espera nada.
pub fn run_case<F>(case: &Case, new_backend: &mut F) -> Result<Outcome, RunError>
where
    F: FnMut(GridSize) -> tg_vt::Result<Box<dyn TerminalBackend>> + ?Sized,
{
    let names = case.step_names();
    let fail = |index: Option<usize>, detail: String| RunError {
        case: case.name.to_owned(),
        step: index.and_then(|index| names.get(index).cloned()),
        detail,
    };
    let size =
        GridSize::new(case.size.0, case.size.1).map_err(|error| fail(None, error.to_string()))?;
    let mut backend = new_backend(size)
        .map_err(|error| fail(None, format!("no se pudo crear el backend: {error}")))?;
    backend
        .resize(size, CELL_PX)
        .map_err(|error| fail(None, format!("resize inicial: {error}")))?;

    let origin = Instant::now();
    let mut elapsed = Duration::ZERO;
    let mut screen = None;
    let mut requested = size;
    let mut steps = Vec::with_capacity(case.steps.len());
    for (index, step) in case.steps.iter().enumerate() {
        let at = |detail: String| fail(Some(index), detail);
        let mut out = StepOutcome::default();
        match step {
            Step::Feed(bytes) => backend
                .feed(bytes, &mut out.replies)
                .map_err(|error| at(format!("feed: {error}")))?,
            Step::Resize { cols, rows } => {
                let size = GridSize::new(*cols, *rows).map_err(|error| at(error.to_string()))?;
                backend
                    .resize(size, CELL_PX)
                    .map_err(|error| at(format!("resize: {error}")))?;
                requested = size;
            }
            Step::Input(probe) => {
                let mut bytes = Vec::new();
                backend
                    .encode_input(&probe.event, &mut bytes)
                    .map_err(|error| at(format!("encode_input: {error}")))?;
                out.input = Some((probe.label.clone(), bytes));
            }
            Step::Tick(ms) => {
                elapsed = elapsed.saturating_add(Duration::from_millis(*ms));
                let now = origin
                    .checked_add(elapsed)
                    .ok_or_else(|| at("la hora no cabe en un Instant".to_owned()))?;
                backend.tick(now);
            }
            Step::Frame => {
                out.frame = Some(take_frame(backend.as_mut(), &mut screen, requested).map_err(at)?);
            }
        }
        out.events = backend.drain_events();
        out.deadline = backend
            .next_deadline()
            .map(|deadline| deadline.saturating_duration_since(origin));
        steps.push(out);
    }

    let at_end = |detail: String| fail(Some(case.steps.len()), detail);
    let frame = take_frame(backend.as_mut(), &mut screen, requested).map_err(at_end)?;
    let full = backend
        .snapshot(SnapshotKind::Full)
        .map_err(|error| at_end(format!("snapshot(Full): {error}")))?;
    full.validate().map_err(|error| {
        at_end(format!(
            "el fotograma completo no cumple sus invariantes: {error}"
        ))
    })?;
    if let Some(detail) = frame_difference(&FrameRecord::new(&full), &FrameRecord::new(&frame)) {
        return Err(at_end(format!(
            "los fotogramas parciales sumados no dan lo mismo que uno completo; primera diferencia, con el completo como esperado: {detail}"
        )));
    }
    let end = StepOutcome {
        events: backend.drain_events(),
        deadline: backend
            .next_deadline()
            .map(|deadline| deadline.saturating_duration_since(origin)),
        frame: Some(frame.clone()),
        ..StepOutcome::default()
    };
    let line_bounds = backend.line_bounds();
    let text = backend.scrollback_text(line_bounds.range());
    Ok(Outcome {
        steps,
        end,
        frame,
        line_bounds,
        text,
    })
}

/// Pide un fotograma `SinceLast`, lo valida, comprueba que mide `requested`
/// (lo último que se pidió con `resize`) y lo aplica sobre `screen`.
/// Devuelve la pantalla entera.
pub(crate) fn take_frame(
    backend: &mut dyn TerminalBackend,
    screen: &mut Option<Frame>,
    requested: GridSize,
) -> Result<Frame, String> {
    let update = backend
        .snapshot(SnapshotKind::SinceLast)
        .map_err(|error| format!("snapshot(SinceLast): {error}"))?;
    update
        .validate()
        .map_err(|error| format!("el fotograma no cumple sus invariantes: {error}"))?;
    if update.size != requested {
        return Err(format!(
            "el fotograma mide {}, y el último tamaño pedido es {requested}",
            update.size
        ));
    }
    let current = match screen.take() {
        None if !update.full => {
            return Err("el primer fotograma es parcial, y tiene que ser completo".to_owned());
        }
        None => update,
        Some(mut base) => {
            base.apply(update)
                .map_err(|error| format!("no se puede aplicar el fotograma parcial: {error}"))?;
            base
        }
    };
    current
        .validate()
        .map_err(|error| format!("la pantalla sumada no cumple las invariantes: {error}"))?;
    *screen = Some(current.clone());
    Ok(current)
}

/// Una comprobación de un caso que no se cumple.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckFailure {
    /// La comprobación, como se llama ([`Check::what`](crate::Check::what)
    /// o [`InputProbe::check_name`](crate::InputProbe::check_name)).
    pub check: String,
    /// El paso, si la comprobación es de una entrada ([`Case::step_names`]).
    /// Las demás miran lo que dejó el caso entero.
    pub step: Option<String>,
    /// Lo que se encontró.
    pub found: String,
}

/// Las comprobaciones de `case` que no se cumplen en `outcome`: las propias
/// y las de las entradas.
pub fn check_outcome(case: &Case, outcome: &Outcome) -> Vec<CheckFailure> {
    let mut failures: Vec<CheckFailure> = case
        .checks
        .iter()
        .filter_map(|check| {
            check.run(outcome).err().map(|found| CheckFailure {
                check: check.what().to_owned(),
                step: None,
                found,
            })
        })
        .collect();
    let names = case.step_names();
    for (index, probe) in case.inputs() {
        let (Some(name), Some(expected)) = (probe.check_name(), probe.expect.expected()) else {
            continue;
        };
        let found = outcome
            .steps
            .get(index)
            .and_then(|step| step.input.as_ref())
            .map(|(_, bytes)| bytes.as_slice());
        if found != Some(expected) {
            failures.push(CheckFailure {
                check: name,
                step: names.get(index).cloned(),
                found: found.map_or_else(|| "nada: no se codificó".to_owned(), show),
            });
        }
    }
    failures
}

/// Una comprobación que se sabe que un backend no cumple, con el motivo.
///
/// [`verify_corpus`] no la cuenta como fallo. Si se cumple, o no existe, o
/// no se hizo, el fallo es que sobra la excepción; si su caso no está en el
/// corpus ni entre los casos de la pasada, el fallo es que nombra un caso que
/// no existe.
///
/// Con `check` a [`FILE_CHECK`] excusa el archivo esperado del caso: un
/// backend que no es el que escribió los archivos (el de reserva de P11
/// frente a los de libghostty) puede no coincidir con el de un caso, con
/// motivo. Excusa cualquier diferencia de ese caso con su archivo, no una en
/// concreto: lo que el caso comprueba por su cuenta se sigue comprobando, y
/// lo demás de ese caso deja de mirarse, así que es mejor arreglar el código
/// que poner una. Un archivo excusado no se reescribe nunca, ni con
/// [`UPDATE_VAR`](crate::UPDATE_VAR): es el oráculo de otro núcleo. Un
/// archivo que falta o no se puede leer no se excusa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KnownFailure {
    /// El caso.
    pub case: &'static str,
    /// La comprobación, con su nombre exacto, o [`FILE_CHECK`].
    pub check: &'static str,
    /// Por qué no la cumple, y dónde está escrito.
    pub reason: &'static str,
}

/// Las cuentas de una pasada por el corpus.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CorpusSummary {
    /// Casos ejecutados.
    pub cases: usize,
    /// Comprobaciones de esos casos.
    pub checks: usize,
    /// Las que se cumplieron.
    pub passed: usize,
    /// Las que no se cumplieron y estaban en la lista de excepciones, y los
    /// archivos esperados que no coincidieron y estaban excusados.
    pub known_failures: usize,
}

/// Lo que falló en una pasada por el corpus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorpusFailure {
    /// Un mensaje por problema, con el caso que lo tiene.
    pub problems: Vec<String>,
    /// Las cuentas.
    pub summary: CorpusSummary,
}

impl fmt::Display for CorpusFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "{} problemas en {} casos ({} de {} comprobaciones cumplidas, {} excepciones):",
            self.problems.len(),
            self.summary.cases,
            self.summary.passed,
            self.summary.checks,
            self.summary.known_failures
        )?;
        for problem in &self.problems {
            writeln!(f, "- {problem}")?;
        }
        Ok(())
    }
}

impl std::error::Error for CorpusFailure {}

/// Ejecuta `cases` en backends que crea `new_backend`, uno nuevo por caso, y
/// junta todo lo que falla: casos mal formados, casos que no se pueden
/// ejecutar o que hacen entrar en pánico al backend, comprobaciones que no
/// se cumplen y, si se dan `expectations`, archivos esperados que faltan o
/// no coinciden. No para en el primer problema.
///
/// `known` son las comprobaciones que se sabe que este backend no cumple, y
/// los archivos esperados que se sabe que no coinciden ([`FILE_CHECK`]).
pub fn verify_corpus<F>(
    cases: &[Case],
    new_backend: &mut F,
    expectations: Option<&Expectations>,
    known: &[KnownFailure],
) -> Result<CorpusSummary, CorpusFailure>
where
    F: FnMut(GridSize) -> tg_vt::Result<Box<dyn TerminalBackend>> + ?Sized,
{
    let mut problems = Vec::new();
    let mut summary = CorpusSummary::default();
    let mut used = vec![false; known.len()];
    let mut ran = HashSet::new();
    for case in cases {
        summary.cases += 1;
        summary.checks += case.checks_total();
        if let Err(problem) = case.validate() {
            problems.push(problem);
            continue;
        }
        let outcome = match catch_unwind(AssertUnwindSafe(|| run_case(case, new_backend))) {
            Ok(Ok(outcome)) => outcome,
            Ok(Err(error)) => {
                problems.push(error.to_string());
                continue;
            }
            Err(payload) => {
                problems.push(format!(
                    "caso «{}»: el backend entró en pánico: {}",
                    case.name,
                    panic_message(payload.as_ref())
                ));
                continue;
            }
        };
        ran.insert(case.name);
        let failures = check_outcome(case, &outcome);
        summary.passed += case.checks_total().saturating_sub(failures.len());
        for failure in failures {
            let listed = known
                .iter()
                .position(|known| known.case == case.name && known.check == failure.check);
            match listed {
                Some(position) => {
                    if let Some(slot) = used.get_mut(position) {
                        *slot = true;
                    }
                    summary.known_failures += 1;
                }
                None => {
                    let step = failure
                        .step
                        .map(|step| format!(", paso «{step}»"))
                        .unwrap_or_default();
                    problems.push(format!(
                        "caso «{}»{step}: no se cumple «{}»; salió {}",
                        case.name, failure.check, failure.found
                    ));
                }
            }
        }
        let Some(expectations) = expectations else {
            continue;
        };
        let excused = known
            .iter()
            .position(|known| known.case == case.name && known.check == FILE_CHECK);
        let Some(position) = excused else {
            if let Err(mismatch) = expectations.check(case, &outcome) {
                problems.push(mismatch.to_string());
            }
            continue;
        };
        // El archivo es el oráculo de otro núcleo: se compara, y no se
        // reescribe nunca.
        let compared = expectations.compare(case, &outcome);
        if compared.is_err()
            && let Some(slot) = used.get_mut(position)
        {
            *slot = true;
        }
        match compared {
            Ok(()) => {}
            Err(Mismatch::Different { .. }) => summary.known_failures += 1,
            Err(mismatch) => problems.push(mismatch.to_string()),
        }
    }
    let mut corpus_names: Option<HashSet<&'static str>> = None;
    for (known, used) in known.iter().zip(&used) {
        if *used {
            continue;
        }
        if ran.contains(known.case) {
            let why = if known.check == FILE_CHECK && expectations.is_none() {
                "esta pasada no compara archivos esperados"
            } else {
                "la comprobación se cumple o no existe"
            };
            problems.push(format!(
                "caso «{}»: sobra la excepción «{}» ({}): {why}",
                known.case, known.check, known.reason
            ));
            continue;
        }
        let in_corpus = corpus_names
            .get_or_insert_with(|| {
                crate::corpus::cases()
                    .iter()
                    .map(|case| case.name)
                    .collect()
            })
            .contains(known.case);
        if !in_corpus && !cases.iter().any(|case| case.name == known.case) {
            problems.push(format!(
                "caso «{}»: la excepción «{}» ({}) es de un caso que no está en el corpus ni entre los de esta pasada",
                known.case, known.check, known.reason
            ));
        }
    }
    if problems.is_empty() {
        Ok(summary)
    } else {
        Err(CorpusFailure { problems, summary })
    }
}

/// Ejecuta las tablas de entrada `tables` en backends que crea
/// `new_backend`, uno nuevo por tabla y con la regla de entrada de cada una.
/// Junta lo que falla, como [`verify_corpus`]. En las cuentas, un caso es una
/// tabla.
pub fn verify_input_tables<F>(
    tables: &[InputTable],
    new_backend: &mut F,
) -> Result<CorpusSummary, CorpusFailure>
where
    F: FnMut(GridSize, InputConfig) -> tg_vt::Result<Box<dyn TerminalBackend>> + ?Sized,
{
    let mut summary = CorpusSummary::default();
    let mut problems = Vec::new();
    for table in tables {
        let mut new_backend = |size| new_backend(size, table.config);
        let case = std::slice::from_ref(&table.case);
        let one = match verify_corpus(case, &mut new_backend, None, &[]) {
            Ok(one) => one,
            Err(failure) => {
                problems.extend(failure.problems);
                failure.summary
            }
        };
        summary.cases += one.cases;
        summary.checks += one.checks;
        summary.passed += one.passed;
        summary.known_failures += one.known_failures;
    }
    if problems.is_empty() {
        Ok(summary)
    } else {
        Err(CorpusFailure { problems, summary })
    }
}

/// El mensaje de un pánico, si es un texto.
pub(crate) fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_owned()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "(sin mensaje)".to_owned()
    }
}
