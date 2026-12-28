//! Las piezas, unidas: los archivos, el núcleo, la ventana y los registros.

use std::cell::Cell;
use std::path::Path;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui::{App, QuitMode};
use tg_core::{Command, CoreHandle};
use tg_ui::Theme;

use crate::alerts::{self, Alerts};
use crate::args::Options;
use crate::files::{self, Files, unusable};
use crate::perf::PerfLog;
use crate::session::{Ending, Session};
use crate::{console, crash, window};

/// Cómo empieza el mensaje de que no se ha podido abrir la app.
const NOT_STARTED: &str = "Termigod no ha podido arrancar.\n\n";

type Log = Option<Rc<PerfLog>>;
/// Si algo ha ido mal, y el programa tiene que decirlo al acabar.
type Failed = Rc<Cell<bool>>;

/// Abre la app y vuelve cuando se cierra. `start` es cuando empezó `main`.
pub(crate) fn run(options: &Options, start: Instant) -> ExitCode {
    // Antes que GPUI, que si no encuentra con qué pintar acaba el programa.
    let prepared = prepare(options, start);
    let exe = std::env::current_exe().ok();
    let failed = Failed::default();
    let application = tg_ui::application().with_quit_mode(QuitMode::Explicit);
    application.run({
        let failed = Rc::clone(&failed);
        move |cx| begin(prepared, exe.as_deref(), &failed, cx)
    });
    if failed.get() {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Enseña `text` en una ventana y vuelve cuando se cierra.
pub(crate) fn show(text: String) {
    let exe = std::env::current_exe().ok();
    tg_ui::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx| only_message(&text, exe.as_deref(), cx));
}

/// Lo que hace [`show`] en cuanto arranca GPUI.
fn only_message(text: &str, exe: Option<&Path>, cx: &mut App) {
    init(exe, None, cx);
    tell_or_quit(text, cx);
}

/// Enseña `text` en una ventana o, si no se puede, acaba: sin ninguna no lo cerraría nadie.
fn tell_or_quit(text: &str, cx: &mut App) {
    let opening = tg_ui::show_message(text, cx);
    cx.spawn(async move |cx| {
        if opening.await.is_err() {
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}

/// Lo que hace [`run`] en cuanto arranca GPUI.
fn begin(
    prepared: Result<(Files, Log), String>,
    exe: Option<&Path>,
    failed: &Failed,
    cx: &mut App,
) {
    let crashes = prepared.as_ref().ok().map(|(files, _)| &*files.crashes);
    init(exe, crashes, cx);
    let started = prepared.and_then(|(files, log)| launch(files, log, failed, cx));
    if let Err(error) = started {
        give_up(&format!("{NOT_STARTED}{error}"), failed, cx);
    }
}

/// Dice quién es la app y prepara la interfaz, con las letras que hay junto a `exe`, que es la ruta
/// del ejecutable. Si falta alguna, la app se ve con una del sistema, y se apunta en `crashes`.
fn init(exe: Option<&Path>, crashes: Option<&Path>, cx: &mut App) {
    alerts::identify(cx);
    let Some(exe) = exe else {
        // `prepare` se para por lo mismo, y es quien lo dice.
        return tg_ui::init(cx);
    };
    let problems = tg_ui::init_with_fonts(&files::fonts(exe), cx);
    if let Some(crashes) = crashes {
        crash::record_fonts(crashes, &problems);
    }
}

/// Lo que se puede hacer sin GPUI.
fn prepare(options: &Options, start: Instant) -> Result<(Files, Log), String> {
    let exe = std::env::current_exe()
        .map_err(|error| format!("no se sabe dónde está el programa: {error}"))?;
    let files = Files::find(options, &exe, std::env::vars_os().collect())?;
    crash::record_to(files.crashes.clone());
    let log = match &options.perf_log {
        Some(file) => Some(PerfLog::create(file, start).map_err(|error| unusable(file, &error))?),
        None => None,
    };
    Ok((files, log.map(Rc::new)))
}

fn launch(files: Files, log: Log, failed: &Failed, cx: &mut App) -> Result<(), String> {
    let mut config = files.core;
    config.theme = Theme::of(cx).for_core();
    let core = CoreHandle::start(config)
        .map_err(|error| format!("no se pudo arrancar el núcleo: {error}"))?;
    let core = Arc::new(core);
    let events = core.subscribe();
    tg_ui::observe_theme(cx, {
        let core = Arc::clone(&core);
        move |theme, _| core.send(Command::SetTheme(Box::new(theme.for_core())))
    })
    .detach();
    // Cuando se cierra la sesión de Windows, GPUI acaba sin cerrar antes la ventana, y da
    // 200 ms para despedirse. En el cierre normal, el núcleo ya se ha parado.
    cx.on_app_quit({
        let core = Arc::clone(&core);
        move |_| {
            let mut events = core.subscribe();
            core.send(Command::Quit);
            async move { while events.next().await.is_some() {} }
        }
    })
    .detach();

    let send = {
        let core = Arc::clone(&core);
        move |command| core.send(command)
    };
    let alerts = Alerts::start(cx);
    let open = {
        let (log, failed, alerts) = (log.clone(), Rc::clone(failed), alerts.clone());
        let give_up = move |error: String, cx: &mut App| {
            give_up(&format!("{NOT_STARTED}{error}"), &failed, cx);
        };
        move |scene, cx: &mut App| window::open(core, scene, &alerts, log, give_up, cx)
    };
    let end = {
        let failed = Rc::clone(failed);
        let crashes = files.crashes;
        move |ending, cx: &mut App| match ending {
            Ending::Closed => cx.quit(),
            Ending::CoreLost => {
                let text = format!(
                    "Termigod ha fallado y se va a cerrar. Los terminales ya no funcionan.\n\n\
                     Dónde ha sido está en «{}».",
                    crashes.display()
                );
                give_up(&text, &failed, cx);
            }
        }
    };
    let session = Session::start(send, open, end, log, cx);
    // Es la única suscripción de aquí: la ventana y la barra de sesiones tienen la suya, y cada una
    // cuesta otro juego de pantallas de todos los terminales.
    tg_ui::listen(events, cx, move |event, cx| {
        alerts.update(cx, |alerts, cx| alerts.on_event(&event, cx));
        session.update(cx, |session, cx| session.on_event(event, cx));
    })
    .detach();
    Ok(())
}

/// No se puede seguir: lo dice y, cuando se cierre el mensaje, acaba.
fn give_up(text: &str, failed: &Failed, cx: &mut App) {
    failed.set(true);
    console::complain(text);
    tell_or_quit(text, cx);
    cx.on_window_closed(|cx, _| cx.quit()).detach();
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::ffi::OsString;
    use std::path::PathBuf;
    use std::time::Duration;
    use std::{fs, panic, thread};

    use gpui::{
        KeyUpEvent, Keystroke, Modifiers, SystemNotification, SystemNotificationResponse,
        TestAppContext, VisualTestContext,
    };
    use gpui_component::ActiveTheme;
    use tg_core::session::{Access, AgentId, NewSession};
    use tg_core::{Event, SessionCommand};
    use tg_testkit::fake_agent::{Cast, Order, Role, Script, battery};
    use tg_vt::ColorScheme;

    use super::*;
    use crate::testing::{
        Folder, options, program_beside, user_files, wait_until, write_layout_file, write_settings,
    };

    #[test]
    fn un_fallo_se_apunta_sin_su_texto() {
        let folder = Folder::new("preparar");
        prepare(&options(folder.path()), Instant::now()).unwrap();
        let failing = thread::Builder::new()
            .name("el-que-falla".to_owned())
            .spawn(|| panic!("texto secreto"));
        assert!(failing.unwrap().join().is_err());
        // El de serie otra vez, para los demás tests de este proceso.
        drop(panic::take_hook());

        let crashes = fs::read_to_string(folder.path().join("crash.log")).unwrap();
        assert_eq!(crashes.lines().count(), 1, "{crashes}");
        assert!(crashes.contains(" thread=el-que-falla at=crates"));
        assert!(!crashes.contains("secreto"));
    }

    #[gpui::test]
    fn si_no_se_puede_seguir_se_dice_y_cuenta_como_fallo(cx: &mut TestAppContext) {
        cx.update(tg_ui::init);
        let failed = Failed::default();
        cx.update(|cx| give_up("algo", &failed, cx));
        assert!(failed.get());
        cx.run_until_parked();
        assert_eq!(cx.windows().len(), 1);
    }

    #[gpui::test]
    fn las_letras_son_las_que_hay_junto_al_ejecutable(cx: &mut TestAppContext) {
        type Start = fn(&Path, &Path, &mut App);
        let starts: [(&str, Start); 3] = [
            ("la preparación", |exe, crashes, cx| {
                init(Some(exe), Some(crashes), cx);
            }),
            ("la app", |exe, _, cx| {
                begin(Err("algo".to_owned()), Some(exe), &Failed::default(), cx);
            }),
            ("la ventana de los mensajes", |exe, _, cx| {
                only_message("algo", Some(exe), cx);
            }),
        ];
        let exe = program_beside("fonts").unwrap();
        let folder = Folder::new("junto");
        let crashes = folder.path().join("crash.log");
        for (name, start) in starts {
            // Cada vez con una aplicación nueva, que no recuerde las de antes.
            let cx = TestAppContext::build(cx.dispatcher.clone(), None);
            cx.update(|cx| start(&exe, &crashes, cx));
            // Que acabe de abrir lo que abra, antes de soltar la aplicación.
            cx.run_until_parked();
            cx.update(|cx| {
                let kit = cx.theme();
                let families = [&kit.font_family, &kit.mono_font_family];
                assert_eq!(families, ["IBM Plex Sans", "Lilex"], "{name}");
            });
        }
        assert!(!crashes.exists());
    }

    /// Si en `folder` hay un archivo que lleve `text`.
    fn is_written(folder: &Path, text: &str) -> bool {
        let files = fs::read_dir(folder).into_iter().flatten();
        files.flatten().any(|file| {
            fs::read(file.path()).is_ok_and(|bytes| {
                let mut windows = bytes.windows(text.len());
                windows.any(|part| part == text.as_bytes())
            })
        })
    }

    /// Espera a que se pare el núcleo de la app que escribe el registro `perf`.
    fn wait_stopped(perf: &Path, cx: &TestAppContext) {
        wait_until("que se pare el núcleo", cx, || {
            fs::read_to_string(perf).is_ok_and(|log| log.contains("mark name=stopped"))
        });
    }

    /// Borra la carpeta de una app que ya se ha cerrado. Windows no la deja borrar mientras quede
    /// en ella un programa, y al que se acaba de cerrar le puede faltar un instante.
    fn erase(home: &Path, cx: &TestAppContext) {
        wait_until("que se pueda borrar la carpeta", cx, || {
            fs::remove_dir_all(home).is_ok()
        });
    }

    /// Todo menos las ventanas de verdad: el núcleo, el par que `build.rs` deja junto al
    /// ejecutable y un programa en el terminal. Solo en los sistemas en los que
    /// `tg-vt-ghostty` no está vacío.
    #[cfg(any(
        all(windows, target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
        all(target_os = "macos", target_arch = "aarch64"),
    ))]
    #[gpui::test]
    fn arranca_abre_el_shell_y_al_cerrar_no_queda_nada(cx: &mut TestAppContext) {
        // El núcleo avisa desde otros hilos.
        cx.executor().allow_parking();
        let folder = Folder::new("entero");
        let home = folder.path();
        // Se graba para saber desde aquí qué ha escrito el programa.
        let settings = write_settings(home, "[recording]\nenabled = true\n");
        let surface = write_layout_file(home, "surface.json", "roto");

        let bare = home.join("termigod.exe");
        let files = user_files(home, []);
        let perf = home.join("perf.log");
        let log = PerfLog::create(&perf, Instant::now()).unwrap();
        let failed = Failed::default();
        let prepared = Ok((files, Some(Rc::new(log))));
        cx.update(|cx| begin(prepared, Some(&bare), &failed, cx));
        // Junto a ese ejecutable no hay letras: se sigue sin ellas y se apunta.
        let crashes = fs::read_to_string(home.join("crash.log")).unwrap();
        assert_eq!(crashes.lines().count(), 8, "{crashes}");
        for line in crashes.lines() {
            assert!(line.ends_with(".ttf problem=missing"), "{line}");
        }

        let recordings = home.join("recordings");
        wait_until("que arranque el programa", cx, || {
            is_written(&recordings, "en marcha")
        });
        // Lo que había apuntado no valía: se guarda la superficie que se ve.
        wait_until("que se aparte lo que no se entiende", cx, || {
            surface.with_extension("json.bak").is_file()
        });
        // El tema de los ajustes llega hasta el terminal, que lo apunta así en lo que graba.
        let theme = match cx.update(|cx| Theme::of(cx).scheme) {
            ColorScheme::Light => "dark",
            ColorScheme::Dark => "light",
        };
        let settings = format!("{settings}[appearance]\ntheme = '{theme}'\n");
        fs::write(home.join("settings.toml"), settings).unwrap();
        wait_until("que el terminal cambie de tema", cx, || {
            is_written(&recordings, r#"{"Theme":"#)
        });

        let windows = cx.windows();
        assert_eq!(windows.len(), 1);
        windows[0]
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
        wait_stopped(&perf, cx);
        assert!(!failed.get());
        assert_eq!(cx.windows(), []);
        erase(home, cx);
    }

    /// Lo que cuenta un agente que está en eso, con un mensaje suyo que no se puede enseñar.
    fn says(state: &str) -> Order {
        let (secret, base64) = (battery::SECRET, "U0VDUkVUTw==");
        let text = format!("state={state}:app={secret}:title={base64}:msg={base64}");
        Order::Osc7501(text.into())
    }

    /// Una sesión de cada uno de estos agentes que se quedó en marcha la vez anterior: se crean con
    /// el núcleo solo, y se cierra. Vuelve cuando no queda nada en marcha.
    fn leave_running(roles: [Role; 2], files: Files, cx: &TestAppContext) {
        let home = files.crashes.with_file_name("");
        let core = CoreHandle::start(files.core).unwrap();
        let events = RefCell::new(core.subscribe());
        let wait = |what: &str, is_it: &dyn Fn(Event) -> bool| {
            wait_until(what, cx, || {
                let mut events = events.borrow_mut();
                std::iter::from_fn(|| events.try_next()).any(is_it)
            });
        };
        core.send(Command::Session(SessionCommand::Load));
        wait("que las sesiones sean suyas", &|event| match event {
            Event::Sessions(photo) => photo.access == Access::Own,
            _ => false,
        });
        for role in roles {
            let folder = home.join(role.id());
            fs::create_dir(&folder).unwrap();
            core.send(Command::Session(SessionCommand::Create(NewSession {
                id: core.new_session_id(),
                agent: AgentId::new(role.id()).unwrap(),
                name: format!("Con {}", role.name()),
                folder,
                worktree: false,
                from: None,
            })));
        }
        wait("que arranquen y pidan permiso", &|event| match event {
            Event::Sessions(photo) => photo.waiting.len() == roles.len(),
            _ => false,
        });
        core.send(Command::Quit);
        wait("que se pare", &|event| event == Event::Stopped);
    }

    /// Con todo de verdad menos las ventanas y los avisos: se abre la app con dos sesiones que se
    /// quedaron en marcha, que se reanudan y piden permiso sin que nadie mire. Sale el aviso de cada
    /// una; al pulsar uno se va a su sesión, desde la barra se va a la otra, y lo que se teclea es
    /// para su agente.
    #[cfg(any(
        all(windows, target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
        all(target_os = "macos", target_arch = "aarch64"),
    ))]
    #[gpui::test]
    fn las_que_esperan_avisan_y_se_va_a_ellas(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let folder = Folder::new("avisan");
        let home = folder.path();
        write_settings(home, "");
        let cast = Cast::new().unwrap();
        let script = Script::from([
            Order::Remember,
            says("blocked:kind=permission"),
            Order::Prompt { deaf: false },
            says("done"),
            // Se queda ahí, y solo sale con Ctrl+C.
            Order::Prompt { deaf: true },
        ]);
        let roles = [Role::ClaudeCode, Role::Codex];
        for role in roles {
            cast.install(role, &script).unwrap();
        }
        leave_running(roles, user_files(home, cast.env()), cx);
        // Ya eligió su pantalla principal, o saldría el selector.
        write_layout_file(home, "main-surface.json", r#""terminal-first""#);

        let failed = Failed::default();
        let perf = home.join("perf.log");
        let log = PerfLog::create(&perf, Instant::now()).unwrap();
        let prepared = Ok((user_files(home, cast.env()), Some(Rc::new(log))));
        cx.update(|cx| begin(prepared, None, &failed, cx));
        wait_until("que salgan los dos avisos", cx, || {
            cx.shown_system_notifications().len() == 2
        });
        let shown = cx.shown_system_notifications();
        for role in roles {
            let name = role.name();
            let title = format!("Con {name}");
            let one = shown.iter().find(|one| *one.title == title).unwrap();
            // Y nada de lo que ha escrito el agente.
            let expected = SystemNotification {
                tag: one.tag.clone(),
                title: title.into(),
                body: format!("{name} · necesita respuesta. Espera permiso para hacer algo").into(),
                actions: Vec::new(),
            };
            assert_eq!(*one, expected);
        }

        let mut visual = VisualTestContext::from_window(cx.windows()[0], cx);
        visual.simulate_system_notification_response(SystemNotificationResponse {
            tag: shown[0].tag.clone(),
            action_id: None,
        });
        visual.run_until_parked();
        assert!(visual.update(|window, _| window.is_window_active()));
        assert_eq!(visual.delivered_system_notifications(), shown[1..]);
        // La barra sabe con cuál está, y su contador va a la siguiente. Escucha por su cuenta, y
        // puede no saber todavía que esperan las dos.
        let visual = RefCell::new(visual);
        wait_until("que se vaya a la otra desde la barra", cx, || {
            let mut visual = visual.borrow_mut();
            if let Some(counter) = visual.debug_bounds("waiting") {
                visual.simulate_click(counter.center(), Modifiers::none());
                visual.run_until_parked();
            }
            visual.delivered_system_notifications().is_empty()
        });

        // Con la ventana otra vez detrás, se contesta y acaba. Hasta que llega su pantalla no hay
        // a quién escribir.
        visual.borrow_mut().deactivate_window();
        wait_until("que le llegue y acabe", cx, || {
            visual.borrow_mut().simulate_keystrokes("enter");
            cx.shown_system_notifications().len() > 2
        });
        let done = &cx.shown_system_notifications()[2];
        assert_eq!(done.tag, shown[1].tag);
        assert!(done.body.ends_with(" · lista para revisar"), "{done:?}");

        let mut visual = visual.into_inner();
        visual.update(|window, _| window.remove_window());
        assert_eq!(cx.delivered_system_notifications(), []);
        wait_stopped(&perf, cx);
        assert!(!failed.get());
        // Cada una, dos veces: la de antes y la de ahora.
        for role in roles {
            assert_eq!(cast.launches(role).unwrap().len(), 2);
        }
        erase(home, cx);
    }

    /// Una app abierta, con todo de verdad menos las ventanas y los avisos.
    struct Opened {
        cx: TestAppContext,
        window: RefCell<VisualTestContext>,
        perf: PathBuf,
    }

    impl Opened {
        /// La de `home`, cuando se ve `selector` en su ventana. `perf` es el nombre de su registro.
        fn new(
            home: &Path,
            perf: &str,
            env: Env,
            selector: &'static str,
            cx: &TestAppContext,
        ) -> Self {
            // Una aplicación nueva, que no recuerde la de antes.
            let cx = TestAppContext::build(cx.dispatcher.clone(), None);
            cx.executor().allow_parking();
            let perf = home.join(perf);
            let log = PerfLog::create(&perf, Instant::now()).unwrap();
            let prepared = Ok((user_files(home, env), Some(Rc::new(log))));
            cx.update(|cx| begin(prepared, None, &Failed::default(), cx));
            wait_until("que se abra la ventana", &cx, || !cx.windows().is_empty());
            let window = VisualTestContext::from_window(cx.windows()[0], &cx);
            let window = RefCell::new(window);
            let opened = Self { cx, window, perf };
            opened.wait_for(selector);
            opened
        }

        fn sees(&self, selector: &'static str) -> bool {
            self.window.borrow_mut().debug_bounds(selector).is_some()
        }

        fn wait_for(&self, selector: &'static str) {
            wait_until(selector, &self.cx, || self.sees(selector));
        }

        fn click(&self, selector: &'static str) {
            let mut window = self.window.borrow_mut();
            let at = window.debug_bounds(selector).unwrap().center();
            window.simulate_click(at, Modifiers::none());
        }

        /// Pulsa y suelta Intro.
        fn enter(&self) {
            let mut window = self.window.borrow_mut();
            let keystroke = Keystroke::parse("enter").unwrap();
            window.simulate_keystrokes("enter");
            window.simulate_event(KeyUpEvent { keystroke });
        }

        /// La cierra, y vuelve cuando se para el núcleo.
        fn close(self) {
            let mut window = self.window.into_inner();
            window.update(|window, _| window.remove_window());
            wait_stopped(&self.perf, &self.cx);
        }
    }

    type Env = Vec<(&'static str, OsString)>;

    /// Quien viene del hito 1, con su disposición en el formato 1 y dos sesiones a medias: le sale
    /// el selector una sola vez, y mientras está delante no arranca nada. Al elegir conserva lo
    /// suyo.
    #[cfg(any(
        all(windows, target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
        all(target_os = "macos", target_arch = "aarch64"),
    ))]
    #[gpui::test]
    fn a_quien_viene_del_hito_1_le_sale_una_vez(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let folder = Folder::new("hito-1");
        let home = folder.path();
        // Se graba para saber desde aquí si ha arrancado el shell.
        write_settings(home, "[recording]\nenabled = true\n");
        let cast = Cast::new().unwrap();
        let roles = [Role::ClaudeCode, Role::Codex];
        for role in roles {
            let waits = [
                says("blocked:kind=permission"),
                Order::Prompt { deaf: true },
            ];
            let script = Script::from([[Order::Remember].as_slice(), &waits].concat());
            cast.install(role, &script).unwrap();
        }
        leave_running(roles, user_files(home, cast.env()), cx);
        let mine = concat!(
            r#"{"version":1,"root":{"split":{"axis":"horizontal","children":["#,
            r#"{"weight":18,"node":{"tabs":{"active":0,"panels":[{"id":3,"kind":"agents"}]}}},"#,
            r#"{"weight":52,"node":{"tabs":{"active":0,"panels":[{"id":1,"kind":"terminal"}]}}},"#,
            r#"{"weight":30,"node":{"tabs":{"active":0,"panels":[{"id":2,"kind":"editor"}]}}}]}}}"#
        );
        write_layout_file(home, "terminal-first.json", mine);
        write_layout_file(home, "surface.json", r#""terminal-first""#);
        let chosen = home.join("layouts").join("main-surface.json");
        let launches = || roles.map(|role| cast.launches(role).unwrap().len());
        let recordings = home.join("recordings");
        let shells = || fs::read_dir(&recordings).into_iter().flatten().count();

        let env = || cast.env().into_iter().collect::<Env>();
        let app = Opened::new(home, "primera.log", env(), "picker", cx);
        // Su dibujo es el de lo que tiene, con la zona del editor.
        assert!(app.sees("sketch-0-2") && !app.sees("sketch-1-2"));
        assert!(!app.sees("agents") && !app.sees("tab-1"));
        // Lo que se hubiera lanzado al abrir, ya estaría.
        thread::sleep(Duration::from_millis(300));
        app.cx.run_until_parked();
        assert_eq!((launches(), shells()), ([1, 1], 0));
        assert!(!chosen.exists());

        app.enter();
        assert!(!app.sees("picker"));
        for tab in ["tab-1", "tab-2", "tab-3"] {
            app.wait_for(tab);
        }
        wait_until("que se reanuden", &app.cx, || launches() == [2, 2]);
        wait_until("que arranque el shell", &app.cx, || {
            is_written(&recordings, "en marcha")
        });
        app.close();
        assert_eq!(shells(), 1);
        let chosen = fs::read_to_string(chosen).unwrap();
        assert_eq!(chosen.trim(), r#""terminal-first""#);

        let app = Opened::new(home, "segunda.log", env(), "tab-2", cx);
        assert!(!app.sees("picker"));
        wait_until("que se reanuden otra vez", &app.cx, || launches() == [3, 3]);
        app.close();
        let saved = fs::read_to_string(home.join("layouts").join("terminal-first.json"));
        assert_eq!(saved.unwrap(), mine);
        erase(home, cx);
    }

    /// Quien abre la app por primera vez: si la cierra sin elegir le vuelve a salir, y no se ha
    /// hecho nada. Al elegir los agentes, van delante, y la próxima vez también.
    #[cfg(any(
        all(windows, target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
        all(target_os = "macos", target_arch = "aarch64"),
    ))]
    #[gpui::test]
    fn sin_elegir_vuelve_a_salir(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let folder = Folder::new("primera-vez");
        let home = folder.path();
        write_settings(home, "");
        for perf in ["cierra.log", "elige.log"] {
            let app = Opened::new(home, perf, Env::new(), "picker", cx);
            let layouts = fs::read_dir(home.join("layouts")).unwrap();
            let layouts: Vec<_> = layouts.map(|file| file.unwrap().file_name()).collect();
            assert!(
                !layouts.contains(&"main-surface.json".into()),
                "{layouts:?}"
            );
            assert!(!home.join("sessions").exists() && !home.join("wt").exists());
            if perf == "elige.log" {
                app.click("offer-1");
                app.wait_for("start");
                // La barra se lleva más de la mitad.
                let mut window = app.window.borrow_mut();
                let whole = window.update(|window, _| window.viewport_size());
                let bar = window.debug_bounds("agents").unwrap();
                assert!(bar.size.width > whole.width / 2., "{bar:?}");
            }
            app.close();
        }
        let app = Opened::new(home, "otra-vez.log", Env::new(), "start", cx);
        assert!(!app.sees("picker"));
        let surface = fs::read_to_string(home.join("layouts").join("surface.json")).unwrap();
        assert_eq!(surface.trim(), r#""agents-first""#);
        app.close();
        erase(home, cx);
    }

    /// Si lo que falla es guardar lo elegido, se dice, y se sigue con ello.
    #[cfg(any(
        all(windows, target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
        all(target_os = "macos", target_arch = "aarch64"),
    ))]
    #[gpui::test]
    fn si_lo_elegido_no_se_guarda_se_dice(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let folder = Folder::new("elegido");
        let home = folder.path();
        write_settings(home, "");
        let app = Opened::new(home, "perf.log", Env::new(), "picker", cx);
        // Donde iría el archivo hay una carpeta, y donde iría lo que se aparta, otra.
        for name in ["main-surface.json", "main-surface.json.bak"] {
            fs::create_dir_all(home.join("layouts").join(name).join("dentro")).unwrap();
        }
        app.enter();
        app.wait_for("notice-0");
        app.wait_for("tab-1");
        app.close();
        erase(home, cx);
    }

    /// Donde no se puede guardar no se pregunta: van los paneles, y se dice.
    #[cfg(any(
        all(windows, target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
        all(target_os = "macos", target_arch = "aarch64"),
    ))]
    #[gpui::test]
    fn donde_no_se_puede_guardar_no_se_pregunta(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let folder = Folder::new("no-guarda");
        let home = folder.path();
        write_settings(home, "");
        // Donde iría la carpeta hay un archivo. Qué falla depende del sistema: en Windows, solo
        // guardar; en los demás, ya leer.
        fs::write(home.join("layouts"), "").unwrap();
        let app = Opened::new(home, "perf.log", Env::new(), "tab-1", cx);
        assert!(!app.sees("picker"));
        app.wait_for("notice-0");
        app.close();
        erase(home, cx);
    }
}
