//! El núcleo con un anfitrión de mentira: lo que hay que forzar, porque con
//! programas de verdad pasaría una vez de cada mil.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::pin::pin;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use tg_sessions::Outside;
use tg_term::{
    OpenSpec, PasteId, Pasted, ProgramExit, Since, Submitted, TermUpdate, TerminalHost, Theme,
    Updates,
};
use tg_types::{GridSize, Surface, TerminalId, preset};
use tg_vt::{
    CellPixels, CellPos, ColorScheme, Frame, InputEvent, LineRange, Palette, Rgb, Scroll,
    TermEvent, TerminalColors, TextSpan,
};
use tokio::sync::{mpsc, watch};

use crate::engine::Patience;
use crate::{
    Command, CoreConfig, CoreHandle, Error, Event, Events, OpenTerminal, Request, Shell,
    WorktreesRoot,
};

mod agents;

/// Lo que se espera a algo que tiene que pasar.
const LIMIT: Duration = Duration::from_secs(30);

/// Lo que ha pasado por el anfitrión, y lo que el test quiere que haga.
struct Control {
    log: Mutex<Vec<String>>,
    /// Cuántas veces se puede abrir todavía. Lo demás no espera a nada.
    opens: watch::Sender<usize>,
    /// Si `set_theme` contesta.
    themes: watch::Sender<bool>,
    /// Lo que falla.
    failing: Mutex<Vec<&'static str>>,
    /// Si el anfitrión se puede soltar ya.
    droppable: (Mutex<bool>, Condvar),
    /// Lo que se le ha dado para abrir cada terminal que se ha abierto.
    specs: Mutex<Vec<OpenSpec>>,
    /// Por dónde se les cuenta algo a los que escuchan un terminal, por su número aquí.
    listeners: Mutex<BTreeMap<TerminalId, mpsc::UnboundedSender<TermUpdate>>>,
}

impl Default for Control {
    fn default() -> Self {
        Self {
            log: Mutex::default(),
            opens: watch::Sender::new(usize::MAX),
            themes: watch::Sender::new(true),
            failing: Mutex::default(),
            droppable: (Mutex::new(true), Condvar::new()),
            specs: Mutex::default(),
            listeners: Mutex::default(),
        }
    }
}

impl Control {
    fn note(&self, call: impl Into<String>) {
        self.log.lock().unwrap().push(call.into());
    }

    fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    /// Las llamadas que empiezan así.
    fn count(&self, start: &str) -> usize {
        let log = self.log();
        log.iter().filter(|call| call.starts_with(start)).count()
    }

    /// Espera a que se llame `count` veces a eso.
    #[track_caller]
    fn wait(&self, start: &str, count: usize) {
        let begin = Instant::now();
        while self.count(start) < count {
            let log = self.log();
            assert!(begin.elapsed() < LIMIT, "falta «{start}» en {log:?}");
            thread::sleep(Duration::from_millis(1));
        }
    }

    /// Desde ahora eso falla.
    fn fail(&self, what: &'static str) {
        self.failing.lock().unwrap().push(what);
    }

    /// Y desde ahora, no.
    fn mend(&self, what: &str) {
        self.failing
            .lock()
            .unwrap()
            .retain(|failing| *failing != what);
    }

    fn is_failing(&self, what: &str) -> bool {
        self.failing.lock().unwrap().contains(&what)
    }

    /// Se cae ahí, si es lo que quiere el test.
    fn may_panic(&self, what: &str) {
        assert!(!self.is_failing(what), "a propósito: {what}");
    }

    /// Lo que contesta el anfitrión a eso.
    fn answer(&self, what: &str) -> tg_term::Result<()> {
        if self.is_failing(what) {
            return Err(tg_term::Error::new(what, "no quiere"));
        }
        Ok(())
    }

    /// Les cuenta eso a los que escuchan ese terminal.
    fn tell(&self, id: TerminalId, update: TermUpdate) {
        if let Some(listener) = self.listeners.lock().unwrap().get(&id) {
            let _ = listener.send(update);
        }
    }

    fn let_drop(&self, value: bool) {
        *self.droppable.0.lock().unwrap() = value;
        self.droppable.1.notify_all();
    }
}

/// Un anfitrión sin nada dentro.
struct Fake {
    control: Arc<Control>,
    last_id: AtomicU64,
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.control.note("cerrando");
        let (droppable, changed) = &self.control.droppable;
        let guard = droppable.lock().unwrap();
        drop(changed.wait_while(guard, |droppable| !*droppable).unwrap());
        self.control.note("cerrado");
    }
}

/// Apunta que algo se ha soltado.
struct NoteDrop(Arc<Control>, &'static str);

impl Drop for NoteDrop {
    fn drop(&mut self) {
        self.0.note(self.1);
    }
}

/// Lo que se recibe de un terminal.
enum Feed {
    /// Quien lo mira tiene siempre algo nuevo.
    Endless(NoteDrop, usize),
    /// Quien lo escucha, lo que diga el test ([`Control::tell`]).
    Told(mpsc::UnboundedReceiver<TermUpdate>),
}

impl Updates for Feed {
    async fn next(&mut self) -> Option<TermUpdate> {
        let (note, count) = match self {
            Self::Endless(note, count) => (note, count),
            Self::Told(updates) => return updates.recv().await,
        };
        note.0.note("siguiente");
        *count += 1;
        Some(TermUpdate {
            events: vec![TermEvent::Title(count.to_string())],
            ..TermUpdate::default()
        })
    }
}

impl TerminalHost for Fake {
    type Updates = Feed;

    async fn open(&self, spec: OpenSpec) -> tg_term::Result<TerminalId> {
        let cols = spec.spawn.size.cols();
        let background = spec.theme.colors.background.r;
        self.control.note(format!("abre {cols} con {background}"));
        let unwanted = NoteDrop(Arc::clone(&self.control), "se deja de abrir");
        let mut opens = self.control.opens.subscribe();
        opens.wait_for(|&left| left > 0).await.unwrap();
        self.control.opens.send_modify(|left| *left -= 1);
        std::mem::forget(unwanted);
        if cols == 13 {
            return Err(tg_term::Error::new("abrir term-99", "no quiere"));
        }
        // Que no coincida con el de fuera.
        let id = self.last_id.fetch_add(1, Ordering::Relaxed) + 100;
        self.control.note(format!("abierto {cols}"));
        self.control.specs.lock().unwrap().push(spec);
        Ok(TerminalId::new(id))
    }

    async fn attach(&self, _: TerminalId) -> tg_term::Result<(Frame, Feed)> {
        self.control.answer("mirar")?;
        let updates = NoteDrop(Arc::clone(&self.control), "deja de mirar");
        Ok((Frame::blank(size(2)), Feed::Endless(updates, 0)))
    }

    async fn listen(&self, id: TerminalId) -> tg_term::Result<Feed> {
        self.control.answer("escuchar")?;
        let (listener, updates) = mpsc::unbounded_channel();
        self.control.listeners.lock().unwrap().insert(id, listener);
        Ok(Feed::Told(updates))
    }

    async fn input(&self, id: TerminalId, event: InputEvent) -> tg_term::Result<()> {
        let text = match event {
            InputEvent::Paste(text) => text,
            // Los agentes salen a la primera, si salen.
            InputEvent::Key(_) => {
                self.control.note("tecla");
                if !self.control.is_failing("salir") {
                    self.control.tell(id, agents::exited());
                }
                return Ok(());
            }
            other => panic!("{other:?}"),
        };
        self.control.note(format!("escribe {text}"));
        let doing = format!("escribir en {id}");
        match text.as_str() {
            "lleno" => Err(tg_term::Error::new(doing, "no cabe")),
            "muerto" => Err(tg_term::Error::closed(doing, "falló su hilo")),
            _ => Ok(()),
        }
    }

    async fn paste_framed(
        &self,
        _: TerminalId,
        _: Vec<String>,
        _: String,
    ) -> tg_term::Result<Pasted> {
        panic!("no se pide")
    }

    async fn since(&self, _: TerminalId, _: PasteId) -> tg_term::Result<Since> {
        panic!("no se pide")
    }

    async fn submit(&self, _: TerminalId, _: PasteId) -> tg_term::Result<Submitted> {
        panic!("no se pide")
    }

    async fn mark_typed(&self, _: TerminalId) -> tg_term::Result<()> {
        panic!("no se pide")
    }

    async fn scroll(&self, _: TerminalId, to: Scroll) -> tg_term::Result<()> {
        self.control.note(format!("mueve {to:?}"));
        self.control.answer("mover")
    }

    async fn resize(&self, _: TerminalId, size: GridSize, px: CellPixels) -> tg_term::Result<()> {
        let (cols, width) = (size.cols(), px.width());
        self.control.note(format!("tamaño {cols}, celda {width}"));
        Ok(())
    }

    async fn set_theme(&self, theme: Theme) -> tg_term::Result<()> {
        let background = theme.colors.background.r;
        self.control.note(format!("tema {background}"));
        let mut themes = self.control.themes.subscribe();
        themes.wait_for(|&answers| answers).await.unwrap();
        self.control.answer("cambiar el tema")
    }

    async fn scrollback_text(&self, _: TerminalId, _: LineRange) -> tg_term::Result<String> {
        panic!("no se pide")
    }

    async fn text(&self, _: TerminalId, span: TextSpan) -> tg_term::Result<String> {
        let text = format!("de {} a {}", span.from.line, span.to.line);
        self.control.note(format!("lee {text}"));
        self.control.answer("leer")?;
        Ok(text)
    }

    async fn close(&self, id: TerminalId) -> tg_term::Result<()> {
        self.control.note("cierra");
        self.control.answer("cerrar")?;
        if !self.control.is_failing("morir") {
            let ended = TermUpdate {
                ended: true,
                ..TermUpdate::default()
            };
            self.control.tell(id, ended);
        }
        Ok(())
    }
}

fn size(cols: u16) -> GridSize {
    GridSize::new(cols, 1).unwrap()
}

fn theme(background: u8) -> Theme {
    let gray = Rgb::new(background, background, background);
    Theme {
        scheme: ColorScheme::Dark,
        colors: TerminalColors {
            foreground: gray,
            background: gray,
            cursor: gray,
            palette: Palette::xterm([gray; 16]),
        },
    }
}

/// Una configuración en la que no hay nada: ninguna de estas carpetas existe.
fn config() -> CoreConfig {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let name = format!("tg-core-nada-{}-{number}", std::process::id());
    let nowhere = std::env::temp_dir().join(name);
    CoreConfig {
        conpty_dir: nowhere.clone(),
        settings_file: nowhere.join("settings.toml"),
        layouts_dir: nowhere.join("layouts"),
        recordings_dir: nowhere.join("recordings"),
        sessions_dir: nowhere.join("sessions"),
        worktrees_root: WorktreesRoot::UnlessSet(nowhere.join("wt")),
        env: Vec::new(),
        theme: theme(1),
    }
}

/// Los plazos, con esa paciencia con los terminales y toda con lo demás.
fn patience(terminal: Duration) -> Patience {
    Patience {
        terminal,
        agents: LIMIT,
    }
}

/// Para los tests que no hablan de las sesiones.
fn no_outside(_: tg_agent::EnvVars) -> Arc<dyn Outside> {
    panic!("nadie ha preguntado por las sesiones")
}

/// Un núcleo con el anfitrión de mentira, y quien lo mira.
struct Bench {
    core: Option<CoreHandle>,
    events: Events,
    control: Arc<Control>,
}

impl Bench {
    fn new() -> Self {
        Self::with_patience(LIMIT)
    }

    fn with_patience(terminal: Duration) -> Self {
        let control = Arc::new(Control::default());
        let host = Fake {
            control: Arc::clone(&control),
            last_id: AtomicU64::new(0),
        };
        let patience = patience(terminal);
        let core = CoreHandle::start_with(config(), patience, move |_| Ok(host), no_outside);
        let core = core.unwrap();
        let mut events = core.subscribe();
        let first = next(&mut events);
        assert!(matches!(first, Some(Event::Settings(_))), "{first:?}");
        Self {
            core: Some(core),
            events,
            control,
        }
    }

    fn core(&self) -> &CoreHandle {
        self.core.as_ref().unwrap()
    }

    /// Otro que mira el mismo núcleo, desde ahora.
    fn late(&self) -> Self {
        Self {
            core: None,
            events: self.core().subscribe(),
            control: Arc::clone(&self.control),
        }
    }

    /// Pide abrir uno de esas columnas.
    fn open(&self, cols: u16) -> TerminalId {
        let terminal = self.core().new_terminal_id();
        self.open_as(terminal, cols);
        terminal
    }

    fn open_as(&self, terminal: TerminalId, cols: u16) {
        self.core().send(Command::Open(OpenTerminal {
            terminal,
            size: size(cols),
            cell_px: cell_px(),
            cwd: Some(std::env::temp_dir()),
            shell: Some(Shell {
                name: "ninguno".to_owned(),
                program: PathBuf::from("ninguno"),
                args: Vec::new(),
                version: None,
            }),
        }));
    }

    fn paste(&self, terminal: TerminalId, text: &str) {
        self.core().send(Command::Input {
            terminal,
            event: InputEvent::Paste(text.to_owned()),
        });
    }

    fn scroll(&self, terminal: TerminalId, to: Scroll) {
        self.core().send(Command::Scroll { terminal, to });
    }

    /// Pide el texto de `from` a `to`, y da lo que se pide.
    fn read(&self, terminal: TerminalId, from: u64, to: u64) -> TextSpan {
        let span = TextSpan::new(CellPos::new(from, 0), CellPos::new(to, 3));
        self.core().send(Command::ReadText { terminal, span });
        span
    }

    /// Le da ese tamaño, con una celda de 10 píxeles menos que columnas.
    fn resize(&self, terminal: TerminalId, cols: u16) {
        self.core().send(Command::Resize {
            terminal,
            size: size(cols),
            cell_px: CellPixels::new(cols - 10, 16).unwrap(),
        });
    }

    /// El siguiente que no sea un cambio de un terminal. Como esos no se acaban, el
    /// plazo es para todos.
    #[track_caller]
    fn next(&mut self) -> Option<Event> {
        let start = Instant::now();
        loop {
            match next(&mut self.events) {
                Some(Event::Updated { .. }) => {
                    assert!(start.elapsed() < LIMIT, "solo llegan cambios");
                }
                other => return other,
            }
        }
    }

    #[track_caller]
    fn error(&mut self, request: Request, detail: &str, gone: bool) {
        let expected = Error {
            request,
            detail: detail.to_owned(),
            gone,
        };
        assert_eq!(self.next(), Some(Event::Error(expected)));
    }

    #[track_caller]
    fn opened(&mut self, expected: TerminalId) {
        let event = self.next();
        let Some(Event::Opened { terminal, .. }) = event else {
            panic!("{event:?}")
        };
        assert_eq!(terminal, expected);
    }
}

fn cell_px() -> CellPixels {
    CellPixels::new(8, 16).unwrap()
}

/// Espera al siguiente, como lo haría una interfaz: sin tokio.
#[track_caller]
fn next(events: &mut Events) -> Option<Event> {
    struct Unpark(Thread);
    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut next = pin!(events.next());
    let start = Instant::now();
    loop {
        if let Poll::Ready(event) = next.as_mut().poll(&mut context) {
            return event;
        }
        assert!(start.elapsed() < LIMIT, "no llega nada");
        thread::park_timeout(LIMIT);
    }
}

#[test]
fn se_puede_llevar_a_otro_hilo_y_compartir() {
    fn shared<T: Send + Sync>() {}
    fn sent<T: Send>() {}
    shared::<CoreHandle>();
    sent::<Events>();
    sent::<Command>();
    sent::<Event>();
}

/// Lo que no se lee no se pide: por mucho que tenga que contar un terminal, hay
/// uno por leer.
#[test]
fn el_freno_lo_pone_quien_lee() {
    let mut bench = Bench::new();
    let terminal = bench.open(80);
    // Una vuelta entera del hilo del núcleo.
    let around = |bench: &Bench, text: &str| {
        for turn in 0..5 {
            let text = format!("{text}-{turn}");
            bench.paste(terminal, &text);
            bench.control.wait(&format!("escribe {text}"), 1);
        }
    };
    around(&bench, "sin leer");
    assert_eq!(bench.control.count("siguiente"), 0);
    bench.opened(terminal);
    for read in 1..=3 {
        bench.control.wait("siguiente", read);
        around(&bench, &read.to_string());
        assert_eq!(bench.control.count("siguiente"), read);
        let update = next(&mut bench.events);
        let Some(Event::Updated { update, .. }) = update else {
            panic!("{update:?}")
        };
        assert_eq!(update.events, [TermEvent::Title(read.to_string())]);
    }
}

#[test]
fn las_ordenes_van_en_orden_tambien_las_que_llegan_al_abrir() {
    let mut bench = Bench::new();
    bench.control.opens.send_replace(0);
    let terminal = bench.open(80);
    bench.control.wait("abre", 1);
    bench.paste(terminal, "a");
    bench.resize(terminal, 81);
    bench.paste(terminal, "b");
    for cols in 82..90 {
        bench.resize(terminal, cols);
    }
    // Cada vuelta de la rueda cuenta: estas no se juntan.
    bench.scroll(terminal, Scroll::By(-3));
    bench.scroll(terminal, Scroll::By(-3));
    // Contesta con lo mismo que se le pidió, también si va del revés.
    let backwards = bench.read(terminal, 9, 2);
    bench.paste(terminal, "c");
    let close = Command::Close { terminal };
    bench.core().send(close.clone());
    bench.paste(terminal, "d");
    bench.resize(terminal, 90);
    bench.scroll(terminal, Scroll::Bottom);
    bench.read(terminal, 0, 1);
    bench.core().send(close.clone());
    // Todo eso ha llegado cuando contesta otra cosa.
    bench.core().send(Command::DetectShells);
    assert!(matches!(bench.next(), Some(Event::Shells(_))));
    bench.control.opens.send_replace(1);
    bench.opened(terminal);
    let read = Event::TextRead {
        terminal,
        span: backwards,
        text: "de 9 a 2".to_owned(),
    };
    assert_eq!(bench.next(), Some(read));
    bench.error(Request::Input(terminal), "ya está cerrado", true);
    bench.error(Request::Resize(terminal), "ya está cerrado", true);
    bench.error(Request::Scroll(terminal), "ya está cerrado", true);
    bench.error(Request::ReadText(terminal), "ya está cerrado", true);
    let mut log = bench.control.log();
    log.retain(|call| call != "siguiente");
    let expected = [
        "abre 80 con 1",
        "abierto 80",
        "escribe a",
        "tamaño 81, celda 71",
        "escribe b",
        "tamaño 89, celda 79",
        "mueve By(-3)",
        "mueve By(-3)",
        "lee de 9 a 2",
        "escribe c",
        "cierra",
    ];
    assert_eq!(log, expected);
    // Y desde ahora igual: cerrarlo otra vez no es un error.
    bench.core().send(close);
    bench.paste(terminal, "e");
    bench.error(Request::Input(terminal), "ya está cerrado", true);
}

#[test]
fn lo_que_no_se_puede_se_dice() {
    let mut bench = Bench::new();
    let failed = bench.open(13);
    bench.paste(failed, "a");
    bench.error(Request::Open(failed), "no quiere", true);
    bench.error(Request::Input(failed), "ya está cerrado", true);
    let unknown = TerminalId::new(77);
    bench.resize(unknown, 80);
    let detail = "no existe ningún terminal con ese número";
    bench.error(Request::Resize(unknown), detail, true);
    bench.core().send(Command::Close { terminal: unknown });
    bench.error(Request::Close(unknown), detail, true);
    let terminal = bench.open(80);
    bench.opened(terminal);
    bench.open_as(terminal, 80);
    let detail = "ya ha habido un terminal con ese número";
    bench.error(Request::Open(terminal), detail, false);
    // Un fallo suelto no lo cierra; que se haya caído, sí.
    bench.paste(terminal, "lleno");
    bench.error(Request::Input(terminal), "no cabe", false);
    bench.control.fail("mover");
    bench.scroll(terminal, Scroll::To(3));
    bench.error(Request::Scroll(terminal), "no quiere", false);
    let doing = Request::Scroll(terminal).to_string();
    assert_eq!(doing, format!("mover la pantalla de {terminal}"));
    bench.control.fail("leer");
    bench.read(terminal, 0, 1);
    bench.error(Request::ReadText(terminal), "no quiere", false);
    let doing = Request::ReadText(terminal).to_string();
    assert_eq!(doing, format!("leer el texto de {terminal}"));
    bench.paste(terminal, "muerto");
    bench.error(Request::Input(terminal), "falló su hilo", true);
    bench.paste(terminal, "a");
    bench.error(Request::Input(terminal), "ya está cerrado", true);
    assert_eq!(bench.control.count("escribe a"), 0);
    bench.control.fail("cambiar el tema");
    bench.core().send(Command::SetTheme(theme(2).into()));
    bench.error(Request::SetTheme, "no quiere", false);
    let terminal = bench.open(80);
    bench.opened(terminal);
    bench.control.fail("cerrar");
    bench.core().send(Command::Close { terminal });
    bench.error(Request::Close(terminal), "no quiere", true);
}

/// De uno cerrado se suelta todo al abrir otro, y aun así se sabe que existió.
#[test]
fn de_los_cerrados_queda_el_numero() {
    let mut bench = Bench::new();
    let terminal = bench.open(80);
    bench.opened(terminal);
    let close = Command::Close { terminal };
    bench.core().send(close.clone());
    bench.paste(terminal, "a");
    bench.error(Request::Input(terminal), "ya está cerrado", true);
    let other = bench.open(81);
    bench.opened(other);
    bench.core().send(close);
    bench.paste(terminal, "b");
    bench.error(Request::Input(terminal), "ya está cerrado", true);
    bench.open_as(terminal, 82);
    let detail = "ya ha habido un terminal con ese número";
    bench.error(Request::Open(terminal), detail, false);
}

#[test]
fn un_tema_que_llega_mientras_se_abre_no_se_pierde() {
    let mut bench = Bench::new();
    bench.control.opens.send_replace(0);
    let first = bench.open(80);
    bench.control.wait("abre 80 con 1", 1);
    bench.core().send(Command::SetTheme(theme(2).into()));
    bench.control.wait("tema 2", 1);
    // Al anfitrión le llegó antes de tener ese terminal: se lo dice otra vez.
    bench.control.opens.send_replace(1);
    bench.opened(first);
    bench.control.wait("tema 2", 2);
    // El siguiente nace con él, y no hace falta repetirlo.
    bench.control.opens.send_replace(1);
    let second = bench.open(81);
    bench.opened(second);
    bench.control.wait("abre 81 con 2", 1);
    assert_eq!(bench.control.count("tema"), 2);
}

#[test]
fn se_abre_de_uno_en_uno() {
    let mut bench = Bench::new();
    bench.control.opens.send_replace(0);
    let first = bench.open(80);
    bench.control.wait("abre 80", 1);
    let second = bench.open(81);
    bench.core().send(Command::DetectShells);
    assert!(matches!(bench.next(), Some(Event::Shells(_))));
    assert_eq!(bench.control.count("abre"), 1);
    bench.control.opens.send_replace(1);
    bench.opened(first);
    bench.control.wait("abre 81", 1);
    bench.control.opens.send_replace(1);
    bench.opened(second);
}

/// Uno que no contesta no para a los demás.
#[test]
fn a_un_terminal_atascado_no_se_le_espera_siempre() {
    let mut bench = Bench::with_patience(Duration::from_millis(50));
    bench.control.opens.send_replace(0);
    let stuck = bench.open(80);
    bench.control.wait("abre 80", 1);
    let other = bench.open(81);
    bench.control.wait("abre 81", 1);
    bench.control.themes.send_replace(false);
    bench.core().send(Command::SetTheme(theme(2).into()));
    bench.control.wait("tema 2", 1);
    bench.core().send(Command::SetTheme(theme(3).into()));
    bench.control.wait("tema 3", 1);
    // Y si al final se abre, se abre.
    bench.control.opens.send_replace(2);
    let mut opened = Vec::new();
    while opened.len() < 2 {
        match bench.next() {
            Some(Event::Opened { terminal, .. }) => opened.push(terminal),
            other => panic!("{other:?}"),
        }
    }
    opened.sort();
    assert_eq!(opened, [stuck, other]);
}

#[test]
fn quien_se_suscribe_tarde_recibe_lo_que_hay() {
    let mut bench = Bench::new();
    let (first, closed, second) = (bench.open(80), bench.open(81), bench.open(82));
    for _ in 0..3 {
        assert!(matches!(bench.next(), Some(Event::Opened { .. })));
    }
    bench.core().send(Command::Close { terminal: closed });
    bench.control.wait("cierra", 1);
    bench.paste(closed, "a");
    bench.error(Request::Input(closed), "ya está cerrado", true);
    let mut late = bench.late();
    assert!(matches!(late.next(), Some(Event::Settings(_))));
    let mut opened = Vec::new();
    while opened.len() < 2 {
        match late.next() {
            Some(Event::Opened { terminal, .. }) => opened.push(terminal),
            other => panic!("{other:?}"),
        }
    }
    opened.sort();
    assert_eq!(opened, [first, second]);
    // Un error les llega a los dos, y a quien ya no mira no se le guarda nada.
    bench.paste(first, "lleno");
    bench.error(Request::Input(first), "no cabe", false);
    late.error(Request::Input(first), "no cabe", false);
    drop(late);
    bench.control.wait("deja de mirar", 2);
    bench.paste(first, "sigue");
    bench.control.wait("escribe sigue", 1);
}

/// Una vista que recibe algo de un terminal ya lo conoce: a quien no tiene todavía
/// su pantalla no le llega el texto que pidió otro, ni los errores.
#[test]
fn la_pantalla_va_delante_de_los_errores_tambien_para_quien_llega_tarde() {
    let mut bench = Bench::new();
    bench.control.opens.send_replace(0);
    let terminal = bench.open(80);
    bench.control.wait("abre", 1);
    let span = bench.read(terminal, 0, 1);
    bench.paste(terminal, "lleno");
    let mut late = bench.late();
    // Para cuando conteste, lo que se escribe está en la cola del terminal, y
    // detrás, que alguien más mira.
    bench.core().send(Command::DetectShells);
    assert!(matches!(bench.next(), Some(Event::Shells(_))));
    bench.control.opens.send_replace(1);
    bench.opened(terminal);
    let read = Event::TextRead {
        terminal,
        span,
        text: "de 0 a 1".to_owned(),
    };
    assert_eq!(bench.next(), Some(read));
    bench.error(Request::Input(terminal), "no cabe", false);
    assert!(matches!(late.next(), Some(Event::Settings(_))));
    assert!(matches!(late.next(), Some(Event::Shells(_))));
    late.opened(terminal);
    // Desde ahí le llega todo.
    bench.paste(terminal, "lleno");
    bench.error(Request::Input(terminal), "no cabe", false);
    late.error(Request::Input(terminal), "no cabe", false);
}

/// Si a alguien no le puede llegar un terminal, se le dice a él, y los demás
/// siguen.
#[test]
fn quien_no_puede_mirar_un_terminal_lo_sabe() {
    let mut bench = Bench::new();
    let terminal = bench.open(80);
    bench.opened(terminal);
    bench.control.fail("mirar");
    let mut late = bench.late();
    assert!(matches!(late.next(), Some(Event::Settings(_))));
    late.error(Request::Watch(terminal), "no quiere", false);
    bench.core().send(Command::DetectShells);
    assert!(matches!(bench.next(), Some(Event::Shells(_))));
    bench.paste(terminal, "sigue");
    bench.control.wait("escribe sigue", 1);
}

#[test]
fn sin_anfitrion_se_dice_al_abrir_y_lo_demas_funciona() {
    let no_host = |_: &CoreConfig| Err::<Fake, _>("falta conpty.dll".to_owned());
    let start = CoreHandle::start_with(config(), patience(LIMIT), no_host, no_outside);
    let mut bench = Bench {
        core: Some(start.unwrap()),
        events: crate::mailbox::mailbox().1,
        control: Arc::default(),
    };
    bench.events = bench.core().subscribe();
    assert!(matches!(bench.next(), Some(Event::Settings(_))));
    let terminal = bench.open(80);
    bench.error(Request::Open(terminal), "falta conpty.dll", true);
    bench.core().send(Command::SetTheme(theme(2).into()));
    let surface = Surface::EditorFirst;
    bench.core().send(Command::LoadLayout { surface });
    let nothing = Event::LayoutLoaded {
        surface,
        layout: None,
    };
    assert_eq!(bench.next(), Some(nothing));
    bench.core = None;
    assert_eq!(bench.next(), Some(Event::Stopped));
}

/// Cerrar puede tardar, y quien lo pide no espera. El último evento sí.
#[test]
fn soltarlo_no_espera_y_el_ultimo_evento_llega_al_final() {
    let mut bench = Bench::new();
    let terminal = bench.open(80);
    bench.opened(terminal);
    bench.control.opens.send_replace(0);
    bench.open(81);
    bench.control.wait("abre 81", 1);
    bench.control.let_drop(false);
    // Vuelve, aunque el anfitrión esté parado cerrando.
    bench.core = None;
    bench.control.wait("cerrando", 1);
    // Lo que se estaba abriendo se deja, y antes de cerrar el anfitrión.
    let log = bench.control.log();
    let abandoned = log.iter().position(|call| call == "se deja de abrir");
    let closing = log.iter().position(|call| call == "cerrando");
    assert!(abandoned.unwrap() < closing.unwrap(), "{log:?}");
    while let Some(event) = bench.events.try_next() {
        assert!(matches!(event, Event::Updated { .. }), "{event:?}");
    }
    bench.control.let_drop(true);
    assert_eq!(bench.next(), Some(Event::Stopped));
    assert_eq!(bench.control.count("cerrado"), 1);
    assert_eq!(next(&mut bench.events), None);
}

#[test]
fn despues_de_parar_no_pasa_nada_y_quien_se_suscribe_lo_sabe() {
    let mut bench = Bench::new();
    bench.core().send(Command::Quit);
    assert_eq!(bench.next(), Some(Event::Stopped));
    bench.open(80);
    bench.core().send(Command::DetectShells);
    assert_eq!(bench.next(), None);
    let mut late = bench.core().subscribe();
    assert_eq!(next(&mut late), Some(Event::Stopped));
    assert_eq!(next(&mut late), None);
    assert_eq!(bench.control.count("abre"), 0);
}

/// Si el hilo del núcleo se cae, quien espera se entera.
#[test]
fn si_se_cae_el_hilo_tambien_llega_el_ultimo_evento() {
    let (go, wait) = std::sync::mpsc::channel::<()>();
    let new_host = move |_: &CoreConfig| -> Result<Fake, String> {
        let _ = wait.recv();
        panic!("lo pide el test")
    };
    let core = CoreHandle::start_with(config(), patience(LIMIT), new_host, no_outside);
    let mut events = core.unwrap().subscribe();
    drop(go);
    assert_eq!(next(&mut events), Some(Event::Stopped));
}

/// Qué superficie se veía: al arrancar se vuelve a ella. Y aparte, cuál eligió el usuario.
#[test]
fn se_recuerda_la_superficie_que_se_veia_y_la_que_se_eligio() {
    let config = config();
    let folder = config.layouts_dir.clone();
    let start = |config: &CoreConfig| {
        let host = Fake {
            control: Arc::default(),
            last_id: AtomicU64::new(0),
        };
        let config = config.clone();
        let core = CoreHandle::start_with(config, patience(LIMIT), move |_| Ok(host), no_outside);
        let core = core.unwrap();
        let mut events = core.subscribe();
        assert!(matches!(next(&mut events), Some(Event::Settings(_))));
        (core, events)
    };
    let loaded = |surface| Some(Event::SurfaceLoaded { surface });
    let chosen = |surface| Some(Event::MainSurfaceLoaded { surface });
    let (core, mut events) = start(&config);
    core.send(Command::LoadSurface);
    assert_eq!(next(&mut events), loaded(None));
    // Que se vea una no es que el usuario la haya elegido.
    core.send(Command::SaveSurface {
        surface: Surface::EditorFirst,
    });
    core.send(Command::LoadMainSurface);
    assert_eq!(next(&mut events), chosen(None));
    core.send(Command::SaveMainSurface {
        surface: Surface::TerminalFirst,
    });
    // Si se cambia y se cierra enseguida, también se guarda. De varias, la última.
    for surface in [Surface::EditorFirst, Surface::AgentsFirst] {
        core.send(Command::SaveSurface { surface });
    }
    drop(core);
    assert_eq!(next(&mut events), Some(Event::Stopped));

    let (core, mut events) = start(&config);
    core.send(Command::LoadSurface);
    assert_eq!(next(&mut events), loaded(Some(Surface::AgentsFirst)));
    core.send(Command::LoadMainSurface);
    assert_eq!(next(&mut events), chosen(Some(Surface::TerminalFirst)));
    // Lo que no se entiende se dice, y se puede guardar otra encima.
    std::fs::write(folder.join("surface.json"), "\"nueva\"").unwrap();
    core.send(Command::LoadSurface);
    let event = next(&mut events);
    let Some(Event::Error(error)) = event else {
        panic!("{event:?}")
    };
    assert_eq!(error.request, Request::LoadSurface);
    assert!(error.detail.contains("no vale"), "{error}");
    let surface = Surface::TerminalFirst;
    core.send(Command::SaveSurface { surface });
    core.send(Command::LoadSurface);
    assert_eq!(next(&mut events), loaded(Some(surface)));
    drop(core);
    assert_eq!(next(&mut events), Some(Event::Stopped));
    std::fs::remove_dir_all(folder.parent().unwrap()).unwrap();
}

#[test]
fn una_disposicion_que_no_se_puede_guardar_se_dice() {
    let mut config = config();
    // Donde iría la carpeta hay un archivo.
    let file = config.layouts_dir.with_file_name("");
    let file = file.with_extension("archivo");
    std::fs::write(&file, "").unwrap();
    config.layouts_dir = file.clone();
    let host = Fake {
        control: Arc::default(),
        last_id: AtomicU64::new(0),
    };
    let core = CoreHandle::start_with(config, patience(LIMIT), move |_| Ok(host), no_outside);
    let core = core.unwrap();
    let mut events = core.subscribe();
    next(&mut events);
    let surface = Surface::TerminalFirst;
    let layout = preset(surface);
    core.send(Command::SaveLayout { surface, layout });
    core.send(Command::SaveSurface { surface });
    core.send(Command::SaveMainSurface { surface });
    let answers = [(); 3].map(|()| next(&mut events));
    std::fs::remove_file(&file).unwrap();
    let requests = [
        Request::SaveLayout(surface),
        Request::SaveSurface,
        Request::SaveMainSurface,
    ];
    for (event, request) in answers.into_iter().zip(requests) {
        let Some(Event::Error(error)) = event else {
            panic!("{event:?}")
        };
        assert_eq!(error.request, request);
        assert!(!error.gone);
        assert!(
            error.detail.starts_with("no se puede escribir «"),
            "{error}"
        );
    }
}
