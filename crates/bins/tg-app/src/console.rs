//! El terminal desde el que se ha lanzado el programa, si lo hay.
//!
//! En Windows, la versión de `release` no tiene consola, para que no salga una al abrir la
//! app con doble clic. A cambio, lo que escribe solo se ve si va a un archivo o a otro
//! programa (`termigod --version | more`): escribirlo en la consola de quien la lanzó pide
//! código inseguro, que este crate no puede llevar.

use std::io::{self, Write};

/// Escribe `text` en la salida, y dice si hay quien lo lea.
pub(crate) fn say(text: &str) -> bool {
    write(text, is_open(&io::stdout()), io::stdout())
}

/// Lo mismo, en la de los errores.
pub(crate) fn complain(text: &str) -> bool {
    write(text, is_open(&io::stderr()), io::stderr())
}

fn write(text: &str, open: bool, mut to: impl Write) -> bool {
    // Quien lee puede haberse ido, y no es un fallo nuestro.
    let written = writeln!(to, "{}", text.trim_end()).and_then(|()| to.flush());
    open && written.is_ok()
}

/// Si la salida va a algún sitio. Con una que no va a ninguno, la biblioteca estándar hace
/// como que escribe.
#[cfg(windows)]
fn is_open(output: &impl std::os::windows::io::AsHandle) -> bool {
    use std::os::windows::io::AsRawHandle as _;

    let handle = output.as_handle();
    // Quien nace sin consola puede traer un número que no es nada: no se deja copiar.
    !handle.as_raw_handle().is_null() && handle.try_clone_to_owned().is_ok()
}

#[cfg(not(windows))]
fn is_open<T>(_: &T) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_escribe_con_un_solo_salto_al_final() {
        let mut text = Vec::new();
        assert!(write("uno\ndos\n\n", true, &mut text));
        assert_eq!(text, b"uno\ndos\n");
        assert!(!write("uno", false, &mut text));
    }

    #[test]
    fn si_quien_lee_se_ha_ido_no_pasa_nada() {
        struct Gone;
        impl Write for Gone {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        assert!(!write("uno", true, Gone));
    }
}
