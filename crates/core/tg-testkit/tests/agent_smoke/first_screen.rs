//! `--first-screen`: hasta su primera pantalla, sin ninguna cuenta y solo en un CI.
//!
//! Las de Codex y la de opencode llevan las palabras por las que se reconocen, que salen de su
//! código (nota 0015, «paquete P49», punto 2).

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use tg_testkit::fake_agent::{Cast, Order, Report, Role, Script, battery};

use crate::support::{
    LIMIT, Ran, SECRET, Stage, main_screen, paint, read_ctrl_c, script, survive_late_ctrl_c,
    trust_dialog, version,
};

const CI: (&str, &str) = ("CI", "true");

/// Lo lanza con ese guion, como en un CI, con esas variables de más.
fn run_first(role: Role, script: Script, more: &[&str], vars: &[(&str, &str)]) -> (Stage, Ran) {
    let stage = Stage::of(role, [script]);
    let args = [&["--first-screen", "--agent", role.id()], more].concat();
    let ran = stage.run_with(&args, &[&[CI], vars].concat());
    (stage, ran)
}

fn theme_picker() -> Order {
    paint(&[
        (1, "Welcome to Claude Code SECRETO"),
        (
            3,
            "Choose the text style that looks best with your terminal",
        ),
        (5, "❯ 1. Auto (match terminal)"),
        (6, "  2. Dark mode"),
    ])
}

fn login_menu() -> Order {
    paint(&[
        (1, "SECRETO"),
        (3, "Select login method:"),
        (5, "❯ 1. Claude account with subscription"),
    ])
}

fn codex_login() -> Order {
    paint(&[
        (1, "  Welcome to Codex, SECRETO"),
        (
            3,
            "  Sign in with ChatGPT to use Codex as part of your paid",
        ),
        (4, "  plan"),
        (6, "> 1. Sign in with ChatGPT"),
        (9, "  Press enter to continue"),
    ])
}

/// Sin el pie de los demás diálogos ni la marca de los de Claude Code.
fn codex_trust() -> Order {
    paint(&[
        (1, "  Folder access"),
        (2, "  SECRETO"),
        (
            4,
            "  Trust this folder? Codex can read, edit, and run files here",
        ),
        (6, "› 1. Trust and continue"),
        (9, "  enter continue · esc quit"),
    ])
}

fn opencode_home() -> Order {
    paint(&[(9, "  Ask anything… \"SECRETO\"")])
}

/// Lo que dice de quién es, en la primera línea.
fn first_line(role: Role) -> String {
    let (name, version) = (role.name(), version(role));
    format!("{name} {version}, sin ninguna cuenta, en un terminal de 120x40")
}

/// Con el agente en reposo, como lo cuentan con uno de estos delante.
#[test]
fn llegar_a_un_dialogo_de_los_primeros_vale_y_no_se_contesta() {
    let cases = [
        (Role::ClaudeCode, theme_picker(), "la primera configuración"),
        (Role::ClaudeCode, login_menu(), "el inicio de sesión"),
        (
            Role::ClaudeCode,
            trust_dialog(),
            "la confianza en la carpeta",
        ),
        (Role::Codex, codex_login(), "el inicio de sesión"),
        (Role::Codex, codex_trust(), "la confianza en la carpeta"),
    ];
    let runs = cases.map(|(role, screen, kind)| {
        let run = move || {
            let orders = script([screen, Order::Read(None)]);
            (role, kind, run_first(role, orders.into(), &[], &[]))
        };
        thread::spawn(run)
    });
    for run in runs {
        let (role, kind, (stage, ran)) = run.join().unwrap();
        assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
        assert_eq!(ran.out.lines().next(), Some(&*first_line(role)));
        let last = ran.out.lines().last().unwrap();
        let after = last.strip_prefix("Primera pantalla, a los ").unwrap();
        let (after, rest) = after.split_once(" ms: ").unwrap();
        assert!(after.parse::<u64>().is_ok(), "{last}");
        let closed = "No se le ha contestado: se ha cerrado el terminal, y no queda ningún proceso";
        assert_eq!(rest, format!("{kind}. {closed}"));
        // Ni un Ctrl+C. Y ha arrancado con su hijo: `run_with` ha mirado que no queda ninguno.
        assert_eq!(stage.received(), b"", "{}", ran.out);
        assert_eq!(stage.pids().len(), 2);
    }
}

/// opencode no pide nada al empezar. Se sale de él como lo hace la app.
#[test]
fn llegar_a_la_principal_vale_y_se_sale_de_ella() {
    let mut left = 10;
    let (stage, ran) = loop {
        let orders = script([opencode_home(), read_ctrl_c(), read_ctrl_c()]);
        let run = run_first(Role::OpenCode, orders.into(), &[], &[]);
        left -= 1;
        // Con la máquina cargada puede no salir en los tres segundos que tiene. Solo entonces se
        // repite: uno que no llega a su pantalla la espera un minuto cada vez.
        if left == 0 || !run.1.out.contains("sigue vivo") {
            break run;
        }
    };
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
    assert_eq!(ran.out.lines().next(), Some(&*first_line(Role::OpenCode)));
    let last = ran.out.lines().last().unwrap();
    assert!(last.contains(" ms: la principal. Sale en "), "{last}");
    assert!(last.contains(" ms, con 2 Ctrl+C, y no queda"), "{last}");
    assert_eq!(stage.received(), b"\x03\x03");
}

/// Y se dice qué es, o el bulto si no se sabe.
#[test]
fn cualquier_otra_cosa_es_un_fallo_y_tampoco_se_contesta() {
    let unknown = "algo que no se reconoce, y no es ninguna de las primeras pantallas que se \
                   esperan (filas escritas: 2, rayas: 0, marcas de entrada: 0)";
    let main =
        "esperando su primera pantalla: ha llegado a la principal, y sin cuenta no se llega ahí";
    let nothing = "esperando su primera pantalla: en 4s no ha llegado a nada que se reconozca \
                   (filas escritas: 1, rayas: 0, marcas de entrada: 0)";
    let footer = || paint(&[(1, "SECRETO"), (3, "Esc to cancel")]);
    let idle = || {
        script([
            paint(&[(1, "› Ask Codex to do anything")]),
            Order::Read(None),
        ])
    };
    let not_idle = vec![
        Order::Pid,
        Order::Child { detached: false },
        survive_late_ctrl_c(),
        Order::Raw,
        opencode_home(),
        Order::Read(None),
    ];
    let cases = [
        (
            Role::ClaudeCode,
            script([footer(), Order::Read(None)]),
            unknown,
        ),
        (Role::Codex, script([footer(), Order::Read(None)]), unknown),
        // La clave que hubiera en el entorno sería de una cuenta.
        (
            Role::ClaudeCode,
            script([
                paint(&[(1, "Detected a custom API key")]),
                Order::Read(None),
            ]),
            "una clave de API del entorno, y no es ninguna de las primeras pantallas",
        ),
        // Con la suya delante, lo más probable es que le haya llegado una.
        (
            Role::ClaudeCode,
            script([main_screen(), Order::Read(None)]),
            main,
        ),
        // La de Codex no se sabe distinguir. Y si se reconociera, tampoco valdría.
        (Role::Codex, idle(), nothing),
        (
            Role::Codex,
            script([opencode_home(), Order::Read(None)]),
            main,
        ),
        // Lo único que opencode abre solo, con el sitio donde se escribe a la vista.
        (
            Role::OpenCode,
            script([
                paint(&[
                    (3, "  What's new in 2.6.7   esc"),
                    (5, "  SECRETO"),
                    (9, "  Ask anything… \"SECRETO\""),
                ]),
                Order::Read(None),
            ]),
            "las novedades, y no es ninguna de las primeras pantallas",
        ),
        // opencode, todavía sin contar que está en reposo.
        (Role::OpenCode, not_idle, nothing),
        (
            Role::OpenCode,
            script([Order::Exit(7)]),
            "ha acabado solo, con el código 7",
        ),
    ];
    let runs = cases.map(|(role, orders, problem)| {
        let run = move || {
            // Solo a los que no llegan: en ese plazo tiene que caber lo de antes de pintar.
            let more = ["--timeout", "4"];
            let more = if problem == nothing { &more[..] } else { &[] };
            (problem, run_first(role, orders.into(), more, &[]))
        };
        thread::spawn(run)
    });
    for run in runs {
        let (problem, (stage, ran)) = run.join().unwrap();
        assert_eq!((ran.code, ran.err.as_str()), (Some(1), ""), "{}", ran.out);
        let last = ran.out.lines().last().unwrap();
        assert!(last.starts_with("Primera pantalla: FALLA "), "{last}");
        assert!(last.contains(problem), "falta «{problem}»: {last}");
        assert_eq!(stage.received(), b"", "{}", ran.out);
    }
}

/// Se cambia en cuanto arranca, y se le vuelve a preguntar cuando ya ha acabado: un segundo
/// después como poco, que es lo que tiene que durar una pantalla. Con la máquina cargada puede no
/// dar tiempo, y entonces sale bien y se repite.
#[test]
fn uno_que_se_actualiza_mientras_tanto_es_un_fallo() {
    let mut left = 10;
    let (code, said) = loop {
        let run = run_updated();
        left -= 1;
        if left == 0 || run.0 != Some(0) {
            break run;
        }
    };
    assert_eq!(code, Some(1), "{said}");
    let expected =
        "Primera pantalla: FALLA la versión ha cambiado mientras tanto. Ahora es 2.1.359";
    assert_eq!(said.lines().last(), Some(expected));
}

/// Cómo acaba y qué dice con un agente que cambia de versión nada más arrancar.
fn run_updated() -> (Option<i32>, String) {
    let role = Role::ClaudeCode;
    let cast = Cast::new().unwrap();
    cast.install(role, &battery::login()).unwrap();
    let smoke = Command::new(env!("CARGO_BIN_EXE_agent-smoke"))
        .arg("--first-screen")
        .envs(cast.env())
        .env(CI.0, CI.1)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    while cast.launches(role).unwrap().is_empty() {
        assert!(start.elapsed() < LIMIT, "no arranca");
        thread::sleep(Duration::from_millis(5));
    }
    cast.set_version(role, "2.1.359 (Claude Code)").unwrap();
    let output = smoke.wait_with_output().unwrap();
    (
        output.status.code(),
        String::from_utf8(output.stdout).unwrap(),
    )
}

/// La puerta: en la máquina de una persona no se lanza nada, ni para preguntar la versión.
#[test]
fn fuera_de_un_ci_se_niega_sin_lanzar_nada() {
    let stage = Stage::new(script([main_screen()]));
    for ci in [None, Some("")] {
        let mut command = stage.command(&["--first-screen"]);
        command.env_remove("CI").envs(ci.map(|ci| ("CI", ci)));
        // Si la lanzara, fallaría de otra forma.
        command.env("PATH", "");
        let output = command.output().unwrap();
        let said = String::from_utf8(output.stdout).unwrap();
        assert_eq!(output.status.code(), Some(1), "{said}");
        assert!(said.contains("solo se ejecuta en un CI"), "{said}");
        assert!(!said.contains("al buscar"), "{said}");
        assert_eq!(stage.reports(), []);
    }
}

#[test]
fn va_solo_y_en_su_propia_carpeta() {
    let stage = Stage::new(script([main_screen()]));
    for (args, problem) in [
        (
            &["--first-screen", "--folder", "."][..],
            "`--folder` no va con `--first-screen`",
        ),
        (
            &["--first-screen", "--status"],
            "`--status` no va con `--first-screen`",
        ),
    ] {
        let ran = stage.run_with(args, &[CI]);
        assert_eq!((ran.code, ran.out.as_str()), (Some(2), ""), "{args:?}");
        assert!(ran.err.contains(problem), "{ran:?}");
    }
    assert_eq!(stage.reports(), []);
}

/// Los nombres de las variables que podrían llevar una cuenta, o decir dónde está.
const OF_AN_ACCOUNT: [&str; 9] = [
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "OPENAI_API_KEY",
    "CODEX_API_KEY",
    "OPENCODE_CONFIG",
    "GITHUB_TOKEN",
    "ACTIONS_RUNTIME_TOKEN",
    "OTRA_CUALQUIERA",
];

/// Las que dicen dónde guarda lo suyo.
const FOLDERS: [&str; 7] = [
    if cfg!(windows) { "USERPROFILE" } else { "HOME" },
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
];

/// Las que se le ponen para que no se actualice ni mande datos de uso.
const QUIET: [&str; 3] = [
    "DISABLE_AUTOUPDATER",
    "OPENCODE_DISABLE_AUTOUPDATE",
    "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC",
];

/// Lo que ve un agente lanzado así: sus argumentos, su carpeta y esas variables.
fn seen(role: Role) -> (String, PathBuf, HashMap<String, Option<String>>) {
    let asked = [&OF_AN_ACCOUNT[..], &FOLDERS, &QUIET, &["CI", "TERM"]].concat();
    let mut orders = script([Order::Exit(0)]);
    let asks = asked.iter().map(|name| Order::Env((*name).to_owned()));
    let asks = [Order::Args, Order::Cwd].into_iter().chain(asks);
    orders.splice(1..1, asks);
    let mut vars: Vec<_> = OF_AN_ACCOUNT.map(|name| (name, SECRET)).into();
    // Las de quien lo lanza no valen.
    vars.extend([("CLAUDE_CONFIG_DIR", SECRET), ("CODEX_HOME", SECRET)]);
    let (stage, ran) = run_first(role, orders.into(), &[], &vars);
    assert!(ran.out.contains("ha acabado solo"), "{}", ran.out);

    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
    let mut launches = stage.launches();
    assert_eq!(launches.len(), 1);
    let (mut args, mut cwd, mut env) = (None, None, HashMap::new());
    for report in launches.remove(0) {
        match report {
            Report::Args(bytes) => args = Some(text(bytes)),
            Report::Cwd(bytes) => cwd = Some(text(bytes).into()),
            Report::Env { name, value } => drop(env.insert(name, value.map(text))),
            _ => {}
        }
    }
    (args.unwrap(), cwd.unwrap(), env)
}

#[test]
fn no_le_llega_ninguna_cuenta_ni_queda_nada_de_lo_suyo() {
    let (args, cwd, env) = seen(Role::Codex);
    let expected = "--no-daemon -c check_for_update_on_startup=false -c analytics.enabled=false";
    assert_eq!(args, expected);
    for name in OF_AN_ACCOUNT {
        assert_eq!(env[name], None, "{name}");
    }
    // Con ella, un programa puede pintar de otra forma.
    assert_eq!(env["CI"], None);
    assert_eq!(env["TERM"].as_deref(), Some("xterm-256color"));
    for name in QUIET {
        assert_eq!(env[name].as_deref(), Some("1"), "{name}");
    }
    // Una carpeta de usuario que solo ha sido para él, y la de trabajo, a su lado.
    let home = PathBuf::from(env[FOLDERS[0]].as_deref().unwrap());
    let base = home.parent().unwrap();
    let real = std::env::home_dir().unwrap();
    assert_ne!(home, real);
    for name in FOLDERS {
        let folder = PathBuf::from(env[name].as_deref().unwrap());
        assert!(folder.starts_with(&home), "{name}: {}", folder.display());
    }
    assert_eq!(cwd.file_name(), Some("trabajo".as_ref()));
    let name = base.file_name().unwrap();
    assert_eq!(cwd.parent().unwrap().file_name(), Some(name));
    assert!(!base.exists(), "queda {}", base.display());

    let (args, _, _) = seen(Role::ClaudeCode);
    assert!(args.starts_with("--session-id "), "{args}");
    let (args, _, _) = seen(Role::OpenCode);
    assert_eq!(args, "--standalone");
}
