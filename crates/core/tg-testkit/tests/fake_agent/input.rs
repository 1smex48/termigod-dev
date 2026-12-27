//! Lo que recibe.

use std::time::{Duration, Instant};

use tg_testkit::fake_agent::{self, Order, Report, reports};

use crate::support::{Agent, run};

fn query(timeout_ms: u32, bytes: &str) -> Order {
    Order::Query {
        timeout_ms,
        bytes: bytes.into(),
    }
}

/// Todo lo que dice haber recibido, junto. Ningún aviso lleva más de 16 bytes,
/// para que quepa en 80 columnas.
fn received(reports: &[Report]) -> Vec<u8> {
    reports
        .iter()
        .filter_map(|report| match report {
            Report::Received(bytes) => {
                assert!((1..=16).contains(&bytes.len()), "{report:?}");
                Some(bytes.as_slice())
            }
            _ => None,
        })
        .collect::<Vec<_>>()
        .concat()
}

#[test]
fn una_consulta_dice_lo_que_llego_y_lo_demas_queda_para_luego() {
    // Antes de mirar el reloj, por si hay que compilarlo.
    fake_agent::path().unwrap();
    let start = Instant::now();
    let mut agent = Agent::start([
        query(60_000, "\x1b[6n"),
        query(60_000, ""),
        Order::Read(Some("fin".into())),
        Order::Read(None),
    ]);
    agent.wait_text("\x1b[6n");
    // La respuesta partida, otra pegada detrás y texto detrás de la marca.
    agent.send(b"\x1b[5;");
    std::thread::sleep(Duration::from_millis(50));
    agent.send(b"7R\x1b[?62;22cabfincd");
    let finished = agent.finish();
    let reports = finished.reports();
    let [
        Report::Reply {
            elapsed_ms,
            bytes: first,
        },
        Report::Reply { bytes: second, .. },
        rest @ ..,
    ] = &reports[..]
    else {
        panic!("{reports:?}");
    };
    // No puede haber tardado más que el test entero.
    let longest = start.elapsed().as_millis();
    assert!(
        (50..=longest).contains(&(*elapsed_ms).into()),
        "{elapsed_ms}, de {longest}"
    );
    assert_eq!(first, b"\x1b[5;7R");
    assert_eq!(second, b"\x1b[?62;22c");
    assert_eq!(
        rest,
        [
            Report::Received("abfin".into()),
            Report::MarkerSeen,
            Report::Received("cd".into()),
            Report::InputEnded
        ]
    );
}

/// Es para pintar una cosa u otra, así que no dice nada ni deja nada pendiente. Detrás
/// pregunta lo que contestan todos, para no agotar el plazo.
#[test]
fn si_nadie_contesta_se_salta_la_orden_siguiente() {
    let if_reply = |timeout_ms, bytes: &str| Order::IfReply {
        timeout_ms,
        bytes: bytes.into(),
    };
    let mut agent = Agent::start([
        if_reply(60_000, "\x1b[16t"),
        Order::Write("uno".into()),
        if_reply(60_000, "\x1b[>q"),
        Order::Write("dos".into()),
        if_reply(50, "\x1b[18t"),
        Order::Write("tres".into()),
        Order::Write("cuatro".into()),
        Order::Read(None),
    ]);
    agent.wait_text("\x1b[16t\x1b[c");
    agent.send(b"\x1b[6;16;8t\x1b[?62;22c");
    agent.wait_text("\x1b[>q\x1b[c");
    agent.send(b"\x1b[?62;22c");
    agent.wait_text("cuatro");
    agent.send(b"x");
    let finished = agent.finish();
    assert_eq!(
        String::from_utf8(finished.output).unwrap(),
        "\x1b[16t\x1b[cuno\x1b[>q\x1b[c\x1b[18t\x1b[ccuatro<<0:rx:x>>\r\n<<1:rx-end:eof>>\r\n"
    );
    assert_eq!(finished.code, Some(0));
}

/// Una tecla puede llegar mientras se espera la respuesta: ni la estropea ni se pierde.
#[test]
fn lo_que_llega_delante_de_la_respuesta_queda_para_luego() {
    let if_reply = |bytes: &str| Order::IfReply {
        timeout_ms: 60_000,
        bytes: bytes.into(),
    };
    let mut agent = Agent::start([
        if_reply("\x1b[16t"),
        Order::Write("uno".into()),
        if_reply("\x1b[>q"),
        Order::Write("dos".into()),
        Order::Read(Some("\x03x".into())),
    ]);
    agent.wait_text("\x1b[16t\x1b[c");
    agent.send(b"\x03\x1b[6;16;8t\x1b[?62;22c");
    agent.wait_text("\x1b[>q\x1b[c");
    agent.send(b"x\x1b[?62;22c");
    let finished = agent.finish();
    assert_eq!(
        String::from_utf8(finished.output).unwrap(),
        "\x1b[16t\x1b[cuno\x1b[>q\x1b[c<<0:rx:\\x03x>>\r\n<<1:rx-end:marker>>\r\n"
    );
    assert_eq!(finished.code, Some(0));
}

#[test]
fn una_consulta_sin_respuesta_vence_con_lo_que_llego() {
    let mut agent = Agent::start([
        query(200, "\x1b[c"),
        query(200, "\x1b[c"),
        query(60_000, ""),
    ]);
    let expired = agent.wait_report("el primer plazo", |report| match report {
        Report::NoReply { elapsed_ms, bytes } => Some((*elapsed_ms, bytes.clone())),
        _ => None,
    });
    assert!(expired.0 >= 200 && expired.1.is_empty(), "{expired:?}");
    // Tarde, y a medias: la da la orden siguiente que la vea entera.
    agent.send(b"x\x1b[?6");
    agent.wait_for("el segundo plazo", |output| {
        (reports(output).len() == 2).then_some(())
    });
    agent.send(b"2c");
    let reports = agent.finish().reports();
    // Según cuándo llegara, el principio lo dio el segundo plazo o el final.
    let all: Vec<u8> = reports
        .iter()
        .flat_map(|report| match report {
            Report::NoReply { bytes, .. } | Report::Reply { bytes, .. } => bytes.clone(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(reports.len(), 3);
    assert_eq!(all, b"x\x1b[?62c");
}

#[test]
fn una_consulta_con_la_entrada_cerrada_no_espera_al_plazo() {
    let reports = run([query(60_000, "\x1b[c")]).reports();
    assert!(
        matches!(&reports[..], [Report::NoReply { elapsed_ms, bytes }]
            if *elapsed_ms < 30_000 && bytes.is_empty()),
        "{reports:?}"
    );
}

#[test]
fn dice_cada_byte_que_recibe_hasta_la_marca_aunque_llegue_partida() {
    let mut all: Vec<u8> = (0..=255).collect();
    // Un principio de la marca que no sigue, y la marca partida.
    all.extend(b"--fi--fi");
    let mut agent = Agent::start([Order::Read(Some("--fin".into())), Order::Exit(0)]);
    agent.send(&all);
    agent.wait_for("todo menos el final", |output| {
        (received(&reports(output)) == all).then_some(())
    });
    agent.send(b"n");
    let reports = agent.finish().reports();
    all.push(b'n');
    assert_eq!(received(&reports), all);
    assert_eq!(reports.last(), Some(&Report::MarkerSeen));
}

#[test]
fn sin_marca_lee_hasta_el_fin_de_la_entrada() {
    let mut agent = Agent::start([Order::Read(None), Order::Read(Some("a".into()))]);
    let sent = "ñ😀\r\n\x03\x04\x1a".repeat(500);
    agent.send(sent.as_bytes());
    let reports = agent.finish().reports();
    assert_eq!(received(&reports), sent.as_bytes());
    assert_eq!(
        reports[reports.len() - 2..],
        [Report::InputEnded, Report::InputEnded]
    );
}

#[test]
fn sin_terminal_no_hay_modo_crudo_ni_teclas() {
    for (order, name) in [(Order::Raw, "raw"), (Order::Keys, "keys")] {
        let finished = run([order, Order::Write("no llega".into())]);
        assert_eq!(finished.code, Some(122));
        assert_eq!(
            finished.errors.trim_end(),
            format!("fake-agent: `{name}`: la entrada no es un terminal")
        );
        assert_eq!(finished.output, b"");
    }
    // Volver al modo de antes sí se puede, porque nunca se dejó.
    assert_eq!(run([Order::Cooked]).code, Some(0));
}
