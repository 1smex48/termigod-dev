//! Leer del maestro hasta el fin de flujo, y escribir en él.

use std::io::{self, Read, Write};
use std::os::fd::OwnedFd;
use std::sync::Arc;
use std::thread;

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;

use super::terminal::Terminal;

/// Lo que se lee como mucho después de colgar.
///
/// Es más de lo que el sistema guarda de un terminal, así que lo escrito antes
/// llega entero. Sin un tope, un programa que siguiera escribiendo no dejaría
/// que esto acabara nunca.
const TAIL: usize = 256 * 1024;

/// Lo que escriben los programas.
pub(super) struct Reader {
    terminal: Arc<Terminal>,
    /// `None` desde el fin de flujo.
    master: Option<Arc<OwnedFd>>,
    /// Lo que falta para [`TAIL`].
    tail: usize,
}

impl Reader {
    pub(super) fn new(terminal: &Arc<Terminal>) -> Self {
        Self {
            terminal: Arc::clone(terminal),
            master: terminal.master(),
            tail: TAIL,
        }
    }
}

impl Read for Reader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        while let Some(master) = &self.master {
            // Antes de leer: si ya se había colgado y no hay nada, no queda nada
            // de lo que se escribió hasta entonces.
            let finished = self.terminal.is_finished();
            let len = if finished {
                buffer.len().min(self.tail)
            } else {
                buffer.len()
            };
            match rustix::io::read(master, &mut buffer[..len]) {
                Ok(0) => {}
                Ok(count) => {
                    if finished {
                        self.tail -= count;
                    }
                    return Ok(count);
                }
                Err(Errno::INTR) => continue,
                Err(Errno::AGAIN) if !finished => {
                    self.terminal.wait_ready(master, PollFlags::IN);
                    continue;
                }
                // Linux da EIO, y macOS 0 bytes, cuando no queda ningún
                // programa con el terminal abierto.
                Err(_) => {}
            }
            self.master = None;
        }
        Ok(0)
    }
}

impl Drop for Reader {
    /// Si no se había llegado al fin de flujo, ya no va a leer nadie. Un
    /// programa que siga escribiendo se pararía para siempre al llenar lo que
    /// cabe, así que para él es como si se cerrara el terminal. A uno que no
    /// escribe no le pasa nada hasta que se cierre.
    ///
    /// Sin lector, dar el aviso de cierre es también colgar.
    fn drop(&mut self) {
        // El aviso ya se dio, y no hay nada que esperar.
        if self.terminal.lose_reader() {
            return self.terminal.finish();
        }
        let Some(master) = self.master.take() else {
            return;
        };
        let terminal = Arc::clone(&self.terminal);
        let started = thread::Builder::new()
            .name("tg-pty-sin-lector".to_owned())
            .spawn(move || {
                let ready = loop {
                    let ready = terminal.wait_ready(&master, PollFlags::IN);
                    if !ready.is_empty() || terminal.is_finished() {
                        break ready;
                    }
                };
                if ready.contains(PollFlags::IN) {
                    terminal.hang_up();
                }
            });
        if started.is_err() {
            self.terminal.hang_up();
        }
    }
}

/// Lo que se les escribe a los programas. Se para mientras no lo lean.
pub(super) struct MasterWriter(pub(super) Arc<Terminal>);

impl Write for MasterWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        // Una copia para cada escritura: si se la quedara, el terminal no se
        // cerraría mientras alguien tuviera el escritor.
        while let Some(master) = self.0.master() {
            if is_abandoned(&master) {
                break;
            }
            match rustix::io::write(&master, bytes) {
                Ok(count) => return Ok(count),
                Err(Errno::INTR) => {}
                Err(Errno::AGAIN) => {
                    self.0.wait_ready(&master, PollFlags::OUT);
                }
                Err(_) => break,
            }
        }
        Err(io::ErrorKind::BrokenPipe.into())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Si ningún programa tiene ya el terminal abierto.
///
/// En macOS, escribir es entonces un error. Linux, en cambio, lo guarda para
/// quien pudiera abrirlo después, y cuando ya no le cabe dice a la vez que no se
/// puede escribir y que no hay nada que esperar: el hilo que escribe daría
/// vueltas sin parar.
fn is_abandoned(master: &OwnedFd) -> bool {
    /// Solo se mira, sin esperar.
    const NOW: Timespec = Timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // Que se haya colgado lo dice siempre, sin pedirlo.
    let mut fds = [PollFd::new(master, PollFlags::empty())];
    poll(&mut fds, Some(&NOW)).is_ok() && fds[0].revents().contains(PollFlags::HUP)
}
