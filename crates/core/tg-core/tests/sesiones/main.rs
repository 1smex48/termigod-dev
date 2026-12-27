//! Las sesiones de agentes a través de [`CoreHandle`](tg_core::CoreHandle), con un terminal,
//! un git y un programa de verdad: `fake-agent` hace de los agentes.
//!
//! **Ninguno lanza un agente de verdad**, ni mira si está instalado: en el `PATH` solo están la
//! carpeta de un reparto (`tg_testkit::fake_agent::Cast`) y la de git. Tampoco usan la
//! configuración de git de quien los lanza, ni su carpeta, ni la red. La del usuario es de
//! mentira, con lo que guardan ahí los tres agentes, y nadie la puede tocar.
//!
//! Aquí está lo que tiene que hacer el núcleo con ellas. Lo que hace el gestor lo miran los
//! tests de `tg-sessions`, y lo que hay que forzar, los de `src/tests/agents.rs`.

// Los sistemas en los que `tg-vt-ghostty` no está vacío.
#![cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64"),
))]

#[cfg(test)]
#[allow(dead_code)]
#[path = "../programas/support.rs"]
mod support;

#[cfg(test)]
mod app;
#[cfg(test)]
mod battery;
#[cfg(test)]
mod studio;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod traps;
