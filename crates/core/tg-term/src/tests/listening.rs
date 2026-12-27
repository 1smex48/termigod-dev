//! Escuchar un terminal: los eventos y el final, y ni un fotograma.
//!
//! Los fotogramas se cuentan en el núcleo, con el espía: que a quien escucha no le
//! llegue ninguno no dice que no se haya hecho.

use std::sync::atomic::Ordering;

use tg_vt::{ProgramState, Scroll, TermEvent};

use super::events::{cwd, notification, title, write};
use super::fake::Fake;
use super::status::{says, tracker};
use super::support::{Listener, PANIC_FEED, Viewer, wait, wait_for};
use crate::inbox::CHUNK;
use crate::update::MAX_EVENTS;
use crate::{ProgramExit, TerminalHost};

/// Lo que cuenta del estado, en orden: de qué registro y qué.
fn told(events: &[TermEvent]) -> Vec<(&str, ProgramState)> {
    let reports = events.iter().filter_map(|event| match event {
        TermEvent::ProgramStatus(status) => Some((status.id.as_str(), status.state)),
        _ => None,
    });
    reports.collect()
}

#[test]
fn con_100_mib_de_salida_y_solo_un_oyente_no_se_hace_ningun_fotograma() {
    const TOTAL: usize = 100 * 1024 * 1024;
    let fake = Fake::new();
    let (id, program) = fake.open();
    let mut listener = Listener::attach(&fake.host, id);
    // Esperando desde el principio, que es cuando a una vista se le haría.
    assert!(listener.is_idle());
    let block = "lo que escribe un programa sin parar\r\n".repeat(CHUNK / 38);
    program.write(says("working", ""));
    for _ in 0..TOTAL.div_ceil(block.len()) {
        program.write(&block);
    }
    program.write(format!("{}fin", says("done", "")));
    program.exit(0);
    program.end_output();
    listener.until("el final", |heard| {
        heard.output_ended && heard.exit.is_some()
    });
    assert!(fake.control.fed_bytes.load(Ordering::Relaxed) > TOTAL);
    assert_eq!(fake.control.count("fotograma"), 0);
    let told = told(&listener.heard.events);
    assert_eq!(
        told,
        [("", ProgramState::Working), ("", ProgramState::Done)]
    );
    // Quien se ponga a mirar ve lo último, con el único que se hace.
    let viewer = Viewer::attach(&fake.host, id);
    assert_eq!(viewer.rows()[22..], [&block[..36], "fin"]);
    assert_eq!(fake.control.count("fotograma"), 1);
}

#[test]
fn un_oyente_y_una_vista_a_la_vez_reciben_cada_uno_lo_suyo() {
    let fake = Fake::new();
    let (id, program, mut viewer) = fake.open_viewed();
    let mut listener = Listener::attach(&fake.host, id);
    let mut slow = Listener::attach(&fake.host, id);
    for turn in 0..300 {
        let state = ["working", "idle"][turn % 2];
        program.write(format!("{}\x1b[Hturno {turn}\x07", says(state, "")));
        viewer.until_text(&format!("turno {turn}"));
        listener.until("el aviso", |heard| told(&heard.events).len() == turn + 1);
    }
    assert!(viewer.frames >= 300);
    assert!(viewer.is_idle() && listener.is_idle());
    // Quien escucha no hace que se haga ninguno de más: el de llegar, los que ha
    // recibido la vista y, como mucho, uno por vuelta que no traía nada.
    let made = fake.control.count("fotograma");
    assert!(made <= viewer.frames + 2, "{made} y {}", viewer.frames);
    // El que no ha leído nada no ha frenado a nadie, y al volver lo tiene todo junto.
    slow.until("lo que se perdió", |heard| !heard.events.is_empty());
    assert_eq!(slow.wakes, 1);
    assert!(slow.is_idle());
    let known = [&viewer.events, &listener.heard.events, &slow.heard.events].map(|events| {
        let tracker = tracker(events);
        (tracker.state(), tracker.has_worked())
    });
    assert!(known.iter().all(|one| *one == known[0]), "{known:?}");
    // Y sin la vista, ninguno más.
    drop(viewer);
    let made = fake.control.count("fotograma");
    write(&program, &says("done", ""));
    listener.until("el último", |heard| told(&heard.events).len() == 301);
    assert_eq!(fake.control.count("fotograma"), made);
}

/// Lo que pasó antes no le llega, porque es de quien mire la pantalla, y a ese
/// tampoco se lo quita. El título no llega nunca.
#[test]
fn al_engancharse_se_sabe_como_esta_el_terminal() {
    let fake = Fake::new();
    let (id, program) = fake.open();
    // Una respuesta que no se pudo dar, y tantos avisos que se tira alguno.
    program.full.store(true, Ordering::Relaxed);
    let old = format!("\x1b[c{}", "\x1b]9;viejo\x07".repeat(MAX_EVENTS));
    program.write(&old);
    wait_for("que lo lea", String::new, || {
        fake.control.fed_bytes.load(Ordering::Relaxed) == old.len()
    });
    // Cuando contesta a esto ya ha acabado con lo anterior.
    wait(fake.host.scroll(id, Scroll::Bottom)).unwrap();
    program.full.store(false, Ordering::Relaxed);
    let story = [says("working", "a"), says("clear", ""), says("done", "")];
    let before = format!(
        "\x1b]2;uno\x07\x1b]9;hola\x07\x1b]7;file://yo/a\x07{}",
        story.concat()
    );
    write(&program, &before);
    let mut listener = Listener::attach(&fake.host, id);
    listener.until("cómo está", |heard| !heard.events.is_empty());
    assert_eq!(listener.heard.events[0], cwd("file://yo/a"));
    assert_eq!(
        told(&listener.heard.events),
        [
            ("a", ProgramState::Working),
            ("", ProgramState::Clear),
            ("", ProgramState::Done),
        ]
    );
    assert_eq!(listener.heard.events.len(), 4);
    // Desde aquí, todo menos el título, que ni siquiera lo despierta.
    write(&program, "\x1b]2;dos\x07");
    assert!(listener.is_idle());
    write(&program, "\x1b]9;otra\x07\x1b]2;tres\x07");
    listener.until("el aviso", |heard| heard.events.len() == 5);
    assert_eq!(listener.heard.events[4], notification("otra"));
    program.exit(3);
    listener.until("la salida", |heard| heard.exit.is_some());
    // Lo que se perdió antes de llegar tampoco es cosa suya.
    let lost = (listener.heard.lost_replies, listener.heard.lost_events);
    assert_eq!(lost, (0, 0));
    // La primera vista recibe lo mismo que si no escuchara nadie.
    let mut viewer = Viewer::attach(&fake.host, id);
    viewer.step("lo de antes");
    assert_eq!((viewer.lost_replies, viewer.lost_events), (1, 2));
    for event in [notification("hola"), notification("otra"), title("tres")] {
        assert!(
            viewer.events.contains(&event),
            "{event:?} en {}",
            viewer.describe()
        );
    }
    // Y quien escucha tarde sabe también que el programa acabó.
    let mut late = Listener::attach(&fake.host, id);
    late.until("cómo está", |heard| heard.exit.is_some());
    assert_eq!(late.heard.exit, Some(ProgramExit::Code(3)));
    assert_eq!(late.heard.events.len(), 4);
    assert_eq!(fake.control.count("fotograma"), 1);
}

/// Que nadie mire la pantalla no cambia nada para el programa.
#[test]
fn si_solo_escucha_alguien_el_terminal_hace_lo_de_siempre() {
    let fake = Fake::new();
    let (id, program) = fake.open();
    let mut listener = Listener::attach(&fake.host, id);
    assert!(listener.is_idle());
    // Contesta a lo que pregunta, también con la pantalla retenida, que vence sola.
    program.write("\x1b[?2026hentera\x1b[?2026l\x1b[?2026h\rretenido\x1b[6n");
    program.wait_input(r"ESC[1;9R");
    // De una vez: solo se parte para poder enseñar la pantalla que va entera.
    assert_eq!(fake.control.count("bytes"), 1);
    wait_for("que venza la retención", String::new, || {
        fake.control.count("vence") == 1
    });
    assert!(listener.is_idle());
    // Y si no lee, se sabe.
    program.full.store(true, Ordering::Relaxed);
    program.write("\x1b[c");
    listener.until("la respuesta perdida", |heard| heard.lost_replies == 1);
    assert_eq!(fake.control.count("fotograma"), 0);
    // El primero que mira se entera también, y con él delante el siguiente ya no.
    let mut viewer = Viewer::attach(&fake.host, id);
    assert_eq!(viewer.text(), "retenido");
    program.write("\x1b[c");
    viewer.until("las dos", |viewer| viewer.lost_replies == 2);
    let mut second = Viewer::attach(&fake.host, id);
    program.write("\x07");
    second.until("la campana", |second| !second.events.is_empty());
    assert_eq!(second.lost_replies, 0);
}

#[test]
fn quien_escucha_sabe_que_se_ha_cerrado() {
    let fake = Fake::new();
    let (id, program) = fake.open();
    let mut listener = Listener::attach(&fake.host, id);
    // El que deja de escuchar, aunque estuviera esperando, no deja nada a medias.
    let mut gone = Listener::attach(&fake.host, id);
    assert!(gone.is_idle());
    drop(gone);
    write(&program, &says("working", ""));
    listener.close(&fake.host, id);
    assert_eq!(told(&listener.heard.events), [("", ProgramState::Working)]);
    assert_eq!(listener.heard.exit, Some(ProgramExit::Code(1)));
    assert!(listener.heard.output_ended);
    assert_eq!(
        (listener.heard.failure.as_ref(), listener.heard.lost_events),
        (None, 0)
    );
    assert_eq!(fake.control.count("fotograma"), 0);
}

#[test]
fn quien_escucha_sabe_que_el_terminal_ha_fallado() {
    let fake = Fake::new();
    let (id, program) = fake.open();
    let mut listener = Listener::attach(&fake.host, id);
    program.write(PANIC_FEED);
    listener.until("el cierre", |heard| heard.ended);
    let failure = listener.heard.failure.as_deref();
    assert_eq!(failure, Some("falló su hilo: lo pide el test"));
}
