//! Un programa sin terminal, en su propia sesión.

use std::io;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};

use rustix::io::Errno;
use rustix::process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, setsid, waitid};

use super::check::check;
use super::terminal::{exit_status, kill_tree};
use crate::program::into_io;
use crate::{ProgramSpec, Stream};

pub(crate) struct Tree {
    child: Child,
    pid: Pid,
}

impl Tree {
    pub(crate) fn spawn(spec: ProgramSpec) -> io::Result<Self> {
        let (program, args) = check(&spec.command, &spec.cwd, &spec.env).map_err(into_io)?;
        let stdio = |stream: Option<Stream>| stream.map_or_else(Stdio::null, Stdio::from);
        let mut command = Command::new(program);
        command
            .args(args)
            .env_clear()
            .envs(spec.env.iter().map(|(name, value)| (name, value)))
            .current_dir(&spec.cwd)
            .stdin(stdio(spec.stdin))
            .stdout(stdio(spec.stdout))
            .stderr(stdio(spec.stderr));
        // SAFETY: `setsid` se puede llamar entre `fork` y `exec`, y aquí no se
        // reserva memoria ni se espera a ningún cerrojo. Pasar un `Errno` a
        // `io::Error` solo guarda su número.
        unsafe { command.pre_exec(|| Ok(setsid().map(drop)?)) };
        let mut child = command.spawn()?;
        let pid = child.id().try_into().ok().and_then(Pid::from_raw);
        let Some(pid) = pid else {
            // El sistema no da nunca un número así.
            let _ = child.kill();
            return Err(io::Error::other("su número de proceso no vale"));
        };
        Ok(Self { child, pid })
    }

    pub(crate) fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        // Primero se mira sin recogerlo: mientras no se recoja, su número, que es
        // también el de su grupo, no puede ser de otro.
        let options = WaitIdOptions::EXITED | WaitIdOptions::NOWAIT | WaitIdOptions::NOHANG;
        match waitid(WaitId::Pid(self.pid), options) {
            Ok(Some(status)) if exit_status(&status).is_some() => {
                // Solo el grupo: buscar los demás es leer la lista de todos los
                // procesos, y esto pasa en cada consulta que va bien.
                let _ = kill_process_group(self.pid, Signal::KILL);
            }
            // Ya está recogido: `Child` se acuerda de cómo acabó.
            Err(Errno::CHILD) => {}
            Ok(_) | Err(Errno::INTR) => return Ok(None),
            Err(errno) => return Err(errno.into()),
        }
        self.child.try_wait()
    }

    /// Solo se llama con el programa sin recoger.
    pub(crate) fn kill(&self) {
        // También los que hayan pedido su propia sesión. Si falla es que alguno es de
        // otro usuario, y los demás han muerto igual.
        let _ = kill_tree(self.pid, true);
    }
}
