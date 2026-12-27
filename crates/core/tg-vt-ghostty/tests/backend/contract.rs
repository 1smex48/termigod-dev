//! Las siete reglas del contrato común de `tg-vt`, con las opciones del
//! corpus y con historiales cortos.

use tg_testkit::{CORPUS_INPUT, CORPUS_OPTIONS};
use tg_vt::contract::{
    color_queries_use_default_colors, replies_from_first_byte, scroll_moves_only_what_is_seen,
    snapshot_reflects_everything_fed, sync_hold_delivers_no_new_rows,
    text_between_cells_is_what_is_written, tick_expires_sync_hold,
};
use tg_vt::{GridSize, TerminalBackend, TerminalOptions};

use crate::support::{backend_with, corpus_backend};

#[test]
fn las_respuestas_salen_desde_el_primer_byte() {
    replies_from_first_byte(corpus_backend).unwrap();
}

#[test]
fn el_fotograma_refleja_todo_lo_alimentado() {
    snapshot_reflects_everything_fed(corpus_backend).unwrap();
}

#[test]
fn la_retencion_no_entrega_filas_nuevas() {
    sync_hold_delivers_no_new_rows(corpus_backend).unwrap();
}

#[test]
fn tick_vence_la_retencion_a_los_150_ms() {
    tick_expires_sync_hold(corpus_backend).unwrap();
}

#[test]
fn las_consultas_de_color_contestan_con_los_colores_que_se_le_dieron() {
    color_queries_use_default_colors(corpus_backend).unwrap();
}

#[test]
fn moverse_por_el_historial_solo_cambia_lo_que_se_ve() {
    scroll_moves_only_what_is_seen(corpus_backend).unwrap();
}

#[test]
fn el_texto_entre_dos_celdas_es_lo_que_hay_escrito_entre_ellas() {
    text_between_cells_is_what_is_written(corpus_backend).unwrap();
}

/// Las opciones del corpus con otro historial.
fn short_history(lines: usize, bytes: Option<usize>) -> TerminalOptions {
    TerminalOptions {
        scrollback_lines: lines,
        scrollback_max_bytes: bytes,
        ..CORPUS_OPTIONS
    }
}

/// Las siete reglas con un historial de `lines` líneas y `bytes` bytes.
fn all_rules(options: TerminalOptions) {
    let new_backend = move |size: GridSize| -> tg_vt::Result<Box<dyn TerminalBackend>> {
        backend_with(size, options, CORPUS_INPUT)
    };
    replies_from_first_byte(new_backend).unwrap();
    snapshot_reflects_everything_fed(new_backend).unwrap();
    sync_hold_delivers_no_new_rows(new_backend).unwrap();
    tick_expires_sync_hold(new_backend).unwrap();
    color_queries_use_default_colors(new_backend).unwrap();
    scroll_moves_only_what_is_seen(new_backend).unwrap();
    text_between_cells_is_what_is_written(new_backend).unwrap();
}

/// Sin historial: libghostty lo apaga con un límite de 0 bytes
/// (`GHOSTTY_TERMINAL_OPT_SCROLLBACK_MAX_BYTES`), y cada fila que sale por
/// arriba se suelta. Es lo que hace falta para ver una numeración que se
/// rehace al rotar el historial (nota 0004, «Decisiones (2026-12-19),
/// paquete P7», punto 6).
#[test]
fn las_siete_reglas_sin_historial() {
    all_rules(short_history(0, Some(0)));
}

/// Con un límite de una y de dos líneas. libghostty poda el historial por
/// páginas enteras, así que conserva bastantes más; se pasa igual, porque es
/// lo que pedirá quien configure un historial corto.
#[test]
fn las_siete_reglas_con_una_y_dos_lineas_de_historial() {
    all_rules(short_history(1, None));
    all_rules(short_history(2, None));
}

/// Con `RESIZE_PULL_SCROLLBACK` encendida, como va en Linux y macOS (nota
/// 0004, «Decisiones (2026-12-17)», punto 3): al crecer vuelven filas del
/// historial y la fila de arriba baja de número. El corpus la deja apagada
/// en todos los sistemas, para que sus archivos esperados sean los mismos.
#[test]
fn las_siete_reglas_trayendo_filas_del_historial_al_crecer() {
    all_rules(TerminalOptions {
        resize_pulls_scrollback: true,
        ..CORPUS_OPTIONS
    });
}
