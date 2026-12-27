//! `vt-suite`: pasa el corpus de `tg-testkit`, sus tablas de entrada, las
//! capturas de S4, si están, y las sesiones grabadas con `tg-term`, si se piden,
//! por cada backend de terminal de este sistema.
//!
//! Se compila solo con la feature `vt-suite`, que es la que trae los backends:
//!
//! ```text
//! cargo run -p tg-testkit --features vt-suite --bin vt-suite
//! ```
//!
//! La batería está en [`tg_testkit::run_suite`]; aquí están los argumentos, la
//! lista de backends y cómo se reproduce una sesión. Para quien lo lanza, como
//! `cargo xtask vt-suite`, lo que cuenta es el código de salida ([`HELP`]): el
//! informe es para personas.

use std::env;
use std::ffi::OsString;
use std::fs::File;
use std::io;
use std::process::ExitCode;

use tg_settings::{Os, recordings_dir};
use tg_term::recording::{self, Problem};
use tg_testkit::{
    Captures, NewBackend, ReplayEnd, Replayed, Sessions, SuiteBackend, default_captures_dir,
    run_suite,
};

const HELP: &str = "\
Uso: vt-suite [--captures CARPETA] [--sessions [CARPETA]]

Pasa el corpus de casos, las tablas de teclas y ratón, las capturas de S4 y, si
se piden, las sesiones grabadas por cada backend de terminal de este sistema.

  --captures CARPETA    Las capturas (`*.bin`) de esa carpeta, que tiene que
                        tener alguna. Sin esta opción se buscan en
                        spikes/s4-conpty/capturas/, y si no están no es un
                        fallo.
  --sessions [CARPETA]  Las sesiones grabadas con Termigod (`*.tgrec`) de esa
                        carpeta, que tiene que tener alguna. Sin CARPETA, las
                        de la carpeta en la que graba Termigod si en su
                        configuración no se dice otra (`directory`, en
                        [recording]): esa hay que ponerla aquí. Cada una tiene
                        que verse igual que cuando se grabó; una que se quedó a
                        medias vale hasta donde llega. De lo que llevan dentro
                        no se enseña nada.
  --help                Esta ayuda.

Código de salida:
  0  Todo pasa. Lo que sale como «no ejecutado» no se ha probado.
  1  Algo falla, o este sistema no tiene ningún backend.
  2  Los argumentos no valen.
";

/// Lo que se pide en la línea de órdenes.
enum Request {
    Help,
    Run(Captures, Option<Sessions>),
}

fn parse(args: impl Iterator<Item = OsString>) -> Result<Request, String> {
    let mut args = args.peekable();
    let mut captures = None;
    let mut sessions = None;
    while let Some(arg) = args.next() {
        let again = if arg == "--help" {
            return Ok(Request::Help);
        } else if arg == "--captures" {
            let dir = args.next().ok_or("a `--captures` le falta la carpeta")?;
            captures.replace(Captures::Required(dir.into())).is_some()
        } else if arg == "--sessions" {
            // Otra opción no es la carpeta.
            let dir = args.next_if(|next| !next.as_encoded_bytes().starts_with(b"-"));
            sessions.replace(recorded_in(dir)?).is_some()
        } else {
            return Err(format!("no se entiende «{}»", arg.display()));
        };
        if again {
            return Err(format!("`{}` va una sola vez", arg.display()));
        }
    }
    let captures = captures.unwrap_or_else(|| Captures::IfPresent(default_captures_dir()));
    Ok(Request::Run(captures, sessions))
}

/// Las sesiones de esa carpeta o, sin ella, de la que usa Termigod de serie.
fn recorded_in(dir: Option<OsString>) -> Result<Sessions, String> {
    let dir = match dir {
        Some(dir) => dir.into(),
        None => recordings_dir(Os::current(), |name| env::var_os(name))
            .map_err(|error| format!("a `--sessions` le falta la carpeta: {error}"))?,
    };
    Ok(Sessions {
        dir,
        extension: recording::EXTENSION,
        replay: Box::new(replay),
    })
}

/// Reproduce una sesión. Lo que se dice de ella es el texto del error, que no lleva
/// nada de lo que hay dentro (nota 0009, segundo cambio, punto 3). Lo demás que da
/// `replay` no se enseña: el sistema en el que se grabó es un texto del archivo.
fn replay(file: File, new_backend: &mut NewBackend) -> Replayed {
    let (reached, end) = match recording::replay(file, new_backend) {
        Ok(reached) => (reached, ReplayEnd::Complete),
        Err(error) => {
            let text = error.to_string();
            let end = match error.problem {
                Problem::Cut => ReplayEnd::Cut(text),
                _ => ReplayEnd::Failed(text),
            };
            (error.reached, end)
        }
    };
    Replayed {
        summaries: reached.summaries,
        bytes: reached.bytes,
        end,
    }
}

/// Los backends de este sistema.
fn backends() -> Vec<SuiteBackend> {
    vec![
        // Los sistemas en los que el `build.rs` de `tg-vt-ghostty` enlaza la
        // biblioteca; en los demás, ese crate está vacío. Si esta lista se
        // queda corta, `vt-suite` falla por no tener backend.
        #[cfg(any(
            all(windows, target_arch = "x86_64"),
            all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
            all(target_os = "macos", target_arch = "aarch64"),
        ))]
        SuiteBackend {
            name: "libghostty",
            new_backend: Box::new(|size, options, input| {
                let backend = tg_vt_ghostty::GhosttyBackend::new(size, options, input)?;
                Ok(Box::new(backend))
            }),
            known: tg_testkit::LIBGHOSTTY_KNOWN_FAILURES,
        },
    ]
}

fn main() -> ExitCode {
    let (captures, mut sessions) = match parse(env::args_os().skip(1)) {
        Ok(Request::Run(captures, sessions)) => (captures, sessions),
        Ok(Request::Help) => {
            print!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Err(problem) => {
            eprint!("vt-suite: {problem}\n\n{HELP}");
            return ExitCode::from(2);
        }
    };
    let sessions = sessions.as_mut();
    match run_suite(&mut backends(), &captures, sessions, &mut io::stdout()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(error) => {
            eprintln!("vt-suite: no se puede escribir el informe: {error}");
            ExitCode::from(1)
        }
    }
}
