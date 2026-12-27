//! El hilo que vigila el archivo de configuración.

use std::convert::Infallible;
use std::io;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use crate::{LoadedSettings, SettingsFile, WatchIntervals};

#[cfg(test)]
mod tests;

impl SettingsFile {
    /// Vigila el archivo en un hilo propio y llama a `on_change` con cada
    /// cambio, hasta que se suelte el [`SettingsWatcher`].
    ///
    /// Qué garantiza:
    ///
    /// - **Un aviso es un estado entero**, los ajustes y los problemas en
    ///   vigor, no la diferencia con el anterior.
    /// - **En orden y de uno en uno**: `on_change` se llama siempre desde ese
    ///   hilo, y nunca con un estado más viejo que el del aviso anterior.
    /// - **El último estado llega siempre.** Varios cambios seguidos pueden dar
    ///   un solo aviso, pero en cuanto el archivo se queda quieto se avisa de
    ///   cómo quedó. Lo normal es que tarde como mucho
    ///   [`poll`](WatchIntervals::poll) más [`settle`](WatchIntervals::settle),
    ///   o [`settle_cut`](WatchIntervals::settle_cut) si lo nuevo quita algo o
    ///   es un error; hasta [`reread`](WatchIntervals::reread) más si ni el
    ///   tamaño ni la fecha dicen que cambió.
    /// - **Un cambio que deja todo igual no avisa**: un comentario, o escribir
    ///   el valor que ya había. Cambiar solo los problemas sí avisa, también
    ///   cuando dejan de estar.
    /// - **Solo avisa de cambios** respecto a [`loaded`](Self::loaded): el
    ///   estado inicial lo lee de ahí quien llama, antes.
    ///
    /// Mientras `on_change` trabaja no se sondea. Si entra en pánico, el hilo
    /// acaba y no hay más avisos.
    ///
    /// Falla si el sistema no deja crear el hilo.
    pub fn watch(
        self,
        intervals: WatchIntervals,
        on_change: impl FnMut(LoadedSettings) + Send + 'static,
    ) -> io::Result<SettingsWatcher> {
        let (stop, stopped) = mpsc::channel::<Infallible>();
        thread::Builder::new()
            .name("tg-settings".to_owned())
            .spawn(move || {
                // Nadie manda nada por el canal: la espera acaba al cumplirse
                // el plazo o, en el acto, al soltar el otro extremo.
                let sleep = |wait| match stopped.recv_timeout(wait) {
                    Err(RecvTimeoutError::Timeout) => Some(Instant::now()),
                    Err(RecvTimeoutError::Disconnected) => None,
                };
                self.run(&intervals, sleep, on_change);
            })?;
        Ok(SettingsWatcher { _stop: stop })
    }

    /// Sondea y avisa hasta que `sleep` devuelve `None`, que es que se soltó el
    /// vigilante. `sleep` espera lo que se le pide y dice qué hora es.
    fn run(
        mut self,
        intervals: &WatchIntervals,
        mut sleep: impl FnMut(Duration) -> Option<Instant>,
        mut on_change: impl FnMut(LoadedSettings),
    ) {
        let mut wait = intervals.poll;
        while let Some(now) = sleep(wait) {
            let look = self.look(now, intervals);
            wait = look.next;
            // Leer puede tardar, en una carpeta de red: si mientras tanto se
            // soltó el vigilante, ya no se avisa.
            if look.changed && sleep(Duration::ZERO).is_some() {
                on_change(self.loaded().clone());
            }
        }
    }
}

/// La vigilancia en marcha de un archivo de configuración. Soltarla la para.
///
/// Soltarla despierta al hilo, que acaba enseguida aunque falte para el sondeo
/// siguiente, y **no espera a que acabe**: si el hilo está leyendo de una
/// carpeta de red que no contesta, o dentro de `on_change`, quien la suelta no
/// se queda colgado. A cambio, un aviso que ya estuviera en marcha puede
/// terminar un poco después. También se puede soltar desde dentro de
/// `on_change`.
#[derive(Debug)]
#[must_use = "al soltarlo se deja de vigilar el archivo"]
pub struct SettingsWatcher {
    _stop: Sender<Infallible>,
}
