//! Lo que falla se dice, y no deja a nadie esperando.

use std::pin::pin;
use std::sync::atomic::Ordering;

use tg_pty::CommandSpec;
use tg_vt::{ColorScheme, InputEvent, TerminalBackend};

use super::closing::SHORT;
use super::fake::{Fake, MISSING, Program};
use super::support::{BAD_FEED, PANIC_FEED, open_spec, paste, poll, theme, wait, wait_for};
use crate::{InProcHost, ProgramExit, TerminalHost};

/// Lo que se dice cuando el hilo del terminal entra en pánico.
const PANIC: &str = "falló su hilo: lo pide el test";
/// Y cuando falla el pseudoterminal.
const REFUSED: &str = "el pseudoterminal falló en «obedecer»: lo pide el test";

/// El terminal falla con `failure`: quien lo mira lo ve, las órdenes lo dicen y
/// el programa se cierra.
#[track_caller]
fn check_failure(break_it: impl FnOnce(&Fake, &Program), failure: &str) {
    let fake = Fake::new();
    let (id, program, mut viewer) = fake.open_viewed();
    program.deaf.store(true, Ordering::Relaxed);
    program.write("antes");
    viewer.until_text("antes");
    break_it(&fake, &program);
    viewer.until("el fallo", |viewer| viewer.failure.is_some());
    assert_eq!(viewer.failure.as_deref(), Some(failure));
    // El programa recibe el cierre de siempre, sin que nadie pida nada más.
    wait_for("que se cierre", String::new, || {
        fake.control.count("cierra") == 1
    });
    let input = InputEvent::Paste("a".to_owned());
    let error = wait(fake.host.input(id, input)).unwrap_err();
    assert_eq!((error.detail(), error.is_closed()), (failure, true));
    assert_eq!(viewer.text(), "antes");
    program.write("da igual");
    program.exit(6);
    program.end_output();
    viewer.until_ended();
    assert_eq!(viewer.exit, Some(ProgramExit::Code(6)));
    assert_eq!(fake.control.count("mata"), 0);
    // Los demás terminales siguen igual.
    let (_other, program, mut viewer) = fake.open_viewed();
    program.write("yo sigo");
    viewer.until_text("yo sigo");
}

#[test]
fn si_el_nucleo_falla_con_unos_bytes_el_terminal_se_cierra() {
    check_failure(
        |_, program| program.write(BAD_FEED),
        "el núcleo de terminal falló en «procesar bytes»: lo pide el test",
    );
}

#[test]
fn si_el_nucleo_no_puede_dar_un_fotograma_el_terminal_se_cierra() {
    check_failure(
        |fake, program| {
            fake.control.fail_snapshot.store(true, Ordering::Relaxed);
            program.write("después");
        },
        "el núcleo de terminal falló en «sacar un fotograma»: lo pide el test",
    );
}

#[test]
fn si_el_actor_entra_en_panico_el_terminal_se_cierra() {
    check_failure(|_, program| program.write(PANIC_FEED), PANIC);
}

/// Lo último que escribe el programa, cómo acabó y el fin de flujo pueden llegar
/// juntos, y que falle lo primero no hace olvidar lo demás.
#[test]
fn si_el_actor_entra_en_panico_no_olvida_lo_que_llego_a_la_vez() {
    let fake = Fake::new();
    let (_id, program, mut viewer) = fake.open_viewed();
    let gate = fake.control.shut_gate();
    program.write("antes");
    fake.control.wait_at_gate();
    program.write(PANIC_FEED);
    program.exit(6);
    program.end_output();
    wait_for("que se cuente todo", String::new, || {
        fake.control.watchers_done.load(Ordering::Relaxed) == 2
    });
    drop(gate);
    viewer.until_ended();
    assert_eq!(viewer.failure.as_deref(), Some(PANIC));
    assert_eq!(viewer.exit, Some(ProgramExit::Code(6)));
    assert!(viewer.output_ended);
    // Ya había acabado: no hay nada que matar, ni plazo que esperar.
    assert_eq!(fake.control.count("mata"), 0);
}

/// Lo mismo con las órdenes: las de detrás de la que falla se atienden, y quien
/// esperaba una actualización se entera del final de verdad.
#[test]
fn si_una_orden_entra_en_panico_las_siguientes_no_se_pierden() {
    let fake = Fake::new();
    let (id, program, mut viewer) = fake.open_viewed();
    program.deaf.store(true, Ordering::Relaxed);
    let gate = fake.control.shut_gate();
    program.write("antes");
    fake.control.wait_at_gate();
    let mut bad = pin!(fake.host.input(id, paste(PANIC_FEED)));
    assert!(poll(bad.as_mut()).is_pending());
    assert!(viewer.is_idle());
    let mut next = pin!(fake.host.input(id, paste("a")));
    assert!(poll(next.as_mut()).is_pending());
    drop(gate);
    assert!(wait(bad).unwrap_err().is_closed());
    let error = wait(next).unwrap_err();
    assert_eq!((error.detail(), error.is_closed()), (PANIC, true));
    viewer.step("el fallo");
    assert_eq!(viewer.failure.as_deref(), Some(PANIC));
    assert!(!viewer.ended);
    program.exit(6);
    program.end_output();
    viewer.until_ended();
    assert_eq!(viewer.exit, Some(ProgramExit::Code(6)));
}

#[test]
fn si_no_se_puede_lanzar_el_programa_lo_dice_y_no_queda_nada() {
    let fake = Fake::new();
    let spec = open_spec(CommandSpec::Args {
        program: MISSING.into(),
        args: Vec::new(),
    });
    let error = wait(fake.host.open(spec)).unwrap_err();
    assert_eq!(error.operation(), "abrir term-1");
    assert!(error.detail().ends_with("no existe"), "{error}");
    // Y el siguiente se abre.
    let (id, _program) = fake.open();
    assert_eq!(id.get(), 2);
}

#[test]
fn si_no_se_puede_crear_el_nucleo_no_se_lanza_nada() {
    fn failing(
        _: tg_types::GridSize,
        _: tg_vt::TerminalOptions,
        _: tg_vt::InputConfig,
    ) -> tg_vt::Result<Box<dyn TerminalBackend>> {
        Err(tg_vt::Error::new("crear el núcleo", "lo pide el test"))
    }
    fn panicking(
        _: tg_types::GridSize,
        _: tg_vt::TerminalOptions,
        _: tg_vt::InputConfig,
    ) -> tg_vt::Result<Box<dyn TerminalBackend>> {
        panic!("lo pide el test")
    }
    struct NoPty;
    impl tg_pty::PtySystem for NoPty {
        fn spawn(&self, _: tg_pty::SpawnSpec) -> tg_pty::Result<Box<dyn tg_pty::Pty>> {
            panic!("no se tenía que lanzar nada")
        }
    }
    for (new_backend, detail) in [
        (
            failing as fn(_, _, _) -> _,
            "el núcleo de terminal falló en «crear el núcleo»: lo pide el test",
        ),
        (panicking, "falló su hilo"),
    ] {
        let host = InProcHost::new(NoPty, new_backend);
        let error = wait(host.open(Fake::spec())).unwrap_err();
        assert_eq!(error.detail(), detail);
        // Lo que quedara de él no deja a nadie esperando.
        wait(host.set_theme(theme(ColorScheme::Light, 0xf0))).unwrap();
    }
}

#[test]
fn si_no_se_puede_leer_del_programa_el_terminal_se_cierra() {
    for break_it in [Program::fail_output, Program::panic_output] {
        let fake = Fake::new();
        let (_id, program, mut viewer) = fake.open_viewed();
        break_it(&program);
        viewer.until_ended();
        let failure = viewer.failure.as_deref();
        assert_eq!(
            failure,
            Some("no se puede leer lo que escribe: lo pide el test")
        );
    }
}

#[test]
fn si_no_se_sabe_como_acabo_el_programa_se_dice_que_acabo() {
    for leave in [Program::vanish, Program::panic_exit] {
        let fake = Fake::new();
        let (_id, program, mut viewer) = fake.open_viewed();
        leave(&program);
        assert_eq!(viewer.until_exit(), ProgramExit::Unknown);
        assert_eq!(viewer.failure, None);
    }
}

/// Quien lo cierra se entera, y el terminal se cierra igual: al vencer el plazo
/// se le mata.
#[test]
fn si_no_se_puede_cerrar_se_dice_y_se_le_mata() {
    let mut fake = Fake::new();
    fake.host.timing.close = SHORT;
    let (id, program, mut viewer) = fake.open_viewed();
    program.fail_close.store(true, Ordering::Relaxed);
    let error = wait(fake.host.close(id)).unwrap_err();
    assert_eq!(error.operation(), "cerrar term-1");
    assert_eq!((error.detail(), error.is_closed()), (REFUSED, false));
    viewer.until_ended();
    assert_eq!(viewer.exit, Some(ProgramExit::Code(9)));
    assert_eq!(viewer.failure, None);
}

#[test]
fn si_no_se_le_puede_matar_se_dice_por_que() {
    let mut fake = Fake::new();
    fake.host.timing.close = SHORT;
    fake.host.timing.kill = SHORT;
    let (id, program, mut viewer) = fake.open_viewed();
    program.deaf.store(true, Ordering::Relaxed);
    program.fail_kill.store(true, Ordering::Relaxed);
    wait(fake.host.close(id)).unwrap();
    viewer.until_ended();
    assert_eq!(viewer.exit, None);
    assert_eq!(viewer.failure.as_deref(), Some(REFUSED));
}
