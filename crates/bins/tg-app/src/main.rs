//! El ejecutable, `termigod`. Todo está en la biblioteca de este crate.

// En Windows, sin consola: con ella, al abrir la app con doble clic saldría una ventana
// negra detrás. En la de desarrollo se deja, para leer lo que escriba.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

fn main() -> ExitCode {
    tg_app::main()
}
