//! La entrada aleatoria con el juguete.

use std::time::Instant;

use tg_testkit::{FuzzConfig, FuzzFailure, Op, Rng, SEED_VAR, fuzz, script};
use tg_vt::{GridSize, TerminalBackend};

use crate::toy::{Flaw, every_other, flawed, toy};

/// Lo que se escribe cuando la pasada corta repite una sola semilla.
const ONE_SEED: &str = "pasada corta con una sola semilla, la";

/// El fallo de la pasada corta con los backends de `new_backend`.
fn short_failure(
    mut new_backend: impl FnMut(GridSize) -> tg_vt::Result<Box<dyn TerminalBackend>>,
) -> FuzzFailure {
    match fuzz(&FuzzConfig::short(), &mut new_backend) {
        Ok(summary) => panic!("la pasada corta no encuentra el fallo: {summary:?}"),
        Err(failure) => failure,
    }
}

/// FNV-1a de 64 bits.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[test]
fn el_generador_da_la_secuencia_de_splitmix64() {
    // Los tres primeros números de SplitMix64 con la semilla 0, los de la
    // implementación de referencia.
    let mut rng = Rng::new(0);
    assert_eq!(
        [rng.next_u64(), rng.next_u64(), rng.next_u64()],
        [
            0xE220_A839_7B1D_CDAF,
            0x6E78_9E6A_A1B9_65F4,
            0x06C4_5D18_8009_454F
        ]
    );
}

#[test]
fn la_misma_semilla_da_el_mismo_guion_en_todos_los_sistemas() {
    assert_eq!(script(7, 300), script(7, 300));
    assert_ne!(script(7, 300), script(8, 300));
    assert_eq!(script(7, 300).ops.len(), 300);
    // La huella del guion de la semilla 12345, con 400 operaciones. Si
    // cambia, cambió el generador, y las semillas de los fallos anotados ya
    // no dan el mismo guion.
    let json = serde_json::to_vec(&script(12_345, 400)).unwrap();
    assert_eq!(
        fnv1a(&json),
        FINGERPRINT,
        "huella nueva: {:#018x}",
        fnv1a(&json)
    );
}

const FINGERPRINT: u64 = 0x6f4e_0a6d_2493_019d;

#[test]
fn los_guiones_mezclan_todo_lo_que_tienen_que_mezclar() {
    let mut feeds = 0;
    let mut resizes = 0;
    let mut ticks = 0;
    let mut inputs = 0;
    let mut checkpoints = 0;
    let mut invalid_utf8 = 0;
    let mut escapes = 0;
    for seed in 0..24 {
        for op in script(seed, 160).ops {
            match op {
                Op::Feed(bytes) => {
                    feeds += 1;
                    invalid_utf8 += usize::from(std::str::from_utf8(&bytes).is_err());
                    escapes += usize::from(bytes.contains(&0x1b));
                }
                Op::Resize { cols, rows } => {
                    resizes += 1;
                    assert!(cols > 0 && rows > 0);
                }
                Op::Tick(ms) => {
                    ticks += 1;
                    assert!(ms <= 200);
                }
                Op::Input(_) => inputs += 1,
                Op::Checkpoint => checkpoints += 1,
            }
        }
    }
    for (what, count) in [
        ("feed", feeds),
        ("resize", resizes),
        ("tick", ticks),
        ("entrada", inputs),
        ("punto de comparación", checkpoints),
        ("feed que no es UTF-8", invalid_utf8),
        ("feed con ESC", escapes),
    ] {
        assert!(count >= 50, "solo {count} de «{what}»");
    }
}

/// La pasada corta, o solo la semilla de `TG_TESTKIT_SEED` si está puesta:
/// es el test que se repite para ver un fallo con una semilla.
#[test]
fn la_pasada_corta_con_el_juguete_no_encuentra_nada() {
    let config = FuzzConfig::short().with_seed_from_env().unwrap();
    let started = Instant::now();
    let summary = fuzz(&config, &mut toy).unwrap_or_else(|failure| panic!("{failure}"));
    let elapsed = started.elapsed();
    if config.seeds == 1 {
        eprintln!("{ONE_SEED} {}: {summary:?}", config.first_seed);
        return;
    }
    assert_eq!(summary.seeds, 24);
    assert_eq!(summary.ops, 24 * 160);
    assert!(summary.compared > 24, "{summary:?}");
    // Hay retenciones, así que el reloj avanza y las vence: sin `tick` no
    // habría ninguna.
    assert!(summary.skipped_held > 0, "{summary:?}");
    eprintln!("pasada corta: {summary:?} en {elapsed:?}");
}

#[test]
fn la_variable_de_la_semilla_repite_solo_esa() {
    // Los tests no pueden poner una variable de entorno en su proceso: se
    // vuelve a lanzar este mismo ejecutable, solo con la pasada corta.
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "fuzz::la_pasada_corta_con_el_juguete_no_encuentra_nada",
            "--exact",
            "--nocapture",
            "--test-threads",
            "1",
        ])
        .env(SEED_VAR, "3")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stdout}\n{stderr}");
    assert!(stdout.contains("1 passed"), "{stdout}\n{stderr}");
    assert!(
        stderr.contains(&format!("{ONE_SEED} 3: FuzzSummary {{ seeds: 1,")),
        "{stdout}\n{stderr}"
    );
}

#[test]
fn un_backend_que_cambia_a_otro_tamano_se_encuentra() {
    // Los tres backends lo hacen igual de mal: lo ve el tamaño pedido.
    let failure = short_failure(flawed(Flaw::ResizeToWrongSize));
    let message = failure.to_string();
    assert!(message.contains("el último tamaño pedido es"), "{message}");
    assert!(
        failure
            .op
            .as_ref()
            .is_some_and(|(_, op)| op.starts_with("resize a ")),
        "{message}"
    );
}

#[test]
fn dos_backends_que_no_dan_lo_mismo_se_encuentran_por_lo_que_dan() {
    // Uno de cada dos backends tiene el fallo, así que los tres carriles no
    // coinciden: cada fallo toca una sola cosa, y el mensaje la nombra.
    let table = [
        (Flaw::ExtraReply, "las respuestas al PTY de «"),
        (Flaw::MissingEvent, "los eventos de «"),
        (Flaw::BadKey, "los bytes de entrada de «"),
        (Flaw::BoundsOffByOne, "line_bounds de «"),
        (Flaw::TextLosesFirstLine, "el texto guardado de «"),
        (Flaw::HoldNeverExpires, "no coinciden en si retienen"),
    ];
    for (flaw, part) in table {
        let message = short_failure(every_other(flaw)).to_string();
        assert!(
            message.contains(part),
            "{flaw:?}: falta «{part}» en: {message}"
        );
    }
}

#[test]
fn un_caracter_partido_que_se_pierde_lo_ve_el_backend_que_junta() {
    // Los otros dos reciben los mismos trozos y lo pierden igual. Se ve en la
    // pantalla o, si ya subió al historial, en el texto guardado.
    let message = short_failure(flawed(Flaw::SplitUtf8Lost)).to_string();
    assert!(
        message.contains("«juntando» no pinta lo mismo que «paso a paso»")
            || message.contains("el texto guardado de «juntando» no es el de «paso a paso»"),
        "{message}"
    );
}

#[test]
fn un_parcial_que_solo_trae_el_ultimo_feed_lo_ve_el_contrato() {
    // Los carriles piden un fotograma tras cada operación o uno completo, y
    // no lo ven; el contrato pide parciales cada dos o tres trozos.
    let failure = short_failure(flawed(Flaw::PartialOnlyLastFeed));
    let message = failure.to_string();
    assert!(failure.op.is_none(), "{message}");
    assert!(message.contains("con los primeros"), "{message}");
}

#[test]
fn un_fotograma_completo_que_no_cumple_sus_invariantes_se_dice_asi() {
    let message = short_failure(flawed(Flaw::InvalidFullFrame)).to_string();
    assert!(
        message.contains("por lotes: el fotograma no cumple sus invariantes"),
        "{message}"
    );
}

#[test]
fn una_retencion_que_no_vence_se_encuentra_al_final() {
    // Los tres retienen igual y no se comparan mientras retienen: al final
    // se les da la hora del plazo, y ninguno puede seguir reteniendo.
    let message = short_failure(flawed(Flaw::HoldNeverExpires)).to_string();
    assert!(message.contains("sigue reteniendo"), "{message}");
}

#[test]
fn un_panico_dice_la_semilla_la_operacion_y_como_repetirla() {
    let failure = fuzz(&FuzzConfig::short(), &mut flawed(Flaw::PanicsOnStrayByte)).unwrap_err();
    let message = failure.to_string();
    assert!(message.contains("entró en pánico"), "{message}");
    assert!(message.contains("0x9c suelto"), "{message}");
    assert!(failure.op.is_some(), "{message}");
    assert!(
        message.contains(&format!("{SEED_VAR}={}", failure.seed)),
        "{message}"
    );
    // La misma semilla sola falla igual.
    let one = FuzzConfig::short()
        .with_seed(Some(std::ffi::OsStr::new(&failure.seed.to_string())))
        .unwrap();
    let again = fuzz(&one, &mut flawed(Flaw::PanicsOnStrayByte)).unwrap_err();
    assert_eq!(again, failure);
}

#[test]
fn un_fotograma_que_no_cumple_sus_invariantes_se_encuentra() {
    let failure = fuzz(
        &FuzzConfig::short(),
        &mut flawed(Flaw::CursorEscapesOnResize),
    )
    .unwrap_err();
    let message = failure.to_string();
    assert!(message.contains("no cumple sus invariantes"), "{message}");
    assert!(
        failure
            .op
            .as_ref()
            .is_some_and(|(_, op)| op.starts_with("resize a ")),
        "{message}"
    );
}

#[test]
fn unos_parciales_que_pierden_una_fila_se_encuentran() {
    let failure = fuzz(
        &FuzzConfig::short(),
        &mut flawed(Flaw::PartialMissesLastRow),
    )
    .unwrap_err();
    let message = failure.to_string();
    assert!(
        message.contains("no pinta lo mismo que «paso a paso»")
            || message.contains("snapshot_reflects"),
        "{message}"
    );
}

#[test]
fn una_respuesta_de_mas_no_cambia_nada_entre_los_tres_backends() {
    // Los tres backends tienen el mismo fallo, así que la entrada aleatoria
    // no lo ve: es cosa del corpus.
    fuzz(&FuzzConfig::short(), &mut flawed(Flaw::ExtraReply)).unwrap();
}
