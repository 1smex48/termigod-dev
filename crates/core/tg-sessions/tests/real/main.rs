//! El camino entero, con un terminal, un git y un programa de verdad: `fake-agent` hace de
//! Claude Code, y se lanza como lo lanzaría la app.
//!
//! **Ninguno lanza un agente de verdad**, ni mira si está instalado: lo primero del `PATH` es la
//! carpeta de un reparto (`tg_testkit::fake_agent::Cast`), y detrás solo está la de git. Tampoco
//! usan la configuración de git de quien los lanza, ni su carpeta, ni la red.

// Los sistemas en los que `tg-vt-ghostty` no está vacío.
#![cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64"),
))]

#[cfg(test)]
mod support;

#[cfg(test)]
mod tests;
