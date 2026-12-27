//! Las comprobaciones de los casos que añadió P8: cada una falla con el
//! defecto que vigila. Ningún núcleo de verdad ha pasado todavía estos
//! casos, así que se prueban cambiando a mano lo que dejó el juguete.

use std::time::Duration;

use tg_testkit::{Case, InputExpect, Outcome, check_outcome, run_case};
use tg_vt::Cell;

use crate::support::case_named;
use crate::toy::toy;

/// Lo que deja el juguete en el caso `name`, que tiene que cumplirlo todo.
fn good(name: &str) -> (Case, Outcome) {
    let case = case_named(name);
    let outcome = run_case(&case, &mut toy).unwrap();
    let failing = check_outcome(&case, &outcome);
    assert!(failing.is_empty(), "«{name}»: {failing:#?}");
    (case, outcome)
}

/// Las comprobaciones que no se cumplen, por nombre.
fn failing(case: &Case, outcome: &Outcome) -> Vec<String> {
    check_outcome(case, outcome)
        .into_iter()
        .map(|failure| failure.check)
        .collect()
}

type Spoil = fn(&mut Outcome);

/// Cada defecto de `table` hace fallar la comprobación que empieza por su
/// texto, en lo que dejó el juguete en el caso `name`.
fn each_spoil_fails(name: &str, table: &[(Spoil, &str)]) {
    let (case, outcome) = good(name);
    for (index, (spoil, check)) in table.iter().enumerate() {
        let mut spoiled = outcome.clone();
        spoil(&mut spoiled);
        let failing = failing(&case, &spoiled);
        assert!(
            failing.iter().any(|name| name.starts_with(check)),
            "«{name}», defecto {index}: no falla «{check}…»; fallan {failing:#?}"
        );
    }
}

fn frame_mut(outcome: &mut Outcome, step: usize) -> &mut tg_vt::Frame {
    outcome.steps[step].frame.as_mut().unwrap()
}

#[test]
fn el_bloque_2026_que_no_se_cierra() {
    // Pasos: 0 tick a t0, 1 «antes», 2 fotograma, 3 abre y escribe
    // «DENTRO», 4 fotograma, 5 tick a t0 + 149 ms, 6 fotograma, 7 tick a
    // t0 + 150 ms, 8 fotograma, 9 «X», y el final.
    each_spoil_fails(
        "sync-sin-cerrar-vence",
        &[
            (|o| frame_mut(o, 2).sync_held = true, "fotograma 0:"),
            (|o| frame_mut(o, 4).sync_held = false, "fotograma 1:"),
            (
                |o| frame_mut(o, 4).modes.sync_output = false,
                "fotograma 1:",
            ),
            (
                |o| frame_mut(o, 4).rows[0].cells[5] = Cell::narrow('D'),
                "fotograma 1:",
            ),
            (|o| frame_mut(o, 6).sync_held = false, "fotograma 2:"),
            (|o| frame_mut(o, 8).sync_held = true, "fotograma 3:"),
            (
                |o| frame_mut(o, 8).modes.sync_output = false,
                "fotograma 3:",
            ),
            (
                |o| frame_mut(o, 8).rows[0].cells[5] = Cell::narrow(' '),
                "fotograma 3:",
            ),
            (
                |o| o.end.frame.as_mut().unwrap().sync_held = true,
                "fotograma 4:",
            ),
            (|o| o.steps[3].deadline = None, "tras el paso 3,"),
            (
                |o| o.steps[5].deadline = Some(Duration::from_millis(149)),
                "tras el paso 5,",
            ),
            (
                |o| o.steps[7].deadline = Some(Duration::from_millis(300)),
                "tras el paso 7,",
            ),
            (
                |o| o.steps[9].deadline = Some(Duration::from_millis(300)),
                "tras el paso 9,",
            ),
        ],
    );
}

#[test]
fn el_historial_lleno() {
    // El juguete conserva 10 000 líneas de historial y 4 de pantalla, así
    // que la primera que conserva es la 1 996, «L1997».
    each_spoil_fails(
        "historial-lleno",
        &[
            (
                |o| {
                    o.line_bounds.first = 0;
                    o.frame.lines.first = 0;
                },
                "el historial soltó líneas",
            ),
            (|o| o.frame.top_line += 1, "la fila 0 es la línea"),
            (|o| o.frame.lines.last += 1, "la fila 0 es la línea"),
            (
                |o| o.frame.rows[3].cells[1] = Cell::narrow('0'),
                "la fila 3 dice",
            ),
            (
                |o| o.line_bounds.last += 1,
                "line_bounds dice lo mismo que el fotograma",
            ),
            (
                |o| o.text = o.text.replacen("L1997", "L1", 1),
                "cada línea conservada da su texto",
            ),
            (
                |o| o.text = o.text.replacen("L1998", "L2", 1),
                "cada línea conservada da su texto",
            ),
            (
                |o| o.text = format!("{}X", o.text.trim_end()),
                "cada línea conservada da su texto",
            ),
        ],
    );
}

#[test]
fn las_imagenes_de_kitty_y_el_reinicio() {
    const YES: &[u8] = b"\x1b_Gi=31;OK\x1b\\";
    each_spoil_fails(
        "consulta-de-imagenes-kitty",
        &[(
            |o| o.steps[0].replies = YES.to_vec(),
            "respuesta: ninguna respuesta afirmativa",
        )],
    );
    each_spoil_fails(
        "reinicio-sin-imagenes",
        &[
            (
                |o| o.steps[0].replies = YES.to_vec(),
                "respuesta: ni antes ni después",
            ),
            (
                |o| o.steps[2].replies = YES.to_vec(),
                "respuesta: ni antes ni después",
            ),
        ],
    );
    each_spoil_fails(
        "reinicio-conserva-2027",
        &[
            (
                |o| o.steps[0].replies = b"\x1b[?2027;2$y".to_vec(),
                "paso 0:",
            ),
            (
                |o| o.steps[2].replies = b"\x1b[?2027;2$y".to_vec(),
                "paso 2:",
            ),
            (
                |o| o.frame.modes.grapheme_cluster = false,
                "modo: agrupamiento de grafemas",
            ),
        ],
    );
}

#[test]
fn el_texto_guardado_con_espacios_y_una_linea_partida() {
    each_spoil_fails(
        "texto-guardado-espacios-y-ajuste",
        &[
            (
                |o| o.text = o.text.replacen("abcde", "", 1),
                "sin espacios al final",
            ),
            (
                |o| o.text = o.text.replacen("0123456789abcde", "0123456789\nabcde", 1),
                "sin espacios al final",
            ),
            (
                |o| o.text = o.text.replacen("ab", "ab   x", 1),
                "sin espacios al final",
            ),
            (|o| o.frame.rows[1].cells[0] = Cell::narrow('x'), "fila 1 ="),
        ],
    );
}

/// Pone en cada entrada del caso los bytes que espera, como haría un núcleo
/// que la cumple.
fn answer_every_input(case: &Case, outcome: &mut Outcome) {
    for (index, probe) in case.inputs() {
        let bytes = probe.expect.expected().unwrap().to_vec();
        outcome.steps[index].input = Some((probe.label.clone(), bytes));
    }
}

#[test]
fn las_siete_teclas_sin_protocolo() {
    // El juguete manda lo de xterm: fallan las siete, y nada más.
    let case = case_named("teclas-sin-protocolo");
    let mut outcome = run_case(&case, &mut toy).unwrap();
    let failing_names = failing(&case, &outcome);
    assert_eq!(failing_names.len(), 7, "{failing_names:#?}");
    for (index, probe) in case.inputs() {
        let InputExpect::KnownDifference { xterm, .. } = &probe.expect else {
            panic!("«{}» no es una diferencia conocida", probe.label);
        };
        let sent = outcome.input(&probe.label).unwrap();
        assert_eq!(sent, xterm.as_slice(), "paso {index}, «{}»", probe.label);
    }
    // Con lo de libghostty, pasan.
    answer_every_input(&case, &mut outcome);
    assert!(failing(&case, &outcome).is_empty());
    // Y la comprobación del modo ve un protocolo activo.
    outcome.frame.modes.win32_input = true;
    let failing_names = failing(&case, &outcome);
    assert_eq!(failing_names.len(), 1, "{failing_names:#?}");
    assert!(failing_names[0].starts_with("modo: sin teclado kitty"));
}

#[test]
fn la_sonda_de_modify_other_keys() {
    // El juguete no tiene el modo: manda lo mismo con él y sin él.
    let case = case_named("modify-other-keys-2-distingue");
    let mut outcome = run_case(&case, &mut toy).unwrap();
    assert_eq!(
        failing(&case, &outcome),
        ["Ctrl+a con el modo 2 manda ESC[27;5;97~"]
    );
    answer_every_input(&case, &mut outcome);
    assert!(failing(&case, &outcome).is_empty());
    // Uno que mandara lo del modo siempre no la pasa.
    outcome.steps[0].input = Some(("Ctrl+a sin el modo".to_owned(), b"\x1b[27;5;97~".to_vec()));
    assert_eq!(failing(&case, &outcome), ["Ctrl+a sin el modo manda \\x01"]);
}
