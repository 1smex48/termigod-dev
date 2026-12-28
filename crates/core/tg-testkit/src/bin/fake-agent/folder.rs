//! Lo que hace en su carpeta: crear, cambiar y borrar archivos, y guardarlos en un commit.
//!
//! Nada de esto sale de la carpeta actual. Que un nombre no lleve `..` ni sea una ruta absoluta
//! lo mira quien lee el guion; aquí se mira además adónde llevan los enlaces y, en Windows, los
//! nombres cortos.

use std::env;
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Con qué configuración va git, por encima de la del repositorio.
const SETTINGS: [&str; 7] = [
    // Lo que el usuario tenga en `~/.config/git`, que git lee aunque se le quite su
    // configuración.
    "core.excludesFile=",
    "core.attributesFile=",
    // Ni ganchos, ni nada que se quede trabajando en el repositorio después del commit.
    "core.hooksPath=/dev/null",
    "core.fsmonitor=false",
    "maintenance.auto=false",
    "gc.auto=0",
    // Solo cuenta en Windows: el worktree de un test puede tener una ruta larga.
    "core.longpaths=true",
];

/// El entorno de git. Con el autor y la fecha fijos, el mismo cambio sobre el mismo commit da
/// siempre el mismo identificador.
const ENVIRONMENT: [(&str, &str); 13] = [
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_CONFIG_GLOBAL", "/dev/null"),
    ("GIT_ATTR_NOSYSTEM", "1"),
    // El repositorio de esta carpeta, y no uno en el que esté metida. Vale para un worktree.
    ("GIT_DIR", ".git"),
    ("GIT_WORK_TREE", "."),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GIT_AUTHOR_NAME", "fake-agent"),
    ("GIT_AUTHOR_EMAIL", "fake-agent@example.com"),
    ("GIT_AUTHOR_DATE", "2026-01-01T00:00:00+0000"),
    ("GIT_COMMITTER_NAME", "fake-agent"),
    ("GIT_COMMITTER_EMAIL", "fake-agent@example.com"),
    ("GIT_COMMITTER_DATE", "2026-01-01T00:00:00+0000"),
    // Lo que dice al fallar es lo mismo en todas partes, y se puede buscar por su texto.
    ("LC_ALL", "C"),
];

/// Crea ese archivo, donde no puede haber nada.
pub fn create(name: &str, bytes: &[u8]) -> io::Result<()> {
    File::create_new(place(name)?)?.write_all(bytes)
}

/// Deja ese archivo, que ya tiene que estar, con esos bytes y nada más. Si es un enlace, cambia
/// lo que hay al otro lado, que también tiene que estar en la carpeta.
pub fn change(name: &str, bytes: &[u8]) -> io::Result<()> {
    let here = here()?;
    let file = inside(&here, &here.join(name))?;
    let mut options = OpenOptions::new();
    let mut file = options.write(true).truncate(true).open(file)?;
    file.write_all(bytes)
}

/// Borra ese archivo. Si es un enlace, el enlace.
pub fn delete(name: &str) -> io::Result<()> {
    let file = place(name)?;
    // De un enlace da igual adónde lleve. De lo demás se mira cómo se llama de verdad.
    if !file.is_symlink() {
        inside(&here()?, &file)?;
    }
    fs::remove_file(file)
}

/// Guarda en un commit todo lo que haya cambiado en la carpeta, y da su identificador.
pub fn commit(message: &[u8]) -> io::Result<String> {
    git(&["add", "--all"], b"")?;
    git(&["commit", "--no-gpg-sign", "--file=-"], message)?;
    let id = git(&["rev-parse", "HEAD"], b"")?;
    Ok(id.trim_end().to_owned())
}

/// La carpeta actual, sin enlaces por el camino.
fn here() -> io::Result<PathBuf> {
    env::current_dir()?.canonicalize()
}

/// Dónde va ese archivo, esté o no. Su carpeta tiene que estar, y dentro de la actual.
fn place(name: &str) -> io::Result<PathBuf> {
    let here = here()?;
    let path = here.join(name);
    let (Some(folder), Some(file)) = (path.parent(), path.file_name()) else {
        return Err(outside());
    };
    Ok(inside(&here, folder)?.join(file))
}

/// Esa ruta sin enlaces, si no sale de `here` y nada en ella empieza por un punto: a `.git` se
/// llega también por un enlace y, en Windows, por `GIT~1`.
fn inside(here: &Path, path: &Path) -> io::Result<PathBuf> {
    let real = path.canonicalize()?;
    let below = real.strip_prefix(here).map_err(|_| outside())?;
    let is_hidden = |part: &OsStr| part.as_encoded_bytes().starts_with(b".");
    if below.iter().any(is_hidden) {
        return Err(io::Error::other("lleva a algo que empieza por un punto"));
    }
    Ok(real)
}

fn outside() -> io::Error {
    io::Error::other("está fuera de la carpeta actual")
}

/// Ejecuta el git que haya en el `PATH`, con eso por la entrada, y da lo que dice. Nada de lo
/// que escribe sale por el terminal.
fn git(args: &[&str], input: &[u8]) -> io::Result<String> {
    let failed = |error: io::Error| io::Error::new(error.kind(), format!("git: {error}"));
    let mut command = Command::new("git");
    // Ni otro repositorio, ni otra configuración, ni un archivo en el que apuntar lo que hace.
    for (name, _) in env::vars_os() {
        let start = name.as_encoded_bytes().get(..4).unwrap_or_default();
        if start.eq_ignore_ascii_case(b"GIT_") {
            command.env_remove(name);
        }
    }
    // En algunos sistemas manda más que `LC_ALL`.
    command.env_remove("LANGUAGE");
    let mut child = command
        .args(SETTINGS.iter().flat_map(|setting| ["-c", setting]))
        .args(args)
        .envs(ENVIRONMENT)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    if let Some(mut stdin) = child.stdin.take() {
        // Si acaba sin leerlo, lo que cuenta es lo que diga.
        let _ = stdin.write_all(input);
    }
    let output = child.wait_with_output().map_err(failed)?;
    let said = String::from_utf8_lossy(&output.stdout);
    if output.status.success() {
        return Ok(said.into_owned());
    }
    let errors = String::from_utf8_lossy(&output.stderr);
    let (args, status) = (args.join(" "), output.status);
    Err(io::Error::other(format!(
        "git {args}: {status}: {errors}{said}"
    )))
}
