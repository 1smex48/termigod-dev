//! Lo que la app guarda en el disco para la próxima vez: un valor por archivo, en JSON.
//!
//! No es el archivo de configuración, que lo escribe el usuario y aquí nadie toca. Lo usan
//! `tg-core`, para las disposiciones, y quien guarde otra cosa. El valor es de cualquier tipo
//! que `serde` sepa escribir y leer, y **es él quien dice si vale**: lo que no se deja leer es
//! que no se entiende.
//!
//! # Lo que cuida
//!
//! - **Nunca queda uno a medias.** Se escribe en un archivo aparte y se le cambia el nombre, así
//!   que en el sitio hay siempre uno entero, el de antes o el nuevo, aunque la app muera a mitad.
//! - **Lo que no se entiende no se pierde.** Leer no lo toca. Al guardar encima se queda al lado,
//!   acabado en `.bak`: lo pudo escribir una versión más nueva de la app, que lo sabría leer.
//!   Un archivo que no se deja leer puede ser uno bueno, y entonces guardar falla sin tocarlo.
//! - **Lo que no se podría leer no se guarda**, y sigue el de antes.
//! - **Ningún otro usuario lo lee.** En Linux y macOS los archivos nacen solo para su dueño, y las
//!   carpetas que haya que crear, también. En Windows tienen los permisos de la carpeta en la que
//!   están, que en la del usuario son los suyos.
//! - **Dos apps a la vez van por turnos.** Gana la última que guarda, y siempre se lee uno entero.
//!   El turno es de la carpeta, y son milisegundos: quien quiera otra cosa, como que solo una app
//!   tenga algo mientras viva, pone su propio archivo con otro nombre que no sea `lock`.
//!
//! # Con su versión
//!
//! Un formato que pueda cambiar lleva su [`Version`] delante, y así uno más nuevo no se lee a
//! medias:
//!
//! ```
//! use serde::{Deserialize, Serialize};
//! use tg_settings::store::{self, StoreError, Version};
//!
//! #[derive(Serialize, Deserialize)]
//! struct Notes {
//!     // Lo primero: se mira antes de leer lo demás, que podría tener otra forma.
//!     version: Version<1, 2>,
//!     notes: Vec<String>,
//! }
//!
//! # let folder = std::env::temp_dir().join(format!("tg-settings-doc-{}", std::process::id()));
//! let notes = Notes { version: Version::default(), notes: vec!["una".to_owned()] };
//! store::save(&folder, "notes.json", &notes)?;
//! let read: Option<Notes> = store::load(&folder, "notes.json")?;
//! assert_eq!(read.map(|read| read.notes), Some(notes.notes));
//!
//! std::fs::write(folder.join("notes.json"), r#"{"version": 3, "notes": {}}"#)?;
//! let newer = store::load::<Notes>(&folder, "notes.json");
//! assert!(matches!(newer, Err(StoreError::Invalid { .. })));
//! # std::fs::remove_dir_all(&folder)?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! Todo bloquea el hilo que lo llama: normalmente unos milisegundos, y segundos si otra app
//! tiene el turno o el archivo.

use std::fmt;
use std::fs::{self, DirBuilder, File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use serde::de::{self, DeserializeOwned};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::error::Category;

use crate::file::is_missing;

#[cfg(test)]
mod tests;

/// El archivo con el que dos apps se turnan: está vacío, y lo bloquea quien
/// cambia un archivo de esa carpeta o lo lee. Hace falta por dos cosas:
///
/// - En Windows, a quien abre un archivo mientras otro le pone uno nuevo encima
///   puede salirle que no existe (nota 0010, punto 8). Sería como si no se
///   hubiera guardado nunca.
/// - Apartar el que no se entiende son dos pasos: mirarlo y cambiarle el nombre.
///   Entre los dos, otra app puede haber puesto uno bueno.
const TURN_FILE: &str = "lock";

/// Lo más que se lee de un archivo.
pub const MAX_BYTES: u64 = 4 * 1024 * 1024;

/// Por qué no se ha podido leer o guardar. Su texto es una frase para una persona, con la ruta
/// entera del archivo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    /// No se puede leer ahora: no hay permiso, lo tiene otro programa o no se llega a su
    /// carpeta.
    ///
    /// **No es que no haya nada.** Un rato después puede que sí, y si entonces se guarda encima,
    /// lo que había se entiende y se sustituye sin copia. Quien no pueda perderlo lo vuelve a
    /// leer antes de guardar.
    Unreadable {
        /// Cuál.
        path: PathBuf,
        /// Lo que dijo el sistema.
        why: String,
    },
    /// No se entiende: está cortado, no es JSON, es de otra versión o es demasiado grande.
    Invalid {
        /// Cuál.
        path: PathBuf,
        /// Qué le pasa, y dónde.
        why: String,
    },
    /// No se ha podido guardar. Sigue el que había.
    NotSaved {
        /// Cuál.
        path: PathBuf,
        /// Lo que dijo el sistema.
        why: String,
    },
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable { path, why } => {
                write!(f, "no se puede leer «{}»: {why}", path.display())
            }
            Self::Invalid { path, why } => write!(f, "«{}» no vale: {why}", path.display()),
            Self::NotSaved { path, why } => {
                write!(f, "no se puede escribir «{}»: {why}", path.display())
            }
        }
    }
}

impl std::error::Error for StoreError {}

/// La versión del formato de un archivo: se escribe siempre la `LAST`, y solo se dejan leer las
/// que van de la `OLDEST` a ella.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Version<const OLDEST: u32, const LAST: u32> {
    found: u32,
}

impl<const OLDEST: u32, const LAST: u32> Version<OLDEST, LAST> {
    /// La que llevaba lo que se leyó, por si una anterior quería decir otra cosa.
    pub fn found(self) -> u32 {
        self.found
    }
}

/// La que se escribe.
impl<const OLDEST: u32, const LAST: u32> Default for Version<OLDEST, LAST> {
    fn default() -> Self {
        Self { found: LAST }
    }
}

impl<const OLDEST: u32, const LAST: u32> Serialize for Version<OLDEST, LAST> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        LAST.serialize(serializer)
    }
}

impl<'de, const OLDEST: u32, const LAST: u32> Deserialize<'de> for Version<OLDEST, LAST> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let found = u32::deserialize(deserializer)?;
        if (OLDEST..=LAST).contains(&found) {
            return Ok(Self { found });
        }
        Err(de::Error::custom(format!(
            "es de la versión {found}, y esta versión de Termigod solo entiende de la {OLDEST} a \
             la {LAST}"
        )))
    }
}

/// Lee lo que hay guardado en `folder` con ese nombre, o `None` si no hay nada. El archivo se
/// deja como está.
pub fn load<T: DeserializeOwned>(folder: &Path, name: &str) -> Result<Option<T>, StoreError> {
    let path = folder.join(name);
    // Si no está el del turno, no ha guardado nadie: leer no lo crea.
    let turn = take_turn(File::open(folder.join(TURN_FILE)), File::try_lock_shared);
    let bytes = read(&path);
    drop(turn);
    let bytes = match bytes {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return Ok(None),
        Err(error) => {
            let why = error.to_string();
            return Err(StoreError::Unreadable { path, why });
        }
    };
    match parse(&bytes) {
        Ok(value) => Ok(Some(value)),
        Err(why) => Err(StoreError::Invalid { path, why }),
    }
}

/// Espera el turno, lo que [`insist`], y lo tiene hasta que se suelta lo que
/// devuelve. Sin él se sigue igual: hay carpetas de red que no saben de turnos, y
/// una app atascada no puede dejar a la otra sin lo suyo.
fn take_turn(file: io::Result<File>, lock: fn(&File) -> Result<(), TryLockError>) -> Option<File> {
    let file = file.ok()?;
    insist(|| Ok(lock(&file)?)).ok()?;
    Some(file)
}

/// Lo que hay en el archivo, con un byte de más si pasa del tope.
fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let bytes = insist(|| {
        let mut bytes = Vec::new();
        let file = File::open(path)?;
        file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
        Ok(bytes)
    });
    match bytes {
        Err(error) if is_missing(path, &error) => Ok(None),
        bytes => bytes.map(Some),
    }
}

/// Lo intenta otra vez, cada 10 ms y durante un segundo, si es el turno de otro o, en Windows,
/// si otro programa tiene el archivo: mientras le cambia el nombre dice que no hay permiso, y
/// si lo tiene abierto sin compartirlo, como un antivirus o una copia de seguridad, son los
/// códigos 32 y 33.
///
/// Guardar lo hace cuatro veces como mucho. `tg-core` espera 5 segundos a lo que se esté
/// guardando cuando se cierra.
fn insist<T>(mut attempt: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let will_pass = |error: &io::Error| {
        let is_denied = error.kind() == io::ErrorKind::PermissionDenied;
        let is_in_use = matches!(error.raw_os_error(), Some(32 | 33));
        error.kind() == io::ErrorKind::WouldBlock || cfg!(windows) && (is_denied || is_in_use)
    };
    for _ in 0..100 {
        match attempt() {
            Err(error) if will_pass(&error) => thread::sleep(Duration::from_millis(10)),
            done => return done,
        }
    }
    attempt()
}

fn parse<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, String> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err("es demasiado grande".to_owned());
    }
    serde_json::from_slice(bytes).map_err(|error| explain(&error))
}

/// Qué le pasa al texto, y dónde. Los mensajes de los tipos de Termigod ya están en español;
/// los del lector, no, y se dejan entre comillas.
fn explain(error: &serde_json::Error) -> String {
    let (line, column) = (error.line(), error.column());
    let text = error.to_string();
    let place = format!(" at line {line} column {column}");
    let text = text.strip_suffix(&place).unwrap_or(&text);
    match error.classify() {
        Category::Eof => "está cortado".to_owned(),
        Category::Syntax | Category::Io => {
            format!("no es JSON (línea {line}, columna {column}: «{text}»)")
        }
        Category::Data => format!("línea {line}, columna {column}: «{text}»"),
    }
}

/// Guarda `value` en `folder` con ese nombre, que acaba en `.json`. Al volver, quien lea lee
/// ya ese; si se va la luz justo después, puede quedar el de antes, entero.
///
/// Si lo que había no se entiende, porque está mal, es de una versión posterior o no es ni un
/// archivo, se queda al lado, acabado en `.bak`. Ahí solo cabe lo último que se apartó.
///
/// Si es un archivo que no se deja leer, porque lo tiene otro programa o no hay permiso, no se
/// guarda y no se toca nada: puede ser uno bueno, y en la copia puede estar lo de una versión
/// más nueva.
pub fn save<T: Serialize + DeserializeOwned>(
    folder: &Path,
    name: &str,
    value: &T,
) -> Result<(), StoreError> {
    let path = folder.join(name);
    save_to::<T>(folder, &path, value).map_err(|error| {
        let why = error.to_string();
        StoreError::NotSaved { path, why }
    })
}

fn save_to<T: Serialize + DeserializeOwned>(
    folder: &Path,
    path: &Path,
    value: &T,
) -> io::Result<()> {
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    parse::<T>(&bytes).map_err(io::Error::other)?;

    let mut folders = DirBuilder::new();
    folders.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut folders, 0o700);
    folders.create(folder)?;

    let (temporary, file) = create_temporary(path)?;
    let written = write_whole(file, &bytes).and_then(|()| {
        // Ya está escrito: el turno dura lo que cambiar los nombres.
        let turn = private()
            .create(true)
            .truncate(true)
            .open(folder.join(TURN_FILE));
        let _turn = take_turn(turn, File::try_lock);
        let is_understood = match read(path) {
            Ok(old) => old.is_none_or(|bytes| parse::<T>(&bytes).is_ok()),
            Err(error) if !is_something_else(path) => return Err(error),
            Err(_) => false,
        };
        if !is_understood {
            let link = path.with_extension(next_extension());
            set_aside(path, &link, &path.with_extension("json.bak"))?;
        }
        insist(|| fs::rename(&temporary, path))
    });
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

/// `true` si ahí hay algo que no es un archivo, como una carpeta: no se va a leer nunca, por
/// mucho que se espere.
fn is_something_else(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|found| !found.is_file())
}

/// Deja en `kept` el que no se entiende sin quitarlo de su sitio, donde lo sustituirá el nuevo.
/// Quitándolo antes habría un instante sin ninguno, y si la app muriera ahí parecería que no se
/// ha guardado nunca. `link` es un nombre libre, que no se queda.
fn set_aside(path: &Path, link: &Path, kept: &Path) -> io::Result<()> {
    if fs::hard_link(path, link).is_err() {
        // Es una carpeta, o el disco no sabe tener un archivo con dos nombres.
        return insist(|| fs::rename(path, kept));
    }
    let done = insist(|| fs::rename(link, kept));
    // Si la vez anterior se quedó aquí ya eran el mismo, y entonces no se le cambia el nombre.
    let _ = fs::remove_file(link);
    done
}

/// Para escribir un archivo que solo lea su dueño.
fn private() -> OpenOptions {
    let mut options = File::options();
    options.write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
}

/// La extensión de un archivo que no se queda. Cada una es distinta, también las de otra app
/// que esté guardando lo mismo.
fn next_extension() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    format!("{}-{number}.tmp", std::process::id())
}

/// Crea el archivo en el que se escribe, al lado de `path`. Si ya hay uno con ese nombre lo dejó
/// una app que murió guardando, con el mismo número de proceso: se usa otro.
///
/// Los que quedan así no los borra nadie, porque no se sabe si quien los escribe sigue vivo.
fn create_temporary(path: &Path) -> io::Result<(PathBuf, File)> {
    loop {
        let temporary = path.with_extension(next_extension());
        match private().create_new(true).open(&temporary) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            file => return Ok((temporary, file?)),
        }
    }
}

fn write_whole(mut file: File, bytes: &[u8]) -> io::Result<()> {
    file.write_all(bytes)?;
    // Antes de cambiarle el nombre: si no, tras un corte de luz podría quedar el
    // nombre nuevo con un archivo vacío.
    file.sync_all()
}
