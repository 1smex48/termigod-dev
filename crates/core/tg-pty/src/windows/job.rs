//! El job en el que vive el programa con todo lo que lanza.

use std::io;
use std::os::windows::io::{AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};
use std::ptr::{from_ref, null};

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
};

use crate::{ClosePolicy, Error, Result};

/// El código de salida de lo que muere con el job. Es el que pone la
/// biblioteca estándar en `Child::kill`.
pub(super) const KILLED: u32 = 1;

pub(super) struct Job(OwnedHandle);

impl Job {
    /// Uno vacío, con las reglas de `policy` (nota 0003, «Decisiones
    /// (2026-12-17)», punto 3). Va antes que el programa, para que no haya un
    /// momento en el que exista fuera de él.
    pub(super) fn new(policy: ClosePolicy) -> Result<Self> {
        // SAFETY: sin nombre ni seguridad propia; el resultado se mira abajo.
        let raw = unsafe { CreateJobObjectW(null(), null()) };
        if raw.is_null() {
            return Err(failed("crear su job"));
        }
        // SAFETY: es un handle recién creado, que no tiene nadie más.
        let job = Self(unsafe { OwnedHandle::from_raw_handle(raw) });
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = match policy {
            // Sin esto, `CREATE_BREAKAWAY_FROM_JOB` falla con «acceso
            // denegado», y hay programas que lo usan para dejar algo en marcha.
            ClosePolicy::LeaveDetached => JOB_OBJECT_LIMIT_BREAKAWAY_OK,
            ClosePolicy::KillTree => JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };
        // SAFETY: `limits` es la estructura que pide esa clase, con su tamaño.
        let set = unsafe {
            SetInformationJobObject(
                job.0.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                from_ref(&limits).cast(),
                size_of_val(&limits) as u32,
            )
        };
        if set == 0 {
            return Err(failed("poner las reglas de su job"));
        }
        Ok(job)
    }

    /// Su handle, para que un programa nazca dentro: ver
    /// [`Suspended::create`](super::process::Suspended::create).
    pub(super) fn raw(&self) -> HANDLE {
        self.0.as_raw_handle()
    }

    /// Mete un proceso que ya existe. Lo que lance desde entonces nace dentro.
    pub(super) fn assign(&self, process: BorrowedHandle<'_>) -> Result<()> {
        // SAFETY: los dos handles están abiertos.
        let assigned =
            unsafe { AssignProcessToJobObject(self.0.as_raw_handle(), process.as_raw_handle()) };
        if assigned == 0 {
            return Err(failed("meter el programa en su job"));
        }
        Ok(())
    }

    /// Mata todo lo que hay dentro, si hay algo. No espera a que acabe.
    pub(super) fn kill(&self) -> Result<()> {
        // SAFETY: el handle está abierto.
        if unsafe { TerminateJobObject(self.0.as_raw_handle(), KILLED) } == 0 {
            return Err(Error::system(
                "matar los programas",
                "no se pudo acabar con su job",
                &io::Error::last_os_error(),
            ));
        }
        Ok(())
    }
}

fn failed(action: &str) -> Error {
    let error = io::Error::last_os_error();
    Error::system(super::SPAWN, format!("no se pudo {action}"), &error)
}
