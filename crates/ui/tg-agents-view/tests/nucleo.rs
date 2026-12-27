//! La barra y el cuadro de «nueva sesión» con el núcleo de verdad, montados como los monta la app:
//! con dos funciones y nada más.

// Los sistemas en los que `tg-vt-ghostty` no está vacío.
#![cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64"),
))]

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::ffi::OsString;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::pin::pin;
    use std::process::Command as Process;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::task::{Context, Poll, Wake, Waker};
    use std::thread::{self, Thread};
    use std::time::{Duration, Instant};

    use gpui::{
        App, AppContext as _, Context as ViewContext, Entity, FocusHandle, Focusable as _,
        InteractiveElement as _, IntoElement, KeyUpEvent, Keystroke, Modifiers, ParentElement as _,
        Render, StyleRefinement, Styled as _, TestAppContext, VisualTestContext, Window, div,
    };
    use gpui_component::Root;
    use tg_agents_view::{AgentsView, NewSession, Outside};
    use tg_core::session::{Access, Phase, SessionInfo, Sessions};
    use tg_core::{Command, CoreConfig, CoreHandle, Event, Events, Theme, WorktreesRoot};
    use tg_testkit::fake_agent::{self, Cast, Role, battery};
    use tg_types::{SessionId, SessionState};
    use tg_vt::{ColorScheme, Palette, Rgb, TerminalColors};

    /// Una carpeta propia, que se borra al acabar.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let name = format!("tg-agents-view-{name}-{}", std::process::id());
            Self(std::env::temp_dir().join(name))
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            // Si no se puede, se queda en la carpeta temporal del sistema.
            _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn config(home: &Path) -> CoreConfig {
        let gray = Rgb::new(0x10, 0x10, 0x10);
        CoreConfig {
            conpty_dir: home.join("conpty"),
            settings_file: home.join("settings.toml"),
            layouts_dir: home.join("layouts"),
            recordings_dir: home.join("recordings"),
            sessions_dir: home.join("sessions"),
            worktrees_root: WorktreesRoot::Always(home.join("wt")),
            env: Vec::new(),
            theme: Theme {
                scheme: ColorScheme::Dark,
                colors: TerminalColors {
                    foreground: gray,
                    background: gray,
                    cursor: gray,
                    palette: Palette::xterm([gray; 16]),
                },
            },
        }
    }

    struct Unpark(Thread);

    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }

    /// Lee hasta que llegue algo que cumpla `is_it`, bloqueando este hilo.
    fn wait_for(events: &mut Events, is_it: impl Fn(&Event) -> bool) {
        let waker = Waker::from(Arc::new(Unpark(thread::current())));
        let mut context = Context::from_waker(&waker);
        loop {
            let mut next = pin!(events.next());
            let event = loop {
                match next.as_mut().poll(&mut context) {
                    Poll::Ready(event) => break event.expect("se ha parado antes"),
                    Poll::Pending => thread::park(),
                }
            };
            if is_it(&event) {
                return;
            }
        }
    }

    #[gpui::test]
    fn pide_las_sesiones_y_ensena_la_primera_pantalla(cx: &mut TestAppContext) {
        let folder = Folder::new("barra");
        cx.update(tg_ui::init);
        let core = Arc::new(CoreHandle::start(config(&folder.0)).unwrap());
        let mut events = core.subscribe();
        let outside = Outside {
            go_to: Rc::new(|_: SessionId, _, _| {}),
            new_session: Rc::new(|_, _| {}),
        };
        let window = cx.update(|cx| {
            let core = Arc::clone(&core);
            cx.open_window(Default::default(), |window, cx| {
                let view = cx.new(|cx| AgentsView::new(core, outside, window, cx));
                view.focus_handle(cx).focus(window, cx);
                view
            })
            .unwrap()
        });
        // Sin que se las pida nadie, el núcleo no las lleva.
        wait_for(
            &mut events,
            |event| matches!(event, Event::Sessions(photo) if photo.access == Access::Own),
        );
        // El planificador de los tests de GPUI no admite que lo despierte otro hilo, así que la
        // vista escucha cuando el núcleo ya ha acabado.
        core.send(Command::Quit);
        wait_for(&mut events, |event| *event == Event::Stopped);
        let mut visual = VisualTestContext::from_window(window.into(), cx);
        visual.run_until_parked();
        assert!(visual.debug_bounds("start").is_some());

        // Al soltar la vista no queda nadie más con el núcleo.
        window
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();
        assert_eq!(Arc::strong_count(&core), 1);
    }

    /// Lo que se espera a algo que pasa en otro hilo o en otro proceso: largo, para que una
    /// máquina cargada no haga fallar el test, y la mitad de lo que vive `fake-agent`.
    const LIMIT: Duration = Duration::from_secs(60);
    const _: () = assert!(LIMIT.as_millis() * 2 <= fake_agent::LIFETIME_MS as u128);

    /// La carpeta de un usuario que no existe, con un repositorio y un Claude Code de mentira. En
    /// el `PATH` están ese agente y git, y nada más: a los de verdad no los encuentra nadie.
    struct Studio {
        /// Se suelta antes que la carpeta: mata a los que queden, que pueden estar en ella.
        cast: Cast,
        home: Folder,
    }

    impl Studio {
        fn new() -> Self {
            let mut home = Folder::new("cuadro");
            fs::create_dir_all(home.0.join("repo")).unwrap();
            // Como la dice git: sin enlaces ni nombres cortos por el camino.
            let real = home.0.canonicalize().unwrap();
            let plain = real.to_str().and_then(|path| path.strip_prefix(r"\\?\"));
            home.0 = plain.map_or(real.clone(), PathBuf::from);
            let studio = Self {
                cast: Cast::new().unwrap(),
                home,
            };
            studio
                .cast
                .install(Role::ClaudeCode, &battery::turn(Role::ClaudeCode))
                .unwrap();
            fs::write(studio.home.0.join("vacío"), "").unwrap();
            fs::write(studio.repo().join("a.txt"), "uno\n").unwrap();
            studio.git(&["init", "-q", "-b", "main"]);
            studio.git(&["add", "-A"]);
            studio.git(&["commit", "-q", "-m", "x"]);
            let settings = format!(
                "[worktrees.prepare]\n'{}' = \"echo hola> nuevo.txt\"\n",
                studio.repo().display()
            );
            fs::write(studio.home.0.join("settings.toml"), settings).unwrap();
            studio
        }

        fn repo(&self) -> PathBuf {
            self.home.0.join("repo")
        }

        fn config(&self) -> CoreConfig {
            // `crates/ui/tg-agents-view`.
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(3);
            CoreConfig {
                conpty_dir: (root.unwrap()).join("target/native/conpty-1.25.261109001"),
                env: self.env(),
                ..config(&self.home.0)
            }
        }

        fn env(&self) -> Vec<(OsString, OsString)> {
            let git = format!("git{}", std::env::consts::EXE_SUFFIX);
            let path = std::env::var_os("PATH").unwrap();
            let mut folders = std::env::split_paths(&path);
            let git = folders.find(|folder| folder.join(&git).is_file());
            let git = git.expect("hace falta git en el PATH");
            let path = std::env::join_paths([self.cast.programs(), git]).unwrap();
            let home = OsString::from(&self.home.0);
            let empty = OsString::from(self.home.0.join("vacío"));
            let mut env: Vec<(OsString, OsString)> = Vec::new();
            for name in ["SystemRoot", "ProgramFiles"] {
                env.extend(std::env::var_os(name).map(|value| (name.into(), value)));
            }
            env.extend(self.cast.env().map(|(name, value)| (name.into(), value)));
            for name in [
                "HOME",
                "USERPROFILE",
                "APPDATA",
                "LOCALAPPDATA",
                "TEMP",
                "TMP",
            ] {
                env.push((name.into(), home.clone()));
            }
            for (name, value) in [
                ("PATH", path),
                ("GIT_CONFIG_GLOBAL", empty.clone()),
                ("GIT_CONFIG_SYSTEM", empty),
                ("GIT_CONFIG_NOSYSTEM", "1".into()),
                ("GIT_CEILING_DIRECTORIES", home),
                ("LANG", "C.UTF-8".into()),
            ] {
                env.push((name.into(), value));
            }
            env
        }

        /// Ejecuta git tal cual en el repositorio, para prepararlo.
        #[track_caller]
        fn git(&self, args: &[&str]) {
            let output = Process::new("git")
                .args(args)
                .current_dir(self.repo())
                .env_clear()
                .envs(self.env())
                .envs([
                    ("GIT_AUTHOR_NAME", "Prueba"),
                    ("GIT_AUTHOR_EMAIL", "prueba@example.com"),
                    ("GIT_COMMITTER_NAME", "Prueba"),
                    ("GIT_COMMITTER_EMAIL", "prueba@example.com"),
                ])
                .output()
                .unwrap();
            let errors = String::from_utf8_lossy(&output.stderr);
            assert!(output.status.success(), "git {args:?}: {errors}");
        }
    }

    /// La ventana de la app: la barra, algo que hace de terminal y, encima, el cuadro.
    struct Front {
        bar: Entity<AgentsView>,
        terminal: FocusHandle,
        new_session: Entity<NewSession>,
    }

    impl Render for Front {
        fn render(&mut self, _: &mut Window, _: &mut ViewContext<Self>) -> impl IntoElement {
            let whole = StyleRefinement::default().absolute().top_0().left_0();
            div()
                .relative()
                .size_full()
                .child(self.bar.clone())
                .child(div().track_focus(&self.terminal))
                .child(self.new_session.clone().cached(whole.size_full()))
        }
    }

    /// Lo que se ha visto desde fuera de la ventana.
    #[derive(Default)]
    struct Seen {
        photo: Option<Arc<Sessions>>,
        gone_to: Vec<SessionId>,
    }

    #[track_caller]
    fn wait_until(what: &str, cx: &mut VisualTestContext, ready: impl Fn() -> bool) {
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

    /// La primera vez, de principio a fin: el botón de la barra, elegir la carpeta, escribir el
    /// nombre e Intro. Queda una sesión en su carpeta y en su rama, con su agente en marcha, y se
    /// va a ella.
    #[gpui::test]
    fn crea_la_primera_sesion(cx: &mut TestAppContext) {
        // El núcleo avisa desde otros hilos.
        cx.executor().allow_parking();
        let studio = Studio::new();
        cx.update(tg_ui::init);
        let core = Arc::new(CoreHandle::start(studio.config()).unwrap());
        let seen = Rc::new(RefCell::new(Seen::default()));
        let (log, events) = (Rc::clone(&seen), core.subscribe());
        let _listening = cx.update(|cx| {
            tg_ui::listen(events, cx, move |event, _| {
                if let Event::Sessions(photo) = event {
                    log.borrow_mut().photo = Some(photo);
                }
            })
        });
        let (log, shared) = (Rc::clone(&seen), Arc::clone(&core));
        let (_, cx) = cx.add_window_view(|window, cx| {
            let front = cx.new(|cx| {
                let go_to = Rc::new(move |session, _: &mut Window, _: &mut App| {
                    log.borrow_mut().gone_to.push(session);
                });
                let new_session = {
                    let (core, go_to) = (Arc::clone(&shared), go_to.clone());
                    cx.new(|cx| NewSession::new(core, go_to, window, cx))
                };
                let opened = new_session.clone();
                let outside = Outside {
                    go_to,
                    new_session: Rc::new(move |window, cx| {
                        opened.update(cx, |view, cx| view.open(window, cx));
                    }),
                };
                Front {
                    bar: cx.new(|cx| AgentsView::new(shared, outside, window, cx)),
                    terminal: cx.focus_handle(),
                    new_session,
                }
            });
            Root::new(front, window, cx)
        });
        cx.update(|window, _| window.activate_window());
        let photo = |seen: &Rc<RefCell<Seen>>| seen.borrow().photo.clone();
        wait_until("que las sesiones sean suyas", cx, || {
            photo(&seen).is_some_and(|photo| photo.access == Access::Own)
        });

        let start = cx.debug_bounds("start").unwrap().center();
        cx.simulate_click(start, Modifiers::none());
        // Que acabe de entrar.
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        // El sitio que se guarda mientras se buscan los agentes es el que ocupan los que hay.
        let choose = cx.debug_bounds("choose").unwrap();
        let start = Instant::now();
        while cx.debug_bounds("agents-list-2").is_none() {
            assert!(start.elapsed() < LIMIT, "no salen los agentes");
            thread::sleep(Duration::from_millis(5));
            cx.run_until_parked();
        }
        assert!(cx.debug_bounds("agents-list-3").is_none());
        assert_eq!(cx.debug_bounds("choose"), Some(choose));
        cx.simulate_click(choose.center(), Modifiers::none());
        let repo = studio.repo();
        cx.simulate_path_prompt_response(|_| Some(vec![repo]));
        cx.run_until_parked();
        let name = cx.debug_bounds("name-field").unwrap().center();
        cx.simulate_click(name, Modifiers::none());
        cx.simulate_input("Arreglar el menú");

        // Intro no hace nada mientras no se sepa qué hay en la carpeta y qué agentes hay, así que
        // se repite, como haría cualquiera.
        let enter = Keystroke::parse("enter").unwrap();
        let start = Instant::now();
        while photo(&seen).is_none_or(|photo| photo.list.is_empty()) {
            assert!(start.elapsed() < LIMIT, "no se crea");
            cx.simulate_keystrokes("enter");
            let keystroke = enter.clone();
            cx.simulate_event(KeyUpEvent { keystroke });
            thread::sleep(Duration::from_millis(5));
            cx.executor().advance_clock(Duration::from_millis(5));
            cx.run_until_parked();
        }
        wait_until("que se vaya a ella", cx, || {
            !seen.borrow().gone_to.is_empty()
        });
        let is_ready = |one: &SessionInfo| {
            one.phase == Phase::Agent(SessionState::Idle) && one.git.branch.is_some()
        };
        wait_until("que su agente esté y se sepa su rama", cx, || {
            photo(&seen).is_some_and(|photo| photo.list.iter().all(is_ready))
        });
        let photo = photo(&seen).unwrap();
        let [session] = photo.list.as_slice() else {
            panic!("no hay una: {photo:?}")
        };
        assert_eq!(seen.borrow().gone_to, [session.id]);
        assert_eq!(session.name, "Arreglar el menú");
        assert_eq!(
            (&session.project, session.own_folder),
            (&studio.repo(), true)
        );
        let branch = session.git.branch.as_deref();
        assert_eq!(branch, Some("termigod/arreglar-el-menu"));
        let folder = session.folder.as_ref().unwrap();
        assert!(folder.starts_with(studio.home.0.join("wt")), "{folder:?}");
        // La orden de los ajustes se ha ejecutado en ella, y no en la del usuario.
        assert!(folder.join("nuevo.txt").is_file());
        assert!(!studio.repo().join("nuevo.txt").exists());

        core.send(Command::Quit);
        wait_until("que se pare", cx, || _listening.is_ready());
    }
}
