//! Lo que el programa ha contado de su estado (OSC 7501) y nadie ha leído todavía.
//!
//! Un programa lleva varios registros y va diciendo en qué está cada uno. **Quien lo lee
//! tarde tiene que acabar sabiendo lo mismo que quien lo leyó todo**, y con lo último de
//! cada registro no basta: un borrado se lleva también los que cuelgan de él, y que algo
//! haya terminado hay que saberlo aunque después diga que está en reposo.
//!
//! Por eso se guardan todos los cambios. Lo que solo repite, como un porcentaje que
//! avanza, no lo es: sustituye a lo de antes, en su sitio. Y cuando hay más de
//! [`MAX_STATUSES`], [`make_room`] quita primero lo que ya no cambia lo que se acaba
//! sabiendo.

use std::collections::HashSet;
use std::mem;

use tg_vt::{ProgramState, ProgramStatus, TermEvent};

/// Cuántos informes de estado se guardan como mucho para quien no los lee.
///
/// Son el doble de los registros que puede haber a la vez: al llenarse quedan uno de cada
/// uno y alguno más de la raíz, y hay sitio para casi otros tantos antes de repetirlo.
pub(crate) const MAX_STATUSES: usize = 2 * MAX_RECORDS;

/// Cuántos registros puede tener un programa, contando la raíz y los que ya acabaron y no
/// se han borrado. Es el tope de la especificación, y el de quien los lee.
///
/// Al pasarse, él se olvida del que hace más que no cuenta nada, y aquí se pierde el que
/// hace más que no **cambia**: como lo que repite no se mueve de su sitio, uno que diga cada
/// poco que sigue trabajando se puede perder antes que otro que ya acabó.
const MAX_RECORDS: usize = 256;

/// Qué sabe ya quien va a leer lo que se junta.
#[derive(Clone, Copy)]
pub(crate) enum Reader<'a> {
    /// Nada: es para quien se enganche después.
    New,
    /// Lo que haya leído antes, y aquí no se sabe cuánto es. Dentro va lo que recibiría
    /// uno nuevo en este momento, para dárselo si lo suyo no cabe.
    Behind(&'a [TermEvent]),
}

/// Añade un informe a lo que falta por leer. Quien acabe de añadir llama a
/// [`make_room`].
pub(crate) fn add(events: &mut Vec<TermEvent>, new: ProgramStatus) {
    // Lo último que se dijo de ese registro, aunque fuera borrarlo con otro.
    let last = events.iter_mut().rev().find_map(|event| match event {
        TermEvent::ProgramStatus(old) if concerns(old, &new) => Some(old),
        _ => None,
    });
    match last {
        Some(old) if (&old.id, old.state) == (&new.id, new.state) => *old = new,
        _ => events.push(TermEvent::ProgramStatus(new)),
    }
}

/// Si hay más de [`MAX_STATUSES`] informes, quita los que sobran.
///
/// Los de antes del último turno se quedan en cómo estaba cada registro, y con eso se
/// acaba sabiendo lo mismo. Si no basta, porque en un solo turno ha habido cientos de
/// cambios, lo mismo con todos, y de la raíz algo más ([`Turn`]). Entonces **se sabe
/// siempre qué trabaja y qué espera**; y de lo que haya contado la raíz, si el agente ha
/// llegado a trabajar, si hay algo que revisar y si dijo que acabó con un error. Lo que se
/// puede olvidar es:
///
/// - que acabó un hijo, y si fue con un error;
/// - lo que hicieran los hijos mientras la raíz no contaba nada, porque no lo hace nunca o
///   porque lo acababa de borrar todo: ahí el turno lo llevan ellos;
/// - que algo ya se había visto, y sale otra vez.
pub(crate) fn make_room(events: &mut Vec<TermEvent>, reader: Reader<'_>) {
    shrink(events, reader, MAX_STATUSES);
}

/// Lo que hace [`make_room`], con otro tope.
fn shrink(events: &mut Vec<TermEvent>, reader: Reader<'_>, limit: usize) {
    let fit = |events: &[TermEvent]| events.iter().filter_map(status).count() <= limit;
    if fit(events) {
        return;
    }
    let this_turn = events.split_off(last_turn(events).from);
    condense(events, reader, &[]);
    events.extend(this_turn);
    if fit(events) {
        return;
    }
    let mut now: Vec<_> = match reader {
        Reader::New => mem::take(events),
        // Lo que él sabe y ya no es verdad no se le puede ir borrando de uno en uno:
        // puede haber más borrados que sitio. Empieza de cero.
        Reader::Behind(now) => {
            events.retain(|event| status(event).is_none());
            events.push(TermEvent::ProgramStatus(ProgramStatus {
                state: ProgramState::Clear,
                kind: None,
                progress: None,
                id: String::new(),
                app: String::new(),
                title: String::new(),
                message: String::new(),
            }));
            let statuses = now.iter().filter(|event| status(event).is_some());
            statuses.cloned().collect()
        }
    };
    // Al que empieza de cero le puede caber entero lo de uno nuevo, y entonces no pierde
    // nada: que no le quepa lo suyo no quiere decir que haya un turno largo, porque a él
    // le hacen falta también los borrados de los anteriores.
    if matches!(reader, Reader::New) || now.len() >= limit {
        let kept = last_turn(&now).milestones();
        condense(&mut now, Reader::New, &kept);
    }
    events.append(&mut now);
}

fn status(event: &TermEvent) -> Option<&ProgramStatus> {
    match event {
        TermEvent::ProgramStatus(status) => Some(status),
        _ => None,
    }
}

/// `id` y todos los registros de los que cuelga, menos la raíz.
fn with_parents(id: &str) -> impl Iterator<Item = &str> {
    let parents = id.match_indices('/').map(|(at, _)| &id[..at]);
    parents.chain([id])
}

/// Si `clear` borra el registro `id`.
// Integradas, esta y la siguiente: cada informe se compara con todos los que hay, y sin
// esto un trozo de salida lleno de informes cuesta más del doble, medido en release.
#[inline]
fn clears(clear: &ProgramStatus, id: &str) -> bool {
    clear.state == ProgramState::Clear
        && (clear.id.is_empty() || with_parents(id).any(|above| above == clear.id))
}

/// Si los dos hablan de un mismo registro, aunque uno sea para borrarlo.
#[inline]
fn concerns(one: &ProgramStatus, other: &ProgramStatus) -> bool {
    one.id == other.id || clears(one, &other.id) || clears(other, &one.id)
}

/// El último turno de la raíz. De uno que no cabe entero hay que guardar, además de lo
/// último de cada registro, los informes de la raíz que se apuntan aquí.
#[derive(Default)]
struct Turn {
    /// Cuándo se paró la raíz, o lo borró todo, por última vez antes de empezarlo. Al
    /// empezar deja de contar lo que quedara por ver, así que de lo de antes de pararse
    /// basta con cómo estaba cada registro. Es 0 si no consta que se parara.
    from: usize,
    /// Algo que dijera antes que los hijos que siguen ahí. Mientras ella no cuenta nada, el
    /// turno lo llevan ellos, y parecería que el agente ha trabajado.
    first: Option<usize>,
    /// Que el agente ha trabajado: el primer «trabajando» o, si no lo dijo, el primer
    /// «terminado».
    start: Option<usize>,
    /// Que hay algo que revisar: la última vez que dijo que había acabado, bien o con un
    /// error, o, si no lo dijo, cuándo se quedó en reposo.
    end: Option<usize>,
    /// El último borrado de todo.
    clear: Option<usize>,
}

impl Turn {
    fn milestones(&self) -> [Option<usize>; 4] {
        [self.first, self.start, self.end, self.clear]
    }
}

fn last_turn(events: &[TermEvent]) -> Turn {
    let mut turn = Turn::default();
    let mut stop = 0;
    let mut is_open = false;
    for (at, event) in events.iter().enumerate() {
        let Some(root) = status(event).filter(|status| status.id.is_empty()) else {
            continue;
        };
        match root.state {
            ProgramState::Working if is_open => {}
            ProgramState::Working => {
                is_open = true;
                turn = Turn {
                    from: stop,
                    first: turn.first.map(|first| first.max(stop)),
                    start: Some(at),
                    ..Turn::default()
                };
            }
            // Esperar al usuario no es pararse.
            ProgramState::Blocked => {}
            // Ni borrarlo todo es acabar. Lo siguiente que diga vuelve a ser lo primero.
            ProgramState::Clear => {
                (turn.first, turn.clear) = (None, Some(at));
                (is_open, stop) = (false, at);
                continue;
            }
            state => {
                if state != ProgramState::Idle || is_open {
                    turn.end = Some(at);
                }
                if state == ProgramState::Done {
                    turn.start.get_or_insert(at);
                }
                (is_open, stop) = (false, at);
            }
        }
        turn.first.get_or_insert(at);
    }
    turn
}

/// Deja de cada registro solo lo último que dijo, y nada de los que ya no están. Se quedan
/// también los informes que estén en los sitios de `kept`.
///
/// Los borrados hacen falta para quien pudiera conocer esos registros, y para uno nuevo
/// no.
fn condense(events: &mut Vec<TermEvent>, reader: Reader<'_>, kept: &[Option<usize>]) {
    let mut told = HashSet::new();
    let mut cleared = HashSet::new();
    let mut children = 0;
    let mut left = Vec::with_capacity(events.len());
    // Del último al primero: lo primero que se ve de cada uno es lo que vale.
    for (at, event) in mem::take(events).into_iter().enumerate().rev() {
        let is_needed = match status(&event) {
            None => true,
            Some(ProgramStatus { id, .. })
                if cleared.contains("") || with_parents(id).any(|id| cleared.contains(id)) =>
            {
                false
            }
            Some(status) if status.state == ProgramState::Clear => {
                cleared.insert(status.id.clone());
                matches!(reader, Reader::Behind(_))
            }
            Some(status) if !told.insert(status.id.clone()) => false,
            Some(status) => {
                children += usize::from(!status.id.is_empty());
                status.id.is_empty() || children < MAX_RECORDS
            }
        };
        if is_needed || kept.contains(&Some(at)) {
            left.push(event);
        }
    }
    left.reverse();
    *events = left;
}

#[cfg(test)]
mod tests {
    use tg_agent::StatusTracker;
    use tg_testkit::Rng;
    use tg_types::{SessionState, WaitReason};
    use tg_vt::StatusKind;

    use super::*;
    use crate::TermUpdate;
    use crate::update::MAX_EVENTS;
    use ProgramState::{Blocked, Clear, Done, Error, Idle, Working};

    const ROOT: &str = "";

    fn says(state: ProgramState, id: &str) -> ProgramStatus {
        ProgramStatus {
            state,
            kind: None,
            progress: None,
            id: id.to_owned(),
            app: "agente".to_owned(),
            title: String::new(),
            message: String::new(),
        }
    }

    /// De qué registro habla cada informe, y qué dice.
    fn told(events: &[TermEvent]) -> Vec<(&str, ProgramState)> {
        let statuses = events.iter().filter_map(status);
        statuses.map(|one| (one.id.as_str(), one.state)).collect()
    }

    /// Todo lo que se le puede preguntar a [`StatusTracker`].
    fn known(tracker: &StatusTracker) -> (SessionState, bool, Option<bool>) {
        let working = tracker.is_anything_working();
        (tracker.state(), working, tracker.has_worked())
    }

    fn read(tracker: &mut StatusTracker, events: &[TermEvent]) {
        for status in events.iter().filter_map(status) {
            tracker.report(status);
        }
    }

    /// Uno que lee a su ritmo, y lo que sabría si lo hubiera leído todo en el momento.
    struct Watcher {
        pending: Vec<TermEvent>,
        late: StatusTracker,
        prompt: StatusTracker,
    }

    impl Watcher {
        /// Lee lo que le falta, y da lo que sabe y lo que tendría que saber.
        fn read(&mut self) -> [(SessionState, bool, Option<bool>); 2] {
            let both = self.would_know();
            read(&mut self.late, &mem::take(&mut self.pending));
            both
        }

        /// Lo que sabría si leyera ahora, sin leerlo, y lo que tendría que saber.
        fn would_know(&self) -> [(SessionState, bool, Option<bool>); 2] {
            let mut late = self.late.clone();
            read(&mut late, &self.pending);
            [&late, &self.prompt].map(known)
        }
    }

    /// Lo que hace el actor con lo que cuenta un programa, sin terminal.
    struct Terminal {
        limit: usize,
        waiting: Vec<TermEvent>,
        /// Lo que sabe quien lo ha leído todo desde que se abrió.
        all: StatusTracker,
        watchers: Vec<Watcher>,
    }

    impl Terminal {
        fn new(limit: usize) -> Self {
            Self {
                limit,
                waiting: Vec::new(),
                all: StatusTracker::new(),
                watchers: Vec::new(),
            }
        }

        fn attach(&mut self) {
            self.watchers.push(Watcher {
                pending: self.waiting.clone(),
                late: StatusTracker::new(),
                prompt: self.all.clone(),
            });
        }

        /// El programa cuenta todo eso de una vez.
        fn write(&mut self, reports: &[ProgramStatus]) {
            for report in reports {
                self.all.report(report);
                add(&mut self.waiting, report.clone());
            }
            shrink(&mut self.waiting, Reader::New, self.limit);
            assert!(self.waiting.len() <= self.limit);
            for watcher in &mut self.watchers {
                for report in reports {
                    watcher.prompt.report(report);
                    add(&mut watcher.pending, report.clone());
                }
                let reader = Reader::Behind(&self.waiting);
                shrink(&mut watcher.pending, reader, self.limit);
                assert!(watcher.pending.len() <= self.limit);
            }
        }

        /// Cuenta más cosas de las que caben. Ni trabajan ni acaban: no pueden tapar lo
        /// que se mira.
        fn overflow(&mut self) {
            for number in 0..=self.limit {
                let child = number.to_string();
                self.write(&[says(Blocked, &child), says(Clear, &child)]);
            }
        }

        /// Lo que sabe uno que llega ahora, y lo que tendría que saber.
        fn newcomer(&self) -> [(SessionState, bool, Option<bool>); 2] {
            let mut tracker = StatusTracker::new();
            read(&mut tracker, &self.waiting);
            [&tracker, &self.all].map(known)
        }
    }

    #[track_caller]
    fn check([late, prompt]: [(SessionState, bool, Option<bool>); 2], at: &str) {
        assert_eq!(late, prompt, "{at}");
    }

    fn pick<T: Copy>(rng: &mut Rng, items: &[T]) -> T {
        items[usize::try_from(rng.below(items.len() as u64)).unwrap()]
    }

    fn random_report(rng: &mut Rng, id: &str) -> ProgramStatus {
        const STATES: [ProgramState; 9] = [
            Working, Working, Working, Idle, Blocked, Done, Done, Error, Clear,
        ];
        const KINDS: [Option<StatusKind>; 3] = [
            None,
            Some(StatusKind::Permission),
            Some(StatusKind::Question),
        ];
        let state = pick(rng, &STATES);
        ProgramStatus {
            kind: pick(rng, &KINDS).filter(|_| state == Blocked),
            ..says(state, id)
        }
    }

    /// Informes al azar, leídos de golpe, a trozos y uno a uno. A quien los lee tarde le
    /// tiene que salir **todo** igual: el estado, con si acabó con un error; si algo
    /// trabaja; y si el agente ha llegado a trabajar. También a quien llega después, y
    /// con lo que siga pasando desde ahí.
    ///
    /// El tope es pequeño, para que haya que hacer sitio a menudo, y cada pocos informes
    /// empieza un turno, para que el último quepa siempre. Las semillas son las de
    /// siempre, y el mensaje de un fallo dice cuál es.
    #[test]
    fn quien_lee_tarde_acaba_sabiendo_lo_mismo() {
        // «ab» no cuelga de «a», aunque empiece igual.
        const IDS: [&str; 10] = [ROOT, ROOT, ROOT, "a", "a/x", "a/x/1", "a/y", "ab", "b", "c"];
        for seed in 0..600 {
            let mut rng = Rng::new(seed);
            let mut terminal = Terminal::new(64);
            // Unas veces hablan todos, y otras hay pocos registros o solo hijos.
            let from = usize::try_from(rng.below(4)).unwrap();
            let ids = &IDS[from..pick(&mut rng, &[4, 5, IDS.len()])];
            let speaks = |id| ids.contains(&id);
            let steps = if speaks(ROOT) { 300 } else { 20 };
            for step in 0..steps {
                let mut reports = Vec::new();
                for _ in 0..=rng.below(3) {
                    let id = pick(&mut rng, ids);
                    reports.push(random_report(&mut rng, id));
                }
                if step % 8 == 7 && speaks(ROOT) {
                    reports.push(says(pick(&mut rng, &[Idle, Done, Error, Clear]), ROOT));
                    if rng.below(3) == 0 {
                        let id = pick(&mut rng, ids);
                        reports.push(random_report(&mut rng, id));
                    }
                    reports.push(says(Working, ROOT));
                }
                terminal.write(&reports);
                let at = format!("semilla {seed}, paso {step}");
                check(terminal.newcomer(), &at);
                if terminal.watchers.len() < 4 && rng.below(5) == 0 {
                    terminal.attach();
                }
                for (number, watcher) in terminal.watchers.iter_mut().enumerate() {
                    // El primero no se deja nada; de los demás, cada uno tarda más, y el
                    // último no lee hasta el final.
                    let reads = match number {
                        0 => true,
                        3 => step + 1 == steps,
                        _ => rng.below(20 * number as u64) == 0,
                    };
                    if !reads {
                        continue;
                    }
                    check(watcher.read(), &format!("{at}, el {number}"));
                    // Lo que hace el usuario cambia lo que cuenta lo siguiente.
                    let action = rng.below(6);
                    for tracker in [&mut watcher.late, &mut watcher.prompt] {
                        match action {
                            0 => tracker.mark_seen(),
                            1 => tracker.set_watched(true),
                            2 => tracker.set_watched(false),
                            _ => {}
                        }
                    }
                }
            }
        }
    }

    /// Un agente que en un solo turno lanza miles de cosas y las va borrando, de una en
    /// una o por grupos. No cabe todo, y aun así no se pierde qué trabaja, qué espera ni
    /// que el agente ha trabajado.
    #[test]
    fn si_un_turno_no_cabe_se_sabe_como_esta_cada_registro() {
        for seed in 0..3 {
            let mut rng = Rng::new(seed);
            let mut terminal = Terminal::new(MAX_STATUSES);
            terminal.write(&[says(Working, ROOT)]);
            // El que nunca lee, el que lee a veces y, al final, el que llega.
            terminal.attach();
            terminal.attach();
            let mut alive = Vec::new();
            for number in 0..4 * MAX_STATUSES {
                let new = format!("{}/{number}", rng.below(20));
                let mut reports = vec![says(Working, &new)];
                alive.push(new);
                // No hay nunca tantos a la vez como para que se olvide alguno.
                while alive.len() > 50 || rng.below(3) == 0 && !alive.is_empty() {
                    let id = &alive[usize::try_from(rng.below(alive.len() as u64)).unwrap()];
                    let mut report = random_report(&mut rng, id);
                    if report.state == Clear {
                        if rng.below(8) == 0 {
                            report.id.truncate(id.find('/').unwrap());
                        }
                        alive.retain(|id| !clears(&report, id));
                    }
                    reports.push(report);
                }
                if rng.below(20) == 0 {
                    reports.push(says(pick(&mut rng, &[Blocked, Working]), ROOT));
                }
                terminal.write(&reports);
                if rng.below(900) == 0 {
                    terminal.watchers[1].read();
                }
            }
            terminal.attach();
            for watcher in &mut terminal.watchers {
                check(watcher.read(), &format!("semilla {seed}"));
            }
            // Y cuando se para, solo puede faltar si algo falló.
            let mut last: Vec<_> = alive.iter().map(|id| says(Clear, id)).collect();
            last.push(says(Idle, ROOT));
            terminal.write(&last);
            for watcher in &mut terminal.watchers {
                let [(state, working, worked), _] = watcher.read();
                assert!(matches!(state, SessionState::ReadyForReview { .. }));
                assert_eq!((working, worked), (false, Some(true)), "semilla {seed}");
            }
        }
    }

    /// Lo que queda del principio de un turno que no cabe.
    #[test]
    fn de_un_turno_que_no_cabe_se_sabe_que_trabajo_y_que_fallo_lo_que_sigue_ahi() {
        let mut terminal = Terminal::new(MAX_STATUSES);
        terminal.write(&[
            // Un turno que se borró entero no es este.
            says(Working, ROOT),
            says(Clear, ROOT),
            says(Blocked, ROOT),
            says(Working, ROOT),
            says(Error, "a"),
            says(Blocked, ROOT),
            says(Working, ROOT),
            says(Blocked, ROOT),
        ]);
        terminal.overflow();
        // Lo primero que dijo tras el borrado, su «trabajando» y lo último de cada uno.
        assert_eq!(
            told(&terminal.waiting)[..4],
            [
                (ROOT, Blocked),
                (ROOT, Working),
                ("a", Error),
                (ROOT, Blocked)
            ]
        );
        let waits = SessionState::NeedsAnswer { reason: None };
        assert_eq!(terminal.newcomer(), [(waits, false, Some(true)); 2]);
        terminal.write(&[says(Idle, ROOT)]);
        let failed = SessionState::ReadyForReview { failed: true };
        assert_eq!(terminal.newcomer(), [(failed, false, Some(true)); 2]);
    }

    /// Una raíz que se para, lo borra todo y ya no vuelve a trabajar, con cientos de cambios
    /// detrás. Aunque lo que dijo antes se borrara, sigue siendo verdad que trabajó y que
    /// hay algo que revisar.
    #[test]
    fn un_borrado_de_todo_no_se_lleva_que_trabajo_ni_que_hay_algo_que_revisar() {
        let ready = |failed| SessionState::ReadyForReview { failed };
        let stories: [(&[ProgramState], SessionState, bool); 9] = [
            (&[Working, Idle, Clear, Idle], ready(false), true),
            (&[Working, Error, Clear, Idle], ready(true), true),
            (&[Working, Done, Idle, Clear], ready(false), true),
            // Sin haber dicho que trabajaba.
            (&[Done, Clear, Error, Clear, Idle], ready(true), true),
            (&[Error, Clear, Idle], ready(true), false),
            // Borrarlo todo no es acabar.
            (&[Working, Clear, Idle], SessionState::Idle, true),
            (&[Working, Clear], SessionState::Unknown, true),
            (&[Idle, Clear], SessionState::Unknown, false),
            // Se paró, y espera otra cosa.
            (&[Working, Idle, Blocked, Idle], ready(false), true),
        ];
        for (story, state, worked) in stories {
            let mut terminal = Terminal::new(MAX_STATUSES);
            terminal.attach();
            terminal.attach();
            for (at, &state) in story.iter().enumerate() {
                terminal.write(&[says(state, ROOT)]);
                if at == 0 {
                    terminal.watchers[0].read();
                }
            }
            terminal.overflow();
            let expected = [(state, false, Some(worked)); 2];
            assert_eq!(terminal.newcomer(), expected, "{story:?}");
            for watcher in &mut terminal.watchers {
                assert_eq!(watcher.read(), expected, "{story:?}");
            }
        }
    }

    /// Lo que acabó antes de empezar el turno ya no cuenta, y al resumirlo tampoco.
    #[test]
    fn de_un_turno_que_no_cabe_no_sale_lo_que_acabo_antes() {
        let before = [
            [says(Working, ROOT), says(Done, "a"), says(Idle, ROOT)],
            [says(Blocked, ROOT), says(Working, "a"), says(Done, "b")],
        ];
        for story in before {
            let mut terminal = Terminal::new(MAX_STATUSES);
            terminal.write(&story);
            terminal.write(&[says(Working, ROOT)]);
            terminal.overflow();
            terminal.write(&[says(Clear, ROOT)]);
            let expected = [(SessionState::Unknown, false, Some(true)); 2];
            assert_eq!(terminal.newcomer(), expected, "{story:?}");
        }
    }

    /// Turnos que no caben, al azar, de un agente que siempre cuenta algo de la raíz. Lo
    /// único que se puede olvidar es que un hijo acabó, bien o con un error: si no lo dice
    /// ninguno, sale **todo** igual. No se repite ningún identificador, que es lo que más
    /// ocupa.
    #[test]
    fn de_un_turno_que_no_cabe_solo_se_olvida_que_acabo_un_hijo() {
        const ROOT_STATES: [ProgramState; 8] =
            [Working, Idle, Idle, Blocked, Blocked, Done, Error, Clear];
        for seed in 0..200 {
            let mut rng = Rng::new(seed);
            let children_end = seed % 2 == 0;
            let check = |[mut late, prompt]: [(SessionState, bool, Option<bool>); 2], at: &str| {
                use SessionState::{Idle, ReadyForReview, Unknown};
                let ready = |failed| ReadyForReview { failed };
                if children_end
                    && (matches!(late.0, Idle | Unknown)
                        && matches!(prompt.0, ReadyForReview { .. })
                        || late.0 == ready(false) && prompt.0 == ready(true))
                {
                    late.0 = prompt.0;
                }
                check([late, prompt], at);
            };
            let mut terminal = Terminal::new(40);
            let mut alive: Vec<String> = Vec::new();
            // Cada cuánto cambia la raíz: con mucho, los turnos son larguísimos.
            let calm = pick(&mut rng, &[4, 30, 100]);
            for step in 0..300 {
                let mut reports = Vec::new();
                if step == 0 || rng.below(calm) == 0 {
                    let mut state = pick(&mut rng, &ROOT_STATES);
                    if state == Clear {
                        reports.push(says(Clear, ROOT));
                        alive.clear();
                        state = pick(&mut rng, &ROOT_STATES[1..7]);
                    }
                    reports.push(says(state, ROOT));
                }
                let id = if alive.is_empty() || alive.len() < 12 && rng.below(3) == 0 {
                    let above = ["", "a/", "b/", "a/x/"];
                    alive.push(format!("{}{step}", pick(&mut rng, &above)));
                    alive.last().unwrap()
                } else {
                    &alive[usize::try_from(rng.below(alive.len() as u64)).unwrap()]
                };
                let mut report = random_report(&mut rng, id);
                if matches!(report.state, Done | Error) && !children_end {
                    report.state = Idle;
                }
                if report.state == Clear {
                    if rng.below(4) == 0 {
                        report.id.truncate(id.find('/').unwrap_or(id.len()));
                    }
                    alive.retain(|id| !clears(&report, id));
                }
                reports.push(report);
                terminal.write(&reports);
                let at = format!("semilla {seed}, paso {step}");
                check(terminal.newcomer(), &at);
                if terminal.watchers.len() < 3 && rng.below(20) == 0 {
                    terminal.attach();
                }
                for (number, watcher) in terminal.watchers.iter_mut().enumerate() {
                    let at = format!("{at}, el {number}");
                    check(watcher.would_know(), &at);
                    if rng.below(60 * number as u64 + 10) == 0 {
                        watcher.read();
                    }
                }
            }
        }
    }

    /// Al que no le cabe lo suyo se le da un borrado de todo y lo que recibiría uno nuevo:
    /// entero si le cabe y, si no, sin los borrados, que ocupan y no le hacen falta.
    #[test]
    fn el_que_empieza_de_cero_recibe_lo_mismo_que_uno_nuevo() {
        let mut terminal = Terminal::new(8);
        terminal.write(&["", "a", "b", "c", "d"].map(|id| says(Working, id)));
        terminal.attach();
        terminal.watchers[0].read();
        let alive = ["", "a", "b", "c", "d"].map(|id| (id, Working));
        let mut times = [0, 0];
        for number in 0..100 {
            let new = (number / 2).to_string();
            terminal.write(&[says([Working, Clear][number % 2], &new)]);
            let now = told(&terminal.waiting);
            let pending = told(&terminal.watchers[0].pending);
            if pending[0] != (ROOT, Clear) {
                continue;
            }
            let fits = now.len() < terminal.limit;
            if fits {
                assert_eq!(pending[1..], now);
            } else {
                // Lo nuevo sigue ahí si no se acaba de borrar.
                assert_eq!(pending[1..6], alive);
                assert_eq!(pending[6..], [(&*new, Working)][number % 2..]);
            }
            times[usize::from(fits)] += 1;
            check(terminal.watchers[0].read(), "al empezar de cero");
            // Para que la próxima vez le pille en otro momento.
            if number % 3 == 0 {
                terminal.write(&[says(Blocked, "a"), says(Working, "a")]);
            }
        }
        assert!(times.iter().all(|&times| times > 0), "{times:?}");
    }

    /// Más registros a la vez de los que admite la especificación. Se olvidan los que
    /// hace más que no cuentan nada, y la raíz no.
    #[test]
    fn de_demasiados_registros_quedan_la_raiz_y_los_ultimos() {
        let mut terminal = Terminal::new(MAX_STATUSES);
        terminal.attach();
        let mut reports = vec![says(Working, ROOT)];
        reports.extend((0..MAX_STATUSES).map(|number| says(Working, &number.to_string())));
        terminal.write(&reports);
        let last: Vec<_> = (MAX_STATUSES + 1 - MAX_RECORDS..MAX_STATUSES)
            .map(|number| number.to_string())
            .collect();
        let last = last.iter().map(|id| (id.as_str(), Working));
        let expected: Vec<_> = [(ROOT, Working)].into_iter().chain(last).collect();
        assert_eq!(expected.len(), StatusTracker::MAX_RECORDS);
        assert_eq!(told(&terminal.waiting), expected);
        let pending = told(&terminal.watchers[0].pending);
        assert_eq!((pending[0], &pending[1..]), ((ROOT, Clear), &expected[..]));
    }

    /// Lo que solo repite no ocupa más por mucho que se repita, y vale lo último.
    #[test]
    fn repetir_lo_mismo_no_ocupa_mas() {
        let mut terminal = Terminal::new(MAX_STATUSES);
        for progress in 0..=100 {
            let report = |id| ProgramStatus {
                progress: Some(progress),
                ..says(Working, id)
            };
            // Borrar otro con un nombre parecido no tiene nada que ver.
            terminal.write(&[report("ab"), says(Clear, "a"), report("b")]);
        }
        let expected = [("ab", Working), ("a", Clear), ("b", Working)];
        assert_eq!(told(&terminal.waiting), expected);
        let progress = |at: usize| status(&terminal.waiting[at]).unwrap().progress;
        assert_eq!([progress(0), progress(2)], [Some(100); 2]);
        // Tampoco esperar por otra cosa.
        for kind in [StatusKind::Permission, StatusKind::Question] {
            terminal.write(&[ProgramStatus {
                kind: Some(kind),
                ..says(Blocked, "b")
            }]);
        }
        assert_eq!(terminal.waiting.len(), 4);
        let reason = Some(WaitReason::Question);
        let waits = SessionState::NeedsAnswer { reason };
        assert_eq!(terminal.newcomer(), [(waits, true, Some(true)); 2]);
    }

    /// Un agente que lleva muchos turnos. Lo que sobra es siempre de los anteriores, así
    /// que quien llega sabe todo lo del último, y a quien lleva mucho sin leer tampoco le
    /// falta nada.
    #[test]
    fn de_los_turnos_anteriores_basta_con_como_estaba_cada_registro() {
        // Con unos pocos nombres, y con uno nuevo en cada turno: entonces al lento no le
        // caben ni los borrados.
        for names in [7, usize::MAX] {
            let mut terminal = Terminal::new(MAX_STATUSES);
            terminal.attach();
            for turn in 0..1000 {
                let child = format!("tarea-{}", turn % names);
                terminal.write(&[
                    says(Working, ROOT),
                    says(Working, &child),
                    says(Error, &child),
                    says(Clear, &child),
                    says(Working, "siempre"),
                    says(Idle, ROOT),
                ]);
                let failed = SessionState::ReadyForReview { failed: true };
                let expected = [(failed, true, Some(true)); 2];
                assert_eq!(terminal.newcomer(), expected, "{turn}");
                assert_eq!(terminal.watchers[0].would_know(), expected, "{turn}");
            }
            // Solo si no le cabe se le da lo de uno nuevo, que empieza borrándolo todo.
            let is_given_all = told(&terminal.watchers[0].pending).contains(&(ROOT, Clear));
            assert_eq!(is_given_all, names > MAX_STATUSES);
        }
    }

    /// Al hacer sitio a los informes no se tira nada más, ni al que llega ni al que se le
    /// da lo de uno nuevo: no constaría en `lost_events`.
    #[test]
    fn al_resumir_los_informes_lo_demas_se_queda() {
        let others = [
            TermEvent::Cwd("file://yo/a".to_owned()),
            TermEvent::Notification {
                title: String::new(),
                body: "aviso".to_owned(),
            },
            TermEvent::Bell,
        ];
        let mut waiting = TermUpdate::default();
        let mut pending = TermUpdate::default();
        let mut write = |events: Vec<TermEvent>| {
            waiting.add_events(events.iter().cloned(), Reader::New);
            pending.add_events(events, Reader::Behind(&waiting.events));
        };
        // Unos quedan en un turno anterior, y otros en el último.
        write(others[..2].to_vec());
        for state in [Working, Idle, Working] {
            write(vec![TermEvent::ProgramStatus(says(state, ROOT))]);
        }
        write(others[2..].to_vec());
        for number in 0..2 * MAX_STATUSES {
            let child = number.to_string();
            let reports = [says(Working, &child), says(Clear, &child)];
            write(reports.map(TermEvent::ProgramStatus).to_vec());
        }
        assert_eq!(told(&pending.events)[0], (ROOT, Clear));
        for update in [waiting, pending] {
            let is_other = |event: &&TermEvent| status(event).is_none();
            let kept: Vec<_> = update.events.iter().filter(is_other).cloned().collect();
            assert_eq!((kept.as_slice(), update.lost_events), (&others[..], 0));
            // Y sí que ha habido que hacer sitio.
            assert!(told(&update.events).len() <= MAX_STATUSES);
        }
    }

    /// Lo que cuenta el programa de su estado y los avisos no se quitan el sitio.
    #[test]
    fn un_aviso_no_echa_a_un_informe_ni_al_reves() {
        let notice = |number: usize| TermEvent::Notification {
            title: String::new(),
            body: number.to_string(),
        };
        let mut update = TermUpdate::default();
        let mut events = vec![TermEvent::ProgramStatus(says(Working, "a"))];
        events.extend((0..2 * MAX_EVENTS).map(notice));
        events.push(TermEvent::ProgramStatus(says(Blocked, ROOT)));
        update.add_events(events, Reader::New);
        let more = (0..MAX_STATUSES - 2).map(|number| says(Working, &number.to_string()));
        update.add_events(more.map(TermEvent::ProgramStatus), Reader::New);
        let told = told(&update.events);
        assert_eq!(told[..2], [("a", Working), (ROOT, Blocked)]);
        assert_eq!(told.len(), MAX_STATUSES);
        assert_eq!(update.events.len(), MAX_STATUSES + MAX_EVENTS);
        assert_eq!(update.lost_events as usize, MAX_EVENTS);
    }
}
