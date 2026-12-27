//! Un programa sin terminal, en su job.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::process::ExitStatus;

use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};

use super::command::Command;
use super::job::Job;
use super::process::{Link, Process, Suspended};
use crate::program::into_io;
use crate::{ClosePolicy, ProgramSpec};

pub(crate) struct Tree {
    process: Process,
    job: Job,
}

impl Tree {
    pub(crate) fn spawn(spec: ProgramSpec) -> io::Result<Self> {
        let mut command = Command::new(&spec.command, &spec.cwd, &spec.env).map_err(into_io)?;
        let job = Job::new(ClosePolicy::KillTree).map_err(into_io)?;
        let streams = [
            inheritable(spec.stdin, File::options().read(true))?,
            inheritable(spec.stdout, File::options().write(true))?,
            inheritable(spec.stderr, File::options().write(true))?,
        ];
        let program = Suspended::create(&mut command, Link::Streams(&streams), &job);
        // Cuanto antes: mientras estén abiertos, se los lleva también lo que lance otro
        // hilo con la biblioteca estándar.
        drop(streams);
        let process = program.and_then(Suspended::resume).map_err(into_io)?;
        Ok(Self { process, job })
    }

    pub(crate) fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        let status = self.process.wait(0).map_err(into_io)?;
        if status.is_some() {
            self.kill();
        }
        Ok(status)
    }

    pub(crate) fn kill(&self) {
        // Si falla queda soltar el job, que mata lo mismo.
        let _ = self.job.kill();
    }
}

/// `stream` de forma que se pueda heredar o, si no hay ninguno, lo mismo de ningún
/// sitio, abierto como diga `nowhere`.
fn inheritable(stream: Option<OwnedHandle>, nowhere: &OpenOptions) -> io::Result<OwnedHandle> {
    let stream = match stream {
        Some(stream) => stream,
        None => nowhere.open(r"\\.\NUL")?.into(),
    };
    // SAFETY: el handle está abierto, y solo cambia si se hereda.
    let set = unsafe {
        SetHandleInformation(
            stream.as_raw_handle(),
            HANDLE_FLAG_INHERIT,
            HANDLE_FLAG_INHERIT,
        )
    };
    if set == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(stream)
}
