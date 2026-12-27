//! Quién está usando cada carpeta, también si es otra ventana de Termigod.
//!
//! Son archivos bloqueados, uno por carpeta, y el bloqueo lo suelta el sistema si la app
//! muere: no hay que adivinar si un aviso escrito en un archivo sigue valiendo. Están en una
//! carpeta aparte, `.uso`, porque dentro del worktree estorbarían a quien lo borra.
//!
//! **No se borran nunca**: están vacíos, y borrar uno mientras otra app lo abre dejaría a
//! las dos con un bloqueo cada una.

use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use crate::place::Place;
use crate::{Error, Result};

/// Mientras exista, nadie puede quitar la carpeta: ni esta app ni otra que esté abierta. Lo
/// tiene cada sesión que esté en marcha en ella.
#[derive(Debug)]
pub struct InUse {
    _file: Option<Locked>,
}

impl InUse {
    /// Uno que no protege nada, para un [`WorktreeProvider`](crate::WorktreeProvider) de
    /// mentira.
    pub fn nothing() -> Self {
        Self { _file: None }
    }
}

/// Un archivo bloqueado. Al soltarlo se desbloquea, y no solo se cierra: en Linux y macOS, un
/// programa que se esté lanzando en ese instante tiene una copia, y seguiría bloqueado.
#[derive(Debug)]
pub(crate) struct Locked(File);

impl Drop for Locked {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// La carpeta es solo de quien lo tiene: la está creando o quitando.
#[derive(Debug)]
pub(crate) struct Claim {
    file: Locked,
    path: PathBuf,
}

impl Claim {
    /// Se la queda, o `None` si la está usando alguien.
    pub(crate) fn take(place: &Place, path: &Path) -> Result<Option<Self>> {
        let file = open_of(place, path)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self {
                file: Locked(file),
                path: path.to_owned(),
            })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(failed(path, &error)),
        }
    }

    /// La deja en uso. Entre una cosa y otra hay un instante en que está libre, y si otra app
    /// se la queda es un error.
    pub(crate) fn into_use(self) -> Result<InUse> {
        let path = self.path;
        // En la misma apertura no se puede cambiar un bloqueo por otro en todos los sistemas.
        let file = self.file.0.try_clone();
        drop(self.file);
        share(file.map_err(|error| failed(&path, &error))?, &path)
    }
}

/// El turno de un repositorio, para crear y quitar worktrees: git falla si crea uno mientras se
/// crea o se quita otro. Lo suelta al soltar lo que devuelve.
pub(crate) fn turn(place: &Place, repository: &str) -> Result<Locked> {
    /// Lo mismo que puede tardar git en borrar uno.
    const PATIENCE: Duration = Duration::from_secs(600);
    let path = place.root().join(repository);
    let file = open(&place.root().join(".uso").join(repository));
    let file = file.map_err(|error| failed(&path, &error))?;
    let start = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Locked(file)),
            Err(TryLockError::WouldBlock) if start.elapsed() < PATIENCE => {
                thread::sleep(Duration::from_millis(10));
            }
            Err(TryLockError::WouldBlock) => return Err(Error::InUse(path)),
            Err(TryLockError::Error(error)) => return Err(failed(&path, &error)),
        }
    }
}

/// Apunta que alguien usa la carpeta. Pueden ser varios a la vez.
pub(crate) fn take(place: &Place, path: &Path) -> Result<InUse> {
    share(open_of(place, path)?, path)
}

/// Si alguien la está creando o quitando ahora mismo.
pub(crate) fn is_claimed(place: &Place, path: &Path) -> bool {
    // Si no está el archivo no la ha usado nadie. Mirar no lo crea.
    let Ok(file) = File::open(file_of(place, path)) else {
        return false;
    };
    matches!(share(file, path), Err(Error::InUse(_)))
}

fn share(file: File, path: &Path) -> Result<InUse> {
    match file.try_lock_shared() {
        Ok(()) => Ok(InUse {
            _file: Some(Locked(file)),
        }),
        Err(TryLockError::WouldBlock) => Err(Error::InUse(path.to_owned())),
        Err(TryLockError::Error(error)) => Err(failed(path, &error)),
    }
}

/// `RAÍZ/.uso/REPOSITORIO.TAREA`. Ninguno de los dos nombres lleva un punto.
pub(crate) fn file_of(place: &Place, path: &Path) -> PathBuf {
    let name = |path: Option<&Path>| {
        let name = path.and_then(Path::file_name).unwrap_or_default();
        name.to_string_lossy().into_owned()
    };
    let name = format!("{}.{}", name(path.parent()), name(Some(path)));
    place.root().join(".uso").join(name)
}

fn open_of(place: &Place, path: &Path) -> Result<File> {
    open(&file_of(place, path)).map_err(|error| failed(path, &error))
}

fn open(file: &Path) -> io::Result<File> {
    fs::create_dir_all(file.parent().unwrap_or(file))?;
    // Está vacío y se queda vacío.
    let mut options = File::options();
    options.append(true).create(true).read(true).open(file)
}

fn failed(path: &Path, error: &io::Error) -> Error {
    let what = format!("apuntar quién usa «{}»", path.display());
    Error::Disk(what, error.to_string())
}
