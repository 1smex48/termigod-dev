//! La ventana: los paneles, la barra de sesiones y los avisos del sistema, unidos.
//!
//! La barra es de `tg-agents-view` y los paneles, de `tg-shell`, y ninguno conoce al otro: lo que
//! uno necesita del otro pasa por aquí.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyView, App, AppContext as _, Context, Entity, FocusHandle, Focusable, IntoElement, Render,
    SharedString, Size, TitlebarOptions, WeakEntity, Window, WindowBounds, WindowOptions, px,
};
use gpui_component::{Root, WindowExt as _};
use tg_agents_view::{AgentsView, Outside};
use tg_core::CoreHandle;
use tg_shell::{Panel, Panels, SessionFocused, Shell, TerminalPanel};
use tg_types::{PanelKind, SessionId, Surface};

use crate::alerts::Alerts;
use crate::perf::{Measured, PerfLog};
use crate::session::Tell;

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
/// Abre el cuadro de «sesión nueva».
type StartSession = Rc<dyn Fn(&mut Window, &mut App)>;
/// Hace el cuadro de «sesión nueva» de una ventana, y da con qué se abre. Recibe con qué ir a la
/// que se cree.
pub(crate) type MakeNewSession = fn(Arc<CoreHandle>, GoTo, &mut Window, &mut App) -> StartSession;

/// El cuadro de «sesión nueva». **Aquí, y en ningún otro sitio, se conecta**, a la barra y a la
/// acción de la paleta y de su atajo. Con `None` esa acción no se ofrece, y los botones de la
/// barra no hacen nada.
pub(crate) const NEW_SESSION: Option<MakeNewSession> = None;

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

/// Abre la ventana, y da con qué enseñar un error en ella.
pub(crate) fn open(
    core: Arc<CoreHandle>,
    surface: Surface,
    alerts: &Entity<Alerts>,
    new_session: Option<MakeNewSession>,
    log: Option<Rc<PerfLog>>,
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
        let shell = join(core, surface, alerts, new_session, window, cx);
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

/// Hace lo que va dentro de la ventana y lo une.
fn join(
    core: Arc<CoreHandle>,
    surface: Surface,
    alerts: &Entity<Alerts>,
    new_session: Option<MakeNewSession>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<Shell> {
    // La barra se hace antes que los paneles, que la llevan dentro, y tiene que poder ir a ellos.
    let front = Rc::new(RefCell::new(WeakEntity::<Shell>::new_invalid()));
    let go_to: GoTo = {
        let front = Rc::clone(&front);
        Rc::new(move |session, window, cx| {
            // Un cuadro abierto de GPUI Kit le devolvería el foco a quien lo tenía.
            if window.has_active_dialog(cx) {
                window.close_all_dialogs(cx);
            }
            let shell = front.borrow().clone();
            // Si ya no está, la ventana se está cerrando.
            _ = shell.update(cx, |shell, cx| shell.go_to_session(session, window, cx));
        })
    };
    let start = new_session.map(|make| make(Arc::clone(&core), Rc::clone(&go_to), window, cx));
    let outside = Outside {
        go_to: Rc::clone(&go_to),
        new_session: start.clone().unwrap_or_else(|| Rc::new(|_, _| {})),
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
        if let Some(start) = start {
            shell.set_new_session(start);
        }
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
    shell
}

#[cfg(test)]
// Los sistemas en los que `tg-vt-ghostty` no está vacío.
#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64"),
))]
mod tests {
    use std::cell::RefCell;

    use gpui::{KeyUpEvent, Keystroke, Modifiers, TestAppContext, VisualTestContext};
    use tg_core::{Command, Event};

    use super::*;
    use crate::testing::{Folder, user_files, wait_until, write_settings};

    /// La ventana con un núcleo de verdad y sin ninguna sesión, cuando se ven sus paneles. `then` la
    /// usa, y al volver se cierra todo.
    fn with_window(
        name: &str,
        new_session: Option<MakeNewSession>,
        cx: &mut TestAppContext,
        then: impl FnOnce(&mut VisualTestContext),
    ) {
        cx.executor().allow_parking();
        let folder = Folder::new(name);
        write_settings(folder.path(), "");
        cx.update(tg_ui::init);
        let core = Arc::new(CoreHandle::start(user_files(folder.path(), []).core).unwrap());
        let events = RefCell::new(core.subscribe());
        cx.update(|cx| {
            let alerts = Alerts::start(cx);
            let surface = Surface::TerminalFirst;
            open(Arc::clone(&core), surface, &alerts, new_session, None, cx).map(drop)
        })
        .unwrap();
        let mut visual = VisualTestContext::from_window(cx.windows()[0], cx);
        let cell = RefCell::new(&mut visual);
        wait_until("que se vea la primera pantalla de la barra", cx, || {
            cell.borrow_mut().debug_bounds("start").is_some()
        });
        then(&mut visual);
        visual.update(|window, _| window.remove_window());
        core.send(Command::Quit);
        wait_until("que se pare", cx, || {
            let mut events = events.borrow_mut();
            std::iter::from_fn(|| events.try_next()).any(|event| event == Event::Stopped)
        });
        // Al cerrarla no queda nadie más con el núcleo.
        cx.run_until_parked();
        assert_eq!(Arc::strong_count(&core), 1);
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
        visual.simulate_keystrokes("escape");
        is_offered
    }

    /// Un cuadro de mentira: abre un diálogo de GPUI Kit y, sin cerrarlo, va a la sesión 77. No sale
    /// en ninguna foto: se ve porque su panel se abre en una pestaña más.
    fn fake_dialog(_: Arc<CoreHandle>, go_to: GoTo, _: &mut Window, _: &mut App) -> StartSession {
        Rc::new(move |window, cx| {
            window.open_dialog(cx, |dialog, _, _| dialog.title("Sesión nueva"));
            go_to(SessionId::new(77), window, cx);
        })
    }

    /// Si está la pestaña de un panel que no es de los de fábrica. Cada uno lleva otro número.
    fn has_new_tab(visual: &mut VisualTestContext) -> bool {
        visual.run_until_parked();
        ["tab-4", "tab-5", "tab-6"].map(|tab| visual.debug_bounds(tab)) != [None; 3]
    }

    /// La barra ocupa la zona de los agentes, que de fábrica está a la izquierda del terminal, debajo
    /// de su pestaña.
    #[gpui::test]
    fn la_barra_esta_en_la_zona_de_los_agentes(cx: &mut TestAppContext) {
        with_window("barra", None, cx, |visual| {
            let bar = visual.debug_bounds("agents").unwrap();
            let [agents, terminal] =
                ["tab-3", "tab-1"].map(|tab| visual.debug_bounds(tab).unwrap());
            assert_eq!(bar.left(), agents.left());
            assert!(bar.right() <= terminal.left() && bar.top() >= agents.bottom());
        });
    }

    /// Los dos sitios que la piden, la barra y la ventana, abren el mismo cuadro, y desde él se va a
    /// la sesión, con el teclado también: el diálogo se cierra y no se lo lleva. La barra, con el
    /// ratón y con el teclado: el foco de su panel es el suyo.
    #[gpui::test]
    fn el_cuadro_de_sesion_nueva_se_abre_desde_los_dos_sitios(cx: &mut TestAppContext) {
        with_window("con-cuadro", Some(fake_dialog), cx, |visual| {
            assert!(is_offered(visual));
            assert!(!has_new_tab(visual));
            let start = visual.debug_bounds("start").unwrap().center();
            for way in ["ratón", "atajo", "barra"] {
                match way {
                    "ratón" => visual.simulate_click(start, Modifiers::none()),
                    "atajo" => press("cmd-n", "ctrl-shift-n", visual),
                    _ => {
                        press("cmd-alt-left", "alt-shift-left", visual);
                        // Un botón actúa al soltar la tecla.
                        let keystroke = Keystroke::parse("enter").unwrap();
                        visual.simulate_keystrokes("enter");
                        visual.simulate_event(KeyUpEvent { keystroke });
                    }
                }
                assert!(has_new_tab(visual), "{way}");
                assert!(!visual.update(|window, cx| window.has_active_dialog(cx)));
                // Cierra el panel que tiene el foco, que es el de esa sesión.
                press("cmd-w", "ctrl-shift-w", visual);
                assert!(!has_new_tab(visual), "{way}");
            }
        });
    }

    /// Mientras no haya cuadro, la acción no se ofrece ni la hace su atajo, y el botón de la barra
    /// no rompe nada.
    #[gpui::test]
    fn sin_cuadro_no_se_ofrece(cx: &mut TestAppContext) {
        with_window("sin-cuadro", None, cx, |visual| {
            assert!(!is_offered(visual));
            press("cmd-n", "ctrl-shift-n", visual);
            let start = visual.debug_bounds("start").unwrap().center();
            visual.simulate_click(start, Modifiers::none());
            assert!(!has_new_tab(visual));
        });
    }
}
