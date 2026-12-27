//! Las capturas de sesiones reales de Claude Code que dejó el prototipo S4
//! en `spikes/s4-conpty/capturas/`, fuera de git (nota 0004, «Decisiones
//! (2026-12-18)», punto 1).
//!
//! De una captura no se sabe qué tiene que salir, así que se comprueba que
//! salga siempre lo mismo: el fotograma final, las respuestas y los eventos,
//! dando los bytes de una vez, en trozos desiguales y de uno en uno; y que el
//! backend cumple con ella la regla «`snapshot` refleja todo lo alimentado».
//!
//! # Nada de lo que hay dentro sale de aquí
//!
//! Una captura puede llevar datos de la cuenta del usuario. Un fallo dice el
//! archivo, cómo se le dieron los bytes, el trozo y qué parte es otra (una
//! fila, el título, las respuestas), y nada de su contenido. Tampoco lo que
//! diga el backend: el texto de sus errores y el de sus pánicos podrían
//! llevarlo, y de un pánico solo se dice el archivo y la línea del código. Lo
//! que escriba por su cuenta una biblioteca nativa no se puede callar desde
//! aquí; libghostty-vt no escribe nada si no se le pide
//! (`GHOSTTY_SYS_OPT_LOG`, en su `sys.h`).

use std::cell::{Cell, RefCell};
use std::fmt;
use std::fs;
use std::io::ErrorKind;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::Once;

use tg_vt::contract::snapshot_reflects_script;
use tg_vt::{Frame, GridSize, SnapshotKind, TermEvent, TerminalBackend};

use crate::show::show_path;

/// Las columnas y las filas con las que se grabaron.
const SIZE: (u16, u16) = (120, 30);

/// La carpeta en la que S4 dejó sus doce capturas. No está en git.
pub fn default_captures_dir() -> PathBuf {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    // `crates/core/tg-testkit`.
    let root = crate_dir.ancestors().nth(3).unwrap_or(crate_dir);
    root.join("spikes").join("s4-conpty").join("capturas")
}

/// Las capturas que pasaron.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapturesSummary {
    /// Cuántas.
    pub files: usize,
    /// Cuántos bytes suman.
    pub bytes: usize,
}

/// Lo que falló al pasar las capturas, sin nada de su contenido.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturesFailure {
    /// Un mensaje por captura que falla, o por qué no se puede leer la
    /// carpeta.
    pub problems: Vec<String>,
}

impl fmt::Display for CapturesFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} problemas:", self.problems.len())?;
        for problem in &self.problems {
            write!(f, "\n- {problem}")?;
        }
        Ok(())
    }
}

impl std::error::Error for CapturesFailure {}

/// Pasa cada captura de `dir` (los archivos `.bin`) por backends que crea
/// `new_backend`. `Ok(None)` si la carpeta no está o no tiene ninguna: no se
/// ejecutó nada, y quien llama decide si eso es un fallo.
pub fn verify_captures<F>(
    dir: &Path,
    new_backend: &mut F,
) -> Result<Option<CapturesSummary>, CapturesFailure>
where
    F: FnMut(GridSize) -> tg_vt::Result<Box<dyn TerminalBackend>> + ?Sized,
{
    let files = list(dir, "bin").map_err(|problem| CapturesFailure {
        problems: vec![problem],
    })?;
    if files.is_empty() {
        return Ok(None);
    }
    let mut summary = CapturesSummary {
        files: files.len(),
        bytes: 0,
    };
    let mut problems = Vec::new();
    for file in &files {
        let result = quietly(|| verify_capture(file, new_backend));
        match result.unwrap_or_else(|place| Err(format!("el backend entró en pánico en {place}")))
        {
            Ok(bytes) => summary.bytes += bytes,
            Err(problem) => {
                let name = show_path(Path::new(file.file_name().unwrap_or_default()));
                problems.push(format!("captura «{name}»: {problem}"));
            }
        }
    }
    if problems.is_empty() {
        Ok(Some(summary))
    } else {
        Err(CapturesFailure { problems })
    }
}

/// Lo que hay en `dir` con esa extensión, en orden. Nada si la carpeta no está.
pub(crate) fn list(dir: &Path, extension: &str) -> Result<Vec<PathBuf>, String> {
    let unreadable = |error| format!("no se puede leer {}: {error}", show_path(dir));
    let entries = match fs::read_dir(dir) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries.map_err(unreadable)?,
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry.map_err(unreadable)?.path();
        if path.extension().is_some_and(|found| found == extension) {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

/// Pasa una captura. Devuelve cuántos bytes tiene, o qué falla.
fn verify_capture<F>(file: &Path, new_backend: &mut F) -> Result<usize, String>
where
    F: FnMut(GridSize) -> tg_vt::Result<Box<dyn TerminalBackend>> + ?Sized,
{
    let bytes = fs::read(file).map_err(|_| "no se pudo leer".to_owned())?;
    if bytes.is_empty() {
        return Err("está vacía".to_owned());
    }
    let size = GridSize::new(SIZE.0, SIZE.1).map_err(|error| error.to_string())?;

    let whole = play(new_backend(size), &[&bytes], false)?;
    let single: Vec<&[u8]> = bytes.chunks(1).collect();
    for (how, chunks) in [
        ("en trozos desiguales", uneven_chunks(&bytes)),
        ("byte a byte", single),
    ] {
        let stepped = play(new_backend(size), &chunks, true)
            .map_err(|problem| format!("{how}, {problem}"))?;
        if let Some(what) = difference(&whole.frame, &stepped.frame) {
            return Err(format!("{how} el fotograma es otro: {what}"));
        }
        if whole.replies != stepped.replies {
            return Err(format!("{how} salen otras respuestas"));
        }
        if whole.events != stepped.events {
            return Err(format!("{how} salen otros eventos"));
        }
    }

    // Ocho trozos: lo que cuesta el contrato crece con el cuadrado.
    let eighths: Vec<&[u8]> = bytes.chunks(bytes.len().div_ceil(8)).collect();
    snapshot_reflects_script(new_backend, size, &eighths)
        .map_err(|violation| format!("incumple «{}»", violation.rule()))?;
    Ok(bytes.len())
}

/// Lo que dejó una captura.
struct Played {
    frame: Frame,
    replies: Vec<u8>,
    events: Vec<TermEvent>,
}

/// Da `chunks` a un backend recién creado. Con `frames`, pide un fotograma
/// tras cada trozo y comprueba que sumados dan el completo del final.
fn play(
    backend: tg_vt::Result<Box<dyn TerminalBackend>>,
    chunks: &[&[u8]],
    frames: bool,
) -> Result<Played, String> {
    let mut backend = backend.map_err(|_| "no se pudo crear el backend".to_owned())?;
    let mut replies = Vec::new();
    let mut events = Vec::new();
    let mut screen: Option<Frame> = None;
    for (index, chunk) in chunks.iter().enumerate() {
        backend
            .feed(chunk, &mut replies)
            .map_err(|_| format!("`feed` dio un error en el trozo {index}"))?;
        events.extend(backend.drain_events());
        if !frames {
            continue;
        }
        let update = snapshot(
            backend.as_mut(),
            SnapshotKind::SinceLast,
            &format!("tras el trozo {index}"),
        )?;
        match &mut screen {
            None => screen = Some(update),
            Some(screen) => screen.apply(update).map_err(|_| {
                format!("el fotograma tras el trozo {index} no se puede aplicar sobre los de antes")
            })?,
        }
    }
    let frame = snapshot(backend.as_mut(), SnapshotKind::Full, "al final")?;
    if let Some(what) = screen.and_then(|screen| difference(&screen, &frame)) {
        return Err(format!(
            "los fotogramas parciales no suman el completo: {what}"
        ));
    }
    Ok(Played {
        frame,
        replies,
        events,
    })
}

/// Un fotograma, comprobado.
fn snapshot(
    backend: &mut dyn TerminalBackend,
    kind: SnapshotKind,
    when: &str,
) -> Result<Frame, String> {
    let frame = backend
        .snapshot(kind)
        .map_err(|_| format!("`snapshot` dio un error {when}"))?;
    frame
        .validate()
        .map_err(|_| format!("el fotograma {when} no cumple sus invariantes"))?;
    Ok(frame)
}

/// Qué parte de dos fotogramas es distinta, sin decir lo que hay en ella.
fn difference(a: &Frame, b: &Frame) -> Option<String> {
    if let Some((row, _)) = a.rows.iter().zip(&b.rows).find(|(a, b)| a != b) {
        return Some(format!("la fila {}", row.y));
    }
    let part = if a == b {
        return None;
    } else if a.cursor != b.cursor {
        "el cursor"
    } else if a.modes != b.modes {
        "los modos"
    } else if a.title != b.title {
        "el título"
    } else if (a.lines, a.top_line) != (b.lines, b.top_line) {
        "la numeración de las líneas"
    } else {
        "algo que no son las filas, el cursor, los modos, el título ni las líneas"
    };
    Some(part.to_owned())
}

/// Trozos de tamaños que cambian, para cortar por sitios distintos.
fn uneven_chunks(bytes: &[u8]) -> Vec<&[u8]> {
    let mut rest = bytes;
    let mut chunks = Vec::new();
    for size in [1, 7, 64, 3, 200, 2, 31, 13].into_iter().cycle() {
        if rest.is_empty() {
            break;
        }
        let (chunk, after) = rest.split_at(size.min(rest.len()));
        chunks.push(chunk);
        rest = after;
    }
    chunks
}

thread_local! {
    /// Si en este hilo hay que callar los pánicos.
    static QUIET: Cell<bool> = const { Cell::new(false) };
    /// Dónde fue el último que se calló.
    static PLACE: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Ejecuta `run`. Si entra en pánico, no se escribe ni se devuelve su mensaje,
/// solo el archivo y la línea del código.
///
/// Rust escribe el mensaje en la salida de errores antes de que nadie pueda
/// recogerlo: hay que cambiar la función que lo hace. La nueva se queda puesta,
/// y con los pánicos de los demás hilos, y con los de fuera de `run`, llama a la
/// que había. El pánico de un hilo que lance el backend no se calla; ninguno
/// lanza hilos.
pub(crate) fn quietly<T>(run: impl FnOnce() -> T) -> Result<T, String> {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            if !QUIET.get() {
                previous(info);
                return;
            }
            // Sin las carpetas: las de una dependencia llevan la del usuario.
            let place = info.location().map_or_else(String::new, |location| {
                let file = Path::new(location.file()).file_name().unwrap_or_default();
                format!("{}:{}", file.display(), location.line())
            });
            PLACE.set(place);
        }));
    });
    QUIET.set(true);
    let result = panic::catch_unwind(AssertUnwindSafe(run));
    QUIET.set(false);
    result.map_err(|_| PLACE.take())
}
