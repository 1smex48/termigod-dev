//! La fachada del núcleo: lo único con lo que hablan las vistas.
//!
//! [`CoreHandle`] arranca el núcleo, en su hilo y con su runtime, y a partir de
//! ahí todo va por dos sitios: se le mandan [`Command`]s con
//! [`send`](CoreHandle::send) y se reciben [`Event`]s con
//! [`subscribe`](CoreHandle::subscribe). Ninguno de los dos bloquea, y nada de lo
//! que se ve desde fuera es de tokio ni del motor de terminal: una interfaz lo
//! usa con el ejecutor que tenga.
//!
//! Junta lo demás: los ajustes de `tg-settings`, los terminales de `tg-term`
//! con el pseudoterminal de `tg-pty` y el núcleo de `tg-vt-ghostty`, las
//! disposiciones de `tg-types` en el disco, y los shells instalados. Las
//! decisiones, con sus motivos, están en `docs/decisions/0010-tg-core.md`.
//!
//! # Cómo se usa
//!
//! ```no_run
//! use tg_core::{Command, CoreConfig, CoreHandle, Event, OpenTerminal, Theme};
//! # async fn example(conpty_dir: std::path::PathBuf, theme: Theme) -> Result<(), Box<dyn std::error::Error>> {
//! let config = CoreConfig::for_user(conpty_dir, theme, std::env::vars_os().collect())?;
//! let core = CoreHandle::start(config)?;
//! let mut events = core.subscribe();
//! let terminal = core.new_terminal_id();
//! core.send(Command::Open(OpenTerminal {
//!     terminal,
//!     size: tg_types::GridSize::new(80, 24)?,
//!     cell_px: tg_vt::CellPixels::new(8, 16)?,
//!     cwd: None,
//!     shell: None,
//! }));
//! while let Some(event) = events.next().await {
//!     match event {
//!         Event::Opened { screen, .. } => println!("{:?}", screen.size),
//!         Event::Updated { update, .. } if update.exit.is_some() => core.send(Command::Quit),
//!         Event::Error(error) => eprintln!("{error}"),
//!         _ => {}
//!     }
//! }
//! # Ok(())
//! # }
//! ```
//!
//! Una interfaz que pinta los lee de otra forma, una vez por fotograma: está en
//! [`Events`].

#![warn(missing_docs)]

mod api;
mod engine;
mod env;
mod handle;
mod layouts;
mod mailbox;
mod packaged;
mod shells;
mod terminal;
#[cfg(test)]
mod tests;

pub use api::{Command, Error, Event, OpenTerminal, Request};
pub use handle::{CoreConfig, CoreHandle};
pub use layouts::layouts_dir;
pub use mailbox::Events;
pub use shells::Shell;
pub use tg_term::{ProgramExit, TermUpdate, Theme};
