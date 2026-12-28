//! El terminal en marcha: une un pseudoterminal (`tg-pty`) con su núcleo
//! (`tg-vt`) y deja mirar y manejar el resultado desde fuera.
//!
//! Cada terminal tiene un hilo, su actor, que es dueño de los dos. Lo que ve
//! quien lo usa es un [`TerminalHost`]:
//!
//! - [`InProcHost`] es el de este proceso. No elige el pseudoterminal ni el
//!   núcleo: se le dan al construirlo.
//! - [`OpenSpec`] es lo que hace falta para abrir un terminal.
//! - [`TerminalHost::attach`] da la pantalla, un [`Frame`](tg_vt::Frame), y unas
//!   [`Updates`], de las que sale un [`TermUpdate`] cada vez que hay algo nuevo.
//!   [`TerminalHost::listen`] da solo las segundas, sin la pantalla: es para un
//!   terminal que no se ve.
//! - [`TerminalHost::paste_framed`] pega un texto solo si el programa sabe que es un
//!   pegado, y [`TerminalHost::submit`] pulsa Intro solo si se sigue viendo y nadie ha
//!   tecleado. Es para lo que se le escribe a un agente sin que lo haga el usuario.
//! - [`recording`] es para depurar: una sesión se puede grabar y volver a pasar por
//!   otro núcleo.
//!
//! ```no_run
//! # use tg_term::{InProcHost, OpenSpec, Result, TerminalHost, Updates};
//! # use tg_vt::{InputConfig, TerminalBackend, TerminalOptions};
//! # async fn example(
//! #     ptys: impl tg_pty::PtySystem + Send + Sync + 'static,
//! #     new_backend: fn(tg_types::GridSize, TerminalOptions, InputConfig)
//! #         -> tg_vt::Result<Box<dyn TerminalBackend>>,
//! #     spec: OpenSpec,
//! #     paint: impl Fn(&tg_vt::Frame),
//! # ) -> Result<()> {
//! let host = InProcHost::new(ptys, new_backend);
//! let id = host.open(spec).await?;
//! let (mut screen, mut updates) = host.attach(id).await?;
//! paint(&screen);
//! while let Some(update) = updates.next().await {
//!     if let Some(frame) = update.frame {
//!         // Solo falla si se aplica sobre otra pantalla.
//!         let _ = screen.apply(frame);
//!         paint(&screen);
//!     }
//!     if update.exit.is_some() {
//!         host.close(id).await?;
//!     }
//! }
//! # Ok(())
//! # }
//! ```
//!
//! Todo es asíncrono y no necesita ningún runtime concreto: por dentro hay hilos
//! del sistema, y de tokio solo se usan los canales.

#![warn(missing_docs)]

mod actor;
mod error;
mod filter;
mod host;
mod inbox;
mod paste;
mod recorder;
pub mod recording;
mod spec;
mod status;
mod typing;
mod update;

// Los sistemas en los que `tg-vt-ghostty` no está vacío: los tests lo usan.
#[cfg(test)]
#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64"),
))]
mod tests;

pub use error::{Error, Result};
pub use filter::HiddenQueries;
pub use host::{InProcHost, InProcUpdates, TerminalHost, Updates};
pub use paste::{PasteId, Pasted, Since, Submitted, TypedSince};
pub use spec::{OpenSpec, Theme};
pub use update::{ProgramExit, TermUpdate};
