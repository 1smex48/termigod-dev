//! Las piezas, unidas: los archivos, el núcleo, la ventana y los registros.

use std::cell::Cell;
use std::path::Path;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui::{
    AnyView, App, AppContext as _, QuitMode, Size, TitlebarOptions, WeakEntity, WindowBounds,
    WindowOptions, px,
};
use gpui_component::Root;
use tg_core::{Command, CoreHandle};
use tg_shell::{Panels, Shell, TerminalPanel};
use tg_types::{PanelKind, Surface};
use tg_ui::Theme;

use crate::args::Options;
use crate::files::{self, Files, unusable};
use crate::perf::{Measured, PerfLog};
use crate::session::{Ending, Session, Tell};
use crate::{console, crash};

/// Cómo empieza el mensaje de que no se ha podido abrir la app.
const NOT_STARTED: &str = "Termigod no ha podido arrancar.\n\n";

/// El tamaño de la ventana, si cabe en la pantalla.
const WINDOW: Size<f32> = Size {
    width: 1280.,
    height: 800.,
};
/// Lo menos que puede medir.
const SMALLEST: Size<f32> = Size {
    width: 640.,
    height: 480.,
};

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
    if tg_ui::show_message(text, cx).is_err() {
        cx.quit();
    }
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

/// Prepara la interfaz, con las letras que hay junto a `exe`, que es la ruta del ejecutable. Si
/// falta alguna, la app se ve con una del sistema, y se apunta en `crashes`.
fn init(exe: Option<&Path>, crashes: Option<&Path>, cx: &mut App) {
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
    let open = {
        let (log, failed) = (log.clone(), Rc::clone(failed));
        move |surface, cx: &mut App| match open_window(core, log, surface, cx) {
            Ok(tell) => Some(tell),
            Err(error) => {
                give_up(&format!("{NOT_STARTED}{error}"), &failed, cx);
                None
            }
        }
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
    tg_ui::listen(events, cx, move |event, cx| {
        session.update(cx, |session, cx| session.on_event(event, cx));
    })
    .detach();
    Ok(())
}

/// Abre la ventana, y da con qué enseñar un error en ella.
fn open_window(
    core: Arc<CoreHandle>,
    log: Log,
    surface: Surface,
    cx: &mut App,
) -> Result<Tell, String> {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(None, WINDOW.map(px), cx)),
        window_min_size: Some(SMALLEST.map(px)),
        titlebar: Some(TitlebarOptions {
            title: Some("Termigod".into()),
            ..TitlebarOptions::default()
        }),
        app_id: Some("termigod".to_owned()),
        ..WindowOptions::default()
    };
    let mut front = WeakEntity::new_invalid();
    cx.open_window(options, |window, cx| {
        let factory = TerminalPanel::factory(Arc::clone(&core));
        let panels = Panels::new().with(PanelKind::Terminal, factory);
        let shell = cx.new(|cx| Shell::new(core, surface, panels, window, cx));
        front = shell.downgrade();
        let content: AnyView = match log {
            Some(log) => cx.new(|cx| Measured::new(shell.into(), log, cx)).into(),
            None => shell.into(),
        };
        cx.new(|cx| Root::new(content, window, cx))
    })
    .map_err(|error| format!("no se pudo abrir la ventana: {error:#}"))?;
    cx.activate(true);
    Ok(Box::new(move |error, cx| {
        let told = front.update(cx, |shell: &mut Shell, cx| {
            shell.tell(error, cx);
            shell.surface()
        });
        // Con la ventana cerrada ya no está.
        told.ok()
    }))
}

/// No se puede seguir: lo dice y, cuando se cierre el mensaje, acaba.
fn give_up(text: &str, failed: &Failed, cx: &mut App) {
    failed.set(true);
    console::complain(text);
    if tg_ui::show_message(text, cx).is_err() {
        cx.quit();
    }
    cx.on_window_closed(|cx, _| cx.quit()).detach();
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Duration;
    use std::{fs, panic, thread};

    use gpui::TestAppContext;
    use gpui_component::ActiveTheme;
    use tg_testkit::fake_agent::{self, Order, Script};
    use tg_vt::ColorScheme;

    use super::*;
    use crate::testing::Folder;

    /// Todo lo del usuario, en `folder`.
    fn options(folder: &Path) -> Options {
        Options {
            perf_log: Some(folder.join("perf.log")),
            settings: Some(folder.join("settings.toml")),
            data: Some(folder.into()),
        }
    }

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
        assert_eq!(cx.windows().len(), 1);
    }

    /// El programa que tiene al lado la carpeta `name`, que llena `build.rs`. El de los tests
    /// está más adentro.
    fn program_beside(name: &str) -> Option<PathBuf> {
        let test = std::env::current_exe().unwrap();
        let mut folders = test.ancestors();
        let folder = folders.find(|folder| folder.join(name).is_dir())?;
        Some(folder.join("termigod.exe"))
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
            cx.update(|cx| {
                let kit = cx.theme();
                let families = [&kit.font_family, &kit.mono_font_family];
                assert_eq!(families, ["IBM Plex Sans", "Lilex"], "{name}");
            });
        }
        assert!(!crashes.exists());
    }

    /// Lo que se espera a algo que pasa en otro hilo o en otro proceso: largo, para que una
    /// máquina cargada no haga fallar el test, y la mitad de lo que vive `fake-agent`.
    const LIMIT: Duration = Duration::from_secs(60);
    const _: () = assert!(LIMIT.as_millis() * 2 <= fake_agent::LIFETIME_MS as u128);

    #[track_caller]
    fn wait_until(what: &str, cx: &TestAppContext, ready: impl Fn() -> bool) {
        const TURN: Duration = Duration::from_millis(5);
        let start = Instant::now();
        while !ready() {
            assert!(start.elapsed() < LIMIT, "no pasa: {what}");
            // El reloj de los tests de GPUI solo anda si se le dice.
            thread::sleep(TURN);
            cx.executor().advance_clock(TURN);
            cx.run_until_parked();
        }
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
        let script = Script::from([Order::Write("en marcha".into()), Order::Hang]);
        fs::write(home.join("guion.txt"), script.to_string()).unwrap();
        // Se graba para saber desde aquí qué ha escrito el programa.
        let settings = format!(
            "[shell]\nprogram = '{}'\nargs = ['guion.txt']\n[recording]\nenabled = true\n",
            fake_agent::path().unwrap().display(),
        );
        fs::write(home.join("settings.toml"), &settings).unwrap();
        let surface = home.join("layouts").join("surface.json");
        fs::create_dir(home.join("layouts")).unwrap();
        fs::write(&surface, "roto").unwrap();

        // Fuera de Windows no hay par.
        let bare = home.join("termigod.exe");
        let exe = program_beside("conpty").unwrap_or_else(|| bare.clone());
        let mut env: Vec<_> = ["SystemRoot", "ProgramFiles"]
            .into_iter()
            .filter_map(|name| Some((name.into(), std::env::var_os(name)?)))
            .collect();
        env.extend(["HOME", "USERPROFILE", "TEMP", "TMP"].map(|name| (name.into(), home.into())));
        let files = Files::find(&options(home), &exe, env).unwrap();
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
        wait_until("que se pare el núcleo", cx, || {
            fs::read_to_string(&perf).is_ok_and(|log| log.contains("mark name=stopped"))
        });
        assert!(!failed.get());
        assert_eq!(cx.windows(), []);
        // Windows no la deja borrar mientras quede en ella un programa, y al que se acaba de
        // cerrar le puede faltar un instante.
        wait_until("que se pueda borrar la carpeta", cx, || {
            fs::remove_dir_all(home).is_ok()
        });
    }
}
