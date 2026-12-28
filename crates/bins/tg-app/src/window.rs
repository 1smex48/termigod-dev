//! La ventana: los paneles, la barra de sesiones y los avisos del sistema, unidos; y antes, la
//! primera vez, el selector de pantalla principal.
//!
//! La barra es de `tg-agents-view` y los paneles, de `tg-shell`, y ninguno conoce al otro: lo que
//! uno necesita del otro pasa por aquí.
//!
//! **Mientras no se ha elegido no hay ni paneles ni barra**: son ellos quienes abren los terminales
//! y reanudan las sesiones, y no puede ser debajo del selector.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyView, AnyWindowHandle, App, AppContext as _, Context, Entity, FocusHandle, Focusable,
    IntoElement, ParentElement as _, Render, SharedString, Size, StyleRefinement, Styled as _,
    TitlebarOptions, WeakEntity, Window, WindowBounds, WindowOptions, div, px,
};
use gpui_component::Root;
use tg_agents_view::{AgentsView, NewSession, Outside};
use tg_core::{Command, CoreHandle};
use tg_shell::{Panel, Panels, SessionFocused, Shell, SurfacePicker, TerminalPanel};
use tg_types::{PanelKind, SessionId, Surface};
use tg_ui::Theme;

use crate::alerts::Alerts;
use crate::perf::{Measured, PerfLog};
use crate::session::{Put, Scene};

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

/// Va al panel de una sesión.
pub(crate) type GoTo = Rc<dyn Fn(SessionId, &mut Window, &mut App)>;

/// Lo que hay cuando ya se ha elegido: los paneles y, encima, el cuadro de «nueva sesión», que
/// cerrado no ocupa nada.
struct Front {
    shell: Entity<Shell>,
    new_session: Entity<NewSession>,
}

impl Render for Front {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let whole = StyleRefinement::default().absolute().top_0().left_0();
        // Guardado pintado: si no, se repintaría con lo que escriban los terminales.
        let new_session = self.new_session.clone().cached(whole.size_full());
        let front = div().relative().size_full();
        front.child(self.shell.clone()).child(new_session)
    }
}

/// La barra de sesiones, como la quiere el dock. Hay una barra por ventana: si se cierra su panel
/// y se vuelve a poner, este es otro y ella, la misma.
struct AgentsPanel(Entity<AgentsView>);

impl Panel for AgentsPanel {
    fn title(&self, _: &App) -> SharedString {
        AgentsView::TITLE.into()
    }
}

impl Focusable for AgentsPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.0.focus_handle(cx)
    }
}

impl Render for AgentsPanel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.0.clone()
    }
}

/// Lo que ocupa la ventana: nada mientras no se sabe qué va, el selector de pantalla principal, o
/// los paneles.
struct Stage {
    core: Arc<CoreHandle>,
    alerts: Entity<Alerts>,
    /// Su ventana. `None` mientras se está abriendo.
    window: Option<AnyWindowHandle>,
    /// Lo que hay que poner en cuanto esté.
    waiting: Option<Scene>,
    /// `None` mientras no se sabe.
    inside: Option<AnyView>,
}

impl Stage {
    /// Ya está su ventana, sin pintar todavía: lo que se le ponga aquí sale en el primer fotograma.
    fn begin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.window = Some(window.window_handle());
        if let Some(scene) = self.waiting.take() {
            self.put(scene, window, cx);
        }
    }

    fn put(&mut self, scene: Scene, window: &mut Window, cx: &mut Context<Self>) {
        let inside: AnyView = match scene {
            Scene::Panels { surface, problems } => {
                let core = Arc::clone(&self.core);
                let front = join(core, surface, &self.alerts, window, cx);
                front.shell.update(cx, |shell, cx| {
                    for problem in &problems {
                        shell.tell(problem, cx);
                    }
                });
                cx.new(|_| front).into()
            }
            Scene::Picker {
                current,
                saved,
                keybindings,
            } => {
                let stage = cx.weak_entity();
                let choose = move |surface, window: &mut Window, cx: &mut App| {
                    // Con la ventana cerrada ya no está, y no se ha elegido nada.
                    _ = stage.update(cx, |stage, cx| stage.choose(surface, window, cx));
                };
                let picker = cx
                    .new(|cx| SurfacePicker::new(current, saved, &keybindings, choose, window, cx));
                picker.into()
            }
        };
        self.inside = Some(inside);
        cx.notify();
    }

    /// El usuario ha elegido su pantalla principal.
    fn choose(&mut self, surface: Surface, window: &mut Window, cx: &mut Context<Self>) {
        // Antes de guardar nada: si algo no se puede, son ellos quienes lo dicen.
        let problems = Vec::new();
        self.put(Scene::Panels { surface, problems }, window, cx);
        // Con cuál se abre la próxima vez, que es la que se ve, y que ya se ha elegido.
        self.core.send(Command::SaveSurface { surface });
        self.core.send(Command::SaveMainSurface { surface });
    }
}

impl Render for Stage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // El mismo fondo que tienen los paneles hasta que se leen las disposiciones.
        div()
            .size_full()
            .bg(Theme::of(cx).surface.base)
            .children(self.inside.clone())
    }
}

/// Pone `scene` en la ventana de `stage` o, si se está abriendo, cuando esté. No hace nada si ya no
/// está.
fn put(stage: &WeakEntity<Stage>, scene: Scene, cx: &mut App) {
    let window = stage.read_with(cx, |stage, _| stage.window);
    if let Ok(Some(window)) = window {
        _ = window.update(cx, |_, window, cx| {
            stage.update(cx, |stage, cx| stage.put(scene, window, cx))
        });
    } else {
        _ = stage.update(cx, |stage, _| stage.waiting = Some(scene));
    }
}

/// Abre la ventana con `scene` dentro o, sin ella, vacía. Da con qué ponerle algo después, que vale
/// desde ya, aunque la ventana no esté todavía. Si no se puede abrir se le dice a `failed`.
pub(crate) fn open(
    core: Arc<CoreHandle>,
    scene: Option<Scene>,
    alerts: &Entity<Alerts>,
    log: Option<Rc<PerfLog>>,
    failed: impl FnOnce(String, &mut App) + 'static,
    cx: &mut App,
) -> Put {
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
    let stage = cx.new(|_| Stage {
        core,
        alerts: alerts.clone(),
        window: None,
        waiting: scene,
        inside: None,
    });
    let kept = stage.downgrade();
    let measured = log.clone();
    let build = move |window: &mut Window, cx: &mut App| {
        // Antes del primer fotograma, para que no se vea la ventana vacía.
        stage.update(cx, |stage, cx| stage.begin(window, cx));
        let content: AnyView = match measured {
            Some(log) => cx.new(|cx| Measured::new(stage.into(), log, cx)).into(),
            None => stage.into(),
        };
        cx.new(|cx| Root::new(content, window, cx))
    };
    let opening = tg_ui::open_window(options, build, cx);
    cx.spawn(async move |cx| {
        let opened = opening.await;
        cx.update(|cx| match opened {
            Ok(_) => {
                if let Some(log) = log {
                    log.mark("open");
                }
                cx.activate(true);
            }
            Err(error) => failed(format!("no se pudo abrir la ventana: {error:#}"), cx),
        });
    })
    .detach();
    Box::new(move |scene, cx| put(&kept, scene, cx))
}

/// Hace los paneles, la barra y lo que los une.
fn join(
    core: Arc<CoreHandle>,
    surface: Surface,
    alerts: &Entity<Alerts>,
    window: &mut Window,
    cx: &mut App,
) -> Front {
    // La barra se hace antes que los paneles, que la llevan dentro, y tiene que poder ir a ellos.
    let front = Rc::new(RefCell::new(WeakEntity::<Shell>::new_invalid()));
    let go_to: GoTo = {
        let front = Rc::clone(&front);
        Rc::new(move |session, window, cx| {
            let shell = front.borrow().clone();
            // Si ya no está, la ventana se está cerrando.
            _ = shell.update(cx, |shell, cx| shell.go_to_session(session, window, cx));
        })
    };
    let new_session = {
        let (core, go_to) = (Arc::clone(&core), Rc::clone(&go_to));
        cx.new(|cx| NewSession::new(core, go_to, window, cx))
    };
    // El mismo cuadro, lo pidan la barra, la paleta o su atajo.
    let start = {
        let new_session = new_session.clone();
        Rc::new(move |window: &mut Window, cx: &mut App| {
            new_session.update(cx, |new_session, cx| new_session.open(window, cx));
        })
    };
    let outside = Outside {
        go_to: Rc::clone(&go_to),
        new_session: start.clone(),
    };
    let agents = cx.new(|cx| AgentsView::new(Arc::clone(&core), outside, window, cx));
    let current = agents.downgrade();
    let panels = Panels::new()
        .with(
            PanelKind::Terminal,
            TerminalPanel::factory(Arc::clone(&core)),
        )
        .with(PanelKind::Agents, move |_, _, cx| {
            cx.new(|_| AgentsPanel(agents.clone()))
        });
    let shell = cx.new(|cx| {
        let mut shell = Shell::new(core, surface, panels, window, cx);
        shell.set_new_session(start);
        shell
    });
    front.replace(shell.downgrade());
    alerts.update(cx, |alerts, cx| alerts.watch(window, go_to, cx));
    let alerts = alerts.downgrade();
    cx.subscribe(&shell, move |_, SessionFocused(session), cx| {
        // Sin la barra, o sin los avisos, no hay a quién decírselo.
        _ = current.update(cx, |agents, cx| agents.set_current(*session, cx));
        _ = alerts.update(cx, |alerts, cx| alerts.set_current(*session, cx));
    })
    .detach();
    Front { shell, new_session }
}

#[cfg(test)]
// Los sistemas en los que `tg-vt-ghostty` no está vacío.
#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64"),
))]
mod tests {
    use std::collections::HashMap;
    use std::path::Path;
    use std::time::Duration;

    use gpui::{
        Bounds, KeyUpEvent, Keystroke, Modifiers, Point, TestAppContext, VisualTestContext, size,
    };
    use tg_core::session::Phase;
    use tg_core::{Error, Event, Request};
    use tg_settings::Keybindings;
    use tg_testkit::fake_agent::{Cast, Order, Role, Script};
    use tg_types::SessionState;

    use super::*;
    use crate::testing::{Folder, user_files, wait_until, write_settings};

    /// Los paneles con el terminal delante, y ese error al arrancar, si lo hay.
    fn panels(problem: Option<Request>) -> Scene {
        let detail = "roto".to_owned();
        let problem = problem.map(|request| Error {
            request,
            detail,
            gone: false,
        });
        Scene::Panels {
            surface: Surface::TerminalFirst,
            problems: problem.into_iter().collect(),
        }
    }

    fn picker() -> Scene {
        Scene::Picker {
            current: Surface::TerminalFirst,
            saved: HashMap::new(),
            keybindings: Keybindings::default(),
        }
    }

    /// Lo que hay fuera de una ventana recién abierta.
    struct Opened<'a> {
        put: Put,
        /// La carpeta del usuario.
        home: &'a Path,
        core: &'a Arc<CoreHandle>,
    }

    /// Una ventana recién abierta con un núcleo de verdad, sin ninguna sesión y con los agentes de
    /// `cast`. `then` la usa, y al volver se cierra todo.
    fn with_new_window(
        name: &str,
        scene: Option<Scene>,
        cast: Option<&Cast>,
        cx: &mut TestAppContext,
        then: impl FnOnce(Opened<'_>, &RefCell<VisualTestContext>, &mut TestAppContext),
    ) {
        cx.executor().allow_parking();
        let folder = Folder::new(name);
        write_settings(folder.path(), "");
        cx.update(tg_ui::init);
        let agents = cast.into_iter().flat_map(Cast::env);
        let core = Arc::new(CoreHandle::start(user_files(folder.path(), agents).core).unwrap());
        let events = RefCell::new(core.subscribe());
        let put = cx.update(|cx| {
            let alerts = Alerts::start(cx);
            let failed = |error, _: &mut App| panic!("{error}");
            open(Arc::clone(&core), scene, &alerts, None, failed, cx)
        });
        cx.run_until_parked();
        let window = VisualTestContext::from_window(cx.windows()[0], cx);
        let opened = Opened {
            put,
            home: folder.path(),
            core: &core,
        };
        then(opened, &RefCell::new(window), cx);
        for window in cx.windows() {
            let closed = window.update(cx, |_, window, _| window.remove_window());
            closed.unwrap();
        }
        core.send(Command::Quit);
        wait_until("que se pare", cx, || {
            let mut events = events.borrow_mut();
            std::iter::from_fn(|| events.try_next()).any(|event| event == Event::Stopped)
        });
        // Al cerrarla no queda nadie más con el núcleo.
        cx.run_until_parked();
        assert_eq!(Arc::strong_count(&core), 1);
    }

    /// Lo mismo, cuando se ven sus paneles y está delante.
    fn with_window(
        name: &str,
        cast: Option<&Cast>,
        cx: &mut TestAppContext,
        then: impl FnOnce(&Path, &CoreHandle, &mut VisualTestContext),
    ) {
        with_new_window(name, Some(panels(None)), cast, cx, |opened, window, cx| {
            window
                .borrow_mut()
                .update(|window, _| window.activate_window());
            wait_until("que se vea la primera pantalla de la barra", cx, || {
                window.borrow_mut().debug_bounds("start").is_some()
            });
            then(opened.home, opened.core, &mut window.borrow_mut());
        });
    }

    fn sees(window: &RefCell<VisualTestContext>, selector: &'static str) -> bool {
        window.borrow_mut().debug_bounds(selector).is_some()
    }

    /// Lo que va dentro está ya en el primer fotograma: ni la ventana vacía ni los paneles se ven un
    /// instante antes que el selector.
    #[gpui::test]
    fn nace_con_todo_dentro(cx: &mut TestAppContext) {
        with_new_window("nace", Some(picker()), None, cx, |_, window, _| {
            assert!(sees(window, "picker") && !sees(window, "agents"));
        });
    }

    /// Si el núcleo tarda se abre vacía, y lo de dentro se pone después, con lo que haya que decir.
    /// Con la ventana cerrada, no se pone nada.
    #[gpui::test]
    fn vacia_se_llena_despues(cx: &mut TestAppContext) {
        with_new_window("vacia", None, None, cx, |opened, window, cx| {
            let put = opened.put;
            cx.run_until_parked();
            assert!(!sees(window, "picker") && !sees(window, "notice-0"));
            // Con el fondo que tendrán los paneles. Debajo está el de la raíz de GPUI Kit.
            window.borrow_mut().update(|window, cx| {
                let whole = Bounds::new(Point::default(), window.viewport_size());
                let whole = whole.scale(window.scale_factor());
                let mut quads = window.painted_quads().into_iter();
                let ground = quads.rfind(|quad| quad.bounds == whole);
                let ground = ground.map(|quad| quad.background);
                assert_eq!(ground, Some(Theme::of(cx).surface.base.into()));
            });
            let problem = Some(Request::LoadSurface);
            cx.update(|cx| put(panels(problem), cx));
            wait_until("que se vean los paneles y el aviso", cx, || {
                sees(window, "start") && sees(window, "notice-0")
            });
            window
                .borrow_mut()
                .update(|window, _| window.remove_window());
            cx.update(|cx| put(picker(), cx));
            assert_eq!(cx.windows(), []);
        });
    }

    /// Mientras se abre se le puede poner algo, y sale en su primer fotograma. Vale lo último.
    #[gpui::test]
    fn lo_que_se_pone_mientras_se_abre_sale_al_abrirse(cx: &mut TestAppContext) {
        with_new_window("mientras", None, None, cx, |opened, _, cx| {
            let stage = cx.update(|cx| {
                let alerts = Alerts::start(cx);
                cx.new(|_| Stage {
                    core: Arc::clone(opened.core),
                    alerts,
                    window: None,
                    waiting: Some(panels(None)),
                    inside: None,
                })
            });
            cx.update(|cx| put(&stage.downgrade(), picker(), cx));
            assert!(stage.read_with(cx, |stage, _| stage.inside.is_none()));
            let window = cx.add_window(|window, cx| {
                stage.update(cx, |stage, cx| stage.begin(window, cx));
                Root::new(stage, window, cx)
            });
            let window = RefCell::new(VisualTestContext::from_window(window.into(), cx));
            assert!(sees(&window, "picker"));
        });
    }

    /// Al elegir, el selector deja su sitio a los paneles, con el foco en el que va delante.
    #[gpui::test]
    fn al_elegir_salen_los_paneles(cx: &mut TestAppContext) {
        with_new_window("elige", Some(picker()), None, cx, |_, window, cx| {
            {
                let mut window = window.borrow_mut();
                let at = window.debug_bounds("offer-1").unwrap().center();
                window.simulate_click(at, Modifiers::none());
            }
            assert!(!sees(window, "picker"));
            wait_until("que se vea la barra", cx, || sees(window, "start"));
            // El foco está en ella: Intro pulsa su botón, y la paleta sabe desde dónde se abre.
            let mut window = window.borrow_mut();
            assert!(is_offered(&mut window));
            press("cmd-shift-p", "ctrl-shift-p", &mut window);
            window.simulate_input("derecha");
            assert!(window.debug_bounds("action-panel.focus_right").is_some());
        });
    }

    /// Pulsa un atajo de serie: el de macOS, o el de los demás.
    fn press(mac: &str, others: &str, visual: &mut VisualTestContext) {
        let is_mac = cfg!(target_os = "macos");
        visual.simulate_keystrokes(if is_mac { mac } else { others });
    }

    /// Busca «Nueva sesión» en la paleta, y dice si está.
    fn is_offered(visual: &mut VisualTestContext) -> bool {
        press("cmd-shift-p", "ctrl-shift-p", visual);
        visual.simulate_input("nueva sesión");
        assert!(visual.debug_bounds("palette").is_some());
        let is_offered = visual.debug_bounds("action-session.new").is_some();
        tap("escape", visual);
        is_offered
    }

    /// Aprieta y suelta una tecla: un botón, y el cuadro, actúan al soltarla.
    fn tap(key: &'static str, visual: &mut VisualTestContext) {
        let keystroke = Keystroke::parse(key).unwrap();
        visual.simulate_keystrokes(key);
        visual.simulate_event(KeyUpEvent { keystroke });
        visual.run_until_parked();
    }

    fn click(what: &'static str, visual: &mut VisualTestContext) {
        let bounds = visual.debug_bounds(what);
        let place = bounds.unwrap_or_else(|| panic!("no se ve {what}")).center();
        visual.simulate_click(place, Modifiers::none());
        visual.run_until_parked();
    }

    /// El fotograma que pide lo que se mueve: en los tests no llega solo.
    fn frame(visual: &mut VisualTestContext) {
        visual.update(|window, cx| window.simulate_next_frame(cx));
        visual.run_until_parked();
    }

    /// Deja que acabe lo que se esté moviendo.
    fn settle(visual: &mut VisualTestContext) {
        visual.executor().advance_clock(Duration::from_secs(1));
        frame(visual);
    }

    /// Si está la pestaña de un panel que no es de los de fábrica.
    fn has_new_tab(visual: &mut VisualTestContext) -> bool {
        visual.debug_bounds("tab-4").is_some()
    }

    /// La barra ocupa la zona de los agentes, que de fábrica está a la izquierda del terminal, debajo
    /// de su pestaña, y mide lo que dice el documento de identidad: en una ventana de serie, y en una
    /// que llene una pantalla de 2560.
    #[gpui::test]
    fn la_barra_esta_en_la_zona_de_los_agentes(cx: &mut TestAppContext) {
        with_window("barra", None, cx, |_, _, visual| {
            visual.simulate_resize(WINDOW.map(px));
            visual.run_until_parked();
            let bar = visual.debug_bounds("agents").unwrap();
            assert_eq!(bar.size.width, tg_ui::sizes::SIDEBAR_WIDTH);
            let [agents, terminal] =
                ["tab-3", "tab-1"].map(|tab| visual.debug_bounds(tab).unwrap());
            assert_eq!(bar.left(), agents.left());
            assert!(bar.right() <= terminal.left() && bar.top() >= agents.bottom());
            visual.simulate_resize(size(px(2560.), px(1400.)));
            visual.run_until_parked();
            let bar = visual.debug_bounds("agents").unwrap();
            assert_eq!(bar.size.width, tg_ui::sizes::SIDEBAR_MAX_WIDTH);
        });
    }

    /// Los sitios que lo piden, la barra y la ventana, abren el mismo cuadro, que se queda con las
    /// teclas. Al cerrarlo, el foco vuelve a donde estaba: el atajo siguiente llega.
    #[gpui::test]
    fn el_cuadro_de_nueva_sesion_se_abre_desde_todos_los_sitios(cx: &mut TestAppContext) {
        let cast = Cast::new().unwrap();
        let script = Script::from([Order::Hang]);
        cast.install(Role::ClaudeCode, &script).unwrap();
        with_window("cuadro", Some(&cast), cx, |_, _, visual| {
            assert!(is_offered(visual));
            settle(visual);
            for way in ["ratón", "atajo", "barra"] {
                assert_eq!(visual.debug_bounds("dialog"), None, "{way}");
                match way {
                    "ratón" => click("start", visual),
                    "atajo" => press("cmd-n", "ctrl-shift-n", visual),
                    _ => {
                        press("cmd-alt-left", "alt-shift-left", visual);
                        tap("enter", visual);
                    }
                }
                settle(visual);
                let dialog = visual.debug_bounds("dialog").expect(way);
                let window = visual.update(|window, _| window.viewport_size());
                assert!(
                    (dialog.center().x - window.width / 2.).abs() <= px(1.),
                    "{way}"
                );

                // Los atajos de la ventana no llegan a lo que hay debajo.
                press("cmd-w", "ctrl-shift-w", visual);
                tap("escape", visual);
                settle(visual);
                assert!(visual.debug_bounds("tab-1").is_some(), "{way}");
            }
        });
    }

    /// De principio a fin, con el teclado casi siempre: el botón de la barra, la carpeta, el nombre
    /// e Intro. Se crea, se va a su panel y lo que se teclea después es para su agente. Aquí no hay
    /// git, así que hay que decir dónde trabaja: con git, en su propia carpeta, lo prueba
    /// `tg-agents-view`.
    #[gpui::test]
    fn se_crea_una_sesion_y_se_va_a_ella(cx: &mut TestAppContext) {
        let done = || Order::Osc7501("state=done".into());
        let script = Script::from([Order::Prompt { deaf: false }, done(), Order::Hang]);
        let cast = Cast::new().unwrap();
        cast.install(Role::ClaudeCode, &script).unwrap();
        with_window("crear", Some(&cast), cx, |home, core, visual| {
            let project = home.join("proyecto");
            std::fs::create_dir(&project).unwrap();
            let events = RefCell::new(core.subscribe());
            let phase = RefCell::new(None);
            let follow = || {
                let mut events = events.borrow_mut();
                while let Some(event) = events.try_next() {
                    if let Event::Sessions(photo) = event {
                        let one = photo.list.first();
                        *phase.borrow_mut() = one.map(|one| one.phase.clone());
                    }
                }
            };
            let cx = TestAppContext::clone(visual);
            let visual = RefCell::new(visual);

            click("start", &mut visual.borrow_mut());
            settle(&mut visual.borrow_mut());
            click("choose", &mut visual.borrow_mut());
            cx.simulate_path_prompt_response(|_| Some(vec![project]));
            wait_until("que se pueda decir dónde trabaja", &cx, || {
                let mut visual = visual.borrow_mut();
                visual.debug_bounds("look-again").is_some()
            });
            click("places-list-1", &mut visual.borrow_mut());
            click("name-field", &mut visual.borrow_mut());
            visual.borrow_mut().simulate_input("Arreglar el menú");
            // Mientras no se sepa qué agentes hay, Intro no hace nada.
            wait_until("que se cree y se vaya a ella", &cx, || {
                follow();
                let mut visual = visual.borrow_mut();
                frame(&mut visual);
                if phase.borrow().is_none() {
                    tap("enter", &mut visual);
                }
                has_new_tab(&mut visual) && visual.debug_bounds("dialog").is_none()
            });
            // Hasta que llega su pantalla no hay a quién escribir.
            wait_until("que le llegue el Intro a su agente", &cx, || {
                follow();
                tap("enter", &mut visual.borrow_mut());
                let phase = phase.borrow();
                matches!(*phase, Some(Phase::Agent(SessionState::Idle)))
            });
        });
    }
}
