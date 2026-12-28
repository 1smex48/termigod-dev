//! Lo que le llega a un terminal desde los demás hilos.
//!
//! Hay dos colas: la de las órdenes y la de los bytes del programa. El actor
//! recoge siempre todas las órdenes y, como mucho, un trozo de bytes, así que
//! una orden no espera a que se procese lo que el programa ha escrito antes, salvo
//! las que tienen que contar con ello y lo recogen todo ([`Inbox::take_output`]). La
//! de los bytes tiene un límite: cuando se llena se para el lector, y con él, el
//! programa.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use tg_types::GridSize;
use tg_vt::{CellPixels, Frame, InputEvent, LineRange, Scroll, TextSpan};
use tokio::sync::oneshot;

use crate::error::Failed;
use crate::{PasteId, Pasted, ProgramExit, Since, Submitted, TermUpdate, Theme};

/// Lo que el actor procesa de una vez, como mucho: entre un trozo y el siguiente
/// atiende las órdenes y a quien espera un fotograma. Es también lo que se lee
/// de una vez.
pub(crate) const CHUNK: usize = 64 * 1024;

/// Cuántos bytes puede haber leídos y sin procesar.
///
/// Es también lo que se sigue viendo pasar después de un Ctrl+C, además de lo
/// que tuviera guardado el sistema: más grande no va más rápido.
pub(crate) const OUTPUT_LIMIT: usize = 16 * CHUNK;

/// Quién pide las actualizaciones: un número por cada enganche.
pub(crate) type ConsumerKey = u64;

/// Por dónde se contesta a una orden. Si se suelta sin contestar, es que el
/// terminal se acabó antes.
pub(crate) type Reply<T> = oneshot::Sender<Result<T, Failed>>;

pub(crate) enum Command {
    Attach(ConsumerKey, Reply<Frame>),
    /// Quiere enterarse de lo que pase, sin la pantalla.
    Listen(ConsumerKey, Reply<()>),
    /// Quiere la siguiente actualización, en cuanto haya algo que contar.
    Next(ConsumerKey, oneshot::Sender<TermUpdate>),
    Detach(ConsumerKey),
    Input(InputEvent, Reply<()>),
    /// Los trozos, y lo que enseña el programa cuando los ha recibido.
    Paste(PasteId, Vec<String>, String, Reply<Pasted>),
    Since(PasteId, Reply<Since>),
    Submit(PasteId, Reply<Submitted>),
    MarkTyped(Reply<()>),
    Scroll(Scroll, Reply<()>),
    Resize(GridSize, CellPixels, Reply<()>),
    SetTheme(Arc<Theme>, Reply<()>),
    Lines(LineRange, Reply<String>),
    Text(TextSpan, Reply<String>),
    Close(Reply<()>),
}

/// Lo que hay que hacer en una vuelta del actor.
#[derive(Default)]
pub(crate) struct Work {
    pub commands: VecDeque<Command>,
    /// Un trozo de [`CHUNK`] como mucho.
    pub output: Option<Vec<u8>>,
    /// Ya no hay más bytes. Es un error si no se pudieron leer.
    pub output_ended: Option<Result<(), String>>,
    pub exit: Option<ProgramExit>,
    /// La grabación se ha acabado de escribir, o ha fallado.
    pub recording_ended: Option<Result<(), String>>,
}

impl Work {
    fn is_empty(&self) -> bool {
        self.commands.is_empty()
            && self.output.is_none()
            && self.output_ended.is_none()
            && self.exit.is_none()
            && self.recording_ended.is_none()
    }
}

/// El terminal se acabó, y no atiende a nadie.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Gone;

#[derive(Default)]
pub(crate) struct Inbox {
    state: Mutex<State>,
    /// Hay algo para el actor.
    work: Condvar,
    /// Hay sitio para el lector.
    room: Condvar,
}

#[derive(Default)]
struct State {
    commands: VecDeque<Command>,
    output: VecDeque<Vec<u8>>,
    /// Cuántos bytes hay en `output`.
    queued: usize,
    output_ended: Option<Result<(), String>>,
    exit: Option<ProgramExit>,
    recording_ended: Option<Result<(), String>>,
    /// Desde que el actor acaba: lo último para cada uno de los que no estaban
    /// esperándolo.
    last: Option<HashMap<ConsumerKey, TermUpdate>>,
}

impl State {
    fn take_work(&mut self) -> Work {
        let output = self.output.pop_front();
        self.queued -= output.as_ref().map_or(0, Vec::len);
        Work {
            commands: std::mem::take(&mut self.commands),
            // El fin de los bytes, cuando ya no queda ninguno.
            output_ended: if self.output.is_empty() {
                self.output_ended.take()
            } else {
                None
            },
            output,
            exit: self.exit.take(),
            recording_ended: self.recording_ended.take(),
        }
    }
}

impl Inbox {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lo siguiente que hay que hacer. Espera a que haya algo, pero no más allá
    /// de `deadline`: entonces no trae nada.
    pub(crate) fn next(&self, deadline: Option<Instant>) -> Work {
        let mut state = self.lock();
        loop {
            let work = state.take_work();
            if !work.is_empty() {
                self.room.notify_one();
                return work;
            }
            state = match deadline {
                None => self
                    .work
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner),
                Some(deadline) => {
                    let left = deadline.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return work;
                    }
                    self.work
                        .wait_timeout(state, left)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                }
            };
        }
    }

    /// Todo lo que ha escrito el programa y no se ha procesado: como mucho,
    /// [`OUTPUT_LIMIT`] y un trozo.
    pub(crate) fn take_output(&self) -> VecDeque<Vec<u8>> {
        let mut state = self.lock();
        state.queued = 0;
        self.room.notify_one();
        std::mem::take(&mut state.output)
    }

    pub(crate) fn send(&self, command: Command) -> Result<(), Gone> {
        let mut state = self.lock();
        if state.last.is_some() {
            return Err(Gone);
        }
        state.commands.push_back(command);
        self.work.notify_one();
        Ok(())
    }

    /// Añade lo que ha leído el lector. Espera a que haya sitio. Es un error si
    /// ya no lo va a procesar nadie.
    pub(crate) fn push_output(&self, bytes: &[u8]) -> Result<(), Gone> {
        let mut state = self
            .room
            .wait_while(self.lock(), |state| {
                state.queued >= OUTPUT_LIMIT && state.last.is_none()
            })
            .unwrap_or_else(PoisonError::into_inner);
        if state.last.is_some() {
            return Err(Gone);
        }
        state.queued += bytes.len();
        // Las lecturas pequeñas se juntan: así se procesan de una vez.
        match state.output.back_mut() {
            Some(last) if last.len() + bytes.len() <= CHUNK => last.extend_from_slice(bytes),
            _ => state.output.push_back(bytes.to_vec()),
        }
        self.work.notify_one();
        Ok(())
    }

    pub(crate) fn end_output(&self, result: Result<(), String>) {
        self.lock().output_ended = Some(result);
        self.work.notify_one();
    }

    pub(crate) fn program_exited(&self, exit: ProgramExit) {
        self.lock().exit = Some(exit);
        self.work.notify_one();
    }

    pub(crate) fn recording_ended(&self, result: Result<(), String>) {
        self.lock().recording_ended = Some(result);
        self.work.notify_one();
    }

    /// El actor se acaba. `last` es lo que no se ha podido entregar todavía. Las
    /// órdenes que quedaran se sueltan sin contestar.
    ///
    /// Solo cuenta la primera vez.
    pub(crate) fn finish(&self, last: HashMap<ConsumerKey, TermUpdate>) {
        let mut state = self.lock();
        if state.last.is_none() {
            state.last = Some(last);
        }
        state.commands.clear();
        state.output.clear();
        state.queued = 0;
        drop(state);
        self.room.notify_all();
    }

    /// Lo último que hay para ese consumidor, si el terminal se ha acabado.
    pub(crate) fn take_last(&self, consumer: ConsumerKey) -> Option<TermUpdate> {
        self.lock().last.as_mut()?.remove(&consumer)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use super::*;

    /// Un número de consumidor que no se usa.
    const NOBODY: ConsumerKey = 0;

    #[test]
    fn las_ordenes_van_juntas_y_por_delante_y_los_bytes_de_uno_en_uno() {
        let inbox = Inbox::default();
        inbox.push_output(&[b'a'; CHUNK]).unwrap();
        inbox.push_output(b"bb").unwrap();
        inbox.push_output(b"cc").unwrap();
        inbox.end_output(Ok(()));
        inbox.program_exited(ProgramExit::Code(3));
        for _ in 0..3 {
            inbox.send(Command::Detach(NOBODY)).unwrap();
        }
        let first = inbox.next(None);
        assert_eq!(first.commands.len(), 3);
        assert_eq!(first.output.unwrap().len(), CHUNK);
        // La salida del programa no espera a los bytes; el fin de ellos, sí.
        assert_eq!(first.exit, Some(ProgramExit::Code(3)));
        assert_eq!(first.output_ended, None);
        // Lo que se leyó a trozos pequeños va junto.
        let second = inbox.next(None);
        assert_eq!(second.output.unwrap(), b"bbcc");
        assert_eq!(second.output_ended, Some(Ok(())));
        // Y ya no hay nada: vuelve cuando llega la hora.
        assert!(inbox.next(Some(Instant::now())).is_empty());
    }

    #[test]
    fn el_lector_se_para_cuando_no_cabe_mas_y_sigue_cuando_cabe() {
        let inbox = Arc::new(Inbox::default());
        let (sender, receiver) = mpsc::channel();
        let reader = {
            let inbox = Arc::clone(&inbox);
            thread::spawn(move || {
                for turn in 0.. {
                    if inbox.push_output(&[0; CHUNK]).is_err() {
                        return turn;
                    }
                    sender.send(turn).unwrap();
                }
                unreachable!()
            })
        };
        let fits = OUTPUT_LIMIT / CHUNK;
        for turn in 0..fits {
            assert_eq!(receiver.recv_timeout(Duration::from_secs(20)), Ok(turn));
        }
        // Uno más no entra hasta que se saca otro.
        assert!(receiver.recv_timeout(Duration::from_millis(50)).is_err());
        assert_eq!(inbox.lock().queued, OUTPUT_LIMIT);
        inbox.next(None);
        assert_eq!(receiver.recv_timeout(Duration::from_secs(20)), Ok(fits));
        // Si se saca todo, cabe otro tanto. También con el lector ya parado.
        assert!(receiver.recv_timeout(Duration::from_millis(50)).is_err());
        assert_eq!(inbox.take_output().len(), fits);
        let last = 2 * fits;
        for turn in fits + 1..=last {
            assert_eq!(receiver.recv_timeout(Duration::from_secs(20)), Ok(turn));
        }
        assert_eq!(inbox.lock().queued, OUTPUT_LIMIT);
        // Y si el actor se acaba, no se queda esperando.
        inbox.finish(HashMap::new());
        assert_eq!(reader.join().unwrap(), last + 1);
    }

    #[test]
    fn cuando_se_acaba_no_admite_nada_y_guarda_lo_ultimo_de_cada_uno() {
        let inbox = Inbox::default();
        let (reply, answer) = oneshot::channel();
        inbox.send(Command::Close(reply)).unwrap();
        let ended = TermUpdate {
            ended: true,
            ..TermUpdate::default()
        };
        inbox.finish(HashMap::from([(7, ended.clone())]));
        // Lo que quedaba por atender se entera.
        assert!(answer.blocking_recv().is_err());
        assert_eq!(inbox.send(Command::Detach(7)), Err(Gone));
        assert_eq!(inbox.push_output(b"a"), Err(Gone));
        // La segunda vez no borra lo que había.
        inbox.finish(HashMap::new());
        assert_eq!(inbox.take_last(NOBODY), None);
        assert_eq!(inbox.take_last(7), Some(ended));
        assert_eq!(inbox.take_last(7), None);
    }
}
