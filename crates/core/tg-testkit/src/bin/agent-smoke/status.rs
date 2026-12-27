//! `--status`: los dos mensajes, lo que cuenta el agente con cada uno, y si después de
//! matarlo se puede seguir la conversación.
//!
//! Todo va en una sola ejecución, porque con un agente de verdad no se puede repetir: gasta
//! de la cuenta de quien lo lanza, y lo autoriza cada vez. Por eso lo que pasa se escribe según
//! llega, y ningún fallo repite un mensaje: se deja de mandar, y se sigue mirando lo que se
//! pueda mirar sin mandar nada.

use std::fs::{self, Metadata};
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use tg_agent::{ConversationId, Opening, Previous, Start};
use tg_types::{SessionState, WaitReason};

use crate::asked::Asked;
use crate::journal::{Journal, Rest};
use crate::messages::{FILE_NAME, Message, Messages};
use crate::native::new_host;
use crate::program::Agent;
use crate::screen::Dialog;
use crate::visit::{Answers, Launch, Left, Problem, Reason, Visit, Waits, not_opened, with_agent};

/// Lo hace todo, y dice si se ha podido mirar todo. Que una respuesta sea «no» no es un fallo.
pub fn run(
    agent: &Agent,
    waits: &Waits,
    out: &mut dyn Write,
    stop: &AtomicBool,
) -> io::Result<bool> {
    let file = AskedFile(agent.cwd().join(FILE_NAME));
    if !file.is_free() {
        writeln!(
            out,
            "FALLA: en esa carpeta ya hay un `{FILE_NAME}`. No se ha lanzado nada"
        )?;
        return Ok(false);
    }
    let Some(messages) = Messages::take() else {
        writeln!(out, "FALLA: ya se han mandado los mensajes")?;
        return Ok(false);
    };

    let plan = agent.plan(Start::New);
    let conversation = plan.conversation.clone();
    let env = agent.env(&plan);
    let launch = Launch::of(plan, env, agent.is_screen_known(), Answers::default());
    let mut talk = Talk::default();
    let start = Instant::now();
    let asked = Arc::new(Asked::default());
    let mut journal = Journal::new(&mut *out, start);
    journal.section("Arranque. Desde que se lanza:", start);
    let done = new_host(&asked).map_err(not_opened).and_then(|host| {
        with_agent(&host, launch, &mut journal, start, waits, stop, |visit| {
            let done = talk.run(visit, start, waits, messages, &file);
            let title = "Se cierra el terminal sin pedirle que salga. Desde entonces:";
            visit.journal.section(title, Instant::now());
            done
        })
    });
    let (arrived, sent) = (journal.reports(), asked.reports());
    drop(journal);
    let mut good = match done {
        Ok(()) => {
            writeln!(out, "No queda ningún proceso")?;
            true
        }
        Err(problem) => {
            writeln!(out, "FALLA {problem}")?;
            false
        }
    };
    // `tg-term` junta los del mismo registro que llegan a la vez, y la barra tampoco los ve.
    writeln!(
        out,
        "Informes de su estado: ha mandado {sent}, y han llegado {arrived}"
    )?;
    if talk.sent.len() == 2 {
        good &= file.clean(out)?;
    } else if !file.is_free() {
        // Pudo crearlo otro: no llegó a pedírsele, o no se sabe si le llegó.
        writeln!(
            out,
            "`{FILE_NAME}`: está, no se sabe de quién es, y no se borra"
        )?;
    }
    if talk.sent.is_empty() {
        return Ok(false);
    }
    let was_free = file.is_free();
    good &= follow(agent, &talk, conversation.as_ref(), waits, out, stop)?;
    // Al seguirla no se le manda nada, pero pudo quedarle algo por hacer.
    if was_free && !file.is_free() {
        writeln!(
            out,
            "`{FILE_NAME}`: ha aparecido al seguir la conversación, y no se borra"
        )?;
        good = false;
    }
    Ok(good)
}

/// Sigue la conversación de las dos formas que tiene la app. Dice si ha ido bien.
fn follow(
    agent: &Agent,
    talk: &Talk,
    conversation: Option<&ConversationId>,
    waits: &Waits,
    out: &mut dyn Write,
    stop: &AtomicBool,
) -> io::Result<bool> {
    let mut worked = talk.has_worked;
    if worked == Some(false) {
        writeln!(
            out,
            "Según lo que ha contado no ha trabajado, y la app empezaría otra. Se mira igual"
        )?;
        worked = None;
    }
    let mut good = true;
    for own_folder in [true, false] {
        if stop.load(Ordering::SeqCst) {
            return Ok(false);
        }
        let previous = Previous {
            conversation,
            own_folder,
            worked,
        };
        good &= resume(agent, previous, &talk.sent, waits, out, stop)?;
    }
    Ok(good)
}

/// Lo que se ha hablado con él.
#[derive(Default)]
struct Talk {
    /// Lo que se le ha mandado, con su Intro.
    sent: Vec<&'static str>,
    has_worked: Option<bool>,
}

impl Talk {
    /// Espera su pantalla principal y le manda los dos, uno detrás de otro. El segundo, solo
    /// si acaba con el primero sin pedir nada.
    fn run(
        &mut self,
        visit: &mut Visit<'_, '_>,
        start: Instant,
        waits: &Waits,
        messages: Messages,
        file: &AskedFile,
    ) -> Result<(), Problem> {
        let arrival = visit.arrive(start, waits.arrive)?;
        let after = arrival.after.as_millis();
        visit
            .journal
            .say(format_args!("Llega a su pantalla principal en {after} ms"));
        if visit.journal.state() == SessionState::Unknown {
            return Err(visit.problem(Reason::Mute));
        }
        let Messages { first, second } = messages;
        if let Some(dialog) = self.exchange(visit, "Primer", first, waits)? {
            return Err(visit.problem(Reason::Dialog(dialog)));
        }
        if !file.is_free() {
            return Err(visit.problem(Reason::FileInTheWay));
        }
        if let Some(dialog) = self.exchange(visit, "Segundo", second, waits)? {
            let what = match dialog {
                Dialog::Told(Some(WaitReason::Permission)) => "Pide permiso",
                Dialog::Told(Some(WaitReason::Question)) => "Hace una pregunta",
                Dialog::Told(Some(WaitReason::Auth)) => "Pide iniciar sesión",
                Dialog::Told(None) => "Espera algo, y no dice qué",
                // La barra no diría que hay que contestarle.
                seen => {
                    &format!("Enseña un diálogo ({seen}), y no cuenta con OSC 7501 que espere nada")
                }
            };
            visit
                .journal
                .say(format_args!("{what}. No se le ha contestado"));
        }
        Ok(())
    }

    /// Le manda uno y apunta lo que cuente hasta que acabe. `Some` si se ha quedado
    /// esperando al usuario, lo cuente o solo se vea.
    fn exchange(
        &mut self,
        visit: &mut Visit<'_, '_>,
        which: &str,
        message: Message,
        waits: &Waits,
    ) -> Result<Option<Dialog>, Problem> {
        let text = message.text();
        let title = format!("{which} mensaje, «{text}». Al teclearlo:");
        visit.journal.section(title, Instant::now());
        let sent = visit.send(message)?;
        self.sent.push(text);
        visit.journal.section("Desde el Intro:", sent);
        visit.journal.take_rest();
        let asks = visit.settle(sent, waits);
        self.has_worked = visit.journal.has_worked();
        let rest = match visit.journal.take_rest() {
            Rest::After(after) => format!("a los {} ms", after.as_millis()),
            Rest::StillDone => "no, en lo que se ha esperado".to_owned(),
            Rest::NeverDone => "no ha dicho que ha terminado".to_owned(),
        };
        visit
            .journal
            .say(format_args!("De «terminado» a «en reposo»: {rest}"));
        let failed = SessionState::ReadyForReview { failed: true };
        if asks == Ok(None) && visit.journal.state() == failed {
            return Err(visit.problem(Reason::Failed));
        }
        asks
    }
}

/// Lanza lo que lanzaría la app para seguir esa conversación, mira si es la misma y sale,
/// sin mandar nada. Dice si ha ido bien.
fn resume(
    agent: &Agent,
    previous: Previous<'_>,
    sent: &[&'static str],
    waits: &Waits,
    out: &mut dyn Write,
    stop: &AtomicBool,
) -> io::Result<bool> {
    let plan = agent.plan(Start::Resume(previous));
    let (title, short) = if previous.own_folder {
        (
            "Sigue la última conversación de la carpeta. Desde que se lanza:",
            "La última de la carpeta",
        )
    } else {
        (
            "Sigue la conversación por su identificador. Desde que se lanza:",
            "Por su identificador",
        )
    };
    if plan.opening != Opening::Resumed {
        writeln!(
            out,
            "{short} no se lanza: Termigod no sabe seguirla así, y empezaría otra"
        )?;
        return Ok(true);
    }
    let env = agent.env(&plan);
    let launch = Launch::of(plan, env, agent.is_screen_known(), Answers::default());
    let start = Instant::now();
    let asked = Arc::new(Asked::default());
    let mut journal = Journal::new(&mut *out, start);
    journal.section(title, start);
    let done = new_host(&asked).map_err(not_opened).and_then(|host| {
        with_agent(&host, launch, &mut journal, start, waits, stop, |visit| {
            let after = visit.arrive(start, waits.arrive)?.after.as_millis();
            let seen = sent.iter().map(|text| visit.shows(text));
            let seen = seen.collect::<Result<Vec<_>, _>>()?;
            let answers = seen
                .iter()
                .zip(["¿Se ve el primer mensaje?", " ¿Y el segundo?"]);
            let answers = answers
                .map(|(&seen, question)| format!("{question} {}.", if seen { "sí" } else { "no" }));
            let answers: String = answers.collect();
            visit.journal.say(format_args!(
                "Llega a su pantalla principal en {after} ms. {}",
                answers.trim_end_matches('.')
            ));
            visit.leave()
        })
    });
    drop(journal);
    match done {
        Ok(Left { after, presses }) => {
            writeln!(
                out,
                "Sale en {} ms, con {presses} Ctrl+C, y no queda ningún proceso",
                after.as_millis()
            )?;
            Ok(true)
        }
        Err(problem) => {
            writeln!(out, "{short}: FALLA {problem}")?;
            Ok(false)
        }
    }
}

/// El archivo que pide el segundo mensaje. No estaba al empezar: si después está, lo ha
/// creado el agente.
struct AskedFile(PathBuf);

impl AskedFile {
    /// Si no hay nada que se llame así, sea lo que sea.
    fn is_free(&self) -> bool {
        self.look().is_ok_and(|found| found.is_none())
    }

    /// Lo que hay, sin seguir enlaces.
    fn look(&self) -> io::Result<Option<Metadata>> {
        match fs::symlink_metadata(&self.0) {
            Ok(data) => Ok(Some(data)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Dice si lo ha creado, y lo borra si es un archivo vacío. Con el agente ya muerto.
    /// `false` si queda algo.
    fn clean(&self, out: &mut dyn Write) -> io::Result<bool> {
        let (said, good) = match self.look() {
            Ok(None) => ("no lo ha creado", true),
            Ok(Some(data)) if !data.is_file() => ("no es un archivo, y no se borra", false),
            Ok(Some(data)) if data.len() > 0 => ("lleva algo dentro, y no se borra", false),
            Ok(Some(_)) => match fs::remove_file(&self.0) {
                Ok(()) => ("lo ha creado vacío, y se ha borrado", true),
                Err(_) => ("lo ha creado vacío, y no se ha podido borrar", false),
            },
            Err(_) => ("no se ha podido mirar si está", false),
        };
        writeln!(out, "`{FILE_NAME}`: {said}")?;
        Ok(good)
    }
}
