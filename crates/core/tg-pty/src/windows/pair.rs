//! El par de ConPTY empaquetado: comprobarlo, cargarlo y sus cuatro funciones.
//!
//! Se carga siempre de la carpeta que diga quien crea el sistema, por su ruta
//! completa, y una sola vez por proceso. Lo que no sea exactamente la versión
//! fijada es un error: el ConPTY de Windows no se usa nunca, porque desordena
//! la salida sincronizada y contesta por su cuenta a las consultas (nota 0003,
//! trampas 16 a 18).

use std::ffi::{CStr, OsString, c_void};
use std::fmt;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{AsRawHandle, BorrowedHandle, OwnedHandle, RawHandle};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::{Mutex, OnceLock, PoisonError};

use windows_sys::Win32::Foundation::{FreeLibrary, HANDLE, HMODULE};
use windows_sys::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
};
use windows_sys::Win32::System::Console::{COORD, HPCON};
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleHandleW, GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
    LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows_sys::Win32::System::Threading::{PROCESS_NAME_WIN32, QueryFullProcessImageNameW};
use windows_sys::core::HRESULT;
use windows_sys::w;

use crate::{Error, Result};

/// La versión de los dos archivos del paquete 1.25.261109001 (nota 0003,
/// «Decisiones (2026-12-17)», punto 2). Subir de paquete es cambiarla aquí y en
/// `xtask/src/native.rs`, y volver a mirar [`Pair::host_of`].
const VERSION: Version = Version([1, 25, 2611, 9001]);

const DLL: &str = "conpty.dll";
const HOST: &str = "OpenConsole.exe";

const LOAD: &str = "cargar el par de ConPTY";

// Las firmas son las de `conpty.h`, la cabecera que viene con el par.
type CreateFn = unsafe extern "system" fn(COORD, HANDLE, HANDLE, u32, *mut HPCON) -> HRESULT;
type ResizeFn = unsafe extern "system" fn(HPCON, COORD) -> HRESULT;
type ReleaseFn = unsafe extern "system" fn(HPCON) -> HRESULT;
type CloseFn = unsafe extern "system" fn(HPCON);

/// El par, ya cargado. No se descarga nunca: cerrar un pseudoterminal va en
/// otro hilo, que puede estar dentro de la DLL en cualquier momento.
pub(super) struct Pair {
    pub(super) create: CreateFn,
    pub(super) resize: ResizeFn,
    pub(super) release: ReleaseFn,
    pub(super) close: CloseFn,
    /// La carpeta, resuelta, para saber si piden otra.
    dir: PathBuf,
    /// El `OpenConsole.exe` de esa carpeta, resuelto.
    host: PathBuf,
}

/// Carga el par de `dir`, o da el que ya está cargado si es el mismo.
pub(super) fn load(dir: &Path) -> Result<&'static Pair> {
    static PAIR: OnceLock<Pair> = OnceLock::new();
    static LOADING: Mutex<()> = Mutex::new(());

    // Una ruta a medias dependería de la carpeta actual, que puede ser la de un
    // repositorio ajeno con su propia `conpty.dll` (nota 0003, trampa 13).
    if !dir.is_absolute() {
        return Err(Error::new(
            LOAD,
            format!(
                "hace falta la ruta completa de su carpeta, no «{}»",
                dir.display()
            ),
        ));
    }
    let _loading = LOADING.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(pair) = PAIR.get() {
        if pair.dir == resolve(dir)? {
            return Ok(pair);
        }
        return Err(Error::new(
            LOAD,
            format!(
                "este proceso ya tiene cargado el de «{}» y no puede usar además el de «{}»",
                pair.dir.display(),
                dir.display()
            ),
        ));
    }
    // Un fallo no se guarda: se puede volver a intentar.
    let pair = Pair::open(dir)?;
    Ok(PAIR.get_or_init(|| pair))
}

impl Pair {
    fn open(dir: &Path) -> Result<Self> {
        // Con las barras de Windows, que es lo que pide `LoadLibraryExW`.
        let dir = std::path::absolute(dir)
            .map_err(|error| Error::system(LOAD, format!("«{}»", dir.display()), &error))?;
        let (dll, host) = (dir.join(DLL), dir.join(HOST));
        for file in [&dll, &host] {
            // Sin su anfitrión, la DLL usaría el de Windows sin avisar.
            present(file)?;
            let found = file_version(file)?;
            if found != VERSION {
                return Err(Error::new(
                    LOAD,
                    format!(
                        "«{}» es la versión {found}, y tiene que ser la {VERSION}",
                        file.display()
                    ),
                ));
            }
        }
        let (dir, host) = (resolve(&dir)?, resolve(&host)?);
        let library = Library::load(&dll)?;
        // SAFETY: las cuatro firmas son las que da `conpty.h` para esos nombres
        // en la versión que se acaba de comprobar, y la biblioteca no se
        // descarga mientras existan los punteros: si algo falla aquí, se
        // pierden con ella; si no, se queda cargada para siempre.
        let pair = unsafe {
            Self {
                create: std::mem::transmute::<Export, CreateFn>(
                    library.export(c"ConptyCreatePseudoConsole")?,
                ),
                resize: std::mem::transmute::<Export, ResizeFn>(
                    library.export(c"ConptyResizePseudoConsole")?,
                ),
                release: std::mem::transmute::<Export, ReleaseFn>(
                    library.export(c"ConptyReleasePseudoConsole")?,
                ),
                close: std::mem::transmute::<Export, CloseFn>(
                    library.export(c"ConptyClosePseudoConsole")?,
                ),
                dir,
                host,
            }
        };
        std::mem::forget(library);
        Ok(pair)
    }

    /// Falla si `OpenConsole.exe` ya no está en su sitio, como a mitad de una
    /// actualización. Se mira antes de abrir nada: la DLL busca su anfitrión la
    /// primera vez y se queda para siempre con lo que encuentre, así que si no
    /// está usaría el de Windows aunque volviera.
    pub(super) fn host_present(&self) -> Result<()> {
        present(&self.host)
    }

    /// El proceso anfitrión de `console`. Falla si no es el `OpenConsole.exe`
    /// del par.
    pub(super) fn host(&self, console: HPCON) -> Result<OwnedHandle> {
        const CHECK: &str = "comprobar el anfitrión";
        // SAFETY: `console` lo creó esta DLL y no se ha cerrado: quien llama lo
        // tiene. El handle es suyo y sigue abierto mientras se copia.
        let process = unsafe { BorrowedHandle::borrow_raw(Self::host_of(console)) }
            .try_clone_to_owned()
            .map_err(|error| Error::system(CHECK, "no se puede esperar a que acabe", &error))?;
        let mut path = vec![0u16; 32_768];
        let mut len = path.len() as u32;
        // SAFETY: el handle está abierto y `path` tiene `len` unidades.
        let named = unsafe {
            QueryFullProcessImageNameW(
                process.as_raw_handle(),
                PROCESS_NAME_WIN32,
                path.as_mut_ptr(),
                &mut len,
            )
        };
        if named == 0 {
            return Err(Error::system(
                CHECK,
                "no se sabe qué programa es",
                &io::Error::last_os_error(),
            ));
        }
        let path = PathBuf::from(OsString::from_wide(&path[..len as usize]));
        if resolve(&path)? != self.host {
            return Err(Error::new(
                CHECK,
                format!(
                    "es «{}», y tiene que ser «{}»; seguirá así hasta que se reinicie la aplicación",
                    path.display(),
                    self.host.display()
                ),
            ));
        }
        Ok(process)
    }

    /// El handle del proceso anfitrión, que sigue siendo de `console`.
    ///
    /// Ninguna función del par lo da. Está en lo que hay detrás de un `HPCON`,
    /// tres handles seguidos: el del aviso, el de la referencia y el del
    /// proceso (`PseudoConsole`, en `src/winconpty/winconpty.h` de
    /// microsoft/terminal; son los mismos tres que recibe
    /// `ConptyPackPseudoConsole` en `conpty.h`). Se puede leer porque la
    /// versión de la DLL se comprueba antes de cargarla, y un test lo contrasta
    /// con lo que dice Windows.
    ///
    /// # Safety
    ///
    /// `console` tiene que haberlo creado esta DLL, y seguir abierto.
    unsafe fn host_of(console: HPCON) -> RawHandle {
        // SAFETY: lo promete quien llama, y la forma es la de esa versión.
        unsafe { (console as *const [RawHandle; 3]).read()[2] }
    }
}

#[cfg(test)]
impl Pair {
    /// El mismo, si su anfitrión tuviera que ser `host`.
    pub(super) fn expecting(&self, host: &Path) -> Self {
        Self {
            create: self.create,
            resize: self.resize,
            release: self.release,
            close: self.close,
            dir: self.dir.clone(),
            host: host.to_owned(),
        }
    }

    /// Uno de mentira, que solo sabe cambiar el tamaño y cerrar.
    pub(super) fn fake(resize: ResizeFn, close: CloseFn) -> Self {
        unsafe extern "system" fn create(
            _: COORD,
            _: HANDLE,
            _: HANDLE,
            _: u32,
            _: *mut HPCON,
        ) -> HRESULT {
            -1
        }
        unsafe extern "system" fn release(_: HPCON) -> HRESULT {
            -1
        }
        Self {
            create,
            resize,
            release,
            close,
            dir: PathBuf::new(),
            host: PathBuf::new(),
        }
    }
}

type Export = unsafe extern "system" fn() -> isize;

/// La DLL recién cargada, que se descarga si no se llega a usar.
struct Library(HMODULE);

impl Library {
    fn load(path: &Path) -> Result<Self> {
        let name = wide(path);
        // SAFETY: `name` acaba en cero. Lo que la DLL ejecuta al cargarse es de
        // Microsoft y de la versión comprobada. Sus dependencias se buscan solo
        // en su carpeta y en la de Windows, nunca en la actual ni en el `PATH`.
        let module = unsafe {
            LoadLibraryExW(
                name.as_ptr(),
                null_mut(),
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        };
        if module.is_null() {
            return Err(Error::system(
                LOAD,
                format!("«{}»", path.display()),
                &io::Error::last_os_error(),
            ));
        }
        let library = Self(module);
        // SAFETY: el nombre es una cadena literal acabada en cero.
        if unsafe { GetModuleHandleW(w!("conpty.dll")) } != module {
            return Err(Error::new(
                LOAD,
                format!(
                    "este proceso ya tenía cargada otra {DLL}, que no es «{}»",
                    path.display()
                ),
            ));
        }
        Ok(library)
    }

    fn export(&self, name: &CStr) -> Result<Export> {
        // SAFETY: el módulo está cargado y el nombre acaba en cero.
        unsafe { GetProcAddress(self.0, name.as_ptr().cast()) }
            .ok_or_else(|| Error::new(LOAD, format!("{DLL} no tiene {}", name.to_string_lossy())))
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: es la referencia que dio `LoadLibraryExW`, y nadie se ha
        // quedado con un puntero de dentro.
        unsafe { FreeLibrary(self.0) };
    }
}

fn present(file: &Path) -> Result<()> {
    if file.is_file() {
        return Ok(());
    }
    Err(Error::new(LOAD, format!("falta «{}»", file.display())))
}

/// La ruta sin enlaces, con sus mayúsculas, para comparar dos.
fn resolve(path: &Path) -> Result<PathBuf> {
    path.canonicalize()
        .map_err(|error| Error::system(LOAD, format!("«{}»", path.display()), &error))
}

/// La ruta en UTF-16 y acabada en cero. No comprueba que no lleve otro cero:
/// una con él no existe, y aquí solo se piden rutas de archivos que están.
fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Version([u16; 4]);

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, build, revision] = self.0;
        write!(f, "{major}.{minor}.{build}.{revision}")
    }
}

/// La versión que lleva dentro un ejecutable o una DLL.
fn file_version(path: &Path) -> Result<Version> {
    let none = |error: Option<io::Error>| {
        let detail = format!("«{}» no dice qué versión es", path.display());
        match error {
            Some(error) => Error::system(LOAD, detail, &error),
            None => Error::new(LOAD, detail),
        }
    };
    let name = wide(path);
    // SAFETY: `name` acaba en cero, y el segundo puntero puede ser nulo.
    let size = unsafe { GetFileVersionInfoSizeW(name.as_ptr(), null_mut()) };
    if size == 0 {
        return Err(none(Some(io::Error::last_os_error())));
    }
    let mut data = vec![0u8; size as usize];
    // SAFETY: `data` mide `size` bytes.
    if unsafe { GetFileVersionInfoW(name.as_ptr(), 0, size, data.as_mut_ptr().cast()) } == 0 {
        return Err(none(Some(io::Error::last_os_error())));
    }
    let mut value: *mut c_void = null_mut();
    let mut len = 0;
    // SAFETY: `data` es lo que acaba de dar la llamada anterior, y la raíz se
    // pide con una cadena literal acabada en cero.
    let found = unsafe { VerQueryValueW(data.as_ptr().cast(), w!("\\"), &mut value, &mut len) };
    if found == 0 || value.is_null() || (len as usize) < size_of::<VS_FIXEDFILEINFO>() {
        return Err(none(None));
    }
    // SAFETY: `value` apunta dentro de `data`, que sigue viva, a `len` bytes, y
    // caben. Puede no estar alineado.
    let info = unsafe { value.cast::<VS_FIXEDFILEINFO>().read_unaligned() };
    let halves = |word: u32| [(word >> 16) as u16, word as u16];
    let ([major, minor], [build, revision]) =
        (halves(info.dwFileVersionMS), halves(info.dwFileVersionLS));
    Ok(Version([major, minor, build, revision]))
}
