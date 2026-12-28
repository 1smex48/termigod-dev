//! De [`LayoutSpec`] al estado del dock de GPUI Kit, y de vuelta.
//!
//! Los dos dicen lo mismo de otra manera, y las diferencias son estas:
//!
//! - **La raíz.** La del dock es siempre una división. Una disposición con las pestañas
//!   en la raíz va dentro de una de un solo hijo, y al volver se quita.
//! - **El tamaño.** Una disposición lleva pesos y el dock, píxeles, así que hace falta
//!   saber lo que mide. Al volver, una división cuyo reparto sigue siendo el de antes
//!   conserva sus pesos tal cual: solo se calculan los de las que se han movido.
//! - **La zona de los agentes** no se reparte del todo por pesos: tiene un ancho mínimo y, si es
//!   una barra al lado de lo demás, uno máximo ([`limits`]).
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
    SplitChild, Surface,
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

/// Lo menos y lo más que mide de ancho ese trozo de la disposición de `surface`. Solo tiene límites
/// el que lleva la zona de los agentes.
///
/// El máximo es para cuando es una barra al lado de lo demás. No lo hay con los agentes delante, ni
/// si en su sitio hay algo más, como un terminal en otra pestaña: se lo quitaría a él.
fn limits(node: &LayoutNode, surface: Surface) -> (f64, f64) {
    if !is_agents(node) {
        return (0., f64::INFINITY);
    }
    let is_alone = match node {
        LayoutNode::Tabs(tabs) => tabs.panels.iter().all(|one| one.kind == PanelKind::Agents),
        LayoutNode::Split(_) => false,
    };
    let most = if is_alone && surface != Surface::AgentsFirst {
        f64::from(sizes::SIDEBAR_MAX_WIDTH.as_f32())
    } else {
        f64::INFINITY
    };
    (f64::from(sizes::SIDEBAR_MIN_WIDTH.as_f32()), most)
}

/// Lo que mide cada hijo al repartir `total` píxeles: lo que dicen los pesos, menos la zona
/// de los agentes, que no se sale de sus [`limits`]. Los demás se reparten lo que quede, en su
/// proporción. Si para eso a alguno no le quedaran [`SMALLEST`], solo cuentan los pesos.
///
/// Los pesos no cambian: con otro ancho de ventana, la zona vuelve a su parte.
fn extents(split: &Split, total: f64, surface: Surface) -> Vec<f64> {
    let whole = split.total_weight() as f64;
    let shares = split.children.iter();
    let shares: Vec<_> = shares
        .map(|child| total * f64::from(child.weight) / whole)
        .collect();
    if split.axis == Axis::Vertical {
        return shares;
    }
    let ends: Vec<_> = (split.children.iter())
        .map(|child| limits(&child.node, surface))
        .collect();
    let held = |at: usize| shares[at].clamp(ends[at].0, ends[at].1);
    let is_held = |at: usize| held(at) != shares[at];
    let (out, rest): (Vec<_>, Vec<_>) = (0..shares.len()).partition(|at| is_held(*at));
    if out.is_empty() || rest.is_empty() {
        return shares;
    }
    let left = total - out.iter().map(|at| held(*at)).sum::<f64>();
    let before: f64 = rest.iter().map(|at| shares[*at]).sum();
    let settled = (0..shares.len()).map(|at| {
        if is_held(at) {
            held(at)
        } else {
            shares[at] * left / before
        }
    });
    let settled: Vec<_> = settled.collect();
    let fits = |at: &usize| {
        let (now, least) = (settled[*at], ends[*at].0.max(SMALLEST));
        now >= shares[*at] || now >= least
    };
    if rest.iter().all(fits) {
        settled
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
/// está en uno de sus [`limits`], y no porque la haya dejado ahí el usuario, le queda la parte que
/// tenía (`before`): si no, mover otro borde en una ventana estrecha la ensancharía para
/// siempre, y en una ancha la estrecharía.
fn moved(nodes: &[LayoutNode], now: &[f64], before: Option<f64>, surface: Surface) -> Vec<u16> {
    let total: f64 = now.iter().sum();
    let at = nodes.iter().position(is_agents);
    let Some((at, share)) = at.zip(before) else {
        return tree::weights(now);
    };
    let (least, most) = limits(&nodes[at], surface);
    let kept = share * total;
    let held = kept.clamp(least, most);
    if kept == held || (now[at] - held).abs() > TOLERANCE || total <= now[at] {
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
        PanelKind::Review(_) => "review",
    }
}

/// Un panel en el estado del dock: su tipo va en el nombre, y cuál es, en los datos. Los de
/// una sesión y los de una revisión son dos números: el del panel y el de la sesión.
pub(crate) fn panel_state(panel: PanelSpec) -> PanelState {
    let mut state = PanelState::new(panel_name(panel.kind));
    let id = panel.id.get();
    state.info = PanelInfo::panel(match panel.kind {
        PanelKind::Session(session) | PanelKind::Review(session) => vec![id, session.get()].into(),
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
            let kinds = [PanelKind::Session(session), PanelKind::Review(session)];
            (id, kinds.into_iter().find(named)?)
        } else {
            let kinds = [PanelKind::Terminal, PanelKind::Editor, PanelKind::Agents];
            (data, kinds.into_iter().find(named)?)
        };
        Some(PanelSpec::new(PanelId::new(id.as_u64()?), kind))
    };
    read().ok_or_else(|| DockError::UnknownPanel(state.panel_name.clone()))
}

/// El estado del dock para esa disposición, que es la de `surface`, si mide `available`.
pub(crate) fn to_dock(
    spec: &LayoutSpec,
    surface: Surface,
    available: Size<Pixels>,
) -> DockAreaState {
    let measured = available.width > px(0.) && available.height > px(0.);
    let available = if measured { available } else { UNKNOWN };
    let mut center = node_state(spec.root(), surface, available);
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
    surface: Surface,
    available: Size<Pixels>,
) -> impl Iterator<Item = (&LayoutNode, Size<Pixels>)> {
    let total = match split.axis {
        Axis::Horizontal => available.width,
        Axis::Vertical => available.height,
    };
    let extents = extents(split, f64::from(total.as_f32()), surface);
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

/// Lo que mediría un panel puesto en `place`, visto desde `beside`, que está en `spec`, la de
/// `surface`, en un dock que mide `available`. Es lo de dentro, sin su barra. Al ir a pintarlo
/// puede faltarle el píxel de la línea que lo separa de otro.
pub(crate) fn room(
    spec: &LayoutSpec,
    surface: Surface,
    available: Size<Pixels>,
    beside: PanelSpec,
    place: Place,
) -> Option<Size<Pixels>> {
    fn find(
        node: &LayoutNode,
        surface: Surface,
        area: Size<Pixels>,
        panel: PanelSpec,
    ) -> Option<Size<Pixels>> {
        match node {
            LayoutNode::Tabs(tabs) => tabs.panels.contains(&panel).then_some(area),
            LayoutNode::Split(split) => {
                let mut parts = parts(split, surface, area);
                parts.find_map(|(node, own)| find(node, surface, own, panel))
            }
        }
    }
    let mut area = find(spec.root(), surface, available, beside)?;
    match place {
        Place::Tab => {}
        Place::Right => area.width /= 2.,
        Place::Below => area.height /= 2.,
    }
    area.height -= sizes::BAR_HEIGHT;
    Some(area)
}

fn node_state(node: &LayoutNode, surface: Surface, available: Size<Pixels>) -> PanelState {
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
            for (node, own) in parts(split, surface, available) {
                sizes.push(match split.axis {
                    Axis::Horizontal => own.width,
                    Axis::Vertical => own.height,
                });
                state.children.push(node_state(node, surface, own));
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

/// La disposición que hay en el dock, que es la de `surface`. `before` es la que había: de ella
/// salen los pesos de lo que no se ha movido.
pub(crate) fn to_spec(
    state: &DockAreaState,
    surface: Surface,
    before: Option<&LayoutSpec>,
) -> Result<LayoutSpec, DockError> {
    let sides = [&state.left_dock, &state.right_dock, &state.bottom_dock];
    if sides.into_iter().any(Option::is_some) {
        return Err(DockError::SideDocks);
    }
    let before = before.map(LayoutSpec::root);
    let agents = before.and_then(agents_share);
    let root = node_spec(&state.center, surface, before, agents)?.ok_or(DockError::Empty)?;
    LayoutSpec::new(root).map_err(DockError::Layout)
}

/// Si el dock reparte el sitio como dice `spec`, que es la disposición que lleva, la de `surface`.
///
/// No basta con que [`to_spec`] dé la misma: de una zona de los agentes que se ha dejado más
/// estrecha que su mínimo, o más ancha que su máximo, salen los pesos que ya tenía.
pub(crate) fn is_as_told(state: &DockAreaState, surface: Surface, spec: &LayoutSpec) -> bool {
    fn is_unmoved(state: &PanelState, surface: Surface, node: &LayoutNode) -> bool {
        let (LayoutNode::Split(split), PanelInfo::Stack { sizes, .. }) = (node, &state.info) else {
            return true;
        };
        let sizes: Vec<_> = sizes.iter().map(|size| f64::from(size.as_f32())).collect();
        let mut children = split.children.iter().zip(&state.children);
        unmoved(split, &sizes, surface).is_some()
            && children.all(|(one, state)| is_unmoved(state, surface, &one.node))
    }
    to_spec(state, surface, Some(spec)).as_ref() == Ok(spec)
        && is_unmoved(&state.center, surface, spec.root())
}

/// `None` si no queda ningún panel debajo. `agents` es la parte que tenía la zona de los
/// agentes en su división.
fn node_spec(
    state: &PanelState,
    surface: Surface,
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
                if let Some(node) = node_spec(child, surface, old, agents)? {
                    let share = sizes.get(index).map_or(0., |size| f64::from(size.as_f32()));
                    shares.push(share);
                    nodes.push(node);
                }
            }
            // Con un solo hijo, `split` da ese hijo: así va la raíz en pestañas.
            let agents = agents.filter(|_| axis == Axis::Horizontal);
            let weights = before
                .and_then(|split| unmoved(split, &shares, surface))
                .unwrap_or_else(|| moved(&nodes, &shares, agents, surface));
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
fn unmoved(split: &Split, now: &[f64], surface: Surface) -> Option<Vec<u16>> {
    let told = extents(split, now.iter().sum(), surface);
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
    use tg_types::preset;

    use super::*;
    use crate::testing::{
        Random, column, deepest, review, row, session, spec, tabs, terminal, three, widest,
    };

    const WINDOW: Size<Pixels> = size(px(1920.), px(1080.));
    const FRONT: Surface = Surface::TerminalFirst;

    /// Ida y vuelta sin que se mueva nada, con y sin la de antes, sea la de la superficie que sea.
    fn check(spec: &LayoutSpec, available: Size<Pixels>) {
        for surface in Surface::ALL {
            let state = to_dock(spec, surface, available);
            assert_eq!(to_spec(&state, surface, Some(spec)).as_ref(), Ok(spec));

            let fresh = to_spec(&state, surface, None).unwrap();
            assert!(tree::same_shape(&fresh, spec), "{fresh:?}");
            // Los pesos calculados reparten lo mismo: al volver al dock mide igual.
            let again = to_dock(&fresh, surface, available);
            let same = to_spec(&again, surface, Some(&fresh));
            assert_eq!(same.as_ref(), Ok(&fresh));
        }
    }

    #[test]
    fn ida_y_vuelta_de_las_de_fabrica() {
        for surface in Surface::ALL {
            check(&preset(surface), WINDOW);
            check(&three(surface), WINDOW);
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

    /// Ni de cuál es una revisión, ni que lo es: con los mismos números que una sesión, vuelve
    /// siendo una revisión.
    #[test]
    fn ida_y_vuelta_de_las_que_llevan_revisiones() {
        let agents = PanelSpec::new(PanelId::new(3), PanelKind::Agents);
        for node in [
            LayoutNode::tabs(0, [review(8, 7)]),
            LayoutNode::tabs(1, [review(1, 7), review(2, 7)]),
            LayoutNode::tabs(0, [review(u64::MAX, 0), review(0, u64::MAX)]),
            row([
                (3, LayoutNode::tabs(1, [session(5, 7), review(6, 7)])),
                (1, LayoutNode::tabs(0, [review(7, 8), agents])),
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
            (PanelKind::Review(SessionId::new(7)), "review"),
        ];
        for (kind, name) in kinds {
            let panel = PanelSpec::new(PanelId::new(5), kind);
            let state = panel_state(panel);
            assert_eq!(state.panel_name, name);
            assert_eq!(panel_spec(&state), Ok(panel));
        }

        // Una sesión y una revisión sin decir cuál, y un terminal que dice una.
        for (panel, info, name) in [
            (session(5, 7), terminal(5), "session"),
            (review(5, 7), terminal(5), "review"),
            (terminal(5), session(5, 7), "terminal"),
        ] {
            let mut state = panel_state(panel);
            state.info = panel_state(info).info;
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
        let state = to_dock(&spec(tabs(1, [1, 2])), FRONT, WINDOW);
        assert_eq!(state.center.panel_name, SPLIT);
        assert_eq!(state.center.info.sizes(), Some(&vec![WINDOW.width]));
        assert_eq!(state.center.children.len(), 1);
        assert_eq!(state.center.children[0].info.active_index(), Some(1));
    }

    #[test]
    fn los_pixeles_salen_de_los_pesos() {
        let surface = Surface::EditorFirst;
        let state = to_dock(&three(surface), surface, size(px(1000.), px(500.)));
        // De ancho, menos la zona de los agentes, que tiene un mínimo.
        assert_eq!(state.center.info.sizes(), Some(&vec![px(200.), px(800.)]));
        let right = &state.center.children[1];
        assert_eq!(right.info.sizes(), Some(&vec![px(340.), px(160.)]));
        assert_eq!(right.info.axis(), Some(gpui::Axis::Vertical));
        let state = to_dock(&three(surface), surface, size(px(2000.), px(500.)));
        assert_eq!(state.center.info.sizes(), Some(&vec![px(360.), px(1640.)]));
    }

    /// Lo que miden de ancho los hijos de la raíz, con el terminal delante.
    fn widths(spec: &LayoutSpec, window: f32) -> Vec<f64> {
        widths_in(FRONT, spec, window)
    }

    fn widths_in(surface: Surface, spec: &LayoutSpec, window: f32) -> Vec<f64> {
        let LayoutNode::Split(root) = spec.root() else {
            panic!("no es una división");
        };
        extents(root, f64::from(window), surface)
    }

    /// Los agentes no bajan de 200 px, y los demás se reparten el resto como antes. Va y vuelve
    /// sin que cambie un peso.
    #[test]
    fn la_zona_de_los_agentes_tiene_un_minimo() {
        let first = three(FRONT);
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
        assert_eq!(extents(&stack, 300., FRONT), [150., 150.]);
    }

    /// La barra de sesiones no pasa de 480 px, y los demás se reparten el resto como antes. Va y
    /// vuelve sin que cambie un peso.
    #[test]
    fn la_barra_tiene_un_maximo() {
        let first = three(FRONT);
        for (window, agents) in [(2600., 468.), (2700., 480.), (3840., 480.)] {
            let widths = widths(&first, window);
            assert!((widths[0] - agents).abs() < 1e-3, "{window}: {widths:?}");
            assert!((widths.iter().sum::<f64>() - f64::from(window)).abs() < 1e-3);
            let ratio = widths[1] / widths[2];
            assert!((ratio - 52. / 30.).abs() < 1e-3, "{widths:?}");
            check(&first, size(px(window), px(500.)));
        }
        let editor = three(Surface::EditorFirst);
        assert_eq!(
            widths_in(Surface::EditorFirst, &editor, 4000.),
            [480., 3520.]
        );
        // Con los agentes delante no es una barra.
        let agents = three(Surface::AgentsFirst);
        let widths_there = widths_in(Surface::AgentsFirst, &agents, 4000.);
        assert_eq!(widths_there, [2200., 1800.]);

        // Uno que mide menos de 100 porque lo dicen sus pesos no se lo quita: gana sitio.
        let one = |panel| LayoutNode::tabs(0, [panel]);
        let bar = PanelSpec::new(PanelId::new(3), PanelKind::Agents);
        let thin = spec(row([(30, one(bar)), (69, tabs(0, [1])), (1, tabs(0, [2]))]));
        assert_eq!(widths(&thin, 2000.)[0], 480.);

        // Con otra cosa en su sitio, en otra pestaña o encima, no lo hay: se lo quitaría a ella.
        let covered = LayoutNode::tabs(0, [bar, terminal(4)]);
        let stack = column([(1, one(bar)), (1, tabs(0, [4]))]);
        for shared in [covered, stack] {
            let layout = spec(row([(1, shared), (1, tabs(0, [1]))]));
            assert_eq!(widths(&layout, 2000.), [1000., 1000.]);
        }
        // Sola en una división que está dentro de otra, sí.
        let inner = row([(1, one(bar)), (1, tabs(0, [1]))]);
        let nested = spec(column([(1, inner), (1, tabs(0, [2]))]));
        let state = to_dock(&nested, FRONT, size(px(2000.), px(500.)));
        let sizes = state.center.children[0].info.sizes();
        assert_eq!(sizes, Some(&vec![px(480.), px(1520.)]));
    }

    /// Mover otro borde con la zona de los agentes en su mínimo no le cambia su parte, y al
    /// ensanchar la ventana la recupera. Moverle el suyo, sí.
    #[test]
    fn mover_otro_borde_no_ensancha_a_los_agentes() {
        let before = three(FRONT);
        let narrow = size(px(800.), px(500.));
        let moved = |sizes: [f32; 3]| {
            let mut state = to_dock(&before, FRONT, narrow);
            *sizes_mut(&mut state.center) = sizes.map(px).into();
            let after = to_spec(&state, FRONT, Some(&before)).unwrap();
            // Lo que se guarda es lo que se ve.
            let is_told = is_as_told(&state, FRONT, &after);
            assert_eq!(is_told, sizes[0] >= 200., "{sizes:?}");
            after
        };
        let after = moved([200., 300., 300.]);
        assert!((widths(&after, 1920.)[0] - 345.6).abs() < 0.5);
        assert_eq!(widths(&after, 800.)[1].round(), 300.);
        let after = moved([260., 300., 240.]);
        assert_eq!(widths(&after, 1400.)[0].round(), 455.);

        // Al llevar la pestaña de uno a otra división, los hijos son otros.
        let mut state = to_dock(&before, FRONT, narrow);
        state.center.children.truncate(2);
        *sizes_mut(&mut state.center) = vec![px(200.), px(600.)];
        let after = to_spec(&state, FRONT, Some(&before)).unwrap();
        assert!((widths(&after, 1920.)[0] - 345.6).abs() < 0.5);

        // Con sitio de sobra, los 200 los ha elegido él.
        let mut state = to_dock(&before, FRONT, WINDOW);
        *sizes_mut(&mut state.center) = vec![px(200.), px(1144.), px(576.)];
        let after = to_spec(&state, FRONT, Some(&before)).unwrap();
        assert!((widths(&after, 3840.)[0] - 400.).abs() < 0.5);
    }

    /// Lo mismo en su máximo: mover otro borde en una ventana ancha no la deja más estrecha en una
    /// de serie. Moverle el suyo, sí, y más allá del máximo hay que volver a poner la disposición.
    #[test]
    fn mover_otro_borde_no_estrecha_la_barra() {
        let before = three(FRONT);
        let wide = size(px(3840.), px(500.));
        for (sizes, usual, told) in [
            ([480., 2360., 1000.], 230.4, true),
            ([400., 2440., 1000.], 400. / 3., true),
            ([960., 1880., 1000.], 320., false),
        ] {
            let mut state = to_dock(&before, FRONT, wide);
            *sizes_mut(&mut state.center) = sizes.map(px).into();
            let after = to_spec(&state, FRONT, Some(&before)).unwrap();
            assert_eq!(is_as_told(&state, FRONT, &after), told, "{sizes:?}");
            // Lo que le toca por sus pesos en una de 1.280.
            let share = agents_share(after.root()).unwrap() * 1280.;
            assert!((share - usual).abs() < 0.5, "{sizes:?}: {share}");
            let others = widths(&after, 3840.);
            let ratio = f64::from(sizes[1] / sizes[2]);
            assert!((others[1] / others[2] - ratio).abs() < 0.01, "{others:?}");
        }
        // Con los agentes delante, los 480 los ha elegido él.
        let before = three(Surface::AgentsFirst);
        let mut state = to_dock(&before, Surface::AgentsFirst, wide);
        *sizes_mut(&mut state.center) = vec![px(480.), px(3360.)];
        let after = to_spec(&state, Surface::AgentsFirst, Some(&before)).unwrap();
        assert!((agents_share(after.root()).unwrap() - 0.125).abs() < 1e-3);
    }

    /// De una zona que se deja por debajo del mínimo dos veces en el mismo sitio salen los
    /// mismos pesos, y aun así hay que volver a poner la disposición.
    #[test]
    fn mas_estrecha_que_el_minimo_no_es_como_se_dijo() {
        let mut before = three(FRONT);
        for turn in 0..2 {
            let mut state = to_dock(&before, FRONT, size(px(800.), px(500.)));
            assert!(is_as_told(&state, FRONT, &before));
            *sizes_mut(&mut state.center) = vec![px(150.), px(410.), px(240.)];
            let after = to_spec(&state, FRONT, Some(&before)).unwrap();
            assert_eq!(after == before, turn == 1);
            assert!(!is_as_told(&state, FRONT, &after));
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
        let of = |beside: PanelSpec, place| room(&layout, FRONT, window, beside, place);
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
        let before = three(FRONT);
        for available in [Size::default(), size(px(0.), px(600.))] {
            let state = to_dock(&before, FRONT, available);
            let sizes = state.center.info.sizes().unwrap();
            assert!(sizes.iter().all(|size| *size > px(0.)), "{sizes:?}");
            assert_eq!(to_spec(&state, FRONT, Some(&before)), Ok(before.clone()));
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
        let surface = Surface::EditorFirst;
        let before = three(surface);
        let mut state = to_dock(&before, surface, size(px(1000.), px(500.)));
        *sizes_mut(&mut state.center.children[1]) = vec![px(250.), px(250.)];
        let after = to_spec(&state, surface, Some(&before)).unwrap();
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
        let before = three(FRONT);
        let moved = |by: f32| {
            let mut state = to_dock(&before, FRONT, size(px(1000.), px(500.)));
            let sizes = sizes_mut(&mut state.center);
            sizes[0] += px(by);
            sizes[1] -= px(by);
            to_spec(&state, FRONT, Some(&before)).unwrap() != before
        };
        assert!(!moved(0.4) && !moved(-0.4));
        assert!(moved(1.) && moved(-1.));
    }

    /// Un panel sin sitio pesa lo mínimo, no cero, y sigue estando.
    #[test]
    fn un_panel_aplastado_no_desaparece() {
        let before = three(FRONT);
        let mut state = to_dock(&before, FRONT, WINDOW);
        *sizes_mut(&mut state.center) = vec![px(0.), px(1920.), px(0.)];
        let after = to_spec(&state, FRONT, Some(&before)).unwrap();
        let LayoutNode::Split(root) = after.root() else {
            panic!("no es una división");
        };
        let weights: Vec<_> = root.children.iter().map(|child| child.weight).collect();
        assert_eq!(weights, [1, 10_000, 1]);
    }

    #[test]
    fn lo_que_no_es_una_disposicion_se_rechaza() {
        let good = to_dock(&three(FRONT), FRONT, WINDOW);

        let empty = DockAreaState::default();
        assert!(matches!(
            to_spec(&empty, FRONT, None),
            Err(DockError::UnknownPanel(_))
        ));
        let mut empty = good.clone();
        empty.center.children.clear();
        assert_eq!(to_spec(&empty, FRONT, None), Err(DockError::Empty));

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
            assert_eq!(to_spec(&state, FRONT, None), Err(DockError::SideDocks));
        }

        let mut unknown = good.clone();
        unknown.center.children[0].children[0].panel_name = "otro".to_owned();
        let error = to_spec(&unknown, FRONT, None).unwrap_err();
        assert_eq!(error, DockError::UnknownPanel("otro".to_owned()));
        assert_eq!(error.to_string(), "tiene un panel desconocido, «otro»");

        let mut repeated = good;
        let first = repeated.center.children[0].clone();
        repeated.center.children[1] = first;
        assert!(matches!(
            to_spec(&repeated, FRONT, None),
            Err(DockError::Layout(LayoutError::DuplicatePanelId { .. }))
        ));
    }
}
