//! El buzón de cada suscriptor: donde el núcleo deja los eventos y de donde los
//! recoge la interfaz, cada uno en su hilo y sin esperar al otro.

use std::collections::VecDeque;
use std::future::poll_fn;
use std::mem;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};

use tg_types::TerminalId;
use tokio::sync::oneshot;

use crate::{Error, Event, Request};

/// Cuántos eventos se guardan como mucho para quien no los lee, sin contar los
/// que dicen cómo está algo, que son uno por terminal, los ajustes y las sesiones.
const MAX_REPLIES: usize = 256;

#[derive(Default)]
struct Mailbox(Mutex<State>);

#[derive(Default)]
struct State {
    queue: VecDeque<Entry>,
    /// Cuántos se han tirado y todavía no se ha dicho.
    lost: u64,
    /// A quién hay que despertar cuando llegue algo.
    waker: Option<Waker>,
    /// El último evento ya está en la cola.
    stopped: bool,
    /// Nadie va a leer más.
    abandoned: bool,
}

struct Entry {
    event: Event,
    /// Se suelta cuando alguien se lleva el evento: es el freno de los
    /// fotogramas. Si el evento se quita porque no sirve, lleva un aviso.
    taken: Option<oneshot::Sender<()>>,
}

impl Entry {
    /// Si es de los que se pueden tirar.
    fn is_reply(&self) -> bool {
        self.taken.is_none() && !self.is_whole() && !matches!(self.event, Event::Stopped)
    }

    /// Si dice cómo está algo entero: con uno nuevo, el de antes no sirve de nada.
    fn is_whole(&self) -> bool {
        matches!(self.event, Event::Settings(_) | Event::Sessions(_))
    }

    /// Si cuenta cómo está ese terminal.
    fn is_state_of(&self, id: TerminalId) -> bool {
        match self.event {
            Event::Opened { terminal, .. } | Event::Updated { terminal, .. } => terminal == id,
            _ => false,
        }
    }
}

impl Mailbox {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn push(&self, entry: Entry) {
        let mut state = self.lock();
        if state.abandoned {
            return;
        }
        state.put(entry);
        let waker = state.waker.take();
        // Se despierta ya sin el cerrojo, que es lo primero que va a pedir.
        drop(state);
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

impl State {
    fn put(&mut self, entry: Entry) {
        let is_same =
            |old: &&mut Entry| mem::discriminant(&old.event) == mem::discriminant(&entry.event);
        if entry.is_whole()
            && let Some(unread) = self.queue.iter_mut().find(is_same)
        {
            // En su sitio, y no al final: los ajustes son lo primero que se lee, y las
            // sesiones van delante de lo que depende de ellas.
            *unread = entry;
            return;
        }
        if entry.is_reply()
            && self.queue.iter().filter(|old| old.is_reply()).count() == MAX_REPLIES
            && let Some(oldest) = self.queue.iter().position(Entry::is_reply)
        {
            self.queue.remove(oldest);
            self.lost += 1;
        }
        self.stopped = matches!(entry.event, Event::Stopped);
        self.queue.push_back(entry);
    }

    fn pop(&mut self) -> Option<Event> {
        // Los que se tiran son las respuestas más antiguas: se dice justo delante
        // de las que quedan.
        if self.lost > 0 && self.queue.front().is_none_or(Entry::is_reply) {
            return Some(Event::Lost(mem::take(&mut self.lost)));
        }
        self.queue.pop_front().map(|entry| entry.event)
    }
}

/// Los eventos del núcleo, para quien se ha suscrito. Lo da
/// [`CoreHandle::subscribe`](crate::CoreHandle::subscribe). Soltarlo es dejar de
/// mirar.
///
/// Leer no bloquea nunca. [`next`](Self::next) es un futuro de la biblioteca
/// estándar, que se espera con el ejecutor que tenga la interfaz; no necesita el
/// de tokio.
///
/// **Los terminales hacen fotogramas al ritmo al que se leen**
/// ([`Event::Updated`]), así que quien pinta espera a que haya algo, se lleva de
/// una vez todo lo que haya y no vuelve a leer hasta el fotograma siguiente. Con
/// GPUI, en el hilo de la interfaz:
///
/// ```text
/// cx.spawn(async move |view, cx| {
///     while let Some(first) = events.next().await {
///         let rest = std::iter::from_fn(|| events.try_next()).take(MAX_PER_FRAME);
///         let all: Vec<_> = std::iter::once(first).chain(rest).collect();
///         view.update(cx, |view, cx| view.apply(all, cx))?;
///         cx.background_executor().timer(FRAME).await;
///     }
/// })
/// ```
///
/// - Leerlos según llegan quita el freno: con un programa que escribe sin parar se
///   hacen miles de fotogramas por segundo que nadie ve.
/// - Llevarse uno por fotograma, y no todos, reparte los fotogramas entre los
///   terminales: con cuatro, cada uno va a la cuarta parte.
/// - El tope es por si llegan tan deprisa como se aplican: sin él, esa vuelta no
///   acabaría.
///
/// Un bucle que no sepa de futuros se entera con un
/// [`Wake`](std::task::Wake) propio: se le da a `next` y avisa cuando hay algo.
pub struct Events(Arc<Mailbox>);

impl Events {
    /// Lo siguiente que haya, o `None` si ahora no hay nada.
    pub fn try_next(&mut self) -> Option<Event> {
        self.0.lock().pop()
    }

    /// Espera a que haya algo, y lo da. `None` después de [`Event::Stopped`].
    ///
    /// Se puede dejar de esperar sin perder nada.
    pub async fn next(&mut self) -> Option<Event> {
        poll_fn(|context| self.poll(context)).await
    }

    fn poll(&mut self, context: &mut Context<'_>) -> Poll<Option<Event>> {
        // Mirar si hay algo y dejar dicho a quién despertar van bajo el mismo
        // cerrojo: lo que llegue entre lo uno y lo otro no puede perderse.
        let mut state = self.0.lock();
        match state.pop() {
            Some(event) => Poll::Ready(Some(event)),
            None if state.stopped => Poll::Ready(None),
            None => {
                state.waker = Some(context.waker().clone());
                Poll::Pending
            }
        }
    }
}

impl Drop for Events {
    fn drop(&mut self) {
        let mut state = self.0.lock();
        state.abandoned = true;
        let unread = (mem::take(&mut state.queue), state.waker.take());
        drop(state);
        drop(unread);
    }
}

/// El lado del núcleo de un buzón. Al soltar el último, por lo que sea, deja el
/// último evento: quien espera no se queda esperando.
pub(crate) struct Sink(Arc<Mailbox>);

pub(crate) fn mailbox() -> (Sink, Events) {
    let mailbox = Arc::new(Mailbox::default());
    (Sink(Arc::clone(&mailbox)), Events(mailbox))
}

impl Sink {
    pub(crate) fn send(&self, event: Event) {
        self.0.push(Entry { event, taken: None });
    }

    /// Deja un evento que cuenta cómo está un terminal. Lo que devuelve acaba
    /// cuando alguien se lo lleva o cuando ya no lo va a leer nadie, y con un valor si se
    /// ha quitado con [`withdraw`](Self::withdraw). No hay que dejar otro del mismo
    /// terminal antes.
    pub(crate) fn send_state(&self, event: Event) -> oneshot::Receiver<()> {
        let (taken, wait) = oneshot::channel();
        self.0.push(Entry {
            event,
            taken: Some(taken),
        });
        wait
    }

    /// Quita lo que haya sin leer de un terminal, que ha dejado de enseñarse.
    pub(crate) fn forget(&self, terminal: TerminalId) {
        let mut state = self.0.lock();
        state.queue.retain(|entry| !entry.is_state_of(terminal));
    }

    /// Quita la pantalla de un terminal que ya está cerrado, si no se ha leído, y le dice a
    /// quien la dejó que no siga: sin ella, lo que cuente después no es de nadie. Quien sí la
    /// ha leído sigue hasta ver cómo acaba.
    pub(crate) fn withdraw(&self, id: TerminalId) {
        let is_its =
            |entry: &Entry| matches!(entry.event, Event::Opened { terminal, .. } if terminal == id);
        let mut state = self.0.lock();
        let at = state.queue.iter().position(is_its);
        if let Some(taken) = at.and_then(|at| state.queue.remove(at)?.taken) {
            let _ = taken.send(());
        }
    }

    /// Si ya no lo lee nadie.
    pub(crate) fn is_abandoned(&self) -> bool {
        self.0.lock().abandoned
    }
}

impl Drop for Sink {
    fn drop(&mut self) {
        self.send(Event::Stopped);
    }
}

/// Unos cuantos que miran lo mismo: el núcleo, o un terminal.
#[derive(Default)]
pub(crate) struct Subscribers(Mutex<Vec<Arc<Sink>>>);

impl Subscribers {
    fn lock(&self) -> MutexGuard<'_, Vec<Arc<Sink>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn add(&self, sink: Arc<Sink>) {
        let mut all = self.lock();
        all.retain(|sink| !sink.is_abandoned());
        all.push(sink);
    }

    /// Los que siguen mirando.
    pub(crate) fn list(&self) -> Vec<Arc<Sink>> {
        let mut all = self.lock();
        all.retain(|sink| !sink.is_abandoned());
        all.clone()
    }

    pub(crate) fn send(&self, event: Event) {
        for sink in self.list() {
            sink.send(event.clone());
        }
    }

    pub(crate) fn error(&self, request: Request, detail: impl Into<String>, gone: bool) {
        self.send(Event::Error(Error {
            request,
            detail: detail.into(),
            gone,
        }));
    }
}

#[cfg(test)]
mod tests {
    use std::pin::pin;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::Wake;
    use std::thread;
    use std::time::Duration;

    use tg_sessions::Sessions;
    use tg_settings::{LoadedSettings, Settings};
    use tg_term::TermUpdate;
    use tg_types::{GridSize, Surface};
    use tg_vt::Frame;

    use super::*;

    fn saved(number: usize) -> Event {
        Event::LayoutSaved {
            surface: Surface::ALL[number % 3],
        }
    }

    fn opened(number: u64) -> Event {
        Event::Opened {
            terminal: TerminalId::new(number),
            screen: Frame::blank(GridSize::new(2, 1).unwrap()),
        }
    }

    /// Una foto en la que no pasa nada más que eso.
    fn sessions(restore_skipped: bool) -> Event {
        Event::Sessions(Arc::new(Sessions {
            restore_skipped,
            ..Sessions::default()
        }))
    }

    fn settings(blink: bool) -> Event {
        let mut settings = Settings::default();
        settings.appearance.cursor_blink = blink;
        Event::Settings(Arc::new(LoadedSettings {
            settings,
            problems: Vec::new(),
        }))
    }

    /// Cuenta cuántas veces lo despiertan.
    #[derive(Default)]
    struct Count(AtomicUsize);

    impl Wake for Count {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn all(events: &mut Events) -> Vec<Event> {
        std::iter::from_fn(|| events.try_next()).collect()
    }

    #[test]
    fn salen_en_orden_y_el_ultimo_es_que_se_ha_parado() {
        let (sink, mut events) = mailbox();
        sink.send(saved(0));
        let mut taken = sink.send_state(opened(1));
        sink.send(saved(1));
        assert_eq!(events.try_next(), Some(saved(0)));
        assert!(taken.try_recv() == Err(oneshot::error::TryRecvError::Empty));
        assert_eq!(events.try_next(), Some(opened(1)));
        assert!(taken.try_recv() == Err(oneshot::error::TryRecvError::Closed));
        drop(sink);
        assert_eq!(all(&mut events), [saved(1), Event::Stopped]);
        let mut context = Context::from_waker(Waker::noop());
        assert_eq!(events.poll(&mut context), Poll::Ready(None));
    }

    #[test]
    fn lo_que_no_se_lee_tiene_un_tope_y_lo_que_cuenta_como_esta_algo_no_se_tira() {
        let (sink, mut events) = mailbox();
        sink.send(settings(true));
        let _first = sink.send_state(opened(1));
        for number in 0..MAX_REPLIES + 7 {
            sink.send(saved(number));
        }
        sink.send(settings(false));
        let _second = sink.send_state(opened(2));
        drop(sink);
        // Los ajustes, en su sitio aunque cambien; y que se ha tirado algo, donde
        // estaba lo que se ha tirado.
        let mut expected = vec![settings(false), opened(1), Event::Lost(7)];
        expected.extend((7..MAX_REPLIES + 7).map(saved));
        expected.extend([opened(2), Event::Stopped]);
        assert_eq!(all(&mut events), expected);
    }

    /// Lo primero son los ajustes, y son los de ahora: con ellos se pinta lo demás.
    #[test]
    fn unos_ajustes_nuevos_ocupan_el_sitio_de_los_que_no_se_han_leido() {
        let (sink, mut events) = mailbox();
        sink.send(settings(true));
        let _taken = sink.send_state(opened(1));
        sink.send(settings(false));
        assert_eq!(all(&mut events), [settings(false), opened(1)]);
        // Leídos los otros, van en su orden, como los demás.
        sink.send(saved(0));
        sink.send(settings(true));
        assert_eq!(all(&mut events), [saved(0), settings(true)]);
    }

    /// Lo mismo con las sesiones: por muchas que sean y mucho que cambien, hay una foto por
    /// leer, y va delante del terminal que se abrió después de la primera.
    #[test]
    fn de_las_sesiones_queda_la_ultima_foto_y_no_se_tira() {
        let (sink, mut events) = mailbox();
        sink.send(settings(true));
        sink.send(sessions(false));
        let _taken = sink.send_state(opened(1));
        for number in 0..MAX_REPLIES + 1 {
            sink.send(saved(number));
        }
        for number in 0..1000 {
            sink.send(sessions(number % 2 == 1));
        }
        let first: Vec<_> = std::iter::from_fn(|| events.try_next()).take(4).collect();
        let expected = [settings(true), sessions(true), opened(1), Event::Lost(1)];
        assert_eq!(first, expected);
    }

    /// Lo que quedaba de uno que ya no se enseña no se lee, y lo demás sí.
    #[test]
    fn de_un_terminal_que_ya_no_se_ensena_no_queda_nada() {
        let gone = TerminalId::new(1);
        let updated = Event::Updated {
            terminal: gone,
            update: TermUpdate::default(),
        };
        for state in [opened(1), updated] {
            let (sink, mut events) = mailbox();
            let mut unread = sink.send_state(state);
            let _other = sink.send_state(opened(2));
            sink.send(saved(0));
            sink.forget(gone);
            assert!(unread.try_recv() == Err(oneshot::error::TryRecvError::Closed));
            assert_eq!(all(&mut events), [opened(2), saved(0)]);
        }
    }

    /// La de uno que se cerró sin que nadie la viera no se lee, y no sigue nada detrás. A quien
    /// ya la tiene le falta ver cómo acaba.
    #[test]
    fn la_pantalla_de_un_cerrado_se_quita_solo_si_no_se_ha_leido() {
        let closed = TerminalId::new(1);
        let (sink, mut events) = mailbox();
        let mut unread = sink.send_state(opened(1));
        let mut other = sink.send_state(opened(2));
        sink.withdraw(closed);
        assert_eq!(unread.try_recv(), Ok(()));
        assert_eq!(other.try_recv(), Err(oneshot::error::TryRecvError::Empty));
        assert_eq!(all(&mut events), [opened(2)]);

        let mut read = sink.send_state(opened(1));
        assert_eq!(events.try_next(), Some(opened(1)));
        assert_eq!(read.try_recv(), Err(oneshot::error::TryRecvError::Closed));
        let ending = Event::Updated {
            terminal: closed,
            update: TermUpdate::default(),
        };
        let mut unread = sink.send_state(ending.clone());
        sink.withdraw(closed);
        assert_eq!(unread.try_recv(), Err(oneshot::error::TryRecvError::Empty));
        assert_eq!(all(&mut events), [ending]);
    }

    #[test]
    fn se_despierta_a_quien_espera_y_solo_a_el() {
        let (sink, mut events) = mailbox();
        let count = Arc::new(Count::default());
        let waker = Waker::from(Arc::clone(&count));
        let mut context = Context::from_waker(&waker);
        sink.send(saved(0));
        assert_eq!(events.poll(&mut context), Poll::Ready(Some(saved(0))));
        sink.send(saved(1));
        assert_eq!(count.0.load(Ordering::Relaxed), 0);
        assert_eq!(events.poll(&mut context), Poll::Ready(Some(saved(1))));
        assert_eq!(events.poll(&mut context), Poll::Pending);
        // Mirar sin esperar no quita el aviso.
        assert_eq!(events.try_next(), None);
        sink.send(saved(2));
        sink.send(saved(3));
        assert_eq!(count.0.load(Ordering::Relaxed), 1);
    }

    /// Compite entre «no hay nada» y «acaba de llegar algo». Si se perdiera un
    /// aviso, el que espera no despertaría y saltaría el plazo.
    #[test]
    fn ningun_aviso_se_pierde() {
        struct Unpark(thread::Thread);
        impl Wake for Unpark {
            fn wake(self: Arc<Self>) {
                self.0.unpark();
            }
        }
        const ROUNDS: usize = 20_000;
        let (sink, mut events) = mailbox();
        let sender = thread::spawn(move || {
            for number in 0..ROUNDS {
                // Deja uno y espera a que se lo lleven: el que lee va siempre a
                // mirar un buzón vacío justo cuando llega el siguiente.
                let mut taken = sink.send_state(saved(number));
                while taken.try_recv() == Err(oneshot::error::TryRecvError::Empty) {
                    thread::yield_now();
                }
            }
        });
        let waker = Waker::from(Arc::new(Unpark(thread::current())));
        let mut context = Context::from_waker(&waker);
        for number in 0..ROUNDS {
            let mut next = pin!(events.next());
            loop {
                if let Poll::Ready(event) = next.as_mut().poll(&mut context) {
                    assert_eq!(event, Some(saved(number)));
                    break;
                }
                let start = std::time::Instant::now();
                thread::park_timeout(Duration::from_secs(20));
                assert!(start.elapsed() < Duration::from_secs(20), "aviso perdido");
            }
        }
        sender.join().unwrap();
        assert_eq!(all(&mut events), [Event::Stopped]);
    }

    #[test]
    fn si_nadie_va_a_leer_no_se_guarda_nada() {
        let (sink, events) = mailbox();
        let sink = Arc::new(sink);
        let subscribers = Subscribers::default();
        subscribers.add(Arc::clone(&sink));
        let mut unread = sink.send_state(opened(1));
        drop(events);
        assert!(unread.try_recv() == Err(oneshot::error::TryRecvError::Closed));
        let mut late = sink.send_state(opened(1));
        assert!(late.try_recv() == Err(oneshot::error::TryRecvError::Closed));
        assert!(sink.is_abandoned());
        subscribers.send(saved(0));
        assert!(subscribers.lock().is_empty());
        assert!(sink.0.lock().queue.is_empty());
    }
}
