//! Los paneles de sesión de extremo a extremo: el núcleo de verdad y `fake-agent` haciendo de
//! agente. Las sesiones van en carpetas sueltas, sin git, que no hace falta para nada de esto.

use std::ffi::OsString;

use tg_core::SessionCommand;
use tg_core::session::{Access, AgentId, NewSession, Phase, SessionInfo};
use tg_testkit::fake_agent::{Cast, Role, battery};
use tg_types::{LayoutNode, SessionId, SessionState};

use super::*;

/// La carpeta de un usuario que no existe, con agentes de mentira. En el `PATH` no hay nada
/// más: a los de verdad no los encuentra nadie.
struct Studio {
    /// Se suelta antes que la carpeta: mata a los que queden, que pueden estar en ella.
    cast: Cast,
    home: Home,
}

impl Studio {
    fn new() -> Self {
        let home = Home::new();
        home.script("", [Order::Pid, Order::Hang]);
        Self {
            cast: Cast::new().unwrap(),
            home,
        }
    }

    fn install(&self, role: Role, script: impl Into<Script>) {
        self.cast.install(role, &script.into()).unwrap();
    }

    /// Lo que ha dicho ese agente en cada arranque.
    fn launches(&self, role: Role) -> Vec<Vec<Report>> {
        self.cast.launches(role).unwrap()
    }

    /// El identificador del agente que hay en marcha.
    fn pid(&self, role: Role) -> u32 {
        let last = self.launches(role).pop().unwrap();
        let pid = last.iter().find_map(|report| match report {
            Report::Pid(pid) => Some(*pid),
            _ => None,
        });
        pid.unwrap()
    }

    /// La ventana, con una zona de agentes y un terminal, cuando las sesiones ya son suyas.
    fn open<'a>(&self, cx: &'a mut TestAppContext) -> Bench<'a> {
        let mut config = self.home.config();
        let env = self.cast.env().map(|(name, value)| (name.into(), value));
        config.env.extend::<[(OsString, OsString); 2]>(env);
        let agents = PanelSpec::new(PanelId::new(9), PanelKind::Agents);
        let layout = row([(1, LayoutNode::tabs(0, [agents])), (3, tabs(0, [1]))]);
        let mut bench = Bench::open_with(cx, config, spec(layout));
        bench.wait("que las sesiones sean suyas", |bench| {
            bench.update(|shell, _, _| {
                shell
                    .photo()
                    .is_some_and(|photo| photo.access == Access::Own)
            })
        });
        bench
    }

    /// Pide una sesión con ese agente, como lo hará el cuadro de «sesión nueva», y va a ella.
    fn create(&self, bench: &mut Bench, role: Role) -> SessionId {
        let id = bench.core.new_session_id();
        let folder = self.home.0.join(role.id());
        fs::create_dir_all(&folder).unwrap();
        let new = NewSession {
            id,
            agent: AgentId::new(role.id()).unwrap(),
            name: format!("Con {}", role.name()),
            folder,
            worktree: false,
            from: None,
        };
        bench
            .core
            .send(Command::Session(SessionCommand::Create(new)));
        bench.update(|shell, window, cx| shell.go_to_session(id, window, cx));
        id
    }
}

impl Bench<'_> {
    fn info(&mut self, session: SessionId) -> Option<SessionInfo> {
        self.update(|shell, _, _| shell.photo()?.get(session).cloned())
    }

    /// Lo que dice un panel de su sesión, además de su pantalla.
    fn says(&mut self, panel: PanelSpec) -> Option<String> {
        self.read(panel, TerminalPanel::says)
    }

    fn panel_of(&mut self, session: SessionId) -> PanelSpec {
        self.update(|shell, _, _| shell.panel_of(session)).unwrap()
    }

    #[track_caller]
    fn wait_state(&mut self, session: SessionId, state: SessionState) {
        self.wait(&format!("{state:?}"), |bench| {
            let info = bench.info(session);
            info.is_some_and(|info| info.phase == Phase::Agent(state))
        });
    }
}

/// Dos a la vez, cada una en su panel, con su vista, su nombre y lo que se le escribe.
#[gpui::test]
fn dos_sesiones_cada_una_con_lo_suyo(cx: &mut TestAppContext) {
    let studio = Studio::new();
    let roles = [Role::ClaudeCode, Role::Codex];
    for role in roles {
        let [_, read] = read_line();
        let hello = Order::Write(format!("soy {}\r\n", role.id()).into());
        studio.install(role, [Order::Raw, Order::Size, hello, read, Order::Hang]);
    }
    let mut bench = studio.open(cx);
    let ids = roles.map(|role| studio.create(&mut bench, role));
    let panels = ids.map(|id| bench.panel_of(id));
    for ((role, id), panel) in roles.into_iter().zip(ids).zip(panels) {
        bench.update(|shell, window, cx| shell.go_to_session(id, window, cx));
        bench.wait_text(panel, &format!("soy {}", role.id()));
        assert_eq!(bench.title(panel), format!("Con {}", role.name()));
        // Lo que mide en su primer fotograma se lo corrige su vista, si hace falta.
        assert!(!bench.sizes(panel).is_empty());
        bench.cx.simulate_input(role.id());
        bench.press("enter");
        bench.wait("que lo lea", |bench| {
            bench.reports(panel).contains(&Report::MarkerSeen)
        });
        let received = bench.received(panel);
        assert_eq!(received, format!("{}\r", role.id()).as_bytes());
    }
    let panes = panels.map(|panel| bench.read(panel, TerminalPanel::terminal));
    assert_ne!(panes[0], panes[1]);
    assert_eq!(bench.update(|shell, _, _| shell.notice_texts()), [""; 0]);
    bench.quit();
}

/// La que acaba con un error se queda con lo último que se veía, lo dice y no se relanza sola ni
/// con el teclado. Al pulsar «Reanudar», sí, una vez, y el foco no se ha movido.
#[gpui::test]
fn acabar_y_reanudar(cx: &mut TestAppContext) {
    let studio = Studio::new();
    studio.install(Role::ClaudeCode, battery::crash(3));
    let mut bench = studio.open(cx);
    let id = studio.create(&mut bench, Role::ClaudeCode);
    let panel = bench.panel_of(id);
    bench.wait_state(id, SessionState::Idle);
    bench.wait_text(panel, battery::SECRET);
    bench.press("enter");
    bench.wait_state(id, SessionState::Working);
    bench.press("enter");
    let exit_code = Some(3);
    bench.wait_state(id, SessionState::Ended { exit_code });
    assert_eq!(bench.says(panel).as_deref(), Some("terminada (código 3)"));
    assert!(bench.text(panel).contains(battery::SECRET));
    // De lo que escribe no sale nada de su terminal.
    bench.pass(Duration::from_secs(3));
    assert_eq!(bench.title(panel), "Con Claude Code");

    bench.press("enter a enter tab enter");
    bench.pass(Duration::from_secs(3));
    assert_eq!(studio.launches(Role::ClaudeCode).len(), 1);
    assert!(bench.panels().contains(&panel));

    // Que acabe de entrar lo que se pulsa.
    bench.frames(30);
    let before = bench.read(panel, TerminalPanel::terminal);
    let button = bench.cx.debug_bounds("wish-resume").unwrap().center();
    bench.cx.simulate_click(button, Modifiers::none());
    bench.wait_state(id, SessionState::Idle);
    bench.wait("su terminal nuevo", |bench| {
        let now = bench.read(panel, TerminalPanel::terminal);
        now != before && bench.text(panel).contains(battery::SECRET)
    });
    assert_eq!(bench.says(panel), None);
    // Con el foco todavía en ella.
    bench.press("enter");
    bench.wait_state(id, SessionState::Working);
    assert_eq!(studio.launches(Role::ClaudeCode).len(), 2);
    bench.quit();
}

/// Tapada con otra pestaña, su agente sigue; al volver se ve lo de ahora y no lo de antes.
#[gpui::test]
fn una_tapada_vuelve_con_lo_de_ahora(cx: &mut TestAppContext) {
    let studio = Studio::new();
    let [_, read] = read_line();
    let later = Order::Write("lo de después\r\n".into());
    let first = Order::Write("lo primero\r\n".into());
    let orders = [Order::Raw, first, read, later, Order::Hang];
    studio.install(Role::Codex, orders);
    let mut bench = studio.open(cx);
    let id = studio.create(&mut bench, Role::Codex);
    let panel = bench.panel_of(id);
    bench.wait_text(panel, "lo primero");
    // Se le escribe y se tapa antes de que conteste.
    bench.press("enter");
    bench.press(&keys("tab.previous"));
    bench.wait("que conteste", |bench| {
        // Que siga trabajando se sabe por lo que apunta, porque de una tapada no llega nada.
        let launch = studio.launches(Role::Codex).pop().unwrap();
        let done = launch.contains(&Report::MarkerSeen);
        if !done {
            // Para que el núcleo cuente algo mientras se espera.
            bench
                .core
                .send(Command::Session(SessionCommand::Refresh { session: id }));
            bench.core.send(Command::DetectShells);
        }
        done
    });
    bench.press(&keys("tab.next"));
    bench.wait_text(panel, "lo de después");
    bench.quit();
}

/// Cerrar el panel no para al agente, y al volver a la sesión sigue por donde iba.
#[gpui::test]
fn cerrar_el_panel_no_para_la_sesion(cx: &mut TestAppContext) {
    let studio = Studio::new();
    studio.install(Role::ClaudeCode, battery::turn(Role::ClaudeCode));
    let mut bench = studio.open(cx);
    let id = studio.create(&mut bench, Role::ClaudeCode);
    let panel = bench.panel_of(id);
    bench.wait_state(id, SessionState::Idle);
    let pid = studio.pid(Role::ClaudeCode);
    bench.update(|shell, window, cx| shell.close(panel, window, cx));
    assert!(!bench.panels().contains(&panel));
    bench.pass(Duration::from_secs(1));
    assert!(is_alive(pid));

    bench.update(|shell, window, cx| shell.go_to_session(id, window, cx));
    let again = bench.panel_of(id);
    assert_ne!(again, panel);
    bench.wait_text(again, battery::SECRET);
    bench.press("enter");
    bench.wait_state(id, SessionState::Working);
    assert_eq!(studio.launches(Role::ClaudeCode).len(), 1);
    // Cerrar la app, sí.
    bench.quit();
    wait_gone(pid);
}

/// Un agente que pide permiso con el foco en otro sitio enciende su anillo, y al ir a él se apaga.
/// Mientras trabaja, cerrar su panel y cerrar la ventana preguntan; «Pararla y cerrar» lo para.
#[gpui::test]
fn pide_permiso_y_se_para_preguntando(cx: &mut TestAppContext) {
    let studio = Studio::new();
    studio.install(Role::Codex, battery::turn(Role::Codex));
    let mut bench = studio.open(cx);
    bench.cx.update(|window, _| window.activate_window());
    let id = studio.create(&mut bench, Role::Codex);
    let panel = bench.panel_of(id);
    bench.wait_state(id, SessionState::Idle);
    bench.wait_text(panel, battery::SECRET);
    bench.press("enter");
    bench.wait_state(id, SessionState::Working);

    let has_ring = |bench: &mut Bench| {
        bench.cx.run_until_parked();
        bench.cx.debug_bounds("ring").is_some()
    };
    // Se le escribe y se va a la zona de los agentes antes de que conteste. Se sigue viendo.
    bench.press("enter");
    bench.press(&keys("panel.focus_left"));
    assert!(!has_ring(&mut bench));
    let reason = Some(tg_types::WaitReason::Permission);
    bench.wait_state(id, SessionState::NeedsAnswer { reason });
    assert!(has_ring(&mut bench));
    bench.press(&keys("session.next_waiting"));
    assert!(!has_ring(&mut bench));

    // Con el permiso dado, sigue trabajando.
    bench.press("enter");
    bench.wait_state(id, SessionState::Working);
    let pid = studio.pid(Role::Codex);
    assert!(!bench.cx.simulate_close());
    bench.press("escape");
    bench.release("escape");
    assert_eq!(bench.cx.windows().len(), 1);
    bench.press(&keys("panel.close"));
    bench.release("w");
    // Que acabe de entrar lo que se pulsa.
    bench.frames(30);
    assert!(is_alive(pid));
    // El de en medio.
    let stop = bench.cx.debug_bounds("answer-1").unwrap().center();
    bench.cx.simulate_click(stop, Modifiers::none());
    assert!(!bench.panels().contains(&panel));
    bench.wait("que se pare", |bench| {
        let info = bench.info(id).unwrap();
        matches!(info.phase, Phase::Agent(SessionState::Ended { .. })) && info.can.remove
    });
    wait_gone(pid);
    // Sin nada trabajando, la ventana se cierra sin preguntar.
    assert!(bench.cx.simulate_close());
    bench.quit();
}
