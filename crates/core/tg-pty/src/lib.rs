#![allow(unsafe_code)]
//! Pseudoterminales: lanzar un programa como si estuviera en un terminal,
//! escribirle y leer lo que pinta.
//!
//! - [`PtySystem`] abre uno a partir de un [`SpawnSpec`].
//! - [`Pty`] es uno abierto: su lector y su escritor, su tamaño, si salió su
//!   programa, matarlo y cerrarlo.
//! - [`ExitWaiter`] espera a que salga el programa, desde otro hilo.
//! - `Program` es aparte: un programa sin terminal, como git, que se lanza con un
//!   `ProgramSpec` y se mata con todo lo que haya lanzado.
//! - `path_folders`, `is_program` y `stops` son para dar con la ruta de un programa del usuario,
//!   y para saber por dónde se llega a ella.
//!
//! La forma de los traits está aprobada en la nota 0003 («Decisiones
//! (2026-12-17)», punto 5), y cambiarla exige otra nota.
//!
//! # En qué sistemas
//!
//! En Windows, `ConptySystem`, sobre el par `conpty.dll` y `OpenConsole.exe` que
//! publica Microsoft y que va con la app, nunca sobre el ConPTY que trae
//! Windows. En Linux y macOS, `UnixPtySystem`, sobre los pseudoterminales del
//! sistema. Los traits son los mismos, y lo que en unos no se cumple como en
//! otros está dicho en cada método y en [`ClosePolicy`].

#![warn(missing_docs)]

mod error;
#[cfg(any(unix, windows))]
mod find;
#[cfg(any(unix, windows))]
mod program;
mod pty;
#[cfg(any(unix, windows))]
mod queue;
mod spec;
#[cfg(any(unix, test))]
mod unix;
#[cfg(windows)]
mod windows;

pub use error::{Error, Result};
#[cfg(any(unix, windows))]
pub use find::{is_program, path_folders, stops};
#[cfg(any(unix, windows))]
pub use program::{Program, ProgramSpec, Stream};
pub use pty::{ExitWaiter, Pty, PtySystem};
pub use spec::{ClosePolicy, CommandSpec, GlyphWidth, SpawnSpec};
pub use tg_types::GridSize;
#[cfg(unix)]
pub use unix::UnixPtySystem;
#[cfg(windows)]
pub use windows::ConptySystem;
