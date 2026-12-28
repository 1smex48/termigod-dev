//! El actor: el hilo que es dueño de un terminal.
//!
//! Tiene el núcleo, que no se puede mover de hilo, y el pseudoterminal. Otros
//! dos hilos le avisan: uno lee lo que escribe el programa y otro espera a que
//! acabe. Todo le llega por su [`Inbox`], y en cada vuelta hace esto:
//!
//! 1. Atiende **todas** las órdenes. Las que deciden por lo que se ve, y un Intro del
//!    usuario, procesan antes lo que haya llegado ([`Actor::catch_up`]).
//! 2. Procesa **un trozo** de lo que ha escrito el programa, y contesta en el
//!    acto a lo que haya preguntado.
//! 3. Le da a quien esté esperando lo que haya cambiado.
//!
//! Lo que se le da al núcleo pasa antes por el filtro de consultas, y después se
//! graba, si se ha pedido. Se graba **antes** de dárselo: si falla con eso, está en
//! la grabación.

use std::any::Any;
use std::collections::HashMap;
use std::env;
use std::io::{self, ErrorKind, Read, Write};
use std::mem;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use tg_pty::{ExitWaiter, Pty, PtySystem};
use tg_types::GridSize;
use tg_vt::{
    CellPixels, CellPos, Frame, InputConfig, InputEvent, Key, KeyAction, KeyEvent, LineRange,
    Modes, Modifiers, Scroll, SnapshotKind, TermEvent, TerminalBackend, TerminalOptions, TextSpan,
    in_band_size_report,
};
use tokio::sync::oneshot;

use crate::error::Failed;
use crate::filter::QueryFilter;
use crate::inbox::{CHUNK, Command, ConsumerKey, Inbox, Reply, Work};
use crate::paste::{LastPaste, is_framed, without_controls};
use crate::recorder::{Full, Recorder, Studio};
use crate::recording::{Entry, Start, set_theme, set_up};
use crate::status::Reader;
use crate::typing::{Typing, is_plain_enter};
use crate::update::is_state;
use crate::{
    OpenSpec, PasteId, Pasted, ProgramExit, Since, Submitted, TermUpdate, Theme, TypedSince,
};

/// Lo que se espera a que acaben los programas al cerrar antes de matarlos
/// (nota 0003, «Decisiones (2026-12-17)», punto 3).
const CLOSE_GRACE: Duration = Duration::from_secs(10);

/// Lo que se espera a que mueran, después de matarlos, antes de darlos por
/// imposibles. Lo normal son milisegundos; en una máquina muy cargada se ha visto
/// más de medio segundo.
const KILL_GRACE: Duration = Duration::from_secs(10);

/// Lo que pasa como poco entre dos cambios de tamaño. El primero de una ráfaga
/// se hace en el acto; de los demás, el último de cada intervalo.
///
/// Cada cambio hace que el programa lo repinte todo y, en Windows, que el
/// anfitrión pregunte dónde está el cursor. A veinte por segundo, arrastrar un
/// separador se sigue viendo continuo.
const RESIZE_INTERVAL: Duration = Duration::from_millis(50);

/// Por qué se corta una grabación si lo que falta por escribir no deja de crecer, o
/// no se acaba de escribir al cerrar.
const TOO_SLOW: &str = "el disco va demasiado lento";

/// Los plazos, para que un test ponga otros.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Timing {
    pub close: Duration,
    pub kill: Duration,
    pub resize: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            close: CLOSE_GRACE,
            kill: KILL_GRACE,
            resize: RESIZE_INTERVAL,
        }
    }
}

/// Crea el núcleo de un terminal. Se llama en el hilo de ese terminal.
type NewBackend = dyn Fn(GridSize, TerminalOptions, InputConfig) -> tg_vt::Result<Box<dyn TerminalBackend>>
    + Send
    + Sync;

/// De qué está hecho un terminal en este sistema.
pub(crate) struct Parts {
    pub ptys: Box<dyn PtySystem + Send + Sync>,
    pub new_backend: Box<NewBackend>,
}

/// Lo que hace el hilo de un terminal, desde que se abre hasta que se cierra del
/// todo. `opened` dice si se pudo abrir.
pub(crate) fn run(
    inbox: Arc<Inbox>,
    parts: &Parts,
    timing: Timing,
    studio: &Studio,
    spec: OpenSpec,
    opened: Reply<()>,
) {
    /// Pase lo que pase, nadie se queda esperando a un hilo que ya no está.
    struct FinishOnDrop(Arc<Inbox>);
    impl Drop for FinishOnDrop {
        fn drop(&mut self) {
            self.0.finish(HashMap::new());
        }
    }
    let guard = FinishOnDrop(inbox);
    match Actor::open(&guard.0, parts, timing, studio, spec) {
        Ok(actor) => {
            // Si ya no hay nadie, quien lo pidió ha mandado también cerrarlo.
            let _ = opened.send(Ok(()));
            actor.run();
        }
        Err(error) => {
            let _ = opened.send(Err(error));
        }
    }
}

struct Actor {
    inbox: Arc<Inbox>,
    /// Lo que ha recogido de `inbox` y le falta por hacer. Está aquí, y no en
    /// [`work`](Self::work), para que un pánico a medias no se lleve lo demás: ni
    /// cómo acabó el programa ni las órdenes de detrás.
    todo: Work,
    timing: Timing,
    /// Lo que se espera al cerrar a que la grabación acabe de escribirse.
    save_grace: Duration,
    /// `None` desde que falla: no se vuelve a tocar.
    backend: Option<Box<dyn TerminalBackend>>,
    pty: Box<dyn Pty>,
    /// Soltarlo es cerrar la ventana, así que se guarda hasta el final.
    writer: Box<dyn Write + Send>,
    reader: JoinHandle<()>,
    waiter: JoinHandle<()>,
    /// Lo que se le quita a lo que escribe el programa, si se quita algo.
    filter: Option<QueryFilter>,
    /// La grabación, si se está grabando o le falta acabar de escribirse.
    recorder: Option<Recorder>,

    /// Los tamaños que tienen el núcleo y el pseudoterminal.
    core_size: (GridSize, CellPixels),
    pty_size: GridSize,
    /// El cambio de tamaño que falta por hacer, y desde cuándo se puede.
    resize: Option<PendingResize>,
    resize_from: Instant,
    theme: Arc<Theme>,

    /// Si puede haber algo que no salga en el último fotograma.
    dirty: bool,
    /// Si se ha movido la pantalla por el historial desde la última vez que se
    /// pidió volver abajo. El núcleo puede haber vuelto solo.
    scrolled: bool,
    /// El último fotograma, sin sus filas.
    seen: Option<Frame>,
    /// Las respuestas del último `feed`. Se guarda para no pedir memoria cada
    /// vez.
    replies: Vec<u8>,
    /// Lo que se ha tecleado, para saber si hay algo sin mandar.
    typing: Typing,
    /// El último pegado que no ha hecho el usuario.
    last_paste: Option<LastPaste>,
    consumers: Vec<Consumer>,
    /// Lo que recibirá al llegar el siguiente que se ponga a mirar: cómo está el
    /// terminal y, si no hay nadie mirando la pantalla, lo que va pasando.
    waiting: TermUpdate,

    failure: Option<String>,
    closing: Option<Closing>,
}

/// Uno que mira el terminal, o que lo escucha.
struct Consumer {
    key: ConsumerKey,
    /// Si quiere la pantalla. Por quien no la quiere no se hace ningún fotograma.
    sees: bool,
    /// Lo que le falta por saber.
    pending: TermUpdate,
    /// Por dónde dárselo, si lo está esperando.
    asked: Option<oneshot::Sender<TermUpdate>>,
}

struct PendingResize {
    size: GridSize,
    cell_px: CellPixels,
    /// Todos los que han pedido un cambio desde el último: se les contesta
    /// cuando se haga este.
    replies: Vec<Reply<()>>,
}

struct Closing {
    step: ClosingStep,
    /// Cuándo se pasa al siguiente.
    until: Instant,
}

#[derive(PartialEq, Eq)]
enum ClosingStep {
    /// Se espera a que los programas acaben por las buenas.
    Asked,
    /// Se han matado.
    Killed,
    /// No queda nada más que acabar de escribir la grabación.
    Saving,
    /// Ni así.
    GivenUp,
}

impl Actor {
    fn open(
        inbox: &Arc<Inbox>,
        parts: &Parts,
        timing: Timing,
        studio: &Studio,
        spec: OpenSpec,
    ) -> Result<Self, Failed> {
        let size = spec.spawn.size;
        let mut backend = (parts.new_backend)(size, spec.options, spec.input)?;
        set_up(backend.as_mut(), &spec.theme, size, spec.cell_px)?;

        let mut pty = parts.ptys.spawn(spec.spawn)?;
        let started = start_threads(inbox, pty.as_mut());
        let (writer, reader, waiter) = started.inspect_err(|_| {
            // Nadie lo va a usar, y no se deja nada a medias.
            let _ = pty.kill();
        })?;
        let recording = spec.record_to.map(|folder| {
            let start = Start {
                system: format!("{}-{}", env::consts::OS, env::consts::ARCH),
                size,
                cell_px: spec.cell_px,
                options: spec.options,
                input: spec.input,
                theme: spec.theme.clone(),
                hidden_queries: spec.hidden_queries,
            };
            Recorder::new(inbox, studio, folder, start)
        });
        let mut actor = Self {
            inbox: Arc::clone(inbox),
            todo: Work::default(),
            timing,
            save_grace: studio.grace,
            backend: Some(backend),
            pty,
            writer,
            reader,
            waiter,
            filter: QueryFilter::new(spec.hidden_queries),
            recorder: None,
            core_size: (size, spec.cell_px),
            pty_size: size,
            resize: None,
            resize_from: Instant::now(),
            theme: Arc::new(spec.theme),
            dirty: true,
            scrolled: false,
            seen: None,
            replies: Vec::new(),
            typing: Typing::default(),
            last_paste: None,
            consumers: Vec::new(),
            waiting: TermUpdate::default(),
            failure: None,
            closing: None,
        };
        match recording {
            Some(Ok(recorder)) => actor.recorder = Some(recorder),
            Some(Err(error)) => actor.cut_recording(&error.to_string()),
            None => {}
        }
        Ok(actor)
    }

    fn run(mut self) {
        // Si algo entra en pánico, el terminal ha fallado y se cierra; si vuelve
        // a pasar al cerrarlo, se deja como esté.
        while let Err(panic) = catch_unwind(AssertUnwindSafe(|| self.work())) {
            let again = self.failure.is_some();
            self.break_down(format!("falló su hilo: {}", panic_text(panic.as_ref())));
            if again {
                break;
            }
        }
        self.finish();
    }

    /// Trabaja hasta que el terminal se cierra del todo.
    fn work(&mut self) {
        loop {
            // Al volver de un pánico, lo que dejó a medias.
            self.do_all();
            self.deliver();
            self.summarize();
            // Detrás, porque hacer un fotograma también puede fallar.
            if self.failure.is_some() {
                // No sirve para nada. Lo que falle aquí se arregla matando.
                let _ = self.close();
            }
            if self.is_over() {
                return;
            }
            self.todo = self.inbox.next(self.deadline());
        }
    }

    /// Hace lo que hay en `todo`, y lo va quitando de ahí.
    fn do_all(&mut self) {
        // No tiene orden con lo demás, y así no lo pierde nada que falle.
        if let Some(exit) = self.todo.exit.take() {
            self.tell(|update| update.exit = Some(exit));
        }
        if let Some(result) = self.todo.recording_ended.take() {
            self.recording_ended(result);
        }
        while let Some(command) = self.todo.commands.pop_front() {
            self.obey(command);
        }
        let now = Instant::now();
        self.apply_resize(now);
        self.tick(now);
        if let Some(bytes) = self.todo.output.take() {
            self.process(&bytes);
        }
        if let Some(result) = self.todo.output_ended.take() {
            self.tell(|update| update.output_ended = true);
            self.finish_filter();
            self.finish_recording();
            if let Err(error) = result {
                self.break_down(format!("no se puede leer lo que escribe: {error}"));
            }
        }
        self.go_on_closing(now);
    }

    /// Hasta cuándo se puede esperar sin hacer nada.
    fn deadline(&self) -> Option<Instant> {
        let hold = self.backend.as_ref().and_then(|core| core.next_deadline());
        let resize = self.resize.as_ref().map(|_| self.resize_from);
        let closing = self.closing.as_ref().map(|closing| closing.until);
        // Con una retención, el resumen espera a que se acabe.
        let recorder = self.recorder.as_ref().filter(|_| hold.is_none());
        let summary = recorder.and_then(Recorder::summary_from);
        [hold, resize, closing, summary].into_iter().flatten().min()
    }

    fn obey(&mut self, command: Command) {
        // Si quien pidió algo ya no espera la respuesta, da igual.
        match command {
            Command::Attach(key, reply) => {
                let _ = reply.send(self.attach(key));
            }
            Command::Listen(key, reply) => {
                let _ = reply.send(self.listen(key));
            }
            Command::Next(key, asked) => {
                if let Some(consumer) = self.consumers.iter_mut().find(|one| one.key == key) {
                    consumer.asked = Some(asked);
                }
            }
            Command::Detach(key) => self.consumers.retain(|one| one.key != key),
            Command::Input(event, reply) => {
                let _ = reply.send(self.input(&event));
            }
            Command::Paste(id, parts, sign, reply) => {
                let _ = reply.send(self.paste_framed(id, &parts, sign));
            }
            Command::Since(id, reply) => {
                let _ = reply.send(self.since(id));
            }
            Command::Submit(id, reply) => {
                let _ = reply.send(self.submit(id));
            }
            Command::MarkTyped(reply) => {
                let _ = reply.send(self.mark_typed());
            }
            Command::Scroll(to, reply) => {
                let _ = reply.send(self.scroll(to));
            }
            Command::Resize(size, cell_px, reply) => match self.usable() {
                Ok(_) => {
                    let mut replies = self.resize.take().map_or_else(Vec::new, |old| old.replies);
                    replies.push(reply);
                    self.resize = Some(PendingResize {
                        size,
                        cell_px,
                        replies,
                    });
                }
                Err(error) => {
                    let _ = reply.send(Err(error));
                }
            },
            Command::SetTheme(theme, reply) => {
                let _ = reply.send(self.set_theme(theme));
            }
            Command::Lines(range, reply) => {
                let _ = reply.send(self.lines(range));
            }
            Command::Text(span, reply) => {
                let _ = reply.send(self.text(span));
            }
            Command::Close(reply) => {
                let _ = reply.send(self.close());
            }
        }
    }

    /// El núcleo, si el terminal sigue abierto y funciona.
    fn usable(&mut self) -> Result<&mut dyn TerminalBackend, Failed> {
        if let Some(failure) = &self.failure {
            return Err(Failed::closed(failure));
        }
        match &mut self.backend {
            Some(core) if self.closing.is_none() => Ok(core.as_mut()),
            _ => Err(Failed::closed("se está cerrando")),
        }
    }

    // --- Lo que escribe el programa ---

    /// Procesa un trozo de lo que ha escrito el programa.
    ///
    /// Un programa que repinta sin parar con el modo 2026 deja casi todos los
    /// trozos a medias de una pantalla, y entonces no se puede enseñar nada. Si
    /// alguien está esperando, se para antes de esa para darle la anterior, que sí
    /// está entera. Y lo mismo si toca un resumen de la grabación.
    fn process(&mut self, bytes: &[u8]) {
        let filtered = self.filter.as_mut().map(|filter| filter.pass(bytes));
        let bytes = filtered.as_deref().unwrap_or(bytes);
        let cut = if self.is_frame_awaited() || self.summary_is_due() {
            unfinished_screen(bytes)
        } else {
            None
        };
        let (whole, rest) = bytes.split_at(cut.unwrap_or(bytes.len()));
        self.feed(whole);
        if !rest.is_empty() {
            self.deliver();
            self.summarize();
            self.tick(Instant::now());
            self.feed(rest);
        }
    }

    /// Se lo da al núcleo, y contesta a lo que pregunte.
    fn feed(&mut self, bytes: &[u8]) {
        if self.backend.is_some() {
            self.record(|| Entry::Output(bytes.to_vec()));
        }
        let Some(core) = &mut self.backend else {
            return;
        };
        self.dirty = true;
        self.replies.clear();
        if let Err(error) = core.feed(bytes, &mut self.replies) {
            return self.break_down(error.to_string());
        }
        let events = core.drain_events();
        for event in &events {
            if let TermEvent::ProgramStatus(status) = event {
                self.typing.report(status);
            }
        }
        if let Some(recorder) = &mut self.recorder {
            recorder.traffic().add(&events, &self.replies);
        }
        // Lo primero: hay quien no sigue hasta que le contestan.
        let answered = self.writer.write_all(&self.replies);
        // Con otro error es que el programa ya no está, y no hay a quién
        // contestar.
        let lost = answered.is_err_and(|error| error.kind() == ErrorKind::WouldBlock);
        self.happened(events, lost.into());
    }

    fn tick(&mut self, now: Instant) {
        if let Some(core) = &mut self.backend {
            core.tick(now);
        }
        if let Some(recorder) = &mut self.recorder {
            recorder.tick(now);
        }
    }

    /// Ya no hay más bytes: lo que tuviera el filtro a medias no era una consulta.
    fn finish_filter(&mut self) {
        let rest = self.filter.as_mut().map(QueryFilter::finish);
        if let Some(rest) = rest.filter(|rest| !rest.is_empty()) {
            self.tick(Instant::now());
            self.feed(&rest);
        }
    }

    /// Cuenta algo que ha pasado. Si nadie está mirando la pantalla, se guarda para
    /// el siguiente que la mire; si hay alguien, para él solo se guarda cómo está el
    /// terminal. Quien solo escucha no le quita nada.
    fn happened(&mut self, events: Vec<TermEvent>, lost_replies: u64) {
        let is_watched = self.consumers.iter().any(|one| one.sees);
        if !is_watched {
            self.waiting.lost_replies += lost_replies;
        }
        let for_next = events.iter().filter(|event| !is_watched || is_state(event));
        self.waiting.add_events(for_next.cloned(), Reader::New);
        // Detrás, porque a quien no le quepa lo suyo se le da lo de uno nuevo.
        for consumer in &mut self.consumers {
            consumer.pending.lost_replies += lost_replies;
            let reader = Reader::Behind(&self.waiting.events);
            let wanted = events
                .iter()
                .filter(|event| consumer.sees || !is_title(event));
            consumer.pending.add_events(wanted.cloned(), reader);
        }
    }

    /// Cuenta algo que ya no va a dejar de ser verdad.
    fn tell(&mut self, change: impl Fn(&mut TermUpdate)) {
        for consumer in &mut self.consumers {
            change(&mut consumer.pending);
        }
        change(&mut self.waiting);
    }

    // --- La grabación ---

    /// Apunta algo que se le va a dar al núcleo.
    fn record(&mut self, entry: impl FnOnce() -> Entry) {
        if let Some(recorder) = &mut self.recorder
            && let Err(Full) = recorder.add(entry())
        {
            self.cut_recording(TOO_SLOW);
        }
    }

    fn summary_is_due(&self) -> bool {
        let from = self.recorder.as_ref().and_then(Recorder::summary_from);
        from.is_some_and(|from| from <= Instant::now())
    }

    fn summarize(&mut self) {
        if self.summary_is_due() {
            self.record_screen();
            // Si ha salido mal hay algo que contar, y puede que no pase nada más.
            self.deliver();
        }
    }

    /// Apunta cómo está la pantalla. Durante una retención no: el núcleo repite la
    /// que dio antes, y al reproducirla nadie se la habría pedido.
    fn record_screen(&mut self) {
        if !self
            .backend
            .as_ref()
            .is_some_and(|core| core.next_deadline().is_none())
        {
            return;
        }
        // Si falla, ya está apuntado.
        let Ok((frame, news)) = self.snapshot(SnapshotKind::Full) else {
            return;
        };
        if let Some(recorder) = &mut self.recorder
            && let Err(Full) = recorder.add_summary(&frame)
        {
            self.cut_recording(TOO_SLOW);
        }
        if news {
            self.share(frame);
        }
    }

    /// El programa no va a escribir nada más: la grabación acaba aquí.
    fn finish_recording(&mut self) {
        if self.recorder.is_none() {
            return;
        }
        // Una retención que siga abierta ya no la cierra nadie: vence antes.
        let hold = self.backend.as_ref().and_then(|core| core.next_deadline());
        if let Some(deadline) = hold {
            self.tick(deadline);
        }
        self.record_screen();
        self.record(|| Entry::End);
        if let Some(recorder) = &mut self.recorder {
            recorder.stop();
        }
    }

    /// El hilo que escribe ha acabado.
    fn recording_ended(&mut self, result: Result<(), String>) {
        // Si se cortó desde aquí, ya se ha dicho.
        let Some(recorder) = self.recorder.take() else {
            return;
        };
        recorder.join();
        if let Err(reason) = result {
            self.cut_recording(&reason);
        }
    }

    /// Deja de grabar, y lo dice. El terminal sigue igual.
    fn cut_recording(&mut self, reason: &str) {
        self.recorder = None;
        let event = TermEvent::Notification {
            title: "La grabación se ha cortado".to_owned(),
            body: reason.to_owned(),
        };
        self.happened(vec![event], 0);
    }

    // --- Los fotogramas ---

    /// Le da lo que haya a cada uno de los que lo esperan.
    ///
    /// Los fotogramas se hacen aquí, y solo si alguien los está esperando: van al
    /// ritmo de quien los lee, y con nadie mirando no se hace ninguno, aunque haya
    /// quien escuche. Mientras el programa retiene la pantalla (modo 2026) no se
    /// hacen, porque saldrían sin nada nuevo: el siguiente sale cuando la suelta, o
    /// cuando vence.
    fn deliver(&mut self) {
        let core = self.backend.as_deref();
        if self.dirty
            && core.is_some_and(|core| core.next_deadline().is_none())
            && self.is_frame_awaited()
        {
            // Si falla, lo que hay que contar es eso, y ya está apuntado.
            let _ = self.refresh();
        }
        for consumer in &mut self.consumers {
            if !consumer.pending.is_empty()
                && let Some(asked) = consumer.asked.take()
            {
                let _ = asked.send(mem::take(&mut consumer.pending));
            }
        }
    }

    /// Si alguien está esperando para ver la pantalla.
    fn is_frame_awaited(&self) -> bool {
        let mut consumers = self.consumers.iter();
        consumers.any(|one| one.sees && one.asked.is_some())
    }

    /// Saca un fotograma con lo que ha cambiado y lo reparte.
    fn refresh(&mut self) -> Result<(), Failed> {
        let (frame, news) = self.snapshot(SnapshotKind::SinceLast)?;
        if news {
            self.share(frame);
        }
        Ok(())
    }

    /// Saca un fotograma. Dice además si trae algo que no estuviera en el
    /// anterior: entonces hay que repartirlo, porque el núcleo no lo va a repetir.
    fn snapshot(&mut self, kind: SnapshotKind) -> Result<(Frame, bool), Failed> {
        let Some(core) = &mut self.backend else {
            return Err(Failed::closed("ya no tiene pantalla"));
        };
        let mut frame = match core.snapshot(kind) {
            Ok(frame) => frame,
            Err(error) => {
                self.break_down(error.to_string());
                return Err(Failed::closed(error.to_string()));
            }
        };
        // Lo retenido no sale todavía: hará falta otro cuando se suelte.
        let dirty = mem::replace(&mut self.dirty, frame.sync_held);
        let (rows, full) = (mem::take(&mut frame.rows), frame.full);
        frame.full = false;
        // Una pregunta del programa, por ejemplo, no cambia nada.
        let changed = full || !rows.is_empty() || self.seen.as_ref() != Some(&frame);
        self.seen = Some(frame.clone());
        Ok((
            Frame {
                rows,
                full,
                ..frame
            },
            dirty && changed,
        ))
    }

    /// Añade `frame` a lo que le falta por saber a cada uno de los que miran.
    fn share(&mut self, frame: Frame) {
        let mut viewers = self.consumers.iter_mut().filter(|one| one.sees);
        if let Some(first) = viewers.next() {
            for viewer in viewers {
                viewer.pending.add_frame(frame.clone());
            }
            first.pending.add_frame(frame);
        }
    }

    /// El último fotograma, al día y sin sus filas.
    fn screen(&mut self) -> Result<&Frame, Failed> {
        if self.dirty || self.seen.is_none() {
            self.refresh()?;
        }
        let screen = self.seen.as_ref();
        screen.ok_or_else(|| Failed::closed("ya no tiene pantalla"))
    }

    /// Los modos que tiene puestos el programa ahora mismo.
    fn modes(&mut self) -> Result<Modes, Failed> {
        Ok(self.screen()?.modes)
    }

    // --- Las órdenes ---

    fn attach(&mut self, key: ConsumerKey) -> Result<Frame, Failed> {
        self.usable()?;
        let (frame, news) = self.snapshot(SnapshotKind::Full)?;
        if news {
            self.share(frame.clone());
        }
        let pending = self.waiting.clone();
        self.waiting.keep_state();
        self.consumers.push(Consumer {
            key,
            sees: true,
            pending,
            asked: None,
        });
        Ok(frame)
    }

    /// Como [`attach`](Self::attach), sin sacar la pantalla. Lo que pasó antes se queda
    /// para quien la mire.
    fn listen(&mut self, key: ConsumerKey) -> Result<(), Failed> {
        self.usable()?;
        let mut pending = self.waiting.clone();
        pending.keep_state();
        pending.events.retain(|event| !is_title(event));
        self.consumers.push(Consumer {
            key,
            sees: false,
            pending,
            asked: None,
        });
        Ok(())
    }

    fn input(&mut self, event: &InputEvent) -> Result<(), Failed> {
        if is_plain_enter(event) {
            // Es la única tecla con la que lo tecleado puede darse por mandado. Si el programa
            // ya había dicho que trabaja, no es por ella.
            self.catch_up();
        }
        let mut bytes = Vec::new();
        self.usable()?.encode_input(event, &mut bytes)?;
        self.writer.write_all(&bytes)?;
        if bytes.is_empty() {
            return Ok(());
        }
        self.typing.input(event);
        if is_typing(event) {
            self.back_to_screen();
        }
        Ok(())
    }

    /// Vuelve abajo después de escribirle algo al programa.
    fn back_to_screen(&mut self) {
        // Quien no se ha movido no paga nada, ni se graba nada, por cada tecla.
        if self.scrolled {
            // Lo escrito ya está mandado, y un error diría que no. Si el núcleo falla, lo
            // cuenta lo siguiente que se le pida.
            let _ = self.scroll(Scroll::Bottom);
        }
    }

    fn scroll(&mut self, to: Scroll) -> Result<(), Failed> {
        self.usable()?;
        self.record(|| Entry::Scroll(to));
        self.usable()?.scroll(to)?;
        self.scrolled = to != Scroll::Bottom;
        self.dirty = true;
        Ok(())
    }

    fn lines(&mut self, range: LineRange) -> Result<String, Failed> {
        Ok(self.usable()?.scrollback_text(range))
    }

    fn text(&mut self, span: TextSpan) -> Result<String, Failed> {
        Ok(self.usable()?.text(span)?)
    }

    fn set_theme(&mut self, theme: Arc<Theme>) -> Result<(), Failed> {
        self.usable()?;
        self.record(|| Entry::Theme(Box::new(Theme::clone(&theme))));
        set_theme(self.usable()?, &theme)?;
        let changed = self.theme != theme;
        self.theme = theme;
        // Lo último, para que quien pregunte al recibirlo lea ya lo nuevo.
        if changed && self.modes()?.color_scheme_reports {
            self.writer.write_all(self.theme.scheme.report())?;
        }
        Ok(())
    }

    /// Hace el cambio de tamaño que haya pendiente, si ya se puede.
    fn apply_resize(&mut self, now: Instant) {
        if now < self.resize_from {
            return;
        }
        if let Some(resize) = self.resize.take() {
            self.resize_from = now + self.timing.resize;
            let result = self.change_size(resize.size, resize.cell_px);
            for reply in resize.replies {
                let _ = reply.send(result.clone());
            }
        }
    }

    /// Primero el núcleo y después el pseudoterminal: en Windows, el anfitrión
    /// pregunta al terminar dónde está el cursor, y hay que contestarle con la
    /// pantalla ya cambiada (nota 0003, «Decisiones (2026-12-17)», punto 2).
    fn change_size(&mut self, size: GridSize, cell_px: CellPixels) -> Result<(), Failed> {
        let core_changes = self.core_size != (size, cell_px);
        if core_changes {
            self.usable()?;
            self.record(|| Entry::Size(size, cell_px));
            if self.core_size.0 != size
                && let Some(paste) = &mut self.last_paste
            {
                paste.resized = true;
            }
            self.usable()?.resize(size, cell_px)?;
            self.core_size = (size, cell_px);
            self.dirty = true;
        }
        let program_changes = self.pty_size != size;
        if program_changes {
            // En Windows, el error puede ser el del cambio anterior, y entonces este
            // no se ha hecho: hay que pedirlo otra vez.
            let result = self.pty.resize(size);
            result.or_else(|_| self.pty.resize(size))?;
            self.pty_size = size;
        }
        // También si el núcleo ya tenía ese tamaño y al programa no le llegó, porque la
        // otra vez dio un error.
        if (core_changes || program_changes) && self.modes()?.in_band_size_reports {
            self.writer.write_all(&in_band_size_report(size, cell_px))?;
        }
        Ok(())
    }

    // --- Lo que se escribe sin que lo teclee el usuario ---

    /// Procesa todo lo que el programa ya había escrito y espera su turno. Las órdenes van
    /// por delante, y quien decide por lo que se ve no puede hacerlo con una pantalla
    /// vieja: lo que falte puede ser un menú. Ni un Intro puede adelantar a un «trabajo» que
    /// ya se había dicho. Son [`OUTPUT_LIMIT`](crate::inbox::OUTPUT_LIMIT) y dos trozos
    /// como mucho.
    fn catch_up(&mut self) {
        let first = self.todo.output.take();
        for bytes in first.into_iter().chain(self.inbox.take_output()) {
            self.tick(Instant::now());
            self.process(&bytes);
        }
        // Puede haber vencido una retención sin que nadie se lo haya dicho al núcleo.
        self.tick(Instant::now());
    }

    /// Si no queda nadie a quien escribirle, o no se sabe quién es.
    fn is_program_gone(&self) -> bool {
        self.waiting.exit.is_some() || self.waiting.output_ended
    }

    /// Lo mira todo antes de escribir, y lo escribe de una vez: o va entero, o no va nada.
    fn paste_framed(
        &mut self,
        id: PasteId,
        parts: &[String],
        sign: String,
    ) -> Result<Pasted, Failed> {
        self.usable()?;
        let parts = parts.iter().filter(|part| !part.is_empty());
        let events: Vec<_> = parts
            .map(|part| InputEvent::Paste(without_controls(part)))
            .collect();
        if events.is_empty() {
            return Err(Failed::refused("no hay nada que pegar"));
        }
        self.catch_up();
        self.usable()?;
        if self.is_program_gone() {
            return Ok(Pasted::Ended);
        }
        let mut bytes = Vec::new();
        for event in &events {
            let mut part = Vec::new();
            self.usable()?.encode_input(event, &mut part)?;
            if !is_framed(&part) {
                return Ok(Pasted::NoBrackets);
            }
            bytes.append(&mut part);
        }
        let screen = self.screen()?;
        if screen.sync_held {
            return Ok(Pasted::Repainting);
        }
        let alt_screen = screen.modes.alt_screen;
        let before = self.count_on_screen(&sign)?;

        self.writer.write_all(&bytes)?;
        let typed_before = self.typing.has_draft();
        for event in &events {
            self.typing.input(event);
        }
        self.typing.restart();
        self.last_paste = Some(LastPaste {
            id,
            sign,
            before,
            alt_screen,
            resized: false,
            typed_before,
        });
        self.back_to_screen();
        Ok(Pasted::Done {
            paste: id,
            typed_before,
        })
    }

    fn since(&mut self, id: PasteId) -> Result<Since, Failed> {
        self.last_paste(id)?;
        self.catch_up();
        Ok(Since {
            seen: self.is_paste_seen()?,
            typed: self.typing.since(),
        })
    }

    fn submit(&mut self, id: PasteId) -> Result<Submitted, Failed> {
        let typed_before = self.last_paste(id)?.typed_before;
        self.catch_up();
        self.usable()?;
        if typed_before || self.typing.since() != TypedSince::Nothing {
            return Ok(Submitted::Typed);
        }
        if self.typing.is_busy() {
            return Ok(Submitted::Busy);
        }
        if !self.is_paste_seen()? {
            return Ok(Submitted::NotSeen);
        }
        let enter = plain_enter();
        let mut bytes = Vec::new();
        self.usable()?.encode_input(&enter, &mut bytes)?;
        self.writer.write_all(&bytes)?;
        self.typing.input(&enter);
        Ok(Submitted::Pressed)
    }

    fn mark_typed(&mut self) -> Result<(), Failed> {
        self.usable()?;
        self.typing.mark();
        Ok(())
    }

    /// El último pegado, si es ese.
    fn last_paste(&mut self, id: PasteId) -> Result<&LastPaste, Failed> {
        self.usable()?;
        let last = self.last_paste.as_ref().filter(|last| last.id == id);
        last.ok_or_else(|| Failed::refused("ese pegado no es el último de este terminal"))
    }

    /// Si se ve lo que enseña el programa al recibir el último pegado, y es la de ese. Ante
    /// la duda, no: los casos están en [`TerminalHost::since`](crate::TerminalHost::since).
    fn is_paste_seen(&mut self) -> Result<bool, Failed> {
        self.usable()?;
        let screen = self.screen()?;
        let modes = screen.modes;
        let is_clear = !screen.sync_held && screen.lines_below() == 0 && modes.bracketed_paste;
        let is_gone = self.is_program_gone();
        let Some(paste) = &self.last_paste else {
            return Ok(false);
        };
        // Una en blanco está en todas partes.
        let has_sign = !paste.sign.trim().is_empty();
        let is_same_screen = !paste.resized && paste.alt_screen == modes.alt_screen;
        if !is_clear || is_gone || !has_sign || !is_same_screen {
            return Ok(false);
        }
        let (sign, before) = (paste.sign.clone(), paste.before);
        Ok(self.count_on_screen(&sign)? > before)
    }

    /// Cuántas veces está `sign` en la pantalla del programa, aunque se esté mirando el
    /// historial. De lo que hay en ella solo sale esa cuenta.
    ///
    /// El núcleo junta las filas que partió el ajuste automático, y da cada celda una vez.
    fn count_on_screen(&mut self, sign: &str) -> Result<usize, Failed> {
        let screen = self.screen()?;
        let (size, last) = (screen.size, screen.lines.last);
        let first = last.saturating_sub(u64::from(size.rows()).saturating_sub(1));
        let span = TextSpan::new(CellPos::new(first, 0), CellPos::new(last, size.cols()));
        Ok(self.text(span)?.matches(sign).count())
    }

    // --- El final ---

    /// Empieza a cerrar. No espera a nadie, y otra vez no hace nada.
    fn close(&mut self) -> Result<(), Failed> {
        if self.closing.is_some() {
            return Ok(());
        }
        self.closing = Some(Closing {
            step: ClosingStep::Asked,
            until: Instant::now() + self.timing.close,
        });
        // A quien lo pidió se le dice que ya no puede ser.
        self.resize = None;
        Ok(self.pty.close()?)
    }

    /// Si se ha pasado el plazo del cierre, da el paso siguiente.
    fn go_on_closing(&mut self, now: Instant) {
        if self.is_over() {
            return;
        }
        let empty = self.is_empty();
        let Some(closing) = &mut self.closing else {
            return;
        };
        if empty && closing.step != ClosingStep::Saving {
            closing.step = ClosingStep::Saving;
            closing.until = closing.until.min(now + self.save_grace);
        }
        if closing.until > now {
            return;
        }
        match closing.step {
            ClosingStep::Asked => {
                closing.step = ClosingStep::Killed;
                closing.until = now + self.timing.kill;
                if let Err(error) = self.pty.kill() {
                    self.fail(error.to_string());
                }
            }
            ClosingStep::Killed => {
                closing.step = ClosingStep::GivenUp;
                self.fail("quedan programas suyos que no se dejan matar".to_owned());
            }
            ClosingStep::Saving => self.cut_recording(TOO_SLOW),
            ClosingStep::GivenUp => {}
        }
    }

    /// Si no queda ningún programa ni va a llegar nada más de él.
    fn is_empty(&self) -> bool {
        self.waiting.exit.is_some() && self.waiting.output_ended
    }

    /// Si se ha cerrado y ya no queda nada, o no se va a esperar más.
    fn is_over(&self) -> bool {
        self.closing.as_ref().is_some_and(|closing| {
            let done = self.is_empty() && self.recorder.is_none();
            done || closing.step == ClosingStep::GivenUp
        })
    }

    /// Apunta por qué ha fallado el terminal. Cuenta la primera vez: lo demás
    /// suele venir de ahí.
    fn fail(&mut self, reason: String) {
        if self.failure.is_none() {
            self.tell(|update| update.failure = Some(reason.clone()));
            self.failure = Some(reason);
        }
    }

    /// Lo mismo, y el núcleo deja de usarse: no se sabe cómo ha quedado.
    fn break_down(&mut self, reason: String) {
        self.fail(reason);
        self.backend = None;
        // Lo que ha hecho fallar al núcleo es lo último que lleva.
        if let Some(recorder) = &mut self.recorder {
            recorder.stop();
        }
    }

    /// Lo suelta todo y se lo dice a los que miraban.
    fn finish(self) {
        let Self {
            inbox,
            backend,
            pty,
            writer,
            reader,
            waiter,
            consumers,
            waiting,
            ..
        } = self;
        drop((backend, pty, writer));
        // El que ya ha avisado está acabando. El que no, puede que no acabe.
        if waiting.output_ended {
            let _ = reader.join();
        }
        if waiting.exit.is_some() {
            let _ = waiter.join();
        }
        let mut last = HashMap::new();
        for mut consumer in consumers {
            consumer.pending.ended = true;
            match consumer.asked {
                Some(asked) => {
                    let _ = asked.send(consumer.pending);
                }
                None => {
                    last.insert(consumer.key, consumer.pending);
                }
            }
        }
        inbox.finish(last);
    }
}

/// Si `event` es el título, que a quien solo escucha no se le cuenta
/// ([`TerminalHost::listen`](crate::TerminalHost::listen)).
fn is_title(event: &TermEvent) -> bool {
    matches!(event, TermEvent::Title(_))
}

/// Si `event` es escribir: pulsar una tecla, tenerla pulsada o pegar.
fn is_typing(event: &InputEvent) -> bool {
    match event {
        InputEvent::Key(key) => key.action != KeyAction::Release,
        InputEvent::Paste(_) => true,
        InputEvent::Mouse(_) | InputEvent::Focus(_) => false,
    }
}

/// Un Intro como el del teclado, sin nada más pulsado.
fn plain_enter() -> InputEvent {
    InputEvent::Key(KeyEvent {
        key: Key::Enter,
        mods: Modifiers::NONE,
        consumed_mods: Modifiers::NONE,
        text: None,
        unshifted: None,
        action: KeyAction::Press,
        physical: None,
    })
}

/// Dónde empieza la última pantalla del modo 2026, si el trozo acaba sin que se
/// cierre y antes se cerró otra. No hace falta entender las demás secuencias: si se
/// equivoca, solo parte el trozo por otro sitio, y al núcleo le da igual.
fn unfinished_screen(bytes: &[u8]) -> Option<usize> {
    const BEGIN: &[u8] = b"\x1b[?2026h";
    const END: &[u8] = b"\x1b[?2026l";
    let last_end = bytes.windows(END.len()).rposition(|part| part == END)?;
    let after = &bytes[last_end..];
    let begin = after.windows(BEGIN.len()).position(|part| part == BEGIN)?;
    Some(last_end + begin)
}

type Threads = (Box<dyn Write + Send>, JoinHandle<()>, JoinHandle<()>);

/// Pone en marcha los dos hilos que avisan al actor de lo que pasa en `pty`.
fn start_threads(inbox: &Arc<Inbox>, pty: &mut dyn Pty) -> Result<Threads, Failed> {
    let (reader, writer) = (pty.take_reader()?, pty.take_writer()?);
    let waiter = pty.exit_waiter()?;
    // Un pánico en cualquiera de los dos también es un aviso.
    let reader = helper(inbox, "lector", |inbox| {
        let read = catch_unwind(AssertUnwindSafe(|| read_all(reader, inbox)));
        inbox.end_output(read.unwrap_or_else(|panic| Err(panic_text(panic.as_ref()))));
    })?;
    let waiter = helper(inbox, "salida", |inbox| {
        let exit = catch_unwind(AssertUnwindSafe(|| wait_exit(waiter)));
        inbox.program_exited(exit.unwrap_or(ProgramExit::Unknown));
    })?;
    Ok((writer, reader, waiter))
}

/// Pone en marcha un hilo del terminal. Su nombre es como el del actor:
/// «term-3-lector».
pub(crate) fn helper(
    inbox: &Arc<Inbox>,
    part: &str,
    body: impl FnOnce(&Inbox) + Send + 'static,
) -> io::Result<JoinHandle<()>> {
    let name = format!("{}-{part}", thread::current().name().unwrap_or("term"));
    let inbox = Arc::clone(inbox);
    thread::Builder::new()
        .name(name)
        .spawn(move || body(&inbox))
}

fn read_all(mut reader: Box<dyn Read + Send>, inbox: &Inbox) -> Result<(), String> {
    let mut buffer = vec![0; CHUNK];
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(count) => {
                if inbox.push_output(&buffer[..count]).is_err() {
                    return Ok(());
                }
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(error.to_string()),
        }
    }
}

fn wait_exit(waiter: Box<dyn ExitWaiter>) -> ProgramExit {
    waiter.wait().map_or(ProgramExit::Unknown, Into::into)
}

/// Lo que dijo un pánico.
pub(crate) fn panic_text(panic: &(dyn Any + Send)) -> String {
    panic
        .downcast_ref::<&str>()
        .map(|text| (*text).to_owned())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "sin explicación".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Los demás tests ponen los suyos.
    #[test]
    fn los_plazos_son_los_decididos() {
        let Timing {
            close,
            kill,
            resize,
        } = Timing::default();
        assert_eq!(close, Duration::from_secs(10));
        assert_eq!(kill, Duration::from_secs(10));
        assert_eq!(resize, Duration::from_millis(50));
    }

    #[test]
    fn un_trozo_se_parte_donde_empieza_la_pantalla_que_no_acaba() {
        let cut = |text: &str| {
            let bytes = text.replace('<', "\x1b[?2026h").replace('>', "\x1b[?2026l");
            unfinished_screen(bytes.as_bytes()).map(|at| {
                let (whole, rest) = bytes.split_at(at);
                [whole, rest]
                    .map(|part| part.replace("\x1b[?2026h", "<").replace("\x1b[?2026l", ">"))
            })
        };
        let parts = |whole: &str, rest: &str| Some([whole.to_owned(), rest.to_owned()]);
        assert_eq!(cut("a><b"), parts("a>", "<b"));
        // Lo que va suelto entre las dos se ve.
        assert_eq!(cut("<a>b<c>d<e"), parts("<a>b<c>d", "<e"));
        // Una repetida no la alarga: cuenta desde la primera.
        assert_eq!(cut("a>b<c<d"), parts("a>b", "<c<d"));
        // Si acaba entera, no hay nada que partir; y si no se cerró ninguna, no hay
        // nada entero que enseñar.
        for whole in ["", "a", "<a>", "a>b", "<a>b<c>d", "a<b", "<a"] {
            assert_eq!(cut(whole), None, "{whole}");
        }
    }
}
