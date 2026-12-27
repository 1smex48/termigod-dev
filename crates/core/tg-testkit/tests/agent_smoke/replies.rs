//! `--replies`: qué cambia al esconder cada consulta.

use tg_testkit::fake_agent::Order;

use crate::support::{
    Stage, assert_says_nothing, main_rows, read_ctrl_c, start, survive_late_ctrl_c,
};

/// Una consulta y lo que hace el agente solo si alguien la contesta.
fn if_reply(query: &str, then: Order) -> [Order; 2] {
    let ask = Order::IfReply {
        timeout_ms: 30_000,
        bytes: query.into(),
    };
    [ask, then]
}

/// El agente pinta una fila distinta en cada arranque (su identificador) y otras según
/// lo que le contesten. Tarda más de 5 segundos: son siete arranques, y en cada uno hay
/// que creerse la pantalla durante un segundo y esperar entre los dos Ctrl+C.
#[test]
fn dice_que_cambia_con_cada_una_sin_contar_lo_que_cambia_solo() {
    let write = |text: &str| Order::Write(text.into());
    let mut script = vec![survive_late_ctrl_c(), Order::Raw];
    script.extend([write("\x1b[20;1H"), Order::Pid]);
    // La fila 24 depende de dos, así que no se le achaca a ninguna.
    // Con el tamaño de celda, siete celdas más y un modo.
    let cell = "\x1b[22;1HSECRETO\x1b[?2004h\x1b[24;1Hxx";
    script.extend(if_reply("\x1b[16t", write(cell)));
    // Con el estado del programa, lo mismo que Claude Code: lo cuenta, y cambia el título.
    let state = "\x1b]7501;state=idle:app=SECRETO\x1b\\\x1b]2;SECRETO\x1b\\\x1b[24;9Hy";
    script.extend(if_reply("\x1b]7501;?\x1b\\", write(state)));
    // Con las imágenes, otra fila: nadie contesta si no se le dice que las hay.
    let images = "\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\";
    script.extend(if_reply(images, write("\x1b[26;1HSECRETO")));
    // El nombre del terminal no lo pregunta. La pantalla principal va la última: en cuanto
    // se ve, pueden llegar los Ctrl+C.
    let main = format!("{}\x1b[6;3H", main_rows());
    script.extend([write(&main), read_ctrl_c(), Order::Exit(0)]);
    // El sistema puede dar dos veces el mismo identificador, y entonces esa fila no
    // cambia sola.
    let ran = loop {
        let stage = Stage::new(script.clone());
        let ran = stage.run(&["--replies"]);
        assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{ran:?}");
        let pids = stage.pids();
        assert_eq!(pids.len(), 7);
        if pids[0] != pids[6] {
            break ran;
        }
    };

    let lines: Vec<&str> = ran.out.lines().collect();
    assert_eq!(lines.len(), 16, "{}", ran.out);
    for (line, name) in lines[1..8].iter().zip([
        "1 de 7, tal cual: llega",
        "2 de 7, sin nombre y versión (CSI > q): llega",
        "3 de 7, sin tamaño de celda (CSI 16 t): llega",
        "4 de 7, sin estado del programa (OSC 7501): llega",
        "5 de 7, sin imágenes de kitty (APC G, a=q): llega",
        "6 de 7, diciendo que hay imágenes de kitty (APC G, a=q): llega",
        "7 de 7, tal cual: llega",
    ]) {
        assert!(line.starts_with(name), "{line}");
    }
    // Las cifras del identificador, y nada más.
    let noise = lines[8];
    let cells = noise
        .strip_prefix("Entre los dos tal cual cambia: la fila 20 (")
        .and_then(|rest| {
            rest.strip_suffix(" celdas)")
                .or(rest.strip_suffix(" celda)"))
        });
    assert!(cells.unwrap().parse::<u8>().is_ok(), "{noise}");
    assert_eq!(
        lines[9..],
        [
            "En más de uno de los demás, y puede que solo: la fila 24 (en 2 de 5)",
            "Quitando eso, cambia:",
            "  sin nombre y versión (CSI > q): nada. No lo pregunta",
            "  sin tamaño de celda (CSI 16 t): la fila 22 (7 celdas); el modo bracketed_paste (de \
             true a false)",
            "  sin estado del programa (OSC 7501): el título; el estado que cuenta con OSC 7501",
            "  sin imágenes de kitty (APC G, a=q): nada",
            "  diciendo que hay imágenes de kitty (APC G, a=q): la fila 26 (7 celdas)",
        ]
    );
}

/// Sin los dos de referencia no hay con qué comparar.
#[test]
fn si_un_arranque_falla_no_hay_mas() {
    let mut script = start();
    script.push(Order::Exit(4));
    let stage = Stage::new(script);
    let ran = stage.run(&["--replies"]);
    assert_eq!(ran.code, Some(1), "{ran:?}");
    assert!(ran.out.contains("1 de 7, tal cual: FALLA"), "{ran:?}");
    assert_eq!(ran.out.lines().count(), 2, "{ran:?}");
    assert_eq!(stage.pids().len(), 2);
    assert_says_nothing(&ran.out);
}
