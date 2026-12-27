//! Una carpeta temporal que se borra sola.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::Duration;

/// Una carpeta temporal nueva, que se borra al soltarla.
///
/// En Windows no se puede borrar mientras un proceso la tenga como carpeta actual o se
/// ejecute desde ella, y uno recién matado aún la tiene un momento. Se reintenta durante
/// medio segundo; si ni así, se queda.
#[derive(Debug)]
pub(super) struct TempFolder(PathBuf);

impl TempFolder {
    pub(super) fn new() -> io::Result<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let process = std::process::id();
        loop {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("tg-fake-agent-{process}-{number}"));
            match fs::create_dir(&dir) {
                Ok(()) => return Ok(Self(dir)),
                // La dejó otro proceso con el mismo identificador.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        for _ in 0..20 {
            match fs::remove_dir_all(&self.0) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    thread::sleep(Duration::from_millis(25));
                }
                _ => break,
            }
        }
    }
}
