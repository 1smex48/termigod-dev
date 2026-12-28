//! La salida: cada orden, en una sola escritura.

use std::fs::File;
use std::io::{self, Write};
use std::sync::{Mutex, MutexGuard, PoisonError};

use tg_testkit::fake_agent::Report;

use crate::system::Screen;

/// La salida del proceso. La comparten el guion y el hilo que avisa de Ctrl+C.
pub struct Output(Mutex<State>);

struct State {
    screen: Screen,
    /// Un archivo en el que se repiten los avisos.
    copy: Option<File>,
    /// El número del aviso siguiente.
    next: u64,
}

impl Output {
    /// La abre. Los avisos se repiten al final de `copy`, si lo hay.
    pub fn open(copy: Option<File>) -> io::Result<Self> {
        Ok(Self(Mutex::new(State {
            screen: Screen::open()?,
            copy,
            next: 0,
        })))
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Escribe `bytes` en una sola escritura, sin pasar por el búfer de
    /// `std::io::Stdout`, que la partiría en el último salto de línea.
    pub fn write(&self, bytes: &[u8]) -> io::Result<()> {
        self.lock().screen.write(bytes)
    }

    /// Deja la salida en el modo en que estaba.
    pub fn restore(&self) -> io::Result<()> {
        self.lock().screen.restore()
    }

    /// Escribe un aviso en su línea, y lo repite en su archivo si lo hay.
    pub fn report(&self, report: &Report) -> io::Result<()> {
        self.say(report, true)
    }

    /// Escribe un aviso solo en su archivo o, si no lo hay, en su línea. Es para lo que se le
    /// escribe a un agente: cientos de líneas se llevarían de la pantalla lo que él enseña.
    pub fn note(&self, report: &Report) -> io::Result<()> {
        self.say(report, false)
    }

    fn say(&self, report: &Report, is_shown: bool) -> io::Result<()> {
        let mut state = self.lock();
        let line = format!("<<{}:{report}>>\r\n", state.next);
        state.next += 1;
        if let Some(copy) = &mut state.copy {
            copy.write_all(line.as_bytes())?;
            if !is_shown {
                return Ok(());
            }
        }
        state.screen.write(line.as_bytes())
    }
}
