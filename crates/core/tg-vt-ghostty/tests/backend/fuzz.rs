//! La entrada aleatoria corta de `tg-testkit`. La larga es `cargo xtask vt-fuzz`.

use std::time::Instant;

use tg_testkit::{CORPUS_INPUT, CORPUS_OPTIONS, FuzzConfig, fuzz};
use tg_vt::{GridSize, TerminalOptions};

use crate::support::{backend_with, corpus_backend};

/// La pasada corta, que entra en `cargo xtask check`.
#[test]
fn la_pasada_corta_de_entrada_aleatoria() {
    let config = FuzzConfig::short().with_seed_from_env().unwrap();
    let started = Instant::now();
    let mut new_backend = corpus_backend;
    let summary = fuzz(&config, &mut new_backend).unwrap_or_else(|failure| panic!("{failure}"));
    println!("{summary:?} en {:?}", started.elapsed());
    assert!(summary.compared > 0);
}

/// La pasada corta con `RESIZE_PULL_SCROLLBACK` encendida, como va en Linux
/// y macOS; la del corpus la deja apagada.
#[test]
fn la_pasada_corta_trayendo_filas_del_historial_al_crecer() {
    let config = FuzzConfig::short().with_seed_from_env().unwrap();
    let options = TerminalOptions {
        resize_pulls_scrollback: true,
        ..CORPUS_OPTIONS
    };
    let mut new_backend = move |size: GridSize| backend_with(size, options, CORPUS_INPUT);
    let summary = fuzz(&config, &mut new_backend).unwrap_or_else(|failure| panic!("{failure}"));
    assert!(summary.compared > 0);
}
