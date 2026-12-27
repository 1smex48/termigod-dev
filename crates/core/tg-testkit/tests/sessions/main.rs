//! `vt-suite --sessions` con sesiones que se graban aquí mismo, con `tg-term` y un
//! programa de mentira ([`recorded`]). Ninguna es de nadie.
//!
//! Todo lo que llevan dentro dice [`recorded::SECRET`], y ninguna salida de
//! `vt-suite` puede decirlo ([`cases::run`]).
//!
//! Solo en los sistemas en los que `tg-vt-ghostty` no está vacío: graban con él.

#[cfg(test)]
#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64"),
))]
mod cases;
#[cfg(test)]
#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64"),
))]
mod recorded;
