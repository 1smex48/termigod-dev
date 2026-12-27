//! Las grabaciones de una sesión: qué llevan y cómo se reproducen.
//!
//! Una grabación es lo que ha visto el núcleo de un terminal, en su orden y con su
//! hora, y cada segundo un resumen de cómo ha quedado la pantalla. [`replay`] se lo
//! da a otro núcleo y dice si acaba viendo lo mismo. Se graba un terminal con
//! [`OpenSpec::record_to`](crate::OpenSpec::record_to).
//!
//! # Lo que hay en el archivo
//!
//! Está escrito entero en la nota 0009, «Decisiones (2026-12-24), segundo cambio»,
//! con lo que añade la versión 2 al final de la nota. La 3 tiene la misma forma, y lo que
//! cambia es cómo cuenta un resumen el cursor (nota 0004, «El cursor de serie parpadea»).
//! En resumen: ocho letras, la versión y, detrás, registros, cada uno con su hora,
//! su tamaño y una suma de todo lo anterior. El primero lleva lo que hace falta para
//! construir el mismo núcleo, y los demás son lo que ha escrito el programa, los
//! cambios de tamaño y de tema, adónde se mueve la pantalla por el historial, los
//! resúmenes y el final.
//!
//! **Lleva todo lo que ha salido por el terminal**, también lo que el programa
//! repite al teclear, así que puede tener datos privados. Aparte de eso no lleva lo
//! que se teclea, ni el programa, sus argumentos, su carpeta o su entorno.
//!
//! # Quién lo usa
//!
//! La reproducción solo necesita un núcleo, y vive aquí, junto a lo que graba, para
//! que no se separen. La usa `vt-suite --sessions`, que recibe `tg-term` como recibe
//! cada núcleo: es una dependencia opcional de `tg-testkit`, y solo la trae su
//! feature `vt-suite`.

mod format;
mod mixer;
mod summary;

use std::fmt;
use std::io::{self, BufReader, Read};
use std::time::{Duration, Instant};

use tg_types::GridSize;
use tg_vt::{CellPixels, InputConfig, SnapshotKind, TerminalBackend, TerminalOptions};

pub use summary::Part;

use crate::Theme;

#[cfg(test)]
pub(crate) use format::Reader;
pub(crate) use format::{Entry, Start, Writer};
pub(crate) use summary::{Summary, Traffic};

/// En lo que acaba el nombre de una grabación, sin el punto.
pub const EXTENSION: &str = "tgrec";

/// Reproduce `recording` en el núcleo que cree `new_backend`, y comprueba en cada
/// resumen que ve lo mismo que el que se grabó.
///
/// Va tan deprisa como puede: no espera nada ni mira el reloj, y la hora de cada
/// cosa es la que tenía. Lee poco a poco, así que da igual lo que ocupe.
///
/// # Errors
///
/// [`ReplayError`] dice qué pasa y hasta dónde se llegó. No enseña nada de la
/// sesión. Una grabación que se quedó a medias, porque la app murió o porque se
/// cortó, es [`Problem::Cut`] al llegar a ese punto: todo lo de antes está
/// comprobado.
///
/// Si el núcleo entra en pánico, se deja pasar.
pub fn replay(
    recording: impl Read,
    new_backend: impl FnOnce(
        GridSize,
        TerminalOptions,
        InputConfig,
    ) -> tg_vt::Result<Box<dyn TerminalBackend>>,
) -> Result<Progress, ReplayError> {
    let mut reached = Progress::default();
    match run(recording, new_backend, &mut reached) {
        Ok(()) => Ok(reached),
        Err(problem) => Err(ReplayError { problem, reached }),
    }
}

fn run(
    recording: impl Read,
    new_backend: impl FnOnce(
        GridSize,
        TerminalOptions,
        InputConfig,
    ) -> tg_vt::Result<Box<dyn TerminalBackend>>,
    reached: &mut Progress,
) -> Result<(), Problem> {
    let mut reader = format::Reader::new(BufReader::new(recording))?;
    let (_, Entry::Start(start)) = reader.next()? else {
        return Err(Problem::Damaged);
    };
    reached.system = start.system;
    let mut core = new_backend(start.size, start.options, start.input)?;
    set_up(core.as_mut(), &start.theme, start.size, start.cell_px)?;
    // De esta hora solo importa lo que falta hasta las demás.
    let base = Instant::now();
    let mut traffic = Traffic::new();
    let mut replies = Vec::new();
    loop {
        let (time, entry) = reader.next()?;
        reached.time = Duration::from_nanos(time);
        core.tick(base.checked_add(reached.time).ok_or(Problem::Damaged)?);
        match entry {
            Entry::Output(bytes) => {
                replies.clear();
                core.feed(&bytes, &mut replies)?;
                traffic.add(&core.drain_events(), &replies);
                reached.bytes += bytes.len() as u64;
            }
            Entry::Size(size, cell_px) => core.resize(size, cell_px)?,
            Entry::Theme(theme) => set_theme(core.as_mut(), &theme)?,
            Entry::Scroll(to) => core.scroll(to)?,
            Entry::Summary(expected) => {
                let frame = core.snapshot(SnapshotKind::Full)?;
                let parts = expected.differences(&Summary::new(&frame, &traffic));
                if !parts.is_empty() {
                    return Err(Problem::Mismatch(parts));
                }
                reached.summaries += 1;
                reached.checked = reached.time;
            }
            Entry::End => return reader.finish(),
            Entry::Start(_) => return Err(Problem::Damaged),
        }
    }
}

/// Lo primero que se hace con un núcleo recién creado, igual al abrir un terminal y
/// al reproducirlo.
pub(crate) fn set_up(
    core: &mut dyn TerminalBackend,
    theme: &Theme,
    size: GridSize,
    cell_px: CellPixels,
) -> tg_vt::Result<()> {
    set_theme(core, theme)?;
    // El tamaño ya lo tiene; esto le dice lo que mide una celda.
    core.resize(size, cell_px)
}

pub(crate) fn set_theme(core: &mut dyn TerminalBackend, theme: &Theme) -> tg_vt::Result<()> {
    core.set_default_colors(&theme.colors)?;
    core.set_color_scheme(theme.scheme)
}

/// Hasta dónde ha llegado una reproducción.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Progress {
    /// El sistema y la arquitectura en los que se grabó, como `windows-x86_64`.
    pub system: String,
    /// La hora de lo último que se ha hecho, desde el principio de la sesión.
    pub time: Duration,
    /// La del último resumen que coincide.
    pub checked: Duration,
    /// Cuántos resúmenes coinciden.
    pub summaries: u64,
    /// Cuántos bytes de lo que escribió el programa se le han dado al núcleo.
    pub bytes: u64,
}

impl fmt::Display for Progress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "hasta {:.3?}, con {} bytes; coinciden {} resúmenes, el último en {:.3?}",
            self.time, self.bytes, self.summaries, self.checked
        )
    }
}

/// Una grabación no se ha podido reproducir hasta el final, o no da lo mismo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayError {
    /// Qué ha pasado.
    pub problem: Problem,
    /// Hasta dónde se llegó. Si es que algo no coincide, dejó de coincidir entre
    /// [`checked`](Progress::checked) y [`time`](Progress::time).
    pub reached: Progress,
}

impl fmt::Display for ReplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.problem, self.reached)
    }
}

impl std::error::Error for ReplayError {}

/// Por qué no ha acabado bien una reproducción.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// El archivo no es una grabación.
    NotARecording,
    /// Es de otra versión del formato: esta.
    Version(u32),
    /// Se acaba antes de tiempo.
    Cut,
    /// Algo de lo que lleva no puede ser.
    Damaged,
    /// No se puede leer.
    Read(io::ErrorKind),
    /// El núcleo ha dado un error al hacer esto.
    Backend(String),
    /// El núcleo no ve lo mismo que el que se grabó, en estas partes.
    Mismatch(Vec<Part>),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotARecording => f.write_str("no es una grabación"),
            Self::Version(version) => write!(
                f,
                "es una grabación de la versión {version}, y aquí se lee la {}",
                format::VERSION
            ),
            Self::Cut => f.write_str("la grabación está cortada"),
            Self::Damaged => f.write_str("la grabación está dañada"),
            Self::Read(kind) => write!(f, "no se puede leer la grabación: {kind}"),
            // Sin el detalle, que lo pone el núcleo y podría llevar texto.
            Self::Backend(operation) => write!(f, "el núcleo falla en «{operation}»"),
            Self::Mismatch(parts) => {
                let parts: Vec<_> = parts.iter().map(Part::to_string).collect();
                write!(f, "no coinciden: {}", parts.join(", "))
            }
        }
    }
}

impl From<tg_vt::Error> for Problem {
    fn from(error: tg_vt::Error) -> Self {
        Self::Backend(error.operation().to_owned())
    }
}
