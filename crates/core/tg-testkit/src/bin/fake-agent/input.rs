//! La entrada: bytes con un plazo, y lo que sobra de una orden para la
//! siguiente.

use std::io::{self, Read};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::thread;
use std::time::Instant;

use tg_testkit::fake_agent::{Piece, Scanner};

use crate::system::{self, Terminal};

/// Qué pasó al esperar más entrada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    /// Llegaron bytes.
    More,
    /// Venció el plazo.
    Expired,
    /// No va a llegar nada más.
    Ended,
}

pub struct Input {
    pub terminal: Terminal,
    /// Si la entrada es un terminal. No cambia.
    is_terminal: bool,
    /// Lo que llegó y no ha usado ninguna orden.
    pending: Vec<u8>,
    stream: Option<Stream>,
}

impl Input {
    pub fn open() -> io::Result<Self> {
        Ok(Self {
            terminal: Terminal::open()?,
            is_terminal: system::input_is_terminal(),
            pending: Vec::new(),
            stream: None,
        })
    }

    pub fn is_terminal(&self) -> bool {
        self.is_terminal
    }

    /// Espera a que lleguen más bytes, y los deja en `pending`.
    fn wait(&mut self, deadline: Option<Instant>) -> io::Result<Wait> {
        // En una consola de Windows en modo crudo hay que leer los registros,
        // y se puede preguntar si hay sin quedarse esperando.
        #[cfg(windows)]
        if self.is_terminal && self.terminal.is_raw() {
            loop {
                self.terminal.read_raw(&mut self.pending)?;
                if !self.pending.is_empty() {
                    return Ok(Wait::More);
                }
                if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                    return Ok(Wait::Expired);
                }
                thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        self.stream
            .get_or_insert_with(|| Stream::start(self.is_terminal))
            .wait(deadline, &mut self.pending)
    }

    /// Lee hasta el final de la primera secuencia de escape completa. Lo que
    /// llegue detrás se queda para la orden siguiente.
    pub fn read_sequence(&mut self, deadline: Instant) -> io::Result<(Wait, Vec<u8>)> {
        loop {
            if let Some(end) = sequence_end(&self.pending) {
                return Ok((Wait::More, self.take(end)));
            }
            let seen = self.pending.len();
            // `wait` solo sabe si hay algo pendiente, no si es nuevo.
            let before = self.take(seen);
            let wait = self.wait(Some(deadline));
            self.pending.splice(..0, before);
            let wait = wait?;
            if wait != Wait::More {
                let all = self.pending.len();
                return Ok((wait, self.take(all)));
            }
        }
    }

    /// Lee hasta el final de `marker`, o hasta el fin de la entrada, y da a
    /// `each` los bytes según llegan. Devuelve si vio la marca.
    pub fn read_until(
        &mut self,
        marker: Option<&[u8]>,
        mut each: impl FnMut(&[u8]) -> io::Result<()>,
    ) -> io::Result<bool> {
        // El final de lo que ya se ha dado, por si la marca llega partida.
        let mut tail: Vec<u8> = Vec::new();
        loop {
            if self.pending.is_empty() && self.wait(None)? == Wait::Ended {
                return Ok(false);
            }
            let old = tail.len();
            tail.append(&mut self.pending);
            let end = marker.and_then(|marker| find_end(&tail, marker));
            // Lo de detrás de la marca es de la orden siguiente.
            self.pending = tail.split_off(end.unwrap_or(tail.len()));
            each(&tail[old..])?;
            if end.is_some() {
                return Ok(true);
            }
            let keep = marker.map_or(0, |marker| marker.len() - 1);
            tail.drain(..tail.len().saturating_sub(keep));
        }
    }

    /// El byte siguiente, o `None` si no va a llegar ninguno más.
    pub fn next_byte(&mut self) -> io::Result<Option<u8>> {
        if self.pending.is_empty() && self.wait(None)? == Wait::Ended {
            return Ok(None);
        }
        Ok(self.take(1).pop())
    }

    /// Todo lo que haya llegado, un byte al menos, o `None` si no va a llegar nada más.
    pub fn next_chunk(&mut self) -> io::Result<Option<Vec<u8>>> {
        if self.pending.is_empty() && self.wait(None)? == Wait::Ended {
            return Ok(None);
        }
        Ok(Some(std::mem::take(&mut self.pending)))
    }

    /// Devuelve lo que no era de la orden que lo leyó, delante de lo que haya pendiente.
    pub fn put_back(&mut self, bytes: Vec<u8>) {
        self.pending.splice(..0, bytes);
    }

    fn take(&mut self, count: usize) -> Vec<u8> {
        self.pending.drain(..count).collect()
    }
}

/// Dónde acaba la primera secuencia de escape completa.
fn sequence_end(bytes: &[u8]) -> Option<usize> {
    let mut scanner = Scanner::default();
    bytes
        .iter()
        .position(|&byte| matches!(scanner.feed(byte), Some(Piece::Sequence { .. })))
        .map(|last| last + 1)
}

/// Dónde acaba el primer `marker`.
fn find_end(bytes: &[u8], marker: &[u8]) -> Option<usize> {
    bytes
        .windows(marker.len())
        .position(|window| window == marker)
        .map(|start| start + marker.len())
}

/// La entrada como flujo de bytes, leída en un hilo para poder esperarla con
/// un plazo: una tubería, un terminal de Unix o una consola de Windows por
/// líneas.
///
/// Lee solo cuando se le pide, para no quitarle la entrada a nadie. Una
/// lectura cuyo plazo venció sigue en marcha, y lo que traiga es de la orden
/// siguiente que lea.
struct Stream {
    ask: SyncSender<()>,
    answer: Receiver<io::Result<Vec<u8>>>,
    reading: bool,
    is_terminal: bool,
}

impl Stream {
    fn start(is_terminal: bool) -> Self {
        let (ask, asked) = sync_channel::<()>(1);
        let (reply, answer) = sync_channel(1);
        thread::spawn(move || {
            let mut buffer = vec![0; 64 * 1024];
            while asked.recv().is_ok() {
                let read = loop {
                    match io::stdin().lock().read(&mut buffer) {
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                        read => break read,
                    }
                };
                if reply
                    .send(read.map(|count| buffer[..count].to_vec()))
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            ask,
            answer,
            reading: false,
            is_terminal,
        }
    }

    fn wait(&mut self, deadline: Option<Instant>, into: &mut Vec<u8>) -> io::Result<Wait> {
        if !self.reading {
            // Si el hilo no está, se ve al recibir.
            let _ = self.ask.send(());
            self.reading = true;
        }
        let answer = match deadline {
            None => self
                .answer
                .recv()
                .map_err(|_| RecvTimeoutError::Disconnected),
            Some(deadline) => self
                .answer
                .recv_timeout(deadline.saturating_duration_since(Instant::now())),
        };
        let read = match answer {
            Ok(read) => read,
            Err(RecvTimeoutError::Timeout) => return Ok(Wait::Expired),
            Err(RecvTimeoutError::Disconnected) => {
                return Err(io::Error::other("se paró el hilo que lee la entrada"));
            }
        };
        self.reading = false;
        match read {
            Ok(bytes) if bytes.is_empty() => Ok(Wait::Ended),
            Ok(bytes) => {
                into.extend_from_slice(&bytes);
                Ok(Wait::More)
            }
            // En Unix, un terminal que se cierra da un error de entrada y
            // salida en lugar de cero bytes.
            Err(_) if cfg!(unix) && self.is_terminal => Ok(Wait::Ended),
            Err(error) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_primera_secuencia_completa_acaba_donde_debe() {
        for (bytes, end) in [
            (&b""[..], None),
            (b"abc", None),
            (b"\x1b[1;1", None),
            (b"\x1b[1;1R", Some(6)),
            (b"ab\x1b[1;1Rcd", Some(8)),
            (b"\x1b[?62;22c\x1b[1;1R", Some(9)),
            (b"\x1b]7501;?\x1b", None),
            (b"\x1b]7501;?\x1b\\", Some(10)),
            (b"\x1bP>|a\x1b\\", Some(7)),
        ] {
            assert_eq!(sequence_end(bytes), end, "{bytes:?}");
        }
    }

    #[test]
    fn la_marca_se_encuentra_entera() {
        assert_eq!(find_end(b"abcabc", b"bc"), Some(3));
        assert_eq!(find_end(b"ab", b"abc"), None);
        assert_eq!(find_end(b"", b"a"), None);
    }
}
