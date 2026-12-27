//! `vt-fuzz`: la entrada aleatoria larga de `tg-testkit` con el backend de terminal
//! de este sistema.
//!
//! Se compila solo con la feature `vt-fuzz`, que es la que trae el backend. Lo lanza
//! `cargo xtask vt-fuzz`, y el trabajo nocturno `entrada-aleatoria`. La pasada, y lo
//! que se dice de ella, están en [`tg_testkit::watch_long`]; aquí están los
//! argumentos y el backend.
//!
//! Se lanza a sí mismo con [`WORKER`] delante de los argumentos, y ese otro proceso
//! es el que da las vueltas.

use std::env;
use std::ffi::OsString;
use std::io;
use std::process::{Command, ExitCode};
use std::time::Duration;

use tg_testkit::{LongRun, watch_long, work_long};
use tg_vt::{GridSize, InputConfig, TerminalBackend, TerminalOptions};

const HELP: &str = "\
Uso: vt-fuzz (--minutes N | --rounds N) [--seed N]
     vt-fuzz --seed N

Da al backend de terminal de este sistema guiones al azar: bytes cualesquiera,
secuencias casi válidas cortadas por cualquier sitio, cambios de tamaño, mover la
pantalla por el historial y leer texto. Busca pánicos, errores, procesos que
mueren, vueltas que no acaban y que lo que se ve dependa de en cuántos trozos
llegan los bytes. Para en el primer fallo, y dice con qué orden se repite.

  --minutes N  Da vueltas durante esos minutos.
  --rounds N   Da esas vueltas.
  --seed N     La semilla de la primera; cada vuelta usa la siguiente. Sin esta
               opción sale de la hora. Sola, da una vuelta.
  --help       Esta ayuda.

Código de salida:
  0  No ha encontrado nada.
  1  Ha encontrado algo, o este sistema no tiene ningún backend.
  2  Los argumentos no valen.
";

/// El primer argumento del proceso que da las vueltas.
const WORKER: &str = "--worker";

/// Cuánto puede durar una vuelta. Duran décimas de segundo.
const SILENCE: Duration = Duration::from_secs(120);

/// El backend de este sistema, con la misma lista que `vt-suite`.
#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64"),
))]
fn new_backend(
    size: GridSize,
    options: TerminalOptions,
    input: InputConfig,
) -> tg_vt::Result<Box<dyn TerminalBackend>> {
    let backend = tg_vt_ghostty::GhosttyBackend::new(size, options, input)?;
    Ok(Box::new(backend))
}

#[cfg(not(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64"),
)))]
fn new_backend(
    _: GridSize,
    _: TerminalOptions,
    _: InputConfig,
) -> tg_vt::Result<Box<dyn TerminalBackend>> {
    Err(tg_vt::Error::new(
        "crear el backend",
        "no hay ninguno para este sistema",
    ))
}

fn main() -> ExitCode {
    let mut args: Vec<OsString> = env::args_os().skip(1).collect();
    if args.iter().any(|arg| arg == "--help") {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    }
    let is_worker = args.first().is_some_and(|arg| arg == WORKER);
    if is_worker {
        args.remove(0);
    }
    let run = match LongRun::parse(&args) {
        Ok(run) => run,
        Err(problem) => {
            eprint!("vt-fuzz: {problem}\n\n{HELP}");
            return ExitCode::from(2);
        }
    };
    let result = if is_worker {
        work_long(&run, &mut new_backend, &mut io::stdout())
    } else {
        watch(&run)
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(error) => {
            eprintln!("vt-fuzz: no se pudo lanzar o no se pudo escribir: {error}");
            ExitCode::from(1)
        }
    }
}

fn watch(run: &LongRun) -> io::Result<bool> {
    let program = env::current_exe()?;
    let mut command = |run: &LongRun| {
        let mut command = Command::new(&program);
        command.arg(WORKER).args(run.args());
        command
    };
    watch_long(run, &mut command, SILENCE, &mut io::stdout())
}
