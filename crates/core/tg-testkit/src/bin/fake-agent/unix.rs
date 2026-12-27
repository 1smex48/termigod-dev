//! Lo que en Unix pasa por `rustix`.

use std::fs::File;
use std::io::{self, IsTerminal, Write};
use std::os::fd::AsFd;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use rustix::termios::{self, OptionalActions, Termios};
use tg_testkit::fake_agent::Report;

/// La salida.
pub struct Screen(File);

impl Screen {
    pub fn open() -> io::Result<Self> {
        Ok(Self(File::from(io::stdout().as_fd().try_clone_to_owned()?)))
    }

    pub fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0.write_all(bytes)
    }

    /// Escribir no cambia el modo de un terminal de Unix.
    pub fn restore(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// El modo de la entrada.
pub struct Terminal {
    /// El modo de antes, en modo crudo.
    original: Option<Termios>,
}

impl Terminal {
    pub fn open() -> io::Result<Self> {
        Ok(Self { original: None })
    }

    pub fn is_raw(&self) -> bool {
        self.original.is_some()
    }

    pub fn set_raw(&mut self) -> io::Result<()> {
        if self.is_raw() {
            return Ok(());
        }
        let original = termios::tcgetattr(io::stdin())?;
        let mut raw = original.clone();
        raw.make_raw();
        termios::tcsetattr(io::stdin(), OptionalActions::Now, &raw)?;
        self.original = Some(original);
        Ok(())
    }

    pub fn set_cooked(&mut self) -> io::Result<()> {
        if let Some(original) = self.original.take() {
            termios::tcsetattr(io::stdin(), OptionalActions::Now, &original)?;
        }
        Ok(())
    }

    pub fn read_keys(&mut self, _each: &mut dyn FnMut(Report) -> io::Result<()>) -> io::Result<()> {
        Err(io::Error::other("solo hay registros de consola en Windows"))
    }
}

/// Espera, antes de salir, a que se haya leído lo que se ha escrito. Cinco segundos como mucho,
/// porque puede que no lea nadie.
///
/// En macOS, si nadie lee mientras el último programa cierra el terminal, el sistema tira lo
/// que quedaba (nota 0003), y a un test se le podía escapar todo con la máquina cargada. Linux
/// lo guarda, y ahí no espera nada.
pub fn wait_until_read() {
    const LIMIT: Duration = Duration::from_secs(5);
    let (done, wait) = mpsc::channel();
    thread::spawn(move || {
        // En una tubería es un error, y no hay nada que esperar.
        let _ = termios::tcdrain(io::stdout());
        let _ = done.send(());
    });
    let _ = wait.recv_timeout(LIMIT);
}

/// Si la entrada es un terminal.
pub fn input_is_terminal() -> bool {
    io::stdin().is_terminal()
}

/// Columnas y filas del terminal de la salida.
pub fn size() -> Option<(u16, u16)> {
    let size = termios::tcgetwinsize(io::stdout()).ok()?;
    Some((size.ws_col, size.ws_row))
}

/// Suelto: en su propio grupo de procesos, para que no le llegue lo que se
/// mande al grupo de `fake-agent`.
pub fn detach(command: &mut Command) {
    command.process_group(0);
}
