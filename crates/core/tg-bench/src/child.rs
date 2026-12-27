//! Los procesos en los que se mide.
//!
//! **Cada pasada de las que se miden es un proceso nuevo** de `tg-bench`, que
//! hace una y dice lo que salió. En un mismo proceso, lo que costaba un
//! benchmark dependía de los que se hubieran ejecutado antes, porque la memoria
//! que pide sale de como ellos la dejaron: en Windows, hasta un 8 % (nota 0004,
//! «Decisiones (2026-12-24), paquete P19», punto 2). Así cuesta lo mismo solo
//! que con los demás, y añadir uno a la lista no mueve las cifras del resto.
//!
//! La pasada pequeña no pasa por aquí: no lanza ningún proceso.

use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::list::Task;
use crate::record::Work;
use crate::{Error, Pick, Result, memory, run, select};

/// Una pasada de un benchmark de los que se miden con el reloj, en un proceso
/// nuevo de `exe`: su trabajo y lo que midió.
pub(crate) fn timed<T: DeserializeOwned>(exe: &Path, name: &str) -> Result<(Work, T)> {
    Talk::with_child(exe, name)?.answer()
}

/// Lo que hace el proceso nuevo: una pasada del benchmark `name`. Contesta por
/// la salida; no es para que lo lance una persona.
#[doc(hidden)]
pub fn child(name: &str) -> Result<()> {
    for bench in select(&[Pick::Name(name.to_owned())])? {
        match bench.task {
            Task::Memory(fill) => memory::child(fill)?,
            Task::Latency(latency) => say(&run::percentiles(latency)?)?,
            Task::Feed(_) | Task::Snapshot(_) => say(&run::timed(bench)?)?,
        }
    }
    Ok(())
}

fn cut(error: io::Error) -> Error {
    Error::new(format!("no se puede hablar con quien mide: {error}"))
}

/// Dice algo a quien mide: una línea de JSON.
pub(crate) fn say(answer: &impl Serialize) -> Result<()> {
    let line = serde_json::to_string(answer).map_err(|error| Error::new(error.to_string()))?;
    writeln!(io::stdout(), "{line}").map_err(cut)
}

/// Espera a que quien mide escriba una línea.
pub(crate) fn wait() -> Result<()> {
    io::stdin()
        .read_line(&mut String::new())
        .map(drop)
        .map_err(cut)
}

/// Un proceso al que se le escriben líneas y del que se leen. Al soltarlo, se
/// para.
pub(crate) struct Talk {
    process: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Talk {
    /// Con un proceso nuevo de `exe`, el binario `tg-bench`, que hace una
    /// pasada del benchmark `name`.
    pub(crate) fn with_child(exe: &Path, name: &str) -> Result<Self> {
        Self::start(Command::new(exe).args(["--child", name]))
    }

    pub(crate) fn start(command: &mut Command) -> Result<Self> {
        let name = command.get_program().to_string_lossy().into_owned();
        let failed = |why: String| Error::new(format!("no se pudo lanzar `{name}`: {why}"));
        let mut process = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|error| failed(error.to_string()))?;
        let pipes = process.stdin.take().zip(process.stdout.take());
        let (input, output) = pipes.ok_or_else(|| failed("no tiene tuberías".to_owned()))?;
        Ok(Self {
            process,
            input,
            output: BufReader::new(output),
        })
    }

    pub(crate) fn id(&self) -> u32 {
        self.process.id()
    }

    pub(crate) fn read(&mut self) -> Result<String> {
        let mut line = String::new();
        match self.output.read_line(&mut line) {
            Ok(0) => Err(Error::new("el proceso acabó sin contestar")),
            Ok(_) => Ok(line.trim().to_owned()),
            Err(error) => Err(Error::new(format!("no se puede leer del proceso: {error}"))),
        }
    }

    pub(crate) fn write(&mut self, line: &str) -> Result<()> {
        writeln!(self.input, "{line}")
            .and_then(|()| self.input.flush())
            .map_err(|error| Error::new(format!("no se puede escribir al proceso: {error}")))
    }

    /// Lo que el otro lado dice con [`say`]. Si algo falla allí, en su lugar
    /// dice qué ha fallado, y ese es el error.
    pub(crate) fn answer<T: DeserializeOwned>(&mut self) -> Result<T> {
        let line = self.read()?;
        serde_json::from_str(&line).map_err(|_| Error::new(line))
    }
}

impl Drop for Talk {
    fn drop(&mut self) {
        // Si ya había acabado, no hay nada que parar.
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}
