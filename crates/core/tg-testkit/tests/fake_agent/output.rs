//! Lo que escribe.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use tg_testkit::fake_agent::{FloodCheck, Order, Script};

use crate::support::{Agent, command, contains, run};

#[test]
fn escribe_cada_orden_tal_cual_y_en_orden() {
    let script = [
        Order::Write("hola\n".into()),
        Order::Write(b"\x00\xff\x1b[31mrojo\r\n".into()),
        Order::SyncBegin,
        Order::Title("un título".into()),
        Order::SyncEnd,
        Order::AltEnter,
        Order::Win32Input(true),
        Order::KittyPush(1),
        Order::KittyPop,
        Order::Win32Input(false),
        Order::AltLeave,
        Order::Osc7("file:///tmp".into()),
        Order::Osc8 {
            url: "https://a.example".into(),
            text: "ver".into(),
        },
        Order::Osc133("A".into()),
        Order::Osc7501("state=working".into()),
    ];
    let expected: Vec<u8> = script
        .iter()
        .flat_map(|order| order.sequence().unwrap())
        .collect();
    let finished = run(script);
    assert_eq!(finished.output, expected);
    assert_eq!((finished.code, finished.errors.as_str()), (Some(0), ""));
}

#[test]
fn lo_que_el_guion_deja_abierto_no_lo_cierra_nadie() {
    let open = b"\x1b[?1049h\x1b[?2026hdentro";
    for ending in [Order::Die(9), Order::Exit(9)] {
        let finished = run([
            Order::AltEnter,
            Order::SyncBegin,
            Order::Write("dentro".into()),
            ending,
        ]);
        assert_eq!(finished.output, open);
        assert_eq!(finished.code, Some(9));
    }
}

#[test]
fn la_salida_lenta_llega_a_trozos() {
    let mut agent = Agent::start([
        Order::Write("uno".into()),
        // Hasta que el test no lo diga, no sigue.
        Order::Read(Some(b"\n".into())),
        Order::Write("dos".into()),
        Order::Sleep(300),
        Order::Write("tres".into()),
    ]);
    agent.wait_text("uno");
    assert!(!contains(&agent.output(), b"dos"));
    let start = Instant::now();
    agent.send(b"\n");
    agent.wait_text("dos");
    agent.wait_text("tres");
    assert!(start.elapsed() >= Duration::from_millis(300));
}

#[test]
fn cien_megas_llegan_enteros() {
    let file = Script::from([Order::Flood(100), Order::Exit(4)])
        .save_temp()
        .unwrap();
    let mut child = command()
        .arg(file.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    let mut check = FloodCheck::default();
    let mut stdout = child.stdout.take().unwrap();
    let mut buffer = vec![0; 64 * 1024];
    // Si algo falla aquí, soltar la tubería hace que el proceso acabe.
    while let count @ 1.. = std::io::Read::read(&mut stdout, &mut buffer).unwrap() {
        check.feed(&buffer[..count]);
    }
    println!("100 MiB en {:?}", start.elapsed());
    let summary = check.finish();
    assert_eq!(child.wait().unwrap().code(), Some(4));
    assert_eq!(summary.problem(100), None);
    assert_eq!(summary.other, 0);
}

#[test]
fn con_la_salida_cerrada_lo_dice_y_acaba() {
    let file = Script::from([Order::Flood(1)]).save_temp().unwrap();
    let mut child = command()
        .arg(file.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(122));
    let errors = String::from_utf8(output.stderr).unwrap();
    assert!(errors.starts_with("fake-agent: `flood 1`: "), "{errors}");
}

/// En la línea de órdenes no hacen falta comillas: el programa se encuentra
/// por el `PATH` y el guion, por la carpeta actual.
#[test]
fn un_shell_lo_lanza_sin_comillas() {
    let finished = Agent::start_with([Order::Write("hola".into()), Order::Exit(3)], |file| {
        let program = command();
        let dir = std::path::Path::new(program.get_program())
            .parent()
            .unwrap();
        let old = std::env::var_os("PATH").unwrap();
        let path = std::env::join_paths(
            [dir.to_owned()]
                .into_iter()
                .chain(std::env::split_paths(&old)),
        )
        .unwrap();
        let line = format!("fake-agent {}", file.name());
        let mut command = if cfg!(windows) {
            let mut command = Command::new("cmd");
            command.args(["/d", "/c", &line]);
            command
        } else {
            let mut command = Command::new("sh");
            command.args(["-c", &line]);
            command
        };
        command.env("PATH", path);
        command
    })
    .finish();
    assert_eq!(finished.output, b"hola");
    assert_eq!(finished.code, Some(3), "{}", finished.errors);
}
