//! Termigod: el programa. Lee los argumentos, abre la ventana y espera a que se cierre.
//!
//! Aquí solo se unen las piezas: la lógica está en `crates/core/` y las vistas, en
//! `crates/ui/`. Las decisiones, con sus motivos, están en `docs/decisions/0014-tg-app.md`.
//!
//! Es una biblioteca para que sus tests no lleven lo que `build.rs` le pide al enlazador para
//! el ejecutable: con ello no encontrarían `ghostty-vt.dll`, que cargo no deja junto a ellos.

mod alerts;
mod app;
mod args;
mod console;
mod crash;
mod files;
#[cfg(test)]
mod icon;
mod perf;
mod session;
#[cfg(test)]
mod testing;
#[cfg(test)]
mod version;
mod window;

use std::process::ExitCode;
use std::time::Instant;

use args::Order;

/// La que se dio al compilar o, si no se dio ninguna, la del paquete: la pone `build.rs`.
const VERSION: &str = env!("TERMIGOD_VERSION");

/// Todo el programa, desde que arranca hasta el código con el que acaba.
pub fn main() -> ExitCode {
    let start = Instant::now();
    let text = match args::parse(std::env::args_os().skip(1)) {
        Ok(Order::Nothing) => return ExitCode::SUCCESS,
        Ok(Order::Run(options)) => return app::run(&options, start),
        Ok(Order::Help) => args::HELP,
        Ok(Order::Version) => concat!("Termigod ", env!("TERMIGOD_VERSION")),
        Err(error) => {
            let text = format!("termigod: {error}\n\n{}", args::HELP);
            if !console::complain(&text) {
                app::show(text);
            }
            return ExitCode::from(2);
        }
    };
    if !console::say(text) {
        app::show(text.to_owned());
    }
    ExitCode::SUCCESS
}
