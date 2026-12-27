//! Las tablas de entrada: su forma, y que cada una se ejecuta con su regla.
//! Con libghostty las ejecuta `vt-suite` (`tests/vt_suite.rs`).

use std::collections::HashSet;

use tg_testkit::{InputTable, cases, input_tables, verify_input_tables};
use tg_vt::InputConfig;

use crate::toy::toy_with_input;

/// Las tablas que el juguete sabe hacer: no tiene ratón, ni codificador del
/// teclado kitty, ni manda lo de libghostty en el formato clásico.
const TOY_TABLES: [&str; 3] = ["raton-sin-modo", "regla-win32", "regla-sin-kitty"];

fn named(name: &str) -> InputTable {
    input_tables()
        .into_iter()
        .find(|table| table.case.name == name)
        .unwrap()
}

#[test]
fn las_tablas_estan_bien_formadas_y_no_se_llaman_como_un_caso_del_corpus() {
    let tables = input_tables();
    let mut names: HashSet<&str> = cases().iter().map(|case| case.name).collect();
    for InputTable { case, .. } in &tables {
        case.validate()
            .unwrap_or_else(|problem| panic!("{problem}"));
        assert!(names.insert(case.name), "«{}» se repite", case.name);
        // Una entrada sin bytes esperados no comprobaría nada: las tablas no
        // tienen archivo esperado.
        for (_, probe) in case.inputs() {
            assert!(probe.check_name().is_some(), "«{}»", probe.label);
        }
    }
    let checks: usize = tables.iter().map(|table| table.case.checks_total()).sum();
    assert_eq!((tables.len(), checks), (15, 133));
}

#[test]
fn el_juguete_pasa_las_tablas_que_sabe_hacer() {
    let tables = TOY_TABLES.map(named);
    let summary = verify_input_tables(&tables, &mut toy_with_input).unwrap();
    assert_eq!(summary.cases, 3);
    assert_eq!(summary.passed, summary.checks);
}

#[test]
fn un_fallo_dice_la_tabla_el_paso_y_lo_que_salio() {
    let failure = verify_input_tables(&[named("raton-x10")], &mut toy_with_input).unwrap_err();
    assert_eq!(
        failure.problems,
        [
            "caso «raton-x10», paso «1: entrada «pulsar el izquierdo en (2,3)»»: no se cumple «pulsar el izquierdo en (2,3) manda ESC[M #$»; salió (nada)",
            "caso «raton-x10», paso «3: entrada «pulsar el central en (0,0)»»: no se cumple «pulsar el central en (0,0) manda ESC[M!!!»; salió (nada)",
            "caso «raton-x10», paso «4: entrada «pulsar el derecho en (0,0)»»: no se cumple «pulsar el derecho en (0,0) manda ESC[M\"!!»; salió (nada)",
        ]
    );
    assert_eq!((failure.summary.checks, failure.summary.passed), (10, 7));
}

#[test]
fn cada_tabla_se_ejecuta_con_su_regla_de_entrada() {
    // Un backend que no hace caso de la regla que se le da falla en la tabla
    // que apaga win32-input-mode, y solo en esa de las que sabe hacer.
    let without_win32 = named("regla-sin-win32");
    assert_eq!(
        without_win32.config,
        InputConfig {
            win32_input: false,
            ..InputConfig::ALL
        }
    );
    let tables = [named("regla-win32"), without_win32];
    let problem = |found: &str| {
        format!(
            "caso «regla-sin-win32», paso «1: entrada «Shift+Intro»»: no se cumple «Shift+Intro manda ESC[27;2;13~ (xterm manda \\r: diferencia conocida)»; salió {found}"
        )
    };
    let failure = verify_input_tables(&tables, &mut toy_with_input).unwrap_err();
    assert_eq!(failure.problems, [problem("\\r")]);
    let failure = verify_input_tables(&tables, &mut |size, _config| {
        toy_with_input(size, InputConfig::ALL)
    })
    .unwrap_err();
    assert_eq!(failure.problems, [problem("ESC[13;28;13;1;16;1_")]);
}
