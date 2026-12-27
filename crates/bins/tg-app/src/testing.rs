//! Lo que comparten los tests.

use std::fs;
use std::path::{Path, PathBuf};

/// Una carpeta propia y vacía, que se borra al soltarla.
pub(crate) struct Folder(PathBuf);

impl Folder {
    /// `name` la distingue de las de los demás tests.
    pub(crate) fn new(name: &str) -> Self {
        let folder = format!("tg-app-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // Si no se puede, se queda en la carpeta temporal del sistema.
        _ = fs::remove_dir_all(&self.0);
    }
}
