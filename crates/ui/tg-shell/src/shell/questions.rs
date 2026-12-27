//! Lo que se pregunta antes de cortarle el trabajo a un agente o de perderlo de vista, y cuándo
//! se deja cerrar la ventana.
//!
//! De una pregunta abierta se guarda solo de qué va ([`Motive`]). Lo que dice se saca de la foto
//! cada vez que llega una ([`asked`]): si ya no hay de qué preguntar, se cierra sola, y no se hace
//! nada.

use std::time::Duration;

use gpui::{AppContext as _, Context, Focusable as _, Window};
use tg_core::SessionCommand;
use tg_core::session::{Phase, SessionInfo, Sessions};
use tg_types::{PanelSpec, SessionId, SessionState};
use tg_ui::names::quoted;
use tg_ui::{Stopping, stop_question};

use super::Shell;
use super::overlay::{Open, Overlay};
use super::sessions::session_of;
use crate::question::{Answer, Asked, Question};

/// Lo que tiene que pasar entre dos peticiones de cerrar la ventana para que la segunda valga
/// aunque la pregunta siga ahí.
///
/// Es la salida si la pregunta no se puede contestar. No puede ser menos: con Alt+F4 apretado, el
/// sistema pide cerrar otra vez entre 250 ms y un segundo después de la primera, según tenga
/// puesto el teclado el usuario, y desde ahí sin parar.
const AGAIN: Duration = Duration::from_millis(1500);

/// De qué va una pregunta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Motive {
    /// Cerrar el panel de una sesión.
    Close(PanelSpec, SessionId),
    /// Pararla.
    Stop(SessionId),
    /// Archivarla, que la para.
    Archive(SessionId),
    /// Cerrar la ventana, que las para todas.
    Window,
}

/// Lo que se pregunta, según esta foto. `None` si no hay de qué.
///
/// Antes de cortar algo se pregunta lo mismo que en la barra de sesiones, y cuando ella
/// ([`stop_question`]): también si no se sabe si se corta. Cerrar un panel no corta nada, así que
/// solo se pregunta si algo suyo trabaja.
fn asked(photo: Option<&Sessions>, motive: Motive) -> Option<Asked> {
    let photo = photo?;
    let stop = |session, stopping| {
        let info = photo.get(session)?;
        Some((stop_question(info, stopping)?, info))
    };
    let asked = |title: String, text: String, first, answers| Asked {
        title: title.into(),
        text: text.into(),
        answers,
        first,
    };
    let cancel = ("Cancelar", Answer::Cancel);
    Some(match motive {
        Motive::Close(panel, session) => {
            let info = photo.get(session).filter(|info| info.is_working)?;
            asked(
                format!("{} está trabajando", quoted(&info.name)),
                "Si cierras el panel, la sesión sigue en marcha. La encuentras en la barra de \
                 sesiones."
                    .to_owned(),
                2,
                vec![
                    cancel,
                    ("Pararla y cerrar", Answer::StopAndClose(panel, session)),
                    ("Cerrar el panel", Answer::Close(panel)),
                ],
            )
        }
        Motive::Stop(session) => {
            let (question, info) = stop(session, Stopping::Stop)?;
            let text = match info.phase {
                // Todavía no tiene carpeta: no queda nada que reanudar.
                Phase::Creating => "Si la paras, no se crea.",
                _ => "Si la paras, se corta lo que esté haciendo. Se puede reanudar después.",
            };
            let answers = vec![cancel, ("Parar", Answer::Stop(session))];
            asked(question, text.to_owned(), 0, answers)
        }
        Motive::Archive(session) => {
            let (question, _) = stop(session, Stopping::Archive)?;
            let text = "Si la archivas, se para y se corta lo que esté haciendo. Su carpeta se \
                        queda.";
            let answers = vec![cancel, ("Parar y archivar", Answer::Archive(session))];
            asked(question, text.to_owned(), 0, answers)
        }
        Motive::Window => {
            let (title, text) = window_words(Cut::of(photo))?;
            let answers = vec![cancel, ("Cerrar Termigod", Answer::CloseWindow)];
            asked(title, text, 0, answers)
        }
    })
}

/// Cuántas sesiones se cortarían al cerrar la ventana, por lo que se sabe de cada una.
#[derive(Debug, Clone, Copy, Default)]
struct Cut {
    working: usize,
    waiting: usize,
    /// Las que no dicen en qué están.
    silent: usize,
    /// Las que se están creando: de ellas no queda nada que reanudar.
    creating: usize,
}

impl Cut {
    /// Son aquellas por las que se preguntaría al pararlas de una en una.
    fn of(photo: &Sessions) -> Self {
        let mut cut = Self::default();
        let is_cut = |info: &&SessionInfo| stop_question(info, Stopping::Stop).is_some();
        for info in photo.list.iter().filter(is_cut) {
            *match info.phase {
                Phase::Creating => &mut cut.creating,
                _ if info.is_working => &mut cut.working,
                Phase::Agent(SessionState::NeedsAnswer { .. }) => &mut cut.waiting,
                _ => &mut cut.silent,
            } += 1;
        }
        cut
    }
}

/// Lo que se dice al cerrar la ventana, si se corta algo.
fn window_words(cut: Cut) -> Option<(String, String)> {
    const CLOSING: &str = "Si cierras Termigod,";
    let Cut {
        working,
        waiting,
        silent,
        creating,
    } = cut;
    let running = working + waiting + silent;
    // De cada una, lo que se sabe. Si no es lo mismo de todas, lo que vale para todas.
    let [one, many] = if running == working {
        ["trabajando"; 2]
    } else if running == waiting {
        ["que espera tu respuesta", "que esperan tu respuesta"]
    } else if running == silent {
        [
            "que no dice si está trabajando",
            "que no dicen si están trabajando",
        ]
    } else {
        ["que pueden estar a medias"; 2]
    };
    Some(match (running, creating) {
        (0, 0) => return None,
        (0, 1) => (
            "Se está preparando una sesión".to_owned(),
            format!("{CLOSING} no se crea."),
        ),
        (0, many) => (
            format!("Se están preparando {many} sesiones"),
            format!("{CLOSING} no se crean."),
        ),
        (running, creating) => {
            let (title, cut) = match running {
                1 => (
                    format!("Hay una sesión {one}"),
                    "se corta lo que esté haciendo. Se puede reanudar después.",
                ),
                _ => (
                    format!("Hay {running} sesiones {many}"),
                    "se corta lo que estén haciendo. Se pueden reanudar después.",
                ),
            };
            let rest = match creating {
                0 => String::new(),
                1 => " Otra se está preparando, y no se crea.".to_owned(),
                many => format!(" Otras {many} se están preparando, y no se crean."),
            };
            (title, format!("{CLOSING} {cut}{rest}"))
        }
    })
}

impl Shell {
    /// Pregunta, si hay de qué. Dice si lo ha hecho: si no, se puede seguir. Si había otra cosa
    /// encima, la quita.
    pub(super) fn ask(
        &mut self,
        motive: Motive,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(asked) = asked(self.sessions.photo(), motive) else {
            return false;
        };
        self.close_overlay(None, window, cx);
        // Sin ningún panel no hay dónde preguntar, ni quien se quede con el foco después.
        let Some(from) = self.here(window, cx) else {
            return false;
        };
        cx.stop_active_drag(window);
        let back = window.focused(cx);
        let shell = cx.weak_entity();
        let view = cx.new(|cx| Question::new(shell, asked, cx));
        view.focus_handle(cx).focus(window, cx);
        self.overlay = Some(Open {
            view: Overlay::Question(view, motive),
            from,
            back,
        });
        cx.notify();
        true
    }

    /// Pone al día la pregunta que haya abierta. Si ya no hay de qué preguntar, se quita sin
    /// hacer nada.
    pub(super) fn follow_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Open {
            view: Overlay::Question(view, motive),
            ..
        }) = &self.overlay
        else {
            return;
        };
        let is_there = |panel| {
            let spec = self.layouts.current();
            spec.is_some_and(|spec| spec.panels().any(|one| *one == panel))
        };
        let asked = match *motive {
            Motive::Close(panel, _) if !is_there(panel) => None,
            motive => asked(self.sessions.photo(), motive),
        };
        match asked {
            Some(asked) => view.clone().update(cx, |view, cx| view.set(asked, cx)),
            None => self.close_overlay(None, window, cx),
        }
    }

    /// Hace lo que se ha contestado. `key` es la tecla con la que se ha hecho, si puede seguir
    /// apretada.
    pub(crate) fn answer(
        &mut self,
        answer: Answer,
        key: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_overlay(key, window, cx);
        match answer {
            Answer::Cancel => {}
            Answer::Close(panel) => self.close(panel, window, cx),
            Answer::StopAndClose(panel, session) => {
                self.order(SessionCommand::Stop { session });
                self.close(panel, window, cx);
            }
            Answer::Stop(session) => self.order(SessionCommand::Stop { session }),
            Answer::Archive(session) => self.order(SessionCommand::Archive { session }),
            // No vuelve a preguntar.
            Answer::CloseWindow => window.remove_window(),
        }
    }

    /// Cierra un panel como lo pide el usuario, con su cruz o con el atajo: si es de una sesión
    /// que trabaja, pregunta antes.
    pub(crate) fn request_close(
        &mut self,
        panel: PanelSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let motive = session_of(panel).map(|session| Motive::Close(panel, session));
        if !motive.is_some_and(|motive| self.ask(motive, window, cx)) {
            self.close(panel, window, cx);
        }
    }

    /// Si se cierra la ventana, que lo ha pedido el usuario o el sistema. Si se corta algo, o no
    /// se sabe, pregunta, una vez para todas.
    ///
    /// Pedirlo otra vez cierra, pasado [`AGAIN`] desde la última: si la pregunta no se pudiera
    /// contestar, la app no se podría cerrar. Una tecla apretada no llega a cumplirlo nunca.
    ///
    /// Al apagar Windows no se pasa por aquí: GPUI no pregunta (nota 0013, punto 53).
    pub(super) fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let now = cx.background_executor().now();
        let last = self.close_asked.replace(now);
        let is_asking = (self.overlay.as_ref())
            .is_some_and(|open| matches!(open.view, Overlay::Question(_, Motive::Window)));
        if is_asking {
            return last.is_some_and(|last| now.duration_since(last) >= AGAIN);
        }
        if !self.ask(Motive::Window, window, cx) {
            return true;
        }
        // Minimizada, o detrás de otra, no se vería la pregunta.
        if !window.is_window_active() || !window.is_visible() {
            window.activate_window();
        }
        false
    }
}

#[cfg(test)]
mod tests;
