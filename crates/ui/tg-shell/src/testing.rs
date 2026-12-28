//! Lo que comparten los tests: disposiciones escritas en corto y disposiciones al azar.

use std::collections::HashSet;
use std::path::Path;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use gpui::{App, KeyDownEvent, Keystroke, PlatformInput, Window};
use tg_core::session::{Access, AgentId, Can, GitInfo, Phase, SessionInfo, Sessions, Stopped};
use tg_core::{Command, CoreConfig, CoreHandle, Event, Events, Theme, WorktreesRoot};
use tg_types::{
    Axis, LayoutNode, LayoutSpec, PanelId, PanelKind, PanelSpec, SessionId, SessionState, Surface,
    TerminalId, preset,
};
use tg_vt::{ColorScheme, Palette, Rgb, TerminalColors};

use crate::actions::ACTIONS;
use crate::convert::panel_name;

/// Un núcleo con todas sus carpetas dentro de `home`, que no hace falta que exista.
pub(crate) fn core_config(home: &Path) -> CoreConfig {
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

/// Uno parado, para lo que solo admite uno de verdad y no le va a pedir nada. No escribe en
/// ninguna carpeta. Da números de terminal, y a quien se suscriba le dice que se ha parado:
/// lo hace en el hilo que pregunta, y eso los tests de GPUI sí lo admiten.
pub(crate) fn stopped_core() -> Arc<CoreHandle> {
    let nowhere = std::env::temp_dir().join("tg-shell-no-existe");
    let core = CoreHandle::start(core_config(&nowhere)).unwrap();
    core.send(Command::Quit);
    // El que se suscribe después de `Quit` se entera cuando ya no hay nadie escuchando.
    let mut events = core.subscribe();
    let deadline = Instant::now() + LIMIT;
    while next_event(&mut events, deadline)
        .expect("no se para")
        .is_some()
    {}
    Arc::new(core)
}

/// Lo que se espera a algo que tiene que pasar en otro hilo o en otro proceso: largo, para
/// que una máquina cargada no haga fallar el test.
pub(crate) const LIMIT: Duration = Duration::from_secs(60);

/// Despierta al hilo que mira los eventos.
struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// Lo siguiente que cuente el núcleo, bloqueando este hilo, o `None` si a esa hora no ha
/// llegado nada. El planificador de los tests de GPUI no admite que lo despierte otro hilo,
/// así que a una ventana los eventos hay que dárselos a mano.
pub(crate) fn next_event(events: &mut Events, deadline: Instant) -> Option<Option<Event>> {
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut next = pin!(events.next());
    loop {
        if let Poll::Ready(event) = next.as_mut().poll(&mut context) {
            return Some(event);
        }
        thread::park_timeout(deadline.checked_duration_since(Instant::now())?);
    }
}

/// El atajo de serie de una acción, como lo escriben los tests de GPUI.
pub(crate) fn keys(action: &str) -> String {
    let entry = ACTIONS.iter().find(|entry| entry.name == action).unwrap();
    let keys = entry.keys().expect("no tiene atajo");
    keys.replace('+', "-").replace("super-", "cmd-")
}

/// Una tecla que ya estaba apretada, como la repite el sistema.
pub(crate) fn repeat(keys: &str, window: &mut Window, cx: &mut App) {
    let os = cx.platform_info().os;
    let event = PlatformInput::KeyDown(KeyDownEvent {
        keystroke: Keystroke::parse_with_os(keys, os).unwrap(),
        is_held: true,
        prefer_character_input: false,
    });
    window.dispatch_event(event, cx);
}

/// Una disposición que tiene que valer.
pub(crate) fn spec(root: LayoutNode) -> LayoutSpec {
    LayoutSpec::new(root).unwrap()
}

pub(crate) fn terminal(id: u64) -> PanelSpec {
    PanelSpec::new(PanelId::new(id), PanelKind::Terminal)
}

/// El panel `id`, de la sesión `session`.
pub(crate) const fn session(id: u64, session: u64) -> PanelSpec {
    let kind = PanelKind::Session(SessionId::new(session));
    PanelSpec::new(PanelId::new(id), kind)
}

/// El panel `id`, de la revisión de la sesión `session`.
pub(crate) const fn review(id: u64, session: u64) -> PanelSpec {
    let kind = PanelKind::Review(SessionId::new(session));
    PanelSpec::new(PanelId::new(id), kind)
}

/// La sesión `id` en esa fase, con lo que el núcleo deja hacer en ella. En marcha y acabada
/// tiene terminal, que lleva el número de la sesión.
pub(crate) fn info(id: u64, phase: Phase) -> SessionInfo {
    let is_ended = matches!(phase, Phase::Agent(SessionState::Ended { .. }));
    let can = match &phase {
        Phase::Creating | Phase::Starting => Can {
            stop: true,
            ..Can::default()
        },
        Phase::Agent(_) if !is_ended => Can {
            stop: true,
            archive: true,
            ..Can::default()
        },
        Phase::Stopped(Stopped::Interrupted) => Can {
            remove: true,
            ..Can::default()
        },
        Phase::Agent(_) | Phase::Stopped(_) => Can {
            resume: true,
            archive: true,
            remove: true,
            ..Can::default()
        },
    };
    let folder = if cfg!(windows) {
        r"C:\a\tarea"
    } else {
        "/a/tarea"
    };
    SessionInfo {
        id: SessionId::new(id),
        name: format!("Tarea {id}"),
        agent: AgentId::new("claude-code").unwrap(),
        agent_name: "Claude Code".to_owned(),
        project: folder.into(),
        folder: Some(folder.into()),
        own_folder: false,
        is_working: phase == Phase::Agent(SessionState::Working),
        terminal: matches!(phase, Phase::Agent(_)).then_some(TerminalId::new(id)),
        phase,
        since: None,
        archived: false,
        opening: None,
        version: None,
        git: GitInfo::default(),
        can,
    }
}

/// Una sesión con su agente en ese estado.
pub(crate) fn agent(id: u64, state: SessionState) -> SessionInfo {
    info(id, Phase::Agent(state))
}

/// La foto de estas sesiones, que son de esta app.
pub(crate) fn photo(list: impl Into<Vec<SessionInfo>>) -> Sessions {
    let list = list.into();
    let waits = |session: &&SessionInfo| {
        matches!(
            session.phase,
            Phase::Agent(SessionState::NeedsAnswer { .. })
        )
    };
    Sessions {
        access: Access::Own,
        waiting: list.iter().filter(waits).map(|one| one.id).collect(),
        list,
        ..Sessions::default()
    }
}

/// Un grupo de terminales.
pub(crate) fn tabs<const N: usize>(active: usize, ids: [u64; N]) -> LayoutNode {
    LayoutNode::tabs(active, ids.map(terminal))
}

pub(crate) fn row<const N: usize>(children: [(u16, LayoutNode); N]) -> LayoutNode {
    LayoutNode::split(Axis::Horizontal, children)
}

pub(crate) fn column<const N: usize>(children: [(u16, LayoutNode); N]) -> LayoutNode {
    LayoutNode::split(Axis::Vertical, children)
}

/// Una disposición de cada superficie con la barra de sesiones, el editor y un terminal, que son
/// los paneles 3, 2 y 1.
///
/// Es la de ejemplo de los tests que no van de las de fábrica ([`preset`]): cambiar aquellas no los
/// toca.
pub(crate) fn three(surface: Surface) -> LayoutSpec {
    let one = |id, kind| LayoutNode::panel(PanelId::new(id), kind);
    let terminal = one(1, PanelKind::Terminal);
    let editor = one(2, PanelKind::Editor);
    let agents = one(3, PanelKind::Agents);
    spec(match surface {
        Surface::TerminalFirst => row([(18, agents), (52, terminal), (30, editor)]),
        Surface::EditorFirst => row([(18, agents), (82, column([(68, editor), (32, terminal)]))]),
        Surface::AgentsFirst => row([(55, agents), (45, column([(50, terminal), (50, editor)]))]),
    })
}

/// La de fábrica de `surface`, tal como sea, con lo que dé `group` en el sitio de cada panel.
pub(crate) fn factory(surface: Surface, group: impl Fn(PanelKind) -> LayoutNode) -> LayoutSpec {
    fn fill(node: &LayoutNode, group: &dyn Fn(PanelKind) -> LayoutNode) -> LayoutNode {
        match node {
            LayoutNode::Tabs(tabs) => group(tabs.panels[0].kind),
            LayoutNode::Split(split) => {
                let children = split.children.iter();
                let children = children.map(|child| (child.weight, fill(&child.node, group)));
                LayoutNode::split(split.axis, children.collect::<Vec<_>>())
            }
        }
    }
    spec(fill(preset(surface).root(), &group))
}

fn across(axis: Axis) -> Axis {
    match axis {
        Axis::Horizontal => Axis::Vertical,
        Axis::Vertical => Axis::Horizontal,
    }
}

/// La que más niveles tiene de las que caben: una división dentro de otra. El último
/// panel, el que está más abajo, es el 1.
pub(crate) fn deepest() -> LayoutNode {
    let mut axis = Axis::Horizontal;
    let mut node = tabs(0, [1]);
    for id in 2..=LayoutSpec::MAX_DEPTH as u64 {
        node = LayoutNode::split(axis, [(1, node), (2, tabs(0, [id]))]);
        axis = across(axis);
    }
    node
}

/// La que más paneles tiene de las que caben, unos en pestañas y otros en divisiones.
pub(crate) fn widest() -> LayoutNode {
    let ids = 1..=LayoutSpec::MAX_PANELS as u64;
    let ids: Vec<_> = ids.map(terminal).collect();
    let groups = ids
        .chunks(64)
        .map(|panels| LayoutNode::tabs(63, panels.to_vec()));
    LayoutNode::split(Axis::Vertical, groups.map(|group| (1, group)))
}

/// Números al azar que se repiten con la misma semilla (SplitMix64).
pub(crate) struct Random(u64);

impl Random {
    pub(crate) fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// Uno de 0 a `limit`, sin llegar.
    pub(crate) fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) % limit as u64) as usize
    }

    /// Una disposición de como mucho `panels` paneles, con los identificadores salteados y de
    /// todos los tipos. Una revisión es de cualquiera de las sesiones que podría haber hasta ella:
    /// de una con panel, de una que no está o de la misma que otra.
    pub(crate) fn layout(&mut self, panels: usize) -> LayoutSpec {
        let count = 1 + self.below(panels);
        let mut ids = 0;
        let panels: Vec<_> = (0..count)
            .map(|_| {
                ids += 1 + self.below(5) as u64;
                // Ni el número de una sesión es el de su panel, ni hay dos paneles de la misma.
                let of = |id: u64| SessionId::new(100 + id);
                let kinds = [
                    PanelKind::Terminal,
                    PanelKind::Editor,
                    PanelKind::Agents,
                    PanelKind::Session(of(ids)),
                    PanelKind::Review(of(1 + self.below(ids as usize) as u64)),
                ];
                PanelSpec::new(PanelId::new(ids), kinds[self.below(kinds.len())])
            })
            .collect();
        let axis = [Axis::Horizontal, Axis::Vertical][self.below(2)];
        spec(self.node(&panels, axis, 1))
    }

    fn node(&mut self, panels: &[PanelSpec], axis: Axis, depth: usize) -> LayoutNode {
        if panels.len() == 1 || depth == LayoutSpec::MAX_DEPTH || self.below(4) == 0 {
            return LayoutNode::tabs(self.below(panels.len()), panels.to_vec());
        }
        let mut children = Vec::new();
        let mut rest = panels;
        while !rest.is_empty() {
            // El primero no se los lleva todos: una división tiene al menos dos hijos.
            let most = rest.len() - usize::from(children.is_empty());
            let (some, others) = rest.split_at(1 + self.below(most));
            let weight = 1 + self.below(u16::MAX.into()) as u16;
            children.push((weight, self.node(some, across(axis), depth + 1)));
            rest = others;
        }
        LayoutNode::split(axis, children)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lo que no salga aquí no lo ve ningún test al azar. Las sesiones no se repiten, porque la
    /// ventana quita las repetidas al leerlas. Las revisiones sí, y las hay de una sesión que tiene
    /// panel y de una que no.
    #[test]
    fn al_azar_salen_todos_los_tipos() {
        let mut names = HashSet::new();
        let (mut twice, mut beside, mut alone) = (0, 0, 0);
        for seed in 0..40 {
            let layout = Random::new(seed).layout(12);
            let (mut sessions, mut reviews) = (HashSet::new(), Vec::new());
            for panel in layout.panels() {
                names.insert(panel_name(panel.kind));
                match panel.kind {
                    PanelKind::Session(one) => assert!(sessions.insert(one), "semilla {seed}"),
                    PanelKind::Review(one) => reviews.push(one),
                    PanelKind::Terminal | PanelKind::Editor | PanelKind::Agents => {}
                }
            }
            let mut before = HashSet::new();
            for one in reviews {
                if !before.insert(one) {
                    twice += 1;
                } else if sessions.contains(&one) {
                    beside += 1;
                } else {
                    alone += 1;
                }
            }
        }
        let all = ["terminal", "editor", "agents", "session", "review"];
        assert_eq!(names, all.into());
        assert!(
            twice > 0 && beside > 0 && alone > 0,
            "{twice} {beside} {alone}"
        );
    }
}
