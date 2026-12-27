//! Las dos tuberías entre este proceso y el anfitrión: la de la salida del
//! programa, con su lector, y la de su entrada.
//!
//! Una tubería se acaba cuando no queda abierta ninguna copia del otro extremo,
//! y aquí no basta con eso. Mientras `conpty.dll` lanza su anfitrión tiene
//! copias heredables de los dos extremos que le da, y si otro hilo de este
//! proceso lanza algo justo entonces, por ejemplo con `std::process::Command`,
//! ese programa se las lleva y las tiene abiertas mientras viva (nota 0003,
//! «Decisiones (2026-12-24), paquete P14»). Por eso leer y escribir esperan a
//! dos cosas: a la tubería y a que acabe el anfitrión, que es el único que usa
//! el otro extremo.

use std::io::{self, Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::process;
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use windows_sys::Win32::Foundation::{
    ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, OPEN_EXISTING,
    PIPE_ACCESS_INBOUND, PIPE_ACCESS_OUTBOUND, ReadFile, WriteFile,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Pipes::{
    CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, INFINITE, WaitForMultipleObjects, WaitForSingleObject,
};
use windows_sys::core::BOOL;

use crate::{Error, Result};

/// Los dos extremos de una tubería.
pub(super) struct Ends {
    /// El de este proceso, para un [`HostPipe`].
    pub(super) ours: OwnedHandle,
    /// El que se le da al anfitrión.
    pub(super) host: OwnedHandle,
}

/// La de la salida del programa: la escribe el anfitrión.
pub(super) fn output() -> Result<Ends> {
    pipe(PIPE_ACCESS_INBOUND, GENERIC_WRITE)
}

/// La de su entrada: la lee el anfitrión.
pub(super) fn input() -> Result<Ends> {
    pipe(PIPE_ACCESS_OUTBOUND, GENERIC_READ)
}

/// `CreatePipe` no sabe hacer una en la que se pueda esperar a algo más, así que
/// es una con nombre, que no usa nadie más: no admite un segundo extremo, ni
/// uno de otra máquina.
fn pipe(ours: u32, host: u32) -> Result<Ends> {
    /// Lo que cabe, que es lo mismo que en una de `CreatePipe`.
    const SIZE: u32 = 4096;
    static NEXT: AtomicU32 = AtomicU32::new(0);

    let failed = || {
        Error::system(
            super::SPAWN,
            "no se pudo crear una tubería",
            &io::Error::last_os_error(),
        )
    };
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let name = format!(r"\\.\pipe\tg-pty-{}-{number}", process::id());
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: el nombre acaba en cero. Sin atributos de seguridad, el handle no
    // se hereda.
    let ours = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            ours | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            SIZE,
            SIZE,
            0,
            null(),
        )
    };
    if ours == INVALID_HANDLE_VALUE {
        return Err(failed());
    }
    // SAFETY: es nuevo y no lo tiene nadie más.
    let ours = unsafe { OwnedHandle::from_raw_handle(ours) };
    // SAFETY: lo mismo que con el otro extremo. Sin `FILE_FLAG_OVERLAPPED`, que
    // el anfitrión lee y escribe esperando.
    let host = unsafe { CreateFileW(name.as_ptr(), host, 0, null(), OPEN_EXISTING, 0, null_mut()) };
    if host == INVALID_HANDLE_VALUE {
        return Err(failed());
    }
    // SAFETY: es nuevo y no lo tiene nadie más.
    let host = unsafe { OwnedHandle::from_raw_handle(host) };
    Ok(Ends { ours, host })
}

/// El extremo de este proceso, que se da por acabado cuando acaba el anfitrión
/// aunque alguien tenga abierto el otro.
pub(super) struct HostPipe {
    pipe: OwnedHandle,
    host: Arc<OwnedHandle>,
    /// Con lo que Windows avisa de que acabó la lectura o la escritura.
    done: OwnedHandle,
}

impl HostPipe {
    /// `pipe` es un [`Ends::ours`]; `host`, el proceso del anfitrión.
    pub(super) fn new(pipe: OwnedHandle, host: Arc<OwnedHandle>) -> Result<Self> {
        // SAFETY: sin nombre ni seguridad propia; el resultado se mira abajo.
        let done = unsafe { CreateEventW(null(), 1, 0, null()) };
        if done.is_null() {
            return Err(Error::system(
                super::SPAWN,
                "no se pudo preparar una tubería",
                &io::Error::last_os_error(),
            ));
        }
        // SAFETY: es nuevo y no lo tiene nadie más.
        let done = unsafe { OwnedHandle::from_raw_handle(done) };
        Ok(Self { pipe, host, done })
    }

    /// Hace una lectura o una escritura, la que empiece `start`, y dice cuántos
    /// bytes fueron. Si el anfitrión acaba antes, es un error.
    ///
    /// # Safety
    ///
    /// `start` empieza una sola operación en la tubería que recibe, con la
    /// estructura que recibe, y devuelve lo que diga Windows. Su búfer vive
    /// hasta que esta función vuelve.
    unsafe fn run(
        &mut self,
        start: impl FnOnce(HANDLE, *mut OVERLAPPED) -> BOOL,
    ) -> io::Result<usize> {
        let pipe = self.pipe.as_raw_handle();
        let done = self.done.as_raw_handle();
        let mut operation = OVERLAPPED {
            hEvent: done,
            ..Default::default()
        };
        let operation = &raw mut operation;
        let mut host_gone = false;
        if start(pipe, operation) == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
                return Err(error);
            }
            let either = [done, self.host.as_raw_handle()];
            // SAFETY: los dos handles están abiertos.
            let first = unsafe { WaitForMultipleObjects(2, either.as_ptr(), 0, INFINITE) };
            if first != WAIT_OBJECT_0 {
                host_gone = true;
                // Si ha acabado a la vez no hay nada que cancelar, y abajo sale
                // su resultado: lo último que escribió el anfitrión no se
                // pierde.
                // SAFETY: `operation` es la que se empezó en esta tubería.
                unsafe { CancelIoEx(pipe, operation) };
            }
        }
        let mut count = 0;
        // Espera a que acabe del todo, también si se canceló: hasta entonces
        // Windows puede escribir en el búfer y en `operation`.
        // SAFETY: `operation` es la que se empezó en esta tubería.
        if unsafe { GetOverlappedResult(pipe, operation, &mut count, 1) } == 0 {
            let error = io::Error::last_os_error();
            return Err(if host_gone { gone() } else { error });
        }
        Ok(count as usize)
    }
}

/// Lo que cabe en una operación de Windows.
fn length(bytes: &[u8]) -> u32 {
    u32::try_from(bytes.len()).unwrap_or(u32::MAX)
}

fn gone() -> io::Error {
    io::ErrorKind::BrokenPipe.into()
}

impl Read for HostPipe {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let len = length(buffer);
        // SAFETY: una sola lectura, en un búfer que sigue prestado hasta que
        // vuelve esta función y con su longitud.
        unsafe {
            self.run(|pipe, operation| {
                ReadFile(pipe, buffer.as_mut_ptr(), len, null_mut(), operation)
            })
        }
    }
}

impl Write for HostPipe {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        // Con una copia ajena del otro extremo, la tubería sigue aceptando lo
        // que quepa aunque no lo vaya a leer nadie.
        // SAFETY: el handle está abierto.
        if unsafe { WaitForSingleObject(self.host.as_raw_handle(), 0) } == WAIT_OBJECT_0 {
            return Err(gone());
        }
        // SAFETY: una sola escritura, de unos bytes que siguen prestados hasta
        // que vuelve esta función y con su longitud.
        unsafe {
            self.run(|pipe, operation| {
                WriteFile(pipe, bytes.as_ptr(), length(bytes), null_mut(), operation)
            })
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// La salida del programa.
///
/// Con cualquier error da 0, que es el fin de flujo: por aquí ya no va a llegar
/// nada.
pub(super) struct PipeReader(pub(super) HostPipe);

impl Read for PipeReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        Ok(self.0.read(buffer).unwrap_or(0))
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use windows_sys::Win32::System::Threading::SetEvent;

    use super::*;

    /// Algo que hace de anfitrión: se puede esperar igual que a un proceso.
    fn host() -> Arc<OwnedHandle> {
        // SAFETY: sin nombre ni seguridad propia; el resultado se mira abajo.
        let event = unsafe { CreateEventW(null(), 1, 0, null()) };
        assert!(!event.is_null());
        // SAFETY: es nuevo y no lo tiene nadie más.
        Arc::new(unsafe { OwnedHandle::from_raw_handle(event) })
    }

    fn finish(host: &OwnedHandle) {
        // SAFETY: es un evento de `host`, abierto.
        assert_ne!(unsafe { SetEvent(host.as_raw_handle()) }, 0);
    }

    /// Lo que da `action` en otro hilo, que tiene un límite.
    fn soon<T: Send + 'static>(action: impl FnOnce() -> T + Send + 'static) -> T {
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || sender.send(action()));
        receiver.recv_timeout(Duration::from_secs(30)).unwrap()
    }

    #[test]
    fn cualquier_error_es_el_fin_de_flujo() {
        // Del extremo por el que se escribe no se puede leer: acceso denegado.
        let ends = input().unwrap();
        let mut reader = PipeReader(HostPipe::new(ends.ours, host()).unwrap());
        assert_eq!(reader.read(&mut [0; 8]).unwrap(), 0);
        // Y este ya no tiene quien le escriba.
        let ends = output().unwrap();
        drop(ends.host);
        let mut reader = PipeReader(HostPipe::new(ends.ours, host()).unwrap());
        assert_eq!(reader.read(&mut [0; 8]).unwrap(), 0);
    }

    /// Escribir cero bytes no lo es, aunque alguien esté esperando a leer.
    #[test]
    fn una_escritura_vacia_no_es_el_fin_de_flujo() {
        let ends = output().unwrap();
        let writer = thread::spawn(move || {
            let mut write = File::from(ends.host);
            for bytes in [&b"uno"[..], b"", b"dos"] {
                thread::sleep(Duration::from_millis(50));
                assert_eq!(write.write(bytes).unwrap(), bytes.len());
            }
        });
        let mut all = Vec::new();
        let mut reader = PipeReader(HostPipe::new(ends.ours, host()).unwrap());
        assert_eq!(reader.read(&mut []).unwrap(), 0);
        reader.read_to_end(&mut all).unwrap();
        assert_eq!(all, b"unodos");
        writer.join().unwrap();
    }

    /// Lo que pasa con una copia de su extremo en un programa ajeno.
    #[test]
    fn sin_anfitrion_leer_da_lo_que_queda_y_se_acaba() {
        let ends = output().unwrap();
        let mut copy = File::from(ends.host);
        let host = host();
        let mut reader = PipeReader(HostPipe::new(ends.ours, Arc::clone(&host)).unwrap());
        copy.write_all(b"lo que queda").unwrap();
        finish(&host);
        let all = soon(move || {
            let mut all = Vec::new();
            reader.read_to_end(&mut all).unwrap();
            all
        });
        assert_eq!(all, b"lo que queda");
        drop(copy);
    }

    #[test]
    fn si_el_anfitrion_acaba_se_despierta_quien_esta_leyendo() {
        let ends = output().unwrap();
        let host = host();
        let mut reader = PipeReader(HostPipe::new(ends.ours, Arc::clone(&host)).unwrap());
        let reading = thread::spawn(move || soon(move || reader.read(&mut [0; 8]).unwrap()));
        thread::sleep(Duration::from_millis(50));
        assert!(!reading.is_finished());
        finish(&host);
        assert_eq!(reading.join().unwrap(), 0);
        drop(ends.host);
    }

    #[test]
    fn si_el_anfitrion_acaba_escribir_es_un_error() {
        let ends = input().unwrap();
        let host = host();
        let mut writer = HostPipe::new(ends.ours, Arc::clone(&host)).unwrap();
        // Más de lo que cabe, y nadie que lo lea.
        let writing = thread::spawn(move || {
            soon(move || {
                let first = writer.write_all(&[0; 64 * 1024]).unwrap_err();
                (writer, first.kind())
            })
        });
        thread::sleep(Duration::from_millis(50));
        assert!(!writing.is_finished());
        finish(&host);
        let (mut writer, first) = writing.join().unwrap();
        assert_eq!(first, io::ErrorKind::BrokenPipe);
        // Y con sitio en la tubería, que se ha quedado vacía, también.
        let error = writer.write(b"a").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
        drop(ends.host);
    }
}
