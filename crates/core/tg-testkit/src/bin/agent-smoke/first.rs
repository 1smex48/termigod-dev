//! `--first-screen`: hasta dónde llega un agente sin ninguna cuenta.
//!
//! Es para el CI, donde no hay ninguna, y sirve para enterarse de que una versión nuestra ya no
//! los abre, no los pinta o no los cierra. **Tiene dos cerraduras**, y ninguna depende de la
//! otra:
//!
//! - Sin la variable de entorno `CI` no lanza nada, ni para preguntar la versión. Es por si
//!   alguien lo pide en su máquina sin querer.
//! - El agente ve una carpeta de usuario vacía y un entorno sin nada que no esté en una lista
//!   ([`EmptyHome`]). Aunque alguien ponga `CI` a mano, o el CI tenga una clave, no le llega
//!   ninguna cuenta.
//!
//! Aquí llegar a un diálogo de los que enseña un agente recién instalado es lo que se busca, y
//! no un fallo. Lo demás es igual que siempre: no se le contesta, tampoco con un Ctrl+C, y de lo
//! que pone no se dice nada. Se cierra el terminal, y se mira que no quede ningún proceso.
//!
//! A la principal solo llega así opencode ([`STARTS_AT_MAIN`]), y se sale de ella como lo hace la
//! app. En los demás es un fallo, y tampoco se les pulsa nada: es lo que se vería si, a pesar de
//! las dos cerraduras, les llegara una cuenta.

use std::env;
use std::ffi::OsStr;
use std::io::{self, Write};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use tg_agent::Start;

use crate::SLOW_LEAVE;
use crate::asked::Asked;
use crate::home::EmptyHome;
use crate::journal::Journal;
use crate::native::new_host;
use crate::program::{Agent, without_home};
use crate::visit::{Answers, Launch, Reason, SIZE, Waits, not_opened, with_agent};

/// El único que sin cuenta empieza en su pantalla principal (nota 0015, «paquete P49», punto 2).
const STARTS_AT_MAIN: &str = "opencode";

/// Lanza el agente `name` y dice hasta dónde ha llegado y si ha ido bien.
pub fn run(name: &str, waits: &Waits, out: &mut dyn Write, stop: &AtomicBool) -> io::Result<bool> {
    if !is_ci(env::var_os("CI").as_deref()) {
        writeln!(
            out,
            "FALLA: `--first-screen` es para probar los agentes sin cuenta, y solo se ejecuta en \
             un CI: no está puesta la variable de entorno `CI`. No se ha lanzado nada"
        )?;
        return Ok(false);
    }
    let home = EmptyHome::new()
        .map_err(|error| io::Error::other(without_home(&format!("la carpeta vacía: {error}"))))?;
    let agent = match Agent::find_without_account(name, &home, stop) {
        Ok(agent) => agent,
        Err(problem) => {
            writeln!(out, "FALLA al buscar {problem}")?;
            return Ok(false);
        }
    };
    let (cols, rows) = (SIZE.cols(), SIZE.rows());
    writeln!(
        out,
        "{agent}, sin ninguna cuenta, en un terminal de {cols}x{rows}"
    )?;

    let start = Instant::now();
    let asked = Arc::new(Asked::default());
    let mut journal = Journal::new(&mut *out, start);
    journal.section("Lo que cuenta con OSC 7501, desde que se lanza:", start);
    let launch = Launch::new(&agent, Start::New, Answers::default());
    let done = new_host(&asked).map_err(not_opened).and_then(|host| {
        with_agent(&host, launch, &mut journal, start, waits, stop, |visit| {
            let (dialog, arrival) = visit.first_screen(start, waits.arrive)?;
            let after = arrival.after.as_millis();
            let what = match dialog {
                Some(dialog) => {
                    format!("{dialog}. No se le ha contestado: se ha cerrado el terminal")
                }
                None if name != STARTS_AT_MAIN => return Err(visit.problem(Reason::AtMain)),
                None => {
                    let left = visit.leave()?;
                    let (after, presses) = (left.after.as_millis(), left.presses);
                    let slow = if left.after > SLOW_LEAVE {
                        " (AVISO: el plazo de la app es de 3 s)"
                    } else {
                        ""
                    };
                    format!("la principal. Sale en {after} ms{slow}, con {presses} Ctrl+C")
                }
            };
            Ok(format!("a los {after} ms: {what}"))
        })
    });
    drop(journal);
    // Una que se actualice sola no es la que se quería probar.
    if done.is_ok()
        && let Some(version) = agent.other_version()
    {
        writeln!(
            out,
            "Primera pantalla: FALLA la versión ha cambiado mientras tanto. Ahora es{version}"
        )?;
        return Ok(false);
    }
    match done {
        Ok(done) => writeln!(out, "Primera pantalla, {done}, y no queda ningún proceso")?,
        Err(problem) => {
            writeln!(out, "Primera pantalla: FALLA {problem}")?;
            return Ok(false);
        }
    }
    Ok(true)
}

/// Si esa es la variable `CI` de un CI. Vacía es como si no estuviera, igual que en `xtask`.
fn is_ci(value: Option<&OsStr>) -> bool {
    value.is_some_and(|value| !value.is_empty())
}
