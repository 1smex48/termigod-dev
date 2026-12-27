//! Las doce capturas de Claude Code que dejó S4 en
//! `spikes/s4-conpty/capturas/`, fuera de git (0004:732).
//!
//! Pueden llevar datos de la cuenta. `verify_captures` no enseña nada de su
//! contenido, tampoco si algo falla. Pero aquí el backend se ejecuta en el
//! proceso del test: si algún día la biblioteca nativa escribiera algo por su
//! cuenta, cargo-nextest lo enseñaría con el fallo. El test de `vt-suite`, en
//! `tg-testkit`, la ejecuta en otro proceso y solo cuenta esos bytes.

use tg_testkit::{default_captures_dir, verify_captures};

use crate::support::corpus_backend;

#[test]
fn las_capturas_de_s4_pasan_por_el_backend() {
    let mut new_backend = corpus_backend;
    match verify_captures(&default_captures_dir(), &mut new_backend) {
        Ok(Some(summary)) => println!("{} capturas, {} bytes", summary.files, summary.bytes),
        Ok(None) => println!("No se ejecutó: las capturas no están, porque no van en git."),
        Err(failure) => panic!("{failure}"),
    }
}
