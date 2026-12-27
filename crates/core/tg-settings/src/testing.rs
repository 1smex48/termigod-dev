//! Lo que comparten los tests de este crate.

use std::fs;
use std::path::{Path, PathBuf};

/// Una carpeta vacía dentro de la carpeta temporal del sistema, que se borra al
/// soltarla.
pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    /// `label` tiene que ser distinto en cada test: da nombre a la carpeta.
    pub fn new(label: &str) -> Self {
        let name = format!("tg-settings-{}-{label}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}
