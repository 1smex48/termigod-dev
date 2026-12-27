//! Un pseudoterminal del par, sin el programa.

use std::io;
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::thread;
use std::time::Duration;

use tg_types::GridSize;
use windows_sys::Win32::System::Console::{COORD, HPCON};
use windows_sys::core::HRESULT;

use super::attached;
use super::pair::Pair;
use super::process::Process;
use super::resize::Resizer;
use crate::{Error, GlyphWidth, Result};

/// Los flags de creación que eligen cómo se mide la anchura, los de
/// `conpty.h`. Es lo único que se pide: nunca `PSEUDOCONSOLE_INHERIT_CURSOR`
/// (0x01), con el que el arranque puede esperar a que el terminal diga dónde
/// está el cursor (nota 0003, trampa 1).
pub(super) fn width_flags(width: GlyphWidth) -> u32 {
    match width {
        GlyphWidth::Grapheme => 0x08,
        GlyphWidth::Wcswidth => 0x10,
        GlyphWidth::Console => 0x18,
    }
}

/// El tamaño como lo cuenta la consola de Windows, con enteros de 16 bits con
/// signo. Uno que no cabe es un error: convertido a la fuerza saldría negativo.
pub(super) fn coord(operation: &str, size: GridSize) -> Result<COORD> {
    match (i16::try_from(size.cols()), i16::try_from(size.rows())) {
        (Ok(cols), Ok(rows)) => Ok(COORD { X: cols, Y: rows }),
        _ => Err(Error::new(
            operation,
            format!(
                "Windows no admite más de {} columnas ni filas, y se piden {size}",
                i16::MAX
            ),
        )),
    }
}

const RESIZE: &str = "redimensionar";

/// Lo que se espera al cerrar, como mucho, a que arranque el programa. Lo normal
/// son unos 12 ms desde que se lanza. Cabe en los 10 segundos que da `tg-term`
/// antes de matar, y solo lo agota uno que no use la consola.
const START_LIMIT: Duration = Duration::from_secs(5);

/// Un pseudoterminal abierto. Soltarlo lo cierra, en otro hilo.
pub(super) struct PseudoConsole {
    pair: &'static Pair,
    raw: HPCON,
    resizer: Resizer,
    /// El programa que se ha lanzado en él, si se ha llegado a lanzar.
    program: Option<Process>,
}

impl PseudoConsole {
    /// Lo abre con `input`, de donde lee, y `output`, donde escribe.
    ///
    /// Se queda con los dos extremos y los suelta: el anfitrión tiene ya sus
    /// copias, y con estos abiertos no se enteraría de que se ha ido el otro
    /// lado (nota 0003, trampa 6).
    pub(super) fn open(
        pair: &'static Pair,
        size: COORD,
        input: OwnedHandle,
        output: OwnedHandle,
        flags: u32,
    ) -> Result<Self> {
        pair.host_present()?;
        let mut raw: HPCON = 0;
        // SAFETY: los dos handles están abiertos hasta que acaba esta función,
        // y `raw` recibe el resultado.
        let result = unsafe {
            (pair.create)(
                size,
                input.as_raw_handle(),
                output.as_raw_handle(),
                flags,
                &mut raw,
            )
        };
        check("abrir el pseudoterminal", "crearlo", result)?;
        Ok(Self::with_raw(pair, raw))
    }

    fn with_raw(pair: &'static Pair, raw: HPCON) -> Self {
        let resizer = Resizer::new(move |size| {
            // SAFETY: está abierto: para cerrarlo se espera antes a que nadie
            // esté aquí, y ya no vuelve a llamarse.
            check(RESIZE, "cambiarle el tamaño", unsafe {
                (pair.resize)(raw, size)
            })
        });
        Self {
            pair,
            raw,
            resizer,
            program: None,
        }
    }

    /// Dice qué programa se ha puesto en marcha, para no cerrarlo antes de que
    /// llegue a la consola.
    pub(super) fn started(&mut self, program: &Process) {
        self.program = Some(program.clone());
    }

    /// Lo que pide `CreateProcessW` para pegar un programa a él.
    pub(super) fn raw(&self) -> HPCON {
        self.raw
    }

    /// Su anfitrión, ya comprobado.
    pub(super) fn host(&self) -> Result<OwnedHandle> {
        self.pair.host(self.raw)
    }

    /// Pide el cambio de tamaño, sin esperar a nada.
    pub(super) fn resize(&self, size: GridSize) -> Result<()> {
        self.resizer.request(RESIZE, coord(RESIZE, size)?)
    }

    /// Deja que el anfitrión acabe solo cuando se vaya el último programa. Sin
    /// esto, el fin de flujo no llega hasta que alguien cierra (nota 0003,
    /// trampa 5). Va cuando ya hay un programa pegado, que lo mantiene vivo.
    pub(super) fn release(&self) -> Result<()> {
        // SAFETY: está abierto.
        check("abrir el pseudoterminal", "dejar que acabe solo", unsafe {
            (self.pair.release)(self.raw)
        })
    }
}

impl Drop for PseudoConsole {
    /// En otro hilo, porque puede tardar: hay versiones de Windows en las que
    /// la llamada espera a que alguien lea lo que queda de la salida (nota
    /// 0003, trampa 7), y quien lee puede ser justo quien cierra.
    ///
    /// Antes espera a que el programa esté en la consola. El anfitrión avisa del
    /// cierre una sola vez, a los que hay: el que llega después no se entera y
    /// sigue como si nada, o no puede arrancar (nota 0003, «Decisiones
    /// (2026-12-25)»).
    fn drop(&mut self) {
        let (close, raw) = (self.pair.close, self.raw);
        let resizer = self.resizer.clone();
        let program = self.program.take();
        let closing = move || {
            resizer.stop();
            if let Some(program) = &program {
                attached::wait_started(program, START_LIMIT);
            }
            // SAFETY: estaba abierto, y ya no lo tiene nadie más: ni quien lo ha
            // soltado, ni el hilo que le cambiaba el tamaño.
            unsafe { close(raw) }
        };
        let thread = thread::Builder::new().name("tg-pty-cierre".to_owned());
        // Si Windows no da ni un hilo, se cierra aquí: peor sería no cerrarlo.
        if thread.spawn(closing.clone()).is_err() {
            closing();
        }
    }
}

/// El error de una función de ConPTY, si lo dio.
fn check(operation: &str, action: &str, result: HRESULT) -> Result<()> {
    if result >= 0 {
        return Ok(());
    }
    // Los que son un error de Windows llevan su número en la mitad de abajo.
    let code = match result as u32 {
        code @ 0x8007_0000..=0x8007_ffff => (code & 0xffff) as i32,
        _ => result,
    };
    Err(Error::system(
        operation,
        format!("el par de ConPTY no pudo {action}"),
        &io::Error::from_raw_os_error(code),
    ))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Mutex, OnceLock};
    use std::time::Instant;

    use super::*;

    fn wait_until(ready: impl Fn() -> bool) {
        let start = Instant::now();
        while !ready() && start.elapsed() < Duration::from_secs(30) {
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn los_flags_son_los_de_la_cabecera_y_nunca_heredan_el_cursor() {
        let flags = [
            GlyphWidth::Grapheme,
            GlyphWidth::Wcswidth,
            GlyphWidth::Console,
        ]
        .map(width_flags);
        assert_eq!(flags, [0x08, 0x10, 0x18]);
        const INHERIT_CURSOR: u32 = 0x01;
        assert!(flags.iter().all(|flags| flags & INHERIT_CURSOR == 0));
    }

    #[test]
    fn un_tamano_que_no_cabe_es_un_error() {
        let size = |cols, rows| coord("x", GridSize::new(cols, rows).unwrap());
        let coord = size(32_767, 1).unwrap();
        assert_eq!((coord.X, coord.Y), (32_767, 1));
        for (cols, rows) in [(32_768, 1), (1, 32_768), (u16::MAX, u16::MAX)] {
            let error = size(cols, rows).err().unwrap();
            assert!(
                error.detail().contains(&format!("se piden {cols}x{rows}")),
                "{error}"
            );
        }
    }

    /// Con el par de verdad no se notaría, porque el 1.25 no espera a nadie al
    /// cerrar *[medido: con el cierre en línea pasan los demás tests]*.
    #[test]
    fn soltarlo_no_espera_a_que_se_cierre() {
        static PAIR: OnceLock<Pair> = OnceLock::new();
        static DROPPED: AtomicBool = AtomicBool::new(false);
        /// Lo que se cerró, y si el que lo soltó ya había seguido.
        static CLOSED: Mutex<Option<(HPCON, bool)>> = Mutex::new(None);

        unsafe extern "system" fn resize(_: HPCON, _: COORD) -> HRESULT {
            0
        }
        unsafe extern "system" fn close(raw: HPCON) {
            wait_until(|| DROPPED.load(Ordering::SeqCst));
            *CLOSED.lock().unwrap() = Some((raw, DROPPED.load(Ordering::SeqCst)));
        }

        let pair = PAIR.get_or_init(|| Pair::fake(resize, close));
        drop(PseudoConsole::with_raw(pair, 7));
        DROPPED.store(true, Ordering::SeqCst);
        wait_until(|| CLOSED.lock().unwrap().is_some());
        assert_eq!(*CLOSED.lock().unwrap(), Some((7, true)));
    }

    /// Cerrarlo libera lo que hay detrás del `HPCON`, que el hilo de los cambios
    /// de tamaño puede estar usando.
    #[test]
    fn no_se_cierra_mientras_se_le_cambia_el_tamano() {
        static PAIR: OnceLock<Pair> = OnceLock::new();
        static RESIZING: AtomicBool = AtomicBool::new(false);
        /// Si al cerrarlo se le estaba cambiando el tamaño.
        static CLOSED: Mutex<Option<bool>> = Mutex::new(None);

        unsafe extern "system" fn resize(_: HPCON, _: COORD) -> HRESULT {
            RESIZING.store(true, Ordering::SeqCst);
            thread::sleep(Duration::from_millis(200));
            RESIZING.store(false, Ordering::SeqCst);
            0
        }
        unsafe extern "system" fn close(_: HPCON) {
            *CLOSED.lock().unwrap() = Some(RESIZING.load(Ordering::SeqCst));
        }

        let pair = PAIR.get_or_init(|| Pair::fake(resize, close));
        let console = PseudoConsole::with_raw(pair, 7);
        console.resize(GridSize::new(80, 24).unwrap()).unwrap();
        wait_until(|| RESIZING.load(Ordering::SeqCst));
        drop(console);
        wait_until(|| CLOSED.lock().unwrap().is_some());
        assert_eq!(*CLOSED.lock().unwrap(), Some(false));
    }

    #[test]
    fn un_hresult_dice_su_error_de_windows() {
        assert_eq!(check("x", "y", 0), Ok(()));
        assert_eq!(check("x", "y", 1), Ok(()));
        // E_INVALIDARG es el error 87 de Windows; E_UNEXPECTED no es ninguno.
        for (result, code) in [(0x8007_0057u32, 87), (0x8000_ffff, 0x8000_ffffu32 as i32)] {
            let error = check("x", "y", result as HRESULT).unwrap_err();
            assert_eq!(error.os_error(), Some(code), "{error}");
        }
    }
}
