//! Los cambios de tamaño, fuera del hilo de quien los pide.
//!
//! El par se los manda al anfitrión por una tubería en la que caben unos 680, y
//! el anfitrión deja de leerla mientras está parado escribiendo una salida que
//! nadie lee. Quien los pidiera entonces se pararía con el `Pty` prestado, sin
//! poder cerrarlo ni matar el programa.

use std::os::windows::io::AsRawHandle;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows_sys::Win32::Foundation::{ERROR_BROKEN_PIPE, ERROR_NO_DATA};
use windows_sys::Win32::System::Console::COORD;
use windows_sys::Win32::System::IO::CancelSynchronousIo;

use crate::{Error, Result};

/// Hace los cambios de tamaño de uno en uno, en un hilo que solo existe
/// mientras hay alguno. De los que llegan entre tanto vale el último.
#[derive(Clone)]
pub(super) struct Resizer(Arc<Shared>);

struct Shared {
    /// Lo que cambia el tamaño, y puede pararse.
    apply: Box<dyn Fn(COORD) -> Result<()> + Send + Sync>,
    state: Mutex<State>,
    idle: Condvar,
}

#[derive(Default)]
struct State {
    /// El que falta por hacer.
    pending: Option<COORD>,
    /// El hilo que los hace, si está en marcha.
    worker: Option<JoinHandle<()>>,
    /// El error del último.
    failed: Option<Error>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn work(&self) {
        let mut state = self.lock();
        while let Some(size) = state.pending.take() {
            drop(state);
            let result = (self.apply)(size);
            state = self.lock();
            state.failed = result.err().filter(|error| !is_gone(error));
        }
        // Desde aquí ya no se llama a `apply`.
        state.worker = None;
        self.idle.notify_all();
    }
}

/// Si es que el anfitrión ya ha acabado, y no queda nada que redimensionar.
fn is_gone(error: &Error) -> bool {
    [ERROR_NO_DATA, ERROR_BROKEN_PIPE]
        .iter()
        .any(|&code| error.os_error() == Some(code as i32))
}

impl Resizer {
    pub(super) fn new(apply: impl Fn(COORD) -> Result<()> + Send + Sync + 'static) -> Self {
        Self(Arc::new(Shared {
            apply: Box::new(apply),
            state: Mutex::default(),
            idle: Condvar::new(),
        }))
    }

    /// Pide un cambio, y no espera a que se haga. Si falló el anterior, da su
    /// error y no hace nada más.
    pub(super) fn request(&self, operation: &str, size: COORD) -> Result<()> {
        let mut state = self.0.lock();
        if let Some(error) = state.failed.take() {
            return Err(error);
        }
        if state.worker.is_none() {
            let shared = Arc::clone(&self.0);
            // Lo primero que hace es esperar a que se suelte `state`.
            let worker = thread::Builder::new()
                .name("tg-pty-tamano".to_owned())
                .spawn(move || shared.work())
                .map_err(|error| Error::system(operation, "no se pudo crear su hilo", &error))?;
            state.worker = Some(worker);
        }
        state.pending = Some(size);
        Ok(())
    }

    /// Deja lo que falte, y vuelve cuando nadie está ya cambiando el tamaño.
    /// Después no se puede pedir ninguno más.
    pub(super) fn stop(&self) {
        let mut state = self.0.lock();
        state.pending = None;
        while let Some(worker) = &state.worker {
            // SAFETY: el handle está abierto: es del hilo, que lo suelta con
            // este mismo cerrojo. Si no está parado en ninguna llamada, no hace
            // nada.
            unsafe { CancelSynchronousIo(worker.as_raw_handle()) };
            // Puede que fuera a pararse justo ahora: se repite hasta que acabe.
            (state, _) = self
                .0
                .idle
                .wait_timeout(state, Duration::from_millis(5))
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{self, Read, Write};
    use std::sync::mpsc::{Receiver, channel};

    use super::*;

    const SOON: Duration = Duration::from_secs(30);

    fn size(cols: i16) -> COORD {
        COORD { X: cols, Y: 1 }
    }

    fn wait_idle(resizer: &Resizer) {
        while resizer.0.lock().worker.is_some() {
            thread::yield_now();
        }
    }

    /// Las anchuras que se aplican, según van llegando.
    fn next(applied: &Receiver<i16>) -> i16 {
        applied.recv_timeout(SOON).unwrap()
    }

    #[test]
    fn pedirlos_no_espera_y_se_hace_el_ultimo() {
        let ((pass, passed), (sender, applied)) = (channel(), channel());
        let passed = Mutex::new(passed);
        let resizer = Resizer::new(move |size| {
            sender.send(size.X).unwrap();
            passed.lock().unwrap().recv().unwrap();
            Ok(())
        });
        resizer.request("x", size(1)).unwrap();
        assert_eq!(next(&applied), 1);
        // Con el primero parado, los demás se quedan en uno.
        (2..=2000).for_each(|cols| resizer.request("x", size(cols)).unwrap());
        assert!(applied.try_recv().is_err());
        pass.send(()).unwrap();
        assert_eq!(next(&applied), 2000);
        pass.send(()).unwrap();
        wait_idle(&resizer);
        assert!(applied.try_recv().is_err());
        // Y el hilo que ya acabó no estorba al siguiente.
        pass.send(()).unwrap();
        resizer.request("x", size(3)).unwrap();
        assert_eq!(next(&applied), 3);
    }

    #[test]
    fn el_error_de_uno_sale_en_el_siguiente_salvo_que_ya_no_haya_anfitrion() {
        let resizer = Resizer::new(|size| {
            let error = io::Error::from_raw_os_error(size.X.into());
            Err(Error::system("x", "y", &error))
        });
        let ask = |code: i16| {
            let result = resizer.request("x", size(code));
            wait_idle(&resizer);
            result.map_err(|error| error.os_error())
        };
        assert_eq!(ask(87), Ok(()));
        assert_eq!(ask(5), Err(Some(87)));
        // El que lo da no se hace, y solo lo da una vez.
        assert_eq!(ask(ERROR_NO_DATA as i16), Ok(()));
        assert_eq!(ask(ERROR_BROKEN_PIPE as i16), Ok(()));
        assert_eq!(ask(87), Ok(()));
    }

    /// Como en el par de verdad: parado escribiendo en una tubería llena que
    /// nadie lee.
    #[test]
    fn dejarlo_saca_al_que_esta_parado() {
        let (mut from, into) = io::pipe().unwrap();
        let (sender, applied) = channel();
        let resizer = Resizer::new(move |size| {
            sender.send(size.X).unwrap();
            (&into)
                .write_all(&[0; 1 << 20])
                .map_err(|error| Error::system("x", "y", &error))
        });
        resizer.request("x", size(1)).unwrap();
        assert_eq!(next(&applied), 1);
        resizer.request("x", size(2)).unwrap();
        let (done, stopped) = channel();
        let stopping = resizer.clone();
        thread::spawn(move || {
            stopping.stop();
            done.send(()).unwrap();
        });
        stopped.recv_timeout(SOON).unwrap();
        assert!(resizer.0.lock().worker.is_none());
        // El que faltaba no se hace.
        assert!(applied.try_recv().is_err());
        drop(resizer);
        let mut left = Vec::new();
        from.read_to_end(&mut left).unwrap();
        assert!(left.len() < 1 << 20);
        // Sin nada en marcha, vuelve en el momento.
        Resizer::new(|_| Ok(())).stop();
    }
}
