//! El programa: nace suspendido, pegado al pseudoterminal y dentro de su job, y
//! echa a andar cuando está todo lo demás.

use std::ffi::c_void;
use std::io;
use std::os::windows::io::{AsHandle, AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::ExitStatusExt;
use std::process::ExitStatus;
use std::ptr::{null, null_mut};
use std::sync::Arc;

use windows_sys::Win32::Foundation::{ERROR_DIRECTORY, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList,
    LPPROC_THREAD_ATTRIBUTE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST,
    PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES,
    STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
};

use super::SPAWN;
use super::command::Command;
use super::console::PseudoConsole;
use super::job::{Job, KILLED};
use crate::{Error, ExitWaiter, Result};

/// Un proceso. Mientras exista este handle, Windows no le da su identificador
/// a otro.
#[derive(Clone)]
pub(super) struct Process {
    pub(super) handle: Arc<OwnedHandle>,
    pub(super) pid: u32,
}

impl Process {
    /// Espera hasta `limit` milisegundos a que acabe.
    ///
    /// Se mira si el handle está avisado, y no el código de salida: el 259 es
    /// también el de «sigue vivo», y un programa puede acabar con él.
    pub(super) fn wait(&self, limit: u32) -> Result<Option<ExitStatus>> {
        let failed = |what: &str| {
            Error::system(
                "esperar al programa",
                format!("no se pudo {what}"),
                &io::Error::last_os_error(),
            )
        };
        let handle = self.handle.as_raw_handle();
        // SAFETY: el handle está abierto.
        match unsafe { WaitForSingleObject(handle, limit) } {
            WAIT_OBJECT_0 => {}
            WAIT_TIMEOUT => return Ok(None),
            _ => return Err(failed("saber si sigue vivo")),
        }
        let mut code = 0;
        // SAFETY: el handle está abierto y `code` recibe el resultado.
        if unsafe { GetExitCodeProcess(handle, &mut code) } == 0 {
            return Err(failed("saber con qué código acabó"));
        }
        Ok(Some(ExitStatus::from_raw(code)))
    }
}

impl AsHandle for Process {
    fn as_handle(&self) -> BorrowedHandle<'_> {
        self.handle.as_handle()
    }
}

impl ExitWaiter for Process {
    fn wait(self: Box<Self>) -> Result<ExitStatus> {
        loop {
            if let Some(status) = Process::wait(&self, INFINITE)? {
                return Ok(status);
            }
        }
    }
}

/// Mata un proceso, si no ha acabado ya. No espera a que acabe.
pub(super) fn kill(process: BorrowedHandle) {
    // SAFETY: el handle está abierto, y es de quien creó el proceso. Si falla es
    // que ya había acabado.
    unsafe { TerminateProcess(process.as_raw_handle(), KILLED) };
}

/// Pone en marcha un programa que nació suspendido, por su hilo principal.
pub(super) fn resume(thread: BorrowedHandle<'_>) -> Result<()> {
    // SAFETY: el handle está abierto.
    if unsafe { ResumeThread(thread.as_raw_handle()) } == u32::MAX {
        return Err(Error::system(
            SPAWN,
            "no se pudo poner en marcha",
            &io::Error::last_os_error(),
        ));
    }
    Ok(())
}

/// El programa recién creado, que todavía no ha ejecutado nada. Si se suelta
/// sin haberlo puesto en marcha, muere así.
pub(super) struct Suspended {
    pub(super) process: Process,
    pub(super) thread: OwnedHandle,
    resumed: bool,
}

impl Suspended {
    pub(super) fn create(
        command: &mut Command,
        console: &PseudoConsole,
        job: &Job,
    ) -> Result<Self> {
        let mut attributes = AttributeList::new(console, job)?;
        let mut startup = STARTUPINFOEXW::default();
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        // Con el flag y los tres handles a cero, Windows le da los del
        // pseudoterminal. Sin él, si la salida de este proceso está
        // redirigida, el programa se queda con ella (nota 0003, trampa 3).
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.lpAttributeList = attributes.raw();
        let mut info = PROCESS_INFORMATION::default();
        // SAFETY: los cuatro textos de `command` acaban en cero (el entorno,
        // en dos) y la línea se puede escribir. `startup` dice su tamaño
        // extendido, como piden los flags; la lista de atributos, el
        // pseudoterminal y el job siguen vivos durante la llamada, e `info`
        // recibe el resultado. No se hereda ningún handle.
        let created = unsafe {
            CreateProcessW(
                command.program.as_ptr(),
                command.line.as_mut_ptr(),
                null(),
                null(),
                0,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED,
                command.env.as_ptr().cast(),
                command.cwd.as_ptr(),
                &startup.StartupInfo,
                &mut info,
            )
        };
        if created == 0 {
            let error = io::Error::last_os_error();
            let (what, path) = if error.raw_os_error() == Some(ERROR_DIRECTORY as i32) {
                ("usar la carpeta", &command.cwd)
            } else {
                ("ejecutar", &command.program)
            };
            let path = String::from_utf16_lossy(&path[..path.len() - 1]);
            let detail = format!("no se puede {what} «{path}»");
            return Err(Error::system(SPAWN, detail, &error));
        }
        // SAFETY: Windows acaba de darlos, y son de quien los pidió.
        let (process, thread) = unsafe {
            (
                OwnedHandle::from_raw_handle(info.hProcess),
                OwnedHandle::from_raw_handle(info.hThread),
            )
        };
        Ok(Self {
            process: Process {
                handle: Arc::new(process),
                pid: info.dwProcessId,
            },
            thread,
            resumed: false,
        })
    }

    /// Lo pone en marcha.
    pub(super) fn resume(mut self) -> Result<Process> {
        resume(self.thread.as_handle())?;
        self.resumed = true;
        Ok(self.process.clone())
    }
}

impl AsHandle for Suspended {
    fn as_handle(&self) -> BorrowedHandle<'_> {
        self.process.as_handle()
    }
}

impl Drop for Suspended {
    fn drop(&mut self) {
        if !self.resumed {
            kill(self.process.as_handle());
        }
    }
}

/// Cuántos lleva [`AttributeList`].
const ATTRIBUTES: u32 = 2;

/// La lista de atributos de `CreateProcessW`: el pseudoterminal y el job en los
/// que nace.
struct AttributeList<'a> {
    /// En `usize`, para que esté alineada.
    buffer: Vec<usize>,
    /// La lista guarda dónde está esto, y no una copia.
    _jobs: Vec<HANDLE>,
    /// Los dueños de los dos handles, que tienen que seguir abiertos.
    _owners: (&'a PseudoConsole, &'a Job),
}

impl<'a> AttributeList<'a> {
    fn new(console: &'a PseudoConsole, job: &'a Job) -> Result<Self> {
        let mut size = 0;
        // SAFETY: con la lista nula solo dice en `size` cuánto ocupa. Falla
        // siempre, y es lo que tiene que pasar.
        unsafe { InitializeProcThreadAttributeList(null_mut(), ATTRIBUTES, 0, &mut size) };
        let mut buffer = vec![0usize; size.div_ceil(size_of::<usize>())];
        // SAFETY: `buffer` mide al menos lo que se acaba de pedir.
        let ready = unsafe {
            InitializeProcThreadAttributeList(buffer.as_mut_ptr().cast(), ATTRIBUTES, 0, &mut size)
        };
        if ready == 0 {
            return Err(failed("preparar cómo nace"));
        }
        let jobs = vec![job.raw()];
        let jobs_at = jobs.as_ptr();
        let mut list = Self {
            buffer,
            _jobs: jobs,
            _owners: (console, job),
        };
        // SAFETY: el valor de este es el propio `HPCON`, no un puntero a él, y
        // `_owners` lo mantiene abierto mientras viva la lista.
        unsafe {
            list.set(
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
                console.raw() as *const c_void,
                size_of_val(&console.raw()),
            )
        }
        .ok_or_else(|| failed("pegar al pseudoterminal"))?;
        // SAFETY: el valor es la dirección de los handles, y solo hay uno. Los
        // guarda `_jobs`, que no cambia y se suelta después de la lista.
        unsafe {
            list.set(
                PROC_THREAD_ATTRIBUTE_JOB_LIST,
                jobs_at.cast(),
                size_of::<HANDLE>(),
            )
        }
        .ok_or_else(|| failed("meter en su job"))?;
        Ok(list)
    }

    /// Pone uno. `None` si Windows no quiere, y entonces dice por qué el último
    /// error.
    ///
    /// # Safety
    ///
    /// `value` y `size` son los que pide `attribute`, y lo que haya en `value`
    /// vive tanto como la lista.
    unsafe fn set(&mut self, attribute: u32, value: *const c_void, size: usize) -> Option<()> {
        // SAFETY: la lista está preparada, con sitio para los que se ponen. Lo
        // demás lo promete quien llama.
        let updated = unsafe {
            UpdateProcThreadAttribute(
                self.raw(),
                0,
                attribute as usize,
                value,
                size,
                null_mut(),
                null(),
            )
        };
        (updated != 0).then_some(())
    }

    fn raw(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.buffer.as_mut_ptr().cast()
    }
}

/// El error de no poder crear el programa, por lo último que ha dicho Windows.
fn failed(action: &str) -> Error {
    let error = io::Error::last_os_error();
    Error::system(SPAWN, format!("no se pudo {action}"), &error)
}

impl Drop for AttributeList<'_> {
    fn drop(&mut self) {
        // SAFETY: solo existe si se llegó a preparar.
        unsafe { DeleteProcThreadAttributeList(self.raw()) };
    }
}
