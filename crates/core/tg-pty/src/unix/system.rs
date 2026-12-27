//! Los traits.

use std::io::{self, Read, Write};
use std::process::ExitStatus;
use std::sync::{Arc, mpsc};
use std::thread;

use rustix::io::Errno;
use rustix::process::Pid;
use rustix::termios::tcsetwinsize;
use tg_types::GridSize;

use super::SPAWN;
use super::check::check;
use super::launch;
use super::reader::{MasterWriter, Reader};
use super::terminal::Terminal;
use crate::queue::QueueWriter;
use crate::{ClosePolicy, CommandSpec, Error, ExitWaiter, Pty, PtySystem, Result, SpawnSpec};

/// Los pseudoterminales de Linux y macOS, que los pone el sistema.
#[derive(Debug, Clone, Copy, Default)]
pub struct UnixPtySystem;

impl PtySystem for UnixPtySystem {
    fn spawn(&self, spec: SpawnSpec) -> Result<Box<dyn Pty>> {
        let failed =
            |detail: &'static str| move |error: io::Error| Error::system(SPAWN, detail, &error);
        let program = check(&spec.command, &spec.cwd, &spec.env)?;
        let (master, programs) = launch::terminal(spec.size)?;
        let mut command = launch::command(&spec, program, programs)?;
        let notice = io::pipe().map_err(failed("no se pudo crear una tubería"))?;

        let (sender, receiver) = mpsc::channel();
        // El hilo lo lanza y lo espera, porque en Linux una sesión de agente
        // muere con el hilo que la lanzó, y el que llama puede acabar antes.
        thread::Builder::new()
            .name("tg-pty-espera".to_owned())
            .spawn(move || {
                let started = command.spawn();
                // Lleva copias del extremo de los programas, y con ellas no
                // habría fin de flujo.
                drop(command);
                match started {
                    Ok(child) => {
                        let terminal = Terminal::new(Pid::from_child(&child), master, notice);
                        let terminal = Arc::new(terminal);
                        // Quien llama está esperando esto.
                        let _ = sender.send(Ok(Arc::clone(&terminal)));
                        terminal.watch();
                    }
                    Err(error) => {
                        let _ = sender.send(Err(error));
                    }
                }
            })
            .map_err(failed("no se pudo crear su hilo"))?;
        let terminal = match receiver.recv() {
            Ok(Ok(terminal)) => terminal,
            Ok(Err(error)) => return Err(not_started(&spec, &error)),
            Err(_) => return Err(Error::new(SPAWN, "falló el hilo que lo lanza")),
        };
        Ok(Box::new(UnixPty {
            reader: Some(Reader::new(&terminal)),
            has_writer: true,
            closed: false,
            on_close: spec.on_close,
            terminal,
        }))
    }
}

fn not_started(spec: &SpawnSpec, error: &io::Error) -> Error {
    let (CommandSpec::Args { program, .. } | CommandSpec::Line { program, .. }) = &spec.command;
    launch::not_started(program, &spec.cwd, error)
}

struct UnixPty {
    terminal: Arc<Terminal>,
    on_close: ClosePolicy,
    closed: bool,
    /// `None` cuando ya se entregó.
    reader: Option<Reader>,
    /// `false` cuando ya se entregó.
    has_writer: bool,
}

impl Drop for UnixPty {
    fn drop(&mut self) {
        // Si falla no hay a quién decírselo. Un lector que nadie pidió se suelta
        // detrás, y entonces cuelga.
        let _ = self.close();
        self.terminal.release();
    }
}

impl Pty for UnixPty {
    fn take_reader(&mut self) -> Result<Box<dyn Read + Send>> {
        match self.reader.take() {
            Some(reader) => Ok(Box::new(reader)),
            None => Err(taken("tomar el lector")),
        }
    }

    fn take_writer(&mut self) -> Result<Box<dyn Write + Send>> {
        if !self.has_writer {
            return Err(taken("tomar el escritor"));
        }
        let terminal = Arc::clone(&self.terminal);
        let into = MasterWriter(Arc::clone(&terminal));
        let writer = QueueWriter::start(into, move || terminal.hang_up())?;
        self.has_writer = false;
        Ok(Box::new(writer))
    }

    fn resize(&self, size: GridSize) -> Result<()> {
        const RESIZE: &str = "redimensionar";
        if self.closed {
            return Err(Error::new(RESIZE, "ya está cerrado"));
        }
        // Si ya se colgó, no queda ningún programa que lo vea.
        let Some(master) = self.terminal.master() else {
            return Ok(());
        };
        match tcsetwinsize(&master, launch::winsize(size)) {
            // En macOS, sin ningún programa dentro el maestro no lo admite.
            Ok(()) | Err(Errno::NOTTY | Errno::IO | Errno::NXIO) => Ok(()),
            Err(errno) => Err(Error::system(
                RESIZE,
                format!("no se pudo poner a {size}"),
                &errno.into(),
            )),
        }
    }

    fn try_wait(&mut self) -> Result<Option<ExitStatus>> {
        self.terminal.exit().transpose()
    }

    fn exit_waiter(&mut self) -> Result<Box<dyn ExitWaiter>> {
        Ok(Box::new(Waiter(Arc::clone(&self.terminal))))
    }

    fn pid(&self) -> u32 {
        self.terminal.pid.as_raw_pid().unsigned_abs()
    }

    fn kill(&mut self) -> Result<()> {
        self.terminal.kill(self.on_close == ClosePolicy::KillTree)
    }

    fn close(&mut self) -> Result<()> {
        if std::mem::replace(&mut self.closed, true) {
            return Ok(());
        }
        match self.on_close {
            ClosePolicy::LeaveDetached => {
                self.terminal.hang_up();
                Ok(())
            }
            ClosePolicy::KillTree => self.kill(),
        }
    }
}

fn taken(operation: &str) -> Error {
    Error::new(operation, "ya se había entregado")
}

struct Waiter(Arc<Terminal>);

impl ExitWaiter for Waiter {
    fn wait(self: Box<Self>) -> Result<ExitStatus> {
        self.0.wait_exit()
    }
}
