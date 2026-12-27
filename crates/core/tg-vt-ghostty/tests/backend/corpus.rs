//! El corpus común de P8, entero, con sus archivos esperados.

use tg_testkit::{Expectations, LIBGHOSTTY_KNOWN_FAILURES, cases, verify_corpus};

use crate::support::corpus_backend;

#[test]
fn el_corpus_entero_coincide_con_sus_archivos_salvo_los_fallos_conocidos() {
    let all = cases();
    let expectations = Expectations::shared().unwrap();
    let mut new_backend = corpus_backend;
    let summary = verify_corpus(
        &all,
        &mut new_backend,
        Some(&expectations),
        LIBGHOSTTY_KNOWN_FAILURES,
    )
    .unwrap_or_else(|failure| panic!("{failure}"));
    println!(
        "{} casos, {} comprobaciones: {} cumplidas, {} fallos conocidos",
        summary.cases, summary.checks, summary.passed, summary.known_failures
    );
    assert_eq!(summary.cases, 77);
    assert_eq!(summary.checks, 172);
    assert_eq!(summary.passed, 171);
    assert_eq!(summary.known_failures, 1);
}

#[test]
fn ningun_archivo_esperado_sobra() {
    let expectations = Expectations::shared().unwrap();
    let orphans = expectations.orphans(&cases()).unwrap();
    assert!(orphans.is_empty(), "{orphans:?}");
}
