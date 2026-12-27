//! Una interfaz de mentira: lo que hará `tg-ui` con el núcleo, sin GPUI y sin
//! tokio, y las carpetas de un usuario que no existe.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::process::Command as Process;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use tg_core::{Command, CoreConfig, CoreHandle, Error, Event, Events, OpenTerminal, WorktreesRoot};
use tg_sessions::Sessions;
use tg_term::{ProgramExit, TermUpdate, Theme};
use tg_testkit::fake_agent::{self, LIFETIME_MS, Order, Report, Script, ScriptFile, reports};
use tg_types::{GridSize, TerminalId};
use tg_vt::{
    CellPixels, ColorScheme, Frame, InputEvent, Key, KeyAction, KeyEvent, Modifiers, Palette, Rgb,
    TermEvent, TerminalColors,
};

/// Lo que se espera a algo que tiene que pasar: largo, para que una máquina
/// cargada no haga fallar el test, y la mitad de lo que vive `fake-agent`, para
/// que uno que nadie mata no haga pasar un test por acabar solo.
pub const LIMIT: Duration = Duration::from_secs(60);
const _: () = assert!(LIMIT.as_millis() * 2 <= LIFETIME_MS as u128);

pub fn size(cols: u16, rows: u16) -> GridSize {
    GridSize::new(cols, rows).unwrap()
}

pub fn cell_px() -> CellPixels {
    CellPixels::new(8, 16).unwrap()
}

/// Un tema con ese gris de fondo.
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

/// Espera a que `ready` sea verdad.
#[track_caller]
pub fn wait_for(what: &str, ready: impl Fn() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(start.elapsed() < LIMIT, "no pasa en {LIMIT:?}: {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

/// La carpeta de un usuario que no existe: ahí van los ajustes, las
/// disposiciones y todo lo que escriba un programa. Se borra al soltarla.
pub struct Home(PathBuf);

impl Home {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        Self::new_in(&std::env::temp_dir(), &NEXT)
    }

    /// Una dentro de `folder`, con el primer número libre desde `next`. Puede quedar la de un
    /// proceso con este mismo identificador al que mataron, y no vale.
    pub fn new_in(folder: &Path, next: &AtomicU32) -> Self {
        let path = loop {
            let number = next.fetch_add(1, Ordering::Relaxed);
            let path = folder.join(format!("tg-core-{}-{number}", std::process::id()));
            match fs::create_dir(&path) {
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                made => {
                    made.unwrap();
                    break path;
                }
            }
        };
        // En macOS la temporal es un enlace, y un programa dice la de verdad.
        #[cfg(unix)]
        let path = path.canonicalize().unwrap();
        Self(path)
    }

    pub fn dir(&self) -> &Path {
        &self.0
    }

    pub fn settings_file(&self) -> PathBuf {
        self.config().settings_file
    }

    /// Los ajustes en los que el shell es `program`, con esos argumentos.
    pub fn write_shell(&self, program: &Path, args: &[&str], more: &str) {
        let program = program.to_str().unwrap();
        let text = format!("[shell]\nprogram = '{program}'\nargs = {args:?}\n{more}\n");
        fs::write(self.settings_file(), text).unwrap();
    }

    pub fn config(&self) -> CoreConfig {
        config_in(self.dir())
    }
}

/// El entorno entero que se le da a un núcleo que lo tiene todo en `dir`: del de
/// este proceso, solo lo que hace falta para que arranque un programa.
fn env_in(dir: &Path) -> Vec<(OsString, OsString)> {
    let mut env: Vec<(OsString, OsString)> = Vec::new();
    for name in ["SystemRoot", "ProgramFiles"] {
        env.extend(std::env::var_os(name).map(|value| (name.into(), value)));
    }
    let path = if cfg!(windows) {
        Path::new(&std::env::var_os("SystemRoot").unwrap()).join("System32")
    } else {
        "/usr/bin:/bin".into()
    };
    env.push(("PATH".into(), path.into()));
    for name in [
        "HOME",
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "TEMP",
        "TMP",
    ] {
        env.push((name.into(), dir.into()));
    }
    env
}

/// La configuración de un núcleo que lo tiene todo en `dir`. Dos con la misma son
/// la misma app, aunque estén en dos procesos.
pub fn config_in(dir: &Path) -> CoreConfig {
    // `crates/core/tg-core`.
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = here.ancestors().nth(3).unwrap();
    CoreConfig {
        conpty_dir: root.join("target/native/conpty-1.25.261109001"),
        settings_file: dir.join("settings.toml"),
        layouts_dir: dir.join("layouts"),
        recordings_dir: dir.join("recordings"),
        sessions_dir: dir.join("sessions"),
        worktrees_root: WorktreesRoot::UnlessSet(dir.join("wt")),
        env: env_in(dir),
        theme: theme(ColorScheme::Dark, 0x10),
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        // Windows no la deja borrar mientras quede en ella un programa, y el que
        // se acaba de cerrar puede tardar un instante.
        let start = Instant::now();
        while let Err(error) = fs::remove_dir_all(&self.0) {
            if start.elapsed() > LIMIT {
                assert!(thread::panicking(), "no se borra la carpeta: {error}");
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}

/// Lo que se sabe de un terminal.
#[derive(Default)]
pub struct Pane {
    pub screen: Option<Frame>,
    pub events: Vec<TermEvent>,
    /// Cuántos fotogramas han llegado, sin contar el primero.
    pub frames: usize,
    pub exit: Option<ProgramExit>,
    pub ended: bool,
}

impl Pane {
    /// El texto de la pantalla, sin los espacios del final de cada fila.
    pub fn text(&self) -> String {
        let rows = self.screen.iter().flat_map(|screen| &screen.rows);
        let rows: Vec<_> = rows.map(|row| row.text().trim_end().to_owned()).collect();
        rows.join("\r\n")
    }

    /// Los avisos de `fake-agent` que se ven en la pantalla.
    pub fn reports(&self) -> Vec<Report> {
        reports(self.text().as_bytes())
    }

    pub fn received(&self) -> Vec<u8> {
        let reports = self.reports().into_iter();
        let bytes = reports.filter_map(|report| match report {
            Report::Received(bytes) => Some(bytes),
            _ => None,
        });
        bytes.flatten().collect()
    }

    fn apply(&mut self, update: TermUpdate) {
        assert!(!self.ended, "llega algo después del último");
        assert_eq!(update.failure, None);
        if let Some(frame) = update.frame {
            let screen = self.screen.as_mut().expect("cambios antes de la pantalla");
            screen.apply(frame).unwrap();
            self.frames += 1;
        }
        self.events.extend(update.events);
        self.exit = self.exit.or(update.exit);
        self.ended = update.ended;
    }
}

/// Despierta al hilo que mira los eventos: lo que en la app hará GPUI con su
/// ejecutor.
struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// Lo siguiente que cuente el núcleo, o `None` si a esa hora no ha llegado nada.
pub fn next_event(events: &mut Events, deadline: Instant) -> Option<Option<Event>> {
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut next = pin!(events.next());
    loop {
        if let Poll::Ready(event) = next.as_mut().poll(&mut context) {
            return Some(event);
        }
        let left = deadline.checked_duration_since(Instant::now())?;
        thread::park_timeout(left);
    }
}

/// Una ventana: manda órdenes, lee los eventos y recuerda lo que le cuentan.
pub struct Window {
    /// `None` cuando ya se ha soltado.
    pub core: Option<CoreHandle>,
    pub events: Events,
    pub panes: HashMap<TerminalId, Pane>,
    pub errors: Vec<Error>,
    /// Lo que no es de un terminal ni un error, en orden.
    pub others: Vec<Event>,
    /// Cómo están las sesiones de agentes.
    pub sessions: Arc<Sessions>,
    /// Cómo han ido estando: todas las fotos que han llegado, y la última es esa.
    pub photos: Vec<Arc<Sessions>>,
    /// Las carpetas de los guiones. Se borran lo último.
    folders: Vec<ScriptFile>,
}

impl Window {
    pub fn open(config: CoreConfig) -> Self {
        let core = CoreHandle::start(config).unwrap();
        let events = core.subscribe();
        Self {
            core: Some(core),
            events,
            panes: HashMap::new(),
            errors: Vec::new(),
            others: Vec::new(),
            sessions: Arc::default(),
            photos: Vec::new(),
            folders: Vec::new(),
        }
    }

    pub fn send(&self, command: Command) {
        self.core.as_ref().unwrap().send(command);
    }

    /// Abre un terminal de 100 por 40 con lo que digan los ajustes.
    pub fn open_in(&self, cwd: Option<PathBuf>) -> TerminalId {
        let terminal = self.core.as_ref().unwrap().new_terminal_id();
        self.send(Command::Open(OpenTerminal {
            terminal,
            size: size(100, 40),
            cell_px: cell_px(),
            cwd,
            shell: None,
        }));
        terminal
    }

    /// Lanza `fake-agent` con ese guion. Los ajustes tienen que decir que el shell
    /// es él: ver [`agent_home`].
    pub fn run(&mut self, orders: impl Into<Vec<Order>>) -> TerminalId {
        let script = Script::from(orders).save_temp().unwrap();
        let terminal = self.open_in(Some(script.dir().to_owned()));
        self.folders.push(script);
        terminal
    }

    pub fn paste(&self, terminal: TerminalId, text: &str) {
        self.send(Command::Input {
            terminal,
            event: InputEvent::Paste(text.to_owned()),
        });
    }

    pub fn press_ctrl_c(&self, terminal: TerminalId) {
        self.press(terminal, Key::Char('c'), Modifiers::CTRL);
    }

    pub fn press(&self, terminal: TerminalId, key: Key, mods: Modifiers) {
        let unshifted = match key {
            Key::Char(letter) => Some(letter),
            _ => None,
        };
        let event = InputEvent::Key(KeyEvent {
            key,
            mods,
            consumed_mods: Modifiers::NONE,
            text: None,
            unshifted,
            action: KeyAction::Press,
            physical: None,
        });
        self.send(Command::Input { terminal, event });
    }

    pub fn pane(&self, terminal: TerminalId) -> &Pane {
        &self.panes[&terminal]
    }

    /// Apunta lo que cuenta un evento.
    pub fn apply(&mut self, event: Event) {
        match event {
            Event::Opened { terminal, screen } => {
                assert!(screen.full);
                screen.validate().unwrap();
                let pane = self.panes.entry(terminal).or_default();
                // El de una sesión, cada vez que se vuelve a enseñar. Y su foto va delante.
                let mut sessions = self.sessions.list.iter();
                let is_agent = sessions.any(|info| info.terminal == Some(terminal));
                let is_first = pane.screen.is_none();
                assert!(is_first || is_agent, "{terminal} se abre dos veces");
                pane.screen = Some(screen);
            }
            Event::Updated { terminal, update } => {
                let pane = self.panes.get_mut(&terminal);
                pane.expect("cambios de uno que no se ha abierto")
                    .apply(update);
            }
            Event::Error(error) => self.errors.push(error),
            Event::Sessions(sessions) => {
                self.photos.push(Arc::clone(&sessions));
                self.sessions = sessions;
            }
            other => self.others.push(other),
        }
    }

    /// Lee eventos hasta que pase `ready`.
    #[track_caller]
    pub fn until(&mut self, what: &str, ready: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + LIMIT;
        while !ready(self) {
            match next_event(&mut self.events, deadline) {
                Some(Some(event)) => self.apply(event),
                Some(None) => panic!("se paró el núcleo esperando {what}\n{}", self.seen()),
                None => panic!("no pasa en {LIMIT:?}: {what}\n{}", self.seen()),
            }
        }
    }

    fn seen(&self) -> String {
        let mut seen = format!("errores: {:?}\notros: {:?}", self.errors, self.others);
        seen += &format!("\nsesiones: {:#?}", self.sessions);
        for (terminal, pane) in &self.panes {
            let text = pane.text();
            seen += &format!("\n{terminal}, {:?}:\n{}", pane.exit, text.trim_end());
        }
        seen
    }

    /// Espera a que se vea ese texto en la pantalla.
    #[track_caller]
    pub fn until_text(&mut self, terminal: TerminalId, text: &str) {
        self.until(text, |window| {
            let pane = window.panes.get(&terminal);
            pane.is_some_and(|pane| pane.text().contains(text))
        });
    }

    /// Espera el primer aviso de `fake-agent` del que `pick` saque algo.
    #[track_caller]
    pub fn report<T>(
        &mut self,
        terminal: TerminalId,
        what: &str,
        pick: impl Fn(&Report) -> Option<T>,
    ) -> T {
        let find = |window: &Self| {
            let pane = window.panes.get(&terminal)?;
            pane.reports().iter().find_map(&pick)
        };
        self.until(what, |window| find(window).is_some());
        find(self).unwrap()
    }

    #[track_caller]
    pub fn pid(&mut self, terminal: TerminalId) -> u32 {
        self.report(terminal, "el número del programa", |report| match report {
            Report::Pid(pid) => Some(*pid),
            _ => None,
        })
    }

    /// Espera el último evento.
    #[track_caller]
    pub fn until_stopped(&mut self) {
        self.until("que se pare", |window| {
            window.others.last() == Some(&Event::Stopped)
        });
        assert_eq!(next_event(&mut self.events, Instant::now()), Some(None));
    }
}

/// Un usuario cuyo shell es `fake-agent`, con el guion que haya en la carpeta en
/// la que se abra.
pub fn agent_home() -> Home {
    let home = Home::new();
    let name = Script::default().save_temp().unwrap().name();
    home.write_shell(&fake_agent::path().unwrap(), &[name], "");
    home
}

/// Cómo se puede llamar un programa de los tests: `fake-agent`, con su nombre o con el del
/// agente del que hace, y el binario de `tests/sesiones/`, que hace de app.
const NAMES: [&str; 5] = ["fake-agent", "claude", "codex", "opencode", "sesiones"];

/// Si ese programa sigue vivo. Mira también el nombre, porque el sistema
/// puede haberle dado el número a otro.
pub fn is_alive(pid: u32) -> bool {
    #[cfg(windows)]
    let mut command = {
        let mut command = Process::new("tasklist");
        command.args(["/NH", "/FI", &format!("PID eq {pid}")]);
        command
    };
    #[cfg(unix)]
    let mut command = {
        let mut command = Process::new("ps");
        command.args(["-o", "stat=", "-o", "comm=", "-p", &pid.to_string()]);
        command
    };
    let output = command.output().unwrap();
    let line = String::from_utf8_lossy(&output.stdout);
    // En Unix, uno que ha acabado y que nadie ha recogido todavía sale con Z.
    !line.starts_with('Z') && NAMES.iter().any(|name| line.contains(name))
}

#[track_caller]
pub fn wait_gone(pid: u32) {
    wait_for(&format!("que acabe el programa {pid}"), || !is_alive(pid));
}

/// Mata ese programa, y solo ese.
#[track_caller]
pub fn kill(pid: u32) {
    assert!(try_kill(pid), "no se puede matar {pid}");
}

/// Lo mismo, y da si ha podido.
pub fn try_kill(pid: u32) -> bool {
    let (program, args) = if cfg!(windows) {
        ("taskkill", ["/F", "/PID"].as_slice())
    } else {
        ("kill", ["-9"].as_slice())
    };
    let mut command = Process::new(program);
    let done = command.args(args).arg(pid.to_string()).output();
    done.is_ok_and(|done| done.status.success())
}

#[track_caller]
pub fn assert_alive(pid: u32) {
    assert!(is_alive(pid), "{pid} ya no está");
}

/// Si alguien está ejecutando ese programa, que es una copia que se puede borrar.
pub fn is_used(program: &Path) -> bool {
    #[cfg(windows)]
    {
        // No se puede borrar mientras esté en marcha.
        fs::remove_file(program).is_err() && program.exists()
    }
    #[cfg(unix)]
    {
        let output = Process::new("ps")
            .args(["-ww", "-eo", "args="])
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).contains(program.to_str().unwrap())
    }
}
