//! La configuración de Termigod: un archivo TOML del usuario, con sus ajustes y
//! sus atajos, sobre los valores de serie.
//!
//! Es un crate de la base del núcleo: no depende de ningún otro del workspace,
//! ni de tokio, ni de la interfaz. Lo usa `tg-core`, que pasa cada ajuste a
//! quien le toca. Las decisiones, con sus motivos, están en
//! `docs/decisions/0008-ajustes.md`.
//!
//! Qué hay:
//!
//! - [`Settings`]: los ajustes, con tipos que solo admiten valores que valen.
//!   Su `default()` es la configuración sin archivo.
//! - [`parse`]: del contenido del archivo a [`LoadedSettings`], que son los
//!   ajustes y los [`Problem`]s que hay que enseñar al usuario.
//! - [`SettingsFile`]: el archivo en el disco. Lo carga y, con
//!   [`watch`](SettingsFile::watch), avisa de sus cambios.
//! - [`Keybindings`], [`KeyCombo`] y [`ActionName`]: los atajos. Qué acciones
//!   hay y cuáles son los atajos de serie lo pone la interfaz.
//! - [`settings_file`] y [`recordings_dir`]: dónde van las cosas en cada
//!   sistema.
//! - [`store`]: guardar en el disco lo que escribe la app, como las disposiciones, que
//!   no es configuración.
//!
//! # Cómo se usa
//!
//! ```no_run
//! use tg_settings::{Os, SettingsFile, WatchIntervals, settings_file};
//!
//! let path = settings_file(Os::current(), |name| std::env::var_os(name))?;
//! let file = SettingsFile::open(path);
//! let initial = file.loaded().clone();
//! let watcher = file.watch(WatchIntervals::default(), |loaded| {
//!     println!("tamaño de la fuente: {}", loaded.settings.font.size);
//!     for problem in &loaded.problems {
//!         eprintln!("{problem}");
//!     }
//! })?;
//! # drop((initial, watcher));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # El archivo
//!
//! Con todas las claves y sus valores de serie:
//!
//! ```toml
#![doc = include_str!("../ejemplo.toml")]
//! ```

#![warn(missing_docs)]

mod file;
mod keys;
mod parse;
mod paths;
mod prepare;
mod problem;
mod settings;
pub mod store;
#[cfg(test)]
mod testing;
mod value;
mod watch;

pub use file::{SettingsFile, WatchIntervals};
pub use keys::{
    ActionName, Binding, ComboKey, ComboModifiers, InvalidActionName, KeyCombo, KeyComboError,
    Keybindings,
};
pub use parse::parse;
pub use paths::{MissingFolder, Os, recordings_dir, settings_file};
pub use prepare::PrepareCommands;
pub use problem::{Position, Problem, ProblemKind};
pub use settings::{
    AgentSettings, AgentsSettings, AppearanceSettings, FontSettings, InputSettings, LoadedSettings,
    Motion, Notifications, RecordingSettings, ReviewComments, SessionSettings, Settings,
    TerminalSettings, Theme, WorktreeSettings,
};
pub use value::{
    AbsolutePath, FontFamily, FontSize, InvalidValue, MinContrast, ProgramName, ScrollbackLines,
    ShellCommand,
};
pub use watch::SettingsWatcher;
