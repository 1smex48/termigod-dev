//! El escritor: una cola que vacía un hilo, para que escribir no pare a nadie.

use std::io::{self, Write};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;

use crate::{Error, Result};

/// Cuánto puede haber en la cola del escritor para que acepte algo más.
///
/// Solo se llega aquí si el programa pregunta sin parar y no lee lo que se le
/// contesta, o si se pega una y otra vez a uno parado: el límite evita que eso
/// se coma la memoria. Lo que se escribe de una vez entra entero, mida lo que
/// mida.
const QUEUE_LIMIT: usize = 16 * 1024 * 1024;

/// La entrada del programa, detrás de una cola que vacía un hilo.
///
/// Entregársela para a quien lo hace si el programa no la lee y, en Windows,
/// también si nadie lee su salida (nota 0003, «Datos nuevos, medidos durante la
/// verificación»). Con la cola se para solo ese hilo.
pub(crate) struct QueueWriter(Arc<Queue>);

#[derive(Default)]
struct Queue {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    pending: Vec<u8>,
    /// Se ha soltado el escritor: no va a llegar nada más.
    dropped: bool,
    /// El pseudoterminal ya no acepta nada: se cerró, o no queda nadie.
    failed: bool,
}

impl Queue {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lo siguiente que hay que escribir, o `None` si se acabó.
    fn next(&self) -> Option<Vec<u8>> {
        let mut state = self
            .changed
            .wait_while(self.lock(), |state| {
                state.pending.is_empty() && !state.dropped
            })
            .unwrap_or_else(PoisonError::into_inner);
        (!state.pending.is_empty()).then(|| std::mem::take(&mut state.pending))
    }
}

impl QueueWriter {
    /// Pone en marcha el hilo que escribe en `into`, y que lo suelta al acabar.
    /// Cuando se suelta el escritor y no queda nada por entregar, llama antes a
    /// `end`; si `into` ha fallado, no.
    pub(crate) fn start(
        mut into: impl Write + Send + 'static,
        end: impl FnOnce() + Send + 'static,
    ) -> Result<Self> {
        let queue = Arc::new(Queue::default());
        let writer = Self(Arc::clone(&queue));
        thread::Builder::new()
            .name("tg-pty-entrada".to_owned())
            .spawn(move || {
                while let Some(bytes) = queue.next() {
                    if into.write_all(&bytes).is_err() {
                        let mut state = queue.lock();
                        state.failed = true;
                        state.pending = Vec::new();
                        return;
                    }
                }
                end();
            })
            .map_err(|error| {
                Error::system("tomar el escritor", "no se pudo crear su hilo", &error)
            })?;
        Ok(writer)
    }
}

impl Write for QueueWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut state = self.0.lock();
        if state.failed {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "el pseudoterminal está cerrado",
            ));
        }
        if state.pending.len() >= QUEUE_LIMIT {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "el programa no lee su entrada y la cola está llena",
            ));
        }
        state.pending.extend_from_slice(bytes);
        drop(state);
        self.0.changed.notify_one();
        Ok(bytes.len())
    }

    /// No espera a que se vacíe la cola: pararía a quien lo llama.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for QueueWriter {
    fn drop(&mut self) {
        self.0.lock().dropped = true;
        self.0.changed.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
    use std::time::Duration;

    use super::*;

    /// Lo que pasa al otro lado de la cola.
    #[derive(Debug, PartialEq, Eq)]
    enum Event {
        Written(Vec<u8>),
        End,
    }

    /// Un sitio donde escribir que se para en cada escritura hasta que le den
    /// paso.
    struct Gate {
        pass: Receiver<io::Result<()>>,
        events: Sender<Event>,
    }

    impl Write for Gate {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            // Si el test ha acabado, da igual.
            self.pass.recv().unwrap_or(Ok(()))?;
            self.events.send(Event::Written(bytes.into())).unwrap();
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn gate() -> (QueueWriter, Sender<io::Result<()>>, Receiver<Event>) {
        let ((pass, passed), (events, received)) = (channel(), channel());
        let gate = Gate {
            pass: passed,
            events: events.clone(),
        };
        let end = move || events.send(Event::End).unwrap();
        (QueueWriter::start(gate, end).unwrap(), pass, received)
    }

    const SOON: Duration = Duration::from_secs(30);

    #[test]
    fn escribir_no_espera_y_soltar_entrega_lo_que_queda_antes_de_acabar() {
        let (mut writer, pass, events) = gate();
        for index in 0..100u8 {
            writer.write_all(&[index]).unwrap();
        }
        writer.flush().unwrap();
        drop(writer);
        assert!(events.try_recv().is_err());
        // De sobra: la cola junta lo que se acumula, y el hilo puede acabar antes
        // de que se le den todos.
        for _ in 0..100 {
            let _ = pass.send(Ok(()));
        }
        let mut all = Vec::new();
        while let Event::Written(bytes) = events.recv_timeout(SOON).unwrap() {
            all.extend(bytes);
        }
        assert!(all.into_iter().eq(0..100));
        // Y después suelta el sitio donde escribía: en Windows, eso es el fin de
        // la entrada.
        let end = events.recv_timeout(SOON).unwrap_err();
        assert_eq!(end, RecvTimeoutError::Disconnected);
    }

    #[test]
    fn la_cola_tiene_un_limite_y_lo_que_no_cabe_no_entra_a_medias() {
        let (mut writer, pass, events) = gate();
        // El hilo se queda parado con el primer byte, y la cola, vacía.
        writer.write_all(b"a").unwrap();
        while !writer.0.lock().pending.is_empty() {
            thread::yield_now();
        }
        // De una vez entra entero aunque pase del límite.
        let big = vec![b'b'; QUEUE_LIMIT + 1];
        assert_eq!(writer.write(&big).unwrap(), big.len());
        let error = writer.write(b"c").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        // Cuando se vacía, vuelve a aceptar.
        (0..3).for_each(|_| pass.send(Ok(())).unwrap());
        let next = || events.recv_timeout(SOON).unwrap();
        assert_eq!(next(), Event::Written(b"a".into()));
        assert!(next() == Event::Written(big));
        writer.write_all(b"d").unwrap();
        assert_eq!(next(), Event::Written(b"d".into()));
    }

    #[test]
    fn si_no_queda_nadie_la_siguiente_escritura_lo_dice_y_no_hay_aviso() {
        let (mut writer, pass, events) = gate();
        writer.write_all(b"a").unwrap();
        pass.send(Err(io::Error::other("ya no hay nadie"))).unwrap();
        while !writer.0.lock().failed {
            thread::yield_now();
        }
        let error = writer.write(b"b").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
        drop(writer);
        let end = events.recv_timeout(SOON).unwrap_err();
        assert_eq!(end, RecvTimeoutError::Disconnected);
    }
}
