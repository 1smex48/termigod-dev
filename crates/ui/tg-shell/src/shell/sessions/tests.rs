//! Lo que la ventana le dice al núcleo de las sesiones, y cómo se va a una. El núcleo es de
//! mentira.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{Subscription, TestAppContext, WindowVisibility, point, px, size};
use tg_core::session::{Phase, SessionError, Stopped};
use tg_core::{Event, SessionCommand};
use tg_types::{Axis, LayoutNode, LayoutSpec, PanelId, SessionState, Surface};

use super::*;
use crate::terminal::tests::{Bench, ONE};
use crate::testing::{Random, agent, column, info, keys, row, session, spec, tabs, terminal};

const AGENTS: PanelSpec = PanelSpec::new(PanelId::new(50), PanelKind::Agents);
const EDITOR: PanelSpec = PanelSpec::new(PanelId::new(51), PanelKind::Editor);

/// Dos sesiones a la vista, cada una con su terminal detrás o al lado, y la zona de los agentes.
fn two() -> LayoutSpec {
    spec(row([
        (1, LayoutNode::tabs(0, [AGENTS])),
        (2, LayoutNode::tabs(0, [session(5, 7), ONE])),
        (2, LayoutNode::tabs(0, [session(6, 8)])),
    ]))
}

/// La ventana con esa disposición, y delante de las demás.
fn front(cx: &mut TestAppContext, layout: LayoutSpec) -> Bench<'_> {
    let bench = Bench::new(cx, layout);
    bench.cx.update(|window, _| window.activate_window());
    bench.cx.run_until_parked();
    bench
}

fn working(ids: impl IntoIterator<Item = u64>) -> Vec<SessionInfo> {
    let sessions = ids.into_iter();
    sessions
        .map(|id| agent(id, SessionState::Working))
        .collect()
}

fn id(raw: u64) -> SessionId {
    SessionId::new(raw)
}

fn show(ids: impl IntoIterator<Item = u64>, in_front: bool) -> SessionCommand {
    SessionCommand::Show {
        sessions: ids.into_iter().map(id).collect(),
        in_front,
    }
}

/// Lo que miran los tests de los otros módulos.
impl Shell {
    pub(crate) fn photo(&self) -> Option<&Sessions> {
        self.sessions.photo()
    }

    pub(crate) fn panel_of(&self, session: SessionId) -> Option<PanelSpec> {
        self.layouts.panel_of(session)
    }
}

impl Bench<'_> {
    /// Los `Show` desde la última vez.
    fn shows(&mut self) -> Vec<SessionCommand> {
        let mut orders = self.orders();
        orders.retain(|order| matches!(order, SessionCommand::Show { .. }));
        orders
    }

    fn go_to(&mut self, session: u64) {
        self.update(|shell, window, cx| shell.go_to_session(id(session), window, cx));
    }

    fn focus_on(&mut self, panel: PanelSpec) {
        self.update(|shell, window, cx| {
            let handle = shell.panels.get(panel).unwrap().target(cx);
            handle.focus(window, cx);
        });
    }

    fn close(&mut self, panel: PanelSpec) {
        self.update(|shell, window, cx| shell.close(panel, window, cx));
    }

    fn notices(&mut self) -> Vec<String> {
        self.update(|shell, _, _| shell.notice_texts())
    }

    fn fail(&mut self, request: Request, gone: bool) {
        self.event(Event::Error(Error {
            request,
            detail: "no quiere".to_owned(),
            gone,
        }));
    }

    /// Apunta lo que se cuenta de con qué sesión está el usuario.
    fn follow_current(&mut self) -> (Rc<RefCell<Vec<Option<u64>>>>, Subscription) {
        let told = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&told);
        let shell = self.shell.clone();
        let subscription = self.cx.update(|_, cx| {
            cx.subscribe(&shell, move |_, event: &SessionFocused, _| {
                log.borrow_mut().push(event.0.map(SessionId::get));
            })
        });
        (told, subscription)
    }
}

// Qué se ve.

/// Todas las que se ven, y ninguna más, cada vez que cambia algo, y una sola vez cada cosa.
#[gpui::test]
fn dice_siempre_todas_las_que_se_ven(cx: &mut TestAppContext) {
    let mut bench = front(cx, two());
    assert_eq!(bench.shows().last(), Some(&show([7, 8], true)));

    // Taparla con otra pestaña, y destaparla.
    bench.focus_on(session(5, 7));
    bench.press(&keys("tab.next"));
    assert_eq!(bench.shows(), [show([8], true)]);
    bench.press(&keys("tab.previous"));
    assert_eq!(bench.shows(), [show([7, 8], true)]);

    // Abrir otra pestaña encima, dividir, cambiar de disposición y volver.
    bench.press(&keys("terminal.new"));
    assert_eq!(bench.shows(), [show([8], true)]);
    bench.press(&keys("panel.close"));
    bench.focus_on(session(6, 8));
    bench.press(&keys("panel.split_right"));
    bench.press(&keys("layout.editor_first"));
    bench.press(&keys("layout.terminal_first"));
    let shows = bench.shows();
    let last = shows.last().cloned();
    assert!(shows.contains(&show([], false)), "{shows:?}");
    let now = bench.layout();
    let seen = tree::shown(&now).filter_map(session_of).map(SessionId::get);
    assert_eq!(last, Some(show(seen, true)));

    // Llevarse una encima de la otra.
    bench.go_to(7);
    assert_eq!(bench.shows().last(), Some(&show([7, 8], true)));
    let title = |bench: &mut Bench, tab: &str| {
        let tab = bench.bounds(tab.to_owned()).unwrap();
        // Lejos de la cruz.
        point(tab.left() + px(12.), tab.center().y)
    };
    let (tab, body) = (title(&mut bench, "tab-6"), title(&mut bench, "tab-5"));
    let button = gpui::MouseButton::Left;
    let none = gpui::Modifiers::none();
    bench.cx.simulate_mouse_move(tab, None, none);
    bench.cx.simulate_mouse_down(tab, button, none);
    for step in [0.3, 0.6, 1.] {
        let at = point(tab.x + (body.x - tab.x) * step, body.y);
        bench.cx.simulate_mouse_move(at, button, none);
    }
    bench.cx.simulate_mouse_up(body, button, none);
    bench.cx.run_until_parked();
    assert_eq!(bench.shows().last(), Some(&show([8], true)));

    bench.close(session(6, 8));
    let shows = bench.shows();
    assert!(!shows.last().unwrap().eq(&show([8], true)), "{shows:?}");
    // Lo que no cambia qué se ve no manda nada.
    bench.press(&keys("panel.focus_right"));
    bench.sessions(working([7]));
    bench.cx.simulate_resize(size(px(1500.), px(900.)));
    assert_eq!(bench.shows(), []);
}

/// Con la ventana detrás se siguen viendo; escondida, ninguna. Al volver, las que había.
#[gpui::test]
fn la_ventana_detras_y_escondida(cx: &mut TestAppContext) {
    let mut bench = front(cx, two());
    bench.shows();
    bench.cx.deactivate_window();
    assert_eq!(bench.shows(), [show([7, 8], false)]);
    let visibility = |bench: &mut Bench, visibility| {
        bench.cx.simulate_visibility_change(visibility);
        bench.cx.run_until_parked();
    };
    visibility(&mut bench, WindowVisibility::Hidden);
    assert_eq!(bench.shows(), [show([], false)]);
    visibility(&mut bench, WindowVisibility::Visible);
    assert_eq!(bench.shows(), [show([7, 8], false)]);
    bench.cx.update(|window, _| window.activate_window());
    bench.cx.run_until_parked();
    assert_eq!(bench.shows(), [show([7, 8], true)]);
}

/// Sin ninguna a la vista desde el principio no se dice nada, esté la ventana delante o no.
#[gpui::test]
fn sin_sesiones_no_se_dice_nada(cx: &mut TestAppContext) {
    let mut bench = front(cx, spec(tabs(0, [1])));
    bench.press(&keys("terminal.new"));
    bench.cx.deactivate_window();
    bench.sessions(working([7]));
    assert_eq!(bench.shows(), []);
}

/// Haga lo que haga el usuario, lo último que se ha dicho es lo que se ve.
#[gpui::test]
fn al_azar_lo_ultimo_dicho_es_lo_que_se_ve(cx: &mut TestAppContext) {
    let mut bench = front(cx, two());
    let mut told = show([], false);
    for seed in 0..2 {
        let mut random = Random::new(seed);
        for step in 0..30 {
            let panels = bench.panels();
            let some = panels[random.below(panels.len())];
            match random.below(8) {
                0 => bench.close(some),
                1 | 2 => bench.go_to(7 + random.below(4) as u64),
                3 => bench.press(&keys("tab.next")),
                4 => bench.press(&keys("panel.split_down")),
                5 => {
                    let surface = Surface::ALL[random.below(3)];
                    bench.update(|shell, window, cx| shell.show(surface, window, cx));
                }
                6 => {
                    let some: Vec<_> = (7..11).filter(|_| random.below(4) > 0).collect();
                    bench.sessions(working(some));
                }
                _ => bench.press(&keys("layout.reset")),
            }
            told = bench.shows().pop().unwrap_or(told);
            let now = bench.layout();
            let seen = tree::shown(&now).filter_map(session_of).map(SessionId::get);
            let seen: Vec<_> = seen.collect();
            let in_front = !seen.is_empty();
            assert_eq!(told, show(seen, in_front), "semilla {seed}, paso {step}");
            // Cada sesión, en un solo panel.
            let all = now.panels().filter_map(|panel| session_of(*panel));
            let mut all: Vec<_> = all.collect();
            let count = all.len();
            all.sort();
            all.dedup();
            assert_eq!(all.len(), count, "semilla {seed}, paso {step}");
        }
    }
}

// El tamaño, y reanudar.

/// Primero lo que miden y después que se reanuden, una sola vez. Lo que miden es lo que mide un
/// panel de los suyos, y se vuelve a decir si cambia.
#[gpui::test]
fn dice_lo_que_miden_y_las_reanuda(cx: &mut TestAppContext) {
    let layout = spec(row([(1, tabs(0, [1])), (1, LayoutNode::tabs(0, [EDITOR]))]));
    let mut bench = front(cx, layout);
    let sizes = |orders: &[SessionCommand]| -> Vec<_> {
        let sizes = orders.iter().filter_map(|order| match order {
            SessionCommand::SetSize { size, .. } => Some(*size),
            _ => None,
        });
        sizes.collect()
    };
    let orders = bench.orders();
    let at = |wanted: fn(&SessionCommand) -> bool| orders.iter().position(wanted);
    let sized = at(|order| matches!(order, SessionCommand::SetSize { .. })).unwrap();
    let restored = at(|order| *order == SessionCommand::Restore).unwrap();
    assert!(sized < restored, "{orders:?}");
    // Se abriría en una pestaña junto al terminal, que mide eso.
    let opened = bench.opens()[0].size;
    let told = sizes(&orders);
    assert!(
        told[0].cols().abs_diff(opened.cols()) <= 1,
        "{told:?} {opened:?}"
    );
    assert_eq!(told[0].rows(), opened.rows());
    assert_eq!(told.len(), 1);

    bench.press(&keys("panel.split_right"));
    bench.cx.simulate_resize(size(px(1000.), px(500.)));
    bench.press(&keys("layout.editor_first"));
    let mut settings = tg_settings::Settings::default();
    settings.font.size = tg_settings::FontSize::new(28.).unwrap();
    bench.orders();
    bench.settings(settings);
    let orders = bench.orders();
    assert_eq!(sizes(&orders).len(), 1, "{orders:?}");
    // Mover el foco no lo cambia.
    bench.press(&keys("panel.focus_right"));
    bench.press(&keys("panel.focus_up"));
    let orders = bench.orders();
    assert_eq!(sizes(&orders), []);
    assert!(!orders.contains(&SessionCommand::Restore));
}

/// Si no cabe ni una letra se reanudan igual: el tamaño se dirá después.
#[gpui::test]
fn sin_sitio_se_reanudan_igual(cx: &mut TestAppContext) {
    let mut bench = front(cx, spec(tabs(0, [1])));
    // Con la ventana ya abierta no se puede volver atrás: otra vista, en una ventana así.
    bench.orders();
    bench.cx.simulate_resize(size(px(300.), px(45.)));
    bench.cx.run_until_parked();
    bench.update(|shell, window, cx| {
        shell.sessions = Followed::default();
        shell.follow(window, cx);
    });
    assert_eq!(bench.orders(), [SessionCommand::Restore]);
    bench.cx.simulate_resize(size(px(300.), px(300.)));
    let orders = bench.orders();
    assert_eq!(orders.len(), 1, "{orders:?}");
    assert!(matches!(orders[0], SessionCommand::SetSize { .. }));
}

// Ir a una.

/// A la vista, tapada, en otra disposición y sin panel: el foco acaba en ella, y es siempre el
/// mismo panel.
#[gpui::test]
fn ir_a_una_sesion(cx: &mut TestAppContext) {
    let mut bench = front(cx, two());
    bench.sessions(working([7, 8, 9]));
    bench.opened(7, "siete");
    bench.opened(8, "ocho");
    bench.go_to(8);
    bench.assert_view_focused(session(6, 8));
    bench.go_to(8);
    bench.assert_view_focused(session(6, 8));

    bench.focus_on(session(5, 7));
    bench.press(&keys("tab.next"));
    let hidden = bench.panel(session(5, 7)).entity_id();
    bench.go_to(7);
    bench.assert_view_focused(session(5, 7));
    assert_eq!(bench.layout(), two());

    // En la de fábrica del editor no hay ninguna sesión: junto a su terminal.
    bench.press(&keys("layout.editor_first"));
    bench.go_to(7);
    assert_eq!(bench.focused(), Some(session(5, 7)));
    assert_eq!(bench.panel(session(5, 7)).entity_id(), hidden);
    let count = |bench: &mut Bench| bench.panels().len();
    assert_eq!(count(&mut bench), 4);
    // Una sin panel en ninguna, en una pestaña detrás de la que tiene el foco.
    bench.go_to(9);
    let new = bench.focused().unwrap();
    assert_eq!(session_of(new), Some(id(9)));
    let layout = bench.layout();
    let groups = tree::groups(&layout);
    let group = groups.iter().find(|group| group.panels.contains(&new));
    let at = |panel| group.unwrap().panels.iter().position(|one| *one == panel);
    assert_eq!(at(new), at(session(5, 7)).map(|at| at + 1));
    bench.press(&keys("layout.terminal_first"));
    assert_eq!(bench.layout(), two());
    assert_eq!(bench.opens().len(), 1);
}

/// Con la paleta abierta, se cierra: se teclea en la sesión a la que se va.
#[gpui::test]
fn ir_a_una_cierra_la_paleta(cx: &mut TestAppContext) {
    let mut bench = front(cx, two());
    bench.sessions(working([7, 8]));
    bench.opened(8, "ocho");
    bench.focus_on(session(5, 7));
    bench.press(&keys("palette.open"));
    assert!(bench.update(|shell, _, _| shell.open_palette().is_some()));
    bench.go_to(8);
    assert!(bench.update(|shell, _, _| shell.open_palette().is_none()));
    bench.assert_view_focused(session(6, 8));
}

/// Una que se acaba de pedir se abre sin que esté en ninguna foto, y no dice que no existe. Si no
/// llega a existir, su panel se va y se dice por qué. Dos seguidas no se estorban.
#[gpui::test]
fn una_recien_pedida(cx: &mut TestAppContext) {
    let mut bench = front(cx, two());
    for photo in [None, Some(working([7, 8]))] {
        if let Some(photo) = photo {
            bench.sessions(photo);
        }
        let before = bench.panels();
        bench.go_to(20);
        bench.go_to(21);
        let panels = bench.panels();
        let new = |raw| {
            let mut panels = panels.iter().copied();
            panels
                .find(|panel| session_of(*panel) == Some(id(raw)))
                .unwrap()
        };
        let (one, other) = (new(20), new(21));
        assert_eq!(bench.focused(), Some(other));
        // La foto que llega ahora puede ser de antes de pedirlas.
        bench.sessions(working([7, 8]));
        assert_eq!([bench.says(one), bench.says(other)], [None, None]);

        // Una falla sin haber salido nunca. Un error de una que sí está no cierra nada.
        bench.fail(Request::CreateSession(id(20)), false);
        bench.fail(Request::CreateSession(id(7)), false);
        assert!(!bench.panels().contains(&one));
        assert_eq!(bench.focused(), Some(other));
        assert_eq!(bench.notices()[0], "No se pudo crear la sesión: no quiere");
        // La otra sale, y si la para el usuario mientras nace, deja de estar.
        let mut list = working([7, 8]);
        list.push(info(21, Phase::Creating));
        bench.sessions(list);
        assert_eq!(bench.says(other).as_deref(), Some("Preparando su carpeta"));
        bench.sessions(working([7, 8]));
        assert_eq!(bench.panels(), before);
        while let Some(at) = bench.bounds("dismiss-0".to_owned()) {
            bench.click_at(at.center(), 1);
        }
    }
}

/// Si se pierde la respuesta, el panel de una pedida no se queda en blanco para siempre. Si se
/// cae quien las lleva, se va.
#[gpui::test]
fn una_pedida_de_la_que_no_se_sabe_nada(cx: &mut TestAppContext) {
    let mut bench = front(cx, two());
    bench.sessions(working([7, 8]));
    bench.go_to(20);
    let panel = bench.focused().unwrap();
    bench.event(Event::Lost(3));
    assert_eq!(
        bench.says(panel).as_deref(),
        Some("Esta sesión ya no existe")
    );
    // Resulta que sí.
    bench.sessions(working([7, 8, 20]));
    assert_eq!(bench.says(panel), None);

    bench.go_to(21);
    let asked = bench.focused().unwrap();
    bench.fail(Request::LoadSessions, false);
    let panels = bench.panels();
    assert!(!panels.contains(&asked) && panels.contains(&panel));
    assert_eq!(
        bench.notices(),
        ["No se pudo llevar las sesiones: no quiere"]
    );
}

/// Un panel guardado de una que ya no existe se abre sin romper nada, lo dice y se puede cerrar.
#[gpui::test]
fn una_guardada_que_ya_no_existe(cx: &mut TestAppContext) {
    let mut bench = front(cx, two());
    bench.sessions(working([8]));
    let gone = session(5, 7);
    assert_eq!(
        bench.says(gone).as_deref(),
        Some("Esta sesión ya no existe")
    );
    assert_eq!(bench.layout(), two());
    bench.click_on("wish-close-panel");
    assert!(!bench.panels().contains(&gone));
    assert_eq!(bench.asked(), []);
}

/// Un archivo con dos paneles de la misma sesión se queda con uno: el terminal no se puede ver en
/// dos vistas a la vez.
#[gpui::test]
fn dos_paneles_de_la_misma_son_uno(cx: &mut TestAppContext) {
    let twice = spec(column([
        (1, LayoutNode::tabs(0, [session(5, 7)])),
        (1, LayoutNode::tabs(0, [session(6, 7)])),
    ]));
    let mut bench = front(cx, twice);
    assert_eq!(bench.panels(), [session(5, 7)]);
    assert_eq!(bench.shows().last(), Some(&show([7], true)));
}

// Lo que cambia sin que lo pida la ventana.

/// Al quitar o archivar una sesión se cierra su panel, se vea o no. Una que ya estaba archivada
/// se puede tener abierta.
#[gpui::test]
fn quitar_o_archivar_cierra_su_panel(cx: &mut TestAppContext) {
    let mut bench = front(cx, two());
    let archived = |raw| {
        let mut session = info(raw, Phase::Stopped(Stopped::Closed));
        session.archived = true;
        session
    };
    bench.sessions([archived(7), agent(8, SessionState::Idle)]);
    assert!(bench.panels().contains(&session(5, 7)));
    bench.focus_on(session(6, 8));
    bench.press(&keys("layout.agents_first"));
    bench.sessions([archived(7), archived(8)]);
    bench.press(&keys("layout.terminal_first"));
    assert!(!bench.panels().contains(&session(6, 8)));
    bench.sessions([]);
    assert!(!bench.panels().contains(&session(5, 7)));
    assert_eq!(bench.asked(), []);
    // Mientras se leen viene vacía, y eso no es que se hayan quitado.
    bench.sessions(working([9]));
    bench.go_to(9);
    let loading = Sessions::default();
    bench.event(Event::Sessions(loading.into()));
    let panels = bench.panels();
    assert!(panels.iter().any(|one| session_of(*one) == Some(id(9))));
}

/// Con qué sesión está el usuario: la del foco. En la zona de los agentes sigue siendo la última,
/// mientras se vea; en un terminal o en el editor, ninguna.
#[gpui::test]
fn con_que_sesion_esta_el_usuario(cx: &mut TestAppContext) {
    let mut bench = front(cx, two());
    let (told, _subscription) = bench.follow_current();
    let after = |bench: &mut Bench, what: &str, expected: &[Option<u64>]| {
        bench.cx.run_until_parked();
        assert_eq!(std::mem::take(&mut *told.borrow_mut()), expected, "{what}");
    };
    bench.sessions(working([7, 8]));
    bench.focus_on(session(6, 8));
    after(&mut bench, "la otra", &[Some(8)]);
    bench.focus_on(AGENTS);
    after(&mut bench, "la zona de los agentes", &[]);
    bench.press(&keys("palette.open"));
    bench.press("escape");
    after(&mut bench, "la paleta", &[]);
    bench.go_to(7);
    after(&mut bench, "ir a una", &[Some(7)]);
    bench.press(&keys("tab.next"));
    after(&mut bench, "un terminal", &[None]);
    bench.go_to(7);
    after(&mut bench, "volver", &[Some(7)]);
    // Deja de verse con el foco en otro sitio.
    bench.focus_on(AGENTS);
    bench.update(|shell, window, cx| {
        let spec = shell.layouts.current().unwrap().clone();
        let next = tree::turn(&spec, session(5, 7), true).unwrap();
        let id = shell.panels.get(next).unwrap();
        let id = gpui_component::dock::BasePanelView::panel_id(id, cx);
        (shell.area).update(cx, |area, cx| area.select_panel(id, window, cx));
    });
    after(&mut bench, "taparla", &[None]);
    bench.go_to(8);
    after(&mut bench, "ir a la otra", &[Some(8)]);
    bench.close(session(6, 8));
    // Lo hereda un terminal o la otra sesión.
    let focused = bench.focused().and_then(session_of).map(SessionId::get);
    after(&mut bench, "cerrarla", &[focused]);
}

/// Los errores de una sesión: se callan si ya no existe, y el de reanudar, si lo dice su panel. Se
/// van cuando vuelve a estar en marcha o deja de existir, y al volver a pedir algo.
#[gpui::test]
fn los_errores_de_una_sesion(cx: &mut TestAppContext) {
    let mut bench = front(cx, two());
    let ended = |raw| agent(raw, SessionState::Ended { exit_code: Some(1) });
    let failed = |raw| {
        let why = SessionError::Busy;
        info(raw, Phase::Stopped(Stopped::Failed(why)))
    };
    let resume = |raw| Request::ResumeSession(id(raw));
    bench.sessions([ended(7), agent(8, SessionState::Idle)]);
    bench.fail(Request::StopSession(id(7)), true);
    bench.fail(resume(7), true);
    assert_eq!(bench.notices(), [""; 0]);

    // Se ha caído quien las lleva y ya no hay fotos: pulsar «Reanudar» no puede quedar en nada.
    bench.fail(resume(7), false);
    let text = "No se pudo reanudar la sesión: no quiere";
    assert_eq!(bench.notices(), [text]);
    bench.click_on("wish-resume");
    assert_eq!(bench.notices(), [""; 0]);

    // Lo dice ya el panel, si se ve.
    bench.sessions([failed(7), agent(8, SessionState::Working)]);
    bench.fail(resume(7), false);
    assert_eq!(bench.notices(), [""; 0]);
    bench.focus_on(session(5, 7));
    bench.press(&keys("tab.next"));
    bench.fail(resume(7), false);
    assert_eq!(bench.notices(), [text]);
    // De otra que no cambia, el aviso sigue.
    bench.sessions([failed(7), agent(8, SessionState::Idle)]);
    assert_eq!(bench.notices(), [text]);
    bench.sessions([agent(7, SessionState::Idle), agent(8, SessionState::Idle)]);
    assert_eq!(bench.notices(), [""; 0]);

    bench.fail(Request::ArchiveSession(id(8)), false);
    assert_eq!(bench.notices().len(), 1);
    bench.sessions([agent(7, SessionState::Idle)]);
    assert_eq!(bench.notices(), [""; 0]);
}

/// La zona de los agentes no baja de 200 px por mucho que se arrastre su borde, y al ensanchar la
/// ventana recupera su parte aunque se haya movido otro.
#[gpui::test]
fn el_ancho_minimo_de_los_agentes(cx: &mut TestAppContext) {
    let layout = spec(row([
        (18, LayoutNode::tabs(0, [AGENTS])),
        (52, tabs(0, [1])),
        (30, tabs(0, [2])),
    ]));
    let mut bench = front(cx, layout.clone());
    bench.cx.simulate_resize(size(px(800.), px(600.)));
    bench.cx.run_until_parked();
    let left = |bench: &mut Bench, tab: &str| bench.bounds(tab.to_owned()).unwrap().left();
    let near = |a: gpui::Pixels, b: f32| (a - px(b)).abs() <= px(1.5);
    let at = left(&mut bench, "tab-1");
    assert!(near(at, 200.), "{at:?}");
    assert_eq!(bench.layout(), layout);

    let drag = |bench: &mut Bench, from: gpui::Pixels, to: f32| {
        let (button, none) = (gpui::MouseButton::Left, gpui::Modifiers::none());
        let from = point(from, px(300.));
        bench.cx.simulate_mouse_move(from, None, none);
        bench.cx.simulate_mouse_down(from, button, none);
        for step in 1..=5 {
            let x = from.x + (px(to) - from.x) * (step as f32 / 5.);
            bench
                .cx
                .simulate_mouse_move(point(x, px(300.)), button, none);
        }
        bench
            .cx
            .simulate_mouse_up(point(px(to), px(300.)), button, none);
        bench.cx.run_until_parked();
    };
    // El de los otros dos.
    let border = left(&mut bench, "tab-2");
    drag(&mut bench, border, 600.);
    assert!(near(left(&mut bench, "tab-2"), 600.));
    bench.cx.simulate_resize(size(px(1920.), px(600.)));
    bench.cx.run_until_parked();
    assert!(near(left(&mut bench, "tab-1"), 345.6));

    // El suyo, dos veces hasta el mismo sitio, por debajo del mínimo.
    bench.cx.simulate_resize(size(px(800.), px(600.)));
    bench.cx.run_until_parked();
    for _ in 0..2 {
        let border = left(&mut bench, "tab-1");
        drag(&mut bench, border, 140.);
        let at = left(&mut bench, "tab-1");
        assert!(near(at, 200.), "{at:?}");
    }
    let LayoutNode::Split(root) = bench.layout().root().clone() else {
        panic!("no es una división");
    };
    assert_eq!(root.axis, Axis::Horizontal);
}

/// Volver a la disposición de fábrica conserva las sesiones, con los terminales.
#[gpui::test]
fn la_de_fabrica_conserva_las_sesiones(cx: &mut TestAppContext) {
    let layout = spec(row([
        (1, LayoutNode::tabs(1, [terminal(1), session(5, 7)])),
        (1, LayoutNode::tabs(0, [session(6, 8)])),
    ]));
    let mut bench = front(cx, layout);
    bench.sessions(working([7, 8]));
    bench.opened(8, "ocho");
    bench.focus_on(session(6, 8));
    bench.press(&keys("layout.reset"));
    bench.assert_view_focused(session(6, 8));
    let panels = bench.panels();
    for panel in [terminal(1), session(5, 7), session(6, 8)] {
        assert!(panels.contains(&panel), "{panels:?}");
    }
    assert_eq!(bench.shows().last(), Some(&show([8], true)));
}
