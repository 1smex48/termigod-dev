//! Las tres disposiciones de fábrica.

use serde::{Deserialize, Serialize};

use super::node::{Axis, LayoutNode, PanelKind};
use super::spec::LayoutSpec;
use crate::PanelId;

/// Qué pone delante la ventana: el terminal, el editor o los agentes.
///
/// Cada superficie tiene su disposición, y se cambia de una a otra sin cerrar
/// nada. Se serializa como `"terminal-first"`, `"editor-first"` o
/// `"agents-first"`, y se ordena como está escrita aquí, así que sirve de
/// clave de un mapa con las tres disposiciones guardadas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Surface {
    /// El terminal delante.
    TerminalFirst,
    /// El editor delante.
    EditorFirst,
    /// Los agentes delante.
    AgentsFirst,
}

impl Surface {
    /// Las tres, en orden.
    pub const ALL: [Self; 3] = [Self::TerminalFirst, Self::EditorFirst, Self::AgentsFirst];

    /// El tipo de panel que esta superficie pone delante.
    pub const fn front(self) -> PanelKind {
        match self {
            Self::TerminalFirst => PanelKind::Terminal,
            Self::EditorFirst => PanelKind::Editor,
            Self::AgentsFirst => PanelKind::Agents,
        }
    }
}

/// Los tres paneles de las disposiciones de fábrica. Llevan el mismo
/// identificador en las tres.
const TERMINAL: PanelId = PanelId::new(1);
const EDITOR: PanelId = PanelId::new(2);
const AGENTS: PanelId = PanelId::new(3);

/// La disposición de fábrica de una superficie.
///
/// Las tres llevan los mismos tres paneles, con los mismos identificadores
/// (1, el terminal; 2, la zona del editor; 3, la zona de los agentes), en
/// otro sitio y con otro tamaño, para que al cambiar de superficie cada panel
/// siga siendo el mismo. «Delante» quiere decir que el panel de esa
/// superficie ocupa más de la mitad de la ventana:
///
/// ```text
/// TerminalFirst            EditorFirst              AgentsFirst
/// ┌────┬──────────┬─────┐  ┌────┬───────────────┐  ┌───────────┬────────┐
/// │    │          │     │  │    │               │  │           │terminal│
/// │agen│ terminal │edit.│  │agen│    editor     │  │  agentes  ├────────┤
/// │    │          │     │  │    ├───────────────┤  │           │ editor │
/// │    │          │     │  │    │   terminal    │  │           │        │
/// └────┴──────────┴─────┘  └────┴───────────────┘  └───────────┴────────┘
///  18%     52%      30%     18%   82% (68 y 32)        55%     45% (mitades)
/// ```
///
/// ```
/// use tg_types::{PanelKind, Surface, preset};
///
/// let spec = preset(Surface::EditorFirst);
/// assert_eq!(spec.panels().count(), 3);
/// assert_eq!(Surface::EditorFirst.front(), PanelKind::Editor);
/// ```
pub fn preset(surface: Surface) -> LayoutSpec {
    let terminal = || LayoutNode::panel(TERMINAL, PanelKind::Terminal);
    let editor = || LayoutNode::panel(EDITOR, PanelKind::Editor);
    let agents = || LayoutNode::panel(AGENTS, PanelKind::Agents);
    let root = match surface {
        Surface::TerminalFirst => LayoutNode::split(
            Axis::Horizontal,
            [(18, agents()), (52, terminal()), (30, editor())],
        ),
        Surface::EditorFirst => LayoutNode::split(
            Axis::Horizontal,
            [
                (18, agents()),
                (
                    82,
                    LayoutNode::split(Axis::Vertical, [(68, editor()), (32, terminal())]),
                ),
            ],
        ),
        Surface::AgentsFirst => LayoutNode::split(
            Axis::Horizontal,
            [
                (55, agents()),
                (
                    45,
                    LayoutNode::split(Axis::Vertical, [(50, terminal()), (50, editor())]),
                ),
            ],
        ),
    };
    LayoutSpec::trusted(root)
}
