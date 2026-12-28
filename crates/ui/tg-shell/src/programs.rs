//! La ventana de extremo a extremo, sin ventana: el núcleo de verdad, un pseudoterminal de
//! verdad y `fake-agent` de shell. Está aquí y no en `tests/` porque los eventos hay que
//! dárselos a mano a [`Shell`]: ver [`next_event`].

// Los sistemas en los que `tg-vt-ghostty` no está vacío.
#![cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64"),
))]

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as Process;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{
    AppContext as _, ClipboardItem, Context, Entity, Modifiers, MouseButton, MouseDownEvent,
    ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, Window, point, px,
};
use gpui_component::Root;
use tg_core::{Command, CoreConfig, CoreHandle, Error, Event, Events, Request};
use tg_testkit::fake_agent::{self, LIFETIME_MS, Order, Report, Script, reports};
use tg_types::{LayoutSpec, PanelId, PanelKind, PanelSpec, Surface};

use crate::palette::Palette;
use crate::testing::{LIMIT, core_config, keys, next_event, repeat, row, spec, tabs};
use crate::{Panels, Shell, TerminalPanel};

mod sessions;

/// La mitad de lo que vive `fake-agent`, para que uno que nadie mata no haga pasar un test
/// por acabar solo.
const _: () = assert!(LIMIT.as_millis() * 2 <= LIFETIME_MS as u128);

/// El guion que ejecuta el shell, en la carpeta en la que se abra.
const SCRIPT: &str = "guion.txt";

const ONE: PanelSpec = PanelSpec::new(PanelId::new(1), PanelKind::Terminal);
const TWO: PanelSpec = PanelSpec::new(PanelId::new(2), PanelKind::Terminal);

/// La carpeta de un usuario que no existe, cuyo shell es `fake-agent`. Se borra al soltarla.
struct Home(PathBuf);

impl Home {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("tg-shell-programas-{}-{number}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).unwrap();
        // En macOS la temporal es un enlace, y un programa dice la de verdad.
        #[cfg(unix)]
        let path = path.canonicalize().unwrap();
        let home = Self(path);
        home.write_settings("");
        home
    }

    /// El shell, que siempre es el mismo, y lo que se ponga detrás.
    fn write_settings(&self, more: &str) {
        let program = fake_agent::path().unwrap();
        let program = program.to_str().unwrap();
        let text = format!("[shell]\nprogram = '{program}'\nargs = ['{SCRIPT}']\n{more}\n");
        fs::write(self.0.join("settings.toml"), text).unwrap();
    }

    /// Lo que hará el próximo que se abra en `folder`, que se crea si no está.
    fn script(&self, folder: &str, orders: impl Into<Vec<Order>>) -> PathBuf {
        let folder = self.0.join(folder);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(SCRIPT), Script::from(orders).to_string()).unwrap();
        folder
    }

    fn config(&self) -> CoreConfig {
        let mut env: Vec<(OsString, OsString)> = Vec::new();
        for name in ["SystemRoot", "ProgramFiles"] {
            env.extend(std::env::var_os(name).map(|value| (name.into(), value)));
        }
        let folders = [
            "HOME",
            "USERPROFILE",
            "APPDATA",
            "LOCALAPPDATA",
            "TEMP",
            "TMP",
        ];
        env.extend(folders.map(|name| (name.into(), self.0.clone().into())));
        // `crates/ui/tg-shell`.
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(3);
        CoreConfig {
            conpty_dir: (root.unwrap()).join("target/native/conpty-1.25.261109001"),
            env,
            ..core_config(&self.0)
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

/// Una ventana con su núcleo.
struct Bench<'a> {
    shell: Entity<Shell>,
    core: Arc<CoreHandle>,
    events: Events,
    cx: &'a mut VisualTestContext,
    /// Lo último, para que un test que falla no deje programas en marcha.
    _stop: Stop,
}

/// Para el núcleo al soltarlo.
struct Stop(Arc<CoreHandle>);

impl Drop for Stop {
    fn drop(&mut self) {
        self.0.send(Command::Quit);
    }
}

impl<'a> Bench<'a> {
    /// Con `layout` en la primera superficie. Vuelve cuando se ven las tres.
    fn open(cx: &'a mut TestAppContext, home: &Home, layout: LayoutSpec) -> Self {
        Self::open_with(cx, home.config(), layout)
    }

    fn open_with(cx: &'a mut TestAppContext, config: CoreConfig, layout: LayoutSpec) -> Self {
        cx.update(tg_ui::init);
        let core = Arc::new(CoreHandle::start(config).unwrap());
        let events = core.subscribe();
        core.send(Command::SaveLayout {
            surface: Surface::TerminalFirst,
            layout: layout.clone(),
        });
        // Dentro de la raíz del kit, como en la app: los atajos de la vista cuelgan de ella.
        let (root, cx) = cx.add_window_view(|window, cx| {
            let factory = TerminalPanel::factory(Arc::clone(&core));
            let panels = Panels::new().with(PanelKind::Terminal, factory);
            let sender = Arc::clone(&core);
            let send = move |command| sender.send(command);
            let surface = Surface::TerminalFirst;
            let shell = cx.new(|cx| Shell::with_sender(send, surface, panels, window, cx));
            Root::new(shell, window, cx)
        });
        let shell = root.read_with(cx, |root, _| root.view().clone());
        let shell = shell.downcast().expect("es la que se ha puesto");
        let mut bench = Self {
            shell,
            _stop: Stop(Arc::clone(&core)),
            core,
            events,
            cx,
        };
        bench.wait("la disposición", |bench| {
            bench.update(|shell, _, _| shell.current() == Some(&layout))
        });
        bench
    }

    fn update<R>(
        &mut self,
        change: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) -> R,
    ) -> R {
        let shell = self.shell.clone();
        let result =
            (self.cx).update(|window, cx| shell.update(cx, |shell, cx| change(shell, window, cx)));
        self.cx.run_until_parked();
        result
    }

    /// Le da a la ventana lo que cuente el núcleo hasta que `ready` sea verdad.
    #[track_caller]
    fn wait(&mut self, what: &str, mut ready: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + LIMIT;
        while !ready(self) {
            let Some(event) = next_event(&mut self.events, deadline) else {
                panic!("no pasa en {LIMIT:?}: {what}. {}", self.screens());
            };
            let event = event.expect("el núcleo se ha parado");
            self.update(|shell, window, cx| shell.on_event(event, window, cx));
        }
    }

    /// Lo que se ve en todos los paneles, para cuando algo falla.
    fn screens(&mut self) -> String {
        let mut panels = self.panels();
        panels.retain(|panel| panel.kind != PanelKind::Agents);
        let screens = panels.iter().map(|panel| {
            let (ended, title) = (self.ended(*panel), self.raw_title(*panel));
            let (text, says) = (self.text(*panel), self.read(*panel, TerminalPanel::says));
            format!("{panel:?} ({ended:?}, {says:?}, {title:?}):\n{text}\n")
        });
        let screens: String = screens.collect();
        let notices = self.update(|shell, _, _| shell.notice_texts());
        format!("{notices:?}\n{screens}")
    }

    fn release(&mut self, key: &'static str) {
        let keystroke = gpui::Keystroke::parse(key).unwrap();
        self.cx.simulate_event(gpui::KeyUpEvent { keystroke });
        self.cx.run_until_parked();
    }

    fn press(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.cx.run_until_parked();
    }

    /// Abre la paleta, y suelta la tecla: en Linux, la misma letra sin soltarla sería una
    /// repetición.
    fn open_palette(&mut self) -> Entity<Palette> {
        self.press(&keys("palette.open"));
        self.release("p");
        let open = self.update(|shell, _, _| shell.open_palette());
        open.expect("no se ha abierto")
    }

    /// Tres clics en medio de la ventana: selecciona una línea.
    fn select_line(&mut self) {
        let at = self.cx.update(|window, _| window.bounds().size / 2.);
        let position = gpui::point(at.width, at.height);
        (self.cx).simulate_mouse_move(position, None, Modifiers::none());
        self.cx.simulate_event(MouseDownEvent {
            position,
            button: MouseButton::Left,
            click_count: 3,
            ..MouseDownEvent::default()
        });
        (self.cx).simulate_mouse_up(position, MouseButton::Left, Modifiers::none());
        self.cx.run_until_parked();
    }

    fn clipboard(&mut self) -> Option<String> {
        self.cx.read_from_clipboard()?.text()
    }

    fn set_clipboard(&mut self, text: &str) {
        let item = ClipboardItem::new_string(text.to_owned());
        self.cx.write_to_clipboard(item);
    }

    /// Pasan `count` fotogramas.
    fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.pass(Duration::from_millis(16));
            (self.cx).update(|window, cx| window.simulate_next_frame(cx));
            self.cx.run_until_parked();
        }
    }

    /// El tiempo de la ventana, que en estos tests solo pasa a mano.
    fn pass(&mut self, time: Duration) {
        self.cx.executor().advance_clock(time);
        self.cx.run_until_parked();
    }

    fn panels(&mut self) -> Vec<PanelSpec> {
        self.update(|shell, _, _| shell.current().unwrap().panels().copied().collect())
    }

    fn read<R>(&mut self, panel: PanelSpec, read: impl FnOnce(&TerminalPanel) -> R) -> R {
        self.update(|shell, _, cx| {
            let handle = shell.panels().get(panel).unwrap();
            read(handle.terminal().unwrap().read(cx))
        })
    }

    fn ended(&mut self, panel: PanelSpec) -> Option<String> {
        self.read(panel, TerminalPanel::end_text)
    }

    fn title(&mut self, panel: PanelSpec) -> String {
        self.update(|shell, _, cx| {
            let panel = shell.panels().get(panel).unwrap();
            panel.title(cx).to_string()
        })
    }

    /// El título que dice el terminal, tal cual.
    fn raw_title(&mut self, panel: PanelSpec) -> String {
        let shell = self.shell.clone();
        self.cx.read(|cx| {
            let handle = shell.read(cx).panels().get(panel).unwrap();
            let screen = handle.terminal().unwrap().read(cx).screen(cx);
            screen
                .map(|screen| screen.title.clone())
                .unwrap_or_default()
        })
    }

    /// Lo que se ve en un panel, sin los espacios del final de cada fila.
    fn text(&mut self, panel: PanelSpec) -> String {
        let shell = self.shell.clone();
        self.cx.read(|cx| {
            let handle = shell.read(cx).panels().get(panel).unwrap();
            let screen = handle.terminal().unwrap().read(cx).screen(cx);
            let rows = screen.iter().flat_map(|screen| &screen.rows);
            let rows: Vec<_> = rows.map(|row| row.text().trim_end().to_owned()).collect();
            rows.join("\r\n").trim_end().to_owned()
        })
    }

    /// Las líneas que quedan por debajo de lo que se ve.
    fn lines_below(&mut self, panel: PanelSpec) -> u64 {
        self.update(|shell, _, cx| {
            let handle = shell.panels().get(panel).unwrap();
            let screen = handle.terminal().unwrap().read(cx).screen(cx);
            screen.unwrap().lines_below()
        })
    }

    fn shown_layout(&mut self) -> LayoutSpec {
        self.update(|shell, _, _| shell.current().unwrap().clone())
    }

    /// Lo que mide la pantalla de un panel, en letras.
    fn size(&mut self, panel: PanelSpec) -> (u16, u16) {
        let shell = self.shell.clone();
        self.cx.read(|cx| {
            let handle = shell.read(cx).panels().get(panel).unwrap();
            let screen = handle.terminal().unwrap().read(cx).screen(cx);
            let size = screen.unwrap().size;
            (size.cols(), size.rows())
        })
    }

    fn reports(&mut self, panel: PanelSpec) -> Vec<Report> {
        reports(self.text(panel).as_bytes())
    }

    /// Los bytes que dice que le han llegado.
    fn received(&mut self, panel: PanelSpec) -> Vec<u8> {
        let reports = self.reports(panel).into_iter();
        let bytes = reports.filter_map(|report| match report {
            Report::Received(bytes) => Some(bytes),
            _ => None,
        });
        bytes.flatten().collect()
    }

    /// Los tamaños que ha dicho que tiene.
    fn sizes(&mut self, panel: PanelSpec) -> Vec<(u16, u16)> {
        let reports = self.reports(panel).into_iter();
        let sizes = reports.filter_map(|report| match report {
            Report::Size(size) => size,
            _ => None,
        });
        sizes.collect()
    }

    /// Espera a que diga quién es.
    #[track_caller]
    fn pid(&mut self, panel: PanelSpec) -> u32 {
        let mut pid = None;
        self.wait("que diga quién es", |bench| {
            pid = bench
                .reports(panel)
                .into_iter()
                .find_map(|report| match report {
                    Report::Pid(pid) => Some(pid),
                    _ => None,
                });
            pid.is_some()
        });
        pid.unwrap()
    }

    #[track_caller]
    fn wait_text(&mut self, panel: PanelSpec, text: &str) {
        self.wait(text, |bench| bench.text(panel).contains(text));
    }

    #[track_caller]
    fn wait_end(&mut self, panel: PanelSpec) -> String {
        self.wait("que acabe", |bench| bench.ended(panel).is_some());
        self.ended(panel).unwrap()
    }

    /// Cuántos terminales se han pedido hasta ahora, y uno más, que es el que se gasta en
    /// preguntarlo.
    fn next_terminal(&self) -> u64 {
        self.core.new_terminal_id().get()
    }

    /// Cierra la ventana y espera a que se pare el núcleo.
    fn quit(self) {
        let Self {
            shell,
            core,
            mut events,
            cx,
            ..
        } = self;
        drop(shell);
        cx.update(|window, _| window.remove_window());
        cx.run_until_parked();
        core.send(Command::Quit);
        let deadline = Instant::now() + LIMIT;
        while next_event(&mut events, deadline)
            .expect("no se para")
            .is_some()
        {}
    }
}

/// Cómo se llama un `fake-agent`, también cuando hace de agente.
const NAMES: [&str; 4] = ["fake-agent", "claude", "codex", "opencode"];

/// Si ese `fake-agent` sigue vivo. Mira también el nombre, porque el sistema puede haberle
/// dado el número a otro.
fn is_alive(pid: u32) -> bool {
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
fn wait_gone(pid: u32) {
    let start = Instant::now();
    while is_alive(pid) {
        assert!(start.elapsed() < LIMIT, "{pid} sigue vivo");
        thread::sleep(Duration::from_millis(5));
    }
}

/// Como dice un programa en qué carpeta está.
fn osc7(folder: &Path) -> Order {
    let path = folder.to_str().unwrap().replace('\\', "/");
    let path = path.trim_start_matches('/').replace(' ', "%20");
    Order::Osc7(format!("file://equipo/{path}").into_bytes())
}

/// Lee lo que se teclee hasta Intro.
///
/// La primera va delante de lo que espere el test antes de teclear. Hasta que el programa pone
/// el modo crudo, en Linux y en macOS el sistema le cambia el Intro por un salto de línea, y
/// este se quedaría esperando.
fn read_line() -> [Order; 2] {
    [Order::Raw, Order::Read(Some(b"\r".to_vec()))]
}

/// Nace con el tamaño que va a tener, lo que se teclea le llega, y lo que contesta se ve.
#[gpui::test]
fn abrir_y_escribir(cx: &mut TestAppContext) {
    let home = Home::new();
    let [raw, read] = read_line();
    home.script("", [raw, Order::Size, read, Order::Size, Order::Hang]);
    let mut bench = Bench::open(cx, &home, spec(tabs(0, [1])));
    bench.wait("que esté listo", |bench| !bench.sizes(ONE).is_empty());
    bench.cx.simulate_input("ls ñ");
    bench.press("enter");
    bench.wait("los dos tamaños", |bench| bench.sizes(ONE).len() == 2);
    assert_eq!(bench.received(ONE), "ls ñ\r".as_bytes());
    let size = bench.size(ONE);
    assert_eq!(bench.sizes(ONE), [size, size]);
    assert!(size.0 > 80 && size.1 > 24, "{size:?}");
    // Sin título suyo ni carpeta, el del shell.
    bench.pass(Duration::from_secs(1));
    assert_eq!(bench.title(ONE), "fake-agent");
    bench.quit();
}

/// La cuenta con la que se pide el terminal es la que hace luego su vista, también con las
/// letras de verdad y con una que no está instalada.
#[cfg(windows)]
#[gpui::test]
fn nace_con_su_tamano_con_cualquier_letra(cx: &mut TestAppContext) {
    let home = Home::new();
    let [raw, read] = read_line();
    home.script("", [Order::Pid, raw, read, Order::Size, Order::Hang]);
    let mut sizes = Vec::new();
    for family in ["Consolas", "Segoe UI", "Una que no existe"] {
        home.write_settings(&format!("[font]\nfamily = '{family}'"));
        // Con `true` da uno sin letras. Este no abre ninguna ventana.
        let text = gpui_platform::current_platform(false).text_system();
        let mut cx = TestAppContext::build_with_text_system(cx.dispatcher.clone(), None, text);
        let mut bench = Bench::open(&mut cx, &home, spec(tabs(0, [1])));
        assert!(!bench.read(ONE, TerminalPanel::is_open));
        let asked = bench.size(ONE);
        bench.pid(ONE);
        bench.pass(Duration::from_secs(1));
        bench.press("enter");
        bench.wait("que diga lo que mide", |bench| !bench.sizes(ONE).is_empty());
        assert_eq!(bench.sizes(ONE), [asked], "{family}");
        assert_eq!(bench.size(ONE), asked, "{family}");
        bench.quit();
        sizes.push(asked);
    }
    // No las tres con la misma letra.
    assert_ne!(sizes[0], sizes[1]);
}

/// Lo que se teclea antes de que el terminal esté abierto le llega igual.
///
/// El programa no pone el modo crudo, como un shell que está arrancando: si lo pusiera, el
/// Intro le llegaría de una forma o de otra según cuál de los dos fuera antes.
#[gpui::test]
fn lo_tecleado_al_abrir_no_se_pierde(cx: &mut TestAppContext) {
    let home = Home::new();
    home.script("", [Order::Read(Some(b"\n".to_vec())), Order::Hang]);
    let mut bench = Bench::open(cx, &home, spec(tabs(0, [1])));
    assert!(!bench.read(ONE, TerminalPanel::is_open));
    bench.cx.simulate_input("pronto");
    bench.press("enter");
    bench.wait("que lo lea", |bench| {
        bench.reports(ONE).contains(&Report::MarkerSeen)
    });
    let enter = if cfg!(windows) { "\r\n" } else { "\n" };
    assert_eq!(bench.received(ONE), format!("pronto{enter}").as_bytes());
    bench.quit();
}

/// Dividir abre otro en la misma carpeta, y los dos saben lo que miden ahora.
#[gpui::test]
fn dividir_en_la_misma_carpeta(cx: &mut TestAppContext) {
    let home = Home::new();
    let folder = home.script("con espacio", [Order::Cwd, Order::Size, Order::Hang]);
    home.script("", [osc7(&folder), Order::WatchSize(LIFETIME_MS)]);
    let mut bench = Bench::open(cx, &home, spec(tabs(0, [1])));
    bench.wait("que diga la carpeta", |bench| {
        bench.pass(Duration::from_secs(1));
        bench.title(ONE) == "con espacio" && !bench.sizes(ONE).is_empty()
    });
    let whole = bench.size(ONE);
    bench.press(&keys("panel.split_right"));
    let [_, new] = bench.panels()[..] else {
        panic!("no hay dos");
    };
    bench.wait("los dos tamaños", |bench| {
        let (told, size) = (bench.sizes(ONE), bench.size(ONE));
        told.len() > 1 && told.last() == Some(&size) && !bench.sizes(new).is_empty()
    });
    let (one, two) = (bench.size(ONE), bench.size(new));
    assert!(one.0 < whole.0 && one.1 == whole.1, "{one:?} de {whole:?}");
    assert_eq!(bench.sizes(ONE)[0], whole);
    assert_eq!(bench.sizes(new), [two]);
    let cwd = bench
        .reports(new)
        .into_iter()
        .find_map(|report| match report {
            Report::Cwd(path) => Some(String::from_utf8(path).unwrap()),
            _ => None,
        });
    assert_eq!(cwd.as_deref(), folder.to_str());
    bench.quit();
}

/// Al cambiar de superficie y volver, el programa y lo que se veía son los mismos.
#[gpui::test]
fn cambiar_de_superficie_y_volver(cx: &mut TestAppContext) {
    let home = Home::new();
    let [raw, read] = read_line();
    let hello = Order::Write("ñandú 日本\r\n".into());
    home.script("", [raw, Order::Pid, hello, read, Order::Hang]);
    let mut bench = Bench::open(cx, &home, spec(tabs(0, [1])));
    let pid = bench.pid(ONE);
    bench.wait_text(ONE, "日本");
    let before = bench.text(ONE);
    bench.press(&keys("layout.editor_first"));
    assert_eq!(bench.panels().len(), 3);
    bench.press(&keys("layout.agents_first"));
    bench.press(&keys("layout.terminal_first"));
    assert_eq!(bench.panels(), [ONE]);
    // Lo que se teclee después llega, así que ya ha repintado para el tamaño de vuelta.
    bench.cx.simulate_input("sigue");
    bench.press("enter");
    bench.wait("que lo lea", |bench| {
        bench.reports(ONE).contains(&Report::MarkerSeen)
    });
    let after = bench.text(ONE);
    assert!(after.starts_with(&before), "{before}\n---\n{after}");
    assert_eq!(bench.received(ONE), b"sigue\r");
    assert!(is_alive(pid));
    assert_eq!(bench.next_terminal(), 2);
    bench.quit();
}

/// Con código 0, el panel se va; con 3, se queda con lo último que se veía, y con Intro
/// empieza otro.
#[gpui::test]
fn acabar_con_0_y_con_3(cx: &mut TestAppContext) {
    let home = Home::new();
    let ends_with = |code| {
        let [raw, read] = read_line();
        let last = Order::Write("lo último\r\n".into());
        [raw, Order::Pid, read, last, Order::Exit(code)]
    };
    home.script("", ends_with(3));
    let layout = spec(row([(1, tabs(0, [1])), (1, tabs(0, [2]))]));
    let mut bench = Bench::open(cx, &home, layout);
    let first = bench.pid(ONE);
    bench.pid(TWO);
    bench.pass(Duration::from_secs(3));
    bench.press("enter");
    let text = "El programa ha acabado con el código 3. Intro lo vuelve a abrir";
    assert_eq!(bench.wait_end(ONE), text);
    // En Linux y macOS, lo último que escribe un programa puede llegar después de su final.
    bench.wait_text(ONE, "lo último");
    assert!(bench.text(ONE).ends_with("lo último"));
    assert_eq!(bench.panels(), [ONE, TWO]);

    home.script("", ends_with(0));
    bench.press("enter");
    assert_eq!(bench.ended(ONE), None);
    assert_ne!(bench.pid(ONE), first);
    bench.pass(Duration::from_secs(3));
    bench.press("enter");
    bench.wait("que se cierre", |bench| bench.panels() == [TWO]);
    bench.quit();
}

/// Un shell que se muere nada más nacer, con el código que sea, deja un panel parado y no
/// abre ningún otro.
#[gpui::test]
fn nacer_muerto(cx: &mut TestAppContext) {
    let home = Home::new();
    home.script("", [Order::Exit(0)]);
    let mut bench = Bench::open(cx, &home, spec(tabs(0, [1])));
    let text = "El programa ha acabado. Intro lo vuelve a abrir";
    assert_eq!(bench.wait_end(ONE), text);
    bench.pass(Duration::from_secs(10));
    assert_eq!(bench.panels(), [ONE]);
    assert_eq!(bench.ended(ONE).as_deref(), Some(text));
    assert_eq!(bench.next_terminal(), 2);

    // Tampoco al volver a abrirlo.
    home.script("", [Order::Die(1)]);
    bench.press("enter");
    let text = "El programa ha acabado con el código 1. Intro lo vuelve a abrir";
    assert_eq!(bench.wait_end(ONE), text);
    bench.pass(Duration::from_secs(10));
    assert_eq!(bench.next_terminal(), 4);
    bench.quit();
}

/// Un shell que no está deja el panel diciéndolo, y se abre en cuanto se arregla en los
/// ajustes.
#[gpui::test]
fn un_shell_que_no_esta(cx: &mut TestAppContext) {
    let home = Home::new();
    let good = fs::read(home.0.join("settings.toml")).unwrap();
    fs::write(
        home.0.join("settings.toml"),
        "[shell]\nprogram = 'no-hay-tal-shell'\n",
    )
    .unwrap();
    home.script("", [Order::Pid, Order::Hang]);
    let mut bench = Bench::open(cx, &home, spec(tabs(0, [1])));
    let text = bench.wait_end(ONE);
    assert!(
        text.starts_with("No se ha podido abrir el terminal: ") && text.contains("no-hay-tal"),
        "{text}"
    );
    fs::write(home.0.join("settings.toml"), good).unwrap();
    bench.wait("que se lean los ajustes", |bench| {
        bench.pass(Duration::from_secs(1));
        bench.title(ONE) == "fake-agent"
    });
    bench.press("enter");
    bench.pid(ONE);
    bench.quit();
}

/// Cerrar un panel mata su programa, y solo el suyo; cerrar la ventana, los demás.
#[gpui::test]
fn cerrar_mata_el_programa(cx: &mut TestAppContext) {
    let home = Home::new();
    home.script("", [Order::Pid, Order::Hang]);
    let layout = spec(row([(1, tabs(0, [1])), (1, tabs(0, [2]))]));
    let mut bench = Bench::open(cx, &home, layout);
    let [one, two] = [ONE, TWO].map(|panel| bench.pid(panel));
    bench.press(&keys("panel.close"));
    assert_eq!(bench.panels(), [TWO]);
    wait_gone(one);
    assert!(is_alive(two));
    // Sin pararse el núcleo: lo cierra la ventana.
    let Bench {
        shell,
        core,
        events,
        cx,
        ..
    } = bench;
    drop(shell);
    cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
    wait_gone(two);
    drop((core, events));
}

/// Un programa que llena la pantalla con la misma línea y lee dos veces hasta Intro.
fn same_lines() -> Vec<Order> {
    let [raw, read] = read_line();
    let lines = "una línea\r\n".repeat(200);
    vec![raw, Order::Write(lines.into()), read.clone(), read]
}

/// Lo que se selecciona con el ratón se copia y se pega con los atajos de serie, y a cada
/// panel le llega lo suyo.
#[gpui::test]
fn copiar_y_pegar(cx: &mut TestAppContext) {
    let home = Home::new();
    home.script("", same_lines());
    let layout = spec(tabs(1, [1, 2]));
    let mut bench = Bench::open(cx, &home, layout);
    bench.press(&keys("tab.previous"));
    for panel in [ONE, TWO] {
        bench.wait_text(panel, "una línea\r\nuna línea");
    }

    // Sin nada seleccionado no toca el portapapeles, ni le llega al programa.
    bench.set_clipboard("lo de antes");
    bench.press(&keys("terminal.copy"));
    bench.select_line();
    assert_eq!(bench.clipboard().as_deref(), Some("lo de antes"));
    bench.press(&keys("terminal.copy"));
    bench.wait("que se copie", |bench| {
        bench.clipboard().as_deref() == Some("una línea")
    });

    // En el otro panel.
    bench.press(&keys("tab.next"));
    bench.press(&keys("terminal.paste"));
    bench.press("enter");
    bench.wait("que lo lea", |bench| {
        bench.reports(TWO).contains(&Report::MarkerSeen)
    });
    assert_eq!(bench.received(TWO), "una línea\r".as_bytes());
    assert_eq!(bench.received(ONE), b"");
    bench.quit();
}

/// La barra de un terminal se puede coger aunque tenga otro panel a la derecha: por donde se
/// arrastra el borde de los dos, que está por encima, no la tapa.
#[gpui::test]
fn la_barra_se_coge_junto_al_borde(cx: &mut TestAppContext) {
    let home = Home::new();
    home.script("", same_lines());
    let layout = spec(row([(1, tabs(0, [1])), (1, tabs(0, [2]))]));
    let mut bench = Bench::open(cx, &home, layout);
    bench.wait_text(ONE, "una línea\r\nuna línea");
    let window = bench.cx.update(|window, _| window.viewport_size());
    // El tirador mide 6 px y acaba a 4 del borde, que está en medio de la ventana.
    for (inside, is_bar) in [(9., true), (5., true), (2., false)] {
        let before = bench.shown_layout();
        let at =
            |x: f32, part: f32| gpui::point(window.width / 2. - gpui::px(x), window.height * part);
        let (button, none) = (MouseButton::Left, Modifiers::none());
        (bench.cx).simulate_mouse_move(at(inside, 0.98), None, none);
        (bench.cx).simulate_mouse_down(at(inside, 0.98), button, none);
        for part in [0.8, 0.6, 0.5] {
            // Torcido, como con la mano: si es el borde, se mueve.
            let x = inside + (0.98 - part) * 100.;
            bench.cx.simulate_mouse_move(at(x, part), button, none);
        }
        bench.cx.simulate_mouse_up(at(48., 0.5), button, none);
        bench.cx.run_until_parked();
        if is_bar {
            bench.wait("que suba", |bench| bench.lines_below(ONE) > 0);
            bench.press("enter");
            bench.wait("que baje", |bench| bench.lines_below(ONE) == 0);
        }
        assert_eq!(bench.shown_layout() == before, is_bar, "a {inside} px");
    }
    bench.quit();
}

/// Si falla la lectura, la vista deja de esperarla: lo que llegue después no se copia.
#[gpui::test]
fn una_copia_que_falla(cx: &mut TestAppContext) {
    let home = Home::new();
    home.script("", same_lines());
    let mut bench = Bench::open(cx, &home, spec(tabs(0, [1])));
    bench.wait_text(ONE, "una línea\r\nuna línea");
    bench.set_clipboard("lo de antes");
    bench.select_line();
    bench.press(&keys("terminal.copy"));
    let terminal = bench.read(ONE, TerminalPanel::terminal).unwrap();
    let error = Event::Error(Error {
        request: Request::ReadText(terminal),
        detail: "se ha parado".to_owned(),
        gone: false,
    });
    bench.update(|shell, window, cx| shell.on_event(error, window, cx));
    let deadline = Instant::now() + LIMIT;
    loop {
        let event = next_event(&mut bench.events, deadline).expect("no contesta");
        let event = event.expect("el núcleo se ha parado");
        let is_text = matches!(event, Event::TextRead { .. });
        bench.update(|shell, window, cx| shell.on_event(event, window, cx));
        if is_text {
            break;
        }
    }
    assert_eq!(bench.clipboard().as_deref(), Some("lo de antes"));
    bench.quit();
}

/// Ctrl+C copia si hay algo seleccionado, y si no, interrumpe. Con `false` en los ajustes,
/// interrumpe siempre: quitar un atajo quita también los que pone la vista.
#[cfg(not(target_os = "macos"))]
#[gpui::test]
fn ctrl_c_copia_o_interrumpe(cx: &mut TestAppContext) {
    let home = Home::new();
    home.script("", same_lines());
    let mut bench = Bench::open(cx, &home, spec(tabs(0, [1])));
    bench.wait_text(ONE, "una línea\r\nuna línea");
    bench.select_line();
    bench.press("ctrl-c");
    bench.wait("que se copie", |bench| {
        bench.clipboard().as_deref() == Some("una línea")
    });
    // En Linux, sin soltarla, la siguiente sería una repetición de la que ha copiado.
    bench.release("ctrl-c");
    bench.press("ctrl-c enter");
    bench.wait("lo primero", |bench| bench.received(ONE).ends_with(b"\r"));
    assert_eq!(bench.received(ONE), b"\x03\r");

    home.write_settings("[keybindings]\n\"ctrl+c\" = false");
    bench.wait("que se lean los atajos", |bench| {
        bench.update(|shell, _, _| shell.has_user_keys())
    });
    bench.set_clipboard("lo de antes");
    bench.select_line();
    bench.press("ctrl-c enter");
    bench.wait("lo segundo", |bench| {
        bench.received(ONE).ends_with(b"\x03\r\x03\r")
    });
    assert_eq!(bench.clipboard().as_deref(), Some("lo de antes"));
    bench.quit();
}

/// Con `false` en los ajustes, la tecla deja de ser de la app y le llega al programa, sin
/// reiniciar nada.
#[gpui::test]
fn un_atajo_quitado_le_llega_al_programa(cx: &mut TestAppContext) {
    let home = Home::new();
    let [raw, read] = read_line();
    home.script("", [raw, Order::Pid, read, Order::Hang]);
    let mut bench = Bench::open(cx, &home, spec(tabs(0, [1])));
    bench.pid(ONE);
    home.write_settings("[keybindings]\n\"ctrl+shift+t\" = false\n\"alt+n\" = \"terminal.new\"");
    bench.wait("que se lean los atajos", |bench| {
        bench.update(|shell, _, _| shell.has_user_keys())
    });
    bench.press("ctrl-shift-t enter");
    bench.wait("que lo lea", |bench| {
        bench.reports(ONE).contains(&Report::MarkerSeen)
    });
    // Con qué bytes depende del sistema.
    let received = bench.received(ONE);
    assert!(
        received.len() > 1 && received.ends_with(b"\r"),
        "{received:?}"
    );
    assert_eq!(bench.panels(), [ONE]);
    bench.press("alt-n");
    assert_eq!(bench.panels().len(), 2);
    bench.quit();
}

/// La tecla de una acción que no se repite no le llega a ningún programa: ni la primera vez,
/// al que tenía el foco, ni las repeticiones, al que se ha abierto.
#[gpui::test]
fn una_tecla_apretada_no_le_llega_al_programa(cx: &mut TestAppContext) {
    let home = Home::new();
    let [raw, read] = read_line();
    home.script("", [raw, Order::Pid, read, Order::Hang]);
    let mut bench = Bench::open(cx, &home, spec(tabs(0, [1])));
    bench.pid(ONE);
    let new = keys("terminal.new");
    bench.press(&new);
    let panels = bench.panels();
    let [ONE, other] = panels[..] else {
        panic!("{panels:?}");
    };
    bench.pid(other);
    for _ in 0..5 {
        (bench.cx).update(|window, cx| repeat(&new, window, cx));
    }
    for (panel, turn) in [(other, "tab.next"), (ONE, "")] {
        bench.press("enter");
        bench.wait("que lo lea", |bench| {
            bench.reports(panel).contains(&Report::MarkerSeen)
        });
        assert_eq!(bench.received(panel), b"\r", "{panel:?}");
        if !turn.is_empty() {
            bench.press(&keys(turn));
        }
    }
    assert_eq!(bench.panels(), panels);
    bench.quit();
}

/// La letra de los ajustes cambia también en los que ya están en marcha, y el programa se
/// entera de lo que mide ahora.
#[gpui::test]
fn la_letra_cambia_sin_reiniciar(cx: &mut TestAppContext) {
    let home = Home::new();
    home.script("", [Order::WatchSize(LIFETIME_MS)]);
    let mut bench = Bench::open(cx, &home, spec(tabs(0, [1])));
    bench.wait("que diga lo que mide", |bench| !bench.sizes(ONE).is_empty());
    let before = bench.size(ONE);
    // La vista espera un poco entre un tamaño y el siguiente.
    bench.pass(Duration::from_secs(1));
    home.write_settings("[font]\nsize = 28");
    bench.wait("que diga lo que mide ahora", |bench| {
        let told = bench.sizes(ONE).last().copied();
        told != Some(before) && told == Some(bench.size(ONE))
    });
    let after = bench.size(ONE);
    assert!(after.0.abs_diff(before.0 / 2) <= 1, "{before:?} {after:?}");
    bench.quit();
}

/// La disposición de fábrica, con los programas de antes en marcha.
#[gpui::test]
fn la_de_fabrica_no_mata_a_nadie(cx: &mut TestAppContext) {
    let home = Home::new();
    home.script("", [Order::Pid, Order::Hang]);
    let layout = spec(row([(1, tabs(0, [1])), (1, tabs(0, [2]))]));
    let mut bench = Bench::open(cx, &home, layout);
    let pids = [ONE, TWO].map(|panel| bench.pid(panel));
    bench.press(&keys("layout.reset"));
    let panels = bench.panels();
    let agents = panels.iter().find(|panel| panel.kind == PanelKind::Agents);
    assert!(agents.is_some(), "{panels:?}");
    assert!([ONE, TWO].iter().all(|panel| panels.contains(panel)));
    assert!(pids.into_iter().all(is_alive));
    assert_eq!(bench.next_terminal(), 3);
    bench.quit();
}

/// Un shell de verdad: `cmd`, sin lo que tenga puesto el usuario para que se ejecute al
/// abrirlo. No guarda historial.
#[cfg(windows)]
#[gpui::test]
fn un_shell_de_verdad(cx: &mut TestAppContext) {
    let home = Home::new();
    let system = std::env::var_os("SystemRoot").unwrap();
    let cmd = Path::new(&system).join(r"System32\cmd.exe");
    let text = format!("[shell]\nprogram = '{}'\nargs = ['/d']\n", cmd.display());
    fs::write(home.0.join("settings.toml"), text).unwrap();
    let mut bench = Bench::open(cx, &home, spec(tabs(0, [1])));
    bench
        .cx
        .simulate_input(&format!("\"{}\" /d /c echo listo", cmd.display()));
    bench.press("enter");
    bench.wait("que acabe el de dentro", |bench| {
        bench.text(ONE).lines().any(|line| line == "listo")
    });
    // Al acabar el de dentro, Windows pone de título la ruta del de fuera. En el CI, que
    // tiene permisos de administrador, lo dice delante.
    let path = cmd.to_str().unwrap().to_ascii_lowercase();
    bench.wait("el título", |bench| {
        let title = bench.raw_title(ONE);
        title.to_ascii_lowercase().ends_with(&path)
    });
    bench.pass(Duration::from_secs(1));
    assert_eq!(bench.title(ONE), "cmd");
    bench.cx.simulate_input("exit 3");
    bench.press("enter");
    let text = "El programa ha acabado con el código 3. Intro lo vuelve a abrir";
    assert_eq!(bench.wait_end(ONE), text);
    assert!(bench.text(ONE).ends_with("exit 3"));
    bench.quit();
}

/// Lo que se ve al empezar es lo que se guardó, y al abrir de nuevo la app, también.
#[gpui::test]
fn la_superficie_se_apunta(cx: &mut TestAppContext) {
    let home = Home::new();
    home.script("", [Order::Hang]);
    let mut bench = Bench::open(cx, &home, spec(tabs(0, [1])));
    bench.press(&keys("layout.agents_first"));
    bench.core.send(Command::LoadSurface);
    let deadline = Instant::now() + LIMIT;
    let surface = loop {
        let event = next_event(&mut bench.events, deadline).expect("no contesta");
        if let Some(Event::SurfaceLoaded { surface }) = event {
            break surface;
        }
    };
    assert_eq!(surface, Some(Surface::AgentsFirst));
    bench.quit();
}

/// Con un programa escribiendo sin parar debajo, se abre la paleta, se busca «dividir» y se
/// elige: el terminal nuevo tiene el foco, y ninguna de esas teclas le llega a nadie, tampoco
/// el Intro que se queda apretado. Mientras, la paleta no se pinta por lo que escribe el otro.
#[gpui::test]
fn la_paleta_con_un_programa_escribiendo(cx: &mut TestAppContext) {
    let home = Home::new();
    let [raw, read] = read_line();
    let mut orders = vec![raw.clone()];
    for line in 0..80 {
        orders.push(Order::Write(format!("línea {line}\r\n").into()));
        orders.push(Order::Sleep(5));
    }
    orders.extend([read.clone(), Order::Hang]);
    home.script("", orders);
    let mut bench = Bench::open(cx, &home, spec(tabs(0, [1])));
    bench.wait_text(ONE, "línea 1");
    home.script("", [raw, Order::Pid, read, Order::Hang]);

    let palette = bench.open_palette();
    // Que acabe de entrar.
    bench.frames(20);
    bench.wait_text(ONE, "línea 20");
    let renders = |bench: &mut Bench| bench.cx.read(|cx| palette.read(cx).renders());
    let before = renders(&mut bench);
    bench.wait_text(ONE, "línea 40");
    assert_eq!(renders(&mut bench), before);
    bench.cx.simulate_input("division der");
    assert_eq!(bench.cx.read(|cx| palette.read(cx).names()), [""; 0]);
    for _ in 0.."sion der".len() {
        bench.press("backspace");
    }
    // El foco no sale de ella.
    bench.press("tab shift-tab");
    bench.cx.simulate_input("dir derécha");
    let names = bench.cx.read(|cx| palette.read(cx).names());
    assert_eq!(names, ["panel.split_right"]);
    bench.press("enter");
    for _ in 0..5 {
        (bench.cx).update(|window, cx| repeat("enter", window, cx));
    }
    bench.release("enter");

    let panels = bench.panels();
    let [ONE, new] = panels[..] else {
        panic!("{panels:?}");
    };
    let focused = bench.update(|shell, window, cx| shell.focused_panel(window, cx));
    assert_eq!(focused, Some(new));
    bench.wait("que se abra", |bench| {
        bench.read(new, TerminalPanel::is_open)
    });
    // Que lea ya en modo crudo.
    bench.pid(new);
    bench.cx.simulate_input("para el nuevo");
    bench.press("enter");
    bench.release("enter");
    bench.wait("que lo lea", |bench| {
        bench.reports(new).contains(&Report::MarkerSeen)
    });
    assert_eq!(bench.received(new), b"para el nuevo\r");
    bench.press(&keys("panel.focus_left"));
    bench.press("enter");
    bench.wait("que acabe de escribir y lea", |bench| {
        bench.reports(ONE).contains(&Report::MarkerSeen)
    });
    assert_eq!(bench.received(ONE), b"\r");
    bench.quit();
}

/// Abrir la paleta no quita lo que hay seleccionado, y desde ella se copia y se pega en el
/// terminal que tenía el foco. Y la rueda no mueve lo de debajo mientras está abierta.
#[gpui::test]
fn copiar_y_pegar_desde_la_paleta(cx: &mut TestAppContext) {
    let home = Home::new();
    home.script("", same_lines());
    let mut bench = Bench::open(cx, &home, spec(tabs(0, [1])));
    bench.wait_text(ONE, "una línea\r\nuna línea");
    let choose = |bench: &mut Bench, name: &str| {
        bench.open_palette();
        bench.cx.simulate_input(name);
        bench.press("enter");
        bench.release("enter");
    };
    bench.set_clipboard("lo de antes");
    bench.select_line();
    // Se abre y se cierra sin elegir nada, y sigue seleccionado.
    bench.open_palette();
    bench.press("escape");
    bench.release("escape");
    choose(&mut bench, "copiar");
    bench.wait("que se copie", |bench| {
        bench.clipboard().as_deref() == Some("una línea")
    });

    choose(&mut bench, "pegar");
    bench.press("enter");
    bench.wait("que lo lea", |bench| {
        bench.reports(ONE).contains(&Report::MarkerSeen)
    });
    assert_eq!(bench.received(ONE), "una línea\r".as_bytes());

    // Ya no escribe nada más. Si las tres primeras le llegaran, subiría cuatro.
    let wheel = |bench: &mut Bench, lines: f32| {
        bench.cx.simulate_event(ScrollEvent {
            // Al lado de la paleta, no encima.
            position: point(px(40.), px(900.)),
            delta: ScrollDelta::Lines(point(0., lines)),
            ..ScrollEvent::default()
        });
    };
    bench.open_palette();
    wheel(&mut bench, 3.);
    bench.press("escape");
    bench.release("escape");
    wheel(&mut bench, 1.);
    bench.wait("que suba", |bench| bench.lines_below(ONE) > 0);
    assert_eq!(bench.lines_below(ONE), 1);
    bench.quit();
}

/// Mientras un panel entra o se va, a los programas les llega un cambio de tamaño por gesto y
/// no uno por fotograma. El del que se cierra muere sin esperar a que se deje de ver.
#[gpui::test]
fn entrar_y_salir_es_un_cambio_de_tamano(cx: &mut TestAppContext) {
    let home = Home::new();
    home.script("", [Order::Pid, Order::WatchSize(LIFETIME_MS)]);
    let mut bench = Bench::open(cx, &home, spec(tabs(0, [1])));
    bench.pid(ONE);
    bench.wait("que diga lo que mide", |bench| !bench.sizes(ONE).is_empty());
    let whole = bench.size(ONE);
    bench.press(&keys("panel.split_right"));
    let new = bench.panels()[1];
    // Con los eventos en medio, como en una ventana de verdad.
    for _ in 0..30 {
        bench.frames(1);
    }
    let pid = bench.pid(new);
    let told = |bench: &mut Bench, panel| {
        let (told, size) = (bench.sizes(panel), bench.size(panel));
        told.last() == Some(&size)
    };
    bench.wait("los dos tamaños", |bench| {
        bench.size(ONE) != whole && told(bench, ONE) && told(bench, new)
    });
    let half = bench.size(ONE);
    assert_eq!(bench.sizes(ONE), [whole, half]);
    assert_eq!(bench.sizes(new), [bench.size(new)]);

    bench.press(&keys("panel.close"));
    assert_eq!(bench.panels(), [ONE]);
    // Todavía se ve irse.
    wait_gone(pid);
    bench.frames(30);
    bench.wait("el tamaño de antes", |bench| {
        bench.size(ONE) == whole && told(bench, ONE)
    });
    assert_eq!(bench.sizes(ONE), [whole, half, whole]);
    assert_eq!(bench.update(|shell, _, _| shell.notice_texts()), [""; 0]);
    bench.quit();
}
