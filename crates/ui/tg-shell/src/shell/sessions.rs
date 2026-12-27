//! Las sesiones de agentes vistas desde la ventana: qué se le dice al núcleo de ellas, qué hacen
//! sus paneles con cada foto suya, y cómo se va a una.
//!
//! De la foto no se copia nada más que ella. Lo que se guarda aquí es lo último que se le ha
//! dicho al núcleo, para no repetirlo: qué se ve ([`SessionCommand::Show`]) y con qué tamaño
//! nacen ([`SessionCommand::SetSize`]). Todo lo que puede cambiarlo acaba en [`Shell::follow`].

use std::sync::Arc;

use gpui::{App, Context, EventEmitter, Window, px};
use tg_core::session::{Access, Phase, Resume, SessionInfo, Sessions, Stopped};
use tg_core::{Command, Error, Request, SessionCommand};
use tg_types::{PanelKind, PanelSpec, SessionId};
use tg_vt::{CellPixels, GridSize};

use super::{About, Shell};
use crate::terminal::Wish;
use crate::{convert, grid, tree};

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
}

impl Followed {
    /// La última foto, si ha llegado alguna.
    pub(super) fn photo(&self) -> Option<&Sessions> {
        self.photo.as_deref()
    }
}

/// La sesión de un panel, si es de una.
pub(super) fn session_of(panel: PanelSpec) -> Option<SessionId> {
    match panel.kind {
        PanelKind::Session(session) => Some(session),
        PanelKind::Terminal | PanelKind::Editor | PanelKind::Agents => None,
    }
}

impl Shell {
    /// Lo que se sabe de una sesión.
    pub(super) fn session(&self, session: SessionId) -> Option<&SessionInfo> {
        self.sessions.photo()?.get(session)
    }

    fn order(&self, command: SessionCommand) {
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
            Some(PanelKind::Terminal | PanelKind::Editor) => None,
            Some(PanelKind::Agents) | None => {
                let last = self.sessions.current;
                last.filter(|last| visible.contains(last))
            }
        };

        self.follow_size(window, cx);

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
            convert::room(spec, dock, beside, place)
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
        // Lo que se puede hacer es otra cosa.
        if self.palette.is_some() {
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
    pub(super) fn forget_sessions(&mut self) {
        self.sessions.photo = None;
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
    /// junto a las demás. Si hay algo encima, como la paleta, se cierra.
    ///
    /// Vale para una que se acaba de pedir y no está en ninguna foto. Si puede que ya no exista,
    /// quien llama lo mira antes. Hasta que se ven los paneles no hace nada.
    pub fn go_to_session(
        &mut self,
        session: SessionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_palette(None, window, cx);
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

    /// Hace lo que se ha pedido de la sesión de un panel, con un botón o desde la paleta.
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
        if wish == Wish::ClosePanel {
            return self.close(panel, window, cx);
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
