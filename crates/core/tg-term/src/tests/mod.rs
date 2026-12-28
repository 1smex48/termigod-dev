//! Los tests del crate.
//!
//! Van aquí dentro, también los que lanzan programas de verdad, porque algunos ponen
//! otro plazo de cierre, que desde fuera no se puede. Fuera solo está
//! `tests/otro_anfitrion.rs`, que comprueba lo que se puede hacer desde otro crate.
//!
//! - Los de este módulo usan un pseudoterminal de mentira ([`fake`]), que hace lo
//!   que le diga el test, y el núcleo de verdad detrás de un espía que apunta
//!   cada llamada ([`support::Control`]).
//! - Los de [`real`] usan los pseudoterminales de este sistema, con `fake-agent`
//!   o un shell dentro.

mod closing;
mod events;
mod failures;
mod fake;
mod filter;
mod frames;
mod listening;
mod orders;
mod pasting;
mod real;
mod recording;
mod status;
mod support;
