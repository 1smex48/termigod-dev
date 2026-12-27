//! Lo que el terminal cuenta de sí mismo fuera de la pantalla: título,
//! directorio, avisos, estado del programa, marcas de prompt y campana.
//!
//! Salen de [`TerminalBackend::drain_events`](crate::TerminalBackend::drain_events),
//! en el orden en que el programa los provocó. Las respuestas a las consultas
//! del programa no son eventos: son bytes para el PTY y salen por el
//! `replies` de `feed`.

use serde::{Deserialize, Serialize};

/// Un aviso del terminal a quien lo aloja.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TermEvent {
    /// El programa cambió el título (OSC 0 u OSC 2). Vacío si lo quitó.
    Title(String),
    /// El programa dijo en qué directorio está: la dirección de OSC 7 tal
    /// como llega (`file://máquina/ruta`) o la ruta de OSC 9;9.
    Cwd(String),
    /// El programa pidió un aviso de escritorio (OSC 9, OSC 777 u OSC 99).
    Notification {
        /// El título. Vacío si el protocolo no lo lleva.
        title: String,
        /// El cuerpo.
        body: String,
    },
    /// El programa dijo qué está haciendo (OSC 7501).
    ProgramStatus(ProgramStatus),
    /// Una marca de integración con el shell (OSC 133).
    Prompt {
        /// Qué paso del comando marca.
        mark: PromptMark,
        /// La línea en la que estaba el cursor al llegar la marca, con la
        /// numeración absoluta de [`LineBounds`](crate::LineBounds).
        line: u64,
    },
    /// Sonó la campana (BEL).
    Bell,
}

/// Lo que un programa dice de su estado con OSC 7501.
///
/// Es el protocolo con el que un programa de larga duración, como un agente
/// de código, cuenta si está trabajando, si ha terminado o si espera al
/// usuario. Un texto que el programa no mandó llega como cadena vacía.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgramStatus {
    /// Qué está haciendo.
    pub state: ProgramState,
    /// Qué necesita del usuario. Solo con [`ProgramState::Blocked`], y
    /// `None` si el programa no lo dijo.
    pub kind: Option<StatusKind>,
    /// Cuánto lleva, de 0 a 100. `None` si no hay porcentaje.
    pub progress: Option<u8>,
    /// De qué registro habla el aviso. Vacío para el del propio programa; un
    /// programa que informa de varias cosas da un identificador a cada una,
    /// y una `/` hace a una hija de otra.
    pub id: String,
    /// Nombre estable del programa, para que lo reconozca una máquina
    /// (`claude-code`, `cargo`). No es un texto para enseñar.
    pub app: String,
    /// Etiqueta corta del registro, para personas.
    pub title: String,
    /// Una línea para personas: qué hace, qué espera o qué terminó.
    pub message: String,
}

/// Lo que un programa dice que está haciendo (OSC 7501).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProgramState {
    /// En reposo, esperando la siguiente orden del usuario.
    Idle,
    /// Trabajando por su cuenta.
    Working,
    /// Terminó, y el resultado está listo para mirarlo.
    Done,
    /// No puede seguir hasta que el usuario haga algo.
    Blocked,
    /// Falló y se paró.
    Error,
    /// No es un estado: pide borrar el registro de ese `id` y los que
    /// cuelgan de él, o todos si el `id` está vacío.
    Clear,
}

/// Qué necesita del usuario un programa bloqueado (OSC 7501).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StatusKind {
    /// Permiso para hacer algo.
    Permission,
    /// Una respuesta que el usuario tiene que escribir.
    Question,
    /// Una credencial: iniciar sesión, una contraseña o un token.
    Auth,
}

/// Un paso de un comando del shell, marcado con OSC 133.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PromptMark {
    /// El shell empieza a pintar el prompt (`133;A`).
    PromptStart,
    /// El prompt está pintado y el usuario puede escribir (`133;B`).
    InputStart,
    /// El usuario mandó el comando y empieza su salida (`133;C`).
    OutputStart,
    /// El comando terminó (`133;D`).
    CommandEnd {
        /// El código de salida, si el shell lo mandó.
        exit_code: Option<i32>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every_event() -> Vec<TermEvent> {
        let mut events = vec![
            TermEvent::Title("pwsh — Termigod".to_owned()),
            TermEvent::Title(String::new()),
            TermEvent::Cwd("file://equipo/C:/proyectos/con%20espacio".to_owned()),
            TermEvent::Notification {
                title: "Título".to_owned(),
                body: "Cuerpo con \u{1F600}".to_owned(),
            },
            TermEvent::Bell,
        ];
        for mark in [
            PromptMark::PromptStart,
            PromptMark::InputStart,
            PromptMark::OutputStart,
            PromptMark::CommandEnd { exit_code: None },
            PromptMark::CommandEnd { exit_code: Some(0) },
            PromptMark::CommandEnd {
                exit_code: Some(-1_073_741_510),
            },
        ] {
            events.push(TermEvent::Prompt {
                mark,
                line: u64::MAX,
            });
        }
        for state in [
            ProgramState::Idle,
            ProgramState::Working,
            ProgramState::Done,
            ProgramState::Blocked,
            ProgramState::Error,
            ProgramState::Clear,
        ] {
            for kind in [
                None,
                Some(StatusKind::Permission),
                Some(StatusKind::Question),
                Some(StatusKind::Auth),
            ] {
                for progress in [None, Some(0), Some(100)] {
                    events.push(TermEvent::ProgramStatus(ProgramStatus {
                        state,
                        kind,
                        progress,
                        id: "build/test".to_owned(),
                        app: "claude-code".to_owned(),
                        title: "Compilación".to_owned(),
                        message: "¿Aplico los cambios?".to_owned(),
                    }));
                }
            }
        }
        events
    }

    #[test]
    fn todos_los_eventos_van_y_vuelven_por_json() {
        let events = every_event();
        for event in &events {
            let json = serde_json::to_string(event).unwrap();
            assert_eq!(
                &serde_json::from_str::<TermEvent>(&json).unwrap(),
                event,
                "{json}"
            );
        }
        // Y la lista entera, que es lo que devuelve `drain_events`.
        let json = serde_json::to_string(&events).unwrap();
        assert_eq!(
            serde_json::from_str::<Vec<TermEvent>>(&json).unwrap(),
            events
        );
    }

    #[test]
    fn la_forma_en_json_de_cada_evento_es_la_fijada() {
        for (event, json) in [
            (TermEvent::Title("uno".to_owned()), r#"{"Title":"uno"}"#),
            (
                TermEvent::Cwd("file://h/x".to_owned()),
                r#"{"Cwd":"file://h/x"}"#,
            ),
            (
                TermEvent::Notification {
                    title: "t".to_owned(),
                    body: "c".to_owned(),
                },
                r#"{"Notification":{"title":"t","body":"c"}}"#,
            ),
            (
                TermEvent::Prompt {
                    mark: PromptMark::PromptStart,
                    line: 7,
                },
                r#"{"Prompt":{"mark":"PromptStart","line":7}}"#,
            ),
            (
                TermEvent::Prompt {
                    mark: PromptMark::CommandEnd { exit_code: Some(3) },
                    line: 12,
                },
                r#"{"Prompt":{"mark":{"CommandEnd":{"exit_code":3}},"line":12}}"#,
            ),
            (TermEvent::Bell, r#""Bell""#),
            (
                TermEvent::ProgramStatus(ProgramStatus {
                    state: ProgramState::Blocked,
                    kind: Some(StatusKind::Permission),
                    progress: None,
                    id: String::new(),
                    app: "terraform".to_owned(),
                    title: String::new(),
                    message: "Apply?".to_owned(),
                }),
                concat!(
                    r#"{"ProgramStatus":{"state":"Blocked","kind":"Permission","#,
                    r#""progress":null,"id":"","app":"terraform","title":"","#,
                    r#""message":"Apply?"}}"#,
                ),
            ),
        ] {
            assert_eq!(serde_json::to_string(&event).unwrap(), json);
            assert_eq!(serde_json::from_str::<TermEvent>(json).unwrap(), event);
        }
    }

    #[test]
    fn no_hay_un_evento_para_las_respuestas_al_pty() {
        // Las respuestas salen por `replies`, en `feed`. El prototipo las
        // coló como un evento más, `PtyReply`: aquí no existe.
        for json in [r#"{"PtyReply":[27,91,99]}"#, r#"{"Reply":"x"}"#] {
            assert!(
                serde_json::from_str::<TermEvent>(json).is_err(),
                "se aceptó {json}"
            );
        }
    }
}
