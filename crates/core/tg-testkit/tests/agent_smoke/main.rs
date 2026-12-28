//! El binario `agent-smoke`, con `fake-agent` haciendo de cada agente.
//!
//! **Ninguno lanza el agente de verdad**: el `PATH` que recibe `agent-smoke` tiene una
//! sola carpeta, la del test, y en ella `claude`, `codex` u `opencode` es `fake-agent`
//! (`support::Stage`). Todo lo que pinta lleva una palabra que se busca después en lo que dice
//! `agent-smoke`, acabe como acabe.
//!
//! Solo se compila con la feature `agent-smoke`: `cargo xtask check` la enciende, y a
//! mano es `cargo nextest run -p tg-testkit --all-features`.

// Los sistemas en los que `agent-smoke` tiene terminal.
#![cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64"),
))]

#[cfg(test)]
mod agents;
#[cfg(test)]
mod arrive;
#[cfg(test)]
mod battery;
#[cfg(test)]
mod cast;
#[cfg(test)]
mod first_screen;
#[cfg(test)]
mod leave;
#[cfg(test)]
mod replies;
#[cfg(test)]
mod review;
#[cfg(test)]
mod status;
#[cfg(test)]
mod stop;
#[cfg(test)]
mod support;
#[cfg(test)]
mod terminal;
