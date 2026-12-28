//! Un archivo abierto: lo que hay que recordar de él para guardarlo y para saber si ha cambiado.

use std::fmt;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::thread;

use serde::{Deserialize, Serialize};

use crate::disk::{self, Fingerprint, Found, NotKept, Open, Temporary, Watched};
use crate::text::{self, NotEditable, Shape};

#[cfg(test)]
mod tests;

/// Lo más que puede ocupar un archivo para abrirlo: 50 MB.
///
/// Guardar no tiene tope: lo que alguien ha escrito no se rechaza por largo.
pub const MAX_BYTES: u64 = 50 * 1024 * 1024;

/// Lo que ha salido de abrir una ruta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Opened {
    /// Un texto, listo para editar.
    Text(TextFile),
    /// Algo que no se puede editar. No es un error: se dice en lugar del texto.
    NotEditable(NotEditable),
}

/// Un texto y el archivo del que ha salido.
#[derive(Clone, PartialEq, Eq)]
pub struct TextFile {
    /// Con lo que se guarda. Hay que quedárselo mientras el archivo esté abierto.
    pub document: Document,
    /// Lo que hay escrito, sin la marca BOM y con sus saltos de línea tal como están: puede
    /// llevar `\r\n`.
    pub text: String,
}

/// Sin el texto, que es del usuario.
impl fmt::Debug for TextFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TextFile")
            .field("document", &self.document)
            .finish_non_exhaustive()
    }
}

/// Un archivo que se ha abierto. No lleva su texto: recuerda cómo era lo que se leyó, y con eso
/// lo guarda sin pisar lo de otro.
///
/// Después de guardar sigue valiendo, y lo que recuerda es ya lo nuevo.
#[derive(Clone, PartialEq, Eq)]
pub struct Document {
    /// La ruta que se pidió, completa.
    path: PathBuf,
    /// La del archivo, sin enlaces, al abrirlo. No cambia: dice cuál es su copia de lo no
    /// guardado.
    real: PathBuf,
    /// La huella de lo último que se leyó o se guardó.
    seen: Fingerprint,
    shape: Shape,
    /// Los permisos que tenía en Linux o macOS, por si hay que volver a crearlo.
    mode: Option<u32>,
}

/// Cómo va un [`Document`] en la copia de lo no guardado. Aparte, para que nadie de fuera pueda
/// hacer uno sin haber abierto el archivo.
#[derive(Serialize, Deserialize)]
#[serde(remote = "Document")]
pub(crate) struct Stored {
    #[serde(with = "exact_path")]
    path: PathBuf,
    #[serde(with = "exact_path")]
    real: PathBuf,
    seen: Fingerprint,
    shape: Shape,
    mode: Option<u32>,
}

impl fmt::Debug for Document {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Document")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

/// Qué hay en el disco, comparado con lo último que se leyó o se guardó.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnDisk {
    /// Lo mismo, aunque tenga otra fecha o sea otro archivo.
    Same,
    /// Otra cosa.
    Changed,
    /// Nada: lo han borrado, o le han cambiado el nombre a él o a su carpeta.
    Gone,
}

/// No se puede saber qué hay en un archivo: falta permiso, lo tiene otro programa o no se llega
/// a su disco. Un rato después puede que sí.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreadable {
    /// Cuál.
    pub path: PathBuf,
    /// Lo que dijo el sistema.
    pub why: String,
}

impl fmt::Display for Unreadable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "no se puede leer «{}»: {}",
            self.path.display(),
            self.why
        )
    }
}

impl std::error::Error for Unreadable {}

/// Por qué no se ha guardado. En el disco sigue lo que hubiera.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveError {
    /// Otro ha cambiado el archivo desde que se leyó.
    Changed {
        /// Cuál.
        path: PathBuf,
    },
    /// Ya no está.
    Gone {
        /// Cuál.
        path: PathBuf,
    },
    /// Es de solo lectura, o no hay permiso para cambiarlo.
    ReadOnly {
        /// Cuál.
        path: PathBuf,
    },
    /// No se ha podido: el disco está lleno, lo tiene otro programa, no se puede escribir en su
    /// carpeta…
    NotSaved {
        /// Cuál.
        path: PathBuf,
        /// Lo que dijo el sistema.
        why: String,
    },
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Changed { path } => {
                let path = path.display();
                write!(
                    f,
                    "«{path}» ha cambiado desde que se abrió, y no se ha guardado encima"
                )
            }
            Self::Gone { path } => write!(f, "«{}» ya no está", path.display()),
            Self::ReadOnly { path } => {
                write!(f, "«{}» es de solo lectura", path.display())
            }
            Self::NotSaved { path, why } => {
                write!(f, "no se puede guardar «{}»: {why}", path.display())
            }
        }
    }
}

impl std::error::Error for SaveError {}

/// Por qué se deja de guardar, todavía sin la ruta.
#[derive(Debug)]
enum Stop {
    Changed,
    Gone,
    ReadOnly,
    Failed(io::Error),
}

impl From<io::Error> for Stop {
    fn from(error: io::Error) -> Self {
        Self::Failed(error)
    }
}

/// Por dónde va guardar. En los tests se para en cada sitio, como si ahí muriera el proceso, se
/// llenara el disco u otro cambiara el archivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// Se ha mirado que el disco tiene lo que se leyó.
    Checked,
    /// Está el archivo aparte, vacío.
    Created,
    /// Lo nuevo está escrito en él.
    Written,
    /// Se ha vuelto a leer el de antes. Falta ver que siga siendo ese y cambiarle el nombre al
    /// nuevo.
    Ready,
}

/// Cuántas veces se vuelve a leer el archivo porque parece otro. Si aun así lo sigue pareciendo, y
/// siempre tiene lo que se leyó al abrirlo, es que el disco no sabe decir cuál es cada uno, y se
/// guarda.
const LOOKS: u32 = 3;

/// Abre un archivo de texto. Un enlace se sigue.
///
/// Si otro lo está escribiendo en ese momento, sale lo que haya: al preguntar después,
/// [`Document::check`] dice que ha cambiado, y guardar no lo pisa.
pub fn open(path: &Path) -> Result<Opened, Unreadable> {
    open_up_to(path, MAX_BYTES)
}

fn open_up_to(path: &Path, most: u64) -> Result<Opened, Unreadable> {
    let unreadable = |error: io::Error| Unreadable {
        path: path.to_owned(),
        why: error.to_string(),
    };
    // Completa: si no, cambiaría de archivo si cambia la carpeta del proceso.
    let path = std::path::absolute(path).map_err(unreadable)?;
    let read = |file: File| {
        let mut bytes = Vec::new();
        (&file)
            .take(most.saturating_add(1))
            .read_to_end(&mut bytes)?;
        Ok((bytes, disk::mode(&file.metadata()?)))
    };
    let (real, (bytes, mode)) = match disk::find(&path, Open::Shared, read).map_err(unreadable)? {
        Found::Nothing => return Ok(Opened::NotEditable(NotEditable::Missing)),
        Found::SomethingElse => return Ok(Opened::NotEditable(NotEditable::NotAFile)),
        Found::File(real, read) => (real, read),
    };
    if bytes.len() as u64 > most {
        return Ok(Opened::NotEditable(NotEditable::TooBig));
    }
    let seen = Fingerprint::of(&bytes);
    let (shape, text) = match text::decode(bytes) {
        Ok(decoded) => decoded,
        Err(why) => return Ok(Opened::NotEditable(why)),
    };
    let document = Document {
        path,
        real,
        seen,
        shape,
        mode,
    };
    Ok(Opened::Text(TextFile { document, text }))
}

impl Document {
    /// La ruta que se pidió abrir, completa. Si es un enlace, la del enlace.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// La del archivo, sin enlaces.
    pub(crate) fn real(&self) -> &Path {
        &self.real
    }

    /// Mira si el archivo sigue como se leyó o se guardó. Lo lee entero: la fecha y el tamaño
    /// pueden ser los mismos con otra cosa dentro.
    pub fn check(&self) -> Result<OnDisk, Unreadable> {
        let found = self.look(self.seen.len(), Open::Shared);
        let found = found.map_err(|error| Unreadable {
            path: self.path.clone(),
            why: error.to_string(),
        })?;
        Ok(match found {
            Found::Nothing => OnDisk::Gone,
            Found::File(_, (found, _)) if found == self.seen => OnDisk::Same,
            Found::File(..) | Found::SomethingElse => OnDisk::Changed,
        })
    }

    /// `true` si en el disco está ya ese texto, tal como se guardaría.
    pub(crate) fn has(&self, text: &str) -> io::Result<bool> {
        let wanted = Fingerprint::of(&self.shape.encode(text));
        let found = self.look(wanted.len(), Open::Shared)?;
        Ok(matches!(found, Found::File(_, (found, _)) if found == wanted))
    }

    /// La huella de lo que hay, y el archivo, abierto como diga `open`. De uno que pasa de `most`
    /// bytes no se lee el resto, porque ya no es ninguno de los que se buscan.
    fn look(&self, most: u64, open: Open) -> io::Result<Found<(Fingerprint, Watched)>> {
        disk::find(&self.path, open, |file| {
            let watched = Watched::new(file);
            let found = Fingerprint::read(watched.file().take(most.saturating_add(1)))?;
            Ok((found, watched))
        })
    }

    /// Guarda ese texto en el archivo, si en el disco sigue lo último que se leyó o se guardó. Un
    /// enlace se sigue y se queda como está.
    ///
    /// Al volver, quien lea lee ya lo nuevo. Si en el disco ya estaba, no se escribe nada.
    ///
    /// Devuelve lo que no se ha podido conservar del archivo de antes, que casi siempre es nada.
    /// **En Windows no dice dos cosas**, porque no las puede saber: si el archivo tenía permisos
    /// puestos a mano, pasa a tener los de su carpeta, y si era de otro, es de quien guarda (nota
    /// 0022, punto 5).
    pub fn save(&mut self, text: &str) -> Result<Vec<NotKept>, SaveError> {
        self.save_in_steps(text, &mut |_| Ok(()))
    }

    fn save_in_steps(
        &mut self,
        text: &str,
        at: &mut dyn FnMut(Step) -> io::Result<()>,
    ) -> Result<Vec<NotKept>, SaveError> {
        self.try_save(text, at).map_err(|stop| {
            let is_missing =
                matches!(&stop, Stop::Failed(error) if disk::is_missing(&self.path, error));
            // Lo han borrado a la mitad: es lo mismo que si no hubiera estado.
            if is_missing && matches!(self.look(0, Open::Shared), Ok(Found::Nothing)) {
                return self.explain(Stop::Gone);
            }
            self.explain(stop)
        })
    }

    fn explain(&self, stop: Stop) -> SaveError {
        let path = self.path.clone();
        match stop {
            Stop::Changed => SaveError::Changed { path },
            Stop::Gone => SaveError::Gone { path },
            Stop::ReadOnly => SaveError::ReadOnly { path },
            Stop::Failed(error) => {
                let why = error.to_string();
                SaveError::NotSaved { path, why }
            }
        }
    }

    fn try_save(
        &mut self,
        text: &str,
        at: &mut dyn FnMut(Step) -> io::Result<()>,
    ) -> Result<Vec<NotKept>, Stop> {
        let bytes = self.shape.encode(text);
        let new = Fingerprint::of(&bytes);
        let Some((real, _)) = self.unchanged(new, Open::Shared)? else {
            self.seen = new;
            return Ok(Vec::new());
        };
        at(Step::Checked)?;

        // Cambiar un archivo por otro no pide permiso para escribir en él: se comprueba aquí.
        let original = disk::open_to_write(&real).map_err(|error| match error.kind() {
            io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => Stop::ReadOnly,
            _ => Stop::Failed(error),
        })?;
        let mode = disk::mode(&original.metadata()?);
        let folder = disk::folder_of(&real)?;
        let temporary = Temporary::create(folder)?;
        at(Step::Created)?;
        let not_kept = temporary.write_like(&bytes, &original, &real)?;
        drop(original);
        at(Step::Written)?;

        // Se vuelve a leer, y cada vez que se intenta: escribir ha llevado su tiempo, y mientras se
        // espera a que otro lo suelte, puede cambiarlo. Desde que se abre para leerlo, en Windows
        // nadie puede escribir en él.
        let (mut tries, mut looks) = (0, 0);
        let mut replaces_open = None;
        loop {
            let watched = match self.unchanged(new, Open::Held)? {
                Some((now, watched)) if now == real => watched,
                Some(_) => return Err(Stop::Changed),
                None => {
                    self.seen = new;
                    return Ok(Vec::new());
                }
            };
            at(Step::Ready)?;
            // Leerlo también lleva su tiempo, más cuanto más ocupa, y entretanto otro ha podido
            // poner uno nuevo en su sitio, o escribir en él donde no se le puede impedir. Lo que
            // queda sin mirar es lo que tarda el cambio de nombre: décimas de milisegundo.
            if looks < LOOKS && !watched.is_still_at(&self.path) {
                looks += 1;
                continue;
            }
            let mut replaced = temporary.replace(&real);
            if replaced.as_ref().is_err_and(disk::is_busy) {
                // Lo tiene otro, o es un disco que no cambia por otro un archivo abierto, tampoco
                // si lo tiene abierto quien lo cambia. Solo en esos se suelta antes: en los demás,
                // soltarlo deja sitio a que otro escriba justo ahí.
                let can = match replaces_open {
                    Some(can) => can,
                    None => disk::replaces_open(folder)?,
                };
                replaces_open = Some(can);
                if !can {
                    drop(watched);
                    replaced = temporary.replace(&real);
                }
            }
            match replaced {
                Err(error) if disk::is_busy(&error) && tries < disk::TRIES => {
                    tries += 1;
                    thread::sleep(disk::PAUSE);
                }
                Err(error) => return Err(disk::why_not_replaced(&real, error).into()),
                Ok(()) => break,
            }
        }
        self.seen = new;
        self.mode = mode;
        Ok(not_kept)
    }

    /// Dónde está el archivo si sigue como se leyó, y abierto como diga `open`, o `None` si ya
    /// tiene lo nuevo.
    fn unchanged(&self, new: Fingerprint, open: Open) -> Result<Option<(PathBuf, Watched)>, Stop> {
        match self.look(self.seen.len().max(new.len()), open)? {
            Found::Nothing => Err(Stop::Gone),
            Found::File(_, (found, _)) if found == new => Ok(None),
            Found::File(real, (found, watched)) if found == self.seen => Ok(Some((real, watched))),
            Found::File(..) | Found::SomethingElse => Err(Stop::Changed),
        }
    }

    /// Guarda ese texto en un archivo que ya no está, con los permisos que tenía en Linux y macOS.
    /// Si entretanto ha vuelto a haber algo, es [`SaveError::Changed`] y no se toca.
    ///
    /// **No crea la carpeta** si tampoco está: puede ser la de una tarea que se acaba de quitar.
    pub fn recreate(&mut self, text: &str) -> Result<(), SaveError> {
        let recreated = self.try_recreate(text, &mut |_| Ok(()));
        recreated.map_err(|stop| self.explain(stop))
    }

    fn try_recreate(
        &mut self,
        text: &str,
        at: &mut dyn FnMut(Step) -> io::Result<()>,
    ) -> Result<(), Stop> {
        let bytes = self.shape.encode(text);
        let new = Fingerprint::of(&bytes);
        match self.look(new.len(), Open::Shared)? {
            Found::Nothing => {
                // Si era un enlace, sigue llevando al mismo sitio, donde ya no hay nada.
                let real = disk::follow(&self.path);
                let temporary = Temporary::create(disk::folder_of(&real)?)?;
                temporary.write_new(&bytes, self.mode)?;
                at(Step::Written)?;
                if !temporary.put_where_nothing_is(&real)? {
                    return Err(Stop::Changed);
                }
            }
            Found::File(_, (found, _)) if found == new => {}
            Found::File(..) | Found::SomethingElse => return Err(Stop::Changed),
        }
        self.seen = new;
        Ok(())
    }
}

/// Una ruta tal como es, también si no es texto que se pueda escribir. `serde` rechaza esas con
/// un `PathBuf`, y con un `OsString` no.
mod exact_path {
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};

    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(path: &Path, serializer: S) -> Result<S::Ok, S::Error> {
        path.as_os_str().serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<PathBuf, D::Error> {
        OsString::deserialize(deserializer).map(PathBuf::from)
    }
}
