//! Las tres disposiciones: cuál se ve, qué hay en cada una y qué falta por guardar.
//!
//! Aquí no se pinta ni se manda nada: cada función devuelve las órdenes que hay que
//! mandarle al núcleo.

use tg_core::Command;
use tg_types::{
    LayoutError, LayoutSpec, PanelId, PanelKind, PanelSpec, SessionId, Surface, preset,
};

use crate::tree;

/// Las disposiciones de las tres superficies.
///
/// No se enseña ninguna hasta que se han leído las tres: así un panel nuevo nunca lleva
/// el número de uno que todavía no se conoce, ni se cierra uno que está en otra que
/// falta por leer.
#[derive(Clone)]
pub(crate) struct Layouts {
    active: Surface,
    slots: [Slot; Surface::ALL.len()],
    /// Por dónde van los números de los paneles nuevos.
    next_id: u64,
}

/// Una de las tres.
#[derive(Clone, Default)]
struct Slot {
    /// La última que vale. `None` mientras no se ha leído.
    spec: Option<LayoutSpec>,
    /// La última que se mandó guardar, o la que se leyó: lo que tiene que haber en el
    /// disco. `None` si no se sabe, y entonces hay que volver a mandarla.
    stored: Option<LayoutSpec>,
    /// Cuántas se han mandado guardar y no han contestado.
    in_flight: usize,
}

impl Slot {
    /// La orden de guardarla, si no es la que ya está o va de camino.
    fn save(&mut self, surface: Surface) -> Option<Command> {
        let spec = self.spec.as_ref()?;
        if self.stored.as_ref() == Some(spec) {
            return None;
        }
        self.stored = Some(spec.clone());
        self.in_flight += 1;
        Some(Command::SaveLayout {
            surface,
            layout: spec.clone(),
        })
    }
}

impl Layouts {
    pub(crate) fn new(active: Surface) -> Self {
        Self {
            active,
            slots: Default::default(),
            next_id: 1,
        }
    }

    fn slot(&mut self, surface: Surface) -> &mut Slot {
        &mut self.slots[surface as usize]
    }

    pub(crate) fn active(&self) -> Surface {
        self.active
    }

    /// La que se ve, si ya se han leído las tres.
    pub(crate) fn current(&self) -> Option<&LayoutSpec> {
        if self.slots.iter().any(|slot| slot.spec.is_none()) {
            return None;
        }
        self.slots[self.active as usize].spec.as_ref()
    }

    pub(crate) fn is_loaded(&self, surface: Surface) -> bool {
        self.slots[surface as usize].spec.is_some()
    }

    /// Pide las que faltan por leer.
    pub(crate) fn load(&self) -> Vec<Command> {
        Surface::ALL
            .into_iter()
            .filter(|surface| self.slots[*surface as usize].spec.is_none())
            .map(|surface| Command::LoadLayout { surface })
            .collect()
    }

    /// Llega la de `surface`; sin ninguna guardada, o si no se pudo leer, es la de
    /// fábrica. Dice si con esta ya están las tres.
    ///
    /// Una que ya se tenía no cuenta: la puede haber pedido otro, o ser la respuesta a
    /// la primera vez cuando se pidió dos.
    pub(crate) fn loaded(&mut self, surface: Surface, layout: Option<LayoutSpec>) -> bool {
        let slot = self.slot(surface);
        if slot.spec.is_some() {
            return false;
        }
        let spec = layout.unwrap_or_else(|| preset(surface));
        let highest = spec.panels().map(|panel| panel.id.get()).max();
        slot.stored = Some(spec.clone());
        slot.spec = Some(spec);
        let after = highest.unwrap_or(0).saturating_add(1);
        self.next_id = self.next_id.max(after);
        self.current().is_some()
    }

    /// Los paneles de las tres, primero los de la que se ve. Uno que está en varias sale
    /// varias veces.
    fn all(&self) -> impl Iterator<Item = PanelSpec> {
        let active = self.active as usize;
        let others = (0..self.slots.len()).filter(move |slot| *slot != active);
        let slots = std::iter::once(active).chain(others);
        let specs = slots.filter_map(|slot| self.slots[slot].spec.as_ref());
        specs.flat_map(|spec| spec.panels().copied())
    }

    /// El panel de esa sesión, si está en alguna de las tres.
    pub(crate) fn panel_of(&self, session: SessionId) -> Option<PanelSpec> {
        self.all()
            .find(|panel| panel.kind == PanelKind::Session(session))
    }

    /// Deja un solo panel por sesión: su terminal no se puede enseñar en dos vistas a la vez.
    /// Solo puede haber más en un archivo tocado a mano, y hay que llamarla al tener leídas
    /// las tres.
    pub(crate) fn drop_repeated_sessions(&mut self) -> Vec<Command> {
        let mut commands = Vec::new();
        for panel in self.all().collect::<Vec<_>>() {
            if let PanelKind::Session(session) = panel.kind
                && self.panel_of(session).is_some_and(|kept| kept != panel)
            {
                commands.extend(self.close(panel));
            }
        }
        commands
    }

    /// Cambia de superficie.
    pub(crate) fn show(&mut self, surface: Surface) -> Vec<Command> {
        self.active = surface;
        self.unsaved()
    }

    /// La que se ve ha cambiado.
    pub(crate) fn change(&mut self, spec: LayoutSpec) -> Vec<Command> {
        self.slot(self.active).spec = Some(spec);
        self.unsaved()
    }

    /// Manda guardar las que no se han guardado como están: la que acaba de cambiar, y
    /// las que fallaron la última vez.
    fn unsaved(&mut self) -> Vec<Command> {
        let slots = Surface::ALL.into_iter().zip(&mut self.slots);
        slots
            .filter_map(|(surface, slot)| slot.save(surface))
            .collect()
    }

    /// Se ha guardado la de `surface`, o no se ha podido.
    ///
    /// El núcleo guarda y contesta en orden, así que solo cuenta el fallo de la última:
    /// detrás de las demás va otra más nueva.
    pub(crate) fn answered(&mut self, surface: Surface, saved: bool) {
        let slot = self.slot(surface);
        slot.in_flight = slot.in_flight.saturating_sub(1);
        if !saved && slot.in_flight == 0 {
            slot.stored = None;
        }
    }

    /// Se han perdido eventos, y pueden ser respuestas: se deja de esperarlas y se
    /// vuelven a pedir las que falten por leer. De las que se estaban guardando ya no se
    /// sabe cómo han acabado: como si hubiesen fallado, se vuelven a mandar después.
    pub(crate) fn lost(&mut self) -> Vec<Command> {
        for slot in &mut self.slots {
            if std::mem::take(&mut slot.in_flight) > 0 {
                slot.stored = None;
            }
        }
        self.load()
    }

    /// Lo que queda de la de `surface` al quitar un panel. `None` si hace falta otro en su
    /// sitio, porque era el único o porque solo quedaría la barra de sesiones: ocupando la
    /// ventana entera solo vale con los agentes delante.
    pub(crate) fn rest(
        surface: Surface,
        spec: &LayoutSpec,
        panel: PanelSpec,
    ) -> Option<LayoutSpec> {
        let rest = tree::without(spec, panel)?;
        let is_enough = surface == Surface::AgentsFirst
            || rest.panels().any(|one| one.kind != PanelKind::Agents);
        is_enough.then_some(rest)
    }

    /// Quita un panel de las tres. En la que haga falta otro ([`rest`](Self::rest)) pone uno
    /// nuevo en su sitio, del tipo que esa superficie pone delante.
    pub(crate) fn close(&mut self, panel: PanelSpec) -> Vec<Command> {
        if self.current().is_none() {
            return Vec::new();
        }
        for surface in Surface::ALL {
            let Some(spec) = self.slots[surface as usize].spec.clone() else {
                continue;
            };
            if !spec.panels().any(|one| *one == panel) {
                continue;
            }
            let next = Self::rest(surface, &spec, panel).or_else(|| {
                let new = PanelSpec::new(self.new_id(), surface.front());
                tree::replaced(&spec, panel, new)
            });
            self.slot(surface).spec = next;
        }
        self.unsaved()
    }

    /// Devuelve la que se ve a la de fábrica, con todos sus terminales y sesiones: ver
    /// [`tree::fill`]. Con `front` a la vista, si está en ella. No cambia nada si no cabe.
    ///
    /// Una zona de una clase que la de fábrica no lleva, como la vacía del editor, se quita. Las
    /// revisiones también, hasta que P64 las deje con su sesión.
    /// De la clase de la que no quede ninguno se pone el de otra superficie, que en las de
    /// fábrica es el mismo en todas las que lo llevan. Si no hay, o su número ya es de otro
    /// panel de esta, uno nuevo.
    pub(crate) fn reset(&mut self, front: Option<PanelSpec>) -> Result<Vec<Command>, LayoutError> {
        let Some(spec) = self.current() else {
            return Ok(Vec::new());
        };
        let known: Vec<_> = spec.panels().copied().collect();
        let specs = self.slots.iter().filter_map(|slot| slot.spec.as_ref());
        let all: Vec<_> = specs.flat_map(|spec| spec.panels().copied()).collect();
        let shape = preset(self.active);
        let mut taken: Vec<_> = known.iter().map(|panel| panel.id).collect();
        let spec = tree::fill(&shape, &known, front, |kind| {
            let free = |panel: &PanelSpec| panel.kind == kind && !taken.contains(&panel.id);
            let other = all.iter().copied().find(free);
            let panel = other.unwrap_or_else(|| PanelSpec::new(self.new_id(), kind));
            taken.push(panel.id);
            panel
        })?;
        Ok(self.change(spec))
    }

    /// Si volver a la de fábrica cambiaría algo, y cabe.
    pub(crate) fn can_reset(&self, front: Option<PanelSpec>) -> bool {
        let mut after = self.clone();
        after.reset(front).is_ok() && after.current() != self.current()
    }

    /// Un número que no ha llevado ningún panel, ni abierto ni cerrado, desde que se
    /// leyeron las tres.
    pub(crate) fn new_id(&mut self) -> PanelId {
        let id = self.free_id();
        self.next_id = id.get().wrapping_add(1);
        id
    }

    /// El que daría [`new_id`](Self::new_id), sin gastarlo.
    pub(crate) fn free_id(&self) -> PanelId {
        // Solo hay que buscar si un archivo traía el número más alto que hay: entonces
        // se vuelve a empezar, por el primero que esté libre.
        let specs = self.slots.iter().filter_map(|slot| slot.spec.as_ref());
        let used: Vec<_> = specs
            .flat_map(|spec| spec.panels().map(|panel| panel.id.get()))
            .collect();
        let mut id = self.next_id;
        while used.contains(&id) {
            id = id.wrapping_add(1);
        }
        PanelId::new(id)
    }
}

#[cfg(test)]
mod tests {
    use tg_types::LayoutNode;

    use super::*;
    use crate::testing::{factory, review, row, session, spec, tabs, terminal, three};

    const FRONT: Surface = Surface::TerminalFirst;

    /// Con las de [`three`] leídas.
    fn ready(active: Surface) -> Layouts {
        let mut layouts = Layouts::new(active);
        for surface in Surface::ALL {
            layouts.loaded(surface, Some(three(surface)));
        }
        layouts
    }

    /// Los paneles de la que se ve.
    fn now(layouts: &Layouts) -> Vec<PanelSpec> {
        layouts.current().unwrap().panels().copied().collect()
    }

    /// Los números de los paneles de [`three`].
    const EDITOR: PanelSpec = PanelSpec::new(PanelId::new(2), PanelKind::Editor);
    const AGENTS: PanelSpec = PanelSpec::new(PanelId::new(3), PanelKind::Agents);

    fn one(panel: PanelSpec) -> LayoutNode {
        LayoutNode::tabs(0, [panel])
    }

    fn save(surface: Surface, layout: &LayoutSpec) -> Command {
        Command::SaveLayout {
            surface,
            layout: layout.clone(),
        }
    }

    #[test]
    fn se_ve_cuando_estan_las_tres() {
        let mut layouts = Layouts::new(FRONT);
        assert_eq!(layouts.load().len(), 3);
        assert!(!layouts.loaded(Surface::TerminalFirst, None));
        assert_eq!(layouts.current(), None);
        assert!(!layouts.loaded(Surface::AgentsFirst, None));
        assert_eq!(
            layouts.load(),
            [Command::LoadLayout {
                surface: Surface::EditorFirst
            }]
        );
        let saved = spec(tabs(0, [7]));
        assert!(layouts.loaded(Surface::EditorFirst, Some(saved.clone())));
        assert_eq!(layouts.current(), Some(&preset(FRONT)));
        assert_eq!(layouts.show(Surface::EditorFirst), []);
        assert_eq!(layouts.current(), Some(&saved));
        assert!(layouts.load().is_empty());
    }

    #[test]
    fn una_que_llega_tarde_no_pisa_lo_que_hay() {
        let mut layouts = ready(FRONT);
        let mine = spec(tabs(0, [1]));
        assert_eq!(layouts.change(mine.clone()), [save(FRONT, &mine)]);
        assert!(!layouts.loaded(FRONT, Some(spec(tabs(0, [9])))));
        assert_eq!(layouts.current(), Some(&mine));
    }

    #[test]
    fn solo_se_guarda_lo_que_cambia() {
        let mut layouts = ready(FRONT);
        assert_eq!(layouts.change(three(FRONT)), []);
        let mine = spec(tabs(0, [1]));
        assert_eq!(layouts.change(mine.clone()), [save(FRONT, &mine)]);
        assert_eq!(layouts.change(mine), []);
        // Volver a la de antes también es un cambio, aunque la otra no haya acabado.
        let first = three(FRONT);
        assert_eq!(layouts.change(first.clone()), [save(FRONT, &first)]);
    }

    #[test]
    fn lo_que_no_se_pudo_guardar_se_vuelve_a_mandar() {
        let mut layouts = ready(FRONT);
        let mine = spec(tabs(0, [1]));
        assert_eq!(layouts.change(mine.clone()).len(), 1);
        layouts.answered(FRONT, false);
        assert_eq!(layouts.change(mine.clone()), [save(FRONT, &mine)]);
        layouts.answered(FRONT, false);
        let again = layouts.show(Surface::EditorFirst);
        assert_eq!(again, [save(FRONT, &mine)]);
        layouts.answered(FRONT, true);
        assert_eq!(layouts.show(FRONT), []);
        assert_eq!(layouts.show(Surface::EditorFirst), []);
    }

    /// El fallo puede llegar cuando ya se ve otra superficie.
    #[test]
    fn un_fallo_de_otra_superficie_tambien_se_vuelve_a_mandar() {
        let mut layouts = ready(FRONT);
        let mine = spec(tabs(0, [1]));
        assert_eq!(layouts.change(mine.clone()).len(), 1);
        assert_eq!(layouts.show(Surface::EditorFirst), []);
        layouts.answered(FRONT, false);
        let other = spec(tabs(0, [2]));
        let both = [save(FRONT, &mine), save(Surface::EditorFirst, &other)];
        assert_eq!(layouts.change(other), both);
    }

    #[test]
    fn un_fallo_con_otra_detras_no_cuenta() {
        let mut layouts = ready(FRONT);
        let (one, two) = (spec(tabs(0, [1])), spec(tabs(0, [2])));
        assert_eq!(layouts.change(one).len(), 1);
        assert_eq!(layouts.change(two.clone()).len(), 1);
        layouts.answered(FRONT, false);
        layouts.answered(FRONT, true);
        assert_eq!(layouts.change(two), []);
    }

    #[test]
    fn si_se_pierden_eventos_se_piden_las_que_falten() {
        let mut layouts = Layouts::new(FRONT);
        layouts.loaded(FRONT, None);
        assert_eq!(layouts.lost().len(), 2);
        layouts.loaded(Surface::EditorFirst, None);
        layouts.loaded(Surface::AgentsFirst, None);
        assert!(layouts.lost().is_empty());

        // La respuesta de la primera se ha perdido; la de la segunda, no.
        let (one, two) = (spec(tabs(0, [1])), spec(tabs(0, [2])));
        assert_eq!(layouts.change(one).len(), 1);
        assert!(layouts.lost().is_empty());
        assert_eq!(layouts.change(two.clone()).len(), 1);
        layouts.answered(FRONT, false);
        assert_eq!(layouts.change(two.clone()), [save(FRONT, &two)]);
    }

    /// Lo que se estaba guardando pudo fallar, y el fallo se ha perdido con lo demás.
    #[test]
    fn lo_que_no_se_sabe_si_se_guardo_se_vuelve_a_mandar() {
        let mut layouts = ready(FRONT);
        let mine = spec(tabs(0, [1]));
        assert_eq!(layouts.change(mine.clone()).len(), 1);
        assert!(layouts.lost().is_empty());
        // Solo esa: las otras dos se leyeron, y siguen como estaban.
        let again = layouts.show(Surface::EditorFirst);
        assert_eq!(again, [save(FRONT, &mine)]);
        layouts.answered(FRONT, true);
        // Contestada, ya no hay duda.
        assert!(layouts.lost().is_empty());
        assert_eq!(layouts.show(FRONT), []);
    }

    #[test]
    fn cerrar_un_panel_lo_quita_de_las_tres() {
        let mut layouts = ready(FRONT);
        let commands = layouts.close(EDITOR);
        assert_eq!(commands.len(), 3);
        for (surface, command) in Surface::ALL.into_iter().zip(commands) {
            layouts.show(surface);
            let now = layouts.current().unwrap();
            assert_eq!(command, save(surface, now));
            let kinds: Vec<_> = now.panels().map(|panel| panel.kind).collect();
            assert_eq!(kinds.len(), 2);
            assert!(!kinds.contains(&PanelKind::Editor));
        }
        assert!(layouts.close(EDITOR).is_empty());
    }

    /// Dos paneles de la misma sesión, en la misma disposición o en dos, son uno. El que se
    /// queda es el de la que se ve.
    #[test]
    fn una_sesion_no_tiene_dos_paneles() {
        let mut layouts = Layouts::new(Surface::EditorFirst);
        let twice = row([
            (1, one(session(8, 7))),
            (1, one(session(9, 7))),
            (1, one(session(5, 6))),
        ]);
        layouts.loaded(Surface::EditorFirst, Some(spec(twice)));
        layouts.loaded(FRONT, Some(spec(one(session(9, 7)))));
        let both = LayoutNode::tabs(1, [terminal(1), session(10, 7)]);
        layouts.loaded(Surface::AgentsFirst, Some(spec(both)));

        let commands = layouts.drop_repeated_sessions();
        assert_eq!(layouts.panel_of(SessionId::new(7)), Some(session(8, 7)));
        assert_eq!(layouts.panel_of(SessionId::new(6)), Some(session(5, 6)));
        assert_eq!(layouts.panel_of(SessionId::new(1)), None);
        assert_eq!(now(&layouts), [session(8, 7), session(5, 6)]);
        layouts.show(Surface::AgentsFirst);
        assert_eq!(now(&layouts), [terminal(1)]);
        // Se quedaba sin ninguno.
        layouts.show(FRONT);
        assert_eq!(now(&layouts), [terminal(11)]);
        assert_eq!(commands.len(), 3);
        assert!(layouts.drop_repeated_sessions().is_empty());
    }

    /// Una revisión no es otro panel de su sesión: ni sobra porque esté el suyo, ni vale por él.
    /// Dos de la misma se quedan, que ahí no hay ningún terminal que enseñar dos veces.
    #[test]
    fn una_revision_no_es_el_panel_de_su_sesion() {
        let panels = [review(8, 7), session(9, 7), review(10, 7), review(11, 6)];
        let mut layouts = Layouts::new(FRONT);
        for surface in Surface::ALL {
            layouts.loaded(surface, Some(spec(LayoutNode::tabs(0, panels))));
        }
        assert_eq!(layouts.drop_repeated_sessions(), []);
        assert_eq!(now(&layouts), panels);
        assert_eq!(layouts.panel_of(SessionId::new(7)), Some(session(9, 7)));
        assert_eq!(layouts.panel_of(SessionId::new(6)), None);
    }

    #[test]
    fn cerrar_el_ultimo_deja_uno_nuevo() {
        let mut layouts = Layouts::new(FRONT);
        // Una con un panel, otra sin él y otra con más.
        layouts.loaded(FRONT, Some(spec(tabs(0, [8]))));
        layouts.loaded(Surface::EditorFirst, Some(spec(tabs(0, [8]))));
        let two = row([(1, tabs(0, [8])), (1, tabs(0, [3]))]);
        layouts.loaded(Surface::AgentsFirst, Some(spec(two)));

        assert_eq!(layouts.close(terminal(8)).len(), 3);
        let only = |layouts: &Layouts| {
            let panels = now(layouts);
            assert_eq!(panels.len(), 1);
            panels[0]
        };
        assert_eq!(only(&layouts), terminal(9));
        layouts.show(Surface::EditorFirst);
        let editor = PanelSpec::new(PanelId::new(10), PanelKind::Editor);
        assert_eq!(only(&layouts), editor);
        layouts.show(Surface::AgentsFirst);
        assert_eq!(only(&layouts), terminal(3));
        // El número de uno cerrado no se vuelve a dar.
        layouts.close(terminal(3));
        assert_eq!(only(&layouts).id, PanelId::new(11));
        assert_eq!(layouts.new_id(), PanelId::new(12));
        assert_eq!(layouts.new_id(), PanelId::new(13));
    }

    /// La barra de sesiones no se queda sola ocupando la ventana: en el sitio del que se cierra va
    /// uno nuevo, con lo que medía. Con los agentes delante sí, que es lo que se ha pedido.
    #[test]
    fn la_barra_no_se_queda_sola() {
        let bar_and = |panel| spec(row([(260, one(AGENTS)), (1020, one(panel))]));
        for closed in [terminal(1), session(1, 7)] {
            for (surface, left) in [
                (Surface::TerminalFirst, bar_and(terminal(4))),
                (
                    Surface::EditorFirst,
                    bar_and(PanelSpec::new(PanelId::new(5), PanelKind::Editor)),
                ),
                (Surface::AgentsFirst, spec(one(AGENTS))),
            ] {
                let mut layouts = Layouts::new(surface);
                for surface in Surface::ALL {
                    layouts.loaded(surface, Some(bar_and(closed)));
                }
                assert_eq!(layouts.close(closed).len(), 3);
                assert_eq!(layouts.current(), Some(&left), "{surface:?} {closed:?}");
            }
        }
        // Con algo más al lado, aunque sea una zona vacía, no hace falta otro.
        let mut layouts = ready(FRONT);
        layouts.close(terminal(1));
        assert_eq!(now(&layouts), [AGENTS, EDITOR]);
    }

    #[test]
    fn los_numeros_nuevos_dan_la_vuelta() {
        let mut layouts = Layouts::new(FRONT);
        layouts.loaded(FRONT, Some(spec(tabs(0, [u64::MAX]))));
        let zero = row([(1, tabs(0, [0])), (1, tabs(0, [1]))]);
        layouts.loaded(Surface::EditorFirst, Some(spec(zero)));
        let third = Surface::AgentsFirst;
        layouts.loaded(third, Some(three(third)));
        layouts.close(terminal(u64::MAX));
        // El 2 y el 3 son del editor y de los agentes.
        assert_eq!(
            layouts.current(),
            Some(&spec(tabs(0, [4]))),
            "0, 1, 2 y 3 están ocupados"
        );
    }

    #[test]
    fn volver_a_la_de_fabrica_conserva_los_paneles() {
        // La del editor, que lleva uno de cada.
        let surface = Surface::EditorFirst;
        let mut layouts = ready(surface);
        // Sin la zona de los agentes, que sigue en las otras dos, y con otro terminal.
        let mine = row([(1, tabs(0, [7, 1])), (1, one(EDITOR))]);
        layouts.change(spec(mine));
        let commands = layouts.reset(Some(terminal(1))).unwrap();
        let expected = factory(surface, |kind| match kind {
            PanelKind::Agents => one(AGENTS),
            PanelKind::Editor => one(EDITOR),
            _ => tabs(1, [7, 1]),
        });
        assert_eq!(commands, [save(surface, &expected)]);
        assert_eq!(layouts.current(), Some(&expected));

        // Un terminal que no está en ninguna es otro: el número del 1 no se vuelve a dar.
        layouts.close(terminal(7));
        layouts.close(terminal(1));
        layouts.reset(None).unwrap();
        assert_eq!(now(&layouts), [AGENTS, EDITOR, terminal(4)]);
    }

    /// Un archivo que se perdió vuelve con los números de fábrica, que ya pueden ser de
    /// otros paneles. El que falta no trae un número repetido.
    #[test]
    fn la_de_fabrica_no_repite_numeros() {
        let mut layouts = ready(Surface::EditorFirst);
        // El 2 es el editor de las otras dos, y el 3, su zona de agentes.
        layouts.change(spec(tabs(0, [1, 2, 3])));
        layouts.reset(None).unwrap();
        let agents = PanelSpec::new(PanelId::new(4), PanelKind::Agents);
        let editor = PanelSpec::new(PanelId::new(5), PanelKind::Editor);
        let terminals = [1, 2, 3].map(terminal);
        assert_eq!(now(&layouts), [&[agents, editor][..], &terminals].concat());
    }

    /// Ni los que faltan se repiten entre ellos.
    #[test]
    fn dos_que_faltan_con_el_mismo_numero() {
        let mut layouts = Layouts::new(Surface::EditorFirst);
        let five = |kind| PanelSpec::new(PanelId::new(5), kind);
        layouts.loaded(Surface::EditorFirst, Some(spec(tabs(0, [1]))));
        layouts.loaded(FRONT, Some(spec(one(five(PanelKind::Editor)))));
        let agents = five(PanelKind::Agents);
        layouts.loaded(Surface::AgentsFirst, Some(spec(one(agents))));
        layouts.reset(None).unwrap();
        let editor = PanelSpec::new(PanelId::new(6), PanelKind::Editor);
        assert_eq!(now(&layouts), [agents, editor, terminal(1)]);
    }

    /// Quien tenga guardada la de antes, con su zona vacía del editor, se la quita volviendo a la de
    /// fábrica, si en ella no la hay. Un terminal o una sesión, no.
    #[test]
    fn volver_a_la_de_fabrica_quita_la_zona_que_ya_no_esta() {
        let mut layouts = ready(FRONT);
        let mine = row([
            (1, one(AGENTS)),
            (2, one(terminal(1))),
            (1, one(EDITOR)),
            (1, one(session(8, 7))),
        ]);
        layouts.change(spec(mine));
        layouts.reset(Some(EDITOR)).unwrap();
        let expected = factory(FRONT, |kind| match kind {
            PanelKind::Agents => one(AGENTS),
            PanelKind::Editor => one(EDITOR),
            _ => LayoutNode::tabs(0, [terminal(1), session(8, 7)]),
        });
        assert_eq!(layouts.current(), Some(&expected));
    }

    /// Las tres vuelven a la suya, y con sus paneles es la de fábrica tal cual.
    #[test]
    fn la_de_fabrica_de_cada_superficie() {
        let mut layouts = Layouts::new(FRONT);
        for surface in Surface::ALL {
            layouts.loaded(surface, None);
        }
        for surface in Surface::ALL {
            layouts.show(surface);
            // Sin tocar nada no hay nada que guardar.
            assert_eq!(layouts.reset(None), Ok(vec![]));
            let shuffled: Vec<_> = preset(surface).panels().copied().collect();
            layouts.change(spec(LayoutNode::tabs(1, shuffled)));
            assert_eq!(
                layouts.reset(None),
                Ok(vec![save(surface, &preset(surface))])
            );
        }
    }

    #[test]
    fn sin_las_tres_no_vuelve_a_la_de_fabrica() {
        let mut layouts = Layouts::new(FRONT);
        layouts.loaded(FRONT, Some(spec(tabs(0, [8]))));
        assert_eq!(layouts.reset(None), Ok(vec![]));
    }

    #[test]
    fn sin_las_tres_no_se_cierra_nada() {
        let mut layouts = Layouts::new(FRONT);
        layouts.loaded(FRONT, Some(spec(tabs(0, [8]))));
        assert!(layouts.close(terminal(8)).is_empty());
    }
}
