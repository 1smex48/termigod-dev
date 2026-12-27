//! Lo que cuenta el programa de su estado (OSC 7501): quien lo lee tarde tiene que
//! acabar sabiendo lo mismo que quien lo leyó todo.
//!
//! Lo que se sabe es lo que diga [`StatusTracker`], que es quien lo usa. Las
//! secuencias al azar están en `src/status.rs`, sin terminal; aquí se comprueba que
//! el actor le da a cada uno lo suyo.

use tg_agent::StatusTracker;
use tg_types::SessionState;
use tg_vt::TermEvent;

use super::events::write;
use super::fake::Fake;
use super::support::Viewer;

/// Un informe tal como lo escribe un programa. El de la raíz no lleva identificador:
/// con uno vacío no vale.
pub fn says(state: &str, id: &str) -> String {
    let id = if id.is_empty() {
        String::new()
    } else {
        format!(":id={id}")
    };
    format!("\x1b]7501;state={state}{id}\x07")
}

/// Lo que sabe del estado quien ha leído esos eventos.
pub fn tracker(events: &[TermEvent]) -> StatusTracker {
    let mut tracker = StatusTracker::new();
    for event in events {
        if let TermEvent::ProgramStatus(status) = event {
            tracker.report(status);
        }
    }
    tracker
}

/// Un borrado se lleva lo que cuelga de él aunque su registro vuelva a contar algo
/// antes de que nadie lo lea.
#[test]
fn un_borrado_no_se_pierde_por_lo_que_venga_detras() {
    let fake = Fake::new();
    let (id, program, mut slow) = fake.open_viewed();
    let story = [says("working", "a"), says("clear", ""), says("idle", "")];
    write(&program, &story.concat());
    let mut late = Viewer::attach(&fake.host, id);
    for viewer in [&mut slow, &mut late] {
        viewer.step("los estados");
        let tracker = tracker(&viewer.events);
        assert!(!tracker.is_anything_working(), "{:?}", viewer.events);
        assert_eq!(tracker.state(), SessionState::Idle);
        assert_eq!(tracker.has_worked(), Some(true));
    }
}

/// Quien llega cuando otro ya lo ha leído recibe lo que hace falta para saber lo mismo que
/// él, y no solo lo último de cada registro.
#[test]
fn el_que_llega_despues_sabe_lo_mismo_que_el_que_estaba() {
    let fake = Fake::new();
    let (id, program, mut early) = fake.open_viewed();
    let story = [
        says("working", ""),
        says("working", "a/b"),
        says("error", "a/b"),
        says("clear", "a"),
        says("idle", ""),
    ];
    for report in &story {
        write(&program, report);
        early.step("cada informe");
    }
    let mut late = Viewer::attach(&fake.host, id);
    late.step("los estados");
    for viewer in [&early, &late] {
        let tracker = tracker(&viewer.events);
        let failed = SessionState::ReadyForReview { failed: true };
        assert_eq!(tracker.state(), failed, "{:?}", viewer.events);
        assert!(!tracker.is_anything_working());
    }
    // Y nada le llega dos veces.
    assert!(early.is_idle() && late.is_idle());
}

/// Al que lleva tanto sin leer que no le cabe lo suyo se le da cómo está todo, contando
/// lo último que ha pasado.
#[test]
fn al_que_no_le_cabe_lo_que_le_falta_se_le_da_como_esta_todo() {
    let fake = Fake::new();
    let (_id, program, mut viewer) = fake.open_viewed();
    // Lo que ya sabe, que después deja de ser verdad.
    write(&program, &(says("working", "") + &says("working", "vieja")));
    viewer.step("lo primero");
    let tasks = (0..400).map(|task| {
        let id = task.to_string();
        says("working", &id) + &says("clear", &id)
    });
    let story = [
        says("clear", "vieja"),
        tasks.collect(),
        says("working", "nueva"),
        says("idle", ""),
    ];
    write(&program, &story.concat());
    viewer.step("cómo está todo");
    let known = |viewer: &Viewer| {
        let tracker = tracker(&viewer.events);
        (tracker.state(), tracker.is_anything_working())
    };
    let review = SessionState::ReadyForReview { failed: false };
    assert_eq!(known(&viewer), (review, true), "{:?}", viewer.events);
    // Lo primero, el borrado de todo, el turno y lo que queda.
    assert_eq!(viewer.events.len(), 2 + 1 + 1 + 2);
    write(&program, &says("clear", "nueva"));
    viewer.step("el último borrado");
    assert_eq!(known(&viewer), (review, false));
}
