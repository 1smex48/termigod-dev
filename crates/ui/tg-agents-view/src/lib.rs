//! La barra de sesiones de agentes: todas, agrupadas por proyecto, con en qué está cada una y
//! cuál necesita al usuario.
//!
//! [`AgentsView`] es la vista. Escucha al núcleo por su cuenta y le manda lo que se le hace a
//! una sesión: reanudarla, pararla, archivarla o quitarla. Lo que no es suyo, ir al panel de una
//! sesión o crear otra, lo pide por [`Outside`] a quien la monta.
//!
//! [`NewSession`] es el cuadro para crear una. Va encima de la ventana entera, y es de quien la
//! monta ponerlo ahí.
//!
//! No depende de `tg-shell`, así que no es un panel suyo: quien la monta la envuelve en uno.
//! Las decisiones, con sus motivos, están en `docs/decisions/0017-tg-agents-view.md`.

#![warn(missing_docs)]

mod ask;
mod menu;
mod new_session;
mod pieces;
mod rows;
#[cfg(test)]
mod testing;
mod untold;
mod view;
mod when;

pub use new_session::NewSession;
pub use view::{AgentsView, Outside};
