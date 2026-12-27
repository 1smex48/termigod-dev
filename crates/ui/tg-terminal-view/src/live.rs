//! La vista con el núcleo de verdad y un programa dentro, sin ventana: lo que hará
//! `tg-shell`, y las carpetas de un usuario que no existe.

#![cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64"),
))]

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use gpui::{OperatingSystem, TestAppContext};
use tg_core::{
    Command, CoreConfig, CoreHandle, Event, Events, OpenTerminal, ProgramExit, Request,
    WorktreesRoot,
};
use tg_vt::{CellPixels, ColorScheme, GridSize};

use crate::TerminalView;
use crate::testing::{Bench, Fonts, set_os, settings};

/// Lo que se espera a algo que tiene que pasar: largo, para que una máquina cargada no
/// haga fallar el test, y la mitad de lo que vive `fake-agent`.
pub const LIMIT: Duration = Duration::from_secs(60);

/// La carpeta de un usuario que no existe. Se borra al soltarla.
pub struct Home(PathBuf);

impl Home {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("tg-terminal-view-{}-{number}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    #[cfg(windows)]
    pub fn dir(&self) -> &Path {
        &self.0
    }

    /// Con ese programa de shell y, del entorno de este proceso, solo lo que hace falta
    /// para que arranque uno.
    pub fn config(&self, program: &Path, args: &[&str]) -> CoreConfig {
        let program = program.to_str().unwrap();
        let text = format!("[shell]\nprogram = '{program}'\nargs = {args:?}\n");
        let settings_file = self.0.join("settings.toml");
        fs::write(&settings_file, text).unwrap();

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
            env.push((name.into(), self.0.clone().into()));
        }

        // `crates/ui/tg-terminal-view`.
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let root = here.ancestors().nth(3).unwrap();
        CoreConfig {
            conpty_dir: root.join("target/native/conpty-1.25.261109001"),
            settings_file,
            layouts_dir: self.0.join("layouts"),
            recordings_dir: self.0.join("recordings"),
            sessions_dir: self.0.join("sessions"),
            worktrees_root: WorktreesRoot::Always(self.0.join("wt")),
            env,
            theme: tg_ui::Theme::for_scheme(ColorScheme::Dark).for_core(),
        }
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        // Windows no la deja borrar mientras quede en ella un programa, y el que se acaba
        // de cerrar puede tardar un instante.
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

/// Lo siguiente que cuente el núcleo, o `None` si a esa hora no ha llegado nada.
fn next(events: &mut Events, deadline: Instant) -> Option<Event> {
    struct Unpark(Thread);
    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut next = pin!(events.next());
    loop {
        if let Poll::Ready(event) = next.as_mut().poll(&mut context) {
            return Some(event.expect("el núcleo se ha parado"));
        }
        let left = deadline.checked_duration_since(Instant::now())?;
        thread::park_timeout(left);
    }
}

/// Una vista con un programa dentro.
pub struct Session {
    core: Arc<CoreHandle>,
    pub bench: Bench,
    events: Events,
    pub exit: Option<ProgramExit>,
    /// Si ya ha llegado todo lo que escribió. Puede ser después de `exit`.
    output_ended: bool,
}

impl Session {
    /// Lo lanza en esa carpeta, en una vista de ese tamaño con un teclado español.
    pub fn open(
        cx: &mut TestAppContext,
        config: CoreConfig,
        cwd: &Path,
        (cols, rows): (u16, u16),
    ) -> Self {
        // Las teclas del test son las de Windows, se ejecute donde se ejecute.
        set_os(cx, OperatingSystem::Windows);
        let core = Arc::new(CoreHandle::start(config).unwrap());
        let mut events = core.subscribe();
        let terminal = core.new_terminal_id();
        core.send(Command::Open(OpenTerminal {
            terminal,
            size: GridSize::new(cols, rows).unwrap(),
            cell_px: CellPixels::new(8, 17).unwrap(),
            cwd: Some(cwd.to_owned()),
            shell: None,
        }));
        let deadline = Instant::now() + LIMIT;
        let screen = loop {
            match next(&mut events, deadline) {
                Some(Event::Opened { screen, .. }) => break screen,
                Some(Event::Settings(_)) => {}
                other => panic!("no se abre: {other:?}"),
            }
        };
        let (fonts, room) = (Arc::new(Fonts::default()), Bench::room_for(cols, rows));
        let shared = Arc::clone(&core);
        let mut bench = Bench::open_view(cx, fonts, room, |window, cx| {
            TerminalView::new(terminal, screen, shared, &settings(), window, cx)
        });
        bench.use_spanish_keyboard();
        bench.settle(1.);
        Self {
            core,
            bench,
            events,
            exit: None,
            output_ended: false,
        }
    }

    /// Las filas de la pantalla, sin los espacios del final ni las vacías de abajo.
    pub fn rows(&mut self) -> Vec<String> {
        let mut rows = self.bench.view.read_with(&self.bench.cx, |view, _| {
            let rows = view.frame().rows.iter();
            rows.map(|row| row.text().trim_end().to_owned())
                .collect::<Vec<_>>()
        });
        while rows.last().is_some_and(String::is_empty) {
            rows.pop();
        }
        rows
    }

    /// Le pasa a la vista lo que cuenta el núcleo hasta que las últimas filas son esas.
    #[track_caller]
    pub fn until_rows(&mut self, last: &[&str]) {
        self.until(&format!("{last:?}"), |session| {
            let rows = session.rows();
            let start = rows.len().checked_sub(last.len());
            start.is_some_and(|start| rows[start..].iter().eq(last))
        });
    }

    /// Le pasa a la vista lo que cuenta el núcleo hasta que pase `ready`.
    #[track_caller]
    pub fn until(&mut self, what: &str, ready: impl Fn(&mut Self) -> bool) {
        let deadline = Instant::now() + LIMIT;
        while !ready(self) {
            match next(&mut self.events, deadline) {
                Some(Event::Updated { update, .. }) => {
                    assert_eq!(update.failure, None);
                    self.exit = self.exit.or(update.exit);
                    self.output_ended |= update.output_ended;
                    self.bench
                        .update(|view, cx| view.apply(update, cx))
                        .unwrap();
                }
                Some(Event::TextRead { span, text, .. }) => {
                    self.bench.update(|view, cx| view.text_read(span, text, cx));
                }
                Some(Event::Error(error)) if matches!(error.request, Request::ReadText(_)) => {
                    self.bench.update(|view, _| view.read_failed());
                }
                Some(Event::Settings(_)) => {}
                other => {
                    let rows = self.rows().join("\n");
                    panic!("no sale {what}, sino {other:?}:\n{rows}");
                }
            }
        }
    }

    /// Espera a que acabe el programa y a que se vea lo último que escribió.
    #[track_caller]
    pub fn until_ended(&mut self) {
        self.until("el final", |session| {
            session.exit.is_some() && session.output_ended
        });
    }

    /// Pulsa y suelta una tecla. Las teclas, como en [`Bench::press`].
    pub fn press(&mut self, keys: &str, typed: &str, gives: &[&str]) {
        self.bench.press(keys, typed, gives);
        self.bench.release(keys);
    }
}

impl Drop for Session {
    /// Si el test falla a medias, cierra el programa: con él dentro no se podría borrar
    /// su carpeta.
    fn drop(&mut self) {
        self.core.send(Command::Quit);
    }
}
