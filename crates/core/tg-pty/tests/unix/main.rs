//! El pseudoterminal de Linux y macOS de verdad, con `fake-agent` dentro y, en
//! `shell`, con `/bin/sh`.
//!
//! Lo que no toca el sistema (qué se puede lanzar, cuáles son los procesos de un
//! terminal, la cola) está en los tests de cada módulo de `src/unix/`, que se
//! ejecutan también en Windows.
#![cfg(unix)]
#![allow(unsafe_code)]

#[cfg(test)]
mod close;
#[cfg(test)]
mod console;
#[cfg(test)]
mod launch;
#[cfg(test)]
mod shell;
#[cfg(test)]
mod stream;
#[cfg(test)]
mod support;
