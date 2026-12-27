//! Los archivos esperados, en una carpeta temporal: cuándo se escriben,
//! cómo se comparan y qué dicen cuando no coinciden.

use std::ffi::OsStr;

use tg_testkit::{
    Bytes, Case, CaseRecord, Expectations, FILE_CHECK, FrameRecord, InputExpect, InputProbe,
    KnownFailure, Mismatch, Outcome, Step, UPDATE_VAR, UpdateMode, cases, default_dir, run_case,
    verify_corpus,
};
use tg_vt::{Color, GridSize, InputEvent, Key, KeyAction, KeyEvent, Modifiers};

use crate::support::{TempDir, assert_one_problem, case_named, harness_case, toy_cases};
use crate::toy::{Flaw, flawed, toy};

#[test]
fn sin_la_variable_un_archivo_que_falta_hace_fallar_y_no_se_escribe() {
    let dir = TempDir::new("falta");
    let expectations = Expectations::new(dir.path(), UpdateMode::Compare);
    let case = case_named("titulo");
    let outcome = run_case(&case, &mut toy).unwrap();
    let mismatch = expectations.check(&case, &outcome).unwrap_err();
    assert!(matches!(mismatch, Mismatch::Missing { .. }), "{mismatch}");
    assert_eq!(mismatch.case(), "titulo");
    assert_eq!(mismatch.path(), dir.path().join("titulo.json"));
    let message = mismatch.to_string();
    assert!(message.contains(&format!("{UPDATE_VAR}=1")), "{message}");
    assert!(
        message.contains("$env:TG_TESTKIT_UPDATE = '1'"),
        "{message}"
    );
    assert!(dir.files().is_empty());
}

#[test]
fn con_la_variable_se_escribe_y_falla_igual_y_despues_coincide() {
    let dir = TempDir::new("escribe");
    let write = Expectations::new(dir.path(), UpdateMode::Write);
    let compare = Expectations::new(dir.path(), UpdateMode::Compare);
    let case = case_named("sgr");
    let outcome = run_case(&case, &mut toy).unwrap();

    let written = write.check(&case, &outcome).unwrap_err();
    assert!(matches!(written, Mismatch::Written { .. }), "{written}");
    assert!(written.to_string().contains("faltaba"), "{written}");
    assert_eq!(dir.files(), ["sgr.json"]);
    let bytes = std::fs::read(dir.path().join("sgr.json")).unwrap();
    assert!(bytes.ends_with(b"}\n"));
    assert!(!bytes.contains(&b'\r'));
    assert!(!bytes.starts_with(&[0xEF, 0xBB, 0xBF]));

    compare.check(&case, &outcome).unwrap();
    // Uno que coincide no se toca, ni con la variable.
    write.check(&case, &outcome).unwrap();
    assert_eq!(std::fs::read(dir.path().join("sgr.json")).unwrap(), bytes);
}

#[test]
fn la_comparacion_no_depende_del_final_de_linea() {
    let dir = TempDir::new("crlf");
    let write = Expectations::new(dir.path(), UpdateMode::Write);
    let compare = Expectations::new(dir.path(), UpdateMode::Compare);
    let case = case_named("osc133-ciclo");
    let outcome = run_case(&case, &mut toy).unwrap();
    write.check(&case, &outcome).unwrap_err();
    let path = dir.path().join("osc133-ciclo.json");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace('\n', "\r\n")).unwrap();
    compare.check(&case, &outcome).unwrap();
}

#[test]
fn una_celda_distinta_se_dice_con_su_paso_su_fila_y_su_columna_sin_volcar_el_fotograma() {
    let dir = TempDir::new("celda");
    let case = case_named("sgr");
    let good = run_case(&case, &mut toy).unwrap();
    Expectations::new(dir.path(), UpdateMode::Write)
        .check(&case, &good)
        .unwrap_err();

    // Las comprobaciones propias de «sgr» no miran el carácter de la «E»:
    // lo ve el archivo esperado.
    let compare = Expectations::new(dir.path(), UpdateMode::Compare);
    let failure = verify_corpus(
        std::slice::from_ref(&case),
        &mut flawed(Flaw::WrongCell),
        Some(&compare),
        &[],
    )
    .unwrap_err();
    assert_eq!(failure.problems.len(), 1, "{failure}");
    let message = &failure.problems[0];
    assert!(
        message.starts_with("caso «sgr», comparado con "),
        "{message}"
    );
    assert!(
        message
            .ends_with("paso «final»: fotograma: fila 0, columna 4: se esperaba 'E' y salió 'e'"),
        "{message}"
    );
    assert!(
        message.len() < 300 + dir.path().as_os_str().len(),
        "{message}"
    );
}

#[test]
fn una_respuesta_distinta_se_dice_con_su_paso() {
    let dir = TempDir::new("respuesta");
    let case = case_named("posicion-del-cursor");
    let good = run_case(&case, &mut toy).unwrap();
    Expectations::new(dir.path(), UpdateMode::Write)
        .check(&case, &good)
        .unwrap_err();
    let bad = run_case(&case, &mut flawed(Flaw::ExtraReply)).unwrap();
    let mismatch = Expectations::new(dir.path(), UpdateMode::Compare)
        .check(&case, &bad)
        .unwrap_err();
    let message = mismatch.to_string();
    assert!(
        message.ends_with("paso «0: feed abcESC[6n»: respuestas al PTY: se esperaba ESC[1;4R y salió ESC[1;4RESC[1;4R"),
        "{message}"
    );
}

#[test]
fn un_archivo_mal_formado_o_de_un_caso_que_cambio_se_dice() {
    let dir = TempDir::new("mal");
    let compare = Expectations::new(dir.path(), UpdateMode::Compare);
    let case = case_named("titulo");
    let outcome = run_case(&case, &mut toy).unwrap();
    std::fs::write(dir.path().join("titulo.json"), "{").unwrap();
    let mismatch = compare.check(&case, &outcome).unwrap_err();
    assert!(
        matches!(mismatch, Mismatch::Unreadable { .. }),
        "{mismatch}"
    );

    // Un campo que no existe no se acepta: no se puede colar nada.
    Expectations::new(dir.path(), UpdateMode::Write)
        .check(&case, &outcome)
        .unwrap_err();
    let path = dir.path().join("titulo.json");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replacen('{', "{\"sobra\": 1,", 1)).unwrap();
    let mismatch = compare.check(&case, &outcome).unwrap_err();
    assert!(
        matches!(mismatch, Mismatch::Unreadable { .. }),
        "{mismatch}"
    );

    // El archivo de otro caso, o de una versión anterior del caso.
    Expectations::new(dir.path(), UpdateMode::Write)
        .check(&case, &outcome)
        .unwrap_err();
    let mut changed = case_named("titulo");
    changed
        .steps
        .insert(0, tg_testkit::Step::Feed(b"x".to_vec()));
    let outcome = run_case(&changed, &mut toy).unwrap();
    let mismatch = compare.check(&changed, &outcome).unwrap_err();
    assert!(
        mismatch
            .to_string()
            .contains("el caso cambió, y el archivo hay que escribirlo otra vez"),
        "{mismatch}"
    );
}

#[test]
fn todo_lo_que_hace_el_juguete_va_y_vuelve_por_los_archivos() {
    let dir = TempDir::new("todo");
    let cases = toy_cases();
    let write = Expectations::new(dir.path(), UpdateMode::Write);
    let failure = verify_corpus(&cases, &mut toy, Some(&write), &[]).unwrap_err();
    assert_eq!(failure.problems.len(), cases.len());
    assert!(
        failure
            .problems
            .iter()
            .all(|problem| problem.contains("se escribió"))
    );
    let compare = Expectations::new(dir.path(), UpdateMode::Compare);
    verify_corpus(&cases, &mut toy, Some(&compare), &[])
        .unwrap_or_else(|failure| panic!("{failure}"));
}

/// Un caso que deja de todo en su archivo: respuestas, eventos, una
/// entrada, plazos, una retención, colores, una fila partida, título e
/// historial.
fn rich_case() -> Case {
    let up = KeyEvent {
        key: Key::ArrowUp,
        mods: Modifiers::NONE,
        consumed_mods: Modifiers::NONE,
        text: None,
        unshifted: None,
        action: KeyAction::Press,
        physical: None,
    };
    harness_case(
        "de-todo",
        (10, 3),
        vec![
            Step::Tick(0),
            Step::Feed(b"\x1b]2;tit\x07\x1b[31mab\x1b[0m0123456789xy\x07\x1b[6n".to_vec()),
            Step::Input(InputProbe {
                label: "arriba".to_owned(),
                event: InputEvent::Key(up),
                expect: InputExpect::Unchecked,
            }),
            Step::Feed(b"\x1b[?2026h".to_vec()),
            Step::Frame,
            Step::Tick(150),
            Step::Feed(b"\r\nuno\r\ndos\r\ntres".to_vec()),
        ],
    )
}

/// El último fotograma del registro: el final.
fn last_frame(record: &mut CaseRecord) -> &mut FrameRecord {
    record
        .steps
        .last_mut()
        .and_then(|step| step.frame.as_mut())
        .unwrap()
}

/// El fotograma del paso 4, el retenido, con la fila partida y las dos
/// celdas rojas.
fn held_frame(record: &mut CaseRecord) -> &mut FrameRecord {
    record.steps[4].frame.as_mut().unwrap()
}

#[test]
fn cada_parte_del_archivo_esperado_se_compara_y_se_nombra() {
    let dir = TempDir::new("partes");
    let compare = Expectations::new(dir.path(), UpdateMode::Compare);
    let case = rich_case();
    let outcome: Outcome = run_case(&case, &mut toy).unwrap();
    let record = CaseRecord::new(&case, &outcome);
    // Lo que el caso deja de verdad, para que cada cambio de abajo cambie
    // algo que existe.
    assert_eq!(record.steps.len(), 8);
    assert!(!record.steps[1].replies.0.is_empty());
    assert_eq!(record.steps[1].events.len(), 2);
    assert!(record.steps[2].input.is_some());
    assert_eq!(record.steps[3].deadline_ms, Some(150));
    assert!(record.text.tail.is_empty() && record.text.lines > 1);
    {
        let mut copy = record.clone();
        let held = held_frame(&mut copy);
        assert!(held.sync_held);
        assert!(
            held.rows
                .first()
                .is_some_and(|row| row.wrapped && !row.cells.is_empty())
        );
        let end = last_frame(&mut copy);
        assert!(end.top_line > 0 && end.title == "tit", "{end:?}");
        assert!(end.rows.iter().any(|row| row.text == "tres"), "{end:?}");
    }
    let path = dir.path().join("de-todo.json");
    let write = |record: &CaseRecord| {
        std::fs::write(&path, serde_json::to_string_pretty(record).unwrap()).unwrap();
    };
    write(&record);
    compare.check(&case, &outcome).unwrap();

    type Spoil = fn(&mut CaseRecord);
    let table: &[(&str, Spoil, &str)] = &[
        (
            "el caso",
            |r| r.case = "otro".to_owned(),
            "es del caso «otro»",
        ),
        (
            "el tamaño",
            |r| r.size = (11, 3),
            "tamaño con el que se crea",
        ),
        (
            "un paso de más",
            |r| {
                let extra = r.steps[0].clone();
                r.steps.push(extra);
            },
            "el archivo tiene 9 pasos y el caso 8",
        ),
        (
            "un paso de menos",
            |r| {
                r.steps.pop();
            },
            "el archivo tiene 7 pasos y el caso 8",
        ),
        (
            "el nombre de un paso",
            |r| r.steps[1].step = "1: otro".to_owned(),
            "se llama «1: otro» en el archivo",
        ),
        (
            "las respuestas",
            |r| r.steps[1].replies = Bytes(b"x".to_vec()),
            "respuestas al PTY",
        ),
        (
            "los eventos",
            |r| {
                r.steps[1].events.pop();
            },
            "evento 1: se esperaba ninguno",
        ),
        (
            "la entrada",
            |r| r.steps[2].input = Some(Bytes(b"x".to_vec())),
            "entrada: se esperaba x",
        ),
        (
            "el plazo",
            |r| r.steps[3].deadline_ms = Some(1),
            "plazo de next_deadline: se esperaba t0 + 1ms",
        ),
        (
            "un fotograma que el archivo no tiene",
            |r| r.steps[4].frame = None,
            "hay un fotograma que el archivo no tiene",
        ),
        (
            "un fotograma que falta",
            |r| r.steps[3].frame = r.steps[4].frame.clone(),
            "se esperaba un fotograma y no lo hay",
        ),
        (
            "el tamaño del fotograma",
            |r| last_frame(r).size = GridSize::new(11, 3).unwrap(),
            "fotograma: tamaño",
        ),
        ("el cursor", |r| last_frame(r).cursor.x += 1, "cursor.x"),
        (
            "los modos",
            |r| last_frame(r).modes.bracketed_paste = true,
            "modes.bracketed_paste",
        ),
        (
            "la retención",
            |r| held_frame(r).sync_held = false,
            "sync_held: se esperaba false y salió true",
        ),
        (
            "el título",
            |r| last_frame(r).title = "otro".to_owned(),
            "title: se esperaba \"otro\"",
        ),
        (
            "la línea de arriba",
            |r| last_frame(r).top_line += 1,
            "top_line",
        ),
        (
            "las líneas del fotograma",
            |r| last_frame(r).lines.first += 1,
            "lines.first",
        ),
        (
            "el carácter de una celda",
            |r| {
                let row = last_frame(r)
                    .rows
                    .iter_mut()
                    .find(|row| row.text == "tres")
                    .unwrap();
                row.text = "tros".to_owned();
            },
            "columna 2: se esperaba 'o' y salió 'e'",
        ),
        (
            "el estilo de una celda",
            |r| {
                let cell = held_frame(r)
                    .rows
                    .iter_mut()
                    .find_map(|row| row.cells.first_mut())
                    .unwrap();
                cell.fg = Color::Indexed(2);
            },
            "fila 0, columna 0: se esperaba 'a', fg Indexed(2) y salió 'a', fg Indexed(1)",
        ),
        (
            "una fila partida",
            |r| {
                let row = held_frame(r)
                    .rows
                    .iter_mut()
                    .find(|row| row.wrapped)
                    .unwrap();
                row.wrapped = false;
            },
            "fila 0: se esperaba wrapped = false y salió true",
        ),
        (
            "line_bounds",
            |r| r.line_bounds.last += 1,
            "al final, line_bounds",
        ),
        (
            "el texto guardado",
            |r| r.text.head[0].push('!'),
            "texto guardado, línea 0 contando desde la primera",
        ),
        (
            "el final del texto guardado",
            |r| r.text.tail = vec!["x".to_owned()],
            "de las 100 últimas",
        ),
        (
            "las líneas del texto guardado",
            |r| r.text.lines += 1,
            "texto guardado: se esperaban",
        ),
    ];
    for (what, spoil, part) in table {
        let mut spoiled = record.clone();
        spoil(&mut spoiled);
        write(&spoiled);
        let mismatch = compare.check(&case, &outcome).unwrap_err();
        assert!(
            matches!(mismatch, Mismatch::Different { .. }),
            "{what}: {mismatch}"
        );
        let message = mismatch.to_string();
        assert!(
            message.contains(part),
            "{what}: falta «{part}» en: {message}"
        );
    }
}

#[test]
fn una_fila_vacia_que_sigue_en_la_de_abajo_se_guarda() {
    let mut frame = tg_vt::Frame::blank(GridSize::new(4, 3).unwrap());
    frame.rows[1].wrapped = true;
    let record = FrameRecord::new(&frame);
    assert_eq!(record.rows.len(), 1);
    assert_eq!((record.rows[0].y, record.rows[0].wrapped), (1, true));
}

#[test]
fn el_tamano_del_archivo_es_el_de_creacion() {
    // «mas-filas» se crea en 20x4 y crece a 20x10.
    let case = case_named("mas-filas");
    let outcome = run_case(&case, &mut toy).unwrap();
    assert_eq!(outcome.frame.size, GridSize::new(20, 10).unwrap());
    assert_eq!(CaseRecord::new(&case, &outcome).size, (20, 4));
}

#[test]
fn una_excepcion_del_archivo_esperado_lo_excusa_sin_reescribirlo_y_si_sobra_se_dice() {
    let dir = TempDir::new("excepcion");
    let case = case_named("sgr");
    let good = run_case(&case, &mut toy).unwrap();
    Expectations::new(dir.path(), UpdateMode::Write)
        .check(&case, &good)
        .unwrap_err();
    let path = dir.path().join("sgr.json");
    let bytes = std::fs::read(&path).unwrap();
    let known = [KnownFailure {
        case: "sgr",
        check: FILE_CHECK,
        reason: "pinta la «E» como «e»",
    }];
    let compare = Expectations::new(dir.path(), UpdateMode::Compare);
    let one = std::slice::from_ref(&case);

    // Sin la excepción, la celda distinta hace fallar el caso.
    verify_corpus(one, &mut flawed(Flaw::WrongCell), Some(&compare), &[]).unwrap_err();
    // Con ella, no; y el archivo, que es el oráculo de otro núcleo, no se
    // reescribe ni con la variable puesta.
    for mode in [UpdateMode::Compare, UpdateMode::Write] {
        let expectations = Expectations::new(dir.path(), mode);
        let summary = verify_corpus(
            one,
            &mut flawed(Flaw::WrongCell),
            Some(&expectations),
            &known,
        )
        .unwrap_or_else(|failure| panic!("{mode:?}: {failure}"));
        assert_eq!(summary.known_failures, 1, "{mode:?}");
        assert_eq!(std::fs::read(&path).unwrap(), bytes, "{mode:?}");
    }
    // Si el archivo coincide, sobra.
    let failure = verify_corpus(one, &mut toy, Some(&compare), &known).unwrap_err();
    assert_one_problem(
        &failure.problems,
        &["«sgr»", "sobra la excepción", FILE_CHECK],
    );
    // Y también si la pasada no compara archivos.
    let failure = verify_corpus(one, &mut flawed(Flaw::WrongCell), None, &known).unwrap_err();
    assert_one_problem(
        &failure.problems,
        &["sobra la excepción", "no compara archivos"],
    );
    // Un archivo que falta no se excusa, ni se escribe.
    let empty = TempDir::new("excepcion-sin-archivo");
    let write = Expectations::new(empty.path(), UpdateMode::Write);
    let failure =
        verify_corpus(one, &mut flawed(Flaw::WrongCell), Some(&write), &known).unwrap_err();
    assert_one_problem(&failure.problems, &["falta su archivo esperado"]);
    assert!(empty.files().is_empty());
}

#[test]
fn los_archivos_que_no_son_de_ningun_caso_se_encuentran() {
    let dir = TempDir::new("huerfanos");
    let expectations = Expectations::new(dir.path(), UpdateMode::Write);
    let case = case_named("sgr");
    let outcome = run_case(&case, &mut toy).unwrap();
    expectations.check(&case, &outcome).unwrap_err();
    std::fs::write(dir.path().join("caso-que-se-quito.json"), "{}").unwrap();
    std::fs::write(dir.path().join("notas.txt"), "x").unwrap();
    assert_eq!(
        expectations.orphans(&cases()).unwrap(),
        [
            dir.path().join("caso-que-se-quito.json"),
            dir.path().join("notas.txt")
        ]
    );
    // Con solo los casos que se pasan: el de «sgr» también sobra.
    assert_eq!(expectations.orphans(&[]).unwrap().len(), 3);
    // Una carpeta que no existe no tiene ninguno.
    let missing = Expectations::new(dir.path().join("no-existe"), UpdateMode::Compare);
    assert!(missing.orphans(&cases()).unwrap().is_empty());
}

#[test]
fn un_nombre_que_saldria_de_la_carpeta_no_se_lee_ni_se_escribe() {
    let dir = TempDir::new("nombres");
    let inside = dir.path().join("dentro");
    std::fs::create_dir(&inside).unwrap();
    let write = Expectations::new(&inside, UpdateMode::Write);
    let mut case = case_named("titulo");
    let outcome = run_case(&case, &mut toy).unwrap();
    for name in [
        "../fuera", "a/b", "a\\b", "..", "", "Titulo", "-x", "x.json",
    ] {
        case.name = name;
        for mismatch in [
            write.check(&case, &outcome).unwrap_err(),
            write.compare(&case, &outcome).unwrap_err(),
        ] {
            assert!(
                matches!(mismatch, Mismatch::BadName { .. }),
                "«{name}»: {mismatch}"
            );
            let message = mismatch.to_string();
            assert!(message.contains("no vale"), "«{name}»: {message}");
        }
        assert!(write.path_of(name).is_err(), "«{name}»");
    }
    assert_eq!(dir.files(), ["dentro"]);
    assert!(std::fs::read_dir(&inside).unwrap().next().is_none());
}

#[test]
fn la_variable_solo_admite_nada_o_un_1() {
    assert_eq!(UpdateMode::parse(None), Ok(UpdateMode::Compare));
    assert_eq!(
        UpdateMode::parse(Some(OsStr::new(""))),
        Ok(UpdateMode::Compare)
    );
    assert_eq!(
        UpdateMode::parse(Some(OsStr::new("1"))),
        Ok(UpdateMode::Write)
    );
    let error = UpdateMode::parse(Some(OsStr::new("true"))).unwrap_err();
    assert!(
        error.contains(UPDATE_VAR) && error.contains("true"),
        "{error}"
    );
}

#[test]
fn los_archivos_comunes_estan_en_la_carpeta_del_crate() {
    let dir = default_dir();
    assert!(dir.ends_with("corpus/esperado"));
    assert!(
        dir.parent()
            .and_then(|corpus| corpus.parent())
            .is_some_and(|krate| {
                krate.join("Cargo.toml").is_file() && krate.ends_with("tg-testkit")
            })
    );
}

#[test]
fn la_carpeta_comun_solo_tiene_archivos_de_casos_del_corpus() {
    // Hoy la carpeta no existe (la crea P9); cuando exista, un archivo de un
    // caso que se quitó o cambió de nombre hace fallar este test.
    let expectations = Expectations::new(default_dir(), UpdateMode::Compare);
    let orphans = expectations.orphans(&cases()).unwrap();
    assert!(orphans.is_empty(), "sobran: {orphans:?}");
}
