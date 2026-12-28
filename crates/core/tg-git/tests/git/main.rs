//! `tg-git` con el git de verdad, en repositorios temporales, y con `fake-agent`
//! haciendo de un git que falla.
//!
//! Ninguno usa la configuración de git de quien lo lanza, ni su carpeta, ni la red.

#[cfg(test)]
mod diffs;
#[cfg(test)]
mod hostile;
#[cfg(test)]
mod program;
#[cfg(test)]
mod queries;
#[cfg(test)]
mod snapshots;
#[cfg(test)]
mod support;
#[cfg(test)]
mod worktrees;
