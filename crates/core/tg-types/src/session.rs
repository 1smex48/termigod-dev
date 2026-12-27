//! En qué está una sesión de agente.

use serde::{Deserialize, Serialize};

/// En qué está una sesión de agente: lo que enseña de ella la interfaz.
///
/// Son los cinco estados de `docs/identidad-visual.md` (punto 7) y
/// [`Unknown`](Self::Unknown), para la que no se sabe. Cada uno lleva lo que hace
/// falta para decirlo con palabras, y nada de lo que escribe el agente.
///
/// Es solo el dato: cuándo se pasa de uno a otro lo decide `tg-agent`. Y enseña
/// una sola cosa, aunque pasen dos a la vez: una sesión que necesita respuesta
/// puede tener algo suyo trabajando, y eso no se sabe por aquí.
///
/// Se serializa como `"working"` o, los que llevan algo, como
/// `{"needs_answer":{"reason":"permission"}}`. Al leerlo, si falta `reason` o
/// `exit_code` es como si dijera `null`; `failed` no puede faltar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SessionState {
    /// Sin estado: el agente está en marcha y no ha dicho nada. No es que esté
    /// inactivo, es que no se sabe.
    Unknown,
    /// Trabajando.
    Working,
    /// Necesita respuesta: no sigue hasta que el usuario haga algo.
    NeedsAnswer {
        /// Qué espera. `None` si el agente no lo dijo.
        reason: Option<WaitReason>,
    },
    /// Lista para revisar: dejó de trabajar, y el usuario no lo ha visto.
    ReadyForReview {
        /// Si lo que dijo el agente es que acabó con un error.
        failed: bool,
    },
    /// Inactiva: espera la siguiente orden, y no hay nada nuevo que ver.
    Idle,
    /// Terminada: el programa del agente ha acabado.
    Ended {
        /// Su código de salida. `None` si no se sabe. Si en Linux o en macOS lo
        /// mató una señal, 128 más su número, como lo cuentan los shells: así un
        /// agente que se cae no parece uno que salió bien.
        exit_code: Option<i32>,
    },
}

/// Qué espera del usuario una sesión que necesita respuesta.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitReason {
    /// Permiso para hacer algo.
    Permission,
    /// Que conteste a una pregunta.
    Question,
    /// Que inicie sesión, o que dé una contraseña o un token. Eso se le escribe
    /// al agente en su terminal: Termigod no lo pide ni lo guarda.
    Auth,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Todos, con todo lo que pueden llevar, y su texto exacto.
    const TEXTS: [(SessionState, &str); 13] = [
        (SessionState::Unknown, r#""unknown""#),
        (SessionState::Working, r#""working""#),
        (
            SessionState::NeedsAnswer { reason: None },
            r#"{"needs_answer":{"reason":null}}"#,
        ),
        (
            SessionState::NeedsAnswer {
                reason: Some(WaitReason::Permission),
            },
            r#"{"needs_answer":{"reason":"permission"}}"#,
        ),
        (
            SessionState::NeedsAnswer {
                reason: Some(WaitReason::Question),
            },
            r#"{"needs_answer":{"reason":"question"}}"#,
        ),
        (
            SessionState::NeedsAnswer {
                reason: Some(WaitReason::Auth),
            },
            r#"{"needs_answer":{"reason":"auth"}}"#,
        ),
        (
            SessionState::ReadyForReview { failed: false },
            r#"{"ready_for_review":{"failed":false}}"#,
        ),
        (
            SessionState::ReadyForReview { failed: true },
            r#"{"ready_for_review":{"failed":true}}"#,
        ),
        (SessionState::Idle, r#""idle""#),
        (
            SessionState::Ended { exit_code: None },
            r#"{"ended":{"exit_code":null}}"#,
        ),
        (
            SessionState::Ended { exit_code: Some(0) },
            r#"{"ended":{"exit_code":0}}"#,
        ),
        (
            SessionState::Ended {
                exit_code: Some(137),
            },
            r#"{"ended":{"exit_code":137}}"#,
        ),
        // Lo que da la consola de Windows al cerrarse.
        (
            SessionState::Ended {
                exit_code: Some(-1_073_741_510),
            },
            r#"{"ended":{"exit_code":-1073741510}}"#,
        ),
    ];

    #[test]
    fn cada_estado_va_y_vuelve_por_json_con_lo_que_lleva() {
        for (state, json) in TEXTS {
            assert_eq!(serde_json::to_string(&state).unwrap(), json);
            assert_eq!(serde_json::from_str::<SessionState>(json).unwrap(), state);
        }
    }

    /// Son los dos datos que pueden no saberse. Sin `failed` se rechaza.
    #[test]
    fn sin_el_motivo_o_sin_el_codigo_es_que_no_se_saben() {
        for (json, state) in [
            (
                r#"{"needs_answer":{}}"#,
                SessionState::NeedsAnswer { reason: None },
            ),
            (r#"{"ended":{}}"#, SessionState::Ended { exit_code: None }),
        ] {
            assert_eq!(serde_json::from_str::<SessionState>(json).unwrap(), state);
        }
    }

    #[test]
    fn lo_que_no_es_un_estado_se_rechaza() {
        for json in [
            r#""blocked""#,
            r#""Working""#,
            r#""ended""#,
            "null",
            "0",
            r#"{"working":{}}"#,
            r#"{"ready_for_review":{}}"#,
            r#"{"needs_answer":{"reason":"money"}}"#,
            // Un campo que no existe no se ignora, como en una disposición.
            r#"{"needs_answer":{"reason":null,"message":"hola"}}"#,
            r#"{"ended":{"exit_code":0,"signal":9}}"#,
        ] {
            let state = serde_json::from_str::<SessionState>(json);
            assert!(state.is_err(), "se aceptó {json} y dio {state:?}");
        }
    }
}
