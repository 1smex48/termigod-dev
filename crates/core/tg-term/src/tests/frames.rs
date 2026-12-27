//! Los fotogramas: cada uno recibe los suyos, a su ritmo.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use tg_testkit::{Op, Rng, SMALL, script};
use tg_vt::SYNC_HOLD_TIMEOUT;

use super::fake::Fake;
use super::support::{Viewer, cell_px, size, wait};
use crate::TerminalHost;

#[test]
fn lo_que_escribe_el_programa_llega_a_la_pantalla() {
    let fake = Fake::new();
    let (_id, program, mut viewer) = fake.open_viewed();
    program.write("hola");
    viewer.until_text("hola");
    assert_eq!(viewer.frames, 1);
    // Solo la fila que cambió.
    program.write("\r\nadiós");
    viewer.until_text("holaadiós");
    assert_eq!(viewer.frames, 2);
}

#[test]
fn en_reposo_no_sale_nada() {
    let fake = Fake::new();
    let (_id, program, mut viewer) = fake.open_viewed();
    program.write("hola");
    viewer.until_text("hola");
    assert!(viewer.is_idle());
    let frames = fake.control.count("fotograma");
    // Una pregunta no cambia la pantalla, y no despierta a nadie.
    program.write("\x1b[6n");
    program.wait_input(r"ESC[1;5R");
    assert!(viewer.is_idle());
    // El fotograma que comprueba que no hay cambios, y ninguno más.
    assert!(fake.control.count("fotograma") <= frames + 1);
}

/// Una pasada con guiones aleatorios: varios mirando a la vez, uno que lee
/// siempre, otro que lee a veces y otros que llegan y se van. Todos acaban con
/// la misma pantalla.
#[test]
fn todos_acaban_viendo_lo_mismo() {
    for seed in 0..12 {
        let mut fake = Fake::new();
        // Sin esperar entre un tamaño y otro.
        fake.host.timing.resize = Duration::ZERO;
        let (id, program, mut eager) = fake.open_viewed();
        let mut lazy = Viewer::attach(&fake.host, id);
        let mut visitor = None;
        let mut rng = Rng::new(seed);
        for op in script(seed, 160).ops {
            match op {
                Op::Feed(bytes) => program.write(bytes),
                Op::Resize { cols, rows } => {
                    wait(fake.host.resize(id, size(cols, rows), cell_px())).unwrap();
                }
                Op::Input(event) => wait(fake.host.input(id, event)).unwrap(),
                Op::Tick(_) | Op::Checkpoint => match rng.below(3) {
                    0 => visitor = None,
                    1 => visitor = Some(Viewer::attach(&fake.host, id)),
                    _ => drop(visitor.as_mut().map(Viewer::is_idle)),
                },
            }
            eager.is_idle();
            if rng.below(10) == 0 {
                lazy.is_idle();
            }
        }
        // Que no quede ni una secuencia a medias ni una retención abierta.
        program.write("\x18\x1b\\\x1b[?2026l\x1b]2;fin\x07");
        let mut late = Viewer::attach(&fake.host, id);
        let mut all = vec![&mut eager, &mut lazy, &mut late];
        all.extend(visitor.as_mut());
        for viewer in &mut all {
            viewer.until("el final del guion", |viewer| viewer.screen.title == "fin");
        }
        let fresh = Viewer::attach(&fake.host, id).screen;
        for viewer in all {
            assert_eq!(viewer.screen, fresh, "semilla {seed}");
        }
    }
}

/// Uno que no lee no acumula nada: lo que le falta se junta, y al volver recibe
/// lo último de una vez.
#[test]
fn el_que_tarda_recibe_lo_ultimo_de_una_vez_y_no_frena_a_nadie() {
    let fake = Fake::new();
    let (id, program, mut fast) = fake.open_viewed();
    let mut slow = Viewer::attach(&fake.host, id);
    for turn in 0..300 {
        program.write(format!("\x1b[{};1Hfila {turn}\x1b[K", turn % 24 + 1));
        fast.until_text(&format!("fila {turn}"));
    }
    assert!(fast.frames >= 300);
    slow.step("lo que se perdió");
    assert_eq!(slow.frames, 1);
    assert_eq!(slow.screen, fast.screen);
    assert!(slow.is_idle());
    // Y lo que pasa sin que nadie esté esperando tampoco sale atrasado.
    program.write("\x1b[2J\x1b[Huno\x1b[c");
    program.wait_input(r"ESC[?62;22c");
    program.write("\r\ndos\x1b[c");
    program.wait_input(r"ESC[?62;22c");
    let frames = fast.frames;
    fast.step("las dos líneas");
    assert_eq!((fast.text().as_str(), fast.frames), ("unodos", frames + 1));
}

/// Con el programa escribiendo sin parar, se hacen los que se piden.
#[test]
fn los_fotogramas_van_al_ritmo_de_quien_los_lee() {
    let fake = Fake::new();
    let (_id, program, mut viewer) = fake.open_viewed();
    for turn in 0..2000 {
        program.write(format!("línea {turn}\r\n"));
    }
    viewer.until_text("línea 1999");
    assert!(viewer.is_idle());
    // Uno al llegar, los recibidos y, como mucho, uno que no traía nada.
    let made = fake.control.count("fotograma");
    assert!(
        made <= viewer.frames + 2,
        "{made} hechos y {} leídos",
        viewer.frames
    );
}

#[test]
fn el_que_se_suelta_deja_de_contar() {
    let fake = Fake::new();
    let (id, program, viewer) = fake.open_viewed();
    drop(viewer);
    let frames = fake.control.count("fotograma");
    program.write("hola\x1b[c");
    program.wait_input(r"ESC[?62;22c");
    assert_eq!(fake.control.count("fotograma"), frames);
    assert_eq!(Viewer::attach(&fake.host, id).text(), "hola");
}

/// Dejar de esperar una actualización no la pierde.
#[test]
fn se_puede_dejar_de_esperar_sin_perder_nada() {
    let fake = Fake::new();
    let (_id, program, mut viewer) = fake.open_viewed();
    assert!(viewer.is_idle());
    program.write("uno\x1b[c");
    program.wait_input(r"ESC[?62;22c");
    program.write("\r\ndos\x1b[c");
    program.wait_input(r"ESC[?62;22c");
    viewer.until_text("unodos");
    assert!(viewer.frames <= 2);
}

/// Con el modo 2026 nadie ve una pantalla a medias, y no se hace ni un fotograma
/// mientras dura.
#[test]
fn durante_una_retencion_no_sale_ningun_fotograma() {
    let fake = Fake::new();
    let (_id, program, mut viewer) = fake.open_viewed();
    program.write("antes");
    viewer.until_text("antes");
    assert!(viewer.is_idle());
    let frames = fake.control.count("fotograma");
    program.write("\x1b[?2026h\x1b[2J\x1b[Hmedia\x1b[c");
    program.wait_input(r"ESC[?62;22c");
    program.write(" pantalla\x07\x1b[c");
    program.wait_input(r"ESC[?62;22c");
    // Los eventos no se retienen.
    viewer.step("la campana");
    assert_eq!(viewer.events, [tg_vt::TermEvent::Bell]);
    if viewer.text() == "antes" {
        assert_eq!(fake.control.count("fotograma"), frames);
        program.write("\x1b[?2026l");
    }
    viewer.until_text("media pantalla");
}

/// Si el programa no la cierra, sale igual cuando vence, y sin que tenga que
/// escribir nada más.
#[test]
fn una_retencion_que_no_se_cierra_vence_sola() {
    let fake = Fake::new();
    let (id, program, mut viewer) = fake.open_viewed();
    let start = Instant::now();
    program.write("\x1b[?2026hretenido\x1b[c");
    program.wait_input(r"ESC[?62;22c");
    // También para quien llega en medio y se lleva la pantalla de antes.
    let mut late = Viewer::attach(&fake.host, id);
    viewer.until_text("retenido");
    assert!(start.elapsed() >= SYNC_HOLD_TIMEOUT);
    assert!(!viewer.screen.sync_held);
    late.until_text("retenido");
}

/// El tamaño nuevo no espera a que el programa suelte la pantalla.
#[test]
fn un_cambio_de_tamano_sale_aunque_haya_una_retencion() {
    let fake = Fake::new();
    let (id, program, mut viewer) = fake.open_viewed();
    program.write("\x1b[?2026h\x1b[c");
    program.wait_input(r"ESC[?62;22c");
    let (cols, rows) = SMALL;
    wait(fake.host.resize(id, size(cols, rows), cell_px())).unwrap();
    viewer.until("el tamaño nuevo", |viewer| {
        viewer.screen.size == size(cols, rows)
    });
}

/// Un programa que repinta sin parar con el modo 2026 deja casi todos los trozos a
/// medias de una pantalla. Se ve la última entera de cada uno, y ninguna a medias.
#[test]
fn quien_repinta_sin_parar_con_retenciones_no_congela_la_pantalla() {
    const SCREEN: usize = 20 * 1024;
    // Lo que escribe un programa de una vez, que no casa con sus pantallas.
    const WRITE: usize = 65_000;
    let fake = Fake::new();
    fake.control.endless_holds.store(true, Ordering::Relaxed);
    let (_id, program, mut viewer) = fake.open_viewed();
    let mut output = Vec::new();
    let mut ends = Vec::new();
    for turn in 0..60 {
        let start = output.len();
        output.extend(format!("\x1b[?2026h\x1b[2J\x1b[Hempieza {turn}\r\n").bytes());
        while output.len() < start + SCREEN {
            output.extend(b"\x1b[3Hrelleno\x1b[K");
        }
        // Lo que va suelto entre una retención y otra también se ve.
        output.extend(format!("\x1b[2Hacaba {turn}\x1b[?2026l\x1b[4H{turn}").bytes());
        ends.push(output.len());
    }
    let mut written = 0;
    for part in output.chunks(WRITE) {
        written += part.len();
        let last = ends.iter().filter(|end| **end <= written).count() - 1;
        // Ya está esperando cuando llega el trozo.
        assert!(viewer.is_idle());
        program.write(part);
        viewer.step("la última pantalla entera");
        assert_eq!(
            viewer.rows()[..4],
            [
                format!("empieza {last}"),
                format!("acaba {last}"),
                "relleno".to_owned(),
                last.to_string(),
            ]
        );
    }
    assert_eq!(viewer.frames, output.chunks(WRITE).count());
    // Y al núcleo le ha llegado todo, en orden.
    assert!(fake.control.output() == output);
}
