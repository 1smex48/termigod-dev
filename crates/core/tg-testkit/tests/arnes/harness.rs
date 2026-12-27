//! El arnés con el juguete: lo que sabe hacer pasa, y cada fallo puesto a
//! propósito se encuentra en su caso.

use tg_testkit::{CELL_PX, KnownFailure, Source, Step, check_outcome, run_case, verify_corpus};
use tg_vt::contract;

use crate::support::{TOY_SKIPS, assert_one_problem, case_named, harness_case, toy_cases};
use crate::toy::{Flaw, flawed, toy, with_history};

/// Los problemas que da el caso `name` en un juguete con el fallo `flaw`.
fn problems_with(flaw: Flaw, name: &str) -> Vec<String> {
    let case = case_named(name);
    match verify_corpus(std::slice::from_ref(&case), &mut flawed(flaw), None, &[]) {
        Ok(summary) => panic!("«{name}» pasa con el fallo {flaw:?}: {summary:?}"),
        Err(failure) => failure.problems,
    }
}

#[test]
fn el_juguete_cumple_todos_los_casos_que_sabe_hacer() {
    let cases = toy_cases();
    let summary =
        verify_corpus(&cases, &mut toy, None, &[]).unwrap_or_else(|failure| panic!("{failure}"));
    assert_eq!(summary.cases, 65);
    assert_eq!(
        (summary.passed, summary.known_failures),
        (summary.checks, 0)
    );
    let from_s3 = cases
        .iter()
        .filter(|case| case.source == Source::S3)
        .count();
    assert_eq!((from_s3, cases.len() - from_s3), (59, 6));
    eprintln!(
        "el juguete ejecuta {} casos ({from_s3} de S3), con {} comprobaciones",
        summary.cases, summary.checks
    );
}

#[test]
fn los_casos_que_el_juguete_no_sabe_hacer_fallan_en_el() {
    // Si uno empezara a pasar, sobraría en la lista.
    for (name, why) in TOY_SKIPS {
        let case = case_named(name);
        let fails = match run_case(&case, &mut toy) {
            Err(_) => true,
            Ok(outcome) => !check_outcome(&case, &outcome).is_empty(),
        };
        assert!(
            fails,
            "«{name}» pasa en el juguete, que {why}: sobra en TOY_SKIPS"
        );
    }
}

#[test]
fn una_respuesta_que_falta_se_encuentra() {
    let problems = problems_with(Flaw::MissingReply, "atributos-del-dispositivo");
    assert_one_problem(
        &problems,
        &[
            "«atributos-del-dispositivo»",
            "respuesta: contesta con CSI ? ... c",
            "salió (nada)",
        ],
    );
}

#[test]
fn una_respuesta_que_sobra_se_encuentra() {
    let problems = problems_with(Flaw::ExtraReply, "posicion-del-cursor");
    assert_one_problem(
        &problems,
        &[
            "«posicion-del-cursor»",
            "responde ESC[1;4R",
            "salió ESC[1;4RESC[1;4R",
        ],
    );
}

#[test]
fn un_evento_que_falta_se_encuentra() {
    let problems = problems_with(Flaw::MissingEvent, "campana");
    assert_one_problem(&problems, &["«campana»", "evento Bell", "salió []"]);
}

#[test]
fn una_tecla_mal_codificada_se_encuentra() {
    // El fallo cambia la flecha arriba con y sin modificadores: son dos
    // comprobaciones.
    let problems = problems_with(Flaw::BadKey, "kitty-apagado");
    assert_eq!(
        problems,
        [
            "caso «kitty-apagado», paso «4: entrada «Arriba»»: no se cumple «Arriba manda ESC[A»; salió ESC[B",
            "caso «kitty-apagado», paso «5: entrada «Ctrl+Arriba»»: no se cumple «Ctrl+Arriba manda ESC[1;5A»; salió ESC[1;5B",
        ]
    );
}

#[test]
fn una_retencion_que_no_vence_se_encuentra() {
    let problems = problems_with(Flaw::HoldNeverExpires, "sync-sin-cerrar-vence");
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("tras el paso 7, no hay plazo")),
        "{problems:#?}"
    );
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("fotograma 3: a t0 + 150ms vence")),
        "{problems:#?}"
    );
}

#[test]
fn un_fotograma_que_no_cumple_sus_invariantes_para_el_caso_en_su_paso() {
    let problems = problems_with(Flaw::CursorEscapesOnResize, "menos-filas");
    assert_one_problem(
        &problems,
        &["«menos-filas»", "paso «final»", "no cumple sus invariantes"],
    );
}

#[test]
fn un_backend_que_cambia_a_otro_tamano_se_encuentra() {
    // «mas-filas» no tiene comprobaciones propias del tamaño: lo ve el arnés.
    let problems = problems_with(Flaw::ResizeToWrongSize, "mas-filas");
    assert_one_problem(
        &problems,
        &[
            "«mas-filas»",
            "paso «final»",
            "el fotograma mide 21x10",
            "el último tamaño pedido es 20x10",
        ],
    );
    // También en un fotograma que pide el caso.
    let case = harness_case(
        "crece-y-pinta",
        (10, 3),
        vec![
            Step::Resize { cols: 12, rows: 4 },
            Step::Frame,
            Step::Feed(b"x".to_vec()),
        ],
    );
    run_case(&case, &mut toy).unwrap();
    let error = run_case(&case, &mut flawed(Flaw::ResizeToWrongSize)).unwrap_err();
    assert_eq!(error.step.as_deref(), Some("1: fotograma"), "{error}");
    assert!(error.detail.contains("13x4"), "{error}");
}

#[test]
fn un_primer_fotograma_parcial_se_encuentra() {
    let error = run_case(&case_named("titulo"), &mut flawed(Flaw::FirstFramePartial)).unwrap_err();
    assert_eq!(error.step.as_deref(), Some("final"), "{error}");
    assert!(
        error.detail.contains("el primer fotograma es parcial"),
        "{error}"
    );
}

#[test]
fn un_fotograma_completo_que_no_cumple_sus_invariantes_se_dice_asi() {
    // Los parciales están bien: solo el `Full` del final deja el cursor fuera.
    let error = run_case(&case_named("titulo"), &mut flawed(Flaw::InvalidFullFrame)).unwrap_err();
    assert_eq!(error.step.as_deref(), Some("final"), "{error}");
    assert!(
        error
            .detail
            .contains("el fotograma completo no cumple sus invariantes"),
        "{error}"
    );
}

#[test]
fn los_eventos_se_leen_en_el_paso_en_que_salen() {
    let case = harness_case(
        "campanas",
        (10, 3),
        vec![
            Step::Feed(b"\x07".to_vec()),
            Step::Feed(b"x".to_vec()),
            Step::Feed(b"\x07\x07".to_vec()),
        ],
    );
    let outcome = run_case(&case, &mut toy).unwrap();
    let counts: Vec<usize> = outcome.all_steps().map(|step| step.events.len()).collect();
    assert_eq!(counts, [1, 0, 2, 0]);
}

#[test]
fn unos_parciales_que_no_suman_lo_mismo_que_uno_completo_se_encuentran() {
    let case = harness_case(
        "parcial-sin-la-ultima-fila",
        (10, 3),
        vec![
            Step::Feed(b"a".to_vec()),
            Step::Frame,
            Step::Feed(b"\x1b[3;1Hz".to_vec()),
        ],
    );
    run_case(&case, &mut toy).unwrap();
    let error = run_case(&case, &mut flawed(Flaw::PartialMissesLastRow)).unwrap_err();
    assert_eq!(error.step.as_deref(), Some("final"));
    assert!(
        error
            .detail
            .contains("fila 2, columna 0: se esperaba 'z' y salió ' '"),
        "{error}"
    );
}

#[test]
fn una_excepcion_conocida_no_cuenta_como_fallo_y_si_sobra_se_dice() {
    let case = case_named("campana");
    let known = [KnownFailure {
        case: "campana",
        check: "evento Bell",
        reason: "el juguete roto no avisa de la campana",
    }];
    let summary = verify_corpus(
        std::slice::from_ref(&case),
        &mut flawed(Flaw::MissingEvent),
        None,
        &known,
    )
    .unwrap();
    assert_eq!(
        (summary.checks, summary.passed, summary.known_failures),
        (1, 0, 1)
    );

    let failure = verify_corpus(std::slice::from_ref(&case), &mut toy, None, &known).unwrap_err();
    assert_one_problem(
        &failure.problems,
        &["«campana»", "sobra la excepción «evento Bell»"],
    );

    // Una excepción de un caso que no se ejecutó no se cuenta como sobrante:
    // el backend puede ejecutar solo una parte del corpus.
    let other = case_named("titulo");
    verify_corpus(std::slice::from_ref(&other), &mut toy, None, &known).unwrap();
}

#[test]
fn una_excepcion_de_un_caso_que_no_existe_se_dice() {
    // Mal escrita, o de un caso al que se cambió el nombre.
    let known = [KnownFailure {
        case: "campanita",
        check: "evento Bell",
        reason: "el juguete roto no avisa de la campana",
    }];
    let failure = verify_corpus(&[case_named("campana")], &mut toy, None, &known).unwrap_err();
    assert_one_problem(
        &failure.problems,
        &["«campanita»", "«evento Bell»", "no está en el corpus"],
    );
}

#[test]
fn un_backend_que_no_se_puede_crear_o_un_caso_mal_formado_se_dicen_sin_parar() {
    let mut broken = |_size| -> tg_vt::Result<Box<dyn tg_vt::TerminalBackend>> {
        Err(tg_vt::Error::new("crear", "no hay núcleo"))
    };
    let cases = [case_named("campana"), case_named("titulo")];
    let failure = verify_corpus(&cases, &mut broken, None, &[]).unwrap_err();
    assert_eq!(failure.problems.len(), 2, "{failure}");
    assert!(
        failure.problems[0].contains("no se pudo crear el backend"),
        "{failure}"
    );
    assert_eq!(failure.summary.cases, 2);

    let mut bad = case_named("campana");
    bad.name = "mal nombre";
    let failure = verify_corpus(&[bad], &mut toy, None, &[]).unwrap_err();
    assert_one_problem(&failure.problems, &["«mal nombre» no vale"]);
}

#[test]
fn un_panico_del_backend_se_dice_con_su_caso() {
    let case = harness_case(
        "byte-suelto",
        (10, 3),
        vec![Step::Feed(vec![b'a', 0x9c, b'b'])],
    );
    run_case(&case, &mut toy).unwrap();
    let failure = verify_corpus(
        std::slice::from_ref(&case),
        &mut flawed(Flaw::PanicsOnStrayByte),
        None,
        &[],
    )
    .unwrap_err();
    assert_one_problem(
        &failure.problems,
        &["«byte-suelto»", "entró en pánico", "0x9c suelto"],
    );
}

#[test]
fn ejecutar_un_caso_dos_veces_da_lo_mismo() {
    for name in ["sync-sin-cerrar-vence", "historial", "osc133-ciclo", "cjk"] {
        let case = case_named(name);
        let first = run_case(&case, &mut toy).unwrap();
        let second = run_case(&case, &mut toy).unwrap();
        assert_eq!(first, second, "{name}");
    }
}

#[test]
fn el_reloj_del_caso_es_falso_y_los_plazos_se_cuentan_desde_t0() {
    let case = case_named("sync-sin-cerrar-vence");
    let outcome = run_case(&case, &mut toy).unwrap();
    let deadlines: Vec<Option<u128>> = outcome
        .steps
        .iter()
        .map(|step| step.deadline.map(|deadline| deadline.as_millis()))
        .collect();
    let held = Some(150);
    assert_eq!(
        deadlines,
        [None, None, None, held, held, held, held, None, None, None]
    );
}

#[test]
fn el_texto_guardado_del_historial_lleno_conserva_la_numeracion() {
    let case = case_named("historial-lleno");
    let outcome = run_case(&case, &mut toy).unwrap();
    assert_eq!(outcome.line_bounds.first, 1_996);
    assert!(check_outcome(&case, &outcome).is_empty());
    // Con un historial más corto también se cumple: lo que se comprueba no
    // depende de cuántas líneas conserva el núcleo.
    let outcome = run_case(&case, &mut with_history(100)).unwrap();
    assert_eq!(outcome.line_bounds.first, 11_896);
    assert!(check_outcome(&case, &outcome).is_empty());
}

#[test]
fn el_juguete_cumple_las_reglas_del_contrato_de_tg_vt() {
    contract::replies_from_first_byte(toy).unwrap();
    contract::snapshot_reflects_everything_fed(toy).unwrap();
    contract::sync_hold_delivers_no_new_rows(toy).unwrap();
    contract::tick_expires_sync_hold(toy).unwrap();
    let size = tg_vt::GridSize::new(20, 4).unwrap();
    contract::snapshot_reflects_script(toy, size, &[b"hola\r\n", b"\x1b[2J", b"mundo"]).unwrap();
    // Una retención que no vence la ve el contrato.
    assert!(contract::tick_expires_sync_hold(flawed(Flaw::HoldNeverExpires)).is_err());
    assert_eq!(CELL_PX.width(), 8);
}
