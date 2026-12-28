//! Lo que comparten los tests de este crate.

use std::fs::{self, File, FileTimes};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::disk::insist;
use crate::{Document, Opened, TextFile};

/// Una carpeta vacía dentro de la temporal del sistema, que se borra al soltarla.
pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    /// `label` tiene que ser distinto en cada test: da nombre a la carpeta.
    pub fn new(label: &str) -> Self {
        let name = format!("tg-doc-{}-{label}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Escribe un archivo y dice su ruta.
    pub fn file(&self, name: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
        let path = self.path.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }

    /// Los nombres de lo que hay, en orden.
    pub fn names(&self) -> Vec<String> {
        names(&self.path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

pub fn names(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).unwrap();
    let mut names: Vec<_> = entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// Abre un archivo que se puede editar.
#[track_caller]
pub fn open(path: &Path) -> (Document, String) {
    match crate::open(path).unwrap() {
        Opened::Text(TextFile { document, text }) => (document, text),
        Opened::NotEditable(why) => panic!("no se puede editar: {why:?}"),
    }
}

/// Le pone a un archivo la fecha de hace dos horas y dice cuál. En Windows, también la de creación.
pub fn make_old(path: &Path) -> SystemTime {
    let then = SystemTime::now() - Duration::from_secs(2 * 3600);
    let times = FileTimes::new().set_modified(then);
    #[cfg(windows)]
    let times = std::os::windows::fs::FileTimesExt::set_created(times, then);
    // Recién escrito, puede tenerlo un momento un antivirus.
    let file = insist(|| File::options().write(true).open(path)).unwrap();
    file.set_times(times).unwrap();
    fs::metadata(path).unwrap().modified().unwrap()
}

/// Lo que comparte con los demás un programa de Windows al abrir un archivo.
#[cfg(windows)]
pub mod share {
    pub const NOTHING: u32 = 0;
    pub const READ: u32 = 1;
    pub const WRITE: u32 = 2;
}

/// Lo abre para leer como otro programa, que solo comparte lo que se diga.
#[cfg(windows)]
pub fn other_program(path: &Path, share: u32) -> File {
    let mut options = File::options();
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, share);
    insist(|| options.read(true).open(path)).unwrap()
}

/// Lo tiene un momento otro programa, sin compartir nada, mientras se hace `work`.
#[cfg(windows)]
pub fn while_held<T>(path: &Path, work: impl FnOnce() -> T) -> T {
    let other = other_program(path, share::NOTHING);
    std::thread::scope(|scope| {
        scope.spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            drop(other);
        });
        work()
    })
}

/// Un enlace a un archivo, o `false` si aquí no se pueden hacer: en Windows piden un permiso.
pub fn symlink(target: &Path, link: &Path) -> bool {
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(target, link);
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(target, link);
    match made {
        Ok(()) => true,
        // 1314: a este usuario le falta el privilegio.
        Err(error) if cfg!(windows) && error.raw_os_error() == Some(1314) => {
            eprintln!("sin comprobar: aquí no se pueden crear enlaces");
            false
        }
        Err(error) => panic!("{error}"),
    }
}

/// Lo que hay en un archivo que otro puede estar cambiando en ese momento por uno nuevo: en
/// Windows, a veces no se deja abrir.
pub fn read_while_replaced(path: &Path) -> io::Result<Vec<u8>> {
    insist(|| fs::read(path))
}

/// Números al azar, siempre los mismos (xorshift64*).
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    pub fn below(&mut self, limit: usize) -> usize {
        (self.next() >> 33) as usize % limit
    }

    pub fn pick<T: Copy>(&mut self, options: &[T]) -> T {
        options[self.below(options.len())]
    }

    /// Un texto con los tres saltos de línea y letras de varios bytes.
    pub fn text(&mut self) -> String {
        let pieces = [
            "a", "ñ", "日", "😀", "\n", "\r\n", "\r", " ", "fin", "\u{feff}",
        ];
        let count = self.below(40);
        (0..count).map(|_| self.pick(&pieces)).collect()
    }
}

/// Otro nombre para una carpeta: un enlace o, en Windows, una unión, que no pide permiso.
pub fn link_folder(target: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    {
        let mut command = std::process::Command::new("cmd");
        command.args(["/C", "mklink", "/J"]).arg(link).arg(target);
        assert!(command.output().unwrap().status.success(), "mklink /J");
    }
}

/// Quita lo que puso [`link_folder`], y no lo que hay en la carpeta a la que lleva.
pub fn unlink_folder(link: &Path) {
    let removed = if cfg!(windows) {
        fs::remove_dir(link)
    } else {
        fs::remove_file(link)
    };
    removed.unwrap();
}
