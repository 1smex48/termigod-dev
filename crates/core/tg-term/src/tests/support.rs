//! Lo que comparten todos los tests: esperar con un límite, un espía del núcleo
//! y alguien que mira un terminal.

use std::fmt::Write as _;
use std::pin::{Pin, pin};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use tg_pty::{ClosePolicy, CommandSpec, GlyphWidth, SpawnSpec};
use tg_testkit::fake_agent::{FloodCheck, LIFETIME_MS};
use tg_testkit::show;
use tg_types::{GridSize, TerminalId};
use tg_vt::{
    CellPixels, ColorScheme, Frame, InputConfig, InputEvent, Key, KeyAction, KeyEvent, LineBounds,
    LineRange, Modifiers, Palette, Rgb, Scroll, SnapshotKind, TermEvent, TerminalBackend,
    TerminalColors, TerminalOptions, TextSpan,
};
use tg_vt_ghostty::{GhosttyBackend, RESIZE_PULLS_SCROLLBACK};

use crate::{
    HiddenQueries, InProcHost, InProcUpdates, OpenSpec, ProgramExit, TermUpdate, TerminalHost,
    Theme, Updates,
};

/// Lo que se espera a algo que tiene que pasar. Es largo para que una máquina
/// cargada no haga fallar el test; cuando todo va bien no se nota. Es la mitad de
/// lo que vive `fake-agent`: uno que nadie mata no puede hacer pasar un test por
/// acabar solo. Y cargo-nextest mata un test a los 120 segundos.
pub const LIMIT: Duration = Duration::from_secs(60);
const _: () = assert!(LIMIT.as_millis() * 2 <= LIFETIME_MS as u128);

/// Ejecuta `future` en este hilo, o da `None` si a la hora `deadline` no ha
/// acabado.
fn wait_until<T>(deadline: Instant, future: impl Future<Output = T>) -> Option<T> {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
        .block_on(async { tokio::time::timeout_at(deadline.into(), future).await })
        .ok()
}

/// Espera a que acabe `future`.
#[track_caller]
pub fn wait<T>(future: impl Future<Output = T>) -> T {
    match wait_until(Instant::now() + LIMIT, future) {
        Some(value) => value,
        None => panic!("no contesta en {LIMIT:?}"),
    }
}

/// Avanza `future` una vez, como quien empieza a esperarlo.
pub fn poll<T>(future: Pin<&mut impl Future<Output = T>>) -> Poll<T> {
    future.poll(&mut Context::from_waker(Waker::noop()))
}

/// Espera a que `ready` sea verdad. `seen` es lo que se dice si no llega.
#[track_caller]
pub fn wait_for(what: &str, seen: impl Fn() -> String, ready: impl Fn() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(
            start.elapsed() < LIMIT,
            "no pasa en {LIMIT:?}: {what}\n{}",
            seen()
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

pub fn size(cols: u16, rows: u16) -> GridSize {
    GridSize::new(cols, rows).unwrap()
}

/// Lo que mide una celda en todos los tests.
pub fn cell_px() -> CellPixels {
    CellPixels::new(8, 16).unwrap()
}

pub fn paste(text: &str) -> InputEvent {
    InputEvent::Paste(text.to_owned())
}

/// Una pulsación de una tecla. Si es un carácter sin modificadores, con su texto.
pub fn key(key: Key, mods: Modifiers) -> InputEvent {
    let character = match key {
        Key::Char(character) => Some(character),
        _ => None,
    };
    InputEvent::Key(KeyEvent {
        key,
        mods,
        consumed_mods: Modifiers::NONE,
        text: character
            .filter(|_| mods == Modifiers::NONE)
            .map(String::from),
        unshifted: character,
        action: KeyAction::Press,
        physical: None,
    })
}

/// Un tema en el que el fondo es ese gris.
pub fn theme(scheme: ColorScheme, background: u8) -> Theme {
    Theme {
        scheme,
        colors: TerminalColors {
            foreground: Rgb::new(1, 2, 3),
            background: Rgb::new(background, background, background),
            cursor: Rgb::new(4, 5, 6),
            palette: Palette::xterm([Rgb::new(7, 8, 9); 16]),
        },
    }
}

/// Lo normal para abrir un terminal con `command`: 80 por 24 y matando el árbol
/// al cerrar.
pub fn open_spec(command: CommandSpec) -> OpenSpec {
    OpenSpec {
        spawn: SpawnSpec {
            command,
            cwd: std::env::temp_dir(),
            env: Vec::new(),
            size: size(80, 24),
            glyph_width: GlyphWidth::Grapheme,
            on_close: ClosePolicy::KillTree,
        },
        cell_px: cell_px(),
        options: TerminalOptions {
            scrollback_lines: 1000,
            scrollback_max_bytes: None,
            grapheme_clustering: true,
            resize_pulls_scrollback: RESIZE_PULLS_SCROLLBACK,
            kitty_image_storage_limit: 0,
        },
        input: InputConfig::ALL,
        theme: theme(ColorScheme::Dark, 0x10),
        record_to: None,
        hidden_queries: HiddenQueries::default(),
    }
}

/// Lo que ha pasado por los núcleos y los pseudoterminales de un anfitrión, y lo
/// que el test quiere que hagan.
#[derive(Default)]
pub struct Control {
    /// Cada llamada, en orden.
    log: Mutex<Vec<String>>,
    /// Lo que se le ha dado al núcleo y lo que ha contestado.
    fed: Mutex<Vec<u8>>,
    pub replied: Mutex<Vec<u8>>,
    /// Si está, se le da a esto lo que escribe el programa, en lugar de guardarlo.
    pub flood: Mutex<Option<FloodCheck>>,
    pub fed_bytes: AtomicUsize,
    /// Cuántos hilos de los que esperan a un programa de mentira han acabado: dos
    /// por cada uno.
    pub watchers_done: AtomicUsize,
    /// El siguiente fotograma falla.
    pub fail_snapshot: AtomicBool,
    /// El siguiente que se pida entero, como el de un resumen de la grabación.
    pub fail_full_snapshot: AtomicBool,
    /// El siguiente movimiento por el historial falla.
    pub fail_scroll: AtomicBool,
    /// El siguiente texto entre dos celdas falla.
    pub fail_text: AtomicBool,
    /// Las retenciones del modo 2026 no vencen: para un test que no puede
    /// depender de lo deprisa que vaya la máquina.
    pub endless_holds: AtomicBool,
    /// Cuántas veces se le ha dicho la hora al núcleo.
    pub ticks: AtomicUsize,
    gate: Gate,
}

/// Una puerta en la que se para el actor cuando va a darle algo al núcleo.
#[derive(Default)]
struct Gate {
    state: Mutex<GateState>,
    changed: Condvar,
}

#[derive(Default)]
struct GateState {
    closed: bool,
    /// Cuántas veces puede pasar todavía.
    passes: usize,
    /// Si hay alguien parado.
    waiting: bool,
}

/// Abre la puerta al soltarlo, también si el test falla.
struct OpenOnDrop<'a>(&'a Gate);

impl Drop for OpenOnDrop<'_> {
    fn drop(&mut self) {
        self.0.state.lock().unwrap().closed = false;
        self.0.changed.notify_all();
    }
}

impl Control {
    pub fn note(&self, call: impl Into<String>) {
        self.log.lock().unwrap().push(call.into());
    }

    /// Las llamadas de hasta ahora, menos las que empiezan por alguno de
    /// `hidden`. Las olvida.
    pub fn take_log(&self, hidden: &[&str]) -> Vec<String> {
        let mut log = std::mem::take(&mut *self.log.lock().unwrap());
        log.retain(|call| !hidden.iter().any(|start| call.starts_with(start)));
        log
    }

    /// Cuántas llamadas empiezan por `start`.
    pub fn count(&self, start: &str) -> usize {
        let log = self.log.lock().unwrap();
        log.iter().filter(|call| call.starts_with(start)).count()
    }

    /// Olvida lo que ha salido por el terminal.
    pub fn take_output(&self) {
        self.fed.lock().unwrap().clear();
    }

    /// Lo que ha salido por el terminal.
    pub fn output(&self) -> Vec<u8> {
        self.fed.lock().unwrap().clone()
    }

    /// Mientras viva lo que devuelve, el actor se para antes de darle algo al
    /// núcleo.
    #[must_use]
    pub fn shut_gate(&self) -> impl Drop {
        self.gate.state.lock().unwrap().closed = true;
        OpenOnDrop(&self.gate)
    }

    /// Espera a que esté parado.
    #[track_caller]
    pub fn wait_at_gate(&self) {
        wait_for("que el actor se pare", String::new, || {
            self.gate.state.lock().unwrap().waiting
        });
    }

    /// Lo deja pasar una vez.
    pub fn let_one_pass(&self) {
        let mut state = self.gate.state.lock().unwrap();
        state.passes += 1;
        state.waiting = false;
        self.gate.changed.notify_all();
    }

    pub fn pass_gate(&self) {
        let mut state = self.gate.state.lock().unwrap();
        while state.closed && state.passes == 0 {
            state.waiting = true;
            state = self.gate.changed.wait(state).unwrap();
        }
        state.waiting = false;
        state.passes = state.passes.saturating_sub(1);
    }
}

/// El programa que escriba esto hace fallar al núcleo.
pub const BAD_FEED: &str = "<fallo del núcleo>";
/// Y con esto entra en pánico. También si alguien se lo pega.
pub const PANIC_FEED: &str = "<pánico del núcleo>";

/// El núcleo de verdad, con un espía delante.
struct Spy {
    core: Box<dyn TerminalBackend>,
    control: Arc<Control>,
    /// Si se le ha dicho la hora desde el último `feed`.
    ticked: bool,
}

/// Lo que crea el núcleo de cada terminal de un anfitrión.
pub fn new_backend(
    control: &Arc<Control>,
) -> impl Fn(GridSize, TerminalOptions, InputConfig) -> tg_vt::Result<Box<dyn TerminalBackend>>
+ Send
+ Sync
+ 'static {
    let control = Arc::clone(control);
    move |size, options, input| {
        control.note(format!("núcleo de {}x{}", size.cols(), size.rows()));
        Ok(Box::new(Spy {
            core: Box::new(GhosttyBackend::new(size, options, input)?),
            control: Arc::clone(&control),
            ticked: false,
        }))
    }
}

impl TerminalBackend for Spy {
    fn feed(&mut self, bytes: &[u8], replies: &mut Vec<u8>) -> tg_vt::Result<()> {
        self.control.pass_gate();
        self.control.note("bytes");
        // Es parte del contrato: de ahí cuenta lo que dura una retención.
        let ticked = std::mem::take(&mut self.ticked);
        assert!(ticked, "no sabe qué hora es");
        let text = String::from_utf8_lossy(bytes);
        if text.contains(BAD_FEED) {
            return Err(tg_vt::Error::new("procesar bytes", "lo pide el test"));
        }
        assert!(!text.contains(PANIC_FEED), "lo pide el test");
        self.control
            .fed_bytes
            .fetch_add(bytes.len(), Ordering::Relaxed);
        match &mut *self.control.flood.lock().unwrap() {
            Some(flood) => flood.feed(bytes),
            None => self.control.fed.lock().unwrap().extend_from_slice(bytes),
        }
        let before = replies.len();
        self.core.feed(bytes, replies)?;
        let mut replied = self.control.replied.lock().unwrap();
        replied.extend_from_slice(&replies[before..]);
        Ok(())
    }

    fn resize(&mut self, size: GridSize, cell_px: CellPixels) -> tg_vt::Result<()> {
        self.control
            .note(format!("núcleo a {}x{}", size.cols(), size.rows()));
        self.core.resize(size, cell_px)
    }

    fn snapshot(&mut self, kind: SnapshotKind) -> tg_vt::Result<Frame> {
        self.control.note(format!("fotograma {kind:?}"));
        let full = kind == SnapshotKind::Full;
        if self.control.fail_snapshot.swap(false, Ordering::Relaxed)
            || full
                && self
                    .control
                    .fail_full_snapshot
                    .swap(false, Ordering::Relaxed)
        {
            return Err(tg_vt::Error::new("sacar un fotograma", "lo pide el test"));
        }
        self.core.snapshot(kind)
    }

    fn scroll(&mut self, to: Scroll) -> tg_vt::Result<()> {
        self.control.note(format!("mueve {to:?}"));
        if self.control.fail_scroll.swap(false, Ordering::Relaxed) {
            return Err(tg_vt::Error::new("mover la pantalla", "lo pide el test"));
        }
        self.core.scroll(to)
    }

    fn encode_input(&mut self, ev: &InputEvent, out: &mut Vec<u8>) -> tg_vt::Result<()> {
        self.control.note("entrada");
        assert!(*ev != paste(PANIC_FEED), "lo pide el test");
        self.core.encode_input(ev, out)
    }

    fn drain_events(&mut self) -> Vec<TermEvent> {
        self.core.drain_events()
    }

    fn next_deadline(&self) -> Option<Instant> {
        const NEVER: Duration = Duration::from_secs(3600);
        let deadline = self.core.next_deadline()?;
        let endless = self.control.endless_holds.load(Ordering::Relaxed);
        Some(if endless { deadline + NEVER } else { deadline })
    }

    fn tick(&mut self, now: Instant) {
        self.ticked = true;
        self.control.ticks.fetch_add(1, Ordering::Relaxed);
        let held = self.core.next_deadline().is_some();
        if held && self.control.endless_holds.load(Ordering::Relaxed) {
            return;
        }
        self.core.tick(now);
        if held && self.core.next_deadline().is_none() {
            self.control.note("vence");
        }
    }

    fn set_color_scheme(&mut self, scheme: ColorScheme) -> tg_vt::Result<()> {
        self.control.note(format!("tema {scheme:?}"));
        self.core.set_color_scheme(scheme)
    }

    fn set_default_colors(&mut self, colors: &TerminalColors) -> tg_vt::Result<()> {
        let background = colors.background.r;
        self.control.note(format!("colores {background:#x}"));
        self.core.set_default_colors(colors)
    }

    fn line_bounds(&self) -> LineBounds {
        self.core.line_bounds()
    }

    fn scrollback_text(&self, range: LineRange) -> String {
        self.control.note("texto");
        self.core.scrollback_text(range)
    }

    fn text(&self, span: TextSpan) -> tg_vt::Result<String> {
        self.control.note("texto entre celdas");
        if self.control.fail_text.swap(false, Ordering::Relaxed) {
            return Err(tg_vt::Error::new("sacar el texto", "lo pide el test"));
        }
        self.core.text(span)
    }
}

/// Alguien que mira un terminal: tiene su pantalla y recuerda lo que le han
/// contado.
pub struct Viewer {
    pub screen: Frame,
    pub updates: InProcUpdates,
    pub events: Vec<TermEvent>,
    pub lost_events: u64,
    pub lost_replies: u64,
    /// Cuántos fotogramas ha recibido.
    pub frames: usize,
    pub exit: Option<ProgramExit>,
    pub output_ended: bool,
    pub failure: Option<String>,
    pub ended: bool,
    /// Con esto, un test que falla dice también lo que salió por el terminal.
    pub control: Option<Arc<Control>>,
}

impl Viewer {
    #[track_caller]
    pub fn attach(host: &InProcHost, id: TerminalId) -> Self {
        let (screen, updates) = wait(host.attach(id)).unwrap();
        assert!(screen.full);
        screen.validate().unwrap();
        Self {
            screen,
            updates,
            events: Vec::new(),
            lost_events: 0,
            lost_replies: 0,
            frames: 0,
            exit: None,
            output_ended: false,
            failure: None,
            ended: false,
            control: None,
        }
    }

    /// Las filas de la pantalla, sin los espacios del final.
    pub fn rows(&self) -> Vec<String> {
        let rows = self.screen.rows.iter();
        rows.map(|row| row.text().trim_end().to_owned()).collect()
    }

    /// La pantalla entera, sin los saltos de línea.
    pub fn text(&self) -> String {
        self.rows().concat()
    }

    /// Todo lo que sabe, para el mensaje de un test que falla.
    pub fn describe(&self) -> String {
        let mut text = String::from("En la pantalla:\n");
        for row in self.rows() {
            writeln!(text, "  |{row}|").unwrap();
        }
        let Self {
            events,
            exit,
            output_ended,
            failure,
            ended,
            ..
        } = self;
        writeln!(
            text,
            "salida {exit:?}, fin de flujo {output_ended}, fallo {failure:?}, cerrado {ended}\n\
             eventos {events:?}"
        )
        .unwrap();
        if let Some(control) = &self.control {
            // Lo último, para que el registro se pueda leer.
            const SHOWN: usize = 4096;
            for (name, bytes) in [
                ("Ha salido", control.output()),
                ("Se ha contestado", control.replied.lock().unwrap().clone()),
            ] {
                let last = &bytes[bytes.len().saturating_sub(SHOWN)..];
                writeln!(text, "{name} ({} bytes): {}", bytes.len(), show(last)).unwrap();
            }
            writeln!(text, "Se ha escrito {} veces", control.count("entrada")).unwrap();
        }
        text
    }

    pub fn absorb(&mut self, update: TermUpdate) {
        if let Some(frame) = update.frame {
            frame.validate().unwrap();
            self.screen.apply(frame).unwrap();
            self.screen.validate().unwrap();
            self.frames += 1;
        }
        self.events.extend(update.events);
        self.lost_events += update.lost_events;
        self.lost_replies += update.lost_replies;
        self.exit = self.exit.or(update.exit);
        self.output_ended |= update.output_ended;
        self.failure = self.failure.take().or(update.failure);
        self.ended |= update.ended;
    }

    /// Si no hay nada nuevo que contar ahora mismo.
    pub fn is_idle(&mut self) -> bool {
        let update = poll(pin!(self.updates.next()));
        if let Poll::Ready(Some(update)) = update {
            self.absorb(update);
            return false;
        }
        true
    }

    /// Espera una actualización.
    #[track_caller]
    pub fn step(&mut self, what: &str) {
        self.step_before(what, Instant::now() + LIMIT);
    }

    #[track_caller]
    fn step_before(&mut self, what: &str, deadline: Instant) {
        match wait_until(deadline, self.updates.next()) {
            Some(Some(update)) => self.absorb(update),
            Some(None) => panic!("ya no puede llegar {what}.\n{}", self.describe()),
            None => panic!("no llega {what}.\n{}", self.describe()),
        }
    }

    /// Mira el terminal hasta que `ready` sea verdad.
    #[track_caller]
    pub fn until(&mut self, what: &str, ready: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + LIMIT;
        while !ready(self) {
            self.step_before(what, deadline);
        }
    }

    #[track_caller]
    pub fn until_text(&mut self, text: &str) {
        self.until(&format!("«{}»", show(text.as_bytes())), |viewer| {
            viewer.text().contains(text)
        });
    }

    #[track_caller]
    pub fn until_exit(&mut self) -> ProgramExit {
        self.until("la salida del programa", |viewer| viewer.exit.is_some());
        self.exit.unwrap()
    }

    /// Mira hasta la última actualización, y comprueba que es la última.
    #[track_caller]
    pub fn until_ended(&mut self) {
        self.until("el cierre", |viewer| viewer.ended);
        assert_eq!(wait(self.updates.next()), None);
    }
}

/// Alguien que solo escucha un terminal. Un fotograma, o el título, hace fallar el test.
pub struct Listener {
    updates: InProcUpdates,
    /// Todo lo que le han contado, junto.
    pub heard: TermUpdate,
    /// Cuántas actualizaciones ha recibido.
    pub wakes: usize,
}

impl Listener {
    #[track_caller]
    pub fn attach(host: &InProcHost, id: TerminalId) -> Self {
        Self {
            updates: wait(host.listen(id)).unwrap(),
            heard: TermUpdate::default(),
            wakes: 0,
        }
    }

    #[track_caller]
    fn absorb(&mut self, update: TermUpdate) {
        let is_title = |event: &TermEvent| matches!(event, TermEvent::Title(_));
        assert_eq!(update.frame, None);
        assert!(!update.events.iter().any(is_title), "{update:?}");
        self.wakes += 1;
        let heard = &mut self.heard;
        heard.events.extend(update.events);
        heard.lost_events += update.lost_events;
        heard.lost_replies += update.lost_replies;
        heard.exit = heard.exit.or(update.exit);
        heard.output_ended |= update.output_ended;
        heard.failure = heard.failure.take().or(update.failure);
        heard.ended |= update.ended;
    }

    /// Si no hay nada nuevo que contar ahora mismo. Se queda esperándolo.
    #[track_caller]
    pub fn is_idle(&mut self) -> bool {
        let update = poll(pin!(self.updates.next()));
        if let Poll::Ready(Some(update)) = update {
            self.absorb(update);
            return false;
        }
        true
    }

    /// Escucha hasta que `ready` sea verdad.
    #[track_caller]
    pub fn until(&mut self, what: &str, ready: impl Fn(&TermUpdate) -> bool) {
        let deadline = Instant::now() + LIMIT;
        while !ready(&self.heard) {
            match wait_until(deadline, self.updates.next()) {
                Some(Some(update)) => self.absorb(update),
                Some(None) => panic!("ya no puede llegar {what}: {:?}", self.heard),
                None => panic!("no llega {what}: {:?}", self.heard),
            }
        }
    }

    /// Cierra el terminal y escucha hasta la última actualización.
    #[track_caller]
    pub fn close(&mut self, host: &InProcHost, id: TerminalId) {
        wait(host.close(id)).unwrap();
        self.until("el cierre", |heard| heard.ended);
        assert_eq!(wait(self.updates.next()), None);
    }
}

/// Espera a la vez a todos los de `futures`, que se empiezan en orden.
pub fn wait_all<T>(futures: Vec<impl Future<Output = T>>) -> Vec<T> {
    let mut futures: Vec<_> = futures.into_iter().map(|one| Box::pin(one)).collect();
    let mut done: Vec<Option<T>> = futures.iter().map(|_| None).collect();
    wait(std::future::poll_fn(|context| {
        for (future, done) in futures.iter_mut().zip(&mut done) {
            if done.is_none()
                && let Poll::Ready(value) = future.as_mut().poll(context)
            {
                *done = Some(value);
            }
        }
        if done.iter().all(Option::is_some) {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }));
    done.into_iter().map(Option::unwrap).collect()
}
