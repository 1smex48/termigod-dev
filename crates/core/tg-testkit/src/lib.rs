//! Pruebas comunes de los núcleos de terminal.
//!
//! Lo usan los tests de cada backend de `tg-vt` (`tg-vt-ghostty` en P9 y el
//! de reserva en P11), desde su carpeta `tests/`, con `tg-testkit` en sus
//! `[dev-dependencies]`. Todo entra por una función que crea un backend de
//! un tamaño, `FnMut(GridSize) -> tg_vt::Result<Box<dyn TerminalBackend>>`,
//! la misma forma que usan las funciones del contrato de `tg-vt`.
//!
//! Qué hay:
//!
//! - **El corpus** ([`cases`]): 69 casos portados del corpus sintético del
//!   prototipo S3, con sus 141 comprobaciones, y los que añadió el paquete
//!   P8. Cada caso es una lista de pasos ([`Step`]: bytes al núcleo, cambios
//!   de tamaño, entradas, avances del reloj y fotogramas) y unas
//!   comprobaciones propias, que no dependen de ningún núcleo.
//! - **El arnés** ([`run_case`], [`check_outcome`] y [`verify_corpus`]):
//!   ejecuta un caso en un backend nuevo, con un reloj falso, y junta lo que
//!   se observa ([`Outcome`]).
//! - **Los archivos esperados** ([`Expectations`]): todo lo observado en un
//!   núcleo, guardado en `corpus/esperado/` para que sea el oráculo de los
//!   demás. Se escriben solo si se pide con [`UPDATE_VAR`].
//! - **La entrada aleatoria** ([`fuzz`]): guiones generados con una semilla,
//!   deterministas en todos los sistemas. La pasada corta ([`FuzzConfig`]) va en los
//!   tests; la larga ([`LongRun`]), en el binario `vt-fuzz`, tras su feature.
//! - **Las tablas de entrada** ([`input_tables`] y [`verify_input_tables`]): qué
//!   bytes salen de cada tecla y de cada evento de ratón según los modos y la
//!   regla de entrada.
//! - **Las capturas** de sesiones reales ([`verify_captures`]), que no están en
//!   git y de las que nunca se enseña nada.
//! - **Las sesiones grabadas** ([`Sessions`]) con `tg-term`, que tampoco están en
//!   git ni enseñan nada.
//! - **La batería** ([`run_suite`]): todo lo anterior menos la entrada
//!   aleatoria, con un informe. La ejecuta el binario `vt-suite`, que solo se
//!   compila con la feature `vt-suite`: trae `tg-vt-ghostty` y `tg-term`, y esta
//!   biblioteca no los usa nunca.
//! - **El programa de mentira** ([`fake_agent`]): el binario `fake-agent`, que
//!   ejecuta un guion dentro de un terminal y dice lo que ve, para los tests de
//!   `tg-pty`, `tg-term` y `tg-core`. Hace también de Claude Code, de Codex y de
//!   opencode ([`Cast`](fake_agent::Cast)), para los de las sesiones de agentes.
//! - **Los agentes de verdad**: el binario `agent-smoke` lanza uno dentro del
//!   terminal, y dice si llega a su pantalla principal y qué cuenta de su estado. Solo
//!   le manda algo si se le pide, y son dos mensajes fijos. Se compila con la feature
//!   `agent-smoke`, y nada de él está en esta biblioteca. Usa la cuenta de quien lo
//!   lanza: ningún test lo hace.
//!
//! Es código de pruebas: la app no lo compila.
//!
//! ```
//! // Un caso del corpus, con su nombre y sus comprobaciones.
//! let cases = tg_testkit::cases();
//! let sync = cases.iter().find(|case| case.name == "sync-sin-cerrar-vence").unwrap();
//! assert!(sync.validate().is_ok());
//! assert!(sync.checks_total() > 0);
//! ```

#![warn(missing_docs)]

mod captures;
mod case;
mod corpus;
mod expected;
pub mod fake_agent;
mod fuzz;
mod outcome;
mod record;
mod runner;
mod sessions;
mod show;
mod suite;

pub use captures::{CapturesFailure, CapturesSummary, default_captures_dir, verify_captures};
pub use case::{Case, Check, InputExpect, InputProbe, Source, Step};
pub use corpus::{CELL_PX, CORPUS_INPUT, CORPUS_OPTIONS, InputTable, SMALL, cases, input_tables};
pub use expected::{Expectations, Mismatch, UPDATE_VAR, UpdateMode, default_dir};
pub use fuzz::{
    FuzzConfig, FuzzFailure, FuzzSummary, LongOp, LongRun, LongScript, Op, Rng, SEED_VAR, Script,
    Until, fuzz, long_script, script, watch_long, work_long,
};
pub use outcome::{Outcome, StepOutcome, row_text};
pub use record::{Bytes, CaseRecord, CellRecord, FrameRecord, RowRecord, StepRecord, TextRecord};
pub use runner::{
    CheckFailure, CorpusFailure, CorpusSummary, FILE_CHECK, KnownFailure, RunError, check_outcome,
    run_case, verify_corpus, verify_input_tables,
};
pub use sessions::{Replay, ReplayEnd, Replayed, Sessions};
pub use show::show;
pub use suite::{Captures, LIBGHOSTTY_KNOWN_FAILURES, NewBackend, SuiteBackend, run_suite};
