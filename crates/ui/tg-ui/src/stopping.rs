//! Cuándo hay que preguntar antes de parar una sesión, y con qué palabras.

use tg_core::session::{Phase, SessionInfo};
use tg_types::SessionState;

use crate::names::quoted;

/// Lo que se le va a hacer a la sesión.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stopping {
    /// Pararla.
    Stop,
    /// Pararla y apartarla.
    Archive,
}

/// Lo que hay que preguntar antes de parar `session`, o `None` si se puede hacer sin más. Es
/// la misma pregunta en la barra de sesiones y en los paneles.
///
/// Se pregunta si se cortaría algo, y también **si no se sabe**: un agente que no cuenta en qué
/// está puede llevar una hora trabajando, y [`SessionInfo::is_working`] es entonces falso. Uno
/// que espera respuesta está a mitad de un encargo.
pub fn stop_question(session: &SessionInfo, stopping: Stopping) -> Option<String> {
    let name = quoted(&session.name);
    let why = match session.phase {
        Phase::Creating => format!("{name} se está creando"),
        _ if session.is_working => format!("{name} está trabajando"),
        Phase::Agent(SessionState::NeedsAnswer { .. }) => format!("{name} espera tu respuesta"),
        Phase::Agent(SessionState::Unknown) => format!("No se sabe si {name} está trabajando"),
        Phase::Starting | Phase::Agent(_) | Phase::Stopped(_) => return None,
    };
    let question = match stopping {
        Stopping::Stop => "¿La paro?",
        Stopping::Archive => "¿La paro y la archivo?",
    };
    Some(format!("{why}. {question}"))
}

#[cfg(test)]
mod tests {
    use tg_core::session::{AgentId, Can, GitInfo, Stopped};
    use tg_types::{SessionId, WaitReason};

    use super::*;

    fn session(phase: Phase, is_working: bool) -> SessionInfo {
        SessionInfo {
            id: SessionId::new(1),
            name: "Subir\nversiones".to_owned(),
            agent: AgentId::new("codex").unwrap(),
            agent_name: "Codex".to_owned(),
            project: "termigod".into(),
            folder: None,
            own_folder: false,
            phase,
            since: None,
            is_working,
            archived: false,
            terminal: None,
            opening: None,
            version: None,
            git: GitInfo::default(),
            can: Can::default(),
        }
    }

    /// Con todas las fases, trabajando y sin trabajar.
    #[test]
    fn se_pregunta_si_se_corta_algo_o_no_se_sabe() {
        let name = "«\u{2068}Subir versiones\u{2069}»";
        let working = format!("{name} está trabajando");
        let waiting = SessionState::NeedsAnswer {
            reason: Some(WaitReason::Permission),
        };
        let creating = format!("{name} se está creando");
        let unknown = format!("No se sabe si {name} está trabajando");
        let waits = format!("{name} espera tu respuesta");
        for (phase, quiet) in [
            (Phase::Creating, Some(&creating)),
            (Phase::Starting, None),
            (Phase::Agent(SessionState::Unknown), Some(&unknown)),
            (Phase::Agent(waiting), Some(&waits)),
            (Phase::Agent(SessionState::Idle), None),
            (
                Phase::Agent(SessionState::ReadyForReview { failed: true }),
                None,
            ),
            (
                Phase::Agent(SessionState::Ended { exit_code: Some(1) }),
                None,
            ),
            (Phase::Stopped(Stopped::Closed), None),
        ] {
            let asked =
                |is_working, stopping| stop_question(&session(phase.clone(), is_working), stopping);
            let expected = quiet.map(|why| format!("{why}. ¿La paro?"));
            assert_eq!(asked(false, Stopping::Stop), expected, "{phase:?}");
            let expected = quiet.map(|why| format!("{why}. ¿La paro y la archivo?"));
            assert_eq!(asked(false, Stopping::Archive), expected, "{phase:?}");

            // Lo de fondo cuenta aunque la fase diga otra cosa.
            let why = if phase == Phase::Creating {
                &creating
            } else {
                &working
            };
            let expected = Some(format!("{why}. ¿La paro?"));
            assert_eq!(asked(true, Stopping::Stop), expected, "{phase:?}");
        }
    }
}
