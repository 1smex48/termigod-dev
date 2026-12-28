#![doc = include_str!("guion.md")]
//!
//! ## Desde un test
//!
//! Este módulo es la mitad que usan los tests: escribir el guion con tipos
//! ([`Script`] y [`Order`]), encontrar el binario ([`path`]) y leer lo que
//! dice ([`reports`], [`arrivals`], [`FloodCheck`]). Para que haga de un agente están
//! [`Cast`] y los guiones de [`battery`]. La otra mitad es el binario, en
//! `src/bin/fake-agent/`.
//!
//! ```no_run
//! use tg_testkit::fake_agent::{self, Order, Report, Script};
//!
//! let program = fake_agent::path().unwrap();
//! let script = Script::from([
//!     Order::AltEnter,
//!     Order::Query { timeout_ms: 1_000, bytes: "\x1b[6n".into() },
//!     Order::Exit(3),
//! ]);
//! // `guion.txt`, en una carpeta temporal que se borra al soltar `file`.
//! let file = script.save_temp().unwrap();
//!
//! // Un test de `tg-pty` lo lanza en un pseudoterminal, con `file.dir()`
//! // como carpeta actual y `file.name()` como único argumento. Aquí, por
//! // tuberías.
//! let output = std::process::Command::new(program)
//!     .current_dir(file.dir())
//!     .arg(file.name())
//!     .output()
//!     .unwrap();
//! assert_eq!(output.status.code(), Some(3));
//! assert!(matches!(fake_agent::reports(&output.stdout)[..], [Report::NoReply { .. }]));
//! ```

pub mod battery;
mod cast;
mod escape;
mod flood;
mod locate;
mod order;
mod report;
mod role;
mod scan;
mod script;
mod temp;

pub use cast::{CAST_VAR, Cast, RoleFolder, install};
pub use flood::{FLOOD_LINE_LEN, FloodCheck, FloodSummary, flood_lines, write_flood};
pub use locate::{BuildError, path};
pub use order::{CtrlC, LIFETIME_MS, LIFETIME_VAR, Order, REPORTS_VAR, SCRIPT_VAR, VERSION_VAR};
pub use report::{Arrival, Opened, Report, arrivals, reports};
pub use role::Role;
pub use scan::{Piece, Scanner};
pub use script::{Script, ScriptError, ScriptFile};

/// La ayuda de `fake-agent`: el formato de los guiones y de los avisos.
pub const HELP: &str = include_str!("guion.md");

/// Código de salida de `fake-agent` cuando lleva [`LIFETIME_MS`] vivo.
pub const EXIT_EXPIRED: u8 = 120;
/// Código de salida de `fake-agent` cuando el guion no se puede leer o está
/// mal escrito, cuando no vale [`LIFETIME_VAR`] o cuando no sale en el reparto de
/// [`CAST_VAR`].
pub const EXIT_SCRIPT: u8 = 121;
/// Código de salida de `fake-agent` cuando no pudo cumplir una orden.
pub const EXIT_FAILED: u8 = 122;
