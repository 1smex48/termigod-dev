//! `tg-worktree` con el git de verdad, en repositorios temporales.
//!
//! Ninguno usa la configuración de git de quien lo lanza, ni su carpeta, ni la red.

#[cfg(test)]
mod broken;
#[cfg(test)]
mod create;
#[cfg(test)]
mod hidden;
#[cfg(test)]
mod include;
#[cfg(test)]
mod long_paths;
#[cfg(test)]
mod prepare;
#[cfg(test)]
mod remove;
#[cfg(test)]
mod support;
