//! De [`LayoutSpec`] al estado del dock de GPUI Kit, y de vuelta.
//!
//! Los dos dicen lo mismo de otra manera, y las diferencias son estas:
//!
//! - **La raíz.** La del dock es siempre una división. Una disposición con las pestañas
//!   en la raíz va dentro de una de un solo hijo, y al volver se quita.
//! - **El tamaño.** Una disposición lleva pesos y el dock, píxeles, así que hace falta
//!   saber lo que mide. Al volver, una división cuyo reparto sigue siendo el de antes
//!   conserva sus pesos tal cual: solo se calculan los de las que se han movido.
//! - **La zona de los agentes** no se reparte del todo por pesos: tiene un ancho mínimo
//!   ([`extents`]).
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
use tg_ui::sizes;

use crate::panel::PanelHandle;
use crate::tree::{self, Place};

/// Los nombres que usa el dock en su estado para una división y un grupo de pestañas.
const SPLIT: &str = "StackPanel";
const TABS: &str = "TabPanel";

/// Lo que mide el dock mientras no se sabe, como al arrancar minimizado. Solo cuenta la
/// proporción: al pintarse por primera vez, el dock lo escala a lo que mida.
const UNKNOWN: Size<Pixels> = size(px(1600.), px(900.));

/// Lo que puede haberse movido un borde sin que sea otro reparto: el dock redondea, y
/// nadie arrastra menos de un píxel.
const TOLERANCE: f64 = 0.5;

/// Lo que tiene que quedarle a cada uno de los demás para que la zona de los agentes tenga su
/// ancho mínimo. Es también lo menos que el dock deja medir a un panel.
const SMALLEST: f64 = 100.;

/// Lo menos que mide de ancho la zona de los agentes.
fn agents_floor() -> f64 {
    f64::from(sizes::SIDEBAR_MIN_WIDTH.as_f32())
}

/// Si ese trozo es la zona de los agentes, o una columna que la lleva. Dentro de otra
/// división de lado a lado ya la mira esa.
fn is_agents(node: &LayoutNode) -> bool {
    match node {
        LayoutNode::Tabs(tabs) => tabs.panels.iter().any(|one| one.kind == PanelKind::Agents),
        LayoutNode::Split(split) => {
            split.axis == Axis::Vertical && split.children.iter().any(|one| is_agents(&one.node))
        }
    }
}

/// Lo que mide cada hijo al repartir `total` píxeles: lo que dicen los pesos, menos la zona
/// de los agentes, que no baja de [`SIDEBAR_MIN_WIDTH`](sizes::SIDEBAR_MIN_WIDTH) si a cada
/// uno de los demás le quedan [`SMALLEST`]. Si no caben, solo los pesos.
///
/// Los pesos no cambian: al ensanchar la ventana, la zona vuelve a su parte.
fn extents(split: &Split, total: f64) -> Vec<f64> {
    let whole = split.total_weight() as f64;
    let shares = split.children.iter();
    let shares: Vec<_> = shares
        .map(|child| total * f64::from(child.weight) / whole)
        .collect();
    if split.axis == Axis::Vertical {
        return shares;
    }
    let floor = agents_floor();
    let agents: Vec<_> = (split.children.iter())
        .map(|child| is_agents(&child.node))
        .collect();
    let is_narrow = |at: usize| agents[at] && shares[at] < floor;
    let (narrow, rest): (Vec<_>, Vec<_>) = (0..shares.len()).partition(|at| is_narrow(*at));
    if narrow.is_empty() || rest.is_empty() {
        return shares;
    }
    let left = total - floor * narrow.len() as f64;
    let before: f64 = rest.iter().map(|at| shares[*at]).sum();
    let widened = (0..shares.len()).map(|at| {
        if is_narrow(at) {
            floor
        } else {
            shares[at] * left / before
        }
    });
    let widened: Vec<_> = widened.collect();
    let fits = |at: &usize| widened[*at] >= if agents[*at] { floor } else { SMALLEST };
    if rest.iter().all(fits) {
        widened
    } else {
        shares
    }
}

/// La parte de su división que ocupa la zona de los agentes, según los pesos.
fn agents_share(node: &LayoutNode) -> Option<f64> {
    let LayoutNode::Split(split) = node else {
        return None;
    };
    let mut children = split.children.iter();
    let own = children.find(|child| split.axis == Axis::Horizontal && is_agents(&child.node));
    let own = own.map(|child| f64::from(child.weight) / split.total_weight() as f64);
    own.or_else(|| {
        let mut children = split.children.iter();
        children.find_map(|child| agents_share(&child.node))
    })
}

/// Los pesos de unos hijos de lado a lado que ahora miden `now`. Si la zona de los agentes
/// está en su ancho mínimo, y no porque la haya dejado ahí el usuario, le queda la parte que
/// tenía (`before`): si no, mover otro borde en una ventana estrecha la ensancharía para
/// siempre.
fn moved(nodes: &[LayoutNode], now: &[f64], before: Option<f64>) -> Vec<u16> {
    let total: f64 = now.iter().sum();
    let floor = agents_floor();
    let kept = before
        .map(|share| share * total)
        .filter(|kept| *kept < floor);
    let at = nodes.iter().position(is_agents);
    let Some((at, kept)) = at.zip(kept) else {
        return tree::weights(now);
    };
    if (now[at] - floor).abs() > TOLERANCE || total <= now[at] {
        return tree::weights(now);
    }
    let rest = (total - kept) / (total - now[at]);
    let shares = now.iter().enumerate();
    let shares = shares.map(|(one, share)| if one == at { kept } else { share * rest });
    tree::weights(&shares.collect::<Vec<_>>())
}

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

/// Los hijos de una división que mide `available`, con lo que mide cada uno.
fn parts(
    split: &Split,
    available: Size<Pixels>,
) -> impl Iterator<Item = (&LayoutNode, Size<Pixels>)> {
    let total = match split.axis {
        Axis::Horizontal => available.width,
        Axis::Vertical => available.height,
    };
    let extents = extents(split, f64::from(total.as_f32()));
    split
        .children
        .iter()
        .zip(extents)
        .map(move |(child, extent)| {
            let extent = px(extent as f32);
            let own = match split.axis {
                Axis::Horizontal => size(extent, available.height),
                Axis::Vertical => size(available.width, extent),
            };
            (&child.node, own)
        })
}

/// Lo que mediría un panel puesto en `place`, visto desde `beside`, que está en `spec`, en un
/// dock que mide `available`. Es lo de dentro, sin su barra. Al ir a pintarlo puede faltarle el
/// píxel de la línea que lo separa de otro.
pub(crate) fn room(
    spec: &LayoutSpec,
    available: Size<Pixels>,
    beside: PanelSpec,
    place: Place,
) -> Option<Size<Pixels>> {
    fn find(node: &LayoutNode, area: Size<Pixels>, panel: PanelSpec) -> Option<Size<Pixels>> {
        match node {
            LayoutNode::Tabs(tabs) => tabs.panels.contains(&panel).then_some(area),
            LayoutNode::Split(split) => {
                parts(split, area).find_map(|(node, own)| find(node, own, panel))
            }
        }
    }
    let mut area = find(spec.root(), available, beside)?;
    match place {
        Place::Tab => {}
        Place::Right => area.width /= 2.,
        Place::Below => area.height /= 2.,
    }
    area.height -= sizes::BAR_HEIGHT;
    Some(area)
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
            let mut sizes = Vec::with_capacity(split.children.len());
            for (node, own) in parts(split, available) {
                sizes.push(match split.axis {
                    Axis::Horizontal => own.width,
                    Axis::Vertical => own.height,
                });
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
    let before = before.map(LayoutSpec::root);
    let agents = before.and_then(agents_share);
    let root = node_spec(&state.center, before, agents)?.ok_or(DockError::Empty)?;
    LayoutSpec::new(root).map_err(DockError::Layout)
}

/// Si el dock reparte el sitio como dice `spec`, que es la disposición que lleva.
///
/// No basta con que [`to_spec`] dé la misma: de una zona de los agentes que se ha dejado más
/// estrecha que su mínimo salen los pesos que ya tenía.
pub(crate) fn is_as_told(state: &DockAreaState, spec: &LayoutSpec) -> bool {
    fn is_unmoved(state: &PanelState, node: &LayoutNode) -> bool {
        let (LayoutNode::Split(split), PanelInfo::Stack { sizes, .. }) = (node, &state.info) else {
            return true;
        };
        let sizes: Vec<_> = sizes.iter().map(|size| f64::from(size.as_f32())).collect();
        let mut children = split.children.iter().zip(&state.children);
        unmoved(split, &sizes).is_some()
            && children.all(|(one, state)| is_unmoved(state, &one.node))
    }
    to_spec(state, Some(spec)).as_ref() == Ok(spec) && is_unmoved(&state.center, spec.root())
}

/// `None` si no queda ningún panel debajo. `agents` es la parte que tenía la zona de los
/// agentes en su división.
fn node_spec(
    state: &PanelState,
    before: Option<&LayoutNode>,
    agents: Option<f64>,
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
                if let Some(node) = node_spec(child, old, agents)? {
                    let share = sizes.get(index).map_or(0., |size| f64::from(size.as_f32()));
                    shares.push(share);
                    nodes.push(node);
                }
            }
            // Con un solo hijo, `split` da ese hijo: así va la raíz en pestañas.
            let agents = agents.filter(|_| axis == Axis::Horizontal);
            let weights = before
                .and_then(|split| unmoved(split, &shares))
                .unwrap_or_else(|| moved(&nodes, &shares, agents));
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
    let told = extents(split, now.iter().sum());
    let near = |(told, now): (&f64, &f64)| (told - now).abs() <= TOLERANCE;
    let same = now.len() == told.len() && told.iter().zip(now).all(near);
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
        // De ancho, menos la zona de los agentes, que tiene un mínimo.
        assert_eq!(state.center.info.sizes(), Some(&vec![px(200.), px(800.)]));
        let right = &state.center.children[1];
        assert_eq!(right.info.sizes(), Some(&vec![px(340.), px(160.)]));
        assert_eq!(right.info.axis(), Some(gpui::Axis::Vertical));
        let state = to_dock(&preset(Surface::EditorFirst), size(px(2000.), px(500.)));
        assert_eq!(state.center.info.sizes(), Some(&vec![px(360.), px(1640.)]));
    }

    /// Lo que miden de ancho los hijos de la raíz.
    fn widths(spec: &LayoutSpec, window: f32) -> Vec<f64> {
        let LayoutNode::Split(root) = spec.root() else {
            panic!("no es una división");
        };
        extents(root, f64::from(window))
    }

    /// Los agentes no bajan de 200 px, y los demás se reparten el resto como antes. Va y vuelve
    /// sin que cambie un peso.
    #[test]
    fn la_zona_de_los_agentes_tiene_un_minimo() {
        let first = preset(Surface::TerminalFirst);
        for (window, agents) in [
            (1920., 345.6),
            (1280., 230.4),
            (1000., 200.),
            (800., 200.),
            (640., 200.),
        ] {
            let widths = widths(&first, window);
            assert!((widths[0] - agents).abs() < 1e-3, "{window}: {widths:?}");
            assert!((widths.iter().sum::<f64>() - f64::from(window)).abs() < 1e-3);
            assert!(
                (widths[1] / widths[2] - 52. / 30.).abs() < 1e-3,
                "{widths:?}"
            );
            check(&first, size(px(window), px(500.)));
        }

        // Si a otro no le quedan 100, no hay mínimo para nadie.
        let editor = PanelSpec::new(PanelId::new(2), PanelKind::Editor);
        let agents = PanelSpec::new(PanelId::new(3), PanelKind::Agents);
        let one = |panel| LayoutNode::tabs(0, [panel]);
        let thin = |weight| {
            spec(row([
                (18, one(agents)),
                (80, tabs(0, [1])),
                (weight, one(editor)),
            ]))
        };
        assert_eq!(widths(&thin(2), 640.), [115.2, 512., 12.8]);
        assert_eq!(widths(&first, 460.)[0], 460. * 0.18);

        // Cuenta también dentro de una columna, y tapada por otra pestaña. De arriba abajo, no.
        let covered = LayoutNode::tabs(1, [agents, terminal(4)]);
        let stack = column([(1, one(editor)), (1, covered)]);
        let nested = spec(row([(1, stack.clone()), (9, tabs(0, [1]))]));
        assert_eq!(widths(&nested, 1000.), [200., 800.]);
        let LayoutNode::Split(stack) = stack else {
            panic!("no es una división");
        };
        assert_eq!(extents(&stack, 300.), [150., 150.]);
    }

    /// Mover otro borde con la zona de los agentes en su mínimo no le cambia su parte, y al
    /// ensanchar la ventana la recupera. Moverle el suyo, sí.
    #[test]
    fn mover_otro_borde_no_ensancha_a_los_agentes() {
        let before = preset(Surface::TerminalFirst);
        let narrow = size(px(800.), px(500.));
        let moved = |sizes: [f32; 3]| {
            let mut state = to_dock(&before, narrow);
            *sizes_mut(&mut state.center) = sizes.map(px).into();
            let after = to_spec(&state, Some(&before)).unwrap();
            // Lo que se guarda es lo que se ve.
            assert_eq!(is_as_told(&state, &after), sizes[0] >= 200., "{sizes:?}");
            after
        };
        let after = moved([200., 300., 300.]);
        assert!((widths(&after, 1920.)[0] - 345.6).abs() < 0.5);
        assert_eq!(widths(&after, 800.)[1].round(), 300.);
        let after = moved([260., 300., 240.]);
        assert_eq!(widths(&after, 1600.)[0].round(), 520.);

        // Al llevar la pestaña de uno a otra división, los hijos son otros.
        let mut state = to_dock(&before, narrow);
        state.center.children.truncate(2);
        *sizes_mut(&mut state.center) = vec![px(200.), px(600.)];
        let after = to_spec(&state, Some(&before)).unwrap();
        assert!((widths(&after, 1920.)[0] - 345.6).abs() < 0.5);

        // Con sitio de sobra, los 200 los ha elegido él.
        let mut state = to_dock(&before, WINDOW);
        *sizes_mut(&mut state.center) = vec![px(200.), px(1144.), px(576.)];
        let after = to_spec(&state, Some(&before)).unwrap();
        assert!((widths(&after, 3840.)[0] - 400.).abs() < 0.5);
    }

    /// De una zona que se deja por debajo del mínimo dos veces en el mismo sitio salen los
    /// mismos pesos, y aun así hay que volver a poner la disposición.
    #[test]
    fn mas_estrecha_que_el_minimo_no_es_como_se_dijo() {
        let mut before = preset(Surface::TerminalFirst);
        for turn in 0..2 {
            let mut state = to_dock(&before, size(px(800.), px(500.)));
            assert!(is_as_told(&state, &before));
            *sizes_mut(&mut state.center) = vec![px(150.), px(410.), px(240.)];
            let after = to_spec(&state, Some(&before)).unwrap();
            assert_eq!(after == before, turn == 1);
            assert!(!is_as_told(&state, &after));
            before = after;
        }
    }

    /// Lo que mide por dentro un panel nuevo es lo que medirá al ponerlo.
    #[test]
    fn el_sitio_de_un_panel_nuevo() {
        let layout = spec(row([
            (
                18,
                LayoutNode::tabs(0, [PanelSpec::new(PanelId::new(3), PanelKind::Agents)]),
            ),
            (82, column([(3, tabs(0, [1])), (1, tabs(0, [2]))])),
        ]));
        let window = size(px(800.), px(432.));
        let of = |beside: PanelSpec, place| room(&layout, window, beside, place);
        let bar = sizes::BAR_HEIGHT;
        for (beside, place, width, height) in [
            (terminal(1), Place::Tab, 600., 324.),
            (terminal(1), Place::Right, 300., 324.),
            (terminal(2), Place::Tab, 600., 108.),
            (terminal(2), Place::Below, 600., 54.),
        ] {
            let expected = size(px(width), px(height) - bar);
            assert_eq!(of(beside, place), Some(expected), "{beside:?} {place:?}");
        }
        assert_eq!(of(terminal(9), Place::Tab), None);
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
