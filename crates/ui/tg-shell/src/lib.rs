//! Los paneles de una ventana de Termigod: el dock y las tres disposiciones.
//!
//! - [`Shell`] es la vista. Pone los paneles en el dock de GPUI Kit según la disposición
//!   de una superficie, y guarda y lee las tres con [`CoreHandle`](tg_core::CoreHandle).
//! - [`Panels`] dice quién hace la vista de cada panel. Un panel, un [`Panel`], sigue
//!   siendo la misma entidad al cambiar de disposición y volver.
//! - [`TerminalPanel`] es el panel de un terminal: lo abre, lo enseña con
//!   [`TerminalView`](tg_terminal_view::TerminalView) y dice cómo ha acabado. Es también el de
//!   una sesión de agente, que no abre nada: enseña el terminal que le da el núcleo. A una se
//!   va con [`Shell::go_to_session`], y con cuál está el usuario lo cuenta [`SessionFocused`].
//! - [`SurfacePicker`] es lo que ocupa la ventana la primera vez, antes de que haya un [`Shell`]:
//!   qué se quiere tener delante.
//!
//! Lo que se puede hacer con el teclado está en una sola lista, `ACTIONS`, en
//! `src/actions.rs`, y la paleta las enseña y las busca por su nombre. Los atajos del
//! usuario salen de los ajustes y se cambian sin reiniciar.
//!
//! Las decisiones, con sus motivos, están en `docs/decisions/0013-tg-shell.md`.

#![warn(missing_docs)]

mod actions;
mod convert;
mod folder;
mod grid;
mod keys;
mod layouts;
mod notice;
mod palette;
mod panel;
mod picker;
#[cfg(test)]
mod programs;
mod question;
mod search;
mod shell;
mod skin;
mod terminal;
#[cfg(test)]
mod testing;
mod tree;

pub use panel::{Panel, Panels};
pub use picker::SurfacePicker;
pub use shell::{SessionFocused, Shell};
pub use terminal::TerminalPanel;
