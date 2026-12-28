//! Lanzar git, esperar a que acabe y leer lo que dice.
//!
//! Lo que escribe va a dos archivos sin nombre y no a dos tuberías. Con tuberías hacen
//! falta dos hilos que lean, y un hilo leyendo no se puede parar: si git acaba y deja a
//! otro programa con la salida abierta, se queda esperando mientras ese viva. Un archivo
//! se lee cuando git ha acabado, y no espera a nadie.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::ExitStatus;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use tg_pty::{CommandSpec, Program, ProgramSpec};

use crate::{Error, ErrorKind, Limits, Result};

/// Lo más que se tarda en ver que ha acabado. Al principio se mira más a menudo.
const PAUSE: Duration = Duration::from_millis(10);

/// Lo que ha dicho git, y cómo ha acabado.
pub(crate) struct Output {
    status: ExitStatus,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

impl Output {
    /// Lo que contesta, si todo ha ido bien.
    pub(crate) fn success(self, dir: &Path) -> Result<Vec<u8>> {
        if self.status.success() {
            Ok(self.stdout)
        } else {
            Err(Error::refused(dir, &self.stderr))
        }
    }

    /// Lo mismo, y un error si git se ha saltado algo: avisa, sigue con lo demás y acaba
    /// bien.
    pub(crate) fn complete(self, dir: &Path) -> Result<Vec<u8>> {
        let skipped = Error::incomplete(&self.stderr);
        let answer = self.success(dir)?;
        skipped.map_or(Ok(answer), Err)
    }

    /// Lo mismo, con `None` si acaba con un 1, que en algunas órdenes es que no hay nada
    /// que decir.
    pub(crate) fn success_or_nothing(self, dir: &Path) -> Result<Option<Vec<u8>>> {
        if self.status.code() == Some(1) {
            return Ok(None);
        }
        self.success(dir).map(Some)
    }

    /// Con qué código ha acabado, si no lo ha matado nadie.
    pub(crate) fn code(&self) -> Option<i32> {
        self.status.code()
    }

    /// Lo que contesta, haya acabado como haya acabado.
    pub(crate) fn answer(&self) -> &[u8] {
        &self.stdout
    }

    /// Lo que dice por la salida de errores.
    pub(crate) fn errors(&self) -> &[u8] {
        &self.stderr
    }
}

/// El número del siguiente archivo temporal.
pub(crate) static NEXT: AtomicU32 = AtomicU32::new(0);

/// Un archivo sin nombre con esos bytes, para la entrada de git.
pub(crate) fn input(bytes: &[u8]) -> io::Result<File> {
    let (mut writer, reader) = unnamed_file(&std::env::temp_dir(), &NEXT)?;
    writer.write_all(bytes)?;
    Ok(reader)
}

/// Ejecuta `command` en `dir` y con `env`, con `input` en la entrada, o sin nada, hasta que acabe
/// o hasta que alguien ponga `stop`. Cuando vuelve, ni él ni lo que haya lanzado siguen en marcha.
pub(crate) fn run(
    command: CommandSpec,
    env: Vec<(OsString, OsString)>,
    dir: &Path,
    limits: Limits,
    input: Option<File>,
    stop: Option<&AtomicBool>,
) -> Result<Output> {
    let failed = |what: &str| {
        let what = what.to_owned();
        move |error: io::Error| Error::new(ErrorKind::Failed, format!("no se pudo {what}: {error}"))
    };
    let temporary = "guardar lo que dice git en un archivo temporal";
    let file = || unnamed_file(&std::env::temp_dir(), &NEXT).map_err(failed(temporary));
    let ((stdout, said), (stderr, errors)) = (file()?, file()?);
    let spec = ProgramSpec {
        command,
        cwd: dir.to_owned(),
        env,
        stdin: input.map(Into::into),
        stdout: Some(stdout.into()),
        stderr: Some(stderr.into()),
    };

    let start = Instant::now();
    let mut program = Program::spawn(spec).map_err(|error| not_started(dir, &error))?;
    let mut pause = Duration::from_millis(1);
    let status = loop {
        let status = program.try_wait().map_err(failed("esperar a git"))?;
        // Para no llenar el disco. Lo que se lee después tiene su propio tope.
        for file in [&said, &errors] {
            if file.metadata().map_err(failed(temporary))?.len() > limits.output {
                return Err(too_much(limits.output));
            }
        }
        if let Some(status) = status {
            break status;
        }
        if stop.is_some_and(|stop| stop.load(Ordering::Relaxed)) {
            return Err(Error::new(ErrorKind::Stopped, "se ha parado"));
        }
        if start.elapsed() >= limits.time {
            let message = format!("git no ha contestado en {} s", limits.time.as_secs());
            return Err(Error::new(ErrorKind::TimedOut, message));
        }
        thread::sleep(pause);
        pause = PAUSE.min(pause * 2);
    };
    let read = |file| read_up_to(file, limits.output).map_err(failed(temporary));
    let (stdout, stderr) = (read(said)?, read(errors)?);
    let (Some(stdout), Some(stderr)) = (stdout, stderr) else {
        return Err(too_much(limits.output));
    };
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

/// Todo lo que hay, o `None` si pasa de `limit`. En Linux y macOS puede quedar alguien
/// escribiendo, así que no basta con haber mirado antes cuánto ocupa.
fn read_up_to(from: impl Read, limit: u64) -> io::Result<Option<Vec<u8>>> {
    let mut bytes = Vec::new();
    from.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    Ok((bytes.len() as u64 <= limit).then_some(bytes))
}

pub(crate) fn too_much(limit: u64) -> Error {
    let message = format!("git ha contestado más de {}", size(limit));
    Error::new(ErrorKind::TooMuchOutput, message)
}

fn not_started(dir: &Path, error: &io::Error) -> Error {
    /// Lo que contesta Windows si la carpeta pasa de 258 caracteres: «el nombre del
    /// directorio no es válido». Que existe ya se ha mirado.
    const ERROR_DIRECTORY: i32 = 267;
    let message = if cfg!(windows) && error.raw_os_error() == Some(ERROR_DIRECTORY) {
        let dir = dir.display();
        format!("la ruta «{dir}» es demasiado larga para ejecutar git en ella")
    } else {
        format!("no se pudo ejecutar git: {error}")
    };
    Error::new(ErrorKind::Failed, message)
}

fn size(bytes: u64) -> String {
    const KIB: u64 = 1024;
    match bytes {
        0..KIB => format!("{bytes} bytes"),
        KIB..0x10_0000 => format!("{} KiB", bytes / KIB),
        _ => format!("{} MiB", bytes / (KIB * KIB)),
    }
}

/// Un archivo temporal que ya no está en `folder` ni en ninguna otra carpeta: desaparece con
/// quien lo tenga abierto, también si la app muere de golpe. Lleva nombres de archivos del
/// usuario, así que no lo puede leer nadie más.
///
/// Está abierto dos veces, para escribir y para leer: así leer no le mueve el sitio a quien
/// siga escribiendo.
fn unnamed_file(folder: &Path, next: &AtomicU32) -> io::Result<(File, File)> {
    let process = std::process::id();
    loop {
        let number = next.fetch_add(1, Ordering::Relaxed);
        let path = folder.join(format!("termigod-git-{process}-{number}"));
        let mut options = File::options();
        // Uno que ya esté, o un enlace que haya puesto otro, no vale.
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        match options.open(&path) {
            Ok(writer) => {
                let reader = File::open(&path);
                fs::remove_file(&path)?;
                return Ok((writer, reader?));
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_archivo_temporal_no_tiene_nombre_ni_pisa_a_otro() {
        let folder = std::env::temp_dir();
        let folder = folder.join(format!("tg-git-archivos-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        // Uno que ya estaba con el primer nombre que toca.
        let old = folder.join(format!("termigod-git-{}-0", std::process::id()));
        fs::write(&old, "de otro").unwrap();
        let (mut writer, reader) = unnamed_file(&folder, &AtomicU32::new(0)).unwrap();
        writer.write_all(b"hola").unwrap();
        let left: Vec<_> = fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        let text = fs::read(&old).unwrap();
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(left, [old]);
        assert_eq!(text, b"de otro");
        assert_eq!(io::read_to_string(reader).unwrap(), "hola");
    }

    /// Quien siga escribiendo cuando se lee no pierde el sitio, y no se le sigue sin fin.
    #[test]
    fn se_lee_hasta_el_tope() {
        let file = || unnamed_file(&std::env::temp_dir(), &NEXT).unwrap();
        let (mut writer, reader) = file();
        writer.write_all(b"uno").unwrap();
        let mut start = [0; 3];
        (&reader).read_exact(&mut start).unwrap();
        writer.write_all(b"dos").unwrap();
        assert_eq!(read_up_to(reader, 3).unwrap().unwrap(), b"dos");
        for (limit, expected, left) in [
            (5, None, "s"),
            (6, None, ""),
            (7, Some("unodoss"), ""),
            (u64::MAX, Some("unodoss"), ""),
        ] {
            let mut from = &b"unodoss"[..];
            let read = read_up_to(&mut from, limit).unwrap();
            assert_eq!(read.as_deref(), expected.map(str::as_bytes), "{limit}");
            assert_eq!(from, left.as_bytes(), "{limit}");
        }
    }

    #[test]
    fn los_tamanos_se_dicen_en_su_unidad() {
        let sizes = [500, 1024, 64 * 1024, 1024 * 1024, 16 * 1024 * 1024];
        let expected = ["500 bytes", "1 KiB", "64 KiB", "1 MiB", "16 MiB"];
        assert_eq!(sizes.map(size), expected);
    }
}
