//! Una pasada larga: cuántas vueltas y desde qué semilla, quién las da y quién
//! vigila al que las da.
//!
//! Las vueltas las da otro proceso ([`work_long`]), y el que se lanzó lo vigila
//! ([`watch_long`]). Un error de memoria en una biblioteca nativa puede matar el
//! proceso sin que nadie diga nada, y una vuelta que no acaba tampoco lo dice: el
//! que vigila sabe con qué semilla iba, porque el otro la escribe antes de cada
//! una.

use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Write};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::FuzzSummary;
use super::long::round;
use crate::suite::NewBackend;

/// Lo que escribe el que da las vueltas. Lo que no empieza así no es suyo.
const ROUND: &str = "@vuelta ";
const FAILURE: &str = "@fallo ";
const TOTAL: &str = "@total ";

/// Cuánto puede tardar el otro proceso en empezar.
const START: Duration = Duration::from_secs(60);

/// Hasta cuándo se dan vueltas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Until {
    /// Estas.
    Rounds(u64),
    /// Pasado este tiempo no se empieza otra. La primera se da siempre.
    Time(Duration),
}

/// Una pasada larga.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LongRun {
    /// La semilla de la primera vuelta. Cada una usa la siguiente.
    pub first_seed: u64,
    /// Hasta cuándo.
    pub until: Until,
}

impl LongRun {
    /// La pasada que piden los argumentos de `vt-fuzz`: `--minutes N` o
    /// `--rounds N`, y `--seed N`. Solo con la semilla, es una vuelta. Sin ella,
    /// sale de la hora, y así cada noche se prueban otras.
    pub fn parse(args: &[OsString]) -> Result<Self, String> {
        let (mut seed, mut rounds, mut minutes) = (None, None, None);
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let (name, slot, least) = match arg.to_str() {
                Some("--seed") => ("--seed", &mut seed, 0),
                Some("--rounds") => ("--rounds", &mut rounds, 1),
                Some("--minutes") => ("--minutes", &mut minutes, 1),
                _ => return Err(format!("no se entiende «{}»", arg.display())),
            };
            let value = args
                .next()
                .ok_or_else(|| format!("a `{name}` le falta el número"))?;
            let number = value.to_str().and_then(|text| text.parse::<u64>().ok());
            let number = number.filter(|number| *number >= least).ok_or_else(|| {
                format!(
                    "`{name}` vale «{}», y tiene que ser un número entero desde {least}",
                    value.display()
                )
            })?;
            if slot.replace(number).is_some() {
                return Err(format!("`{name}` va una sola vez"));
            }
        }
        let until = match (rounds, minutes) {
            (Some(_), Some(_)) => return Err("va o `--minutes` o `--rounds`, no los dos".into()),
            (Some(rounds), None) => Until::Rounds(rounds),
            (None, Some(minutes)) => {
                let seconds = minutes.checked_mul(60);
                let seconds = seconds
                    .ok_or_else(|| format!("`--minutes` vale «{minutes}», y no caben tantos"))?;
                Until::Time(Duration::from_secs(seconds))
            }
            (None, None) if seed.is_some() => Until::Rounds(1),
            (None, None) => return Err("hace falta `--minutes`, `--rounds` o `--seed`".into()),
        };
        Ok(Self {
            first_seed: seed.unwrap_or_else(seed_of_now),
            until,
        })
    }

    /// Los argumentos que la piden, siempre con su semilla. De un tiempo, los
    /// minutos enteros.
    pub fn args(&self) -> Vec<String> {
        let mut args = vec!["--seed".to_owned(), self.first_seed.to_string()];
        let (name, value) = match self.until {
            Until::Rounds(1) => return args,
            Until::Rounds(rounds) => ("--rounds", rounds),
            Until::Time(time) => ("--minutes", time.as_secs() / 60),
        };
        args.extend([name.to_owned(), value.to_string()]);
        args
    }

    /// La orden que la repite.
    fn command(&self) -> String {
        format!("    cargo xtask vt-fuzz {}", self.args().join(" "))
    }
}

/// Los segundos desde 1970, por un millón: una pasada tendría que dar un millón de
/// vueltas por segundo para llegar a las semillas de la siguiente.
fn seed_of_now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |now| now.as_secs().wrapping_mul(1_000_000))
}

/// Da las vueltas de `run` con los núcleos de `new_backend`, y escribe en `out` por
/// cuál va y cómo acaba, para [`watch_long`]. Para en el primer fallo. Devuelve si no
/// hubo ninguno.
pub fn work_long(
    run: &LongRun,
    new_backend: &mut NewBackend,
    out: &mut dyn Write,
) -> io::Result<bool> {
    let started = Instant::now();
    let mut total = FuzzSummary::default();
    let mut seed = Some(run.first_seed);
    while let Some(current) = seed {
        let more = match run.until {
            Until::Rounds(rounds) => total.seeds < rounds,
            Until::Time(time) => total.seeds == 0 || started.elapsed() < time,
        };
        if !more {
            break;
        }
        writeln!(out, "{ROUND}{current}")?;
        out.flush()?;
        match round(current, new_backend) {
            Ok(one) => {
                total.seeds += one.seeds;
                total.ops += one.ops;
                total.compared += one.compared;
                total.skipped_held += one.skipped_held;
            }
            Err(detail) => {
                // En una línea, para que se distinga de lo que diga otro.
                let line = serde_json::to_string(&detail).map_err(io::Error::other)?;
                writeln!(out, "{FAILURE}{line}")?;
                out.flush()?;
                return Ok(false);
            }
        }
        seed = current.checked_add(1);
    }
    writeln!(
        out,
        "{TOTAL}{} vueltas, {} operaciones y {} comparaciones de lo que se ve; otras {} se saltaron porque el programa retenía la pantalla",
        total.seeds, total.ops, total.compared, total.skipped_held
    )?;
    out.flush()?;
    Ok(true)
}

/// Cómo acabó el otro proceso.
#[derive(Debug, PartialEq, Eq)]
enum End {
    /// Dio todas las vueltas; con sus cuentas.
    Finished(String),
    /// Encontró algo, o acabó como no debía; con lo que pasó.
    Failed(String),
}

/// Lanza las vueltas de `run` en el proceso que da `command` y lo vigila. Escribe en
/// `out` cómo acaba y, si es mal, la semilla y la orden que lo repite. Devuelve si
/// todo pasó.
///
/// `command` recibe la pasada que tiene que dar el proceso, que llama a
/// [`work_long`] con su salida normal. Si pasa `silence` sin que empiece otra
/// vuelta, se cierra y cuenta como un fallo.
///
/// Un fallo se repite solo, en otro proceso, antes de decir con qué orden se
/// repite: si no falla sin las vueltas de antes, la orden las pide todas.
pub fn watch_long(
    run: &LongRun,
    command: &mut dyn FnMut(&LongRun) -> Command,
    silence: Duration,
    out: &mut dyn Write,
) -> io::Result<bool> {
    let first = run.first_seed;
    let until = match run.until {
        Until::Rounds(1) => "una vuelta".to_owned(),
        Until::Rounds(rounds) => format!("{rounds} vueltas"),
        Until::Time(time) => format!("{} min", time.as_secs() / 60),
    };
    writeln!(out, "vt-fuzz: {until}, desde la semilla {first}")?;
    let (last, end) = follow(&mut command(run), silence)?;
    let detail = match end {
        End::Finished(total) => {
            writeln!(out, "vt-fuzz: pasa: {total}")?;
            return Ok(true);
        }
        End::Failed(detail) => detail,
    };
    let Some(seed) = last else {
        writeln!(out, "vt-fuzz: FALLA antes de la primera vuelta: {detail}")?;
        return Ok(false);
    };
    let round = seed.saturating_sub(first).saturating_add(1);
    writeln!(
        out,
        "vt-fuzz: falla con la semilla {seed}, en la vuelta {round}:\n{detail}\n"
    )?;
    let mut repeat = LongRun {
        first_seed: seed,
        until: Until::Rounds(1),
    };
    // Si era la primera, ya iba sola.
    if round > 1 {
        match follow(&mut command(&repeat), silence)?.1 {
            End::Failed(again) if again == detail => {
                writeln!(out, "Repetida sola, falla igual.")?;
            }
            End::Failed(again) => {
                writeln!(out, "Repetida sola, falla de otra forma:\n{again}\n")?;
            }
            End::Finished(_) => {
                writeln!(
                    out,
                    "Repetida sola, no falla: depende de lo que hizo el proceso en las vueltas de antes, y hay que repetirlas todas."
                )?;
                repeat = LongRun {
                    first_seed: first,
                    until: Until::Rounds(round),
                };
            }
        }
    }
    writeln!(
        out,
        "Para repetirlo, con este mismo código:\n\n{}",
        repeat.command()
    )?;
    Ok(false)
}

/// Ejecuta `command` hasta que acaba o hasta que pasa `silence` sin decir nada.
/// Devuelve la semilla de la última vuelta que empezó y cómo acabó.
fn follow(command: &mut Command, silence: Duration) -> io::Result<(Option<u64>, End)> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
    let (sender, lines) = mpsc::channel();
    // En otro hilo, para poder dejar de esperar a que diga algo.
    let stdout = child.stdout.take();
    let reader = thread::spawn(move || {
        for line in stdout
            .into_iter()
            .flat_map(|out| BufReader::new(out).split(b'\n'))
        {
            let Ok(line) = line else { break };
            let line = String::from_utf8_lossy(&line).trim_end().to_owned();
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    let mut last = None;
    let mut end = None;
    let mut hung = false;
    loop {
        let wait = if last.is_none() { START } else { silence };
        let line = match lines.recv_timeout(wait) {
            Ok(line) => line,
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                hung = true;
                child.kill()?;
                break;
            }
        };
        if let Some(seed) = line.strip_prefix(ROUND) {
            last = seed.parse().ok().or(last);
        } else if let Some(detail) = line.strip_prefix(FAILURE) {
            end = serde_json::from_str(detail).ok().map(End::Failed);
        } else if let Some(total) = line.strip_prefix(TOTAL) {
            end = Some(End::Finished(total.to_owned()));
        }
    }
    let status = child.wait()?;
    let _ = reader.join();
    let end = if hung {
        End::Failed(format!(
            "lleva {} s sin acabar la vuelta, y se ha cerrado",
            silence.as_secs()
        ))
    } else {
        // Puede acabar mal también después de dar todas las vueltas.
        end.filter(|end| status.success() || matches!(end, End::Failed(_)))
            .unwrap_or_else(|| died(status))
    };
    Ok((last, end))
}

/// El proceso acabó sin decir cómo.
fn died(status: ExitStatus) -> End {
    End::Failed(format!(
        "el proceso acabó sin decir por qué ({status}), como con un error de memoria. Lo que haya dicho el sistema está más arriba"
    ))
}
