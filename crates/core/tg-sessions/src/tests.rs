//! El gestor con todo lo de fuera de mentira: git, los worktrees, el agente y los terminales.
//! Es para lo que con los de verdad no se puede provocar: que algo falle en un paso concreto, que
//! se quede parado, o que la app muera justo ahí. El camino entero, con `fake-agent` y git de
//! verdad, está en `tests/real/`.
//!
//! El reloj de tokio está parado: adelanta solo cuando no queda nada que hacer, así que los
//! plazos no se esperan.

mod closing;
mod create;
mod disk;
mod launch;
mod looks;
mod world;
