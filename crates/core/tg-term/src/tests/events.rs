//! Los eventos: cuáles llegan, a quién y en qué orden.

use tg_testkit::show;
use tg_vt::{PromptMark, TermEvent};

use super::fake::Fake;
use super::support::Viewer;
use crate::update::MAX_EVENTS;
use crate::{ProgramExit, TermUpdate};

pub fn title(text: &str) -> TermEvent {
    TermEvent::Title(text.to_owned())
}

pub fn cwd(text: &str) -> TermEvent {
    TermEvent::Cwd(text.to_owned())
}

pub fn notification(body: &str) -> TermEvent {
    TermEvent::Notification {
        title: String::new(),
        body: body.to_owned(),
    }
}

/// Escribe algo y espera a que se haya procesado.
pub fn write(program: &super::fake::Program, text: &str) {
    program.write(format!("{text}\x1b[c"));
    program.wait_input(r"ESC[?62;22c");
}

#[test]
fn llegan_en_orden_y_con_la_pantalla_de_ese_momento() {
    let fake = Fake::new();
    let (_id, program, mut viewer) = fake.open_viewed();
    program.write("\x1b]133;A\x07$ \x1b]133;B\x07\x1b]7;file://yo/tmp\x07\x07");
    viewer.until("la campana", |viewer| {
        viewer.events.contains(&TermEvent::Bell)
    });
    assert_eq!(
        viewer.events,
        [
            TermEvent::Prompt {
                mark: PromptMark::PromptStart,
                line: 0
            },
            TermEvent::Prompt {
                mark: PromptMark::InputStart,
                line: 0
            },
            cwd("file://yo/tmp"),
            TermEvent::Bell,
        ]
    );
    // La pantalla nunca llega antes que sus eventos, y aquí llegan a la vez.
    assert_eq!(viewer.text(), "$");
}

#[test]
fn lo_que_pasa_sin_nadie_mirando_lo_recibe_el_primero_que_llega() {
    let fake = Fake::new();
    let (id, program) = fake.open();
    write(
        &program,
        "\x1b]2;uno\x07\x1b]9;hola\x07\x1b]7;file://yo/a\x07\x1b]2;dos\x07",
    );
    let mut first = Viewer::attach(&fake.host, id);
    first.step("lo de antes");
    // Del título, solo el último.
    let state = [cwd("file://yo/a"), title("dos")];
    assert_eq!(first.events, [&[notification("hola")][..], &state].concat());
    assert!(first.is_idle());
    // El segundo solo recibe cómo está el terminal, no lo que pasó.
    let mut second = Viewer::attach(&fake.host, id);
    second.step("cómo está");
    assert_eq!(second.events, state);
    // Y otra vez sin nadie: lo que pase espera al siguiente.
    drop((first, second));
    write(&program, "\x1b]9;otra vez\x07");
    let mut third = Viewer::attach(&fake.host, id);
    third.step("lo de antes");
    assert_eq!(
        third.events,
        [&state[..], &[notification("otra vez")]].concat()
    );
}

#[test]
fn el_que_llega_tarde_sabe_que_el_programa_acabo() {
    let fake = Fake::new();
    let (id, program, mut early) = fake.open_viewed();
    program.write("fin");
    program.exit(3);
    program.end_output();
    early.until("el final", |viewer| viewer.output_ended);
    assert_eq!(early.until_exit(), ProgramExit::Code(3));
    // Se puede seguir leyendo.
    let mut late = Viewer::attach(&fake.host, id);
    assert_eq!(late.text(), "fin");
    late.step("cómo acabó");
    assert_eq!((late.exit, late.output_ended), (early.exit, true));
    assert!(!late.ended);
}

/// La salida del programa y el fin de lo que escribe son dos avisos.
#[test]
fn la_salida_no_espera_al_fin_de_lo_que_se_escribe() {
    let fake = Fake::new();
    let (_id, program, mut viewer) = fake.open_viewed();
    program.exit(0);
    assert_eq!(viewer.until_exit(), ProgramExit::Code(0));
    assert!(!viewer.output_ended);
    // Otro sigue usando el terminal.
    program.write("desde el fondo");
    viewer.until_text("desde el fondo");
    program.end_output();
    viewer.until("el fin de flujo", |viewer| viewer.output_ended);
    // Y al revés.
    let (_id, program, mut viewer) = fake.open_viewed();
    program.end_output();
    viewer.until("el fin de flujo", |viewer| viewer.output_ended);
    assert_eq!(viewer.exit, None);
    program.exit(4);
    assert_eq!(viewer.until_exit(), ProgramExit::Code(4));
}

/// Un programa que avisa sin parar no llena la memoria de quien no lee, y lo que
/// se tira se dice.
#[test]
fn el_que_no_lee_guarda_los_ultimos_y_sabe_cuantos_ha_perdido() {
    let fake = Fake::new();
    let (_id, program, mut viewer) = fake.open_viewed();
    program.write("\x1b]7;file://yo/a\x07");
    let sent = 10 * MAX_EVENTS;
    for turn in 0..sent {
        program.write(format!("\x07\x1b]9;aviso {turn}\x07"));
    }
    program.exit(5);
    write(&program, "\x1b]2;fin\x07");
    viewer.step("todo");
    viewer.until_exit();
    let expected = [cwd("file://yo/a")]
        .into_iter()
        .chain((sent - MAX_EVENTS..sent - 1).map(|turn| notification(&format!("aviso {turn}"))))
        .chain([
            TermEvent::Bell,
            notification(&format!("aviso {}", sent - 1)),
            title("fin"),
        ])
        .collect::<Vec<_>>();
    assert_eq!(viewer.events, expected);
    assert_eq!(viewer.lost_events as usize, sent - MAX_EVENTS);
    // Ni la salida ni la pantalla se pierden nunca.
    assert_eq!(viewer.exit, Some(ProgramExit::Code(5)));
}

/// Cada registro de estado cuenta por separado, y de cada uno llega lo que ha ido
/// diciendo. Lo que no llega está en `src/status.rs`.
#[test]
fn del_estado_del_programa_llegan_los_cambios_de_cada_registro() {
    let fake = Fake::new();
    let (id, program) = fake.open();
    write(
        &program,
        "\x1b]7501;state=working:id=a\x07\x1b]7501;state=working:id=b\x07\
         \x1b]7501;state=working:id=b:progress=50\x07\x1b]7501;state=done:id=a\x07",
    );
    let mut viewer = Viewer::attach(&fake.host, id);
    viewer.step("los estados");
    let ids: Vec<_> = viewer
        .events
        .iter()
        .map(|event| match event {
            TermEvent::ProgramStatus(status) => (status.id.as_str(), status.state),
            other => panic!("{other:?}"),
        })
        .collect();
    use tg_vt::ProgramState::{Done, Working};
    assert_eq!(ids, [("a", Working), ("b", Working), ("a", Done)]);
}

/// Una actualización cruza procesos en el hito 4, y no lleva los bytes del
/// programa.
#[test]
fn una_actualizacion_se_puede_mandar_a_otro_proceso() {
    let fake = Fake::new();
    let (_id, program, mut viewer) = fake.open_viewed();
    program.write("\x1b[31mhola\x07\x1b]2;t\x07");
    program.exit(1);
    viewer.until("todo", |viewer| {
        viewer.exit.is_some() && viewer.events.len() == 2
    });
    let update = TermUpdate {
        frame: Some(viewer.screen.clone()),
        events: viewer.events.clone(),
        lost_events: 1,
        lost_replies: 2,
        exit: Some(ProgramExit::Signal(9)),
        output_ended: true,
        failure: Some("x".to_owned()),
        ended: true,
    };
    let json = serde_json::to_string(&update).unwrap();
    assert_eq!(serde_json::from_str::<TermUpdate>(&json).unwrap(), update);
    assert!(!json.contains("[31m"), "{}", show(json.as_bytes()));
}
