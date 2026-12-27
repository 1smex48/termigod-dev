//! Qué carpetas se quedaron a medio quitar.
//!
//! Git borra los archivos de uno en uno, y si algo lo corta quedan los demás. En Windows empieza
//! por el `.git` de la carpeta, y sin él no sabe ni de qué repositorio es. Por eso, antes de
//! empezar, se guarda al lado de los avisos de quién la usa (`RAÍZ/.uso`) un archivo con lo que
//! llevaba: que esté dice que hay que acabar de quitarla, y con él se puede.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::in_use::file_of;
use crate::place::{Place, is_missing};

/// El de una carpeta, esté o no.
pub(crate) struct Mark {
    file: PathBuf,
    /// El `.git` de la carpeta.
    git: PathBuf,
}

impl Mark {
    pub(crate) fn of(place: &Place, path: &Path) -> Self {
        let mut file = OsString::from(file_of(place, path));
        file.push(".quitando");
        Self {
            file: file.into(),
            git: path.join(".git"),
        }
    }

    /// Si se empezó a quitar.
    pub(crate) fn exists(&self) -> bool {
        !is_missing(&self.file)
    }

    /// Si a la carpeta le falta su `.git`.
    pub(crate) fn lacks_git(&self) -> bool {
        is_missing(&self.git)
    }

    /// Dice que se empieza a quitar.
    pub(crate) fn write(&self) -> io::Result<()> {
        let mut file = File::create(&self.file)?;
        file.write_all(&fs::read(&self.git)?)?;
        file.sync_all()
    }

    /// Le devuelve a la carpeta su `.git`, para que git pueda acabar.
    pub(crate) fn restore(&self) -> io::Result<()> {
        File::create_new(&self.git)?.write_all(&fs::read(&self.file)?)
    }

    /// Dice que ya no se está quitando.
    pub(crate) fn clear(&self) -> io::Result<()> {
        match fs::remove_file(&self.file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}
