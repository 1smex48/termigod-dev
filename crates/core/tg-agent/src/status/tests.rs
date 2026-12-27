//! Tablas de secuencias, y secuencias al azar contra un modelo escrito aparte.

use std::collections::BTreeMap;

use tg_types::{SessionState as S, WaitReason};
use tg_vt::{ProgramState as P, ProgramStatus, StatusKind};

use super::{ProcessExit, StatusTracker};

/// Algo que le pasa a una sesión.
#[derive(Debug, Clone, Copy)]
enum Step<'a> {
    /// Un informe, con su identificador.
    Says(P, &'a str),
    /// Uno de «bloqueado», con lo que necesita.
    Blocked(Option<StatusKind>, &'a str),
    /// El usuario se pone a mirarla, o deja de hacerlo.
    Watched(bool),
    /// La marca como vista sin quedarse mirando.
    Seen,
    /// Acaba el proceso.
    Ends(ProcessExit),
    /// Vuelve a arrancar.
    Starts,
}
use ProcessExit::{Code, Signal, Unknown};
use Step::{Blocked, Ends, Says, Seen, Starts, Watched};

const REVIEW: S = S::ReadyForReview { failed: false };
const FAILED: S = S::ReadyForReview { failed: true };
const WAITS: S = S::NeedsAnswer { reason: None };
const PERMISSION: S = S::NeedsAnswer {
    reason: Some(WaitReason::Permission),
};
const QUESTION: S = S::NeedsAnswer {
    reason: Some(WaitReason::Question),
};
const AUTH: S = S::NeedsAnswer {
    reason: Some(WaitReason::Auth),
};
const ROOT: &str = "";
const ASKS: Option<StatusKind> = Some(StatusKind::Permission);

fn report(state: P, kind: Option<StatusKind>, id: &str) -> ProgramStatus {
    ProgramStatus {
        state,
        kind,
        progress: None,
        id: id.to_owned(),
        app: "agente".to_owned(),
        title: String::new(),
        message: String::new(),
    }
}

fn take(tracker: &mut StatusTracker, step: Step<'_>) {
    match step {
        Says(state, id) => tracker.report(&report(state, None, id)),
        Blocked(kind, id) => tracker.report(&report(P::Blocked, kind, id)),
        Watched(watched) => tracker.set_watched(watched),
        Seen => tracker.mark_seen(),
        Ends(exit) => tracker.process_ended(exit),
        Starts => tracker.process_started(),
    }
}

/// Una sesión después de todos esos pasos.
fn after(steps: &[Step<'_>]) -> StatusTracker {
    let mut tracker = StatusTracker::new();
    for &step in steps {
        take(&mut tracker, step);
    }
    tracker
}

/// Da los pasos uno a uno y comprueba, después de cada uno, el estado y si algo
/// trabaja.
fn check(name: &str, steps: &[(Step<'_>, S, bool)]) {
    let mut tracker = StatusTracker::new();
    assert_eq!(tracker.state(), S::Unknown, "{name}: recién creada");
    assert!(!tracker.is_anything_working(), "{name}: recién creada");
    for (at, &(step, state, working)) in steps.iter().enumerate() {
        take(&mut tracker, step);
        let found = (tracker.state(), tracker.is_anything_working());
        assert_eq!(found, (state, working), "{name}: paso {at}, {step:?}");
    }
}

/// Los de la especificación de OSC 7501, revisión 0.4, con lo que se ve sin que nadie
/// mire.
#[test]
fn los_ejemplos_de_la_especificacion() {
    check("terraform", &[(Blocked(ASKS, ROOT), PERMISSION, false)]);
    check(
        "brew",
        &[
            (Says(P::Working, ROOT), S::Working, true),
            (Blocked(Some(StatusKind::Auth), ROOT), AUTH, false),
            (Says(P::Working, ROOT), S::Working, true),
            (Says(P::Done, ROOT), REVIEW, false),
        ],
    );
    check(
        "deploy",
        &[
            (Says(P::Working, ROOT), S::Working, true),
            (Says(P::Working, "us-east"), S::Working, true),
            // El hijo espera y la raíz trabaja: las dos cosas son verdad.
            (Blocked(ASKS, "eu-west"), PERMISSION, true),
            (Says(P::Done, "us-east"), PERMISSION, true),
            (Says(P::Clear, "us-east"), PERMISSION, true),
            (Says(P::Clear, "eu-west"), S::Working, true),
            (Says(P::Done, ROOT), REVIEW, false),
        ],
    );
    check(
        "la función del shell que falla",
        &[
            (Says(P::Working, ROOT), S::Working, true),
            (Says(P::Error, ROOT), FAILED, false),
        ],
    );
}

/// Lo que manda cada agente, sacado de su código o de su documentación (nota 0015).
#[test]
fn lo_que_manda_cada_agente() {
    check(
        "Codex",
        &[
            (Blocked(ASKS, "startup/trust"), PERMISSION, false),
            (Says(P::Clear, "startup/trust"), S::Unknown, false),
            (
                Blocked(Some(StatusKind::Question), "startup/update"),
                QUESTION,
                false,
            ),
            (Says(P::Clear, "startup/update"), S::Unknown, false),
            (Says(P::Idle, ROOT), S::Idle, false),
            (Says(P::Working, ROOT), S::Working, true),
            (Blocked(ASKS, ROOT), PERMISSION, false),
            (Says(P::Working, ROOT), S::Working, true),
            (Says(P::Done, ROOT), REVIEW, false),
            (Seen, S::Idle, false),
            // Se despide.
            (Says(P::Clear, ROOT), S::Unknown, false),
            (Ends(Code(0)), S::Ended { exit_code: Some(0) }, false),
        ],
    );
    check(
        "opencode, que de serie no dice que ha terminado",
        &[
            (Says(P::Idle, ROOT), S::Idle, false),
            (Says(P::Idle, "ses_1"), S::Idle, false),
            (Says(P::Working, ROOT), S::Working, true),
            (Says(P::Working, "ses_1"), S::Working, true),
            (Says(P::Idle, ROOT), REVIEW, true),
            (Says(P::Idle, "ses_1"), REVIEW, false),
            (Seen, S::Idle, false),
            (Says(P::Clear, ROOT), S::Unknown, false),
            (Ends(Code(0)), S::Ended { exit_code: Some(0) }, false),
        ],
    );
    check(
        "opencode, con una conversación que pide algo y otra que sigue",
        &[
            (Says(P::Working, ROOT), S::Working, true),
            (Says(P::Working, "ses_1"), S::Working, true),
            (Says(P::Working, "ses_2"), S::Working, true),
            (Blocked(ASKS, ROOT), PERMISSION, true),
            (Blocked(ASKS, "ses_1"), PERMISSION, true),
            // Piden algo las dos, y cosas distintas: la raíz ya no dice cuál.
            (Blocked(None, ROOT), PERMISSION, true),
            (Blocked(Some(StatusKind::Question), "ses_2"), WAITS, false),
            (Blocked(Some(StatusKind::Question), ROOT), QUESTION, false),
            (Says(P::Working, "ses_1"), QUESTION, true),
        ],
    );
    // Cada vez que algo cambia, primero borra las que ya no están, después cuenta la
    // raíz y después las demás.
    check(
        "opencode, con una conversación que falla y se quita mientras otra trabaja",
        &[
            (Says(P::Working, ROOT), S::Working, true),
            (Says(P::Working, "ses_1"), S::Working, true),
            (Says(P::Working, "ses_2"), S::Working, true),
            (Says(P::Error, "ses_1"), S::Working, true),
            (Says(P::Clear, "ses_1"), S::Working, true),
            (Says(P::Idle, ROOT), FAILED, true),
            (Says(P::Idle, "ses_2"), FAILED, false),
            (Seen, S::Idle, false),
        ],
    );
    check(
        "Claude Code, con una orden en segundo plano",
        &[
            (Says(P::Working, ROOT), S::Working, true),
            (Says(P::Working, "tarea-1"), S::Working, true),
            (Says(P::Done, ROOT), REVIEW, true),
            (Seen, S::Idle, true),
            (Says(P::Done, "tarea-1"), REVIEW, false),
            (Seen, S::Idle, false),
            (Ends(Unknown), S::Ended { exit_code: None }, false),
        ],
    );
}

/// Los dos casos por los que hay un dato aparte del estado.
#[test]
fn el_estado_no_dice_si_algo_sigue_trabajando() {
    check(
        "la raíz espera y un hijo trabaja",
        &[
            (Says(P::Working, "hijo"), S::Working, true),
            (Blocked(ASKS, ROOT), PERMISSION, true),
            (Says(P::Idle, "hijo"), PERMISSION, false),
        ],
    );
    check(
        "la raíz ha terminado y un hijo trabaja",
        &[
            (Says(P::Working, ROOT), S::Working, true),
            (Says(P::Working, "hijo"), S::Working, true),
            (Says(P::Done, ROOT), REVIEW, true),
            (Says(P::Idle, "hijo"), REVIEW, false),
        ],
    );
}

#[test]
fn la_raiz_habla_del_turno_y_un_hijo_no_la_tapa() {
    check(
        "en reposo, con un hijo que empieza después",
        &[
            (Says(P::Idle, ROOT), S::Idle, false),
            (Says(P::Working, "hijo"), S::Idle, true),
            (Says(P::Idle, "hijo"), S::Idle, false),
        ],
    );
    check(
        "sin raíz, hablan los hijos",
        &[
            (Says(P::Working, "uno"), S::Working, true),
            (Says(P::Working, "dos"), S::Working, true),
            (Says(P::Idle, "uno"), S::Working, true),
            (Says(P::Idle, "dos"), REVIEW, false),
            (Seen, S::Idle, false),
        ],
    );
    check(
        "un hijo falla y la raíz dice que ha terminado bien, en los dos órdenes",
        &[
            (Says(P::Working, ROOT), S::Working, true),
            (Says(P::Error, "hijo"), S::Working, true),
            (Says(P::Done, ROOT), REVIEW, false),
            (Says(P::Working, "hijo"), REVIEW, true),
            (Says(P::Error, "hijo"), REVIEW, false),
        ],
    );
    check(
        "lo que un hijo acabó antes va con lo que dijo la raíz, también cuando ya no lo dice",
        &[
            (Says(P::Working, ROOT), S::Working, true),
            (Says(P::Error, "hijo"), S::Working, true),
            (Says(P::Done, ROOT), REVIEW, false),
            (Says(P::Idle, ROOT), REVIEW, false),
        ],
    );
    check(
        "un hijo falla, lo vuelve a intentar y acaba bien",
        &[
            (Says(P::Error, "hijo"), FAILED, false),
            (Says(P::Done, "hijo"), REVIEW, false),
            (Says(P::Error, "hijo"), FAILED, false),
            (Says(P::Working, "hijo"), S::Working, true),
            (Says(P::Done, "hijo"), REVIEW, false),
        ],
    );
    check(
        "un hijo falla con la raíz en reposo",
        &[
            (Says(P::Idle, ROOT), S::Idle, false),
            (Says(P::Done, "uno"), REVIEW, false),
            (Says(P::Error, "dos"), FAILED, false),
            (Says(P::Done, "tres"), FAILED, false),
            (Seen, S::Idle, false),
        ],
    );
}

/// «El usuario la ha visto» puede llegar antes o después que el informe.
#[test]
fn da_igual_si_se_pone_a_mirar_antes_o_despues_de_que_acabe() {
    for end in [P::Done, P::Error, P::Idle] {
        let unseen = if end == P::Error { FAILED } else { REVIEW };
        check(
            "mira antes",
            &[
                (Says(P::Working, ROOT), S::Working, true),
                (Watched(true), S::Working, true),
                (Says(end, ROOT), S::Idle, false),
                (Watched(false), S::Idle, false),
            ],
        );
        check(
            "mira después",
            &[
                (Says(P::Working, ROOT), S::Working, true),
                (Says(end, ROOT), unseen, false),
                (Watched(true), S::Idle, false),
                (Watched(false), S::Idle, false),
            ],
        );
        // Miró y se fue antes de que acabara: no ha visto cómo acabó.
        for looked in [&[Watched(true), Watched(false)][..], &[Seen]] {
            let mut tracker = StatusTracker::new();
            take(&mut tracker, Says(P::Working, ROOT));
            for &step in looked {
                take(&mut tracker, step);
            }
            take(&mut tracker, Says(end, ROOT));
            assert_eq!(tracker.state(), unseen, "{looked:?} y {end:?}");
        }
    }
}

#[test]
fn lista_para_revisar_solo_se_quita_al_mirarla_o_al_volver_a_trabajar() {
    check(
        "pasa a reposo sola, y se pierde el registro",
        &[
            (Says(P::Error, ROOT), FAILED, false),
            (Says(P::Idle, ROOT), FAILED, false),
            (Says(P::Clear, ROOT), FAILED, false),
            (Says(P::Idle, ROOT), FAILED, false),
            (Seen, S::Idle, false),
        ],
    );
    check(
        "el turno siguiente acaba bien",
        &[
            (Says(P::Error, ROOT), FAILED, false),
            (Says(P::Working, ROOT), S::Working, true),
            (Says(P::Idle, ROOT), REVIEW, false),
        ],
    );
    check(
        "un hijo que acaba y recoge su registro",
        &[
            (Says(P::Idle, ROOT), S::Idle, false),
            (Says(P::Error, "hijo"), FAILED, false),
            (Says(P::Clear, "hijo"), FAILED, false),
            (Seen, S::Idle, false),
        ],
    );
    check(
        "dos hijos que recogen los suyos, uno con un fallo",
        &[
            (Says(P::Idle, ROOT), S::Idle, false),
            (Says(P::Error, "uno"), FAILED, false),
            (Says(P::Done, "dos"), FAILED, false),
            (Says(P::Clear, "uno"), FAILED, false),
            (Says(P::Clear, "dos"), FAILED, false),
        ],
    );
    check(
        "un hijo falla y se recoge mientras la raíz espera",
        &[
            (Says(P::Working, ROOT), S::Working, true),
            (Blocked(ASKS, ROOT), PERMISSION, false),
            (Says(P::Error, "hijo"), PERMISSION, false),
            (Says(P::Clear, "hijo"), PERMISSION, false),
            (Says(P::Idle, ROOT), FAILED, false),
        ],
    );
}

/// Si la raíz no ha dicho cómo acabó, basta con que haya fallado un hijo: siga ahí su
/// registro o no, y pase lo que pase entre que falla y que la raíz para.
#[test]
fn el_fallo_de_un_hijo_no_se_pierde_por_el_camino() {
    for between in [
        &[][..],
        &[Says(P::Clear, "hijo")],
        &[Says(P::Idle, "hijo")],
        &[Says(P::Idle, "hijo"), Says(P::Clear, "hijo")],
        // Lo vuelve a intentar, y no llega a decir cómo acaba.
        &[Says(P::Working, "hijo")],
        &[Says(P::Working, "hijo"), Says(P::Clear, "hijo")],
        &[Blocked(ASKS, "hijo"), Says(P::Idle, "hijo")],
        &[Says(P::Done, "otro")],
        // La raíz lo repite, o espera al usuario: es el mismo turno.
        &[Says(P::Working, ROOT)],
        &[Says(P::Clear, "hijo"), Says(P::Working, ROOT)],
        &[Blocked(None, ROOT)],
        &[
            Blocked(None, ROOT),
            Says(P::Clear, "hijo"),
            Says(P::Working, ROOT),
        ],
    ] {
        for end in [P::Idle, P::Clear] {
            let start = [Says(P::Working, ROOT), Says(P::Error, "hijo")];
            let steps = [&start, between, &[Says(end, ROOT)]].concat();
            assert_eq!(after(&steps).state(), FAILED, "{steps:?}");
        }
    }
}

/// Lo que dijo la raíz vale hasta que el usuario mire o empiece otro turno, aunque ya no
/// lo diga y falle después un hijo.
#[test]
fn como_acabo_lo_dice_la_raiz_si_lo_ha_dicho() {
    for (said, expected) in [(P::Done, REVIEW), (P::Error, FAILED)] {
        for child in [P::Done, P::Error] {
            let start = [Says(said, ROOT), Says(child, "hijo")];
            for rest in [
                &[][..],
                &[Says(P::Idle, ROOT)],
                &[Says(P::Clear, ROOT)],
                &[Says(P::Clear, "hijo"), Says(P::Idle, ROOT)],
                // Repetirlo no cambia nada.
                &[Says(said, ROOT)],
                &[Says(said, ROOT), Says(P::Idle, ROOT)],
                &[Says(said, ROOT), Says(P::Clear, ROOT)],
            ] {
                let steps = [&start, rest].concat();
                assert_eq!(after(&steps).state(), expected, "{steps:?}");
            }
        }
    }
}

/// Un hijo que falla, lo reintenta y acaba bien no ha fallado. Da igual que su
/// «trabajando» de en medio llegue o se haya juntado con lo que vino detrás.
#[test]
fn de_un_hijo_vale_lo_ultimo_que_dijo_al_acabar() {
    for (first, last, expected) in [(P::Error, P::Done, REVIEW), (P::Done, P::Error, FAILED)] {
        for between in [
            &[][..],
            &[Says(P::Working, "hijo")],
            &[Says(P::Idle, "hijo")],
            &[Blocked(ASKS, "hijo"), Says(P::Working, "hijo")],
        ] {
            let ends = [&[Says(first, "hijo")], between, &[Says(last, "hijo")]].concat();
            let resting = [&[Says(P::Idle, ROOT)], &ends[..]].concat();
            let in_turn = [&[Says(P::Working, ROOT)], &ends[..], &[Says(P::Idle, ROOT)]].concat();
            for steps in [resting, in_turn] {
                assert_eq!(after(&steps).state(), expected, "{steps:?}");
            }
        }
    }
    // Si lo borró, lo que venga después con el mismo nombre es otra cosa.
    let steps = [P::Error, P::Clear, P::Done].map(|state| Says(state, "hijo"));
    let steps = [&[Says(P::Idle, ROOT)], &steps[..]].concat();
    assert_eq!(after(&steps).state(), FAILED);
}

#[test]
fn al_empezar_otro_turno_se_olvida_como_acabo_el_anterior() {
    for before in [
        &[Says(P::Error, ROOT)][..],
        &[Says(P::Error, "hijo")],
        &[Says(P::Error, "hijo"), Says(P::Clear, "hijo")],
        &[
            Says(P::Working, ROOT),
            Says(P::Error, "hijo"),
            Says(P::Idle, ROOT),
        ],
        // Sin raíz, del turno hablan los hijos.
        &[Says(P::Working, "otro"), Says(P::Error, "otro")],
    ] {
        for (end, expected) in [(P::Idle, REVIEW), (P::Clear, S::Unknown)] {
            let turn = [Says(P::Working, ROOT), Says(end, ROOT)];
            let steps = [before, &turn].concat();
            assert_eq!(after(before).state(), FAILED, "{before:?}");
            assert_eq!(after(&steps).state(), expected, "{steps:?}");
        }
    }
}

/// Un informe repetido no es otro resultado: lo que ya se ha visto, visto está.
#[test]
fn repetir_un_informe_no_cambia_nada() {
    check(
        "terminado, tres veces",
        &[
            (Says(P::Done, ROOT), REVIEW, false),
            (Says(P::Done, ROOT), REVIEW, false),
            (Seen, S::Idle, false),
            (Says(P::Done, ROOT), S::Idle, false),
            // Pero esto sí es nuevo.
            (Says(P::Error, ROOT), FAILED, false),
            (Seen, S::Idle, false),
            (Says(P::Done, ROOT), REVIEW, false),
        ],
    );
    // Lo repite la raíz, y lo que un hijo acabó entre tanto sigue sin verse.
    check(
        "la raíz repite un final ya visto",
        &[
            (Says(P::Error, ROOT), FAILED, false),
            (Seen, S::Idle, false),
            (Says(P::Done, "hijo"), REVIEW, false),
            (Says(P::Error, ROOT), REVIEW, false),
            (Says(P::Idle, "hijo"), REVIEW, false),
            (Says(P::Error, ROOT), REVIEW, false),
        ],
    );
    check(
        "en reposo, después de verla",
        &[
            (Says(P::Working, ROOT), S::Working, true),
            (Says(P::Working, ROOT), S::Working, true),
            (Says(P::Idle, ROOT), REVIEW, false),
            (Says(P::Idle, ROOT), REVIEW, false),
            (Seen, S::Idle, false),
            (Says(P::Idle, ROOT), S::Idle, false),
        ],
    );
}

#[test]
fn esperar_al_usuario_no_es_acabar() {
    check(
        "trabajaba, espera y lo deja, sin que nadie mire",
        &[
            (Says(P::Working, ROOT), S::Working, true),
            (Blocked(None, ROOT), WAITS, false),
            (Says(P::Idle, ROOT), REVIEW, false),
        ],
    );
    check(
        "el usuario contesta y se va, y el «trabajando» de después se junta con el reposo",
        &[
            (Says(P::Working, ROOT), S::Working, true),
            (Blocked(ASKS, ROOT), PERMISSION, false),
            (Watched(true), PERMISSION, false),
            (Watched(false), PERMISSION, false),
            (Says(P::Idle, ROOT), REVIEW, false),
        ],
    );
    check(
        "esperaba nada más arrancar",
        &[
            (Blocked(Some(StatusKind::Auth), ROOT), AUTH, false),
            // Mirarla no contesta por el usuario.
            (Watched(true), AUTH, false),
            (Watched(false), AUTH, false),
            (Says(P::Idle, ROOT), S::Idle, false),
        ],
    );
}

#[test]
fn el_motivo_de_la_espera() {
    let permission = Some(StatusKind::Permission);
    let question = Some(StatusKind::Question);
    for (reports, expected) in [
        (&[(None, ROOT)][..], WAITS),
        (&[(permission, "a"), (permission, "b")], PERMISSION),
        (&[(permission, "a"), (question, "b")], WAITS),
        (&[(permission, "a"), (None, "b")], WAITS),
        (&[(permission, "a"), (question, ROOT)], QUESTION),
        // La raíz espera y no dice qué, y todos los que lo dicen están de acuerdo.
        (&[(permission, "a"), (None, ROOT)], PERMISSION),
    ] {
        let mut tracker = StatusTracker::new();
        for &(kind, id) in reports {
            take(&mut tracker, Blocked(kind, id));
        }
        assert_eq!(tracker.state(), expected, "{reports:?}");
        // Da igual el orden.
        let mut tracker = StatusTracker::new();
        for &(kind, id) in reports.iter().rev() {
            take(&mut tracker, Blocked(kind, id));
        }
        assert_eq!(tracker.state(), expected, "{reports:?}, al revés");
    }
    // Lo que lleve un informe que no es de espera no cuenta.
    let mut tracker = StatusTracker::new();
    tracker.report(&report(P::Working, permission, ROOT));
    assert_eq!(tracker.state(), S::Working);
}

#[test]
fn borrar_un_registro_borra_lo_que_cuelga_de_el_y_nada_mas() {
    let ids = ["a", "a/b", "a/b/c", "ab", "a.b", "b", "b/a"];
    for (cleared, left) in [
        ("a", &["ab", "a.b", "b", "b/a"][..]),
        ("a/b", &["a", "ab", "a.b", "b", "b/a"]),
        ("b/a", &["a", "a/b", "a/b/c", "ab", "a.b", "b"]),
        // No hace falta que el padre exista.
        ("z", &ids),
        (ROOT, &[]),
    ] {
        let mut tracker = StatusTracker::new();
        for id in [&[ROOT], &ids[..]].concat() {
            take(&mut tracker, Says(P::Working, id));
        }
        take(&mut tracker, Says(P::Clear, cleared));
        for id in left {
            assert!(tracker.is_anything_working(), "{cleared}: falta {id}");
            take(&mut tracker, Says(P::Idle, id));
        }
        let root_left = !cleared.is_empty();
        assert_eq!(tracker.is_anything_working(), root_left, "{cleared}");
    }
}

/// Quien borra todo no dice que haya terminado, y tampoco que esté en reposo.
#[test]
fn si_lo_borra_todo_deja_de_saberse() {
    check(
        "a mitad de un trabajo",
        &[
            (Says(P::Working, ROOT), S::Working, true),
            (Says(P::Clear, ROOT), S::Unknown, false),
            (Says(P::Idle, ROOT), S::Idle, false),
        ],
    );
    check(
        "en reposo",
        &[
            (Says(P::Idle, ROOT), S::Idle, false),
            (Says(P::Clear, ROOT), S::Unknown, false),
        ],
    );
    check(
        "cuando esperaba",
        &[
            (Blocked(ASKS, ROOT), PERMISSION, false),
            (Says(P::Clear, ROOT), S::Unknown, false),
        ],
    );
}

#[test]
fn al_acabar_el_proceso_no_queda_nada_trabajando() {
    let ended = S::Ended {
        exit_code: Some(-1_073_741_510),
    };
    check(
        "sale de golpe, y su último informe llega después",
        &[
            (Says(P::Working, ROOT), S::Working, true),
            (Blocked(ASKS, "hijo"), PERMISSION, true),
            (Ends(Code(-1_073_741_510)), ended, false),
            (Says(P::Working, ROOT), ended, false),
            (Blocked(ASKS, "hijo"), ended, false),
            (Watched(true), ended, false),
            (Watched(false), ended, false),
            // Un segundo final no cambia el primero.
            (Ends(Unknown), ended, false),
        ],
    );
    check(
        "la mata una señal",
        &[
            (Says(P::Working, ROOT), S::Working, true),
            (
                Ends(Signal(9)),
                S::Ended {
                    exit_code: Some(137),
                },
                false,
            ),
        ],
    );
    check(
        "terminada gana a lista para revisar",
        &[
            (Says(P::Done, ROOT), REVIEW, false),
            (Ends(Code(1)), S::Ended { exit_code: Some(1) }, false),
        ],
    );
}

#[test]
fn al_reanudarla_empieza_sin_estado_y_no_olvida_quien_mira() {
    check(
        "sin nadie mirando",
        &[
            (Says(P::Working, ROOT), S::Working, true),
            (Ends(Code(0)), S::Ended { exit_code: Some(0) }, false),
            (Starts, S::Unknown, false),
            // Nada de lo de antes cuenta: no trabajaba este proceso.
            (Says(P::Idle, ROOT), S::Idle, false),
            (Says(P::Done, ROOT), REVIEW, false),
        ],
    );
    check(
        "el usuario la reanuda y se queda mirando",
        &[
            (Ends(Code(1)), S::Ended { exit_code: Some(1) }, false),
            (Watched(true), S::Ended { exit_code: Some(1) }, false),
            (Starts, S::Unknown, false),
            (Says(P::Done, ROOT), S::Idle, false),
        ],
    );
}

#[test]
fn se_sabe_si_llego_a_trabajar() {
    let worked = |steps: &[Step<'_>]| after(steps).has_worked();
    let (yes, no) = (Some(true), Some(false));
    // Se cerró en el diálogo de confianza, o no llegó a pedírsele nada.
    let trust = "startup/trust";
    let closed = [Blocked(ASKS, trust), Says(P::Clear, trust), Ends(Unknown)];
    assert_eq!(worked(&closed), no);
    assert_eq!(worked(&[Says(P::Idle, ROOT), Ends(Code(0))]), no);
    // Un fallo sin haber trabajado no deja nada que reanudar.
    assert_eq!(worked(&[Says(P::Error, ROOT)]), no);
    // Lo que hace un hijo mientras la raíz está en reposo no es una conversación.
    let child = [Says(P::Idle, ROOT), Says(P::Working, "mcp")];
    assert_eq!(worked(&child), no);

    assert_eq!(worked(&[Says(P::Working, ROOT), Ends(Unknown)]), yes);
    let child = [Says(P::Working, "hijo"), Says(P::Idle, "hijo")];
    assert_eq!(worked(&child), yes);
    // El «trabajando» se juntó con lo que vino detrás.
    assert_eq!(worked(&[Says(P::Done, ROOT)]), yes);
    let cleared = [Says(P::Working, ROOT), Says(P::Clear, ROOT)];
    assert_eq!(worked(&cleared), yes);
}

/// De un agente que no cuenta su estado no se puede decir que no trabajó: puede haber una
/// conversación, y perderla sin decirlo sería peor que intentar reanudarla.
#[test]
fn de_un_agente_mudo_no_se_sabe_si_llego_a_trabajar() {
    let too_long = "a".repeat(129);
    for steps in [
        &[][..],
        &[Watched(true), Watched(false), Ends(Code(0))],
        // Lo que se ignora no cuenta.
        &[Ends(Code(0)), Says(P::Idle, ROOT)],
        &[Says(P::Working, &too_long)],
        // Lo que contó antes de volver a arrancar, tampoco.
        &[Says(P::Working, ROOT), Ends(Code(0)), Starts],
        &[Says(P::Idle, ROOT), Starts],
    ] {
        assert_eq!(after(steps).has_worked(), None, "{steps:?}");
    }
}

#[test]
fn con_identificadores_sin_fin_no_crece_sin_tope() {
    let max = StatusTracker::MAX_RECORDS;
    let mut tracker = StatusTracker::new();
    take(&mut tracker, Says(P::Working, ROOT));
    for number in 0..10 * max {
        take(&mut tracker, Says(P::Working, &format!("hijo/{number}")));
        assert!(tracker.records() <= max);
    }
    assert_eq!(tracker.records(), max);
    // La raíz sigue ahí, aunque haga mucho que no cuenta nada.
    take(&mut tracker, Says(P::Idle, "hijo/1"));
    assert_eq!(tracker.state(), S::Working);
    take(&mut tracker, Says(P::Done, ROOT));
    assert_eq!(
        (tracker.state(), tracker.is_anything_working()),
        (REVIEW, true)
    );
    // Y quedan los últimos que contaron algo.
    for number in (10 * max + 1 - max)..10 * max {
        take(&mut tracker, Says(P::Clear, &format!("hijo/{number}")));
    }
    assert!(!tracker.is_anything_working());

    // Lo que ya no cabe y nadie ha visto sigue pendiente de ver.
    let mut tracker = StatusTracker::new();
    take(&mut tracker, Says(P::Idle, ROOT));
    take(&mut tracker, Says(P::Error, "primero"));
    for number in 0..max {
        take(&mut tracker, Says(P::Idle, &format!("{number}")));
    }
    assert_eq!(tracker.state(), FAILED);
}

/// El que se va es el que hace más que no cuenta nada, y no el primero que se creó.
#[test]
fn quien_acaba_de_contar_algo_no_es_el_que_se_olvida() {
    let mut tracker = StatusTracker::new();
    take(&mut tracker, Says(P::Idle, ROOT));
    take(&mut tracker, Says(P::Working, "viejo"));
    take(&mut tracker, Blocked(ASKS, "segundo"));
    for number in 3..StatusTracker::MAX_RECORDS {
        take(&mut tracker, Says(P::Idle, &format!("{number}")));
    }
    assert_eq!(tracker.records(), StatusTracker::MAX_RECORDS);
    take(&mut tracker, Says(P::Working, "viejo"));
    let found = |tracker: &StatusTracker| (tracker.state(), tracker.is_anything_working());
    assert_eq!(found(&tracker), (PERMISSION, true));
    take(&mut tracker, Says(P::Idle, "uno más"));
    assert_eq!(tracker.records(), StatusTracker::MAX_RECORDS);
    // Se fue el segundo, y con él lo que pedía.
    assert_eq!(found(&tracker), (S::Idle, true));
}

#[test]
fn un_identificador_mas_largo_de_lo_que_dice_la_especificacion_se_ignora() {
    let mut tracker = StatusTracker::new();
    take(&mut tracker, Says(P::Working, &"a".repeat(129)));
    assert_eq!((tracker.state(), tracker.records()), (S::Unknown, 0));
    take(&mut tracker, Says(P::Working, &"a".repeat(128)));
    assert_eq!((tracker.state(), tracker.records()), (S::Working, 1));
    // Tampoco borra: podría ser el principio de otro.
    take(&mut tracker, Says(P::Clear, &"a".repeat(129)));
    assert_eq!(tracker.records(), 1);
}

/// xorshift64*: repetible, para que un fallo salga siempre.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        let number = self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32;
        usize::try_from(number).unwrap() % limit
    }

    fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.below(items.len())]
    }
}

/// Lo que se puede decir de una sesión sin mirar cómo está hecha: el último informe
/// de cada registro que sigue ahí, y una lista de lo que ha ido acabando.
#[derive(Default)]
struct Model {
    last: BTreeMap<String, P>,
    /// Lo que ha acabado desde que el usuario miró o empezó el turno: de quién, y si fue
    /// con un error. Sin nombre, lo de un registro que ya no está y el final de un turno.
    ends: Vec<(Option<String>, bool)>,
    in_turn: bool,
    watched: bool,
    ended: Option<Option<i32>>,
}

impl Model {
    fn take(&mut self, step: Step<'_>) {
        match step {
            Says(P::Clear, id) if self.ended.is_none() => {
                let below = format!("{id}/");
                let goes = |key: &str| id.is_empty() || key == id || key.starts_with(&below);
                self.last.retain(|key, _| !goes(key));
                for (name, _) in &mut self.ends {
                    // Lo que dijo la raíz sigue siendo lo que dijo la raíz.
                    name.take_if(|name| !name.is_empty() && goes(name));
                }
                self.in_turn &= !id.is_empty();
            }
            Says(said, id) if self.ended.is_none() => {
                let before = self.last.insert(id.to_owned(), said);
                let is_end = matches!(said, P::Done | P::Error);
                if is_end && before != Some(said) && !self.watched {
                    self.ends.retain(|(name, _)| name.as_deref() != Some(id));
                    self.ends.push((Some(id.to_owned()), said == P::Error));
                }
            }
            Blocked(_, id) if self.ended.is_none() => {
                self.last.insert(id.to_owned(), P::Blocked);
            }
            Seen => self.ends.clear(),
            Watched(watched) => {
                self.watched = watched;
                if watched {
                    self.ends.clear();
                }
            }
            Ends(exit) => {
                let code = match exit {
                    Code(code) => Some(code),
                    Signal(signal) => Some(128 + signal),
                    Unknown => None,
                };
                self.ended.get_or_insert(code);
                self.restart();
            }
            Starts => {
                self.ended = None;
                self.restart();
            }
            Says(..) | Blocked(..) => {}
        }
        if self.turn_is(P::Working) {
            if !self.in_turn {
                self.ends.clear();
            }
            self.in_turn = true;
        } else if self.in_turn && !self.turn_is(P::Blocked) {
            self.in_turn = false;
            if !self.watched {
                self.ends.push((None, false));
            }
        }
    }

    fn restart(&mut self) {
        self.last.clear();
        self.ends.clear();
        self.in_turn = false;
    }

    fn any(&self, state: P) -> bool {
        self.last.values().any(|&it| it == state)
    }

    fn turn_is(&self, state: P) -> bool {
        let root = self.last.get(ROOT);
        root.map_or_else(|| self.any(state), |&root| root == state)
    }

    /// `before` es el estado anterior a ese paso, y `is_new`, si es un final que no
    /// repite lo último que dijo ese registro.
    fn check(&self, tracker: &StatusTracker, before: S, step: Step<'_>, is_new: bool) {
        let state = tracker.state();
        assert_eq!(tracker.records(), self.last.len());
        assert_eq!(tracker.is_anything_working(), self.any(P::Working));
        if let Some(exit_code) = self.ended {
            assert_eq!(state, S::Ended { exit_code });
            return;
        }
        if self.any(P::Blocked) {
            assert!(matches!(state, S::NeedsAnswer { .. }), "{state:?}");
            return;
        }
        if self.turn_is(P::Working) {
            assert_eq!(state, S::Working);
            return;
        }
        let root = self
            .ends
            .iter()
            .find(|(name, _)| name.as_deref() == Some(ROOT));
        let any_failed = self.ends.iter().any(|&(_, failed)| failed);
        let failed = root.map_or(any_failed, |&(_, failed)| failed);
        let expected = match (self.ends.is_empty(), self.last.is_empty()) {
            (false, _) => S::ReadyForReview { failed },
            (true, true) => S::Unknown,
            (true, false) => S::Idle,
        };
        assert_eq!(state, expected);
        // Y sin fiarse de la lista: si nadie la ha mirado, lo que acaba no se pierde, y lo
        // que había que ver sigue.
        if self.watched || matches!(step, Seen) {
            assert!(self.ends.is_empty());
            return;
        }
        let forgets = matches!(step, Says(P::Clear, ROOT) | Starts);
        let stopped = before == S::Working && !forgets;
        let kept = matches!(before, S::ReadyForReview { .. }) && !matches!(step, Starts);
        if is_new || stopped || kept {
            assert!(matches!(state, S::ReadyForReview { .. }), "{state:?}");
        }
    }
}

#[test]
fn ninguna_secuencia_al_azar_la_rompe() {
    const IDS: [&str; 6] = [ROOT, "a", "a/b", "a/b/c", "ab", "b"];
    const SAID: [P; 5] = [P::Idle, P::Working, P::Done, P::Error, P::Clear];
    const KINDS: [Option<StatusKind>; 4] = [
        None,
        Some(StatusKind::Permission),
        Some(StatusKind::Question),
        Some(StatusKind::Auth),
    ];
    for seed in 1..=2_000 {
        let mut random = Random(seed);
        let mut tracker = StatusTracker::new();
        let mut model = Model::default();
        let mut steps = Vec::new();
        for _ in 0..60 {
            let id = random.pick(&IDS);
            let step = match random.below(40) {
                0..=25 => Says(random.pick(&SAID), id),
                26..=31 => Blocked(random.pick(&KINDS), id),
                32..=34 => Watched(random.below(2) == 0),
                35..=37 => Seen,
                38 => Ends(random.pick(&[Unknown, Code(0), Signal(9)])),
                _ => Starts,
            };
            steps.push(step);
            let before = tracker.state();
            let is_new = match step {
                Says(said @ (P::Done | P::Error), id) => model.last.get(id) != Some(&said),
                _ => false,
            };
            take(&mut tracker, step);
            model.take(step);
            let check = || model.check(&tracker, before, step, is_new);
            let checked = std::panic::catch_unwind(check);
            assert!(checked.is_ok(), "semilla {seed}: {steps:?}");
            // Contar lo mismo dos veces seguidas no es contar nada nuevo.
            if matches!(step, Says(..) | Blocked(..)) {
                let found = |it: &StatusTracker| (it.state(), it.has_worked());
                let once = found(&tracker);
                take(&mut tracker, step);
                assert_eq!(found(&tracker), once, "semilla {seed}: {steps:?}");
            }
        }
    }
}
