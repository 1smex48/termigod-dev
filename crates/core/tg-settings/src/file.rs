//! El archivo de configuración en el disco: cargarlo y saber cuándo cambia.
//!
//! Se vigila sondeando. Cada sondeo mira el tamaño y la fecha del archivo, lo
//! lee solo si cambiaron o si hace un rato que no lo lee, y compara el
//! contenido con el último que aplicó. Lo nuevo se aplica cuando las lecturas
//! dan lo mismo durante un rato, que es más largo si parece un guardado a
//! medias.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::parse::Written;
use crate::{LoadedSettings, Problem, ProblemKind, Settings, parse};

#[cfg(test)]
mod tests;

/// Lo más que se lee: 1 MiB. Un archivo de configuración ocupa unos pocos KiB;
/// si ocupa más que esto, la ruta es la de otra cosa.
const MAX_FILE_BYTES: u64 = 1024 * 1024;

/// Cada cuánto hace cada cosa la vigilancia.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WatchIntervals {
    /// Entre dos sondeos. Medio segundo de serie.
    pub poll: Duration,
    /// Entre ver un cambio y volver a leer para confirmarlo. Un archivo a medio
    /// escribir puede ser TOML válido (uno vacío lo es), así que no se aplica
    /// nada que no lleve quieto al menos esto. 100 ms de serie.
    pub settle: Duration,
    /// Lo que tiene que llevar quieto algo que parece un guardado a medias: le
    /// falta alguna clave que estaba escrita, no acaba la última línea, no es
    /// TOML, no se puede leer o ya no está. Mientras tanto se sigue leyendo cada
    /// [`settle`](Self::settle), así que lo que se acaba de escribir no espera.
    /// 1 s de serie: lo que de verdad se borra, o el aviso de un error, tarda
    /// ese segundo en verse.
    pub settle_cut: Duration,
    /// Como mucho entre dos lecturas, aunque el tamaño y la fecha no cambien.
    /// Es lo que encuentra dos cambios seguidos del mismo largo dentro de la
    /// resolución de la fecha, que en FAT es de dos segundos, y un archivo al
    /// que alguien le devolvió la fecha de antes. 2 s de serie.
    pub reread: Duration,
}

impl Default for WatchIntervals {
    fn default() -> Self {
        Self {
            poll: Duration::from_millis(500),
            settle: Duration::from_millis(100),
            settle_cut: Duration::from_secs(1),
            reread: Duration::from_secs(2),
        }
    }
}

/// El archivo de configuración del usuario, ya cargado.
///
/// [`open`](Self::open) lo carga y no falla nunca: lo que vaya mal sale en
/// [`LoadedSettings::problems`]. [`watch`](Self::watch) lo vigila desde ese
/// punto, sin perder un cambio hecho entre las dos llamadas.
///
/// Qué vale en cada caso:
///
/// | El archivo | Los ajustes |
/// |---|---|
/// | No existe, ni él ni su carpeta, o se borra | Los de serie, sin problemas |
/// | Es TOML | Los de serie con lo escrito por encima; lo que no vale, en los problemas |
/// | No es TOML, no se puede leer, no es un archivo, pasa de 1 MiB o no responde la unidad o la carpeta de red en la que está | Los que había (al abrir, los de serie), con un problema de clase [`ProblemKind::FileRejected`] |
#[derive(Debug)]
pub struct SettingsFile {
    path: PathBuf,
    loaded: LoadedSettings,
    /// Lo último que se aplicó.
    applied: Observation,
    /// Lo que había escrito en el último archivo que se usó.
    written: Written,
    /// Algo distinto que se vio y falta confirmar.
    pending: Option<Pending>,
    /// Cómo estaba el archivo justo antes de la última lectura.
    stamp: Option<Stamp>,
    last_read: Instant,
}

impl SettingsFile {
    /// Carga el archivo de esa ruta, exista o no.
    pub fn open(path: impl Into<PathBuf>) -> Self {
        Self::open_at(path.into(), Instant::now())
    }

    fn open_at(path: PathBuf, now: Instant) -> Self {
        // Una ruta relativa, que solo puede venir de quien la escribió a mano,
        // se fija aquí: la carpeta actual puede cambiar después.
        let path = std::path::absolute(&path).unwrap_or(path);
        let stamp = Stamp::of(&path);
        let seen = Observation::of(&path);
        let mut file = Self {
            path,
            loaded: LoadedSettings::default(),
            applied: Observation::Missing,
            written: Written::default(),
            pending: None,
            stamp,
            last_read: now,
        };
        file.apply(seen);
        file
    }

    /// La ruta del archivo, absoluta.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Los ajustes en vigor y los problemas del archivo.
    pub fn loaded(&self) -> &LoadedSettings {
        &self.loaded
    }

    /// Un sondeo, a la hora `now`.
    pub(crate) fn look(&mut self, now: Instant, intervals: &WatchIntervals) -> Look {
        let quiet = Look {
            next: intervals.poll,
            changed: false,
        };
        // Se mira antes de leer: si alguien escribe entre las dos cosas, el
        // sondeo siguiente ve otra fecha y vuelve a leer.
        let stamp = Stamp::of(&self.path);
        let must_read = self.pending.is_some()
            || stamp != self.stamp
            || now.saturating_duration_since(self.last_read) >= intervals.reread;
        if !must_read {
            return quiet;
        }
        self.stamp = stamp;
        self.last_read = now;
        let seen = Observation::of(&self.path);
        if seen == self.applied {
            self.pending = None;
            return quiet;
        }
        let pending = match self.pending.take() {
            Some(pending) if pending.seen == seen => pending,
            _ => Pending {
                quiet: if self.looks_cut(&seen) {
                    intervals.settle_cut
                } else {
                    intervals.settle
                },
                since: now,
                seen,
            },
        };
        let left = pending
            .quiet
            .saturating_sub(now.saturating_duration_since(pending.since));
        if left.is_zero() {
            Look {
                changed: self.apply(pending.seen),
                ..quiet
            }
        } else {
            self.pending = Some(pending);
            Look {
                next: left.min(intervals.settle),
                ..quiet
            }
        }
    }

    /// `true` si lo que se vio puede ser un guardado a medias: aplicarlo
    /// quitaría algo de lo que hay, o es un error.
    fn looks_cut(&self, seen: &Observation) -> bool {
        seen.written()
            .is_none_or(|written| self.written.is_cut_in(&written))
    }

    /// Pone en vigor lo que se vio. Devuelve si cambió algo de lo que ve quien
    /// lo usa: los ajustes o los problemas.
    fn apply(&mut self, seen: Observation) -> bool {
        let rejected = |settings: &Settings, problem| LoadedSettings {
            settings: settings.clone(),
            problems: vec![problem],
        };
        let current = &self.loaded.settings;
        let next = match &seen {
            Observation::Missing => LoadedSettings::default(),
            Observation::Content(bytes) => {
                parse(bytes).unwrap_or_else(|problem| rejected(current, problem))
            }
            Observation::Unreadable(why) => rejected(current, why.problem()),
        };
        // Con un archivo que no se usa siguen los ajustes de antes, y lo escrito
        // también.
        if let Some(written) = seen.written() {
            self.written = written;
        }
        self.applied = seen;
        let changed = next != self.loaded;
        self.loaded = next;
        changed
    }
}

/// Algo distinto de lo aplicado, mientras se confirma.
#[derive(Debug)]
struct Pending {
    seen: Observation,
    /// Desde cuándo se ve igual.
    since: Instant,
    /// Cuánto tiene que durar así.
    quiet: Duration,
}

/// Lo que dice un sondeo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Look {
    /// Cuánto esperar hasta el siguiente.
    pub(crate) next: Duration,
    /// Cambiaron los ajustes o los problemas.
    pub(crate) changed: bool,
}

/// Lo que se puede saber de un archivo sin leerlo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
}

impl Stamp {
    /// `None` si no está o no se puede mirar.
    fn of(path: &Path) -> Option<Self> {
        let metadata = fs::metadata(path).ok()?;
        Some(Self {
            len: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }
}

/// Lo que había en la ruta al leerla.
#[derive(Debug, PartialEq, Eq)]
enum Observation {
    Missing,
    Content(Vec<u8>),
    Unreadable(Unreadable),
}

impl Observation {
    fn of(path: &Path) -> Self {
        Self::read(path).unwrap_or_else(|error| Self::failed(path, &error))
    }

    /// Lo que dice un error al leer la ruta: que no hay nada en ella, o por qué
    /// no se puede leer.
    fn failed(path: &Path, error: &io::Error) -> Self {
        if is_missing(path, error) {
            Self::Missing
        } else {
            Self::Unreadable(Unreadable::from(error))
        }
    }

    /// Lo que hay escrito. `None` si es un archivo que no se puede usar.
    fn written(&self) -> Option<Written> {
        match self {
            Self::Missing => Some(Written::default()),
            Self::Content(bytes) => Written::of(bytes),
            Self::Unreadable(_) => None,
        }
    }

    fn read(path: &Path) -> io::Result<Self> {
        // Antes de abrirlo: abrir una tubería de Unix espera a que alguien
        // escriba en ella.
        if !fs::metadata(path)?.is_file() {
            return Ok(Self::Unreadable(Unreadable::NotAFile));
        }
        Self::read_all(File::open(path)?)
    }

    /// Lee hasta el final, o hasta que pasa del tope.
    fn read_all(source: impl Read) -> io::Result<Self> {
        let mut bytes = Vec::new();
        source.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_FILE_BYTES {
            return Ok(Self::Unreadable(Unreadable::TooBig));
        }
        Ok(Self::Content(bytes))
    }
}

/// `true` si el error de leer esa ruta es que no hay nada en ella, y no que no se
/// llegue.
pub(crate) fn is_missing(path: &Path, error: &io::Error) -> bool {
    // En Windows, `NotFound` es también no llegar hasta el archivo: una
    // unidad que no vale (15), un servidor que no contesta (53) o un
    // recurso compartido que no está (67). Y el 3 es que falta la carpeta,
    // pero también la unidad entera.
    let reached =
        !cfg!(windows) || (matches!(error.raw_os_error(), Some(2 | 3)) && !root_is_gone(path));
    error.kind() == io::ErrorKind::NotFound && reached
}

/// `true` si no se llega ni a la raíz de la ruta: la unidad, o la carpeta
/// compartida. No tener permiso para mirarla no es que no esté.
fn root_is_gone(path: &Path) -> bool {
    path.ancestors()
        .last()
        .and_then(|root| fs::metadata(root).err())
        .is_some_and(|error| error.kind() != io::ErrorKind::PermissionDenied)
}

/// Por qué no se pudo leer algo que sí está.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unreadable {
    NotAFile,
    TooBig,
    Io { why: IoFailure, code: Option<i32> },
}

/// Lo que se distingue de un error del sistema.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IoFailure {
    /// Sin permiso, o lo tiene abierto otro programa.
    Denied,
    /// No se llega hasta él.
    Unreachable,
    Other,
}

impl From<&io::Error> for Unreadable {
    fn from(error: &io::Error) -> Self {
        let code = error.raw_os_error();
        // En Windows, 32 y 33 son que otro programa lo tiene abierto o
        // bloqueado sin compartirlo.
        let in_use = cfg!(windows) && matches!(code, Some(32 | 33));
        let why = match error.kind() {
            io::ErrorKind::PermissionDenied => IoFailure::Denied,
            _ if in_use => IoFailure::Denied,
            io::ErrorKind::NotFound => IoFailure::Unreachable,
            _ => IoFailure::Other,
        };
        Self::Io { why, code }
    }
}

impl Unreadable {
    fn problem(self) -> Problem {
        let message = match self {
            Self::NotAFile => {
                "la ruta del archivo de configuración no es la de un archivo".to_owned()
            }
            Self::TooBig => "el archivo de configuración ocupa más de 1 MiB".to_owned(),
            Self::Io { why, code } => {
                // El texto del sistema va en su idioma: se cuenta en español,
                // con el código para quien quiera buscarlo.
                let why = match why {
                    IoFailure::Denied => "no hay permiso, o lo tiene abierto otro programa",
                    IoFailure::Unreachable => {
                        "no responde la unidad o la carpeta de red en la que está"
                    }
                    IoFailure::Other => "el sistema devolvió un error",
                };
                let code = code.map_or(String::new(), |code| format!(" (código {code})"));
                format!("no se puede leer el archivo de configuración: {why}{code}")
            }
        };
        Problem::new(ProblemKind::FileRejected, None, message)
    }
}
