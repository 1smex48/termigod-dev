//! Tipos compartidos por todo Termigod: identificadores, tamaños, estados de una
//! sesión, disposiciones de la ventana y sus errores.
//!
//! Es el crate hoja del núcleo: no depende de ningún otro crate del workspace,
//! y lo usan tanto el núcleo como las vistas. Todo lo que hay aquí son datos:
//! se pueden comparar, copiar y guardar con `serde`, y ninguno hace nada por
//! su cuenta.
//!
//! Qué hay:
//!
//! - [`TerminalId`], [`PanelId`] y [`SessionId`]: identificadores.
//! - [`GridSize`]: columnas y filas de una rejilla de terminal. Lo usan el
//!   pseudoterminal y el núcleo de terminal, y vive aquí para que ninguno de
//!   los dos dependa del otro.
//! - [`SessionState`]: en qué está una sesión de agente.
//! - [`LayoutSpec`]: la disposición de una ventana (divisiones, grupos de
//!   pestañas y paneles), en un formato propio y con versión. Con [`Surface`]
//!   y [`preset`] salen las tres disposiciones de fábrica. El formato y lo
//!   que se rechaza están en el módulo [`layout`].
//! - [`GridSizeError`] y [`LayoutError`]: por qué se rechazó un valor. Son
//!   los errores de este crate; cada crate del núcleo tiene los suyos.
//!
//! Los tipos con reglas ([`GridSize`] y [`LayoutSpec`]) solo se construyen
//! pasando por su validación, también al deserializarlos: un archivo editado a
//! mano no puede dar un valor que la incumpla.

#![warn(missing_docs)]

mod grid;
mod ids;
pub mod layout;
mod session;

pub use grid::{GridSize, GridSizeError};
pub use ids::{PanelId, SessionId, TerminalId};
pub use layout::{
    Axis, LayoutError, LayoutNode, LayoutPath, LayoutSpec, PanelKind, PanelSpec, Split, SplitChild,
    Surface, TabGroup, preset,
};
pub use session::{SessionState, WaitReason};
