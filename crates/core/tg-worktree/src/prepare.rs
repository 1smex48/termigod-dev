//! La orden que prepara un worktree, como `npm install`. La escribe el usuario.

use std::ffi::OsString;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use tg_pty::Program;

/// Lo que se le deja a la orden de preparación.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrepareLimits {
    /// Cuánto puede tardar.
    pub time: Duration,
    /// Cuántos bytes puede escribir. Es para no llenar el disco.
    pub output: u64,
}

impl Default for PrepareLimits {
    /// Media hora, porque puede compilar algo entero, y 256 MiB.
    fn default() -> Self {
        Self {
            time: Duration::from_secs(30 * 60),
            output: 256 * 1024 * 1024,
        }
    }
}

/// Cómo ha ido la orden de preparación.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    /// Cómo acabó.
    pub end: PrepareEnd,
    /// Lo último que escribió, 64 KiB como mucho, por sus dos salidas. Tal cual: puede llevar
    /// secuencias de escape.
    pub output: String,
}

/// Cómo acabó la orden. Su texto es una frase para una persona.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrepareEnd {
    /// Bien.
    Done,
    /// Con un código que no es cero, o sin él si la mató una señal.
    Failed(Option<i32>),
    /// Se acabó el plazo, que era este.
    TimedOut(Duration),
    /// Escribió más de estos bytes.
    TooMuchOutput(u64),
    /// La paró el usuario.
    Stopped,
    /// No se pudo ejecutar, y qué ha dicho el sistema.
    Broken(String),
}

impl fmt::Display for PrepareEnd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Done => f.write_str("la orden de preparación ha acabado bien"),
            Self::Failed(Some(code)) => {
                write!(f, "la orden de preparación ha acabado con el código {code}")
            }
            Self::Failed(None) => f.write_str("algo ha matado a la orden de preparación"),
            Self::TimedOut(time) => {
                let time = time.as_secs();
                write!(f, "la orden de preparación no ha acabado en {time} s")
            }
            Self::TooMuchOutput(max) => {
                write!(f, "la orden de preparación ha escrito más de {max} bytes")
            }
            Self::Stopped => f.write_str("se ha parado la orden de preparación"),
            Self::Broken(why) => write!(f, "no se pudo ejecutar la orden de preparación: {why}"),
        }
    }
}

/// Las variables con las que git habla de un repositorio concreto: las que dice `git rev-parse
/// --local-env-vars`. Si la app se abrió desde un gancho, un `git` de la orden iría a otro.
const OF_A_REPOSITORY: [&str; 15] = [
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_CONFIG",
    "GIT_CONFIG_COUNT",
    "GIT_CONFIG_PARAMETERS",
    "GIT_DIR",
    "GIT_GRAFT_FILE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_OBJECT_DIRECTORY",
    "GIT_PREFIX",
    "GIT_REPLACE_REF_BASE",
    "GIT_SHALLOW_FILE",
    "GIT_WORK_TREE",
];

/// El entorno de la orden.
pub(crate) fn environment(mut env: Vec<(OsString, OsString)>) -> Vec<(OsString, OsString)> {
    env.retain(|(name, _)| {
        let mut gone = OF_A_REPOSITORY.iter();
        !gone.any(|gone| name.eq_ignore_ascii_case(gone))
    });
    // Sin esto, `cmd` busca los programas primero en la carpeta en la que está: un `npm.cmd`
    // del repositorio ganaría al de verdad.
    env.push(("NoDefaultCurrentDirectoryInExePath".into(), "1".into()));
    env
}

/// Ejecuta `order` en `dir`, sin nada en la entrada. Cuando vuelve, ni ella ni lo que haya
/// lanzado siguen en marcha.
pub(crate) fn run(
    order: &str,
    dir: &Path,
    env: &[(OsString, OsString)],
    limits: PrepareLimits,
    stop: &AtomicBool,
) -> Prepared {
    match try_run(order, dir, env, limits, stop) {
        Ok(prepared) => prepared,
        Err(error) => Prepared {
            end: PrepareEnd::Broken(error.to_string()),
            output: String::new(),
        },
    }
}

fn try_run(
    order: &str,
    dir: &Path,
    env: &[(OsString, OsString)],
    limits: PrepareLimits,
    stop: &AtomicBool,
) -> io::Result<Prepared> {
    if stop.load(Ordering::Relaxed) {
        return Ok(Prepared {
            end: PrepareEnd::Stopped,
            output: String::new(),
        });
    }
    // A un archivo y no a una tubería, por lo que dice `tg-git` en `src/run.rs`.
    let (output, said) = unnamed_file(dir)?;
    let mut command = shell(order, env)?;
    command
        .current_dir(dir)
        .env_clear()
        .envs(env.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::null())
        .stdout(output.try_clone()?)
        .stderr(output);
    let start = Instant::now();
    let mut program = Program::spawn(command)?;
    let end = loop {
        if let Some(status) = program.try_wait()? {
            break match status.code() {
                Some(0) => PrepareEnd::Done,
                code => PrepareEnd::Failed(code),
            };
        }
        if stop.load(Ordering::Relaxed) {
            break PrepareEnd::Stopped;
        }
        if start.elapsed() >= limits.time {
            break PrepareEnd::TimedOut(limits.time);
        }
        if said.metadata()?.len() > limits.output {
            break PrepareEnd::TooMuchOutput(limits.output);
        }
        thread::sleep(Duration::from_millis(20));
    };
    program.kill();
    Ok(Prepared {
        end,
        output: last_of(said)?,
    })
}

/// El shell del sistema, con la orden tal como la escribió el usuario.
#[cfg(windows)]
fn shell(order: &str, env: &[(OsString, OsString)]) -> io::Result<Command> {
    use std::os::windows::process::CommandExt;
    // Con la ruta entera: solo por el nombre, la biblioteca estándar lo busca antes en el `PATH`
    // de la orden, y ahí puede haber otro.
    let mut windows = env.iter().rev();
    let windows = windows.find(|(name, _)| name.eq_ignore_ascii_case("SystemRoot"));
    let (_, windows) = windows
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "falta la variable `SystemRoot`"))?;
    let mut command = Command::new(Path::new(windows).join(r"System32\cmd.exe"));
    // `chcp` es para que lo que escriban los programas de Windows sea UTF-8; lo que escriba el
    // propio `cmd`, como un `echo`, no cambia. Con `/s`, `cmd`
    // quita la primera comilla y la última, y lo de dentro no se toca. Y solo lee una línea.
    let order = order.lines().filter(|line| !line.trim().is_empty());
    let order = order.collect::<Vec<_>>().join(" & ");
    command.raw_arg(format!("/d /s /c \"chcp 65001 >nul & {order}\""));
    Ok(command)
}

/// El shell del sistema, con la orden tal como la escribió el usuario.
#[cfg(unix)]
fn shell(order: &str, _: &[(OsString, OsString)]) -> io::Result<Command> {
    let mut command = Command::new("/bin/sh");
    command.arg("-c").arg(order);
    Ok(command)
}

/// Un archivo que ya no está en ninguna carpeta, abierto para escribir y para leer: puede
/// llevar cualquier cosa del usuario, y no queda aunque la app muera.
///
/// Va al lado de `dir`, que es solo de quien la está creando: nadie más usa ese nombre.
fn unnamed_file(dir: &Path) -> io::Result<(File, File)> {
    let path = dir.with_extension("salida");
    // Puede quedar uno de una vez que la app murera justo aquí.
    let _ = fs::remove_file(&path);
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let writer = options.open(&path)?;
    let reader = File::open(&path);
    fs::remove_file(&path)?;
    Ok((writer, reader?))
}

/// Lo último que hay.
fn last_of(mut file: File) -> io::Result<String> {
    const MAX: u64 = 64 * 1024;
    let length = file.metadata()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(MAX)))?;
    let mut bytes = Vec::new();
    file.take(MAX).read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_entorno_pierde_lo_que_habla_de_otro_repositorio() {
        let given = [
            "GIT_DIR",
            "git_work_tree",
            "GIT_INDEX_FILE",
            "GIT_SSH_COMMAND",
            "GIT_EDITOR",
            "PATH",
        ];
        let env = environment(given.map(|name| (name.into(), "x".into())).to_vec());
        let names: Vec<_> = env.iter().map(|(name, _)| name.to_str().unwrap()).collect();
        let expected = [
            "GIT_SSH_COMMAND",
            "GIT_EDITOR",
            "PATH",
            "NoDefaultCurrentDirectoryInExePath",
        ];
        assert_eq!(names, expected);
    }
}
