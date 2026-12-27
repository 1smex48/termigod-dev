//! La implementación de Linux y macOS.
//!
//! Lo que cuida cada módulo:
//!
//! - `system`: los traits.
//! - `check`: lo que se puede lanzar y lo que no.
//! - `launch`: abrir el pseudoterminal y convertir un proceso en el programa.
//! - `terminal`: lo que comparten los hilos: el maestro, el aviso de cierre,
//!   matar, colgar y esperar al programa.
//! - `reader`: el lector y el sitio en el que escribe la cola.
//! - `processes` y `tree`: los procesos que hay y cuáles son de este terminal.
//! - `program`: un programa sin terminal, que se mata igual.
//!
//! `check` y `tree` no tocan el sistema, y sus tests se ejecutan también en
//! Windows. El escritor es el mismo que allí: la cola de `src/queue.rs`.

mod check;
mod tree;

#[cfg(unix)]
mod launch;
#[cfg(unix)]
mod processes;
#[cfg(unix)]
pub(crate) mod program;
#[cfg(unix)]
mod reader;
#[cfg(unix)]
mod system;
#[cfg(unix)]
mod terminal;

#[cfg(unix)]
pub use system::UnixPtySystem;

/// Lo que se pedía cuando falla algo de
/// [`PtySystem::spawn`](crate::PtySystem::spawn).
const SPAWN: &str = "lanzar el programa";
