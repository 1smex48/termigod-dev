//! Parar `agent-smoke` a medias: el agente no se queda nunca.

use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use tg_term::{ProgramExit, TermUpdate, TerminalHost, Updates};
use tg_testkit::fake_agent::{Order, Role};
use tg_vt::{Frame, Key, Modifiers};

use crate::support::{LIMIT, Stage, assert_says_nothing, main_screen, script, wait_gone};
use crate::terminal::{block_on, host, open_spec, press};

/// Un agente que se queda pintando algo que no es su pantalla principal.
fn stuck() -> Stage {
    Stage::new(script([Order::Write("SECRETO".into()), Order::Hang]))
}

/// Como cuando lo mata el sistema: no tiene ocasión de cerrar nada.
#[test]
fn si_lo_matan_el_agente_y_su_hijo_mueren_con_el() {
    let stage = stuck();
    let mut smoke = stage.command(&[]).spawn().unwrap();
    let pids = stage.wait_two_pids();
    smoke.kill().unwrap();
    let said = smoke.wait_with_output().unwrap();
    assert_says_nothing(&String::from_utf8(said.stdout).unwrap());
    assert_says_nothing(&String::from_utf8(said.stderr).unwrap());
    for pid in pids {
        wait_gone(pid);
    }
}

#[test]
fn con_ctrl_c_cierra_lo_que_tiene_abierto_y_lo_dice() {
    let stage = stuck();
    stopped(&stage, &[], || drop(stage.wait_two_pids()));
}

/// Ni manda el segundo mensaje, ni sigue la conversación para mirarla.
#[test]
fn con_ctrl_c_a_la_mitad_de_los_mensajes_no_hace_nada_mas() {
    let mut orders = vec![
        main_screen(),
        Order::Read(Some("hola".into())),
        Order::Write("\x1b[6;1H> di hola".into()),
        Order::Read(Some(b"\r".into())),
        Order::Osc7501("state=working".into()),
    ];
    orders.push(Order::Read(None));
    let stage = Stage::of(Role::Codex, [script(orders).into()]);
    let args = stage.args(&["--status"]);
    let start = Instant::now();
    let shown = stopped(&stage, &args, || {
        while !stage.received().ends_with(b"\r") {
            assert!(start.elapsed() < LIMIT, "{:?}", stage.reports());
            thread::sleep(Duration::from_millis(5));
        }
    });
    assert_eq!(stage.received(), b"di hola\r");
    assert_eq!(stage.launches().len(), 1);
    assert!(!shown.contains("Sigue la "), "{shown}");
}

/// Lo lanza dentro de un terminal, como una persona, y pulsa Ctrl+C cuando acaba `wait`. Da
/// lo que queda en la pantalla.
#[track_caller]
fn stopped(stage: &Stage, args: &[String], wait: impl FnOnce()) -> String {
    let host = host();
    let smoke = Path::new(env!("CARGO_BIN_EXE_agent-smoke"));
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let spec = open_spec(smoke, args, here, stage.env());
    let id = block_on(host.open(spec)).unwrap();
    let (mut screen, mut updates) = block_on(host.attach(id)).unwrap();
    wait();
    let pids = stage.wait_two_pids();
    block_on(host.input(id, press(Key::Char('c'), Modifiers::CTRL))).unwrap();

    let mut exit = None;
    let mut output_ended = false;
    while exit.is_none() || !output_ended {
        let update: TermUpdate = block_on(updates.next()).unwrap();
        if let Some(frame) = update.frame {
            screen.apply(frame).unwrap();
        }
        exit = exit.or(update.exit);
        output_ended |= update.output_ended;
    }
    let shown = text(&screen);
    assert_says_nothing(&shown);
    assert!(shown.contains("FALLA"), "{shown}");
    assert!(shown.contains("parado con Ctrl+C"), "{shown}");
    assert_eq!(exit, Some(ProgramExit::Code(1)));
    for pid in pids {
        wait_gone(pid);
    }
    shown
}

/// Lo que se lee, con las filas largas de una pieza.
fn text(screen: &Frame) -> String {
    let mut text = String::new();
    for row in &screen.rows {
        text.push_str(&row.text());
        if !row.wrapped {
            text.push('\n');
        }
    }
    text
}
