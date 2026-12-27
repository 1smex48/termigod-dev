//! Las preguntas, como secuencias: lo que pasa en cada paso y lo que se le manda al núcleo.

use tg_core::session::{Phase, SessionError, State, Stopped};

use super::*;
use crate::testing::{
    ALIVE, CLOSED, IDLE, STOPPED, UNKNOWN, WAITING, WORKING, id, leftover, losses, photo, session,
    worktree,
};

const A: u64 = 1;
const B: u64 = 2;

/// Las dos sesiones de los tests, y lo que se va preguntando.
struct Script {
    ask: Ask,
    photo: Sessions,
}

impl Script {
    fn new(a: Phase, b: Phase) -> Self {
        Self {
            ask: Ask::default(),
            photo: photo([session(A, "/a", a), session(B, "/a", b)]),
        }
    }

    fn choose(&mut self, act: Act, session: u64) -> Option<SessionCommand> {
        self.ask.choose(act, id(session), &self.photo)
    }

    /// Contesta a la que esté abierta.
    fn answer(&mut self, answer: Answer) -> Option<SessionCommand> {
        let number = self.number().expect("no hay ninguna");
        self.ask.answer(number, answer)
    }

    fn number(&self) -> Option<u64> {
        self.ask.open().map(|open| open.number)
    }

    fn words(&self) -> Option<Words> {
        self.ask.words(&self.photo)
    }

    /// La pregunta, sin los caracteres que aíslan los nombres.
    fn question(&self) -> Option<String> {
        Some(plain(&self.words()?.question))
    }

    /// Llega otra foto, con la sesión cambiada.
    fn change(&mut self, session: u64, change: impl FnOnce(&mut SessionInfo)) {
        let mut list = self.photo.list.iter_mut();
        change(list.find(|one| one.id == id(session)).unwrap());
        self.ask.follow(&self.photo);
    }

    fn gone(&mut self, session: u64) {
        self.photo.list.retain(|one| one.id != id(session));
        self.ask.follow(&self.photo);
    }

    fn would_lose(&mut self, session: u64, count: usize) {
        let what = Removing::Session(id(session));
        self.ask.would_lose(what, losses(count), &self.photo);
    }

    fn failed(&mut self, request: Request, detail: &str) {
        let error = Error {
            request,
            detail: detail.to_owned(),
            gone: false,
        };
        self.ask.failed(&error, &self.photo);
    }
}

fn plain(text: &str) -> String {
    text.replace(['\u{2068}', '\u{2069}'], "")
}

fn remove(session: u64, removal: Removal) -> Option<SessionCommand> {
    let session = id(session);
    Some(SessionCommand::Remove { session, removal })
}

fn safely(session: u64) -> Option<SessionCommand> {
    remove(session, Removal::Folder(RemoveMode::Safe))
}

/// Qué se pregunta antes de parar y de archivar en cada fase, y qué se manda sin preguntar.
#[test]
fn parar_y_archivar_preguntan_si_se_corta_algo_o_no_se_sabe() {
    let ended = Phase::Agent(tg_types::SessionState::Ended { exit_code: None });
    for (phase, stop, archive) in [
        (
            WORKING,
            Some("«sesión 1» está trabajando. ¿La paro?"),
            Some("«sesión 1» está trabajando. ¿La paro y la archivo?"),
        ),
        (
            WAITING,
            Some("«sesión 1» espera tu respuesta. ¿La paro?"),
            Some("«sesión 1» espera tu respuesta. ¿La paro y la archivo?"),
        ),
        (
            UNKNOWN,
            Some("No se sabe si «sesión 1» está trabajando. ¿La paro?"),
            Some("No se sabe si «sesión 1» está trabajando. ¿La paro y la archivo?"),
        ),
        (IDLE, None, None),
        (ended, None, None),
    ] {
        for (act, expected) in [(Act::Stop, stop), (Act::Archive, archive)] {
            let mut script = Script::new(phase.clone(), IDLE);
            let session = id(A);
            let can = script.photo.get(session).unwrap().can;
            let done = match act {
                Act::Stop if can.stop => Some(SessionCommand::Stop { session }),
                Act::Archive => Some(SessionCommand::Archive { session }),
                _ => None,
            };
            let sent = script.choose(act, A);
            assert_eq!(script.question().as_deref(), expected, "{phase:?}");
            if expected.is_none() {
                assert_eq!(sent, done, "{phase:?}");
                continue;
            }
            assert_eq!(sent, None);
            assert_eq!(script.answer(Answer::Yes), done);
            assert_eq!(script.question(), None);
        }
    }
    // La que se está creando solo se puede parar.
    let mut script = Script::new(Phase::Creating, IDLE);
    assert_eq!(script.choose(Act::Archive, A), None);
    assert_eq!(script.question(), None);
    assert_eq!(script.choose(Act::Stop, A), None);
    let question = "«sesión 1» se está creando. ¿La paro?";
    assert_eq!(script.question().unwrap(), question);
}

#[test]
fn reanudar_no_pregunta_y_sigue_la_conversacion() {
    let mut script = Script::new(CLOSED, IDLE);
    let expected = SessionCommand::Resume {
        session: id(A),
        what: Resume::Previous,
    };
    assert_eq!(script.choose(Act::Resume, A), Some(expected));
    assert_eq!(script.question(), None);
}

/// Con el menú abierto llega una foto en la que ya no se puede.
#[test]
fn lo_que_ya_no_se_puede_no_hace_nada() {
    let mut script = Script::new(IDLE, IDLE);
    for act in [Act::Resume, Act::Remove] {
        assert_eq!(script.choose(act, A), None);
        assert_eq!(script.question(), None);
    }
    script.gone(A);
    assert_eq!(script.choose(Act::Stop, A), None);
    script.ask.choose_folder(worktree("menu"), &script.photo);
    assert_eq!(script.question(), None);
}

/// El camino entero de quitar una con cosas que solo están en su carpeta.
#[test]
fn quitar_ensena_lo_que_se_perderia_y_lo_confirma_con_la_misma_lista() {
    let mut script = Script::new(CLOSED, IDLE);
    assert_eq!(script.choose(Act::Remove, A), None);
    let question = "¿Quito «sesión 1»? Se borra también su carpeta de trabajo. La rama se queda.";
    assert_eq!(script.question().unwrap(), question);
    assert_eq!(script.answer(Answer::Yes), safely(A));
    assert_eq!(script.question(), None);

    script.would_lose(A, 7);
    let words = script.words().unwrap();
    let question = "Esto solo está en la carpeta de «sesión 1», y se borraría:";
    assert_eq!(plain(&words.question), question);
    assert_eq!(words.losses.len(), 6);
    assert_eq!(words.losses[0], "«0.txt», que git no conoce");
    assert_eq!(words.losses[5], "Y 2 cosas más");
    let answers = [(Answer::Yes, "Quitar y perderlo"), (Answer::No, "Cancelar")];
    assert_eq!(words.answers, answers);
    let discard = Removal::Folder(RemoveMode::Discard(losses(7)));
    assert_eq!(script.answer(Answer::Yes), remove(A, discard));

    // Entre tanto ha cambiado algo, y el núcleo vuelve a decirlo.
    script.would_lose(A, 6);
    assert_eq!(script.words().unwrap().losses[5], "Y otra cosa más");
    assert_eq!(script.answer(Answer::No), None);
    assert_eq!(script.question(), None);
    // Nadie lo está quitando ya.
    script.would_lose(A, 1);
    assert_eq!(script.question(), None);
}

#[test]
fn de_una_carpeta_que_no_es_suya_no_se_borra_nada() {
    for change in [
        (|one: &mut SessionInfo| one.own_folder = false) as fn(&mut SessionInfo),
        |one| one.folder = None,
    ] {
        let mut script = Script::new(CLOSED, IDLE);
        script.change(A, change);
        script.choose(Act::Remove, A);
        let question = "¿Quito «sesión 1» de la lista? No se borra ningún archivo.";
        assert_eq!(script.question().unwrap(), question);
    }
    // La que se quedó a medias tampoco tiene.
    let mut script = Script::new(Phase::Stopped(Stopped::Interrupted), IDLE);
    script.change(A, |one| one.folder = None);
    script.choose(Act::Remove, A);
    assert_eq!(script.answer(Answer::Yes), safely(A));
}

/// Quitar A; mientras git mira, parar B; y llega lo que se perdería con A.
#[test]
fn una_pregunta_abierta_no_se_sustituye() {
    let mut script = Script::new(CLOSED, WORKING);
    script.choose(Act::Remove, A);
    script.answer(Answer::Yes);
    script.choose(Act::Stop, B);
    let about_b = script.question().unwrap();
    let number = script.number().unwrap();
    script.would_lose(A, 1);
    assert_eq!(script.question().unwrap(), about_b);
    assert_eq!(script.number(), Some(number));

    let stop = SessionCommand::Stop { session: id(B) };
    assert_eq!(script.answer(Answer::Yes), Some(stop));
    // Ahora le toca, con otro número.
    assert!(script.question().unwrap().starts_with("Esto solo está"));
    assert_ne!(script.number(), Some(number));
    // Y la respuesta a la de antes no vale para esta.
    let late = script.ask.answer(number, Answer::Yes);
    assert_eq!(late, None);
    assert!(script.question().unwrap().starts_with("Esto solo está"));
}

#[test]
fn preguntar_dos_veces_lo_mismo_es_preguntarlo_una() {
    let mut script = Script::new(WORKING, WORKING);
    for act in [Act::Stop, Act::Stop] {
        script.choose(act, A);
        script.choose(act, B);
    }
    script.answer(Answer::No);
    assert!(script.question().unwrap().starts_with("«sesión 2»"));
    script.answer(Answer::No);
    assert_eq!(script.question(), None);
}

/// Con dos quitándose a la vez, cada respuesta es de la suya.
#[test]
fn se_pueden_quitar_dos_a_la_vez() {
    let mut script = Script::new(CLOSED, CLOSED);
    for session in [A, B] {
        script.choose(Act::Remove, session);
        assert_eq!(script.answer(Answer::Yes), safely(session));
    }
    script.would_lose(B, 1);
    script.would_lose(A, 2);
    assert!(script.question().unwrap().contains("«sesión 2»"));
    script.answer(Answer::No);
    assert!(script.question().unwrap().contains("«sesión 1»"));
    let discard = Removal::Folder(RemoveMode::Discard(losses(2)));
    assert_eq!(script.answer(Answer::Yes), remove(A, discard));
}

#[test]
fn lo_que_no_se_ha_pedido_aqui_no_se_pregunta() {
    let mut script = Script::new(CLOSED, IDLE);
    script.would_lose(A, 1);
    script.failed(Request::RemoveSession(id(A)), "no");
    let folder = Removing::Leftover(worktree("menu"));
    script.ask.would_lose(folder, losses(1), &script.photo);
    assert_eq!(script.question(), None);
}

/// Si su carpeta no se deja borrar, se dice por qué, y se puede repetir o soltarla.
#[test]
fn si_falla_la_carpeta_se_puede_volver_a_probar_o_dejarla() {
    for mode in [RemoveMode::Safe, RemoveMode::Discard(losses(1))] {
        let mut script = Script::new(CLOSED, IDLE);
        script.choose(Act::Remove, A);
        script.answer(Answer::Yes);
        if mode != RemoveMode::Safe {
            script.would_lose(A, 1);
            script.answer(Answer::Yes);
        }
        let why = "un programa tiene abierto algo de «wt»; ciérralo y vuelve a probar";
        script.failed(Request::RemoveSession(id(A)), why);
        let words = script.words().unwrap();
        let question = "No se ha podido quitar «sesión 1» con su carpeta. Un programa tiene \
                        abierto algo de «wt»; ciérralo y vuelve a probar.";
        assert_eq!(plain(&words.question), question);
        let answers = [
            (Answer::Again, "Volver a probar"),
            (Answer::Yes, "Quitar solo la sesión"),
            (Answer::No, "Cancelar"),
        ];
        assert_eq!(words.answers, answers);
        let again = script.answer(Answer::Again);
        assert_eq!(again, remove(A, Removal::Folder(mode)));
        script.failed(Request::RemoveSession(id(A)), why);
        let keep = remove(A, Removal::KeepFolder);
        assert_eq!(script.answer(Answer::Yes), keep);
        // De esta ya no hay carpeta de la que hablar.
        script.failed(Request::RemoveSession(id(A)), why);
        assert_eq!(script.question(), None);
    }
}

/// Un fallo que no es por la carpeta no ofrece dejarla.
#[test]
fn si_el_fallo_es_otro_no_se_pregunta() {
    let changes: [fn(&mut Script); 4] = [
        // Se ha quedado a medio borrar: la sesión ya se ha quitado.
        |script| script.gone(A),
        // La han reanudado desde su panel.
        |script| script.change(A, |one| one.can = ALIVE),
        |script| script.change(A, |one| one.own_folder = false),
        |script| script.ask.lost(),
    ];
    for change in changes {
        let mut script = Script::new(CLOSED, IDLE);
        script.choose(Act::Remove, A);
        script.answer(Answer::Yes);
        change(&mut script);
        let error = SessionError::Busy.to_string();
        script.failed(Request::RemoveSession(id(A)), &error);
        assert_eq!(script.question(), None);
    }
    // Si se ha caído quien las lleva, no va a llegar nada.
    let mut script = Script::new(CLOSED, IDLE);
    script.choose(Act::Remove, A);
    script.answer(Answer::Yes);
    script.failed(Request::LoadSessions, "ha fallado");
    script.would_lose(A, 1);
    assert_eq!(script.question(), None);
}

/// Con la pregunta abierta, la sesión se reanuda, se quita o deja de poderse.
#[test]
fn la_pregunta_se_cierra_si_ya_no_viene_a_cuento() {
    let changes: [fn(&mut Script); 3] = [
        |script| script.change(A, |one| one.can = ALIVE),
        |script| script.gone(A),
        |script| {
            script.photo.access = Access::OtherApp;
            script.change(A, |one| one.can = Can::default());
        },
    ];
    for change in changes {
        // Al preguntar si se quita, y al enseñar lo que se perdería.
        for is_late in [false, true] {
            let mut script = Script::new(CLOSED, IDLE);
            script.choose(Act::Remove, A);
            if is_late {
                script.answer(Answer::Yes);
                script.would_lose(A, 1);
            }
            assert!(script.question().is_some());
            change(&mut script);
            assert_eq!(script.question(), None);
        }
    }
}

/// Al cerrarse sola una, sale la siguiente que todavía valga.
#[test]
fn las_que_esperan_turno_tambien_caducan() {
    let mut script = Script::new(WORKING, WORKING);
    script.photo.list.push(session(3, "/a", WORKING));
    for session in [A, B, 3] {
        script.choose(Act::Stop, session);
    }
    script.gone(B);
    assert!(script.question().unwrap().starts_with("«sesión 1»"));
    script.gone(A);
    assert!(script.question().unwrap().starts_with("«sesión 3»"));
    script.change(3, |one| one.can = STOPPED);
    assert_eq!(script.question(), None);
}

/// Si acaba de trabajar con la pregunta delante, la pregunta ya no dice que trabaja.
#[test]
fn las_palabras_siguen_a_la_sesion() {
    let calm = |one: &mut SessionInfo| {
        one.phase = IDLE;
        one.is_working = false;
    };
    let mut script = Script::new(WORKING, WORKING);
    script.choose(Act::Stop, A);
    let number = script.number();
    script.change(A, calm);
    assert_eq!(script.question().unwrap(), "¿Paro «sesión 1»?");
    assert_eq!(script.number(), number, "es la misma");
    script.answer(Answer::No);

    script.choose(Act::Archive, B);
    assert_eq!(script.words().unwrap().answers[0].1, "Parar y archivar");
    script.change(B, calm);
    let words = script.words().unwrap();
    assert_eq!(plain(&words.question), "¿Archivo «sesión 2»?");
    assert_eq!(words.answers[0].1, "Archivar");
}

#[test]
fn quitar_una_carpeta_sin_sesion() {
    let folder = worktree("menu");
    let mut script = Script::new(IDLE, IDLE);
    script.photo.leftovers = vec![
        leftover("menu", State::Ready),
        leftover("tema", State::Ready),
    ];
    let take = |mode| {
        let folder = folder.clone();
        Some(SessionCommand::RemoveLeftover { folder, mode })
    };
    script.ask.choose_folder(folder.clone(), &script.photo);
    let question = "¿Borro la carpeta «menu»? La rama se queda.";
    assert_eq!(script.question().unwrap(), question);
    assert_eq!(script.answer(Answer::Yes), take(RemoveMode::Safe));

    // Mientras se intentaba, no estaba en la lista, y la respuesta llega antes que ella.
    script.photo.leftovers.remove(0);
    script.ask.follow(&script.photo);
    let what = Removing::Leftover(folder.clone());
    let would_lose = |script: &mut Script| {
        (script.ask).would_lose(what.clone(), losses(1), &script.photo);
    };
    would_lose(&mut script);
    let question = "Esto solo está en la carpeta «menu», y se borraría:";
    assert_eq!(script.question().unwrap(), question);
    script.ask.follow(&script.photo);
    assert_eq!(script.question().unwrap(), question);
    let discard = RemoveMode::Discard(losses(1));
    assert_eq!(script.answer(Answer::Yes), take(discard));

    // Un error no dice de cuál es; con una sola en marcha, es de esa.
    script.failed(Request::RemoveLeftover, "no se pudo");
    would_lose(&mut script);
    assert_eq!(script.question(), None);
}

/// Pedida dos veces antes de que conteste nadie, se pregunta una.
#[test]
fn una_carpeta_que_se_quita_dos_veces_se_pregunta_una() {
    let mut script = Script::new(IDLE, IDLE);
    script.photo.leftovers = vec![leftover("menu", State::Ready)];
    for _ in 0..2 {
        script.ask.choose_folder(worktree("menu"), &script.photo);
        script.answer(Answer::Yes);
    }
    let what = || Removing::Leftover(worktree("menu"));
    script.ask.would_lose(what(), losses(1), &script.photo);
    assert_eq!(script.answer(Answer::No), None);
    script.ask.would_lose(what(), losses(1), &script.photo);
    assert_eq!(script.question(), None);
}

/// Antes de contestar que sí, la carpeta puede haberla quitado otro.
#[test]
fn la_pregunta_de_una_carpeta_se_cierra_si_ya_no_esta() {
    let mut script = Script::new(IDLE, IDLE);
    script.photo.leftovers = vec![leftover("menu", State::Ready)];
    script.ask.choose_folder(worktree("menu"), &script.photo);
    assert!(script.question().is_some());
    script.photo.leftovers.clear();
    script.ask.follow(&script.photo);
    assert_eq!(script.question(), None);
}

#[test]
fn el_menu_ofrece_lo_que_se_puede_y_en_orden() {
    let labels = |can| Act::of(can).map(Act::label).collect::<Vec<_>>();
    assert_eq!(labels(ALIVE), ["Parar", "Archivar"]);
    assert_eq!(labels(STOPPED), ["Reanudar", "Archivar", "Quitar…"]);
    assert_eq!(labels(Can::default()), [""; 0]);
}

/// Lo que oye quien no la ve lleva también lo que se perdería.
#[test]
fn una_pregunta_se_oye_entera() {
    let mut script = Script::new(CLOSED, IDLE);
    script.choose(Act::Remove, A);
    script.answer(Answer::Yes);
    script.would_lose(A, 2);
    let expected = "Esto solo está en la carpeta de «sesión 1», y se borraría: «0.txt», que git no \
                    conoce. «1.txt», que git no conoce";
    assert_eq!(plain(&script.words().unwrap().aloud()), expected);
}
