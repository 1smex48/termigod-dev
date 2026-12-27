//! Lo que cuenta un agente con OSC 7501, según llega, y al lado lo que enseñaría la barra
//! de sesiones.
//!
//! De un informe solo salen de aquí su estado, qué espera y cuándo llegó. Lo demás que
//! lleva, que son el título, el mensaje, el nombre del programa y su identificador, lo
//! escribe el agente y no se enseña: de quién es se dice con un número.

use std::fmt;
use std::io::{self, Write};
use std::time::{Duration, Instant};

use tg_agent::{ProcessExit, StatusTracker};
use tg_term::ProgramExit;
use tg_types::{SessionState, WaitReason};
use tg_vt::{ProgramState, ProgramStatus, StatusKind};

/// Los informes de un arranque. Los escribe en cuanto llegan: si algo se rompe a la mitad,
/// lo de antes ya está dicho.
pub struct Journal<'a> {
    out: Box<dyn Write + 'a>,
    /// Desde cuándo se cuenta el tiempo.
    since: Instant,
    /// Si no se ha escrito ninguna línea desde el último título.
    is_section_empty: bool,
    tracker: StatusTracker,
    records: Vec<Record>,
    changed: Instant,
    /// Cuándo dijo la raíz que había terminado, si no ha dicho otra cosa.
    done: Option<Instant>,
    rested: Option<Duration>,
    reports: usize,
}

/// Lo último que ha dicho un registro. Su sitio en la lista es el número con el que se dice.
struct Record {
    id: String,
    said: (ProgramState, Option<StatusKind>),
}

impl<'a> Journal<'a> {
    /// Lo escribe en `out`.
    pub fn new(out: impl Write + 'a, now: Instant) -> Self {
        Self {
            out: Box::new(out),
            since: now,
            is_section_empty: false,
            tracker: StatusTracker::new(),
            records: Vec::new(),
            changed: now,
            done: None,
            rested: None,
            reports: 0,
        }
    }

    /// No escribe nada.
    pub fn silent(now: Instant) -> Self {
        Self::new(io::sink(), now)
    }

    /// Escribe un título, y desde aquí el tiempo cuenta desde `now`.
    pub fn section(&mut self, title: impl fmt::Display, now: Instant) {
        self.end_section();
        self.write(title);
        self.since = now;
        self.is_section_empty = true;
    }

    /// Si no ha llegado nada desde el último título, lo dice.
    pub fn end_section(&mut self) {
        if self.is_section_empty {
            self.write("  nada");
            self.is_section_empty = false;
        }
    }

    /// Escribe una línea que no es de ningún informe.
    pub fn say(&mut self, line: impl fmt::Display) {
        self.end_section();
        self.write(line);
    }

    fn write(&mut self, line: impl fmt::Display) {
        // Si no se puede, lo dirá la siguiente línea que se escriba fuera de aquí.
        let _ = writeln!(self.out, "{line}").and_then(|()| self.out.flush());
    }

    fn entry(&mut self, who: &str, said: &str, now: Instant) {
        let after = now.saturating_duration_since(self.since).as_millis();
        let bar = shown(self.tracker.state());
        self.write(format_args!(
            "  {after:>7} ms  {who:<8}  {said:<40}  en la barra: {bar}"
        ));
        self.is_section_empty = false;
    }

    /// Ha llegado un informe.
    pub fn note(&mut self, status: &ProgramStatus, now: Instant) {
        self.reports += 1;
        self.tracker.report(status);
        let said = (status.state, status.kind);
        let is_root = status.id.is_empty();
        let known = self.records.iter().position(|old| old.id == status.id);
        let number = known.unwrap_or(self.records.len());
        if let Some(record) = self.records.get_mut(number) {
            if record.said != said {
                self.changed = now;
            }
            record.said = said;
        } else {
            self.changed = now;
            self.records.push(Record {
                id: status.id.clone(),
                said,
            });
        }
        if is_root {
            match status.state {
                ProgramState::Done => {
                    self.done.get_or_insert(now);
                }
                ProgramState::Idle => {
                    let rested = self.done.take().map(|done| now - done);
                    self.rested = self.rested.or(rested);
                }
                _ => self.done = None,
            }
        }
        // La raíz no gasta número.
        let before = &self.records[..number];
        let children = before.iter().filter(|record| !record.id.is_empty()).count();
        let who = if is_root {
            "raíz".to_owned()
        } else {
            format!("hijo {}", children + 1)
        };
        self.entry(&who, words(status), now);
    }

    /// Ha acabado el programa.
    pub fn end(&mut self, exit: ProgramExit, now: Instant) {
        self.tracker.process_ended(match exit {
            ProgramExit::Code(code) => ProcessExit::Code(code),
            ProgramExit::Signal(signal) => ProcessExit::Signal(signal),
            ProgramExit::Unknown => ProcessExit::Unknown,
        });
        let said = format!("acaba {}", ending(exit));
        self.entry("programa", &said, now);
    }

    /// Lo que enseñaría la barra.
    pub fn state(&self) -> SessionState {
        self.tracker.state()
    }

    /// Lo último que dijo la raíz.
    pub fn root(&self) -> Option<ProgramState> {
        let root = self.records.iter().find(|record| record.id.is_empty());
        root.map(|root| root.said.0)
            .filter(|state| *state != ProgramState::Clear)
    }

    /// Si ha llegado a trabajar, para saber si hay algo que seguir.
    pub fn has_worked(&self) -> Option<bool> {
        self.tracker.has_worked()
    }

    /// Cuántos informes han llegado.
    pub fn reports(&self) -> usize {
        self.reports
    }

    /// La última vez que algún registro dijo algo distinto de lo que decía.
    pub fn changed(&self) -> Instant {
        self.changed
    }

    /// Da lo que tardó la raíz en pasar de «terminado» a «en reposo», si lo ha hecho desde
    /// la última vez que se preguntó, y si ha llegado a decir que había terminado.
    pub fn take_rest(&mut self) -> Rest {
        let rest = match self.rested.take() {
            Some(after) => Rest::After(after),
            None if self.done.is_some() => Rest::StillDone,
            None => Rest::NeverDone,
        };
        self.done = None;
        rest
    }
}

/// Si ha pasado de «terminado» a «en reposo».
#[derive(Debug, PartialEq, Eq)]
pub enum Rest {
    After(Duration),
    StillDone,
    NeverDone,
}

/// Lo que dice un informe.
fn words(status: &ProgramStatus) -> &'static str {
    match (status.state, status.kind) {
        (ProgramState::Idle, _) => "en reposo",
        (ProgramState::Working, _) => "trabajando",
        (ProgramState::Done, _) => "terminado",
        (ProgramState::Error, _) => "error",
        (ProgramState::Clear, _) if status.id.is_empty() => "lo borra todo",
        (ProgramState::Clear, _) => "se borra",
        (ProgramState::Blocked, Some(StatusKind::Permission)) => {
            "bloqueado, a la espera de un permiso"
        }
        (ProgramState::Blocked, Some(StatusKind::Question)) => {
            "bloqueado, a la espera de una respuesta"
        }
        (ProgramState::Blocked, Some(StatusKind::Auth)) => {
            "bloqueado, a la espera del inicio de sesión"
        }
        (ProgramState::Blocked, None) => "bloqueado, sin decir por qué",
    }
}

/// El estado como lo escribe la interfaz (`docs/identidad-visual.md`, «Estados de una
/// sesión»), con lo que lleva dentro.
fn shown(state: SessionState) -> String {
    match state {
        SessionState::Unknown => "sin estado".to_owned(),
        SessionState::Working => "trabajando".to_owned(),
        SessionState::NeedsAnswer { reason } => {
            let reason = match reason {
                Some(WaitReason::Permission) => " (permiso)",
                Some(WaitReason::Question) => " (pregunta)",
                Some(WaitReason::Auth) => " (inicio de sesión)",
                None => "",
            };
            format!("necesita respuesta{reason}")
        }
        SessionState::ReadyForReview { failed: false } => "lista para revisar".to_owned(),
        SessionState::ReadyForReview { failed: true } => {
            "lista para revisar (con un error)".to_owned()
        }
        SessionState::Idle => "inactiva".to_owned(),
        SessionState::Ended { exit_code: Some(0) } => "terminada".to_owned(),
        SessionState::Ended {
            exit_code: Some(code),
        } => format!("terminada (código {code})"),
        SessionState::Ended { exit_code: None } => "terminada (sin código)".to_owned(),
    }
}

/// Cómo ha acabado un programa: «con el código 0».
pub fn ending(exit: ProgramExit) -> String {
    match exit {
        // Los de Windows, como se buscan: 0xC000013A.
        ProgramExit::Code(code) if code < 0 => format!("con el código {:#X}", code.cast_unsigned()),
        ProgramExit::Code(code) => format!("con el código {code}"),
        ProgramExit::Signal(signal) => format!("por la señal {signal}"),
        ProgramExit::Unknown => "sin que se sepa cómo".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "SECRETO";

    fn status(id: &str, state: ProgramState, kind: Option<StatusKind>) -> ProgramStatus {
        ProgramStatus {
            state,
            kind,
            progress: Some(50),
            id: id.to_owned(),
            app: SECRET.to_owned(),
            title: SECRET.to_owned(),
            message: SECRET.to_owned(),
        }
    }

    /// Lo que se escribe si llegan esos informes, uno cada 10 ms.
    fn written(reports: &[(&str, ProgramState, Option<StatusKind>)]) -> String {
        let start = Instant::now();
        let mut out = Vec::new();
        let mut journal = Journal::new(&mut out, start);
        journal.section("Título", start);
        for (ms, (id, state, kind)) in (10..).step_by(10).zip(reports) {
            let now = start + Duration::from_millis(ms);
            journal.note(&status(id, *state, *kind), now);
        }
        journal.end_section();
        drop(journal);
        String::from_utf8(out).unwrap()
    }

    /// Todos los estados, los motivos y las clases de registro.
    #[test]
    fn de_un_informe_no_sale_nada_de_lo_que_escribe_el_agente() {
        let mut reports = Vec::new();
        for id in ["", "SECRETO", "SECRETO/1", "OTRO"] {
            for state in [
                ProgramState::Idle,
                ProgramState::Working,
                ProgramState::Done,
                ProgramState::Error,
                ProgramState::Blocked,
                ProgramState::Clear,
            ] {
                for kind in [
                    None,
                    Some(StatusKind::Permission),
                    Some(StatusKind::Question),
                    Some(StatusKind::Auth),
                ] {
                    reports.push((id, state, kind));
                }
            }
        }
        let text = written(&reports);
        assert_eq!(text.lines().count(), reports.len() + 1);
        assert!(!text.contains(SECRET) && !text.contains("OTRO"), "{text}");
        for who in ["raíz", "hijo 1", "hijo 2", "hijo 3"] {
            assert!(text.contains(who), "{text}");
        }
        assert!(!text.contains("hijo 4"), "{text}");
    }

    #[test]
    fn cada_linea_lleva_su_tiempo_y_lo_que_enseñaria_la_barra() {
        let text = written(&[
            ("a", ProgramState::Working, None),
            ("", ProgramState::Blocked, Some(StatusKind::Permission)),
        ]);
        let expected = [
            "Título",
            "       10 ms  hijo 1    trabajando                                en la barra: trabajando",
            "       20 ms  raíz      bloqueado, a la espera de un permiso      en la barra: necesita \
             respuesta (permiso)",
        ];
        assert_eq!(text.lines().collect::<Vec<_>>(), expected);
        assert_eq!(written(&[]), "Título\n  nada\n");
    }

    #[test]
    fn se_sabe_cuanto_tarda_en_quedarse_en_reposo() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut journal = Journal::silent(start);
        let say = |journal: &mut Journal<'_>, id, state, ms| {
            journal.note(&status(id, state, None), at(ms));
        };
        assert_eq!(journal.take_rest(), Rest::NeverDone);
        say(&mut journal, "", ProgramState::Working, 10);
        say(&mut journal, "", ProgramState::Idle, 20);
        assert_eq!(journal.take_rest(), Rest::NeverDone);
        say(&mut journal, "", ProgramState::Done, 30);
        // Repetirlo no empieza a contar otra vez, y lo de un hijo no cuenta.
        say(&mut journal, "", ProgramState::Done, 50);
        say(&mut journal, "a", ProgramState::Idle, 60);
        assert_eq!(journal.changed(), at(60));
        say(&mut journal, "", ProgramState::Idle, 90);
        say(&mut journal, "", ProgramState::Idle, 95);
        // Repetir lo mismo no es un cambio.
        assert_eq!(journal.changed(), at(90));
        assert_eq!(journal.take_rest(), Rest::After(Duration::from_millis(60)));
        say(&mut journal, "", ProgramState::Done, 100);
        assert_eq!(journal.root(), Some(ProgramState::Done));
        assert_eq!(journal.take_rest(), Rest::StillDone);
        assert_eq!(journal.take_rest(), Rest::NeverDone);
        say(&mut journal, "", ProgramState::Clear, 110);
        assert_eq!(journal.root(), None);
        assert_eq!(journal.reports(), 9);
    }
}
