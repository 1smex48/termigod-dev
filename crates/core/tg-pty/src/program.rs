//! Un programa sin terminal: lo que se lanza para preguntarle algo, como git.
//!
//! No es un pseudoterminal. Está en este crate porque matar un programa con todo lo
//! que haya lanzado pide lo mismo que ya hace para un terminal: un job en Windows y
//! una sesión propia en Linux y macOS (nota 0018, punto 2).

use std::ffi::OsString;
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::process::ExitStatus;
use std::thread;
use std::time::{Duration, Instant};

use crate::CommandSpec;
#[cfg(unix)]
use crate::unix::program::Tree;
#[cfg(windows)]
use crate::windows::program::Tree;

/// Lo que se espera a que muera lo que se mata. De sobra: solo tarda más lo que está
/// parado dentro del sistema, por ejemplo leyendo de un disco de red que no contesta,
/// y a ese no se le puede matar hasta que vuelva.
const DYING: Duration = Duration::from_secs(2);

/// La entrada o una salida de un programa: un `File`, un `PipeReader` o un
/// `PipeWriter`, con `into()`.
#[cfg(unix)]
pub type Stream = std::os::fd::OwnedFd;

/// La entrada o una salida de un programa: un `File`, un `PipeReader` o un
/// `PipeWriter`, con `into()`.
#[cfg(windows)]
pub type Stream = std::os::windows::io::OwnedHandle;

/// Todo lo que hace falta para lanzar un programa sin terminal.
///
/// No es un `std::process::Command` porque en Windows el programa tiene que nacer ya
/// dentro de su job. La biblioteca estándar no sabe hacerlo todavía, y de un `Command`
/// no se puede sacar todo lo que lleva (nota 0003, «Decisiones (2026-12-27), un
/// programa sin terminal también nace dentro del job»).
///
/// Su `Debug`, como el de [`SpawnSpec`](crate::SpawnSpec), no enseña los valores del
/// entorno, solo los nombres.
pub struct ProgramSpec {
    /// El programa.
    pub command: CommandSpec,
    /// Su carpeta actual, con la ruta completa, como en
    /// [`SpawnSpec::cwd`](crate::SpawnSpec::cwd).
    pub cwd: PathBuf,
    /// Su entorno completo, como en [`SpawnSpec::env`](crate::SpawnSpec::env).
    pub env: Vec<(OsString, OsString)>,
    /// De dónde lee. `None` es de ningún sitio: se le acaba nada más empezar.
    pub stdin: Option<Stream>,
    /// Adónde escribe. `None` es a ningún sitio.
    pub stdout: Option<Stream>,
    /// Adónde escribe sus errores. `None` es a ningún sitio.
    pub stderr: Option<Stream>,
}

impl fmt::Debug for ProgramSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<_> = self.env.iter().map(|(name, _)| name).collect();
        f.debug_struct("ProgramSpec")
            .field("command", &self.command)
            .field("cwd", &self.cwd)
            .field("env", &names)
            .field("stdin", &self.stdin)
            .field("stdout", &self.stdout)
            .field("stderr", &self.stderr)
            .finish()
    }
}

/// Un programa sin terminal ni ventana, con todo lo que lance.
///
/// Nada de lo suyo le sobrevive: al acabar, al matarlo y al soltarlo mueren también
/// los programas que haya dejado en marcha. Lo que se escapa en Linux y macOS es lo
/// que, cuando el programa acaba solo, está ya en otro grupo de procesos, y lo que
/// pidió su propia sesión y se quedó sin padre. En Windows no se escapa nada, tampoco
/// si a este proceso lo matan, aunque sea justo mientras lo lanza.
///
/// ```no_run
/// use tg_pty::{CommandSpec, Program, ProgramSpec};
///
/// let mut program = Program::spawn(ProgramSpec {
///     command: CommandSpec::Args {
///         program: "/usr/bin/git".into(),
///         args: vec!["version".into()],
///     },
///     cwd: "/".into(),
///     env: std::env::vars_os().collect(),
///     stdin: None,
///     stdout: Some(std::fs::File::create("/tmp/version")?.into()),
///     stderr: None,
/// })?;
/// while program.try_wait()?.is_none() {
///     std::thread::sleep(std::time::Duration::from_millis(5));
/// }
/// # Ok::<_, std::io::Error>(())
/// ```
pub struct Program(Tree);

impl Program {
    /// Lo lanza. De lo que tenga abierto este proceso recibe solo su entrada y sus
    /// salidas.
    ///
    /// Si el sistema no quiere, el error es el suyo, con su número. Si lo que no vale
    /// es lo que se pide, es [`InvalidInput`](io::ErrorKind::InvalidInput).
    pub fn spawn(spec: ProgramSpec) -> io::Result<Self> {
        Ok(Self(Tree::spawn(spec)?))
    }

    /// Cómo acabó, si ha acabado. No espera.
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.0.try_wait()
    }

    /// Lo mata, con todo lo que haya lanzado, y espera a que acabe, dos segundos
    /// como mucho. Si ya había acabado no hace nada.
    pub fn kill(&mut self) {
        let start = Instant::now();
        // Si no se puede saber, no hay nada que esperar.
        while let Ok(None) = self.0.try_wait() {
            // En cada vuelta, por si la anterior falló o nació otro.
            self.0.kill();
            if start.elapsed() > DYING {
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Los errores de este crate hablan de un pseudoterminal, y aquí no hay ninguno.
pub(crate) fn into_io(error: crate::Error) -> io::Error {
    match error.os_error() {
        Some(code) => io::Error::from_raw_os_error(code),
        None => io::Error::new(io::ErrorKind::InvalidInput, error.detail()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn al_mostrarlo_no_salen_los_valores_del_entorno() {
        let spec = ProgramSpec {
            command: CommandSpec::Args {
                program: "p".into(),
                args: vec!["a".into()],
            },
            cwd: "c".into(),
            env: vec![("CLAVE_DE_API".into(), "secreto".into())],
            stdin: None,
            stdout: None,
            stderr: None,
        };
        let text = format!("{spec:?} {spec:#?}");
        assert!(text.contains("CLAVE_DE_API"), "{text}");
        assert!(!text.contains("secreto"), "{text}");
    }
}
