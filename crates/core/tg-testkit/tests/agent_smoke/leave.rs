//! Salir: con dos Ctrl+C, y nada más.

use tg_testkit::fake_agent::{Order, Report};

use crate::support::{Ran, Stage, main_screen, read_ctrl_c, run_in_time, script, trust_dialog};

/// Lo que tarda en salir, y lo que dice detrás de eso la línea del arranque.
#[track_caller]
fn left(ran: &Ran) -> (u64, &str) {
    let start = "Arranque: llega a su pantalla principal en ";
    let line = ran
        .out
        .lines()
        .find(|line| line.starts_with(start))
        .unwrap();
    let times = line.strip_prefix(start);
    let (arrived, rest) = times.unwrap().split_once(" ms y sale en ").unwrap();
    assert!(arrived.parse::<u64>().is_ok(), "{line}");
    let (left, rest) = rest.split_once(" ms, ").unwrap();
    (left.parse().unwrap(), rest)
}

#[test]
fn sale_con_dos_ctrl_c_y_no_manda_otra_cosa() {
    let orders = [
        main_screen(),
        read_ctrl_c(),
        read_ctrl_c(),
        // Por si llegara algo más.
        Order::Query {
            timeout_ms: 200,
            bytes: Vec::new(),
        },
        Order::Exit(0),
    ];
    let (stage, ran) = run_in_time(&orders, |_, ran| ran.out.contains("con 2 Ctrl+C\n"));
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{ran:?}");
    assert_eq!(stage.received(), b"\x03\x03");
    let last = stage.reports().pop().unwrap();
    assert!(
        matches!(&last, Report::NoReply { bytes, .. } if bytes.is_empty()),
        "{last:?}"
    );
    // Los 400 ms de entre los dos, y los 200 del final. Y ningún aviso.
    let (left, rest) = left(&ran);
    assert!((600..=2000).contains(&left), "{ran:?}");
    assert_eq!(rest, "con 2 Ctrl+C");
    let asks: Vec<&str> = ran.out.lines().rev().take(1).collect();
    let nothing = "Lo que pregunta al terminal: nombre y versión (CSI > q): no; tamaño de celda \
                   (CSI 16 t): no; estado del programa (OSC 7501): no; imágenes de kitty \
                   (APC G, a=q): no";
    assert_eq!(asks, [nothing]);
}

/// Un hijo que se suelta tampoco se queda: en Windows no le dejan, y en los demás lo
/// alcanza el cierre, como mira `Stage::run`.
#[track_caller]
fn assert_nothing_detached(stage: &Stage) {
    let refused = |report: &Report| matches!(report, Report::ChildFailed(_));
    assert_eq!(stage.reports().iter().any(refused), cfg!(windows));
    assert_eq!(stage.pids().len(), if cfg!(windows) { 2 } else { 3 });
}

#[test]
fn si_sale_con_el_primero_no_manda_el_segundo() {
    let orders = [
        Order::Child { detached: true },
        main_screen(),
        read_ctrl_c(),
        Order::Exit(0),
    ];
    let (stage, ran) = run_in_time(&orders, |_, ran| ran.out.contains("con 1 Ctrl+C\n"));
    assert_eq!(ran.code, Some(0), "{ran:?}");
    assert_eq!(left(&ran).1, "con 1 Ctrl+C");
    assert_eq!(stage.received(), b"\x03");
    assert_nothing_detached(&stage);
}

/// Tarda más de 5 segundos a propósito: uno en creerse la pantalla y los tres que tiene
/// para salir.
#[test]
fn si_no_hace_caso_lo_mata() {
    let stage = Stage::new(script([
        Order::Child { detached: true },
        main_screen(),
        Order::Read(None),
    ]));
    let ran = stage.run(&[]);
    assert_eq!(ran.code, Some(1), "{ran:?}");
    let problem = "esperando a que salga: sigue vivo 3s después del primer Ctrl+C, y se ha matado";
    assert!(ran.out.contains(problem), "{ran:?}");
    assert_eq!(stage.received(), b"\x03\x03");
    assert_nothing_detached(&stage);
}

#[test]
fn salir_con_otro_codigo_es_un_fallo() {
    let stage = Stage::new(script([main_screen(), read_ctrl_c(), Order::Exit(3)]));
    let ran = stage.run(&[]);
    assert_eq!(ran.code, Some(1), "{ran:?}");
    let problem = "esperando a que salga: ha acabado con el código 3, y no con el código 0";
    assert!(ran.out.contains(problem), "{ran:?}");
}

/// El segundo Ctrl+C contestaría por el usuario.
#[test]
fn si_al_salir_se_abre_un_dialogo_no_manda_el_segundo() {
    let orders = [
        main_screen(),
        read_ctrl_c(),
        trust_dialog(),
        Order::Read(None),
    ];
    let (stage, ran) = run_in_time(&orders, |stage, _| stage.received() == b"\x03");
    assert_eq!(ran.code, Some(1), "{ran:?}");
    let problem = "esperando a que salga: enseña algo que tiene que contestar el usuario";
    assert!(ran.out.contains(problem), "{ran:?}");
    assert_eq!(stage.received(), b"\x03");
}

/// El plazo de la app es de tres segundos, y con dos ya hay que mirarlo (nota 0003).
#[test]
fn si_tarda_en_salir_lo_avisa() {
    let orders = [
        main_screen(),
        read_ctrl_c(),
        read_ctrl_c(),
        Order::Sleep(1700),
        Order::Exit(0),
    ];
    let (_, ran) = run_in_time(&orders, |_, ran| ran.code == Some(0));
    assert_eq!(ran.code, Some(0), "{ran:?}");
    let notice = "con 2 Ctrl+C. AVISO: tarda más de 2 s en salir, y el plazo de la app es de 3 \
                  (nota 0003)";
    assert_eq!(left(&ran).1, notice);
}
