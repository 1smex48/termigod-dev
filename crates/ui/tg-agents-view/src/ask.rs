//! Lo que se le puede hacer a una fila, cuándo hay que preguntar antes y qué se pide.
//!
//! Aquí no hay nada de GPUI: entra lo que hace el usuario y lo que cuenta el núcleo, y salen
//! las órdenes y la pregunta que toca. Lo que cuida:
//!
//! - **Una pregunta no cambia debajo del dedo.** La que está abierta no se sustituye: la que
//!   llega espera su turno. Y cada una tiene su número: la respuesta a otra no vale.
//! - **Nada se pierde sin haberlo visto.** Lo que se perdería lo dice el núcleo, se enseña, y se
//!   confirma con la misma lista.
//! - **No se pregunta por algo que ya no se puede hacer.** Con cada foto se mira otra vez.

use std::collections::VecDeque;

use tg_core::session::WorktreeId;
use tg_core::session::{Access, Can, Losses, Removal, RemoveMode, Resume, SessionInfo, Sessions};
use tg_core::{Error, Removing, Request, SessionCommand};
use tg_types::SessionId;
use tg_ui::names::{capitalized, one_line, quoted};
use tg_ui::{Stopping, stop_question};

use crate::rows::folder_name;

#[cfg(test)]
mod tests;

/// Lo que se enseña de una lista de cosas que se perderían.
const SHOWN_LOSSES: usize = 5;

/// Lo que ofrece el menú de una fila.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Act {
    Resume,
    Stop,
    Archive,
    Remove,
}

impl Act {
    /// Lo que se puede hacer con una sesión, en el orden en que se ofrece.
    pub(crate) fn of(can: Can) -> impl Iterator<Item = Self> {
        let all = [
            (can.resume, Self::Resume),
            (can.stop, Self::Stop),
            (can.archive, Self::Archive),
            (can.remove, Self::Remove),
        ];
        all.into_iter().filter_map(|(can, act)| can.then_some(act))
    }

    /// Lo que pone el menú. Los puntos dicen que antes de hacerlo pregunta siempre.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Resume => "Reanudar",
            Self::Stop => "Parar",
            Self::Archive => "Archivar",
            Self::Remove => "Quitar…",
        }
    }
}

/// Lo que pone el menú de una carpeta sin sesión.
pub(crate) const REMOVE_FOLDER: &str = "Quitar la carpeta…";

/// De qué va una pregunta.
#[derive(Debug, Clone, PartialEq)]
enum About {
    Stop(SessionId),
    Archive(SessionId),
    Remove(SessionId),
    RemoveFolder(WorktreeId),
    /// Se perdería esto.
    Lose(Removing, Losses),
    /// No se ha podido borrar su carpeta. Se había pedido así, y esto ha dicho el núcleo.
    Stuck(SessionId, RemoveMode, String),
}

/// La pregunta abierta.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Question {
    /// Distinto en cada una.
    pub(crate) number: u64,
    about: About,
}

/// Lo que se contesta.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Answer {
    /// Que sí.
    Yes,
    /// Volver a probar lo que ha fallado.
    Again,
    No,
}

/// Las palabras de una pregunta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Words {
    pub(crate) question: String,
    /// Lo que se perdería, si es de eso: cada cosa en su línea.
    pub(crate) losses: Vec<String>,
    /// Sus respuestas, en orden. La última es siempre no hacer nada.
    pub(crate) answers: Vec<(Answer, &'static str)>,
}

impl Words {
    /// Todo seguido, para oírlo.
    pub(crate) fn aloud(&self) -> String {
        format!("{} {}", self.question, self.losses.join(". "))
            .trim_end()
            .to_owned()
    }
}

/// Lo que se está preguntando, y lo que se ha pedido quitar y no ha contestado todavía.
#[derive(Debug, Default)]
pub(crate) struct Ask {
    open: Option<Question>,
    queue: VecDeque<About>,
    /// Cuántas se han abierto.
    count: u64,
    /// Lo que se está quitando con su carpeta, y cómo.
    removing: Vec<(Removing, RemoveMode)>,
}

impl Ask {
    pub(crate) fn open(&self) -> Option<&Question> {
        self.open.as_ref()
    }

    /// Las palabras de la pregunta abierta. Cambian si cambia la sesión.
    pub(crate) fn words(&self, photo: &Sessions) -> Option<Words> {
        self.open.as_ref()?.about.words(photo)
    }

    /// El usuario ha elegido `act` para una sesión. Si no hace falta preguntar, da la orden.
    ///
    /// Puede que ya no se pueda: la foto ha llegado con el menú abierto. Entonces, nada.
    pub(crate) fn choose(
        &mut self,
        act: Act,
        session: SessionId,
        photo: &Sessions,
    ) -> Option<SessionCommand> {
        let info = photo.get(session)?;
        if !Act::of(info.can).any(|one| one == act) {
            return None;
        }
        let about = match act {
            Act::Resume => {
                let what = Resume::Previous;
                return Some(SessionCommand::Resume { session, what });
            }
            Act::Stop if stop_question(info, Stopping::Stop).is_none() => {
                return Some(SessionCommand::Stop { session });
            }
            Act::Archive if stop_question(info, Stopping::Archive).is_none() => {
                return Some(SessionCommand::Archive { session });
            }
            Act::Stop => About::Stop(session),
            Act::Archive => About::Archive(session),
            Act::Remove => About::Remove(session),
        };
        self.push(about);
        None
    }

    /// El usuario quiere quitar una carpeta sin sesión.
    pub(crate) fn choose_folder(&mut self, folder: WorktreeId, photo: &Sessions) {
        let about = About::RemoveFolder(folder);
        if about.is_possible(photo) {
            self.push(about);
        }
    }

    /// El núcleo no ha quitado algo porque se perdería esto. Si no se ha pedido aquí, no es cosa
    /// nuestra.
    pub(crate) fn would_lose(&mut self, what: Removing, losses: Losses, photo: &Sessions) {
        if self.forget(&what).is_some() {
            let about = About::Lose(what, losses);
            if about.is_possible(photo) {
                self.push(about);
            }
        }
    }

    /// Algo no se ha podido hacer. Que se diga es cosa de la ventana; aquí se ofrece qué hacer
    /// si es que una sesión no se ha podido quitar por culpa de su carpeta.
    pub(crate) fn failed(&mut self, error: &Error, photo: &Sessions) {
        match error.request {
            Request::RemoveSession(id) => {
                let Some(mode) = self.forget(&Removing::Session(id)) else {
                    return;
                };
                let detail = capitalized(&one_line(&error.detail));
                let about = About::Stuck(id, mode, detail);
                // Con lo que ha quedado a medio borrar la sesión ya no está. Y si es que la han
                // reanudado mientras tanto, no es por la carpeta.
                let has_folder = photo.get(id).is_some_and(|session| session.own_folder);
                if has_folder && about.is_possible(photo) {
                    self.push(about);
                }
            }
            // No dice de cuál. Con más de una en marcha, la que sobre se queda apuntada, y de
            // ella ya no va a llegar nada.
            Request::RemoveLeftover => {
                let is_folder = |(what, _): &&(_, _)| matches!(what, Removing::Leftover(_));
                if self.removing.iter().filter(is_folder).count() == 1 {
                    self.removing
                        .retain(|(what, _)| !matches!(what, Removing::Leftover(_)));
                }
            }
            // Vale por la respuesta de todo lo que se estuviera haciendo.
            Request::LoadSessions => self.removing.clear(),
            _ => {}
        }
    }

    /// Se han perdido respuestas: puede que las de aquí.
    pub(crate) fn lost(&mut self) {
        self.removing.clear();
    }

    /// Ha llegado una foto: lo que ya no se puede hacer se deja de preguntar.
    pub(crate) fn follow(&mut self, photo: &Sessions) {
        self.queue.retain(|about| about.is_possible(photo));
        let is_over = |question: &Question| !question.about.is_possible(photo);
        if self.open.as_ref().is_some_and(is_over) {
            self.open = None;
            self.next();
        }
    }

    /// Contesta a la pregunta `number`. A otra que no sea la abierta, nada.
    pub(crate) fn answer(&mut self, number: u64, answer: Answer) -> Option<SessionCommand> {
        let question = self.open.take_if(|open| open.number == number)?;
        let command = match answer {
            Answer::No => None,
            answer => question.about.command(answer),
        };
        if let Some((what, mode)) = command.as_ref().and_then(removal) {
            self.forget(&what);
            self.removing.push((what, mode));
        }
        self.next();
        command
    }

    fn push(&mut self, about: About) {
        let is_open = self.open.as_ref().is_some_and(|open| open.about == about);
        if is_open || self.queue.contains(&about) {
            return;
        }
        self.queue.push_back(about);
        if self.open.is_none() {
            self.next();
        }
    }

    /// Abre la siguiente, si hay alguna esperando.
    fn next(&mut self) {
        if let Some(about) = self.queue.pop_front() {
            self.count += 1;
            self.open = Some(Question {
                number: self.count,
                about,
            });
        }
    }

    /// Deja de esperar noticias de lo que se quitaba, y da cómo se había pedido.
    fn forget(&mut self, what: &Removing) -> Option<RemoveMode> {
        let index = self.removing.iter().position(|(one, _)| one == what)?;
        Some(self.removing.swap_remove(index).1)
    }
}

/// Lo que quita una orden, y cómo, si es con su carpeta.
fn removal(command: &SessionCommand) -> Option<(Removing, RemoveMode)> {
    match command {
        SessionCommand::Remove {
            session,
            removal: Removal::Folder(mode),
        } => Some((Removing::Session(*session), mode.clone())),
        SessionCommand::RemoveLeftover { folder, mode } => {
            Some((Removing::Leftover(folder.clone()), mode.clone()))
        }
        _ => None,
    }
}

impl About {
    /// Si todavía tiene sentido.
    fn is_possible(&self, photo: &Sessions) -> bool {
        let session =
            |id: &SessionId, can: fn(&SessionInfo) -> bool| photo.get(*id).is_some_and(can);
        match self {
            Self::Stop(id) => session(id, |one| one.can.stop),
            Self::Archive(id) => session(id, |one| one.can.archive),
            Self::Remove(id) | Self::Lose(Removing::Session(id), _) | Self::Stuck(id, ..) => {
                session(id, |one| one.can.remove)
            }
            Self::RemoveFolder(id) => {
                let is_there = photo.leftovers.iter().any(|one| one.id == *id);
                is_there && photo.access == Access::Own
            }
            // Mientras se intentaba quitar no estaba en la lista, y puede no haber vuelto.
            Self::Lose(Removing::Leftover(_), _) => photo.access == Access::Own,
        }
    }

    fn command(self, answer: Answer) -> Option<SessionCommand> {
        let remove = |session, removal| Some(SessionCommand::Remove { session, removal });
        match self {
            Self::Stop(session) => Some(SessionCommand::Stop { session }),
            Self::Archive(session) => Some(SessionCommand::Archive { session }),
            Self::Remove(session) => remove(session, Removal::Folder(RemoveMode::Safe)),
            Self::RemoveFolder(folder) => {
                let mode = RemoveMode::Safe;
                Some(SessionCommand::RemoveLeftover { folder, mode })
            }
            Self::Lose(what, losses) => {
                let mode = RemoveMode::Discard(losses);
                match what {
                    Removing::Session(session) => remove(session, Removal::Folder(mode)),
                    Removing::Leftover(folder) => {
                        Some(SessionCommand::RemoveLeftover { folder, mode })
                    }
                }
            }
            Self::Stuck(session, mode, _) => match answer {
                Answer::Again => remove(session, Removal::Folder(mode)),
                _ => remove(session, Removal::KeepFolder),
            },
        }
    }

    fn words(&self, photo: &Sessions) -> Option<Words> {
        let mut losses = Vec::new();
        let mut again = None;
        let folder = |folder: &WorktreeId| quoted(&folder_name(&folder.path));
        let (question, yes) = match self {
            Self::Stop(id) => {
                let session = photo.get(*id)?;
                let question = stop_question(session, Stopping::Stop);
                // Ha acabado mientras se preguntaba.
                let calm = || format!("¿Paro {}?", quoted(&session.name));
                (question.unwrap_or_else(calm), "Parar")
            }
            Self::Archive(id) => {
                let session = photo.get(*id)?;
                match stop_question(session, Stopping::Archive) {
                    Some(question) => (question, "Parar y archivar"),
                    None => (format!("¿Archivo {}?", quoted(&session.name)), "Archivar"),
                }
            }
            Self::Remove(id) => {
                let session = photo.get(*id)?;
                let name = quoted(&session.name);
                let question = if session.own_folder && session.folder.is_some() {
                    format!(
                        "¿Quito {name}? Se borra también su carpeta de trabajo. La rama se queda."
                    )
                } else {
                    format!("¿Quito {name} de la lista? No se borra ningún archivo.")
                };
                (question, "Quitar")
            }
            Self::RemoveFolder(id) => {
                let question = format!("¿Borro la carpeta {}? La rama se queda.", folder(id));
                (question, "Borrar")
            }
            Self::Lose(what, all) => {
                let name = match what {
                    Removing::Session(id) => {
                        format!("de {}", quoted(&photo.get(*id)?.name))
                    }
                    Removing::Leftover(id) => folder(id),
                };
                let shown = all.iter().take(SHOWN_LOSSES);
                losses.extend(shown.map(|loss| capitalized(&one_line(&loss.to_string()))));
                match all.iter().len().saturating_sub(SHOWN_LOSSES) {
                    0 => {}
                    1 => losses.push("Y otra cosa más".to_owned()),
                    more => losses.push(format!("Y {more} cosas más")),
                }
                let question = format!("Esto solo está en la carpeta {name}, y se borraría:");
                (question, "Quitar y perderlo")
            }
            Self::Stuck(id, _, detail) => {
                let name = quoted(&photo.get(*id)?.name);
                again = Some((Answer::Again, "Volver a probar"));
                let detail = detail.trim_end_matches('.');
                let question = format!("No se ha podido quitar {name} con su carpeta. {detail}.");
                (question, "Quitar solo la sesión")
            }
        };
        let answers = [
            again,
            Some((Answer::Yes, yes)),
            Some((Answer::No, "Cancelar")),
        ];
        Some(Words {
            question,
            losses,
            answers: answers.into_iter().flatten().collect(),
        })
    }
}
