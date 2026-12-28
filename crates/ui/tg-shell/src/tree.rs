//! Lo que se le pregunta y lo que se le hace al árbol de una disposición. Nada de
//! aquí sabe de ventanas.

use tg_types::{
    Axis, LayoutError, LayoutNode, LayoutSpec, PanelKind, PanelSpec, Split, SplitChild, Surface,
    TabGroup,
};

use crate::panel::class;

/// El total que se reparten los pesos que se calculan: con uno así, lo que se redondea
/// en una ventana de 4K es menos de medio píxel.
const WEIGHTS_TOTAL: f64 = 10_000.;

/// Los pesos de unos hijos que ocupan `shares`, en la medida que sea. Ninguno es cero,
/// que no vale en una disposición.
pub(crate) fn weights(shares: &[f64]) -> Vec<u16> {
    let share = |share: f64| if share.is_finite() { share.max(0.) } else { 0. };
    let total: f64 = shares.iter().copied().map(share).sum();
    shares
        .iter()
        .map(|&one| {
            if total > 0. {
                // El tope de `clamp` cabe en un `u16`, y la conversión no corta nada.
                (share(one) / total * WEIGHTS_TOTAL)
                    .round()
                    .clamp(1., WEIGHTS_TOTAL) as u16
            } else {
                1
            }
        })
        .collect()
}

/// Una división con estos hijos, bien formada: sin ninguno no hay nada, con uno es él,
/// y los de un hijo con el mismo eje pasan a ser suyos.
pub(crate) fn split(axis: Axis, mut children: Vec<SplitChild>) -> Option<LayoutNode> {
    if children.len() < 2 {
        return children.pop().map(|child| child.node);
    }
    let same_axis =
        |node: &LayoutNode| matches!(node, LayoutNode::Split(split) if split.axis == axis);
    if !children.iter().any(|child| same_axis(&child.node)) {
        return Some(LayoutNode::Split(Split { axis, children }));
    }
    let (mut shares, mut nodes) = (Vec::new(), Vec::new());
    for SplitChild { weight, node } in children {
        match node {
            LayoutNode::Split(inner) if inner.axis == axis => {
                let total = inner.total_weight() as f64;
                for child in inner.children {
                    shares.push(f64::from(weight) * f64::from(child.weight) / total);
                    nodes.push(child.node);
                }
            }
            node => {
                shares.push(f64::from(weight));
                nodes.push(node);
            }
        }
    }
    let children = weights(&shares).into_iter().zip(nodes);
    Some(LayoutNode::split(axis, children))
}

/// Los grupos de pestañas, de izquierda a derecha y de arriba abajo.
pub(crate) fn groups(spec: &LayoutSpec) -> Vec<&TabGroup> {
    groups_in(spec.root())
}

/// Lo mismo, de un trozo.
fn groups_in(node: &LayoutNode) -> Vec<&TabGroup> {
    fn add<'a>(node: &'a LayoutNode, found: &mut Vec<&'a TabGroup>) {
        match node {
            LayoutNode::Split(split) => {
                for child in &split.children {
                    add(&child.node, found);
                }
            }
            LayoutNode::Tabs(tabs) => found.push(tabs),
        }
    }
    let mut found = Vec::new();
    add(node, &mut found);
    found
}

/// Los paneles a la vista: el de delante de cada grupo.
pub(crate) fn shown(spec: &LayoutSpec) -> impl Iterator<Item = PanelSpec> {
    shown_in(spec.root())
}

fn shown_in(node: &LayoutNode) -> impl Iterator<Item = PanelSpec> {
    groups_in(node)
        .into_iter()
        .filter_map(|group| group.panels.get(group.active).copied())
}

/// El panel que se lleva el foco al poner la disposición de `surface`: el primero a la
/// vista de la clase que esa superficie pone delante, y si no hay, el primero a la vista.
///
/// Uno tapado por otra pestaña no se saca: la disposición vuelve como se dejó.
pub(crate) fn front(spec: &LayoutSpec, surface: Surface) -> Option<PanelSpec> {
    shown(spec)
        .find(|panel| class(panel.kind) == surface.front())
        .or_else(|| shown(spec).next())
}

/// Dónde se abre el panel de una sesión, o un terminal en una pestaña, y visto desde cuál: junto al
/// que tiene el foco, si es de una sesión o un terminal; si no, junto a la primera sesión a la
/// vista, o junto al primer terminal; y si no hay ninguno, a la derecha del último panel.
pub(crate) fn home(spec: &LayoutSpec, focused: Option<PanelSpec>) -> Option<(PanelSpec, Place)> {
    let is_kin = |panel: &PanelSpec| class(panel.kind) == PanelKind::Terminal;
    let is_session = |panel: &PanelSpec| matches!(panel.kind, PanelKind::Session(_));
    let beside = (focused.filter(is_kin))
        .or_else(|| shown(spec).find(is_session))
        .or_else(|| shown(spec).find(is_kin));
    let last = || Some((shown(spec).last()?, Place::Right));
    beside.map(|beside| (beside, Place::Tab)).or_else(last)
}

/// Si las dos tienen los mismos paneles en los mismos sitios, aunque no midan lo mismo ni
/// se vean las mismas pestañas.
pub(crate) fn same_shape(a: &LayoutSpec, b: &LayoutSpec) -> bool {
    fn same(a: &LayoutNode, b: &LayoutNode) -> bool {
        match (a, b) {
            (LayoutNode::Tabs(a), LayoutNode::Tabs(b)) => a.panels == b.panels,
            (LayoutNode::Split(a), LayoutNode::Split(b)) => {
                a.axis == b.axis
                    && a.children.len() == b.children.len()
                    && a.children
                        .iter()
                        .zip(&b.children)
                        .all(|(a, b)| same(&a.node, &b.node))
            }
            _ => false,
        }
    }
    same(a.root(), b.root())
}

/// La disposición sin ese panel. `None` si era el único.
///
/// Si se va con él su grupo, lo que ocupaba es para el que tenga al lado en su división,
/// si en él se ve un panel de su clase: el de antes o, si no, el de después. Los demás no se
/// mueven, y así cerrar lo que se acaba de abrir al dividir lo deja todo como estaba. Si no
/// hay ninguno, se lo reparten los de la división, en la proporción que tenían.
pub(crate) fn without(spec: &LayoutSpec, panel: PanelSpec) -> Option<LayoutSpec> {
    fn prune(node: &LayoutNode, panel: PanelSpec) -> Option<LayoutNode> {
        match node {
            LayoutNode::Split(old) => {
                let mut children: Vec<SplitChild> = Vec::new();
                let mut gone = None;
                for SplitChild { weight, node } in &old.children {
                    match prune(node, panel) {
                        Some(node) => children.push(SplitChild {
                            weight: *weight,
                            node,
                        }),
                        None => gone = Some((children.len(), *weight)),
                    }
                }
                if let Some((next, weight)) = gone {
                    give(&mut children, next, weight, panel.kind);
                }
                split(old.axis, children)
            }
            LayoutNode::Tabs(tabs) => {
                let mut tabs = tabs.clone();
                if let Some(index) = tabs.panels.iter().position(|one| *one == panel) {
                    tabs.panels.remove(index);
                    // Se ve la siguiente, y si era la última, la anterior.
                    if index < tabs.active || tabs.active == tabs.panels.len() {
                        tabs.active = tabs.active.saturating_sub(1);
                    }
                }
                (!tabs.panels.is_empty()).then_some(LayoutNode::Tabs(tabs))
            }
        }
    }
    /// Le da `weight` al hijo de antes de `next` o a él, si se ve en ellos uno de esa clase.
    fn give(children: &mut [SplitChild], next: usize, weight: u16, kind: PanelKind) {
        let is_kin = |at: &usize| {
            let child = children.get(*at);
            let is_kin = |one: PanelSpec| class(one.kind) == class(kind);
            child.is_some_and(|child| shown_in(&child.node).any(is_kin))
        };
        let before = next.checked_sub(1).filter(is_kin);
        let Some(heir) = before.or_else(|| Some(next).filter(is_kin)) else {
            return;
        };
        let shares = children.iter().enumerate().map(|(at, child)| {
            let extra = if at == heir { weight } else { 0 };
            f64::from(child.weight) + f64::from(extra)
        });
        let shares: Vec<_> = shares.collect();
        for (child, weight) in children.iter_mut().zip(weights(&shares)) {
            child.weight = weight;
        }
    }
    // Quitar un panel de una disposición que vale da otra que vale.
    LayoutSpec::new(prune(spec.root(), panel)?).ok()
}

/// La disposición con `new` en el sitio de `old`. `None` si ya hay otro con su número.
pub(crate) fn replaced(spec: &LayoutSpec, old: PanelSpec, new: PanelSpec) -> Option<LayoutSpec> {
    fn put(node: &mut LayoutNode, old: PanelSpec, new: PanelSpec) {
        match node {
            LayoutNode::Split(split) => {
                for child in &mut split.children {
                    put(&mut child.node, old, new);
                }
            }
            LayoutNode::Tabs(tabs) => {
                if let Some(panel) = tabs.panels.iter_mut().find(|panel| **panel == old) {
                    *panel = new;
                }
            }
        }
    }
    let mut root = spec.root().clone();
    put(&mut root, old, new);
    LayoutSpec::new(root).ok()
}

/// Dónde va un panel nuevo, visto desde otro.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    /// En la pestaña siguiente, que es la que se ve.
    Tab,
    /// A la derecha, en un grupo suyo.
    Right,
    /// Debajo, en un grupo suyo.
    Below,
}

/// La disposición con `new` donde diga `place`, visto desde `beside`, que está en ella. Al
/// dividir, los dos grupos se reparten a partes iguales el sitio que tenía uno. Falla si
/// no cabe.
pub(crate) fn with(
    spec: &LayoutSpec,
    new: PanelSpec,
    beside: PanelSpec,
    place: Place,
) -> Result<LayoutSpec, LayoutError> {
    fn add(node: &LayoutNode, new: PanelSpec, beside: PanelSpec, place: Place) -> LayoutNode {
        match node {
            LayoutNode::Split(old) => {
                let children = old.children.iter().map(|child| SplitChild {
                    weight: child.weight,
                    node: add(&child.node, new, beside, place),
                });
                // Tiene los mismos hijos que antes, así que nunca se queda sin ninguno.
                split(old.axis, children.collect()).unwrap_or_else(|| node.clone())
            }
            LayoutNode::Tabs(old) => {
                let Some(index) = old.panels.iter().position(|one| *one == beside) else {
                    return node.clone();
                };
                let axis = match place {
                    Place::Tab => {
                        let mut tabs = old.clone();
                        tabs.active = index + 1;
                        tabs.panels.insert(tabs.active, new);
                        return LayoutNode::Tabs(tabs);
                    }
                    Place::Right => Axis::Horizontal,
                    Place::Below => Axis::Vertical,
                };
                LayoutNode::split(axis, [(1, node.clone()), (1, LayoutNode::tabs(0, [new]))])
            }
        }
    }
    LayoutSpec::new(add(spec.root(), new, beside, place))
}

/// Hacia dónde se busca el panel de al lado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    Left,
    Right,
    Up,
    Down,
}

/// Lo que ocupa un grupo, en partes de la ventana: el principio y el final en cada eje.
struct Area {
    x: (f64, f64),
    y: (f64, f64),
}

/// Dos bordes más cerca que esto son el mismo: es lo que se pierde al calcularlos.
const EDGE: f64 = 1e-6;

/// Cada panel a la vista y el sitio que le dan los pesos.
fn areas(spec: &LayoutSpec) -> Vec<(PanelSpec, Area)> {
    fn add(node: &LayoutNode, area: Area, found: &mut Vec<(PanelSpec, Area)>) {
        match node {
            LayoutNode::Split(split) => {
                let (from, to) = match split.axis {
                    Axis::Horizontal => area.x,
                    Axis::Vertical => area.y,
                };
                let part = (to - from) / split.total_weight() as f64;
                let mut start = from;
                for child in &split.children {
                    let end = start + part * f64::from(child.weight);
                    let inside = match split.axis {
                        Axis::Horizontal => Area {
                            x: (start, end),
                            y: area.y,
                        },
                        Axis::Vertical => Area {
                            x: area.x,
                            y: (start, end),
                        },
                    };
                    add(&child.node, inside, found);
                    start = end;
                }
            }
            LayoutNode::Tabs(tabs) => {
                found.extend(tabs.panels.get(tabs.active).map(|panel| (*panel, area)));
            }
        }
    }
    let mut found = Vec::new();
    let whole = Area {
        x: (0., 1.),
        y: (0., 1.),
    };
    add(spec.root(), whole, &mut found);
    found
}

/// El panel a la vista que está pegado a `panel` por ese lado. Si hay varios, el que
/// comparte más borde con él, y entre iguales el primero. En el borde de la ventana no hay
/// ninguno: no se da la vuelta.
pub(crate) fn neighbor(spec: &LayoutSpec, panel: PanelSpec, side: Side) -> Option<PanelSpec> {
    let areas = areas(spec);
    let (_, here) = areas.iter().find(|(one, _)| *one == panel)?;
    let mut best: Option<(PanelSpec, f64)> = None;
    for (other, there) in &areas {
        let (gap, a, b) = match side {
            Side::Left => (here.x.0 - there.x.1, here.y, there.y),
            Side::Right => (there.x.0 - here.x.1, here.y, there.y),
            Side::Up => (here.y.0 - there.y.1, here.x, there.x),
            Side::Down => (there.y.0 - here.y.1, here.x, there.x),
        };
        let shared = a.1.min(b.1) - a.0.max(b.0);
        let least = best.map_or(0., |(_, shared)| shared);
        if gap.abs() < EDGE && shared > least + EDGE {
            best = Some((*other, shared));
        }
    }
    best.map(|(panel, _)| panel)
}

/// La pestaña siguiente a `panel` en su grupo, o la anterior. De la última se pasa a la
/// primera. `None` si está sola.
pub(crate) fn turn(spec: &LayoutSpec, panel: PanelSpec, forward: bool) -> Option<PanelSpec> {
    let groups = groups(spec);
    let panels = &groups
        .into_iter()
        .find(|group| group.panels.contains(&panel))?
        .panels;
    let index = panels.iter().position(|one| *one == panel)?;
    let step = if forward { 1 } else { panels.len() - 1 };
    let next = panels[(index + step) % panels.len()];
    (next != panel).then_some(next)
}

/// Una disposición con la forma de `shape` y los paneles de `known`: en el sitio de cada
/// panel de `shape` van, en pestañas, todos los de su clase. El de una clase de la que no
/// hay ninguno lo da `missing`. A la vista queda `front`, si está, y si no, el primero.
pub(crate) fn fill(
    shape: &LayoutSpec,
    known: &[PanelSpec],
    front: Option<PanelSpec>,
    mut missing: impl FnMut(PanelKind) -> PanelSpec,
) -> Result<LayoutSpec, LayoutError> {
    fn add(
        node: &LayoutNode,
        known: &mut Vec<PanelSpec>,
        front: Option<PanelSpec>,
        missing: &mut impl FnMut(PanelKind) -> PanelSpec,
    ) -> LayoutNode {
        match node {
            LayoutNode::Split(old) => {
                let children = old.children.iter().map(|child| {
                    let node = add(&child.node, known, front, missing);
                    (child.weight, node)
                });
                LayoutNode::split(old.axis, children.collect::<Vec<_>>())
            }
            LayoutNode::Tabs(old) => {
                let mut panels = Vec::new();
                for PanelSpec { kind, .. } in &old.panels {
                    let before = panels.len();
                    let is_kin = |panel: &mut PanelSpec| class(panel.kind) == class(*kind);
                    panels.extend(known.extract_if(.., is_kin));
                    if panels.len() == before {
                        panels.push(missing(*kind));
                    }
                }
                let active = panels.iter().position(|panel| Some(*panel) == front);
                LayoutNode::tabs(active.unwrap_or(0), panels)
            }
        }
    }
    let mut known = known.to_vec();
    LayoutSpec::new(add(shape.root(), &mut known, front, &mut missing))
}

/// A quién le toca el foco cuando se cierra `closed`, que estaba en `before`: al que queda
/// a la vista en su grupo. Si no queda grupo, al más cercano de su clase en el orden de
/// [`groups`]: al cerrar un terminal se sigue escribiendo en otro. Si no hay ninguno, al
/// más cercano sin más. Entre dos igual de cerca, al de antes, que es desde el que se abren
/// los nuevos.
pub(crate) fn heir(
    before: &LayoutSpec,
    after: &LayoutSpec,
    closed: PanelSpec,
) -> Option<PanelSpec> {
    let (index, group) = groups(before)
        .into_iter()
        .enumerate()
        .find(|(_, group)| group.panels.contains(&closed))?;
    if group.panels.len() > 1 {
        return shown(after).nth(index);
    }
    let far = |(at, panel): &(usize, PanelSpec)| {
        let is_after = *at >= index;
        let between = if is_after { at - index } else { index - at - 1 };
        (class(panel.kind) != class(closed.kind), between, is_after)
    };
    let heir = shown(after).enumerate().min_by_key(far);
    heir.map(|(_, panel)| panel)
}

#[cfg(test)]
mod tests {
    use tg_types::PanelKind::{Agents, Editor, Terminal};
    use tg_types::{PanelId, PanelKind, preset};

    use super::*;
    use crate::testing::{Random, column, review, row, session, spec, tabs, terminal, three};

    fn panel(id: u64, kind: PanelKind) -> PanelSpec {
        PanelSpec::new(PanelId::new(id), kind)
    }

    /// Un grupo con un solo panel.
    fn one(id: u64, kind: PanelKind) -> LayoutNode {
        LayoutNode::tabs(0, [panel(id, kind)])
    }

    #[test]
    fn los_pesos_nunca_son_cero() {
        assert_eq!(weights(&[1., 1.]), [5000, 5000]);
        assert_eq!(weights(&[0., 100.]), [1, 10_000]);
        assert_eq!(weights(&[1e-9, 1e9]), [1, 10_000]);
        assert_eq!(weights(&[0., 0.]), [1, 1]);
        assert_eq!(weights(&[f64::NAN, 5., -3.]), [1, 10_000, 1]);
        assert_eq!(weights(&[f64::INFINITY, 1.]), [1, 10_000]);
        assert_eq!(weights(&[]), [0; 0]);
    }

    #[test]
    fn el_foco_va_al_panel_de_la_superficie() {
        for surface in Surface::ALL {
            for spec in [preset(surface), three(surface)] {
                let front = front(&spec, surface).unwrap();
                assert_eq!(front.kind, surface.front());
            }
        }
    }

    #[test]
    fn un_panel_tapado_no_se_saca_para_darle_el_foco() {
        let editor = PanelSpec::new(PanelId::new(9), PanelKind::Editor);
        let hidden = spec(row([
            (1, tabs(0, [1, 2])),
            (1, LayoutNode::tabs(0, [terminal(3), editor])),
        ]));
        assert_eq!(front(&hidden, Surface::EditorFirst), Some(terminal(1)));
    }

    #[test]
    fn cerrar_un_panel_reparte_su_sitio_en_proporcion() {
        let before = spec(row([
            (18, one(1, Agents)),
            (52, tabs(0, [2])),
            (30, one(3, Editor)),
        ]));
        let after = spec(row([(18, one(1, Agents)), (30, one(3, Editor))]));
        assert_eq!(without(&before, terminal(2)), Some(after));
        // El que no está no cambia nada.
        assert_eq!(without(&before, terminal(9)), Some(before));
    }

    /// Si al lado hay otro de su tipo, el sitio es para él, y no se mueve nada más.
    #[test]
    fn el_sitio_del_que_se_cierra_es_para_el_de_al_lado() {
        let before = spec(row([
            (18, one(1, Agents)),
            (26, tabs(0, [2])),
            (26, tabs(0, [3])),
            (30, one(4, Editor)),
        ]));
        for (closed, left) in [(3, 2), (2, 3)] {
            let after = spec(row([
                (1800, one(1, Agents)),
                (5200, tabs(0, [left])),
                (3000, one(4, Editor)),
            ]));
            assert_eq!(without(&before, terminal(closed)), Some(after), "{closed}");
        }

        // Entre dos de su tipo, para el de antes. Vale también uno que está en una división.
        let stack = || column([(1, one(1, Editor)), (1, tabs(0, [2]))]);
        let before = spec(row([(1, stack()), (1, tabs(0, [3])), (2, tabs(0, [4]))]));
        let after = spec(row([(5000, stack()), (5000, tabs(0, [4]))]));
        assert_eq!(without(&before, terminal(3)), Some(after));

        // Uno tapado por otra pestaña no cuenta: no se ve que sea de su tipo.
        let covered = LayoutNode::tabs(0, [panel(1, Editor), terminal(2)]);
        let before = spec(row([
            (1, covered.clone()),
            (2, tabs(0, [3])),
            (1, one(4, Agents)),
        ]));
        let after = spec(row([(1, covered), (1, one(4, Agents))]));
        assert_eq!(without(&before, terminal(3)), Some(after));

        // Los pesos de un archivo pueden ser los más altos que hay.
        let before = spec(row([
            (u16::MAX, tabs(0, [1])),
            (u16::MAX, tabs(0, [2])),
            (u16::MAX, tabs(0, [3])),
        ]));
        let after = spec(row([(6667, tabs(0, [1])), (3333, tabs(0, [3]))]));
        assert_eq!(without(&before, terminal(2)), Some(after));
    }

    /// Dividir y cerrar lo que se ha abierto deja a todos con lo que medían.
    #[test]
    fn cerrar_lo_que_se_acaba_de_dividir_lo_deja_como_estaba() {
        let share = |spec: &LayoutSpec| {
            let areas = areas(spec).into_iter();
            let areas = areas.map(|(panel, area)| {
                let round = |at: f64| (at * 1000.).round();
                (panel, [area.x.0, area.x.1, area.y.0, area.y.1].map(round))
            });
            areas.collect::<Vec<_>>()
        };
        for surface in Surface::ALL {
            let before = three(surface);
            let found = before.panels().find(|panel| panel.kind == Terminal);
            let beside = *found.unwrap();
            for place in [Place::Right, Place::Below] {
                let opened = with(&before, terminal(50), beside, place).unwrap();
                let after = without(&opened, terminal(50)).unwrap();
                assert!(same_shape(&before, &after));
                assert_eq!(share(&before), share(&after), "{surface:?} {place:?}");
            }
        }
    }

    #[test]
    fn cerrar_deshace_las_divisiones_que_sobran() {
        // Al quitar el 2, la columna se queda con la fila, que es del eje de la raíz.
        let before = spec(row([
            (50, tabs(0, [1])),
            (
                50,
                column([
                    (1, tabs(0, [2])),
                    (1, row([(1, tabs(0, [3])), (3, tabs(0, [4]))])),
                ]),
            ),
        ]));
        let after = spec(row([
            (5000, tabs(0, [1])),
            (1250, tabs(0, [3])),
            (3750, tabs(0, [4])),
        ]));
        assert_eq!(without(&before, terminal(2)), Some(after));

        let two = spec(row([(50, tabs(0, [1])), (50, tabs(0, [2]))]));
        assert_eq!(without(&two, terminal(1)), Some(spec(tabs(0, [2]))));
        assert_eq!(without(&spec(tabs(0, [2])), terminal(2)), None);
    }

    #[test]
    fn cambiar_un_panel_por_otro_no_mueve_nada() {
        let layout = |id| {
            spec(row([
                (3, one(1, Agents)),
                (5, column([(1, tabs(1, [2, id])), (2, tabs(0, [4]))])),
            ]))
        };
        let changed = replaced(&layout(3), terminal(3), terminal(9));
        assert_eq!(changed, Some(layout(9)));
        assert_eq!(replaced(&layout(3), terminal(3), terminal(4)), None);
    }

    #[test]
    fn al_cerrar_una_pestana_se_ve_la_de_al_lado() {
        for (active, closed, now) in [
            (1, 11, 12),
            (1, 12, 11),
            (1, 10, 11),
            (2, 12, 11),
            (0, 10, 11),
        ] {
            let before = spec(tabs(active, [10, 11, 12]));
            let after = without(&before, terminal(closed)).unwrap();
            assert_eq!(
                shown(&after).next(),
                Some(terminal(now)),
                "{active} {closed}"
            );
        }
    }

    #[test]
    fn el_foco_de_un_panel_cerrado_pasa_a_su_vecino() {
        let before = spec(row([
            (1, tabs(0, [1])),
            (1, tabs(1, [2, 3])),
            (1, tabs(0, [4])),
        ]));
        for (closed, heir_id) in [(1, 3), (3, 2), (2, 3), (4, 3)] {
            let closed = terminal(closed);
            let after = without(&before, closed).unwrap();
            assert_eq!(heir(&before, &after, closed), Some(terminal(heir_id)));
        }
    }

    /// Al cerrar un terminal se sigue escribiendo en otro, si lo hay, y mejor en el que
    /// está más cerca. Cerrar el que se acaba de abrir devuelve el foco al de antes.
    #[test]
    fn el_foco_busca_otro_del_mismo_tipo() {
        let next = |before: &LayoutSpec, closed: PanelSpec| {
            let after = without(before, closed).unwrap();
            heir(before, &after, closed).unwrap()
        };
        for surface in Surface::ALL {
            let before = three(surface);
            let found = before.panels().find(|panel| panel.kind == Terminal);
            let beside = *found.unwrap();
            for place in [Place::Tab, Place::Right, Place::Below] {
                let opened = with(&before, terminal(50), beside, place).unwrap();
                assert_eq!(next(&opened, terminal(50)), beside, "{surface:?} {place:?}");
                assert_eq!(next(&opened, beside), terminal(50), "{surface:?} {place:?}");
            }
        }

        let before = spec(row([
            (1, tabs(0, [1])),
            (1, tabs(0, [2])),
            (1, one(3, Editor)),
            (1, one(4, Agents)),
            (1, tabs(0, [5])),
        ]));
        for (closed, heir) in [
            // El primero no tiene ninguno antes.
            (terminal(1), terminal(2)),
            (terminal(2), terminal(1)),
            // Aunque haya dos de otro tipo en medio.
            (terminal(5), terminal(2)),
            // Sin otro de su tipo, el de antes, que está igual de cerca que el de después.
            (panel(3, Editor), terminal(2)),
            (panel(4, Agents), panel(3, Editor)),
        ] {
            assert_eq!(next(&before, closed), heir, "{closed:?}");
        }
    }

    #[test]
    fn la_forma_no_cuenta_los_pesos_ni_la_activa() {
        let one = spec(row([(1, tabs(0, [1])), (1, tabs(0, [2]))]));
        let other = |node| same_shape(&one, &spec(node));
        assert!(other(row([(7, tabs(0, [1])), (3, tabs(0, [2]))])));
        assert!(!other(column([(1, tabs(0, [1])), (1, tabs(0, [2]))])));
        assert!(!other(row([(1, tabs(0, [2])), (1, tabs(0, [1]))])));
        assert!(!other(tabs(0, [1, 2])));
        assert!(same_shape(&spec(tabs(0, [1, 2])), &spec(tabs(1, [1, 2]))));
        assert!(!same_shape(&spec(tabs(0, [1, 2])), &spec(tabs(0, [2, 1]))));
    }

    #[test]
    fn una_pestana_nueva_va_detras_de_la_suya_y_se_ve() {
        let before = spec(row([(3, tabs(0, [1, 2])), (1, tabs(0, [3]))]));
        let after = with(&before, terminal(9), terminal(1), Place::Tab);
        let expected = spec(row([(3, tabs(1, [1, 9, 2])), (1, tabs(0, [3]))]));
        assert_eq!(after, Ok(expected));
    }

    #[test]
    fn dividir_parte_en_dos_el_sitio_del_grupo() {
        let new = terminal(9);
        // Sola en la ventana.
        let one = spec(tabs(1, [1, 2]));
        let halves = [(1, tabs(1, [1, 2])), (1, tabs(0, [9]))];
        assert_eq!(
            with(&one, new, terminal(2), Place::Right),
            Ok(spec(row(halves.clone())))
        );
        assert_eq!(
            with(&one, new, terminal(2), Place::Below),
            Ok(spec(column(halves)))
        );
        // Dentro de una división del mismo eje pasa a ser un hijo más, y los demás miden lo
        // mismo.
        let two = spec(row([(1, tabs(0, [1])), (3, tabs(0, [2]))]));
        assert_eq!(
            with(&two, new, terminal(1), Place::Right),
            Ok(spec(row([
                (1250, tabs(0, [1])),
                (1250, tabs(0, [9])),
                (7500, tabs(0, [2])),
            ])))
        );
        assert_eq!(
            with(&two, new, terminal(1), Place::Below),
            Ok(spec(row([
                (1, column([(1, tabs(0, [1])), (1, tabs(0, [9]))])),
                (3, tabs(0, [2])),
            ])))
        );
    }

    #[test]
    fn lo_que_no_cabe_no_se_pone() {
        let deep = spec(crate::testing::deepest());
        let split = with(&deep, terminal(99), terminal(1), Place::Below);
        let other = with(&deep, terminal(99), terminal(1), Place::Right);
        // Uno de los dos ejes es el de la última división, y ahí sí cabe.
        assert_ne!(split.is_ok(), other.is_ok());
        assert!(with(&deep, terminal(99), terminal(1), Place::Tab).is_ok());
        let full = spec(crate::testing::widest());
        assert!(with(&full, terminal(9999), terminal(64), Place::Tab).is_err());
    }

    #[test]
    fn el_panel_de_al_lado_es_el_que_se_ve_ahi() {
        use Side::{Down, Left, Right, Up};
        // ┌───┬───────┬───┐
        // │   │ 2 (3) │   │
        // │ 1 ├───┬───┤ 6 │
        // │   │ 4 │ 5 │   │
        // └───┴───┴───┴───┘
        let bottom = row([(1, tabs(0, [4])), (3, tabs(0, [5]))]);
        let middle = column([(2, tabs(0, [2, 3])), (1, bottom)]);
        let layout = spec(row([(1, tabs(0, [1])), (3, middle), (1, tabs(0, [6]))]));
        for (from, side, to) in [
            (1, Left, None),
            (1, Up, None),
            (1, Down, None),
            // El 2 comparte dos tercios del borde, y el 4 uno.
            (1, Right, Some(2)),
            (2, Left, Some(1)),
            (2, Right, Some(6)),
            (2, Down, Some(5)),
            (4, Up, Some(2)),
            (4, Left, Some(1)),
            (4, Right, Some(5)),
            (5, Right, Some(6)),
            (5, Up, Some(2)),
            (6, Left, Some(2)),
            (6, Right, None),
            // El 3 no se ve.
            (3, Left, None),
        ] {
            let found = neighbor(&layout, terminal(from), side);
            assert_eq!(found, to.map(terminal), "{from} {side:?}");
        }
    }

    /// Entre iguales, el primero, aunque las cuentas no salgan exactas.
    #[test]
    fn entre_dos_vecinos_iguales_va_el_primero() {
        let thirds = column([(1, tabs(0, [2])), (1, tabs(0, [3])), (1, tabs(0, [4]))]);
        let layout = spec(row([(7, tabs(0, [1])), (3, thirds)]));
        assert_eq!(
            neighbor(&layout, terminal(1), Side::Right),
            Some(terminal(2))
        );
    }

    #[test]
    fn las_pestanas_dan_la_vuelta() {
        let layout = spec(row([(1, tabs(0, [1, 2, 3])), (1, tabs(0, [4]))]));
        for (from, next, previous) in [(1, 2, 3), (2, 3, 1), (3, 1, 2)] {
            let from = terminal(from);
            assert_eq!(turn(&layout, from, true), Some(terminal(next)));
            assert_eq!(turn(&layout, from, false), Some(terminal(previous)));
        }
        assert_eq!(turn(&layout, terminal(4), true), None);
        assert_eq!(turn(&layout, terminal(4), false), None);
        assert_eq!(turn(&layout, terminal(9), true), None);
    }

    #[test]
    fn una_forma_se_llena_con_los_que_hay() {
        let editor = PanelSpec::new(PanelId::new(9), PanelKind::Editor);
        let known = [terminal(7), editor, terminal(1)];
        let agents = PanelSpec::new(PanelId::new(20), PanelKind::Agents);
        let missing = |kind| {
            assert_eq!(kind, PanelKind::Agents);
            agents
        };
        let shape = three(Surface::TerminalFirst);
        let now = fill(&shape, &known, Some(terminal(1)), missing).unwrap();
        let expected = LayoutNode::split(
            Axis::Horizontal,
            [
                (18, LayoutNode::tabs(0, [agents])),
                (52, tabs(1, [7, 1])),
                (30, LayoutNode::tabs(0, [editor])),
            ],
        );
        assert_eq!(now, spec(expected));
    }

    /// Una sesión cuenta como un terminal: hereda y deja en herencia el foco y el sitio, se
    /// lo lleva al poner una disposición, y vuelve a la de fábrica con los terminales.
    #[test]
    fn una_sesion_cuenta_como_un_terminal() {
        let alone = |panel| LayoutNode::tabs(0, [panel]);
        let before = spec(row([
            (1, one(1, Editor)),
            (1, tabs(0, [2])),
            (1, alone(session(3, 7))),
            (1, one(4, Agents)),
        ]));
        for (closed, heir_of) in [(session(3, 7), terminal(2)), (terminal(2), session(3, 7))] {
            let after = without(&before, closed).unwrap();
            assert_eq!(heir(&before, &after, closed), Some(heir_of));
            let rest = spec(row([
                (2500, one(1, Editor)),
                (5000, alone(heir_of)),
                (2500, one(4, Agents)),
            ]));
            assert_eq!(after, rest);
        }

        let only = spec(row([(1, one(1, Editor)), (1, alone(session(3, 7)))]));
        assert_eq!(front(&only, Surface::TerminalFirst), Some(session(3, 7)));

        let known = [session(8, 7), panel(9, Editor), terminal(1), session(5, 6)];
        let agents = panel(20, Agents);
        let front = Some(session(5, 6));
        let now = fill(&three(Surface::TerminalFirst), &known, front, |_| agents);
        let together = LayoutNode::tabs(2, [session(8, 7), terminal(1), session(5, 6)]);
        let expected = spec(row([
            (18, alone(agents)),
            (52, together),
            (30, one(9, Editor)),
        ]));
        assert_eq!(now, Ok(expected));
    }

    /// Una revisión es de su propia clase, sea de la sesión que sea: se dejan el sitio y el foco
    /// entre ellas, y no los cogen por un terminal.
    #[test]
    fn una_revision_no_cuenta_como_un_terminal() {
        let alone = |panel| LayoutNode::tabs(0, [panel]);
        let before = spec(row([
            (1, tabs(0, [1])),
            (1, alone(review(2, 7))),
            (1, alone(review(3, 8))),
        ]));
        let after = without(&before, review(2, 7)).unwrap();
        let rest = spec(row([(3333, tabs(0, [1])), (6667, alone(review(3, 8)))]));
        assert_eq!(after, rest);
        let next = heir(&before, &after, review(2, 7));
        assert_eq!(next, Some(review(3, 8)));

        let reversed = spec(row([(1, alone(review(2, 7))), (1, tabs(0, [1]))]));
        let front = front(&reversed, Surface::TerminalFirst);
        assert_eq!(front, Some(terminal(1)));
        let place = home(&reversed, Some(review(2, 7)));
        assert_eq!(place, Some((terminal(1), Place::Tab)));
    }

    #[test]
    fn una_sesion_se_abre_junto_a_las_suyas() {
        let sessions = |active| LayoutNode::tabs(active, [terminal(3), session(4, 7)]);
        let mixed = |active| {
            spec(row([
                (1, one(1, Agents)),
                (1, tabs(0, [2])),
                (1, sessions(active)),
                (1, one(5, Editor)),
            ]))
        };
        let editor = panel(5, Editor);
        for (active, focused, beside) in [
            (1, Some(terminal(2)), terminal(2)),
            (1, Some(session(4, 7)), session(4, 7)),
            // Desde la zona de los agentes, el editor o ningún sitio: con las otras sesiones.
            (1, Some(panel(1, Agents)), session(4, 7)),
            (1, Some(editor), session(4, 7)),
            (1, None, session(4, 7)),
            // Una tapada no cuenta: con el primer terminal que se vea.
            (0, None, terminal(2)),
        ] {
            let found = home(&mixed(active), focused);
            assert_eq!(found, Some((beside, Place::Tab)), "{active} {focused:?}");
        }
        let without = spec(row([(1, one(1, Agents)), (1, one(5, Editor))]));
        for focused in [None, Some(panel(1, Agents))] {
            assert_eq!(home(&without, focused), Some((editor, Place::Right)));
        }
    }

    /// Poner un panel en cualquier disposición, donde sea: están los de antes, en el mismo
    /// orden, y ese; y se ve.
    #[test]
    fn poner_un_panel_al_azar_no_pierde_ninguno() {
        for seed in 0..200 {
            let mut random = Random::new(seed);
            let before = random.layout(12);
            let panels: Vec<_> = before.panels().copied().collect();
            let beside = panels[random.below(panels.len())];
            for place in [Place::Tab, Place::Right, Place::Below] {
                let new = terminal(u64::MAX);
                let after = with(&before, new, beside, place).unwrap();
                assert!(shown(&after).any(|panel| panel == new));
                assert_eq!(without(&after, new).unwrap().panels().count(), panels.len());
                let rest: Vec<_> = after.panels().copied().filter(|one| *one != new).collect();
                assert_eq!(rest, panels, "semilla {seed}");
            }
        }
    }

    /// Ir a un lado y volver no siempre lleva al mismo, pero el de al lado siempre se ve y
    /// siempre es otro.
    #[test]
    fn el_de_al_lado_al_azar_esta_a_la_vista() {
        for seed in 0..200 {
            let layout = Random::new(seed).layout(12);
            let shown: Vec<_> = shown(&layout).collect();
            let mut found = 0;
            for panel in &shown {
                for side in [Side::Left, Side::Right, Side::Up, Side::Down] {
                    if let Some(other) = neighbor(&layout, *panel, side) {
                        assert_ne!(other, *panel);
                        assert!(shown.contains(&other));
                        found += 1;
                    }
                }
            }
            assert!(shown.len() == 1 || found >= shown.len(), "semilla {seed}");
        }
    }

    /// Cerrar, uno a uno y en cualquier orden, los paneles de disposiciones al azar: en
    /// cada paso falta ese y nada más, y a la vista queda uno al que darle el foco.
    #[test]
    fn cerrar_al_azar_no_pierde_ningun_otro_panel() {
        for seed in 0..200 {
            let mut random = Random::new(seed);
            let mut now = random.layout(12);
            loop {
                let panels: Vec<_> = now.panels().copied().collect();
                let closed = panels[random.below(panels.len())];
                let Some(after) = without(&now, closed) else {
                    assert_eq!(panels, [closed], "semilla {seed}");
                    break;
                };
                let expected: Vec<_> = panels.into_iter().filter(|one| *one != closed).collect();
                let found: Vec<_> = after.panels().copied().collect();
                assert_eq!(found, expected, "semilla {seed}");
                assert!(heir(&now, &after, closed).is_some(), "semilla {seed}");
                now = after;
            }
        }
    }
}
