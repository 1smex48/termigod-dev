//! El job en el que vive el programa con todo lo que lanza.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{from_ref, null};

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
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
    ///
    /// Hasta [`started`](Self::started), si se cierra mata a lo que haya dentro, sea
    /// cual sea la política. Lo cierra Windows si a este proceso lo matan, y un programa
    /// que aún no está en marcha se quedaría parado para siempre.
    pub(super) fn new(policy: ClosePolicy) -> Result<Self> {
        // SAFETY: sin nombre ni seguridad propia; el resultado se mira abajo.
        let raw = unsafe { CreateJobObjectW(null(), null()) };
        if raw.is_null() {
            return Err(failed("crear su job"));
        }
        // SAFETY: es un handle recién creado, que no tiene nadie más.
        let job = Self(unsafe { OwnedHandle::from_raw_handle(raw) });
        job.limit(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | leaving(policy))?;
        Ok(job)
    }

    /// El programa ya está en marcha: desde aquí, un terminal de usuario no mata nada al
    /// cerrarse su job.
    pub(super) fn started(&self, policy: ClosePolicy) -> Result<()> {
        match policy {
            ClosePolicy::LeaveDetached => self.limit(leaving(policy)),
            ClosePolicy::KillTree => Ok(()),
        }
    }

    /// Cambia sus reglas, todas a la vez.
    fn limit(&self, flags: JOB_OBJECT_LIMIT) -> Result<()> {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = flags;
        // SAFETY: `limits` es la estructura que pide esa clase, con su tamaño.
        let set = unsafe {
            SetInformationJobObject(
                self.0.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                from_ref(&limits).cast(),
                size_of_val(&limits) as u32,
            )
        };
        if set == 0 {
            return Err(failed("poner las reglas de su job"));
        }
        Ok(())
    }

    /// Su handle, para que un programa nazca dentro: ver
    /// [`Suspended::create`](super::process::Suspended::create).
    pub(super) fn raw(&self) -> HANDLE {
        self.0.as_raw_handle()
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

/// Lo que deja salir del job a quien lo pida.
fn leaving(policy: ClosePolicy) -> JOB_OBJECT_LIMIT {
    match policy {
        // Sin esto, `CREATE_BREAKAWAY_FROM_JOB` falla con «acceso denegado», y hay
        // programas que lo usan para dejar algo en marcha.
        ClosePolicy::LeaveDetached => JOB_OBJECT_LIMIT_BREAKAWAY_OK,
        ClosePolicy::KillTree => 0,
    }
}

fn failed(action: &str) -> Error {
    let error = io::Error::last_os_error();
    Error::system(super::SPAWN, format!("no se pudo {action}"), &error)
}
