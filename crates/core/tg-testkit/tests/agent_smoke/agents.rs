//! Sin mandar ningún mensaje: cada agente con lo que lanza la app, en qué carpeta, y
//! tres a la vez.

use std::fs;

use tg_testkit::fake_agent::{Order, Report, Role, Script};

use crate::support::{Ran, Stage, main_screen, read_ctrl_c, script, version};

/// Un guion que dice cómo lo han lanzado, y sale con el segundo Ctrl+C.
fn tells() -> Script {
    let env = |name: &str| Order::Env(name.to_owned());
    let mut orders = script([main_screen(), read_ctrl_c(), read_ctrl_c()]);
    let asks = [
        Order::Args,
        Order::Cwd,
        Order::Size,
        env("DISABLE_AUTOUPDATER"),
        env("OPENCODE_DISABLE_AUTOUPDATE"),
        env("CLAUDECODE"),
        env("CLAUDE_CODE_USER_EMAIL"),
        env("TERM"),
        env("COLORTERM"),
    ];
    orders.splice(1..1, asks);
    orders.into()
}

/// Lanza `role` en su carpeta con ese guion, diez veces como mucho: con la máquina cargada
/// puede no salir en los tres segundos que tiene.
fn run_told(role: Role, more: &[&str]) -> (Stage, Ran) {
    let mut left = 10;
    loop {
        let stage = Stage::of(role, [tells()]);
        let ran = stage.run_here(more);
        left -= 1;
        if left == 0 || ran.code == Some(0) {
            return (stage, ran);
        }
    }
}

/// Los argumentos y la carpeta con los que se lanzó, y comprueba lo demás.
#[track_caller]
fn launched(stage: &Stage, ran: &Ran) -> (String, String) {
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
    let mut launches = stage.launches();
    assert_eq!(launches.len(), 1);
    let mut reports = launches.remove(0);
    let (Report::Args(args), Report::Cwd(cwd)) = (reports.remove(0), reports.remove(0)) else {
        panic!("{reports:?}");
    };
    let env = |name: &str, value: Option<&str>| Report::Env {
        name: name.to_owned(),
        value: value.map(Into::into),
    };
    let expected = [
        Report::Size(Some((120, 40))),
        // Para probarlo no se actualiza ninguno.
        env("DISABLE_AUTOUPDATER", Some("1")),
        env("OPENCODE_DISABLE_AUTOUPDATE", Some("1")),
        env("CLAUDECODE", None),
        env("CLAUDE_CODE_USER_EMAIL", None),
        env("TERM", Some("xterm-256color")),
        env("COLORTERM", Some("truecolor")),
    ];
    assert_eq!(reports[..expected.len()], expected);
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (text(args), text(cwd))
}

#[track_caller]
fn assert_same_folder(one: &str, other: impl AsRef<std::path::Path>) {
    let real = |path: &std::path::Path| fs::canonicalize(path).unwrap();
    assert_eq!(real(one.as_ref()), real(other.as_ref()));
}

/// Tarda más de 5 segundos: son tres arranques, uno detrás de otro, y en cada uno hay que
/// creerse la pantalla durante un segundo y salir con los dos Ctrl+C.
#[test]
fn cada_uno_se_lanza_como_en_la_app_y_donde_se_le_diga() {
    for role in Role::ALL {
        let (stage, ran) = run_told(role, &[]);
        let (args, cwd) = launched(&stage, &ran);
        match role {
            Role::ClaudeCode => {
                let id = args.strip_prefix("--session-id ").unwrap();
                assert_eq!(id.len(), 36, "{args}");
            }
            Role::Codex => assert_eq!(args, "--no-daemon -c check_for_update_on_startup=false"),
            Role::OpenCode => assert_eq!(args, "--standalone"),
        }
        assert_same_folder(&cwd, stage.work());
        // Lo que cuenta sale también aquí.
        for said in [
            format!("{} {}, en un terminal", role.name(), version(role)),
            "raíz      en reposo".to_owned(),
            "programa  acaba con el código 0".to_owned(),
            "Arranque: llega a su pantalla principal en ".to_owned(),
        ] {
            assert!(ran.out.contains(&said), "falta «{said}»:\n{}", ran.out);
        }
        assert_eq!(stage.received(), b"\x03\x03");
    }
}

/// Sin decir nada es Claude Code, en la raíz del repositorio.
#[test]
fn de_serie_es_claude_code_en_la_raiz() {
    let stage = Stage::of(Role::ClaudeCode, [tells()]);
    let ran = stage.run(&[]);
    let (args, cwd) = launched(&stage, &ran);
    assert!(args.starts_with("--session-id "), "{args}");
    assert_same_folder(&cwd, concat!(env!("CARGO_MANIFEST_DIR"), "/../../.."));
}

/// Para ver qué hace donde no hay ninguna conversación.
#[test]
fn se_puede_seguir_la_ultima_sin_mandar_nada() {
    let (stage, ran) = run_told(Role::Codex, &["--resume"]);
    let expected = "resume --no-daemon --last -c check_for_update_on_startup=false";
    assert_eq!(launched(&stage, &ran).0, expected);
    let (stage, ran) = run_told(Role::ClaudeCode, &["--resume"]);
    assert_eq!(launched(&stage, &ran).0, "--continue");
    assert_eq!(stage.received(), b"\x03\x03");
}

/// Tarda más de 5 segundos: son tres arranques, y en cada uno hay que creerse la pantalla
/// durante un segundo y salir; y en Windows, preguntar por la memoria de todos los procesos.
#[test]
fn de_tres_a_la_vez_suma_la_memoria_de_cada_arbol() {
    // Cada uno, con su hijo, que `script` pone siempre.
    let orders = || script([main_screen(), read_ctrl_c(), Order::Exit(0)]).into();
    let stage = Stage::of(Role::Codex, [orders(), orders(), orders()]);
    let ran = stage.run_here(&["--memory", "--quiet", "1"]);
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
    assert_eq!(stage.launches().len(), 3);
    assert_eq!(stage.received(), b"\x03\x03\x03");
    let mut total = 0.0;
    for number in 1..=3 {
        let start = format!("Memoria del {number}: ");
        let line = ran.out.lines().find_map(|line| line.strip_prefix(&start));
        let (used, rest) = line.unwrap().split_once(" MiB, en ").unwrap();
        let processes = rest.split_once(' ').unwrap().0;
        assert_eq!(processes, "2", "{}", ran.out);
        let used: f64 = used.replace(',', ".").parse().unwrap();
        assert!((0.1..1000.0).contains(&used), "{}", ran.out);
        total += used;
    }
    let line = ran
        .out
        .lines()
        .find_map(|line| line.strip_prefix("Entre los tres: "));
    let said = line.unwrap().split_once(" MiB").unwrap().0;
    let said: f64 = said.replace(',', ".").parse().unwrap();
    assert!((said - total).abs() < 0.3, "{}", ran.out);
}

/// Si uno no llega, se cierran los que ya estaban abiertos, y no se lanza ninguno más.
#[test]
fn si_uno_de_los_tres_falla_no_queda_ninguno() {
    let good = script([main_screen(), Order::Read(None)]);
    let bad = vec![Order::Pid, Order::Exit(5)];
    let stage = Stage::of(Role::Codex, [good.into(), bad.into()]);
    let ran = stage.run_here(&["--memory", "--quiet", "1"]);
    assert_eq!((ran.code, ran.err.as_str()), (Some(1), ""), "{}", ran.out);
    let problem = "Arranque 2 de 3: FALLA";
    assert!(ran.out.contains(problem), "{}", ran.out);
    assert_eq!(stage.launches().len(), 2);
    assert!(!ran.out.contains("Memoria"), "{}", ran.out);
}
