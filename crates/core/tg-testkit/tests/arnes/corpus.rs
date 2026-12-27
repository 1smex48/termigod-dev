//! La forma del corpus: cuántos casos y comprobaciones hay, de dónde vienen,
//! y que están bien formados.

use std::collections::HashSet;

use tg_testkit::{CORPUS_INPUT, Case, InputExpect, Source, Step, cases};
use tg_vt::InputConfig;

use crate::support::{TOY_SKIPS, case_named};

fn from(source: Source) -> Vec<Case> {
    cases()
        .into_iter()
        .filter(|case| case.source == source)
        .collect()
}

#[test]
fn todos_los_casos_estan_bien_formados_y_sus_nombres_no_se_repiten() {
    let all = cases();
    let mut names = HashSet::new();
    for case in &all {
        case.validate()
            .unwrap_or_else(|problem| panic!("{problem}"));
        assert!(names.insert(case.name), "el caso «{}» se repite", case.name);
    }
    assert_eq!(all.len(), 69 + 8);
}

#[test]
fn de_s3_vienen_los_69_casos_con_sus_141_comprobaciones_en_sus_13_grupos() {
    // Las cuentas de `spikes/s3-vt/src/corpus.rs`, grupo a grupo.
    let expected = [
        ("salida sincronizada (2026)", 4, 7),
        ("teclado kitty", 9, 40),
        ("pegado entre corchetes", 4, 6),
        ("foco", 2, 4),
        ("pantalla alternativa", 3, 7),
        ("enlaces (OSC 8)", 2, 7),
        ("directorio (OSC 7)", 2, 3),
        ("marcas de prompt (OSC 133)", 3, 8),
        ("avisos y estado (OSC 9, 777, 99, 7501)", 10, 12),
        ("consultas que hace Claude Code al arrancar", 8, 8),
        ("redimensionar con contenido", 8, 11),
        ("texto no ASCII en la rejilla", 7, 10),
        ("estilos y edición", 7, 18),
    ];
    let s3 = from(Source::S3);
    let mut groups: Vec<(&str, usize, usize)> = Vec::new();
    for case in &s3 {
        match groups.last_mut() {
            Some((group, count, checks)) if *group == case.group => {
                *count += 1;
                *checks += case.checks_total();
            }
            _ => groups.push((case.group, 1, case.checks_total())),
        }
    }
    assert_eq!(groups, expected);
    assert_eq!(s3.len(), 69);
    assert_eq!(s3.iter().map(Case::checks_total).sum::<usize>(), 141);
    // Los casos de S3 van primero y en su orden.
    assert!(
        cases()
            .iter()
            .take(69)
            .all(|case| case.source == Source::S3)
    );
    assert_eq!(cases().first().map(|case| case.name), Some("sync-cerrado"));
    assert_eq!(cases().get(68).map(|case| case.name), Some("historial"));
}

#[test]
fn p8_anade_8_casos_con_31_comprobaciones() {
    let added = from(Source::P8);
    let names: Vec<&str> = added.iter().map(|case| case.name).collect();
    assert_eq!(
        names,
        [
            "sync-sin-cerrar-vence",
            "teclas-sin-protocolo",
            "modify-other-keys-2-distingue",
            "consulta-de-imagenes-kitty",
            "reinicio-conserva-2027",
            "reinicio-sin-imagenes",
            "historial-lleno",
            "texto-guardado-espacios-y-ajuste",
        ]
    );
    assert_eq!(added.iter().map(Case::checks_total).sum::<usize>(), 31);
}

#[test]
fn las_siete_teclas_sin_protocolo_esperan_lo_del_hito_1_y_anotan_lo_de_xterm() {
    let case = case_named("teclas-sin-protocolo");
    let probes: Vec<_> = case.inputs().map(|(_, probe)| probe).collect();
    assert_eq!(probes.len(), 7);
    for probe in &probes {
        let InputExpect::KnownDifference { expected, xterm } = &probe.expect else {
            panic!("«{}» no es una diferencia conocida", probe.label);
        };
        assert_ne!(expected, xterm, "{}", probe.label);
        let name = probe.check_name().unwrap();
        assert!(
            name.contains("xterm manda") && name.contains("diferencia conocida"),
            "{name}"
        );
    }
    let labels: Vec<&str> = probes.iter().map(|probe| probe.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "Ctrl+I",
            "Ctrl+M",
            "Ctrl+Shift+A",
            "Shift+Intro",
            "Ctrl+Intro",
            "Shift+Esc",
            "Ctrl+Tab"
        ]
    );
}

#[test]
fn los_casos_que_dependen_del_reloj_lo_dicen_en_sus_pasos() {
    // Solo el bloque que no se cierra avanza el reloj; los de S3 no lo
    // tocan, y así no tienen retenciones que venzan.
    for case in cases() {
        let ticks = case.steps.iter().any(|step| matches!(step, Step::Tick(_)));
        assert_eq!(ticks, case.name == "sync-sin-cerrar-vence", "{}", case.name);
    }
    let names = case_named("sync-sin-cerrar-vence").step_names();
    assert_eq!(
        names.get(5).map(String::as_str),
        Some("5: tick a t0 + 149ms")
    );
    assert_eq!(
        names.get(7).map(String::as_str),
        Some("7: tick a t0 + 150ms")
    );
    assert_eq!(names.last().map(String::as_str), Some("final"));
}

#[test]
fn el_corpus_da_por_hecha_la_regla_de_entrada_entera() {
    // Los casos del teclado kitty y de win32-input-mode necesitan los dos
    // formatos; el juguete codifica con esta misma configuración.
    assert_eq!(CORPUS_INPUT, InputConfig::ALL);
    let InputConfig {
        kitty_keyboard,
        win32_input,
    } = CORPUS_INPUT;
    assert_eq!((kitty_keyboard, win32_input), (true, true));
}

#[test]
fn la_lista_de_casos_que_el_juguete_no_hace_nombra_casos_que_existen() {
    let names: HashSet<&str> = cases().iter().map(|case| case.name).collect();
    for (name, _) in TOY_SKIPS {
        assert!(names.contains(name), "«{name}» no está en el corpus");
    }
}

#[test]
fn un_caso_mal_formado_se_dice() {
    let mut case = case_named("campana");
    case.name = "Campana";
    assert!(case.validate().unwrap_err().contains("«Campana» no vale"));

    let mut case = case_named("campana");
    case.steps.push(Step::Feed(Vec::new()));
    assert!(case.validate().unwrap_err().contains("feed sin bytes"));

    let mut case = case_named("campana");
    case.steps.push(Step::Resize { cols: 0, rows: 3 });
    assert!(case.validate().unwrap_err().contains("con un cero"));

    let mut case = case_named("campana");
    case.steps.push(Step::Frame);
    assert!(
        case.validate()
            .unwrap_err()
            .contains("acaba con un paso de fotograma")
    );

    let mut case = case_named("foco-con-modo");
    let repeated = case
        .steps
        .iter()
        .find(|step| matches!(step, Step::Input(_)))
        .cloned()
        .unwrap();
    case.steps.push(repeated);
    assert!(case.validate().unwrap_err().contains("se repite"));
}
