//! Los tests de `tg-vt-ghostty` que usan `tg-testkit`: el corpus común, el
//! contrato de `tg-vt`, los colores por defecto, la entrada aleatoria, la red
//! contra el fotograma atrasado, win32-input-mode, la numeración de las
//! líneas, también con lo que sube muchas filas con pocos bytes, el texto del
//! historial, moverse por él, las respuestas, el tamaño, las teclas y el ratón,
//! y las capturas de S4.
//!
//! Van aquí y no en un módulo del crate porque `tg-testkit` depende de este
//! crate, con su feature `vt-suite`, y en un test del propio crate habría dos
//! copias de él con tipos distintos (`docs/plan-hito-1.md`, P9).
//!
//! En los tres sistemas en los que `build.rs` enlaza la biblioteca (Windows
//! x64, Linux x86_64 y macOS arm64), con la misma condición que el crate,
//! `cfg(libghostty_vt)`, que pone `build.rs` (ver el `lib.rs` del crate). Las
//! capturas de S4 no están en git: donde no están, como en el CI, su test
//! dice que no se ejecutó y pasa.
#![cfg(libghostty_vt)]

#[cfg(test)]
mod captures;
#[cfg(test)]
mod colors;
#[cfg(test)]
mod contract;
#[cfg(test)]
mod corpus;
#[cfg(test)]
mod fuzz;
#[cfg(test)]
mod input;
#[cfg(test)]
mod modes;
#[cfg(test)]
mod numbering;
#[cfg(test)]
mod replies;
#[cfg(test)]
mod resize;
#[cfg(test)]
mod scroll;
#[cfg(test)]
mod stale;
#[cfg(test)]
mod storms;
#[cfg(test)]
mod support;
#[cfg(test)]
mod text;
#[cfg(test)]
mod win32;
