//! Lo que en Windows pasa por `crossterm_winapi`.
//!
//! La entrada en modo crudo se lee como registros de consola, y no con
//! `std::io::Stdin` ni como archivo, porque es la única de las tres vías que
//! da lo que mandó el terminal byte a byte. Medido el 2026-12-22 con ConPTY,
//! el del sistema y el par 1.25: `Stdin` se come un Ctrl+Z al final de un
//! trozo y lo da solo como fin de la entrada, y un archivo da los caracteres
//! en la página de códigos de la consola (`ñ` llega como 0xa4 y un emoji,
//! como `??`). Con el par 1.25, el byte 0x00 no llega por ninguna: no deja
//! ningún registro.

use std::fs::File;
use std::io::{self, Write};
use std::iter::repeat_n;
use std::os::windows::io::AsHandle;
use std::os::windows::process::CommandExt;
use std::process::Command;

use crossterm_winapi::{Console, ConsoleMode, Handle, InputRecord, ScreenBuffer};
use tg_testkit::fake_agent::Report;

// Los nombres son los de `consoleapi.h` y `winbase.h`.
const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;
const ENABLE_EXTENDED_FLAGS: u32 = 0x0080;
const ENABLE_VIRTUAL_TERMINAL_INPUT: u32 = 0x0200;
const VK_MENU: u16 = 0x12;
/// No es ninguna tecla: con Ctrl, la que manda la consola del sistema por el
/// byte 0x00, sin carácter.
const VK_NUL: u16 = 0x40;
const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// La salida.
pub enum Screen {
    Console {
        console: Console,
        mode: ConsoleMode,
        /// El modo de antes de abrirla.
        original: u32,
    },
    Stream(File),
}

impl Screen {
    pub fn open() -> io::Result<Self> {
        let handle = Handle::output_handle()?;
        let mode = ConsoleMode::from(handle.clone());
        // Solo una consola tiene modo. `IsTerminal` no sirve aquí: también da
        // por terminal una tubería de mintty.
        let Ok(original) = mode.mode() else {
            let handle = io::stdout().as_handle().try_clone_to_owned()?;
            return Ok(Self::Stream(File::from(handle)));
        };
        // Sin esto la consola pinta las secuencias en lugar de cumplirlas.
        mode.set_mode(original | ENABLE_VIRTUAL_TERMINAL_PROCESSING)?;
        Ok(Self::Console {
            console: Console::from(handle),
            mode,
            original,
        })
    }

    /// La deja en el modo en que estaba.
    pub fn restore(&mut self) -> io::Result<()> {
        match self {
            Self::Stream(_) => Ok(()),
            Self::Console { mode, original, .. } => mode.set_mode(*original),
        }
    }

    /// En una consola, con una llamada a `WriteConsoleW`, para que el texto
    /// no dependa de su página de códigos.
    pub fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        match self {
            Self::Stream(file) => file.write_all(bytes),
            Self::Console { .. } if str::from_utf8(bytes).is_err() => Err(io::Error::other(
                "en una consola de Windows solo se puede escribir UTF-8",
            )),
            Self::Console { console, .. } => console.write_char_buffer(bytes).map(drop),
        }
    }
}

/// El modo de la entrada.
pub struct Terminal {
    /// El modo de antes, en modo crudo.
    original: Option<u32>,
    /// La primera mitad de un par suplente que llegó sola.
    half: Option<u16>,
}

impl Terminal {
    pub fn open() -> io::Result<Self> {
        Ok(Self {
            original: None,
            half: None,
        })
    }

    pub fn is_raw(&self) -> bool {
        self.original.is_some()
    }

    /// Solo entrada VT: sin líneas, sin eco y sin tratar Ctrl+C.
    pub fn set_raw(&mut self) -> io::Result<()> {
        self.set_mode(ENABLE_VIRTUAL_TERMINAL_INPUT)
    }

    fn set_mode(&mut self, wanted: u32) -> io::Result<()> {
        let mode = ConsoleMode::from(Handle::input_handle()?);
        let before = mode.mode()?;
        mode.set_mode(wanted)?;
        self.original.get_or_insert(before);
        Ok(())
    }

    pub fn set_cooked(&mut self) -> io::Result<()> {
        if let Some(original) = self.original.take() {
            ConsoleMode::from(Handle::input_handle()?).set_mode(original)?;
        }
        Ok(())
    }

    /// Añade a `into`, en UTF-8, lo que haya llegado, sin esperar.
    pub fn read_raw(&mut self, into: &mut Vec<u8>) -> io::Result<()> {
        let mut units: Vec<u16> = self.half.take().into_iter().collect();
        for record in Console::from(Handle::input_handle()?).read_console_input()? {
            if let InputRecord::KeyEvent(key) = record
                && let Some(unit) = typed(key.key_down, key.virtual_key_code, key.u_char)
            {
                units.extend(repeat_n(unit, times(key.repeat_count)));
            }
        }
        if units
            .last()
            .is_some_and(|unit| (0xd800..0xdc00).contains(unit))
        {
            self.half = units.pop();
        }
        into.extend_from_slice(String::from_utf16_lossy(&units).as_bytes());
        Ok(())
    }

    /// Da cada tecla a `each` hasta que se pulsa Ctrl+D.
    pub fn read_keys(&mut self, each: &mut dyn FnMut(Report) -> io::Result<()>) -> io::Result<()> {
        let before = self.original;
        // Sin entrada VT, que convertiría las teclas en secuencias.
        self.set_mode(ENABLE_EXTENDED_FLAGS)?;
        let console = Console::from(Handle::input_handle()?);
        loop {
            let InputRecord::KeyEvent(key) = console.read_single_input_event()? else {
                continue;
            };
            let modifiers = (0..32)
                .map(|bit| 1 << bit)
                .filter(|&bit| key.control_key_state.has_state(bit))
                .sum();
            for _ in 0..times(key.repeat_count) {
                each(Report::Key {
                    virtual_key: key.virtual_key_code,
                    unit: key.u_char,
                    modifiers,
                    down: key.key_down,
                })?;
            }
            if key.key_down && key.u_char == 0x04 {
                break;
            }
        }
        match before {
            Some(_) => self.set_raw(),
            None => self.set_cooked(),
        }
    }
}

/// La unidad UTF-16 que escribe un registro de tecla, si escribe alguna.
///
/// Las que manda el terminal como texto o como secuencia llegan al pulsar, con
/// la tecla 0. Las pulsaciones que no escriben nada, como la de Mayúsculas,
/// llevan un 0 en el carácter. Y la consola del sistema manda lo que no está
/// en el teclado, como un emoji, con Alt y el teclado numérico: el carácter
/// va al soltar Alt.
fn typed(down: bool, virtual_key: u16, unit: u16) -> Option<u16> {
    let writes = if down {
        unit != 0 || matches!(virtual_key, 0 | VK_NUL)
    } else {
        unit != 0 && virtual_key == VK_MENU
    };
    writes.then_some(unit)
}

/// Cuántas teclas son un registro: la consola junta en uno las iguales que
/// llegan seguidas antes de que nadie las lea.
fn times(repeat_count: u16) -> usize {
    repeat_count.max(1).into()
}

/// La consola guarda lo que se ha escrito aunque el programa acabe: no hay nada que esperar.
pub fn wait_until_read() {}

/// Si la entrada es una consola.
pub fn input_is_terminal() -> bool {
    Handle::input_handle().is_ok_and(|handle| ConsoleMode::from(handle).mode().is_ok())
}

/// Columnas y filas de la ventana de la consola.
pub fn size() -> Option<(u16, u16)> {
    let info = ScreenBuffer::from(Handle::output_handle().ok()?)
        .info()
        .ok()?;
    // Da la última columna y la última fila, contadas desde 0.
    let size = info.terminal_size();
    Some((
        u16::try_from(size.width + 1).ok()?,
        u16::try_from(size.height + 1).ok()?,
    ))
}

/// Suelto: fuera del job y con su propia consola, sin ventana.
pub fn detach(command: &mut Command) {
    command.creation_flags(CREATE_BREAKAWAY_FROM_JOB | CREATE_NO_WINDOW);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn de_los_registros_sale_solo_lo_que_se_escribe() {
        // Los que manda ConPTY, vistos con el par 1.25 y con el del sistema.
        for (record, expected) in [
            // Un carácter de una secuencia.
            ((true, 0, 0x1b), Some(0x1b)),
            ((true, 0, 0x1a), Some(0x1a)),
            // Una tecla normal, al pulsarla y al soltarla.
            ((true, 0x41, 0x61), Some(0x61)),
            ((false, 0x41, 0x61), None),
            // Ctrl, Mayúsculas y Alt solas.
            ((true, 0x11, 0), None),
            ((true, 0x10, 0), None),
            // El byte 0x00, con el del sistema.
            ((true, 0x40, 0), Some(0)),
            ((false, 0x40, 0), None),
            ((false, 0x12, 0), None),
            // Medio emoji, con Alt y el teclado numérico.
            ((true, 0x66, 0), None),
            ((false, 0x12, 0xd83d), Some(0xd83d)),
        ] {
            let (down, virtual_key, unit) = record;
            assert_eq!(typed(down, virtual_key, unit), expected, "{record:x?}");
        }
    }
}
