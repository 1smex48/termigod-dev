//! Las copias de lo no guardado: una por archivo, en una carpeta de la app.
//!
//! Cada una es una línea de JSON, con todo lo que recuerda su [`Document`], y detrás el texto tal
//! cual. Así, al volver a abrir la app, se sigue donde se estaba: con la misma huella de lo que se
//! leyó, y si el archivo ha cambiado entretanto, se nota al guardar como siempre.

use std::fmt;
use std::fs::{self, DirBuilder, File};
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::disk::{self, Temporary};
use crate::document::{Document, Stored, TextFile};

#[cfg(test)]
mod tests;

/// La versión del formato.
const VERSION: u32 = 1;

/// Cómo acaba el nombre de una copia.
const SUFFIX: &str = ".unsaved";

/// Lo más que puede ocupar la línea de delante: dos rutas de las más largas que admite Windows,
/// con cada letra escrita como un número.
const MAX_HEADER: u64 = 1024 * 1024;

/// La línea de delante.
#[derive(Serialize, Deserialize)]
struct Header {
    version: u32,
    /// Cuántos bytes de texto van detrás, para saber si está entera.
    text_len: u64,
    #[serde(with = "Stored")]
    document: Document,
}

/// La carpeta de las copias. Solo la lee su dueño: en Linux y macOS nacen con sus permisos, y en
/// Windows tienen los de la carpeta en la que esté, que en la del usuario son los suyos.
#[derive(Debug, Clone)]
pub struct Drafts {
    folder: PathBuf,
}

/// Lo que hay en la carpeta de las copias.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DraftList {
    /// Las que se pueden recuperar, por orden de ruta.
    pub drafts: Vec<Draft>,
    /// Las que no se entienden, porque están dañadas o las escribió una versión posterior de la
    /// app, y las que no se dejan leer. No se borran.
    pub damaged: Vec<PathBuf>,
}

/// La copia de un archivo. No lleva el texto: se pide con [`Drafts::recover`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    /// De qué archivo es: la ruta con la que se abrió.
    pub path: PathBuf,
    /// Dónde está la copia.
    kept_in: PathBuf,
}

impl Draft {
    fn new(header: &Header, kept_in: PathBuf) -> Self {
        let path = header.document.path().to_owned();
        Self { path, kept_in }
    }
}

/// Por qué no se ha podido hacer algo con una copia. Su texto lleva la ruta del archivo o la de
/// la copia, y nunca lo que hay escrito.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DraftError {
    /// No se ha podido guardar la de este archivo. Sigue la anterior, si la había.
    NotKept {
        /// De qué archivo es.
        path: PathBuf,
        /// Lo que dijo el sistema.
        why: String,
    },
    /// No se ha podido leer o borrar.
    Unreachable {
        /// Dónde está.
        path: PathBuf,
        /// Lo que dijo el sistema.
        why: String,
    },
    /// No se entiende: está dañada o es de una versión posterior.
    Damaged {
        /// Dónde está.
        path: PathBuf,
    },
}

impl fmt::Display for DraftError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotKept { path, why } => {
                let path = path.display();
                write!(
                    f,
                    "no se puede guardar una copia de lo que falta por guardar en «{path}»: {why}"
                )
            }
            Self::Unreachable { path, why } => {
                write!(f, "no se llega a la copia «{}»: {why}", path.display())
            }
            Self::Damaged { path } => {
                write!(f, "no se entiende la copia «{}»", path.display())
            }
        }
    }
}

impl std::error::Error for DraftError {}

impl Drafts {
    /// Las de esa carpeta, que es solo para esto. Se crea al guardar la primera.
    pub fn new(folder: impl Into<PathBuf>) -> Self {
        Self {
            folder: folder.into(),
        }
    }

    /// Guarda una copia de lo que hay escrito y no se ha guardado. Sustituye a la que hubiera de
    /// ese archivo, aunque fuera de otra vez: antes se mira si la tiene, con [`Drafts::of`].
    pub fn keep(&self, document: &Document, text: &str) -> Result<(), DraftError> {
        self.write(document, text)
            .map_err(|error| DraftError::NotKept {
                path: document.path().to_owned(),
                why: error.to_string(),
            })
    }

    fn write(&self, document: &Document, text: &str) -> io::Result<()> {
        let mut bytes = serde_json::to_vec(&Header {
            version: VERSION,
            text_len: text.len() as u64,
            document: document.clone(),
        })?;
        bytes.push(b'\n');
        bytes.extend_from_slice(text.as_bytes());

        let mut folders = DirBuilder::new();
        folders.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut folders, 0o700);
        folders.create(&self.folder)?;
        let temporary = Temporary::create(&self.folder)?;
        temporary.write_new(&bytes, None)?;
        let place = self.place(document);
        disk::insist(|| temporary.replace(&place))
            .map_err(|error| disk::why_not_replaced(&place, error))
    }

    /// Borra la de ese archivo, si la hay: se ha guardado, o no se quiere.
    pub fn discard(&self, document: &Document) -> Result<(), DraftError> {
        remove(&self.place(document))
    }

    /// La de ese archivo, si la hay. **Se mira antes de dejar editarlo**, porque [`Drafts::keep`]
    /// la quita. Con las rutas de [`Drafts::list`] no basta: a un archivo se llega por varias.
    ///
    /// Si está y no se entiende, es [`DraftError::Damaged`]. No espera por si otra app la está
    /// cambiando en ese instante: sería una décima de segundo cada vez que se abre un archivo.
    pub fn of(&self, document: &Document) -> Result<Option<Draft>, DraftError> {
        let kept_in = self.place(document);
        if let Err(error) = fs::symlink_metadata(&kept_in)
            && disk::is_missing(&kept_in, &error)
        {
            return Ok(None);
        }
        let (header, _) = self.open(&kept_in)?;
        Ok(Some(Draft::new(&header, kept_in)))
    }

    /// Las que hay. Que no esté la carpeta es que no hay ninguna.
    pub fn list(&self) -> Result<DraftList, DraftError> {
        let entries = match fs::read_dir(&self.folder) {
            Err(error) if disk::is_missing(&self.folder, &error) => {
                return Ok(DraftList::default());
            }
            entries => entries.map_err(|error| unreachable(&self.folder, &error))?,
        };
        let mut list = DraftList::default();
        for entry in entries {
            let kept_in = entry
                .map_err(|error| unreachable(&self.folder, &error))?
                .path();
            if !kept_in.to_str().is_some_and(|path| path.ends_with(SUFFIX)) {
                continue;
            }
            match self.open(&kept_in) {
                Ok((header, _)) => list.drafts.push(Draft::new(&header, kept_in)),
                // La ha borrado otro mientras se miraba, o no se puede leer: no se sabe si vale.
                Err(DraftError::Unreachable { .. }) if !kept_in.exists() => {}
                Err(_) => list.damaged.push(kept_in),
            }
        }
        list.drafts.sort_by(|one, other| one.path.cmp(&other.path));
        list.damaged.sort();
        Ok(list)
    }

    /// Recupera una: el texto tal como estaba y el documento con el que se guarda. No la borra.
    ///
    /// Si el archivo ya tiene ese texto, porque la app murió después de guardarlo y antes de
    /// borrar la copia, no hay nada que recuperar: la borra y devuelve `None`.
    pub fn recover(&self, draft: &Draft) -> Result<Option<TextFile>, DraftError> {
        let kept_in = &draft.kept_in;
        let (header, mut rest) = self.open(kept_in)?;
        let mut bytes = Vec::new();
        rest.read_to_end(&mut bytes)
            .map_err(|error| unreachable(kept_in, &error))?;
        let damaged = || DraftError::Damaged {
            path: kept_in.clone(),
        };
        if bytes.len() as u64 != header.text_len {
            return Err(damaged());
        }
        let text = String::from_utf8(bytes).map_err(|_| damaged())?;
        let document = header.document;
        // Si no se puede mirar, se recupera: no se pierde nada por enseñarlo.
        if document.has(&text).unwrap_or(false) {
            remove(kept_in)?;
            return Ok(None);
        }
        Ok(Some(TextFile { document, text }))
    }

    /// Lee la línea de delante y deja lo demás por leer.
    fn open(&self, kept_in: &Path) -> Result<(Header, BufReader<File>), DraftError> {
        let read = || {
            let mut file = BufReader::new(disk::insist(|| File::open(kept_in))?);
            let mut line = Vec::new();
            (&mut file).take(MAX_HEADER).read_until(b'\n', &mut line)?;
            Ok((line, file))
        };
        let (line, file) = read().map_err(|error| unreachable(kept_in, &error))?;
        // El motivo que da `serde` puede llevar un trozo de lo que ha leído.
        let header = serde_json::from_slice::<Header>(&line)
            .ok()
            .filter(|header| header.version == VERSION)
            // Con otro nombre no la encontraría quien la quisiera borrar.
            .filter(|header| self.place(&header.document) == kept_in);
        match header {
            Some(header) => Ok((header, file)),
            None => Err(DraftError::Damaged {
                path: kept_in.to_owned(),
            }),
        }
    }

    /// Dónde va la de un archivo. El nombre es la huella de su ruta: dos archivos que se llaman
    /// igual no se pisan, y en él no hay nada que pueda salir de la carpeta.
    fn place(&self, document: &Document) -> PathBuf {
        let hash = Sha256::digest(path_bytes(document.real()));
        let mut name = String::new();
        for byte in hash {
            name.push_str(&format!("{byte:02x}"));
        }
        name.push_str(SUFFIX);
        self.folder.join(name)
    }
}

/// Los de una ruta, los mismos en cualquier versión de Rust: los que da `std` sin convertir
/// pueden cambiar de una a otra.
fn path_bytes(path: &Path) -> Vec<u8> {
    #[cfg(unix)]
    return std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str()).to_vec();
    #[cfg(windows)]
    std::os::windows::ffi::OsStrExt::encode_wide(path.as_os_str())
        .flat_map(u16::to_le_bytes)
        .collect()
}

fn remove(kept_in: &Path) -> Result<(), DraftError> {
    match disk::insist(|| match fs::remove_file(kept_in) {
        // No se espera por si aparece: que no esté es lo que se quería.
        Err(error) if disk::is_missing(kept_in, &error) => Ok(()),
        removed => removed,
    }) {
        Ok(()) => Ok(()),
        Err(error) => Err(unreachable(kept_in, &error)),
    }
}

fn unreachable(path: &Path, error: &io::Error) -> DraftError {
    DraftError::Unreachable {
        path: path.to_owned(),
        why: error.to_string(),
    }
}
