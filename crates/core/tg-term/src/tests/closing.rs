//! Cerrar: qué se hace, qué ve cada uno y que no queda nada.

use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use tg_vt::{CellPos, ColorScheme, InputEvent, LineRange, TextSpan};

use super::fake::Fake;
use super::support::{Viewer, cell_px, poll, size, theme, wait, wait_for};
use crate::{ProgramExit, TerminalHost};

/// Un plazo de cierre que se puede esperar.
pub const SHORT: Duration = Duration::from_millis(100);
/// Uno que no llega nunca.
const NEVER: Duration = Duration::from_secs(3600);

#[test]
fn al_cerrar_se_sigue_mirando_hasta_que_no_queda_nada() {
    let fake = Fake::new();
    let (id, program, mut viewer) = fake.open_viewed();
    program.deaf.store(true, Ordering::Relaxed);
    fake.take_calls();
    // Vuelve sin esperar al programa, y otra vez no hace nada.
    wait(fake.host.close(id)).unwrap();
    wait(fake.host.close(id)).unwrap();
    assert_eq!(fake.take_calls(), ["cierra"]);
    // Todavía puede decir algo.
    program.write("guardando\x1b[c");
    viewer.until_text("guardando");
    program.wait_input(r"ESC[?62;22c");
    assert!(!viewer.ended);
    program.exit(2);
    program.end_output();
    viewer.until_ended();
    assert_eq!(viewer.exit, Some(ProgramExit::Code(2)));
    assert_eq!((viewer.output_ended, viewer.failure), (true, None));
    // Acabó solo: no se mata nada. Y el escritor se suelta después de cerrar.
    let calls = fake.take_calls();
    assert_eq!(calls[1..], ["suelta el pty", "suelta el escritor"]);
    wait(fake.host.close(id)).unwrap();
}

#[test]
fn al_que_no_hace_caso_se_le_mata_al_vencer_el_plazo() {
    let mut fake = Fake::new();
    fake.host.timing.close = SHORT;
    let (id, program, mut viewer) = fake.open_viewed();
    program.deaf.store(true, Ordering::Relaxed);
    let start = Instant::now();
    wait(fake.host.close(id)).unwrap();
    viewer.until_ended();
    assert!(start.elapsed() >= SHORT);
    assert_eq!(viewer.exit, Some(ProgramExit::Code(9)));
    assert_eq!(viewer.failure, None);
    assert_eq!(fake.control.count("mata"), 1);
}

/// Ha salido el programa, pero otro sigue con el terminal: también se mata.
#[test]
fn no_basta_con_que_salga_el_programa() {
    let mut fake = Fake::new();
    fake.host.timing.close = SHORT;
    let (id, program, mut viewer) = fake.open_viewed();
    program.deaf.store(true, Ordering::Relaxed);
    program.exit(0);
    viewer.until_exit();
    wait(fake.host.close(id)).unwrap();
    viewer.until_ended();
    assert_eq!(viewer.exit, Some(ProgramExit::Code(0)));
    assert_eq!(fake.control.count("mata"), 1);
}

#[test]
fn si_ni_matandolo_acaba_se_deja_y_se_dice() {
    let mut fake = Fake::new();
    fake.host.timing.close = SHORT;
    fake.host.timing.kill = SHORT;
    let (id, program, mut viewer) = fake.open_viewed();
    program.deaf.store(true, Ordering::Relaxed);
    program.immortal.store(true, Ordering::Relaxed);
    wait(fake.host.close(id)).unwrap();
    viewer.until_ended();
    assert_eq!(viewer.exit, None);
    let failure = viewer.failure.unwrap();
    assert_eq!(failure, "quedan programas suyos que no se dejan matar");
    assert_eq!(fake.control.count("mata"), 1);
    // Los hilos que lo esperaban acaban cuando él.
    program.exit(0);
    program.end_output();
}

#[test]
fn desde_que_se_cierra_no_admite_ordenes_y_lo_dice() {
    let fake = Fake::new();
    let (id, program, mut viewer) = fake.open_viewed();
    program.deaf.store(true, Ordering::Relaxed);
    let check = |detail: &str| {
        let host = &fake.host;
        let cell = CellPos::new(0, 0);
        let errors = [
            wait(host.input(id, InputEvent::Paste("a".to_owned()))).unwrap_err(),
            wait(host.resize(id, size(10, 10), cell_px())).unwrap_err(),
            wait(host.scrollback_text(id, LineRange::new(0, 1))).unwrap_err(),
            wait(host.text(id, TextSpan::new(cell, cell))).unwrap_err(),
            wait(host.attach(id)).err().unwrap(),
            wait(host.listen(id)).err().unwrap(),
        ];
        for error in errors {
            assert_eq!(error.detail(), detail);
            assert!(error.is_closed());
        }
        // A los que se están cerrando no les hace falta el tema.
        wait(host.set_theme(theme(ColorScheme::Light, 0xf0))).unwrap();
    };
    wait(fake.host.close(id)).unwrap();
    check("se está cerrando");
    assert_eq!(program.take_input(), "");
    program.exit(0);
    program.end_output();
    viewer.until_ended();
    check("ya está cerrado");
    // Abrir otro lo olvida, y se sigue contestando lo mismo.
    fake.open();
    check("ya está cerrado");
    wait(fake.host.close(id)).unwrap();
}

/// El que no estaba esperando nada cuando se acabó también se entera.
#[test]
fn el_final_no_se_pierde_aunque_nadie_lo_espere() {
    let fake = Fake::new();
    let (id, program, mut viewer) = fake.open_viewed();
    program.write("lo último\x1b[c");
    program.wait_input(r"ESC[?62;22c");
    wait(fake.host.close(id)).unwrap();
    wait_for("que se cierre", String::new, || {
        wait(fake.host.attach(id)).err().unwrap().detail() == "ya está cerrado"
    });
    viewer.step("el final");
    assert_eq!(
        (viewer.ended, viewer.exit),
        (true, Some(ProgramExit::Code(1)))
    );
    viewer.until_ended();
}

#[test]
fn soltar_el_anfitrion_los_cierra_todos_y_no_deja_ningun_hilo() {
    let fake = Fake::new();
    let terminals: Vec<_> = (0..5).map(|_| fake.open_viewed()).collect();
    for (index, (.., program, _)) in terminals.iter().enumerate() {
        program.write(format!("soy el {index}"));
    }
    let Fake { control, host, .. } = fake;
    drop(host);
    // Cada hilo tiene algo de aquí, y ya no queda ninguno: solo el espía, y lo
    // que guardan los programas de mentira.
    assert_eq!(Arc::strong_count(&control), 1 + terminals.len());
    assert_eq!(control.count("suelta el pty"), terminals.len());
    for (_, program, mut viewer) in terminals {
        assert_eq!(Arc::strong_count(&program), 1);
        viewer.until_ended();
    }
}

#[test]
fn soltar_el_anfitrion_tambien_mata_al_que_no_hace_caso() {
    let mut fake = Fake::new();
    fake.host.timing.close = SHORT;
    let (_id, program) = fake.open();
    program.deaf.store(true, Ordering::Relaxed);
    drop(fake.host);
    assert_eq!(fake.control.count("mata"), 1);
    assert_eq!(Arc::strong_count(&program), 1);
}

/// Quien deja de esperar a que se abra no sabría cuál es, así que se cierra.
#[test]
fn si_nadie_espera_a_que_se_abra_se_cierra() {
    let fake = Fake::new();
    {
        let mut open = pin!(fake.host.open(Fake::spec()));
        // Puede dar tiempo a que se abra, y entonces no se ha dejado de esperar.
        if let std::task::Poll::Ready(id) = poll(open.as_mut()) {
            wait(fake.host.close(id.unwrap())).unwrap();
        }
    }
    let program = fake.born.recv().unwrap();
    wait_for("que se cierre", String::new, || {
        fake.control.count("suelta el pty") == 1
    });
    drop(program);
}

/// Un cambio de tamaño que espera su turno no se queda sin respuesta.
#[test]
fn cerrar_no_deja_a_nadie_esperando() {
    let mut fake = Fake::new();
    fake.host.timing.resize = NEVER;
    let (id, _program) = fake.open();
    wait(fake.host.resize(id, size(20, 20), cell_px())).unwrap();
    let mut second = pin!(fake.host.resize(id, size(30, 30), cell_px()));
    assert!(poll(second.as_mut()).is_pending());
    wait(fake.host.close(id)).unwrap();
    assert!(wait(second).unwrap_err().is_closed());
}

/// Cerrar con la cola de los bytes llena y nadie mirando.
#[test]
fn se_puede_cerrar_en_plena_inundacion() {
    let fake = Fake::new();
    let (id, program) = fake.open();
    let mut viewer = Viewer::attach(&fake.host, id);
    for _ in 0..200 {
        program.write([b'x'; crate::inbox::CHUNK]);
    }
    wait(fake.host.close(id)).unwrap();
    viewer.until_ended();
}
