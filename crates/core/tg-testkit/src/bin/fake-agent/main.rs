//! `fake-agent`: un programa de terminal de mentira que ejecuta un guion y
//! dice lo que ve, para los tests de `tg-pty`, `tg-term` y `tg-core`.
//!
//! El formato de los guiones y de los avisos, los códigos de salida y los
//! límites están en [`tg_testkit::fake_agent`], y son lo que escribe
//! `fake-agent --help`. Los tests lo encuentran con
//! [`tg_testkit::fake_agent::path`].
//!
//! Aquí dentro:
//!
//! - `agent`: ejecuta las órdenes.
//! - `acting`: hace de un agente, si se llama como él y le dan un reparto.
//! - `composer`: donde se le escribe, con lo pegado aparte de lo tecleado.
//! - `folder`: cambia los archivos de su carpeta, y los guarda con git.
//! - `output`: escribe, cada orden en una sola escritura.
//! - `input`: recibe bytes con un plazo.
//! - `system`: lo que cambia entre Windows y Unix, que es el modo crudo, el
//!   tamaño, leer de una consola y soltar un hijo. Sin bloques inseguros, que
//!   este crate no puede llevar: lo hacen `crossterm_winapi` y `rustix`, y el
//!   Ctrl+C, `signal-hook`.

mod acting;
mod agent;
mod composer;
mod folder;
mod input;
mod output;
#[cfg_attr(windows, path = "windows.rs")]
#[cfg_attr(unix, path = "unix.rs")]
mod system;

use std::env;
use std::ffi::{OsStr, OsString};
use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, exit};
use std::thread;
use std::time::Duration;

use tg_testkit::fake_agent::{
    CAST_VAR, EXIT_EXPIRED, EXIT_FAILED, EXIT_SCRIPT, HELP, LIFETIME_MS, LIFETIME_VAR, REPORTS_VAR,
    Role, SCRIPT_VAR, Script, VERSION_VAR,
};

use crate::output::Output;

/// El argumento con el que se lanza a sí mismo para `child`.
const HANG: &str = "--hang";

/// El que lleva detrás para `family`: que antes lance otro.
const WITH_CHILD: &str = "child";

/// Con qué código acaba lo que no se ha podido hacer, y por qué.
type Failure = (u8, String);

/// Lo que vive como mucho, en milisegundos, o `None` si [`LIFETIME_VAR`] no
/// vale. La variable solo puede acortarlo.
fn lifetime() -> Option<u32> {
    let Some(value) = env::var_os(LIFETIME_VAR) else {
        return Some(LIFETIME_MS);
    };
    value.to_str()?.parse().ok().filter(|ms| *ms <= LIFETIME_MS)
}

fn main() {
    // Antes que nada, para que ninguno se quede vivo para siempre.
    let Some(lifetime) = lifetime() else {
        eprintln!("fake-agent: {LIFETIME_VAR} es un número de 0 a {LIFETIME_MS}");
        exit(EXIT_SCRIPT.into());
    };
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(lifetime.into()));
        exit(EXIT_EXPIRED.into());
    });

    let mut args = env::args_os();
    // El nombre con el que lo lanzan: en Linux, la ruta que da el sistema es la del archivo
    // al que lleva el enlace.
    let role = args.next();
    let role = role.and_then(|name| Role::of_program(Path::new(&name)));
    let args: Vec<OsString> = args.collect();
    let from_env = env::var_os(SCRIPT_VAR);
    let cast = env::var_os(CAST_VAR);
    let result = match args.as_slice() {
        [flag] if flag == HANG => hang(false),
        [flag, more] if flag == HANG && more == WITH_CHILD => hang(true),
        // Lo preguntan antes de lanzar el programa por el que se hace pasar.
        [flag] if from_env.is_some() && flag == "--version" => {
            let ours = concat!(env!("CARGO_PKG_VERSION"), " (fake-agent)");
            println!("{}", env::var(VERSION_VAR).as_deref().unwrap_or(ours));
            return;
        }
        _ if let Some(path) = &from_env => {
            next_script(Path::new(path)).and_then(|path| run_script(path.as_os_str()))
        }
        _ if let (Some(role), Some(cast)) = (role, &cast) => {
            acting::act(role, Path::new(cast), &args)
        }
        [flag] if flag == "--help" => {
            print!("{HELP}");
            return;
        }
        [path] => run_script(path),
        _ => {
            let error = "va con un solo argumento, el guion; el formato, con `--help`";
            Err((EXIT_SCRIPT, error.to_owned()))
        }
    };
    let code = result.unwrap_or_else(|(code, error)| {
        eprintln!("fake-agent: {error}");
        // Alguien puede haber dejado uno donde se busca el de verdad.
        if let Some(role) = role
            && from_env.is_none()
        {
            let name = role.name();
            eprintln!(
                "fake-agent: esto no es {name}: es un programa de los tests de Termigod, que se \
                 llama igual"
            );
        }
        code
    });
    system::wait_until_read();
    exit(code.into());
}

/// El guion de este arranque: el de esa ruta o, si es una carpeta, el que le toque de los
/// suyos, que se llaman `0.txt`, `1.txt` y así.
///
/// Un arranque se queda con uno creando otro archivo al lado, que solo le sale al primero.
fn next_script(path: &Path) -> Result<PathBuf, Failure> {
    if !path.is_dir() {
        return Ok(path.to_owned());
    }
    let mut number = 0;
    loop {
        let script = path.join(format!("{number}.txt"));
        let is_last = !path.join(format!("{}.txt", number + 1)).exists();
        match File::create_new(path.join(format!("{number}.usado"))) {
            Err(error) if error.kind() != ErrorKind::AlreadyExists => {
                return Err((EXIT_FAILED, format!("{}: {error}", path.display())));
            }
            Err(_) if !is_last => number += 1,
            _ => return Ok(script),
        }
    }
}

/// Lee el guion de esa ruta.
fn read_script(path: &OsStr) -> Result<Script, Failure> {
    std::fs::read(path)
        .map_err(|error| error.to_string())
        .and_then(|text| Script::parse(&text).map_err(|error| error.to_string()))
        .map_err(|error| (EXIT_SCRIPT, format!("{}: {error}", path.display())))
}

/// Ejecuta el guion de esa ruta, sin hacer de nadie.
fn run_script(path: &OsStr) -> Result<u8, Failure> {
    let script = read_script(path)?;
    let failed = |error: io::Error| (EXIT_FAILED, format!("la salida: {error}"));
    let copy = env::var_os(REPORTS_VAR)
        .map(|path| OpenOptions::new().append(true).create(true).open(path));
    let output = Output::open(copy.transpose().map_err(failed)?).map_err(failed)?;
    agent::run(&script, output, None)
}

/// Se queda vivo, y dice por la salida de error que está en marcha: lo espera el que lo
/// lanzó. No toca el terminal, que es también el suyo.
fn hang(with_child: bool) -> ! {
    let mut said = "listo".to_owned();
    if with_child {
        // Si no puede, acaba sin decir nada, que es como se nota.
        let Ok((mut child, _)) =
            env::current_exe().and_then(|program| agent::launch(Command::new(program).arg(HANG)))
        else {
            exit(EXIT_FAILED.into());
        };
        said = child.id().to_string();
        thread::spawn(move || child.wait());
    }
    let _ = writeln!(io::stderr(), "{said}");
    loop {
        thread::park();
    }
}
