//! El archivo en el disco: encontrarlo, saber qué tiene y cambiarlo por otro de una vez.

use std::fmt;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[cfg(test)]
mod tests;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
use unix as system;
#[cfg(windows)]
use windows as system;

/// Qué se ha perdido del archivo al guardarlo, porque el sistema no ha dejado conservarlo. El
/// texto está bien guardado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotKept {
    /// Su dueño: ahora es quien ha guardado.
    Owner,
    /// Su grupo. Los permisos que tenía el grupo se quedan en los que tenía cualquiera, para no
    /// dárselos a otro.
    Group,
    /// Alguno de sus atributos extendidos, donde van también los permisos con nombre de Linux.
    Attributes,
    /// Que fuera el mismo que otros nombres suyos (enlaces duros): ellos siguen con lo de antes.
    OtherNames,
}

impl fmt::Display for NotKept {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Owner => "su dueño",
            Self::Group => "su grupo",
            Self::Attributes => "algún atributo extendido",
            Self::OtherNames => "que fuera el mismo archivo que otro nombre suyo",
        })
    }
}

/// Lo que identifica un contenido: cuánto ocupa y su SHA-256.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Fingerprint {
    len: u64,
    sha256: [u8; 32],
}

impl Fingerprint {
    pub(crate) fn of(bytes: &[u8]) -> Self {
        Self {
            len: bytes.len() as u64,
            sha256: Sha256::digest(bytes).into(),
        }
    }

    pub(crate) fn read(mut source: impl Read) -> io::Result<Self> {
        let mut hasher = Sha256::new();
        let mut len = 0;
        let mut buffer = vec![0; 64 * 1024];
        loop {
            match source.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => {
                    hasher.update(&buffer[..count]);
                    len += count as u64;
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        Ok(Self {
            len,
            sha256: hasher.finalize().into(),
        })
    }

    pub(crate) fn len(self) -> u64 {
        self.len
    }
}

/// Lo que hay en una ruta.
pub(crate) enum Found<T> {
    Nothing,
    /// Una carpeta, un dispositivo… Algo que no se lee como un archivo.
    SomethingElse,
    /// Un archivo: dónde está, sin enlaces, y lo que se ha leído de él.
    File(PathBuf, T),
}

/// Un archivo que se ha abierto para mirarlo, y cuál era antes de leerlo. En Windows, mientras
/// siga aquí nadie escribe en él si se abrió con [`Open::Held`].
pub(crate) struct Watched {
    file: File,
    /// `None` si el disco no sabe decirlo.
    identity: Option<system::Identity>,
}

impl Watched {
    pub(crate) fn new(file: File) -> Self {
        let identity = system::identity(&file).ok();
        Self { file, identity }
    }

    pub(crate) fn file(&self) -> &File {
        &self.file
    }

    /// `true` si esa ruta lleva todavía a este archivo. En Linux y macOS, también si nadie ha
    /// escrito en él desde que se abrió.
    pub(crate) fn is_still_at(&self, path: &Path) -> bool {
        self.identity.is_some() && system::identity_at(path).ok() == self.identity
    }
}

/// Cómo se abre un archivo para leerlo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Open {
    /// Sin estorbar a nadie.
    Shared,
    /// En Windows, sin dejar que nadie escriba en él mientras siga abierto: a quien lo intente le
    /// sale que está ocupado, y si alguien lo tiene ya para escribir, le sale a quien lo abre así.
    /// Que lo quiten o lo cambien por otro sí se puede. En Linux y macOS no hay forma de pedirlo.
    Held,
}

impl Open {
    fn open(self, path: &Path) -> io::Result<File> {
        let mut options = File::options();
        options.read(true);
        #[cfg(windows)]
        if self == Self::Held {
            system::deny_writing(&mut options);
        }
        options.open(path)
    }
}

/// Encuentra el archivo de una ruta, siguiendo los enlaces, y lo lee con `read`.
pub(crate) fn find<T>(
    path: &Path,
    open: Open,
    read: impl Fn(File) -> io::Result<T>,
) -> io::Result<Found<T>> {
    let found = insist(|| {
        let real = resolve(path)?;
        // Antes de abrirlo: abrir una tubería espera a que alguien escriba en ella.
        if !fs::metadata(&real)?.is_file() {
            return Ok(Found::SomethingElse);
        }
        let read = read(open.open(&real)?)?;
        Ok(Found::File(real, read))
    });
    match found {
        Err(error) if is_missing(path, &error) => Ok(Found::Nothing),
        found => found,
    }
}

fn resolve(path: &Path) -> io::Result<PathBuf> {
    match fs::canonicalize(path) {
        // Algunos discos de Windows, como los que se hacen en memoria, no lo saben decir. Si no
        // es un enlace, la ruta ya vale.
        Err(error) if error.kind() != io::ErrorKind::NotFound && !path.is_symlink() => {
            Ok(path.to_owned())
        }
        found => found,
    }
}

/// Adónde lleva un enlace, aunque ahí no haya nada. Lo que no es un enlace se queda igual.
pub(crate) fn follow(path: &Path) -> PathBuf {
    let mut path = path.to_owned();
    // Los que admite Linux, por si dan vueltas.
    for _ in 0..40 {
        let Ok(target) = fs::read_link(&path) else {
            break;
        };
        path = path
            .parent()
            .map_or(target.clone(), |folder| folder.join(&target));
    }
    path
}

/// `true` si ese error es que ahí no hay nada, y no que no se llegue a mirarlo.
pub(crate) fn is_missing(path: &Path, error: &io::Error) -> bool {
    if error.kind() == io::ErrorKind::NotADirectory {
        return true;
    }
    // En Windows, `NotFound` es también una unidad que no está (15), un servidor que no contesta
    // (53) o un recurso compartido que ya no existe (67). Y el 3 es que falta la carpeta, pero
    // también la unidad entera. Es lo mismo que mira `tg-settings`.
    let is_reached = !cfg!(windows)
        || matches!(error.raw_os_error(), Some(2 | 3))
            && path.ancestors().last().is_none_or(|root| {
                fs::metadata(root).map_or_else(
                    |error| error.kind() == io::ErrorKind::PermissionDenied,
                    |_| true,
                )
            });
    error.kind() == io::ErrorKind::NotFound && is_reached
}

/// Lo que se espera entre un intento y otro.
pub(crate) const PAUSE: Duration = Duration::from_millis(10);

/// Cuántas veces más se intenta lo que tiene otro programa: algo más de un segundo.
pub(crate) const TRIES: u32 = 100;

/// Lo intenta otra vez, cada poco, si puede arreglarse solo:
///
/// - Si no está, diez veces: hay programas que guardan quitando el archivo y poniendo otro, y en
///   Windows, mientras le ponen uno encima, a veces sale que no existe (nota 0010, punto 8).
/// - Si lo tiene otro programa ([`is_busy`]), [`TRIES`].
pub(crate) fn insist<T>(mut attempt: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let (mut if_missing, mut if_busy) = (10, TRIES);
    loop {
        let error = match attempt() {
            Err(error) => error,
            done => return done,
        };
        let left = if error.kind() == io::ErrorKind::NotFound {
            &mut if_missing
        } else if is_busy(&error) {
            &mut if_busy
        } else {
            return Err(error);
        };
        if *left == 0 {
            return Err(error);
        }
        *left -= 1;
        thread::sleep(PAUSE);
    }
}

/// `true` si ese error puede ser, en Windows, que lo tenga otro programa: mientras le cambia el
/// nombre dice que no hay permiso, y si lo tiene abierto sin compartirlo, como un antivirus o una
/// copia de seguridad, son los códigos 32 y 33.
pub(crate) fn is_busy(error: &io::Error) -> bool {
    let is_denied = error.kind() == io::ErrorKind::PermissionDenied;
    cfg!(windows) && (is_denied || matches!(error.raw_os_error(), Some(32 | 33)))
}

/// Por qué no se ha podido poner otro encima de ese. Si lo tiene abierto otro programa, Windows
/// dice al cambiar el nombre que no hay permiso, y así no hay quien sepa qué hacer.
pub(crate) fn why_not_replaced(path: &Path, error: io::Error) -> io::Error {
    match system::why_not_removed(path) {
        Some(why) if is_busy(&error) && is_busy(&why) => why,
        _ => error,
    }
}

/// Abre un archivo para escribir en él, sin tocarlo. Es la forma de saber si se puede: cambiarlo
/// por otro solo pide permiso en la carpeta.
pub(crate) fn open_to_write(path: &Path) -> io::Result<File> {
    // En Windows no hace falta intentarlo un segundo para saberlo.
    if cfg!(windows) && fs::metadata(path)?.permissions().readonly() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    insist(|| File::options().write(true).open(path))
}

/// Los permisos de un archivo en Linux y macOS.
pub(crate) fn mode(metadata: &Metadata) -> Option<u32> {
    #[cfg(unix)]
    return Some(std::os::unix::fs::MetadataExt::mode(metadata) & 0o777);
    #[cfg(windows)]
    {
        let _ = metadata;
        None
    }
}

pub(crate) fn folder_of(path: &Path) -> io::Result<&Path> {
    path.parent()
        .ok_or_else(|| io::ErrorKind::InvalidInput.into())
}

/// Lo que llevan delante y detrás los archivos que no se quedan.
const PREFIX: &str = ".termigod-";
const SUFFIX: &str = ".tmp";

/// Desde cuándo se da por muerto a quien dejó uno: guardar son segundos como mucho.
const LEFTOVER: Duration = Duration::from_secs(60 * 60);

/// Un archivo aparte, en la misma carpeta que el que se va a cambiar. Nace solo para su dueño, y
/// si no se llega a usar se borra al soltarlo.
#[derive(Debug)]
pub(crate) struct Temporary {
    path: PathBuf,
}

impl Temporary {
    /// Crea uno vacío. Antes quita los que dejó en esa carpeta una app que murió guardando.
    pub(crate) fn create(folder: &Path) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        remove_leftovers(folder);
        loop {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("{PREFIX}{}-{number}{SUFFIX}", std::process::id());
            let path = folder.join(name);
            match private().create_new(true).open(&path) {
                // De una app muerta que tenía el mismo número de proceso.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                created => {
                    created?;
                    return Ok(Self { path });
                }
            }
        }
    }

    /// Escribe el contenido y le pone lo que tenía el archivo original, que está en `path`.
    /// Devuelve lo que no se ha podido.
    pub(crate) fn write_like(
        &self,
        bytes: &[u8],
        original: &File,
        path: &Path,
    ) -> io::Result<Vec<NotKept>> {
        system::copy_everything_else(path, &self.path)?;
        let file = self.write(bytes)?;
        let mut not_kept = system::keep(original, &file)?;
        if system::other_names(original)? {
            not_kept.push(NotKept::OtherNames);
        }
        file.sync_all()?;
        Ok(not_kept)
    }

    /// Escribe el contenido de un archivo que no estaba, con los permisos que se digan.
    pub(crate) fn write_new(&self, bytes: &[u8], mode: Option<u32>) -> io::Result<()> {
        let file = self.write(bytes)?;
        if let Some(mode) = mode {
            system::set_mode(&file, mode)?;
        }
        file.sync_all()
    }

    fn write(&self, bytes: &[u8]) -> io::Result<File> {
        // Recién hecho, puede tenerlo un momento un antivirus.
        let mut file = insist(|| {
            let mut options = File::options();
            options.write(true).truncate(true).open(&self.path)
        })?;
        file.write_all(bytes)?;
        Ok(file)
    }

    /// Lo pone en `path`, encima de lo que haya. Lo intenta una vez.
    pub(crate) fn replace(&self, path: &Path) -> io::Result<()> {
        fs::rename(&self.path, path)?;
        system::sync_folder(path);
        Ok(())
    }

    /// Lo pone en `path` si ahí no hay nada, o dice `false`.
    pub(crate) fn put_where_nothing_is(&self, path: &Path) -> io::Result<bool> {
        // Cambiarle el nombre quitaría lo que hubiera. Darle otro, no: falla.
        let is_put = insist(|| match fs::hard_link(&self.path, path) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
            // Hay discos sin enlaces duros, como los de memorias USB: se mira y se le cambia el
            // nombre, que deja un instante en medio.
            Err(_) if fs::symlink_metadata(path).is_ok() => Ok(false),
            Err(_) => fs::rename(&self.path, path).map(|()| true),
        })?;
        if is_put {
            system::sync_folder(path);
        }
        Ok(is_put)
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        // Si ya tiene otro nombre, no hay nada que borrar.
        let _ = fs::remove_file(&self.path);
    }
}

/// Si el disco de esa carpeta cambia por otro un archivo que está abierto. En Windows, los de
/// siempre (NTFS) sí; los de memorias USB (FAT) y algunos de red, no. Se prueba con dos vacíos.
pub(crate) fn replaces_open(folder: &Path) -> io::Result<bool> {
    let (new, old) = (Temporary::create(folder)?, Temporary::create(folder)?);
    let held = Open::Held.open(&old.path)?;
    let replaced = new.replace(&old.path);
    drop(held);
    match replaced {
        Err(error) if is_busy(&error) => Ok(false),
        replaced => replaced.map(|()| true),
    }
}

/// Para escribir un archivo que solo lea su dueño.
fn private() -> OpenOptions {
    let mut options = File::options();
    options.write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
}

/// Quita los que dejó una app que murió guardando. Si no se puede, da igual: es limpieza.
fn remove_leftovers(folder: &Path) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !name.to_str().is_some_and(is_temporary) {
            continue;
        }
        // Lo que da la lista de la carpeta puede ir atrasado en Windows.
        let path = entry.path();
        let is_old = fs::symlink_metadata(&path).is_ok_and(|found| {
            let age = system::last_used(&found).map(|when| when.elapsed());
            found.is_file() && matches!(age, Ok(Ok(age)) if age > LEFTOVER)
        });
        if is_old {
            let _ = fs::remove_file(path);
        }
    }
}

/// `true` si ese nombre solo lo ha podido poner [`Temporary::create`].
fn is_temporary(name: &str) -> bool {
    let numbers = name
        .strip_prefix(PREFIX)
        .and_then(|name| name.strip_suffix(SUFFIX))
        .and_then(|name| name.split_once('-'));
    let is_number = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    numbers.is_some_and(|(process, number)| is_number(process) && is_number(number))
}
