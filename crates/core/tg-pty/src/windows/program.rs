//! Un programa sin terminal, en su job.

use std::io;
use std::os::windows::io::AsHandle;
use std::os::windows::process::{ChildExt, CommandExt};
use std::process::{Child, Command, ExitStatus};

use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED};

use super::job::Job;
use super::process::resume;
use crate::{ClosePolicy, Error};

pub(crate) struct Tree {
    child: Child,
    job: Job,
}

impl Tree {
    pub(crate) fn spawn(mut command: Command) -> io::Result<Self> {
        // Sin ventana: la app no tiene consola, y Windows abriría una para él. Y
        // suspendido, para que no lance nada antes de estar en su job. Si a este
        // proceso lo matan entre las dos cosas se queda así. Uno de un terminal nace
        // ya dentro, y aquí la biblioteca estándar todavía no deja
        // (`CommandExt::spawn_with_attributes`, sin estabilizar en la 1.100).
        command.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
        let job = Job::new(ClosePolicy::KillTree).map_err(into_io)?;
        let mut child = command.spawn()?;
        let started = job
            .assign(child.as_handle())
            .and_then(|()| resume(child.main_thread_handle()));
        if let Err(error) = started {
            // Suspendido y quizá fuera del job, se quedaría así para siempre.
            let _ = child.kill();
            return Err(into_io(error));
        }
        Ok(Self { child, job })
    }

    pub(crate) fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        let status = self.child.try_wait()?;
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

/// Los errores de este crate hablan de un pseudoterminal, y aquí no hay ninguno.
fn into_io(error: Error) -> io::Error {
    io::Error::other(error.detail().to_owned())
}
