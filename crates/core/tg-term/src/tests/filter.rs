//! Las consultas que se esconden, con el núcleo de verdad: no las contesta, y en
//! todo lo demás hace lo mismo que si las hubiera visto.

use tg_testkit::{Rng, show};
use tg_vt::{Frame, SnapshotKind, TermEvent, TerminalBackend, TerminalOptions};
use tg_vt_ghostty::GhosttyBackend;

use super::fake::Fake;
use super::support::{cell_px, size, wait};
use crate::filter::tests::{ALL, filter, noise, split};
use crate::{HiddenQueries, OpenSpec, TerminalHost};

/// Las cuatro consultas, y lo que contesta el núcleo.
pub const ASKED: [(&str, &str); 4] = [
    ("\x1b[>0q", "\x1bP>|libghostty\x1b\\"),
    ("\x1b[16t", "\x1b[6;16;8t"),
    (
        "\x1b]7501;?\x1b\\",
        "\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\",
    ),
    (
        "\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\",
        "\x1b_Gi=31;OK\x1b\\",
    ),
];

/// Solo la de ese número.
pub fn only(at: usize) -> HiddenQueries {
    HiddenQueries {
        version: at == 0,
        cell_size: at == 1,
        program_status: at == 2,
        kitty_images: at == 3,
    }
}

/// Con imágenes, que si no nadie contesta a esa consulta.
fn spec(hidden_queries: HiddenQueries) -> OpenSpec {
    let mut spec = Fake::spec();
    spec.options.kitty_image_storage_limit = 1_000_000;
    spec.hidden_queries = hidden_queries;
    spec
}

/// Lo que hace el núcleo con `bytes`: la pantalla, los eventos y las respuestas.
fn run(bytes: &[u8]) -> (Frame, Vec<TermEvent>, String) {
    let OpenSpec { options, input, .. } = spec(ALL);
    let options = TerminalOptions {
        scrollback_lines: 10,
        ..options
    };
    let mut core = GhosttyBackend::new(size(12, 4), options, input).unwrap();
    core.resize(size(12, 4), cell_px()).unwrap();
    let mut replies = Vec::new();
    core.feed(bytes, &mut replies).unwrap();
    let events = core.drain_events();
    let replies = String::from_utf8(replies).unwrap();
    (core.snapshot(SnapshotKind::Full).unwrap(), events, replies)
}

/// Cómo empieza lo que contesta el núcleo a las consultas de imagen. Las imágenes que
/// no son una consulta llevan otro número.
const IMAGE_ANSWER: &str = "\x1b_Gi=1;";

/// `replies` sin lo que contesta el núcleo a las cuatro.
fn without_answers(replies: &str) -> String {
    let left = replies.replace("\x1b[6;16;8t", "");
    without(&left, &["\x1bP>|", "\x1b]7501;?", IMAGE_ANSWER])
}

/// `replies` sin las respuestas que empiezan así.
fn without(replies: &str, starts: &[&str]) -> String {
    let mut left = replies.to_owned();
    for start in starts {
        while let Some(at) = left.find(start) {
            let ends = ["\x07", "\x1b\\"].map(|end| {
                let found = left[at..].find(end);
                found.map_or(left.len(), |found| at + found + end.len())
            });
            left.replace_range(at..ends[0].min(ends[1]), "");
        }
    }
    left
}

#[test]
fn el_nucleo_no_nota_nada_mas_que_su_falta() {
    let mut rng = Rng::new(16);
    let mut hidden = 0;
    for _ in 0..1_500 {
        let mut bytes = noise(&mut rng);
        // Para que se vea también si se queda algo a medias.
        bytes.extend_from_slice(b"-fin");
        let filtered = filter(ALL, split(&mut rng, &bytes));
        let what = show(&bytes);
        let (screen, events, replies) = run(&bytes);
        let (seen_screen, seen_events, seen_replies) = run(&filtered);
        assert!(seen_screen == screen, "la pantalla no es la misma: {what}");
        assert_eq!(seen_events, events, "{what}");
        // La de una imagen pasa si lleva algo raro entre sus claves.
        let seen_others = without(&seen_replies, &[IMAGE_ANSWER]);
        assert_eq!(seen_others, without_answers(&replies), "{what}");
        hidden += usize::from(seen_replies != replies);
    }
    assert!(hidden > 1_000, "{hidden}");
}

/// Se elige de una en una, y las demás se contestan.
#[test]
fn se_queda_sin_respuesta_solo_la_que_se_esconde() {
    let fake = Fake::new();
    // Con el 4, ninguna.
    for hidden in 0..=ASKED.len() {
        let id = wait(fake.host.open(spec(only(hidden)))).unwrap();
        let program = fake.born.recv().unwrap();
        program.write(ASKED.map(|(query, _)| query).concat() + "\x1b[c");
        let kept = ASKED.iter().enumerate().filter(|&(at, _)| at != hidden);
        let answers: String = kept.map(|(_, (_, answer))| *answer).collect();
        program.wait_input(&show((answers + "\x1b[?62;22c").as_bytes()));
        wait(fake.host.close(id)).unwrap();
    }
}

/// Una secuencia que llega a medias y no acaba nunca no se pierde.
#[test]
fn lo_que_quedaba_a_medias_llega_al_acabar_la_salida() {
    let fake = Fake::new();
    let id = wait(fake.host.open(spec(ALL))).unwrap();
    let program = fake.born.recv().unwrap();
    let mut viewer = super::support::Viewer::attach(&fake.host, id);
    program.write("uno");
    viewer.until_text("uno");
    program.write("\x1b[16");
    program.end_output();
    viewer.until("el fin de flujo", |viewer| viewer.output_ended);
    assert_eq!(show(&fake.control.output()), r"unoESC[16");
}
