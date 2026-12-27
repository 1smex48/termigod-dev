//! De [`LayoutSpec`] al estado del dock de GPUI Kit, y de vuelta.
//!
//! Los dos dicen lo mismo de otra manera, y las diferencias son estas:
//!
//! - **La raíz.** La del dock es siempre una división. Una disposición con las pestañas
//!   en la raíz va dentro de una de un solo hijo, y al volver se quita.
//! - **El tamaño.** Una disposición lleva pesos y el dock, píxeles, así que hace falta
//!   saber lo que mide. Al volver, una división cuyo reparto sigue siendo el de antes
//!   conserva sus pesos tal cual: solo se calculan los de las que se han movido.
//! - **Los docks de los lados.** El dock puede llevar tres más, a la izquierda, a la
//!   derecha y abajo, con su tamaño en píxeles. Aquí no se usan nunca: todo va en el
//!   centro, en divisiones que se reparten la ventana, así que ninguno se queda con el
//!   suyo cuando la ventana encoge.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use gpui::{App, Pixels, Size, px, size};
use gpui_component::dock::{DockAreaState, DockLayout, PanelInfo, PanelState};
use tg_types::{
    Axis, LayoutError, LayoutNode, LayoutSpec, PanelId, PanelKind, PanelSpec, SessionId, Split,
    SplitChild,
};

use crate::panel::PanelHandle;
use crate::tree;

/// Los nombres que usa el dock en su estado para una división y un grupo de pestañas.
const SPLIT: &str = "StackPanel";
const TABS: &str = "TabPanel";

/// Lo que mide el dock mientras no se sabe, como al arrancar minimizado. Solo cuenta la
/// proporción: al pintarse por primera vez, el dock lo escala a lo que mida.
const UNKNOWN: Size<Pixels> = size(px(1600.), px(900.));

/// Lo que puede haberse movido un borde sin que sea otro reparto: el dock redondea, y
/// nadie arrastra menos de un píxel.
const TOLERANCE: f64 = 0.5;

/// Por qué el estado del dock no es una disposición.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DockError {
    /// No tiene ningún panel.
    Empty,
    /// Lleva paneles en los docks de los lados, que se perderían.
    SideDocks,
    /// Un panel que no se sabe cuál es.
    UnknownPanel(String),
    /// No cabe en una disposición, o está mal formado.
    Layout(LayoutError),
}

impl fmt::Display for DockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("no tiene ningún panel"),
            Self::SideDocks => f.write_str("tiene paneles fuera del centro"),
            Self::UnknownPanel(name) => write!(f, "tiene un panel desconocido, «{name}»"),
            Self::Layout(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for DockError {}

/// El nombre de un tipo de panel en el estado del dock.
pub(crate) fn panel_name(kind: PanelKind) -> &'static str {
    match kind {
        PanelKind::Terminal => "terminal",
        PanelKind::Editor => "editor",
        PanelKind::Agents => "agents",
        PanelKind::Session(_) => "session",
    }
}

/// Un panel en el estado del dock: su tipo va en el nombre, y cuál es, en los datos. Los de
/// una sesión son dos números: el del panel y el de la sesión.
pub(crate) fn panel_state(panel: PanelSpec) -> PanelState {
    let mut state = PanelState::new(panel_name(panel.kind));
    let id = panel.id.get();
    state.info = PanelInfo::panel(match panel.kind {
        PanelKind::Session(session) => vec![id, session.get()].into(),
        PanelKind::Terminal | PanelKind::Editor | PanelKind::Agents => id.into(),
    });
    state
}

fn panel_spec(state: &PanelState) -> Result<PanelSpec, DockError> {
    let named = |kind: &PanelKind| panel_name(*kind) == state.panel_name;
    let read = || {
        let PanelInfo::Panel(data) = &state.info else {
            return None;
        };
        let (id, kind) = if let Some([id, session]) = data.as_array().map(Vec::as_slice) {
            let session = SessionId::new(session.as_u64()?);
            (id, Some(PanelKind::Session(session)).filter(named)?)
        } else {
            let kinds = [PanelKind::Terminal, PanelKind::Editor, PanelKind::Agents];
            (data, kinds.into_iter().find(named)?)
        };
        Some(PanelSpec::new(PanelId::new(id.as_u64()?), kind))
    };
    read().ok_or_else(|| DockError::UnknownPanel(state.panel_name.clone()))
}

/// El estado del dock para esa disposición, si mide `available`.
pub(crate) fn to_dock(spec: &LayoutSpec, available: Size<Pixels>) -> DockAreaState {
    let measured = available.width > px(0.) && available.height > px(0.);
    let available = if measured { available } else { UNKNOWN };
    let mut center = node_state(spec.root(), available);
    if let LayoutNode::Tabs(_) = spec.root() {
        let mut root = PanelState::new(SPLIT);
        root.info = PanelInfo::stack(vec![available.width], gpui::Axis::Horizontal);
        root.children = vec![center];
        center = root;
    }
    DockAreaState {
        center,
        ..DockAreaState::default()
    }
}

fn node_state(node: &LayoutNode, available: Size<Pixels>) -> PanelState {
    let mut state;
    match node {
        LayoutNode::Tabs(tabs) => {
            state = PanelState::new(TABS);
            state.info = PanelInfo::tabs(tabs.active);
            state.children = tabs.panels.iter().copied().map(panel_state).collect();
        }
        LayoutNode::Split(split) => {
            state = PanelState::new(SPLIT);
            let total = split.total_weight() as f64;
            let mut sizes = Vec::with_capacity(split.children.len());
            for SplitChild { weight, node } in &split.children {
                let share = f64::from(*weight) / total;
                let mut own = available;
                let extent = match split.axis {
                    Axis::Horizontal => &mut own.width,
                    Axis::Vertical => &mut own.height,
                };
                *extent = px((f64::from(extent.as_f32()) * share) as f32);
                sizes.push(*extent);
                state.children.push(node_state(node, own));
            }
            let axis = match split.axis {
                Axis::Horizontal => gpui::Axis::Horizontal,
                Axis::Vertical => gpui::Axis::Vertical,
            };
            state.info = PanelInfo::stack(sizes, axis);
        }
    }
    state
}

/// La disposición que hay en el dock. `before` es la que había: de ella salen los pesos
/// de lo que no se ha movido.
pub(crate) fn to_spec(
    state: &DockAreaState,
    before: Option<&LayoutSpec>,
) -> Result<LayoutSpec, DockError> {
    let sides = [&state.left_dock, &state.right_dock, &state.bottom_dock];
    if sides.into_iter().any(Option::is_some) {
        return Err(DockError::SideDocks);
    }
    let root = node_spec(&state.center, before.map(LayoutSpec::root))?.ok_or(DockError::Empty)?;
    LayoutSpec::new(root).map_err(DockError::Layout)
}

/// `None` si no queda ningún panel debajo.
fn node_spec(
    state: &PanelState,
    before: Option<&LayoutNode>,
) -> Result<Option<LayoutNode>, DockError> {
    match &state.info {
        PanelInfo::Panel(_) => Ok(Some(LayoutNode::tabs(0, [panel_spec(state)?]))),
        PanelInfo::Tabs { active_index } => {
            let panels: Vec<_> = state
                .children
                .iter()
                .map(panel_spec)
                .collect::<Result<_, _>>()?;
            Ok((!panels.is_empty()).then(|| LayoutNode::tabs(*active_index, panels)))
        }
        PanelInfo::Stack { sizes, .. } => {
            let axis = match state.info.axis() {
                Some(gpui::Axis::Vertical) => Axis::Vertical,
                _ => Axis::Horizontal,
            };
            let before = match before {
                Some(LayoutNode::Split(split))
                    if split.axis == axis && split.children.len() == state.children.len() =>
                {
                    Some(split)
                }
                _ => None,
            };
            let (mut shares, mut nodes) = (Vec::new(), Vec::new());
            for (index, child) in state.children.iter().enumerate() {
                let old = before.map(|split| &split.children[index].node);
                if let Some(node) = node_spec(child, old)? {
                    let share = sizes.get(index).map_or(0., |size| f64::from(size.as_f32()));
                    shares.push(share);
                    nodes.push(node);
                }
            }
            // Con un solo hijo, `split` da ese hijo: así va la raíz en pestañas.
            let weights = before
                .and_then(|split| unmoved(split, &shares))
                .unwrap_or_else(|| tree::weights(&shares));
            let children = weights.into_iter().zip(nodes);
            Ok(tree::split(
                axis,
                children
                    .map(|(weight, node)| SplitChild { weight, node })
                    .collect(),
            ))
        }
    }
}

/// Los pesos de `split`, si es lo que miden ahora sus hijos.
fn unmoved(split: &Split, now: &[f64]) -> Option<Vec<u16>> {
    let measured: f64 = now.iter().sum();
    let total = split.total_weight() as f64;
    let same = now.len() == split.children.len()
        && split.children.iter().zip(now).all(|(child, now)| {
            (measured * f64::from(child.weight) / total - now).abs() <= TOLERANCE
        });
    same.then(|| split.children.iter().map(|child| child.weight).collect())
}

/// Lo que se le da al dock para que quede como `state`, con los paneles de `live`.
///
/// Es lo que hace `DockArea::load`, sin el registro de paneles del kit: ese es uno para
/// toda la app, y aquí cada ventana tiene los suyos.
pub(crate) fn layout(
    state: &PanelState,
    live: &HashMap<PanelSpec, Arc<PanelHandle>>,
    cx: &App,
) -> DockLayout {
    match &state.info {
        PanelInfo::Stack { sizes, .. } => {
            let split = match state.info.axis() {
                Some(gpui::Axis::Vertical) => DockLayout::v_split(),
                _ => DockLayout::h_split(),
            };
            let children = state.children.iter().enumerate();
            children.fold(split, |split, (index, child)| {
                split.child(layout(child, live, cx), sizes.get(index).copied())
            })
        }
        PanelInfo::Tabs { active_index } => state
            .children
            .iter()
            .filter_map(|panel| live.get(&panel_spec(panel).ok()?))
            .fold(DockLayout::tabs(), |tabs, panel| {
                tabs.panel_view(Arc::clone(panel) as _, cx)
            })
            .active_index(*active_index),
        PanelInfo::Panel(_) => DockLayout::tabs(),
    }
}

#[cfg(test)]
mod tests {
    use gpui_component::dock::{DockPlacement, DockState};
    use tg_types::{Surface, preset};

    use super::*;
    use crate::testing::{Random, column, deepest, row, session, spec, tabs, terminal, widest};

    const WINDOW: Size<Pixels> = size(px(1920.), px(1080.));

    /// Ida y vuelta sin que se mueva nada, con y sin la de antes.
    fn check(spec: &LayoutSpec, available: Size<Pixels>) {
        let state = to_dock(spec, available);
        assert_eq!(to_spec(&state, Some(spec)).as_ref(), Ok(spec));

        let fresh = to_spec(&state, None).unwrap();
        assert!(tree::same_shape(&fresh, spec), "{fresh:?}");
        // Los pesos calculados reparten lo mismo: al volver al dock mide igual.
        let again = to_dock(&fresh, available);
        assert_eq!(to_spec(&again, Some(&fresh)).as_ref(), Ok(&fresh));
    }

    #[test]
    fn ida_y_vuelta_de_las_de_fabrica() {
        for surface in Surface::ALL {
            check(&preset(surface), WINDOW);
        }
    }

    #[test]
    fn ida_y_vuelta_de_las_raras() {
        for node in [
            tabs(0, [1]),
            tabs(2, [1, 2, 3]),
            column([(1, tabs(0, [1])), (u16::MAX, tabs(1, [2, 3]))]),
            row([
                (3, column([(1, tabs(0, [1])), (2, tabs(0, [2]))])),
                (
                    7,
                    column([
                        (1, row([(5, tabs(0, [3])), (6, tabs(0, [4]))])),
                        (1, tabs(0, [5])),
                    ]),
                ),
            ]),
            tabs(0, [u64::MAX]),
        ] {
            check(&spec(node), WINDOW);
        }
    }

    /// Cuál es la sesión no se pierde por el camino, ni sola ni con otros paneles.
    #[test]
    fn ida_y_vuelta_de_las_que_llevan_sesiones() {
        let agents = PanelSpec::new(PanelId::new(3), PanelKind::Agents);
        for node in [
            LayoutNode::tabs(0, [session(8, 7)]),
            // Dos paneles de la misma, y los números de las puntas.
            LayoutNode::tabs(1, [session(1, 7), session(2, 7)]),
            LayoutNode::tabs(0, [session(u64::MAX, 0), session(0, u64::MAX)]),
            row([
                (3, LayoutNode::tabs(1, [terminal(1), session(5, 7)])),
                (1, LayoutNode::tabs(0, [session(6, 8), agents])),
            ]),
        ] {
            check(&spec(node), WINDOW);
        }
    }

    #[test]
    fn el_estado_dice_de_que_tipo_es_cada_panel() {
        let kinds = [
            (PanelKind::Terminal, "terminal"),
            (PanelKind::Editor, "editor"),
            (PanelKind::Agents, "agents"),
            (PanelKind::Session(SessionId::new(7)), "session"),
        ];
        for (kind, name) in kinds {
            let panel = PanelSpec::new(PanelId::new(5), kind);
            let state = panel_state(panel);
            assert_eq!(state.panel_name, name);
            assert_eq!(panel_spec(&state), Ok(panel));
        }

        // Una sesión sin decir cuál, y un terminal que dice una.
        let mut which = panel_state(session(5, 7));
        which.info = panel_state(terminal(5)).info;
        let mut extra = panel_state(terminal(5));
        extra.info = panel_state(session(5, 7)).info;
        for (state, name) in [(which, "session"), (extra, "terminal")] {
            let error = DockError::UnknownPanel(name.to_owned());
            assert_eq!(panel_spec(&state), Err(error));
        }
    }

    #[test]
    fn ida_y_vuelta_de_las_mas_grandes_que_caben() {
        for node in [deepest(), widest()] {
            check(&spec(node), WINDOW);
        }
    }

    #[test]
    fn ida_y_vuelta_al_azar() {
        for seed in 0..500 {
            let mut random = Random::new(seed);
            let layout = random.layout(20);
            let side = |random: &mut Random| px(random.below(8000) as f32 / 1.5);
            check(&layout, size(side(&mut random), side(&mut random)));
        }
    }

    #[test]
    fn la_raiz_en_pestanas_va_dentro_de_una_division() {
        let state = to_dock(&spec(tabs(1, [1, 2])), WINDOW);
        assert_eq!(state.center.panel_name, SPLIT);
        assert_eq!(state.center.info.sizes(), Some(&vec![WINDOW.width]));
        assert_eq!(state.center.children.len(), 1);
        assert_eq!(state.center.children[0].info.active_index(), Some(1));
    }

    #[test]
    fn los_pixeles_salen_de_los_pesos() {
        let state = to_dock(&preset(Surface::EditorFirst), size(px(1000.), px(500.)));
        assert_eq!(state.center.info.sizes(), Some(&vec![px(180.), px(820.)]));
        let right = &state.center.children[1];
        assert_eq!(right.info.sizes(), Some(&vec![px(340.), px(160.)]));
        assert_eq!(right.info.axis(), Some(gpui::Axis::Vertical));
    }

    /// La ventana sin medir da un reparto con su proporción, y ningún cero.
    #[test]
    fn sin_medida_no_salen_ceros() {
        let before = preset(Surface::TerminalFirst);
        for available in [Size::default(), size(px(0.), px(600.))] {
            let state = to_dock(&before, available);
            let sizes = state.center.info.sizes().unwrap();
            assert!(sizes.iter().all(|size| *size > px(0.)), "{sizes:?}");
            assert_eq!(to_spec(&state, Some(&before)), Ok(before.clone()));
        }
    }

    fn sizes_mut(state: &mut PanelState) -> &mut Vec<Pixels> {
        match &mut state.info {
            PanelInfo::Stack { sizes, .. } => sizes,
            _ => panic!("no es una división"),
        }
    }

    #[test]
    fn solo_cambia_la_division_que_se_mueve() {
        let before = preset(Surface::EditorFirst);
        let mut state = to_dock(&before, size(px(1000.), px(500.)));
        *sizes_mut(&mut state.center.children[1]) = vec![px(250.), px(250.)];
        let after = to_spec(&state, Some(&before)).unwrap();
        let LayoutNode::Split(root) = after.root() else {
            panic!("no es una división");
        };
        assert_eq!((root.children[0].weight, root.children[1].weight), (18, 82));
        let LayoutNode::Split(right) = &root.children[1].node else {
            panic!("no es una división");
        };
        let weights: Vec<_> = right.children.iter().map(|child| child.weight).collect();
        assert_eq!(weights, [5000, 5000]);
    }

    #[test]
    fn medio_pixel_no_es_mover_un_borde_y_uno_si() {
        let before = preset(Surface::TerminalFirst);
        let moved = |by: f32| {
            let mut state = to_dock(&before, size(px(1000.), px(500.)));
            let sizes = sizes_mut(&mut state.center);
            sizes[0] += px(by);
            sizes[1] -= px(by);
            to_spec(&state, Some(&before)).unwrap() != before
        };
        assert!(!moved(0.4) && !moved(-0.4));
        assert!(moved(1.) && moved(-1.));
    }

    /// Un panel sin sitio pesa lo mínimo, no cero, y sigue estando.
    #[test]
    fn un_panel_aplastado_no_desaparece() {
        let before = preset(Surface::TerminalFirst);
        let mut state = to_dock(&before, WINDOW);
        *sizes_mut(&mut state.center) = vec![px(0.), px(1920.), px(0.)];
        let after = to_spec(&state, Some(&before)).unwrap();
        let LayoutNode::Split(root) = after.root() else {
            panic!("no es una división");
        };
        let weights: Vec<_> = root.children.iter().map(|child| child.weight).collect();
        assert_eq!(weights, [1, 10_000, 1]);
    }

    #[test]
    fn lo_que_no_es_una_disposicion_se_rechaza() {
        let good = to_dock(&preset(Surface::TerminalFirst), WINDOW);

        let empty = DockAreaState::default();
        assert!(matches!(
            to_spec(&empty, None),
            Err(DockError::UnknownPanel(_))
        ));
        let mut empty = good.clone();
        empty.center.children.clear();
        assert_eq!(to_spec(&empty, None), Err(DockError::Empty));

        // Los tres docks de los lados: lo que llevan no se tira sin decirlo.
        let dock = |placement| {
            Some(DockState::new(
                good.center.clone(),
                placement,
                px(300.),
                true,
            ))
        };
        for (left_dock, right_dock, bottom_dock) in [
            (dock(DockPlacement::Left), None, None),
            (None, dock(DockPlacement::Right), None),
            (None, None, dock(DockPlacement::Bottom)),
        ] {
            let state = DockAreaState {
                left_dock,
                right_dock,
                bottom_dock,
                ..good.clone()
            };
            assert_eq!(to_spec(&state, None), Err(DockError::SideDocks));
        }

        let mut unknown = good.clone();
        unknown.center.children[0].children[0].panel_name = "otro".to_owned();
        let error = to_spec(&unknown, None).unwrap_err();
        assert_eq!(error, DockError::UnknownPanel("otro".to_owned()));
        assert_eq!(error.to_string(), "tiene un panel desconocido, «otro»");

        let mut repeated = good;
        let first = repeated.center.children[0].clone();
        repeated.center.children[1] = first;
        assert!(matches!(
            to_spec(&repeated, None),
            Err(DockError::Layout(LayoutError::DuplicatePanelId { .. }))
        ));
    }
}
