//! Buscarlo, abrirlo y esperar su pantalla principal.

use std::fs;

use tg_testkit::fake_agent::{Order, VERSION_VAR};

use crate::support::{
    Ran, Stage, assert_says_nothing, main_screen, paint, run_in_time, script, start, trust_dialog,
};

/// Lo ejecuta con ese guion, y comprueba que falla con ese texto y sin haberle mandado
/// nada al agente.
#[track_caller]
fn fails_without_input(orders: impl IntoIterator<Item = Order>, args: &[&str], problem: &str) {
    let stage = Stage::new(script(orders));
    let ran = stage.run(args);
    assert_failed_without_input(&stage, &ran, problem);
}

#[track_caller]
fn assert_failed_without_input(stage: &Stage, ran: &Ran, problem: &str) {
    assert_eq!(ran.code, Some(1), "{ran:?}");
    assert!(ran.out.contains(problem), "{ran:?}");
    assert_eq!(stage.received(), b"", "{ran:?}");
    // Ha llegado a arrancar: el `run` de arriba ha mirado que no queda ninguno.
    assert_eq!(stage.pids().len(), 2, "{ran:?}");
}

/// Un plazo que se agota a propósito. En él tiene que caber todo lo de antes, también con
/// la máquina cargada: abrir el terminal, arrancar el agente y su hijo, y pintar.
const SHORT: [&str; 2] = ["--timeout", "4"];

#[test]
fn si_no_pinta_nada_dice_que_se_quedo_ahi() {
    // Sus avisos se pintan, así que no da ninguno. El título no es pintar.
    let stage = Stage::new(vec![Order::Title("SECRETO".into()), Order::Hang]);
    let ran = stage.run(&SHORT);
    assert_eq!(ran.code, Some(1));
    let problem = "Arranque: FALLA esperando a que pinte algo: nada en 4s\n";
    assert!(ran.out.ends_with(problem), "{ran:?}");
}

/// Un error, por ejemplo. De él solo se dice el bulto.
#[test]
fn lo_que_no_se_reconoce_no_vale_como_pantalla_principal() {
    let error = paint(&[(1, "Error: SECRETO"), (3, "> SECRETO")]);
    fails_without_input(
        [error, Order::Read(None)],
        &SHORT,
        "esperando su pantalla principal: en 4s no ha llegado a nada que se reconozca \
         (filas escritas: 2, rayas: 0, marcas de entrada: 1)\n",
    );
}

/// La pantalla principal se ve un momento, y un diálogo la tapa.
#[test]
fn a_un_dialogo_no_se_le_contesta() {
    let orders = [
        main_screen(),
        Order::Sleep(100),
        trust_dialog(),
        Order::Read(None),
    ];
    let (stage, ran) = run_in_time(&orders, |stage, _| stage.received().is_empty());
    assert_failed_without_input(
        &stage,
        &ran,
        "esperando su pantalla principal: enseña algo que tiene que contestar el usuario: \
         la confianza en la carpeta. No se le ha contestado\n",
    );
}

#[test]
fn si_acaba_solo_lo_dice_con_su_codigo() {
    fails_without_input(
        [paint(&[(1, "SECRETO")]), Order::Sleep(200), Order::Exit(7)],
        &[],
        "ha acabado solo, con el código 7",
    );
}

/// La versión la dice, y lo demás de esa línea, no. Con una que no se entiende se lanza
/// igual, y se avisa.
#[test]
fn dice_la_version_y_solo_las_cifras() {
    let stage = Stage::new(vec![Order::Exit(0)]);
    for (answer, expected) in [
        (
            "2.1.358 (Claude Code)",
            "Claude Code 2.1.358, en un terminal de 120x40",
        ),
        (
            "SECRETO 2.1.358",
            "Claude Code, que no dice una versión que se entienda, en un terminal de 120x40",
        ),
        (
            "2.0.1 (Claude Code)",
            "Claude Code 2.0.1, anterior a la 2.1.295: puede no contar su estado o no entender \
             sus argumentos, en un terminal de 120x40",
        ),
    ] {
        let output = stage.command(&[]).env(VERSION_VAR, answer).output();
        let said = String::from_utf8(output.unwrap().stdout).unwrap();
        assert_eq!(said.lines().next(), Some(expected));
        assert_says_nothing(&said);
    }
}

#[test]
fn si_no_esta_en_el_path_lo_dice() {
    let stage = Stage::new(start());
    let program = if cfg!(windows) {
        "claude.exe"
    } else {
        "claude"
    };
    let problem = "FALLA al buscar Claude Code: no está en el PATH";
    // Está en la carpeta actual, y el `PATH` la nombra. No cuenta: podría ser la de un
    // repositorio.
    let mut here = stage.command(&[]);
    let here = here.env("PATH", ".").current_dir(stage.dir()).output();
    let here = here.unwrap();
    assert_eq!(here.status.code(), Some(1));
    let said = String::from_utf8(here.stdout).unwrap();
    assert!(said.contains(problem), "{said}");

    fs::remove_file(stage.dir().join(program)).unwrap();
    let ran = stage.run(&[]);
    assert_eq!(ran.code, Some(1));
    assert!(ran.out.contains(problem), "{ran:?}");

    // El de npm es un guion de `cmd`.
    if cfg!(windows) {
        fs::write(stage.dir().join("claude.cmd"), "exit 9").unwrap();
        let ran = stage.run(&[]);
        assert_eq!(ran.code, Some(1));
        assert!(
            ran.out.contains("claude.cmd» es un archivo de órdenes"),
            "{ran:?}"
        );
    }
}

#[test]
fn unos_argumentos_malos_no_lanzan_nada() {
    let stage = Stage::new(start());
    for (args, problem) in [
        (&["--repliees"][..], "no se entiende «--repliees»"),
        (&["hola"], "no se entiende «hola»"),
        (&["--timeout"], "a `--timeout` le faltan los segundos"),
        (&["--timeout", "0"], "van de 1 a 600"),
        (&["--timeout", "601"], "van de 1 a 600"),
        (&["--timeout", "x"], "van de 1 a 600"),
        (&["--replies", "--replies"], "`--replies` va una sola vez"),
        (&["--agent"], "a `--agent` le falta el nombre"),
        (
            &["--agent", "x"],
            "no hay ningún agente «x»: están claude-code, codex, opencode",
        ),
        (&["--folder"], "a `--folder` le falta la ruta"),
        (
            &["--folder", "no-existe"],
            "la carpeta de `--folder` no está",
        ),
        (
            &["--status", "--memory"],
            "`--status` y `--memory` no van juntos",
        ),
        (
            &["--resume", "--status"],
            "`--status` y `--resume` no van juntos",
        ),
        (&["--status", "--quiet", "0"], "van de 1 a 600"),
        (&["--status", "di hola"], "no se entiende «di hola»"),
        (
            &["--quiet", "5"],
            "`--quiet` va con `--status` o con `--memory`",
        ),
        (&["--memory", "--turn", "5"], "`--turn` va con `--status`"),
    ] {
        let ran = stage.run(args);
        assert_eq!((ran.code, ran.out.as_str()), (Some(2), ""), "{args:?}");
        assert!(ran.err.contains(problem), "{ran:?}");
        assert!(ran.err.contains("Uso: agent-smoke"), "{ran:?}");
    }
    let help = stage.run(&["--help"]);
    assert_eq!((help.code, help.err.as_str()), (Some(0), ""));
    assert!(help.out.starts_with("Uso: agent-smoke"), "{help:?}");
    assert_eq!(stage.reports(), []);
}
