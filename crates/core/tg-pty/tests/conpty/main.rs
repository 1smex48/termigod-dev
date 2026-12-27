//! El pseudoterminal de Windows de verdad: el par de `target/native/`, con
//! `fake-agent` dentro y, en `battery`, con PowerShell, `cmd` y Git Bash.
//!
//! Lo que solo se ve por dentro del crate (los flags, la línea, la cola) está
//! en los tests de cada módulo de `src/windows/`.
#![cfg(windows)]
#![allow(unsafe_code)]

#[cfg(test)]
mod battery;
#[cfg(test)]
mod close;
#[cfg(test)]
mod console;
#[cfg(test)]
mod handles;
#[cfg(test)]
mod pair;
#[cfg(test)]
mod shell;
#[cfg(test)]
mod spawn;
#[cfg(test)]
mod stream;
#[cfg(test)]
mod support;
