//! De punta a punta: el ratón de GPUI en la vista, el núcleo, el terminal del sistema y
//! `fake-agent`, que dice lo que le llega. Sin ventana.

#![cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64"),
))]

use gpui::{ClipboardItem, Modifiers as Held, MouseButton, ScrollDelta, TestAppContext, point};
use tg_testkit::fake_agent::{self, Order, Report, Script, ScriptFile, reports};

use crate::live::{Home, Session};
use crate::testing::{at, near};

const NONE: Held = Held {
    control: false,
    alt: false,
    shift: false,
    platform: false,
    function: false,
};

/// `fake-agent` con ese guion, en una vista de 60 por 10 en la raíz de la app. La carpeta
/// del guion se borra al soltarla, y para eso tiene que soltarse después: mientras el
/// programa esté en ella, Windows no deja.
fn run(cx: &mut TestAppContext, home: &Home, orders: Vec<Order>) -> (ScriptFile, Session) {
    let script = Script::from(orders).save_temp().unwrap();
    let config = home.config(&fake_agent::path().unwrap(), &[script.name()]);
    let mut session = Session::open(cx, config, script.dir(), (60, 10));
    session.bench.in_root();
    (script, session)
}

/// Lo que dice `fake-agent` que ha recibido, en lo que se ve.
fn received(session: &mut Session) -> Vec<u8> {
    let screen = session.rows().join("\r\n");
    let bytes = reports(screen.as_bytes()).into_iter().filter_map(|report| {
        let Report::Received(bytes) = report else {
            return None;
        };
        Some(bytes)
    });
    bytes.flatten().collect()
}

fn copied(session: &Session) -> Option<String> {
    session.bench.cx.read_from_clipboard()?.text()
}

fn wheel(session: &mut Session, notches: f32) {
    let delta = ScrollDelta::Lines(point(0., 3. * notches));
    session.bench.wheel(at(3, 2), delta, NONE);
}

/// La primera línea que se ve, y cuántas hay debajo de la última.
fn place(session: &mut Session) -> (u64, u64) {
    let bench = &session.bench;
    let read = |view: &crate::TerminalView, _: &gpui::App| {
        (view.frame().top_line, view.frame().lines_below())
    };
    bench.view.read_with(&bench.cx, read)
}

#[gpui::test]
fn se_copia_lo_que_ya_no_se_ve(cx: &mut TestAppContext) {
    let home = Home::new();
    let lines: String = (0..40).map(|line| format!("línea {line}\r\n")).collect();
    let (_script, mut session) = run(
        cx,
        &home,
        vec![
            Order::Raw,
            Order::Write(lines.into()),
            Order::Read(Some(b"!".to_vec())),
            Order::Exit(0),
        ],
    );
    session.until_rows(&["línea 38", "línea 39"]);
    let (bottom, _) = place(&mut session);

    // Dos muescas hacia arriba, y de la mitad de una línea a la de otra.
    wheel(&mut session, 2.);
    session.until("seis más arriba", |session| {
        place(session) == (bottom - 6, 6)
    });
    session.bench.drag(near(6., 1.5), near(8., 3.5), NONE);
    let rows = session.rows();
    let number: u32 = rows[1].strip_prefix("línea ").unwrap().parse().unwrap();
    let expected = format!("{number}\nlínea {}\nlínea {}", number + 1, number + 2);
    session.press("ctrl-c", "", &[]);
    session.until("la copia", |session| copied(session).is_some());
    assert_eq!(copied(&session), Some(expected.clone()));

    // Y al pegarlo vuelve abajo, y el programa recibe lo mismo.
    session.press("ctrl-shift-v", "", &[]);
    let sent = expected.replace('\n', "\r");
    session.until("lo pegado", |session| received(session) == sent.as_bytes());
    assert_eq!(place(&mut session).1, 0);

    // Con el programa acabado, igual.
    session.press("!", "!", &["!"]);
    session.until_ended();
    let (bottom, _) = place(&mut session);
    wheel(&mut session, 5.);
    session.until("arriba", |session| place(session).0 == bottom - 15);
    session
        .bench
        .mouse_down(at(1, 4), MouseButton::Left, NONE, 3);
    session.bench.mouse_up(at(1, 4), MouseButton::Left, NONE);
    let expected = session.rows()[4].clone();
    assert!(expected.starts_with("línea "), "{expected}");
    session.press("ctrl-c", "", &[]);
    session.until("la otra copia", |session| {
        copied(session).as_ref() == Some(&expected)
    });
}

#[gpui::test]
fn un_programa_recibe_el_clic_y_la_rueda(cx: &mut TestAppContext) {
    let home = Home::new();
    let (arrow, end) = (b"\x1b[A", b"\x1b[<64;4;3M");
    let (_script, mut session) = run(
        cx,
        &home,
        vec![
            Order::Raw,
            Order::AltEnter,
            Order::Write(b"flechas\r\n".to_vec()),
            Order::Read(Some(arrow.repeat(3))),
            Order::Write(b"\x1b[?1000h\x1b[?1006hraton\r\n".to_vec()),
            Order::Read(Some(end.to_vec())),
            Order::Hang,
        ],
    );
    session.until_rows(&["flechas"]);
    wheel(&mut session, 1.);
    session.until("que pida el ratón", |session| {
        session.rows().iter().any(|row| row == "raton")
    });
    session.bench.drag(at(3, 2), at(5, 4), NONE);
    wheel(&mut session, 1.);
    let expected = [&arrow.repeat(3), &b"\x1b[<0;4;3M\x1b[<0;6;5m"[..], end].concat();
    session.until("el clic y la rueda", |session| {
        received(session) == expected
    });
}

/// Sin pegado entre corchetes cada línea acaba en Intro, así que un shell las ejecuta. Con
/// él llegan como están, y el programa sabe que son un pegado. En los dos casos, el núcleo
/// cambia por espacios lo que podría hacerse pasar por una tecla.
#[gpui::test]
fn asi_llega_lo_que_se_pega(cx: &mut TestAppContext) {
    let home = Home::new();
    let end = b"!\x1b[201~";
    let (_script, mut session) = run(
        cx,
        &home,
        vec![
            Order::Raw,
            Order::Write(b"suelto\r\n".to_vec()),
            Order::Read(Some(b"!".to_vec())),
            Order::Write(b"\x1b[?2004hentero\r\n".to_vec()),
            Order::Read(Some(end.to_vec())),
            Order::Hang,
        ],
    );
    session.until_rows(&["suelto"]);
    let text = "ls\r\n\tdir\n\u{3}\u{1b}[201~!".to_owned();
    let item = ClipboardItem::new_string(text);
    session.bench.cx.write_to_clipboard(item);
    session.press("ctrl-shift-v", "", &[]);
    session.until_rows(&["entero"]);
    let loose = b"ls\r\tdir\r  [201~!";
    assert_eq!(received(&mut session), loose);
    session.press("ctrl-shift-v", "", &[]);
    let whole = b"\x1b[200~ls\n\tdir\n  [201~!\x1b[201~";
    session.until("lo pegado", |session| {
        received(session) == [&loose[..], whole].concat()
    });
}
