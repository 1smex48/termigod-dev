//! Las sesiones de agentes vistas desde la ventana: qué se le dice al núcleo de ellas, qué hacen
//! sus paneles con cada foto suya, y cómo se va a una.
//!
//! De la foto no se copia nada más que ella. Lo que se guarda aquí es lo último que se le ha
//! dicho al núcleo, para no repetirlo: qué se ve ([`SessionCommand::Show`]) y con qué tamaño
//! nacen ([`SessionCommand::SetSize`]). Todo lo que puede cambiarlo acaba en [`Shell::follow`].

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{App, Context, EventEmitter, Window, px};
use tg_core::session::{Access, Phase, Resume, SessionInfo, Sessions, Stopped};
use tg_core::{Command, Error, Request, SessionCommand};
use tg_types::{PanelKind, PanelSpec, SessionId};
use tg_ui::{Passage, motion};
use tg_vt::{CellPixels, GridSize};

use super::questions::Motive;
use super::{About, Shell};
use crate::terminal::Wish;
use crate::{convert, grid, tree};

/// Abrir donde se pide una sesión nueva.
type StartSession = Rc<dyn Fn(&mut Window, &mut App)>;

/// La sesión con la que está el usuario ha cambiado: la del panel que tiene el foco. Con el foco
/// en la zona de los agentes, o fuera de los paneles, sigue siendo la última mientras se vea.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionFocused(pub Option<SessionId>);

impl EventEmitter<SessionFocused> for Shell {}

/// Lo que se sabe de las sesiones, y lo último que se le ha dicho al núcleo.
#[derive(Default)]
pub(super) struct Followed {
    photo: Option<Arc<Sessions>>,
    /// Con qué tamaño se ha dicho que nacen.
    size: Option<(GridSize, CellPixels)>,
    /// Las que se ha dicho que se ven, y si con la ventana delante.
    shown: (Vec<SessionId>, bool),
    /// Ya se ha pedido que se reanuden.
    is_restored: bool,
    /// La que se ha dicho que tiene el foco.
    current: Option<SessionId>,
    /// El panel que tenía el foco en el último fotograma.
    pub(super) focused: Option<PanelSpec>,
    /// Las que han pedido respuesta y a las que el usuario no ha ido desde entonces, con su
    /// anillo.
    rings: HashMap<SessionId, Passage>,
    start: Option<StartSession>,
}

impl Followed {
    /// La última foto, si ha llegado alguna.
    pub(super) fn photo(&self) -> Option<&Sessions> {
        self.photo.as_deref()
    }
}

/// La sesión de un panel, si es el suyo. El de su revisión no lo es: tenerlo delante no es ver su
/// terminal. Si contara, se apagaría su anillo sin haber ido a ella.
pub(super) fn session_of(panel: PanelSpec) -> Option<SessionId> {
    match panel.kind {
        PanelKind::Session(session) => Some(session),
        PanelKind::Terminal | PanelKind::Editor | PanelKind::Agents | PanelKind::Review(_) => None,
    }
}

impl Shell {
    /// Lo que se sabe de una sesión.
    pub(super) fn session(&self, session: SessionId) -> Option<&SessionInfo> {
        self.sessions.photo()?.get(session)
    }

    pub(super) fn order(&self, command: SessionCommand) {
        (self.send)(Command::Session(command));
    }

    /// Mira qué sesiones se ven, cuál tiene el foco y lo que mediría una nueva, y lo dice si ha
    /// cambiado. Hay que llamarla con todo lo que pueda cambiar algo de eso, y sin prisa: lo
    /// que no cambia no se manda.
    pub(super) fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(spec) = self.layouts.current() else {
            return;
        };
        let visible: Vec<_> = tree::shown(spec).filter_map(session_of).collect();
        let current = match self.focused(window, cx).map(|panel| panel.kind) {
            Some(PanelKind::Session(session)) => Some(session),
            Some(PanelKind::Terminal | PanelKind::Editor | PanelKind::Review(_)) => None,
            Some(PanelKind::Agents) | None => {
                let last = self.sessions.current;
                last.filter(|last| visible.contains(last))
            }
        };

        self.follow_size(window, cx);
        self.see(window, cx);

        // Con la ventana escondida no se ve ninguna. Si está delante solo importa de las que se
        // ven.
        let seen = if window.is_visible() {
            visible
        } else {
            Vec::new()
        };
        let in_front = !seen.is_empty() && window.is_window_active();
        let shown = (seen, in_front);
        if shown != self.sessions.shown {
            for panel in self.panels.terminals() {
                panel.update(cx, |panel, _| {
                    let session = panel.session();
                    panel.set_shown(session.is_some_and(|one| shown.0.contains(&one)));
                });
            }
            let (sessions, in_front) = shown.clone();
            self.sessions.shown = shown;
            self.order(SessionCommand::Show { sessions, in_front });
        }

        if current != self.sessions.current {
            self.sessions.current = current;
            cx.emit(SessionFocused(current));
        }
    }

    /// La sesión que el usuario tiene delante: la del foco, si la ventana también lo está.
    fn seen(&self, window: &Window, cx: &App) -> Option<SessionId> {
        let focused = self
            .focused(window, cx)
            .filter(|_| window.is_window_active());
        focused.and_then(session_of)
    }

    /// Ha ido a esa: su anillo se apaga.
    fn see(&mut self, window: &Window, cx: &mut Context<Self>) {
        let seen = self.seen(window, cx);
        if seen.is_some_and(|seen| self.sessions.rings.remove(&seen).is_some()) {
            self.tell_rings(cx);
        }
    }

    /// El anillo que tiene que llevar un panel, si lleva alguno.
    pub(super) fn ring_of(&self, panel: PanelSpec) -> Option<Passage> {
        self.sessions.rings.get(&session_of(panel)?).copied()
    }

    fn tell_rings(&self, cx: &mut Context<Self>) {
        for (spec, handle) in self.panels.live() {
            if let Some(panel) = handle.terminal() {
                panel.update(cx, |panel, cx| panel.set_ring(self.ring_of(*spec), cx));
            }
        }
    }

    /// Enciende el anillo de las que se han puesto a esperar desde la foto de antes, también si
    /// ya esperaban y es otra vez, y apaga el de las que ya no tienen agente. **Que deje de
    /// esperar sola no lo apaga**: se queda hasta que el usuario va.
    fn follow_rings(
        &mut self,
        before: Option<&Sessions>,
        photo: &Sessions,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let seen = self.seen(window, cx);
        let since = |photo: &Sessions, id| photo.get(id).map(|info| info.since);
        for &id in photo.waiting.iter().filter(|id| Some(**id) != seen) {
            let old = before.filter(|before| before.waiting.contains(&id));
            if old.is_none_or(|old| since(old, id) != since(photo, id)) {
                let ring = Passage::start(motion::DURATION_ATTENTION, cx);
                self.sessions.rings.insert(id, ring);
            }
        }
        let rings = &mut self.sessions.rings;
        rings.retain(|&id, _| photo.get(id).is_some_and(is_running));
        self.tell_rings(cx);
    }

    /// Dice con qué tamaño nace una sesión nueva, que es el del sitio en el que se abriría su
    /// panel, y después, una sola vez, que se reanuden las que estaban en marcha: antes no se
    /// sabía lo que medían. El de cada una lo corrige su vista en cuanto se pinta.
    fn follow_size(&mut self, window: &Window, cx: &App) {
        let dock = self.area.read(cx).bounds().size;
        if dock.width <= px(0.) || dock.height <= px(0.) {
            return;
        }
        let room = self.layouts.current().and_then(|spec| {
            let (beside, place) = tree::home(spec, None)?;
            convert::room(spec, self.surface(), dock, beside, place)
        });
        let font = &self.settings.settings.font;
        let size = room.and_then(|room| grid::measure(room, font, window, cx));
        if let Some((size, cell_px)) = size.filter(|size| self.sessions.size != Some(*size)) {
            self.sessions.size = Some((size, cell_px));
            self.order(SessionCommand::SetSize { size, cell_px });
        }
        if !std::mem::replace(&mut self.sessions.is_restored, true) {
            self.order(SessionCommand::Restore);
        }
    }

    /// Cómo están las sesiones ahora. Llega con cada cambio, y casi todos no son de nada que se
    /// vea aquí.
    pub(super) fn on_sessions(
        &mut self,
        photo: Arc<Sessions>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = self.sessions.photo.replace(Arc::clone(&photo));
        self.tell_sessions(window, cx);
        self.follow_rings(before.as_deref(), &photo, window, cx);

        // Las que estaban y se han quitado o archivado, y las que vuelven a estar en marcha.
        let (mut gone, mut settled) = (Vec::new(), Vec::new());
        for old in before.iter().flat_map(|before| &before.list) {
            let (is_gone, is_back) = match photo.get(old.id) {
                // Mientras se lee, la lista viene vacía.
                None => (photo.access != Access::Loading, false),
                Some(now) => {
                    let is_back = is_running(now) && !is_running(old);
                    (now.archived && !old.archived, is_back)
                }
            };
            gone.extend(is_gone.then_some(old.id));
            settled.extend((is_gone || is_back).then_some(old.id));
        }
        if !settled.is_empty() {
            let is_settled = |session| settled.contains(&session);
            let is_about = |about| match about {
                About::Failed(request) => request.session().is_some_and(is_settled),
                _ => false,
            };
            self.dismiss_if(is_about, cx);
        }
        for session in gone {
            self.close_session(session, window, cx);
        }
        self.follow_question(window, cx);
        // Lo que se puede hacer es otra cosa.
        if self.overlay.is_some() {
            cx.notify();
        }
    }

    /// Les dice a los paneles de las sesiones la foto que hay.
    fn tell_sessions(&self, window: &mut Window, cx: &mut Context<Self>) {
        for panel in self.panels.terminals() {
            panel.update(cx, |panel, cx| {
                panel.follow(self.sessions.photo(), window, cx);
            });
        }
    }

    /// Cierra el panel de una sesión, esté en la disposición que esté.
    fn close_session(&mut self, session: SessionId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(panel) = self.layouts.panel_of(session) {
            self.close(panel, window, cx);
        }
    }

    /// El núcleo se ha parado: ya no hay sesiones de las que preocuparse.
    pub(super) fn forget_sessions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sessions.photo = None;
        self.follow_question(window, cx);
    }

    /// Las respuestas que se esperaban pueden haberse perdido. De una sesión que se pidió y
    /// sigue sin salir en la foto ya no se sabe nada: su panel dice que no existe, y si resulta
    /// que sí, la siguiente foto lo arregla.
    pub(super) fn stop_waiting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for panel in self.panels.terminals() {
            panel.update(cx, |panel, cx| {
                panel.set_asked(false, self.sessions.photo(), window, cx);
            });
        }
    }

    /// Algo de una sesión que no se ha podido hacer. Devuelve si hay que decirlo.
    pub(super) fn on_session_error(
        &mut self,
        error: &Error,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match error.request {
            // No ha llegado a existir, y no va a salir en ninguna foto. Con un número que ya
            // tenía otra, la que hay es esa.
            Request::CreateSession(session) if self.session(session).is_none() => {
                self.close_session(session, window, cx);
                true
            }
            // Lo dice ya su panel, si se ve.
            Request::ResumeSession(session) => {
                let is_told = self.session(session).is_some_and(|info| {
                    matches!(
                        info.phase,
                        Phase::Starting | Phase::Stopped(Stopped::Failed(_))
                    )
                });
                !error.gone && !(is_told && self.is_shown(session))
            }
            // Se ha caído quien las lleva: no habrá más fotos, y esto vale por la respuesta de
            // las que se acaban de pedir.
            Request::LoadSessions => {
                let panels = self.panels.terminals();
                let asked = panels.filter_map(|panel| panel.read(cx).asked());
                for session in asked.collect::<Vec<_>>() {
                    self.close_session(session, window, cx);
                }
                true
            }
            // Con las demás, que ya no esté es que se han cruzado dos órdenes.
            _ => !error.gone,
        }
    }

    fn is_shown(&self, session: SessionId) -> bool {
        let spec = self.layouts.current();
        spec.is_some_and(|spec| tree::shown(spec).any(|one| session_of(one) == Some(session)))
    }

    /// Va a esa sesión: le da el foco a su panel y, si no está en esta disposición, lo abre
    /// junto a las demás. Si hay algo encima, como la paleta o una pregunta, se cierra. Con un
    /// diálogo de GPUI Kit abierto hay que cerrarlo antes: al cerrarse devuelve el foco a quien
    /// lo tenía.
    ///
    /// Vale para una que se acaba de pedir y no está en ninguna foto. Si puede que ya no exista,
    /// quien llama lo mira antes. Hasta que se ven los paneles no hace nada.
    pub fn go_to_session(
        &mut self,
        session: SessionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_overlay(None, window, cx);
        let Some(spec) = self.layouts.current() else {
            return;
        };
        let known = self.layouts.panel_of(session);
        if let Some(panel) = known.filter(|known| spec.panels().any(|one| one == known)) {
            return self.bring(panel, window, cx);
        }
        let Some((beside, place)) = tree::home(spec, self.focused(window, cx)) else {
            return;
        };
        let panel = known
            .unwrap_or_else(|| PanelSpec::new(self.layouts.new_id(), PanelKind::Session(session)));
        if !self.put(panel, beside, place, window, cx) {
            return;
        }
        if self.session(session).is_none()
            && let Some(terminal) = self.panels.get(panel).and_then(|handle| handle.terminal())
        {
            terminal.update(cx, |terminal, cx| {
                terminal.set_asked(true, self.sessions.photo(), window, cx);
            });
        }
        self.focus(Some(panel), window, cx);
    }

    /// Qué hace la acción «Nueva sesión», que es abrir donde se pide una. Sin esto, la paleta no
    /// la ofrece.
    pub fn set_new_session(&mut self, open: StartSession) {
        self.sessions.start = Some(open);
    }

    // Lo que se puede hacer desde un panel, y lo que se hace, para la lista de acciones.

    pub(crate) fn can_start_session(&self) -> bool {
        self.sessions.start.is_some()
    }

    pub(crate) fn start_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(start) = self.sessions.start.clone() {
            // Que pueda usar esta vista, que ahora se está cambiando.
            window.defer(cx, move |window, cx| start(window, cx));
        }
    }

    /// La siguiente a la que hay que ir, detrás de `here`: primero las que esperan, en el orden en
    /// que se pusieron, y después las que ya no esperan y siguen con su anillo, si tienen un panel
    /// donde se vea. De la última se pasa a la primera. `None` si no hay ninguna otra.
    fn next_waiting(&self, here: Option<SessionId>) -> Option<SessionId> {
        let mut queue = self.sessions.photo()?.waiting.clone();
        let rings = self.sessions.rings.keys();
        let is_unseen =
            |id: &&SessionId| !queue.contains(id) && self.layouts.panel_of(**id).is_some();
        let mut unseen: Vec<_> = rings.filter(is_unseen).copied().collect();
        unseen.sort();
        queue.extend(unseen);
        let at = queue.iter().position(|id| Some(*id) == here);
        let next = at.map_or(0, |at| (at + 1) % queue.len());
        let next = queue.get(next).copied();
        next.filter(|next| Some(*next) != here)
    }

    pub(crate) fn can_go_to_waiting(&self, here: PanelSpec) -> bool {
        self.next_waiting(session_of(here)).is_some()
    }

    /// Va a la siguiente que espera.
    pub(crate) fn go_to_waiting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let here = self.here(window, cx).and_then(session_of);
        if let Some(next) = self.next_waiting(here) {
            self.go_to_session(next, window, cx);
        }
    }

    /// Si se le puede pedir eso a la sesión de ese panel. Desde otro, como la zona de los
    /// agentes, no: ahí puede haber señalada otra.
    pub(crate) fn can_wish(&self, here: PanelSpec, wish: Wish) -> bool {
        let info = session_of(here).and_then(|session| self.session(session));
        info.is_some_and(|info| wish.is_allowed(info))
    }

    /// Le pide eso a la sesión del panel que tiene el foco, si se puede.
    pub(crate) fn wish(&mut self, wish: Wish, window: &mut Window, cx: &mut Context<Self>) {
        let here = self.here(window, cx);
        if let Some(here) = here.filter(|here| self.can_wish(*here, wish)) {
            self.grant(here, wish, window, cx);
        }
    }

    /// Hace lo que se ha pedido de la sesión de un panel, con un botón o desde la paleta. Si le
    /// corta el trabajo a su agente, pregunta antes.
    pub(super) fn grant(
        &mut self,
        panel: PanelSpec,
        wish: Wish,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = session_of(panel) else {
            return;
        };
        let motive = match wish {
            Wish::ClosePanel => return self.close(panel, window, cx),
            Wish::Stop => Some(Motive::Stop(session)),
            Wish::Archive => Some(Motive::Archive(session)),
            Wish::Resume | Wish::StartOver => None,
        };
        if motive.is_some_and(|motive| self.ask(motive, window, cx)) {
            return;
        }
        // Lo que fallara antes ya no importa.
        let is_about = |about| match about {
            About::Failed(request) => request.session() == Some(session),
            _ => false,
        };
        self.dismiss_if(is_about, cx);
        self.order(match wish {
            Wish::Resume => SessionCommand::Resume {
                session,
                what: Resume::Previous,
            },
            Wish::StartOver => SessionCommand::Resume {
                session,
                what: Resume::New,
            },
            Wish::Stop => SessionCommand::Stop { session },
            Wish::Archive | Wish::ClosePanel => SessionCommand::Archive { session },
        });
    }
}

/// Si hay un agente en marcha.
fn is_running(info: &SessionInfo) -> bool {
    use tg_types::SessionState::Ended;
    matches!(info.phase, Phase::Agent(state) if !matches!(state, Ended { .. }))
}

#[cfg(test)]
mod tests;
