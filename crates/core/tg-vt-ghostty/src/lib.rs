#![allow(unsafe_code)]
//! Backend de terminal sobre libghostty-vt 1.0.2: [`GhosttyBackend`]
//! implementa [`tg_vt::TerminalBackend`].
//!
//! Es el único crate que habla con libghostty-vt (`AGENTS.md`, tabla de
//! dependencias volátiles). `build.rs` la toma de
//! `target/native/ghostty-vt-1.0.2/`, sin bajar nada, y la enlaza de una de
//! dos formas (nota 0004, «Decisiones (2026-12-17)», punto 7):
//!
//! - en Windows x64, la DLL oficial, que deja allí `cargo xtask
//!   fetch-native` y que `build.rs` copia junto a los ejecutables;
//! - en Linux x86_64 (con glibc) y en macOS arm64, la biblioteca estática
//!   que compila allí `cargo xtask build-ghostty` con Zig, que queda dentro
//!   del ejecutable.
//!
//! # En qué sistemas
//!
//! En esos tres, y en ninguno más. La lista está una sola vez, en
//! `build.rs`, que enlaza la biblioteca y pone `cfg(libghostty_vt)`: todo el
//! código y todos los tests van tras esa condición. En los demás sistemas el
//! crate se compila vacío, sin la biblioteca. Un test de este archivo repite
//! la lista, para que un error en ella no deje el crate vacío sin que nada
//! falle.
//!
//! El valor de `RESIZE_PULL_SCROLLBACK` cambia con el sistema: ver
//! [`RESIZE_PULLS_SCROLLBACK`].
//!
//! # Qué viene de dónde
//!
//! La base es el envoltorio del prototipo S3 (`spikes/s3-vt/src/ghostty/`),
//! que es código del proyecto: cada módulo dice qué tomó de él y qué cambió.
//! No hay código copiado de Paneflow; de él salen solo unos valores de las
//! opciones de construcción, citados donde se usan.

#[cfg(libghostty_vt)]
mod backend;
#[cfg(libghostty_vt)]
mod check;
#[cfg(libghostty_vt)]
// Las declaraciones siguen a las cabeceras: de cada `enum` están los
// valores que usa el backend y los que comprueba el test contra el
// manifiesto de tipos, que no se usan fuera de los tests.
#[cfg_attr(not(test), allow(dead_code))]
mod ffi;
#[cfg(libghostty_vt)]
mod handles;
#[cfg(libghostty_vt)]
mod input;
#[cfg(libghostty_vt)]
mod numbering;
#[cfg(libghostty_vt)]
mod render;
#[cfg(libghostty_vt)]
mod scan;
#[cfg(libghostty_vt)]
mod sink;

#[cfg(libghostty_vt)]
pub use backend::{GHOSTTY_VERSION, GhosttyBackend, RESIZE_PULLS_SCROLLBACK};

#[cfg(test)]
mod tests {
    /// Los sistemas en los que `build.rs` enlaza la biblioteca y pone
    /// `cfg(libghostty_vt)`, escritos aquí otra vez y de otra forma. Si uno
    /// de los dos lados se equivoca, el crate se compilaría vacío en un
    /// sistema sin que fallara nada, porque sin el backend no hay tests.
    #[test]
    fn el_backend_se_compila_en_los_tres_sistemas() {
        let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
        let expected = matches!((os, arch), ("windows", "x86_64") | ("macos", "aarch64"))
            || ((os, arch) == ("linux", "x86_64") && cfg!(target_env = "gnu"));
        assert_eq!(cfg!(libghostty_vt), expected, "{os} {arch}");
    }
}
