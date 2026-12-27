//! El panel de una sesión dentro de la ventana, con un núcleo de mentira: las fotos y las
//! pantallas se le dan a mano. Con agentes de mentira está en `src/programs/sessions.rs`.

use gpui::{
    Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point, TestAppContext,
};
use tg_core::session::{Can, DetectError, Phase, Resume, SessionError, Stopped, StoreError};
use tg_core::{Command, Error, Event, ProgramExit, Request, SessionCommand};
use tg_terminal_view::TerminalView;
use tg_types::{LayoutNode, PanelSpec, SessionState};
use tg_vt::{GridSize, TermEvent};

use super::*;
use crate::terminal::tests::{Bench, LONG, ONE, exits};
use crate::testing::{agent, info, keys, photo, repeat, row, session, spec, tabs};

/// El panel 5, de la sesión 7, cuyo terminal es también el 7.
const PANEL: PanelSpec = session(5, 7);
const ID: SessionId = SessionId::new(7);
const TERMINAL: TerminalId = TerminalId::new(7);

fn grid() -> GridSize {
    GridSize::new(80, 24).unwrap()
}

/// Una pantalla que se reconoce por su título.
pub(crate) fn screen(title: &str) -> Frame {
    Frame {
        title: title.to_owned(),
        ..Frame::blank(grid())
    }
}

fn ended(code: i32) -> SessionInfo {
    let state = SessionState::Ended {
        exit_code: Some(code),
    };
    agent(7, state)
}

/// Sin terminal, como queda la que para el usuario.
fn closed(mut info: SessionInfo) -> SessionInfo {
    info.terminal = None;
    info
}

/// Lo que miran los tests de los otros módulos.
impl TerminalPanel {
    /// Lo que dice de su sesión, si dice algo.
    pub(crate) fn says(&self) -> Option<String> {
        let note = self.seat.as_ref()?.known.note.as_ref()?;
        Some(match &note.says {
            Says::State(state) => tg_ui::session_label(*state).to_string(),
            Says::Text(text) | Says::Problem(text) => text.to_string(),
        })
    }
}

impl Bench<'_> {
    pub(crate) fn sessions(&mut self, list: impl Into<Vec<SessionInfo>>) {
        self.event(Event::Sessions(photo(list).into()));
    }

    pub(crate) fn opened(&mut self, terminal: u64, title: &str) {
        self.event(Event::Opened {
            terminal: TerminalId::new(terminal),
            screen: screen(title),
        });
    }

    fn view(&mut self, panel: PanelSpec) -> Entity<TerminalView> {
        let panel = self.panel(panel);
        (self.cx).read(|cx| panel.read(cx).program.as_ref().unwrap().view.clone())
    }

    /// El título de la pantalla que se ve en un panel, si se ve alguna.
    pub(crate) fn screen_title(&mut self, panel: PanelSpec) -> Option<String> {
        let panel = self.panel(panel);
        (self.cx).read(|cx| panel.read(cx).screen(cx).map(|screen| screen.title.clone()))
    }

    /// Lo que dice de su sesión.
    pub(crate) fn says(&mut self, panel: PanelSpec) -> Option<String> {
        let panel = self.panel(panel);
        self.cx.read(|cx| panel.read(cx).says())
    }

    pub(crate) fn at(&mut self, selector: &str) -> Point<Pixels> {
        let bounds = self.bounds(selector.to_owned());
        bounds
            .unwrap_or_else(|| panic!("no está {selector}"))
            .center()
    }

    /// Pulsa ahí. `count` es cuántos clics seguidos van con este.
    pub(crate) fn click_at(&mut self, position: Point<Pixels>, count: usize) {
        let (button, modifiers) = (MouseButton::Left, Modifiers::none());
        (self.cx).simulate_mouse_move(position, None, modifiers);
        self.cx.simulate_event(MouseDownEvent {
            position,
            button,
            modifiers,
            click_count: count,
            first_mouse: false,
        });
        self.cx.simulate_event(MouseUpEvent {
            position,
            button,
            modifiers,
            click_count: count,
        });
        self.cx.run_until_parked();
    }

    pub(crate) fn click_on(&mut self, selector: &str) {
        let at = self.at(selector);
        self.click_at(at, 1);
    }

    /// Lleva el ratón ahí y dice si, al rato, sale un texto encima.
    fn has_tooltip(&mut self, at: Point<Pixels>) -> bool {
        let quads = |bench: &mut Self| bench.cx.update(|window, _| window.painted_quads().len());
        self.cx.simulate_mouse_move(at, None, Modifiers::none());
        self.frames(20);
        let before = quads(self);
        self.wait(motion::DELAY_TOOLTIP);
        quads(self) > before
    }

    /// Las órdenes que no son decir qué se ve ni lo que mide.
    pub(crate) fn asked(&mut self) -> Vec<SessionCommand> {
        let mut orders = self.orders();
        orders.retain(|order| {
            let is_told = matches!(
                order,
                SessionCommand::Show { .. }
                    | SessionCommand::SetSize { .. }
                    | SessionCommand::Restore
            );
            !is_told
        });
        orders
    }
}

/// Con el panel de la sesión 7, en marcha, con su pantalla y con el foco. A su derecha, un
/// terminal.
fn running(cx: &mut TestAppContext) -> Bench<'_> {
    let layout = row([(1, LayoutNode::tabs(0, [PANEL])), (1, tabs(0, [1]))]);
    let mut bench = Bench::new(cx, spec(layout));
    bench.open_one();
    bench.sessions([agent(7, SessionState::Working)]);
    bench.opened(7, "ahora");
    bench.sent();
    bench.asked();
    bench.assert_view_focused(PANEL);
    bench
}

// Lo que dice la foto.

/// Caso a caso: lo que se dice, lo que se puede pedir, y si hay a quién escribir.
#[test]
fn lo_que_se_dice_en_cada_caso() {
    use Wish::{Archive, ClosePanel, Resume, StartOver, Stop};
    let own = |list: Vec<SessionInfo>| Some(photo(list));
    let with = |access, problem| {
        Some(Sessions {
            access,
            problem,
            ..Sessions::default()
        })
    };
    let other = |list| {
        let mut photo = photo(list);
        photo.access = Access::OtherApp;
        Some(photo)
    };
    let failed = SessionError::NoFolder("carpeta".into());
    let unreadable = StoreError::Unreadable {
        path: "sessions.json".into(),
        why: "no hay permiso".to_owned(),
    };
    let nothing = |mut info: SessionInfo| {
        info.can = Can::default();
        info
    };
    let gone = Some(("Esta sesión ya no existe", vec![ClosePanel]));
    let after = vec![Resume, Archive, StartOver];
    let cases = [
        (None, false, None),
        (None, true, None),
        (
            with(Access::Loading, None),
            false,
            Some(("Leyendo las sesiones guardadas", vec![])),
        ),
        (
            with(Access::Loading, Some(unreadable)),
            false,
            Some(("No se puede leer «sessions.json»: no hay permiso", vec![])),
        ),
        (with(Access::Loading, None), true, None),
        (own(vec![]), false, gone.clone()),
        // Recién pedida, y todavía no ha salido.
        (own(vec![]), true, None),
        (other(vec![]), false, gone),
        (
            other(vec![ended(3)]),
            false,
            Some((
                "La tiene otra ventana de Termigod, y aquí no se puede usar",
                vec![],
            )),
        ),
        (
            own(vec![info(7, Phase::Creating)]),
            false,
            Some(("Preparando su carpeta", vec![Stop])),
        ),
        (
            own(vec![info(7, Phase::Starting)]),
            false,
            Some(("Lanzando Claude Code", vec![Stop])),
        ),
        (
            own(vec![ended(0)]),
            false,
            Some(("terminada", after.clone())),
        ),
        (
            own(vec![ended(3)]),
            false,
            Some(("terminada (código 3)", after.clone())),
        ),
        // Mientras se quita, por ejemplo.
        (
            own(vec![nothing(ended(3))]),
            false,
            Some(("terminada (código 3)", vec![])),
        ),
        (
            own(vec![info(7, Phase::Stopped(Stopped::Closed))]),
            false,
            Some(("terminada", after.clone())),
        ),
        (
            own(vec![info(7, Phase::Stopped(Stopped::Failed(failed)))]),
            false,
            Some(("No existe la carpeta «carpeta»", after)),
        ),
        (
            own(vec![info(7, Phase::Stopped(Stopped::Interrupted))]),
            false,
            Some((
                "Termigod murió mientras hacía su carpeta. Se quita desde la barra de sesiones",
                vec![ClosePanel],
            )),
        ),
        (own(vec![agent(7, SessionState::Unknown)]), false, None),
        (own(vec![agent(7, SessionState::Working)]), false, None),
        (
            own(vec![agent(7, SessionState::NeedsAnswer { reason: None })]),
            false,
            None,
        ),
        (
            own(vec![agent(
                7,
                SessionState::ReadyForReview { failed: true },
            )]),
            false,
            None,
        ),
        (own(vec![agent(7, SessionState::Idle)]), false, None),
    ];
    for (photo, is_asked, expected) in cases {
        let known = known(photo.as_ref(), ID, is_asked);
        let note = known.note.map(|note| {
            let says = match note.says {
                Says::State(state) => tg_ui::session_label(state).to_string(),
                Says::Text(text) | Says::Problem(text) => text.to_string(),
            };
            (says, note.offers)
        });
        let info = photo.as_ref().and_then(|photo| photo.get(ID));
        let expected = expected.map(|(says, offers)| (says.to_owned(), offers));
        assert_eq!(note, expected, "{info:?} {is_asked}");
        // Hay a quién escribir en las que no dicen nada y están en la foto.
        assert_eq!(known.is_alive, info.is_some() && expected.is_none());
        assert_eq!(known.terminal, info.and_then(|info| info.terminal));
    }

    // Un fallo lleva el icono de error; un estado, el suyo.
    let says = |phase| {
        known(Some(&photo([info(7, phase)])), ID, false)
            .note
            .unwrap()
            .says
    };
    let failed = SessionError::Agent("Codex".to_owned(), DetectError::NotInstalled);
    let failed = says(Phase::Stopped(Stopped::Failed(failed)));
    assert!(matches!(failed, Says::Problem(_)), "{failed:?}");
    assert!(matches!(
        says(Phase::Stopped(Stopped::Closed)),
        Says::State(_)
    ));
    // Que esté en marcha sin terminal no pasa; si pasara, no hay a quién escribir.
    let odd = closed(agent(7, SessionState::Working));
    assert!(!known(Some(&photo([odd])), ID, false).is_alive);
}

/// Un nombre no puede darle la vuelta a lo que lleva detrás, ni partir la línea: va como en la
/// barra de sesiones.
#[test]
fn el_nombre_se_ensena_limpio() {
    for (name, shown) in [
        ("Arreglar el menú", "Arreglar el menú"),
        ("a\u{202E}b\u{2066}c\u{2069}\u{200F}\u{61C}", "abc"),
        ("uno\u{2028}dos\u{2029}", "uno dos"),
        ("  \u{200E} ", "sin nombre"),
    ] {
        let mut one = agent(7, SessionState::Idle);
        one.name = name.to_owned();
        let known = known(Some(&photo([one])), ID, false);
        assert_eq!(known.name.as_deref(), Some(shown));
    }
}

// El panel.

/// Ni abre un terminal ni cierra el suyo, y lo que se teclea va al que dice la foto.
#[gpui::test]
fn no_abre_ni_cierra_nada(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, spec(LayoutNode::tabs(0, [PANEL])));
    bench.sent();
    bench.wait(LONG);
    assert_eq!(bench.sent(), []);
    assert_eq!(bench.title(PANEL), "Sesión");
    assert_eq!(bench.says(PANEL), None);

    bench.sessions([info(7, Phase::Starting)]);
    assert_eq!(bench.title(PANEL), "Tarea 7");
    assert_eq!(bench.says(PANEL).as_deref(), Some("Lanzando Claude Code"));
    assert!(bench.bounds("session-center".to_owned()).is_some());
    bench.sessions([agent(7, SessionState::Unknown)]);
    bench.opened(7, "la primera");
    bench.assert_view_focused(PANEL);
    assert_eq!(bench.id(PANEL), TERMINAL);
    assert_eq!(bench.screen_title(PANEL).as_deref(), Some("la primera"));
    assert_eq!(bench.says(PANEL), None);
    assert_eq!(bench.bounds("session-center".to_owned()), None);

    bench.press("a enter");
    bench.press(&keys("panel.close"));
    let sent = bench.sent();
    let is_layout = |one: &Command| matches!(one, Command::SaveLayout { .. });
    assert!(sent.iter().any(is_layout), "{sent:?}");
    // El que queda en su lugar es un terminal, y ese sí se abre.
    assert_eq!(bench.closes(), []);
    let closes = sent
        .iter()
        .filter(|one| matches!(one, Command::Close { .. }));
    assert_eq!(closes.count(), 0);
    assert_eq!(bench.asked(), []);
}

/// Al acabar el agente se queda lo último que se veía, con cómo ha acabado y qué se puede
/// hacer. Lo que se teclee ahí no hace nada, y el foco no se mueve.
#[gpui::test]
fn acabada_se_queda_y_teclear_no_hace_nada(cx: &mut TestAppContext) {
    let mut bench = running(cx);
    let last = TermUpdate {
        exit: Some(ProgramExit::Code(3)),
        frame: Some(screen("lo último")),
        ..TermUpdate::default()
    };
    // La foto puede llegar antes que lo último que escribió, o después.
    for is_photo_first in [true, false] {
        bench.sessions([agent(7, SessionState::Working)]);
        bench.opened(7, "ahora");
        if is_photo_first {
            bench.sessions([ended(3)]);
        }
        bench.tell(TERMINAL, last.clone());
        bench.sessions([ended(3)]);
        assert_eq!(bench.screen_title(PANEL).as_deref(), Some("lo último"));
        assert_eq!(bench.says(PANEL).as_deref(), Some("terminada (código 3)"));
        assert!(bench.bounds("session-strip".to_owned()).is_some());
    }
    // Dos segundos después de abrirse, un shell que acaba bien se cerraría.
    bench.wait(LONG);
    bench.sent();
    let panels = bench.panels();
    bench.press("enter a space tab shift-tab");
    bench.cx.update(|window, cx| repeat("enter", window, cx));
    bench.assert_view_focused(PANEL);
    assert_eq!(bench.sent(), []);
    assert_eq!(bench.asked(), []);
    assert_eq!(bench.panels(), panels);
    let panel = bench.panel(PANEL);
    assert!(!bench.cx.read(|cx| panel.read(cx).is_running()));
}

/// Tab y Mayús+Tab no se llevan el foco del panel de una sesión sin agente, tenga pantalla o
/// no. Con el agente en marcha son suyas.
#[gpui::test]
fn el_tabulador_no_se_lleva_el_foco(cx: &mut TestAppContext) {
    let mut bench = running(cx);
    for key in ["tab", "shift-tab"] {
        bench.press(key);
        bench.assert_view_focused(PANEL);
    }
    bench.sessions([ended(0)]);
    for key in ["tab", "shift-tab"] {
        bench.press(key);
        bench.assert_view_focused(PANEL);
    }
    bench.sessions([]);
    // Al quitarla se cierra su panel: otro, de una que no está.
    bench.update(|shell, window, cx| shell.go_to_session(SessionId::new(9), window, cx));
    let other = bench.focused().unwrap();
    for key in ["tab", "shift-tab", "tab"] {
        bench.press(key);
        assert_eq!(bench.focused(), Some(other));
    }

    // Tampoco se llega desde fuera a los botones de una acabada.
    bench.sessions([ended(0)]);
    bench.update(|shell, window, cx| shell.go_to_session(ID, window, cx));
    assert!(bench.bounds("wish-archive".to_owned()).is_some());
    assert!(!bench.tab_goes_in());
}

/// Sin agente, la vista deja de quedarse con las teclas aunque nadie le haya dicho a ella que ha
/// acabado: de una que se para puede no llegar nada más.
#[gpui::test]
fn sin_agente_no_se_queda_con_las_teclas(cx: &mut TestAppContext) {
    let mut bench = running(cx);
    assert!(bench.takes("enter", false));
    bench.sessions([closed(ended(0))]);
    assert_eq!(bench.screen_title(PANEL).as_deref(), Some("ahora"));
    assert!(!bench.takes("enter", false));
    // Tampoco si vuelve a llegar su pantalla, como al suscribirse otra vez.
    bench.sessions([ended(0)]);
    bench.opened(7, "ahora");
    assert!(!bench.takes("enter", false));
}

/// Al volver a lanzarla cambia de terminal, y el panel sigue siendo el mismo, con el foco. La
/// vista nueva está desde que lo dice la foto.
#[gpui::test]
fn al_relanzarla_ensena_el_terminal_nuevo(cx: &mut TestAppContext) {
    let mut bench = running(cx);
    let panel = bench.panel(PANEL).entity_id();
    bench.sessions([ended(3)]);
    bench.sessions([closed(info(7, Phase::Starting))]);
    // Mientras se lanza, se sigue viendo lo de antes.
    assert_eq!(bench.screen_title(PANEL).as_deref(), Some("ahora"));
    assert_eq!(bench.says(PANEL).as_deref(), Some("Lanzando Claude Code"));

    let mut again = agent(7, SessionState::Unknown);
    again.terminal = Some(TerminalId::new(20));
    bench.sessions([again.clone()]);
    assert_eq!(bench.id(PANEL), TerminalId::new(20));
    assert_eq!(bench.screen_title(PANEL).as_deref(), Some(""));
    bench.assert_view_focused(PANEL);
    bench.opened(20, "la nueva");
    bench.assert_view_focused(PANEL);
    assert_eq!(bench.screen_title(PANEL).as_deref(), Some("la nueva"));
    assert_eq!(bench.panel(PANEL).entity_id(), panel);
    assert_eq!(bench.says(PANEL), None);
    // Lo del terminal de antes ya no es de nadie.
    bench.tell(TERMINAL, exits(ProgramExit::Code(0)));
    let panel = bench.panel(PANEL);
    assert!(bench.cx.read(|cx| panel.read(cx).is_running()));
    assert_eq!(bench.closes(), []);
}

/// La que se para a la vista deja su última pantalla. La que se para tapada, no: lo que hay es
/// de cuando se tapó.
#[gpui::test]
fn la_que_se_para_tapada_no_ensena_algo_viejo(cx: &mut TestAppContext) {
    let layout = LayoutNode::tabs(0, [PANEL, ONE]);
    let mut bench = Bench::new(cx, spec(layout));
    bench.sessions([agent(7, SessionState::Working)]);
    bench.opened(7, "ahora");
    bench.sessions([closed(ended(0))]);
    assert_eq!(bench.screen_title(PANEL).as_deref(), Some("ahora"));
    assert!(bench.bounds("session-strip".to_owned()).is_some());
    // Es la última que hubo, y taparla después no la quita.
    bench.press(&keys("tab.next"));
    bench.sessions([closed(ended(0)), agent(8, SessionState::Working)]);
    bench.press(&keys("tab.previous"));
    assert_eq!(bench.screen_title(PANEL).as_deref(), Some("ahora"));

    bench.sessions([agent(7, SessionState::Working)]);
    bench.opened(7, "otra vez");
    bench.press(&keys("tab.next"));
    // Al volver, hasta que llega la de ahora se ve la de antes.
    bench.press(&keys("tab.previous"));
    assert_eq!(bench.screen_title(PANEL).as_deref(), Some("otra vez"));
    bench.opened(7, "la de ahora");
    assert_eq!(bench.screen_title(PANEL).as_deref(), Some("la de ahora"));

    bench.press(&keys("tab.next"));
    bench.sessions([closed(ended(0))]);
    bench.press(&keys("tab.previous"));
    assert_eq!(bench.screen_title(PANEL), None);
    assert!(bench.bounds("session-center".to_owned()).is_some());
    assert_eq!(bench.says(PANEL).as_deref(), Some("terminada"));
    assert_eq!(bench.focused(), Some(PANEL));

    // También si al taparla había una pantalla por leer: es de entonces.
    bench.sessions([agent(7, SessionState::Working)]);
    bench.press(&keys("tab.next"));
    bench.opened(7, "por leer");
    bench.sessions([closed(ended(0))]);
    bench.press(&keys("tab.previous"));
    assert_eq!(bench.screen_title(PANEL), None);

    // Y si se destapa y se para antes de que llegue su pantalla.
    bench.sessions([agent(7, SessionState::Working)]);
    bench.opened(7, "y otra");
    bench.press(&keys("tab.next"));
    bench.press(&keys("tab.previous"));
    bench.assert_view_focused(PANEL);
    bench.sessions([closed(ended(0))]);
    assert_eq!(bench.screen_title(PANEL), None);
    assert_eq!(bench.focused(), Some(PANEL));
}

/// Lo que no cambia nada de lo que se ve no repinta nada, y lo que cambia el nombre, solo las
/// pestañas.
#[gpui::test]
fn una_foto_igual_no_repinta(cx: &mut TestAppContext) {
    let mut bench = running(cx);
    let view = bench.view(PANEL);
    let renders = |bench: &mut Bench| bench.cx.read(|cx| view.read(cx).renders());
    bench.wait(LONG);
    let before = renders(&mut bench);
    let mut same = agent(7, SessionState::Working);
    same.git.branch = Some("otra".to_owned());
    same.since = Some(std::time::SystemTime::UNIX_EPOCH);
    bench.sessions([same.clone()]);
    same.phase = Phase::Agent(SessionState::Idle);
    bench.sessions([same.clone(), agent(8, SessionState::Working)]);
    assert_eq!(renders(&mut bench), before);

    same.name = "Con otro nombre".to_owned();
    bench.sessions([same]);
    assert_eq!(bench.title(PANEL), "Con otro nombre");
    assert_eq!(renders(&mut bench), before);
}

/// Ni el título que ponga el agente ni la carpeta que diga salen de su terminal. Otro terminal
/// que se abra a su lado empieza en la carpeta de la sesión.
#[gpui::test]
fn lo_que_escribe_el_agente_no_sale_de_su_terminal(cx: &mut TestAppContext) {
    let mut bench = running(cx);
    let url = if cfg!(windows) {
        "file://x/C:/a/otra"
    } else {
        "file://x/a/otra"
    };
    let update = TermUpdate {
        events: vec![
            TermEvent::Title("SECRETO".to_owned()),
            TermEvent::Cwd(url.to_owned()),
        ],
        frame: Some(screen("SECRETO")),
        ..TermUpdate::default()
    };
    bench.tell(TERMINAL, update);
    bench.wait(LONG);
    assert_eq!(bench.title(PANEL), "Tarea 7");
    bench.press(&keys("terminal.new"));
    let folder = agent(7, SessionState::Idle).folder;
    assert_eq!(bench.opens()[0].cwd, folder);
}

/// Al pasar el ratón por la pestaña de una sesión sale el nombre de su agente, que en marcha no
/// está en ningún otro sitio del panel. En la de un terminal no sale nada.
#[gpui::test]
fn la_pestana_dice_que_agente_es(cx: &mut TestAppContext) {
    let mut bench = running(cx);
    for (tab, has_tooltip) in [("tab-1", false), ("tab-5", true)] {
        let tab = bench.bounds(tab.to_owned()).unwrap();
        let title = gpui::point(tab.left() + gpui::px(40.), tab.center().y);
        assert_eq!(bench.has_tooltip(title), has_tooltip, "{tab:?}");
    }
}

/// Cada botón manda lo suyo, y un segundo clic seguido no cuenta: cae en lo que haya salido en
/// su sitio.
#[gpui::test]
fn cada_boton_pide_lo_suyo(cx: &mut TestAppContext) {
    let mut bench = running(cx);
    let session = ID;
    let resume = |what| SessionCommand::Resume { session, what };
    bench.sessions([ended(3)]);
    for (button, order) in [
        ("wish-resume", resume(Resume::Previous)),
        ("wish-start-over", resume(Resume::New)),
        ("wish-archive", SessionCommand::Archive { session }),
    ] {
        let at = bench.at(button);
        bench.click_at(at, 2);
        assert_eq!(bench.asked(), [], "{button}");
        bench.click_at(at, 1);
        assert_eq!(bench.asked(), [order], "{button}");
        bench.assert_view_focused(PANEL);
    }
    bench.sessions([closed(info(7, Phase::Starting))]);
    bench.click_on("wish-stop");
    assert_eq!(bench.asked(), [SessionCommand::Stop { session }]);

    // Lo que no deja la foto no sale. Y «Empezar otra» no queda pegado a «Reanudar».
    bench.sessions([ended(3)]);
    let [resume, archive, over] =
        ["wish-resume", "wish-archive", "wish-start-over"].map(|one| bench.at(one));
    assert!(resume.x < archive.x && archive.x < over.x);
    let mut busy = ended(3);
    busy.can = Can::default();
    bench.sessions([busy]);
    assert_eq!(bench.bounds("wish-resume".to_owned()), None);
    assert_eq!(bench.bounds("session-hint".to_owned()), None);
}

/// Lo que se pierde al empezar otra se dice antes: sale al pasar el ratón por su botón, y en los
/// demás no sale nada. El botón del kit da ese mismo texto como descripción a un lector de pantalla
/// (`gpui-component`, `src/button/button.rs`).
#[gpui::test]
fn empezar_otra_avisa_de_lo_que_se_pierde(cx: &mut TestAppContext) {
    use Wish::{Archive, ClosePanel, Resume, StartOver, Stop};
    let warning = StartOver.warning().unwrap();
    assert!(warning.contains("ya no se podrá reanudar"));
    for wish in [Resume, Archive, Stop, ClosePanel] {
        assert_eq!(wish.warning(), None);
    }

    let mut bench = running(cx);
    bench.sessions([ended(3)]);
    bench.wait(LONG);
    for wish in [Resume, Archive, StartOver] {
        let at = bench.at(wish.name());
        let has_warning = wish.warning().is_some();
        assert_eq!(bench.has_tooltip(at), has_warning, "{wish:?}");
    }
}

/// La tira y el centro dicen con qué teclas se llega a eso sin ratón, y son las que valen de
/// verdad.
#[gpui::test]
fn dice_como_se_hace_sin_raton(cx: &mut TestAppContext) {
    let mut bench = running(cx);
    let shown = |bench: &mut Bench| {
        let keys = bench.cx.update(|_, cx| keys::in_window(&OpenPalette, cx));
        assert_eq!(
            bench.bounds("session-hint".to_owned()).is_some(),
            keys.is_some()
        );
        keys
    };
    bench.sessions([ended(3)]);
    let serie = if cfg!(target_os = "macos") {
        "⇧⌘P"
    } else {
        "Ctrl+Mayús+P"
    };
    assert_eq!(shown(&mut bench).as_deref(), Some(serie));

    let binding = |keys: &str, action: Option<&str>| {
        let action = action.map_or(tg_settings::Binding::Unbound, |name| {
            tg_settings::Binding::Action(name.parse().unwrap())
        });
        (keys.parse().unwrap(), action)
    };
    let palette = crate::actions::PALETTE;
    let serie = if cfg!(target_os = "macos") {
        "shift+super+p"
    } else {
        "ctrl+shift+p"
    };
    for (own, expected) in [
        (vec![binding(serie, None)], None),
        (vec![binding(serie, Some("panel.close"))], None),
        (
            vec![binding(serie, None), binding("f6", Some(palette))],
            Some("F6"),
        ),
    ] {
        let settings = tg_settings::Settings {
            keybindings: own.into_iter().collect(),
            ..tg_settings::Settings::default()
        };
        bench.settings(settings);
        assert_eq!(shown(&mut bench).as_deref(), expected);
    }
}

/// Copiar de una que se ha parado no se puede, y se dice: su pantalla se sigue viendo.
#[gpui::test]
fn copiar_de_una_parada_lo_dice(cx: &mut TestAppContext) {
    let mut bench = running(cx);
    bench.sessions([closed(ended(0))]);
    let error = Error {
        request: Request::ReadText(TERMINAL),
        detail: "ya está cerrado".to_owned(),
        gone: true,
    };
    bench.event(Event::Error(error.clone()));
    let notices = bench.update(|shell, _, _| shell.notice_texts());
    assert_eq!(notices.len(), 1);
    assert!(notices[0].ends_with("ya está cerrado"), "{notices:?}");
    // Lo demás que se cruza con el cierre, no: es lo normal.
    bench.update(|shell, window, cx| shell.close(PANEL, window, cx));
    let gone = Error {
        request: Request::Resize(TERMINAL),
        ..error
    };
    bench.event(Event::Error(gone));
    let notices = bench.update(|shell, _, _| shell.notice_texts());
    assert_eq!(notices, [""; 0]);
}

/// Un fallo largo se lee entero, y los botones pasan a la línea de abajo.
#[gpui::test]
fn un_texto_largo_se_lee_entero(cx: &mut TestAppContext) {
    let mut bench = running(cx);
    bench.sessions([ended(3)]);
    let strip = |bench: &mut Bench| {
        bench.wait(LONG);
        bench
            .bounds("session-strip".to_owned())
            .unwrap()
            .size
            .height
    };
    assert_eq!(strip(&mut bench), sizes::BAR_HEIGHT);
    let long = format!("/{}", "carpeta-larga/".repeat(30));
    let why = SessionError::NoFolder(long.into());
    let info = info(7, Phase::Stopped(Stopped::Failed(why)));
    bench.sessions([closed(info)]);
    assert!(strip(&mut bench) > sizes::BAR_HEIGHT * 2.);
    let (strip, button) = ("session-strip", "wish-resume");
    let bounds = [strip, button].map(|one| bench.bounds(one.to_owned()).unwrap());
    assert!(bounds[1].bottom() <= bounds[0].bottom());
    assert!(bounds[1].right() <= bounds[0].right());
}
