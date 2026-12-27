//! `fake-agent` haciendo de cada agente: qué contesta, qué argumentos entiende y de qué
//! conversación se acuerda.
//!
//! Que son los argumentos que da de verdad Termigod lo mira `tests/agent_smoke/cast.rs`,
//! que tiene las definiciones. Aquí están escritos a mano.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use tg_testkit::fake_agent::{
    CAST_VAR, Cast, EXIT_FAILED, EXIT_SCRIPT, Opened, Order, REPORTS_VAR, Report, Role, SCRIPT_VAR,
    Script, VERSION_VAR, reports,
};

use crate::support::{Agent, Finished, is_alive, run};

const ID: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";
const OTHER_ID: &str = "7c9e6679-7425-40de-944b-e07fc1f90ae7";

/// Los tres, cada uno con ese guion.
fn cast(orders: &[Order]) -> Cast {
    let cast = Cast::new().unwrap();
    let script = Script::from(orders);
    for role in Role::ALL {
        cast.install(role, &script).unwrap();
    }
    cast
}

/// Una carpeta en la que lanzarlos.
fn folder(cast: &Cast, name: &str) -> PathBuf {
    let folder = cast.dir().join(name);
    fs::create_dir_all(&folder).unwrap();
    folder
}

fn command(cast: &Cast, role: Role, folder: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(cast.program(role));
    command.args(args).envs(cast.env()).current_dir(folder);
    command
}

/// Lo ejecuta hasta que acaba, con la entrada cerrada.
fn play(cast: &Cast, role: Role, folder: &Path, args: &[&str]) -> Finished {
    Agent::spawn(command(cast, role, folder, args)).finish()
}

/// Lo que dijo en su último arranque.
fn last(cast: &Cast, role: Role) -> Vec<Report> {
    cast.launches(role).unwrap().pop().unwrap()
}

/// Qué conversación abrió en su último arranque, o por qué no quiso.
#[track_caller]
fn opened(cast: &Cast, role: Role) -> Result<(Opened, Option<String>), String> {
    let reports = last(cast, role);
    let mut found = reports.iter().filter_map(|report| match report {
        Report::Opened { how, id } => Some(Ok((*how, id.clone()))),
        Report::Refused(reason) => Some(Err(reason.clone())),
        _ => None,
    });
    found.next().unwrap_or_else(|| panic!("{reports:?}"))
}

fn is_new(id: Option<&str>) -> Result<(Opened, Option<String>), String> {
    Ok((Opened::New, id.map(str::to_owned)))
}

/// Con qué empieza cada uno una conversación.
fn starts(role: Role) -> &'static [&'static str] {
    match role {
        Role::ClaudeCode => &["--session-id", ID],
        Role::Codex => &["--no-daemon"],
        Role::OpenCode => &["--standalone"],
    }
}

/// Con qué sigue la última de la carpeta.
fn resumes(role: Role) -> &'static [&'static str] {
    match role {
        Role::ClaudeCode => &["--continue"],
        Role::Codex => &["resume", "--no-daemon", "--last"],
        Role::OpenCode => &["--standalone", "--continue"],
    }
}

#[test]
fn cada_uno_dice_su_version_a_su_manera_y_que_es_de_mentira() {
    let cast = cast(&[]);
    let here = folder(&cast, "aquí");
    let said = |role| {
        let finished = play(&cast, role, &here, &["--version"]);
        assert_eq!(finished.code, Some(0));
        assert!(finished.errors.contains("fake-agent"), "{finished:?}");
        String::from_utf8(finished.output).unwrap()
    };
    assert_eq!(said(Role::ClaudeCode), "2.1.358 (Claude Code)\n");
    assert_eq!(said(Role::Codex), "codex-cli 0.180.0\n");
    assert_eq!(said(Role::OpenCode), "opencode v2.6.7\n");
    // Se le cambia a uno, y a los demás no.
    cast.set_version(Role::Codex, "codex-cli 0.155.0").unwrap();
    assert_eq!(said(Role::Codex), "codex-cli 0.155.0\n");
    assert_eq!(said(Role::OpenCode), "opencode v2.6.7\n");
    // Volver a ponerlo cambia lo que hace, y no lo que contesta.
    cast.install(Role::Codex, &Script::default()).unwrap();
    assert_eq!(said(Role::Codex), "codex-cli 0.155.0\n");
    // La variable de entorno manda sobre todos.
    let mut asked = command(&cast, Role::Codex, &here, &["--version"]);
    asked.env(VERSION_VAR, "otra cosa");
    assert_eq!(Agent::spawn(asked).finish().output, b"otra cosa\n");
    // Preguntar no es lanzarlo.
    assert!(cast.launches(Role::Codex).unwrap().is_empty());
}

/// Con otra carpeta detrás, quien buscara a uno que el reparto no lleva encontraría al de
/// verdad, y le preguntaría la versión: por eso se mira el valor, y no qué se encuentra.
#[test]
fn en_el_path_solo_va_la_carpeta_de_los_programas() {
    let cast = cast(&[]);
    let [(path, folders), (name, dir)] = cast.env();
    assert_eq!((path, name), ("PATH", CAST_VAR));
    let folders: Vec<_> = env::split_paths(&folders).collect();
    assert_eq!(folders, [cast.programs()]);
    assert_eq!(dir, cast.dir());
}

/// Si alguien ejecuta uno por error, con lo que le daría al de verdad.
#[test]
fn sin_su_reparto_no_hace_de_nadie_y_lo_dice() {
    let cast = cast(&[Order::Write("no llega".into())]);
    let here = folder(&cast, "aquí");
    for role in Role::ALL {
        for args in [&[][..], &["--version"], starts(role), resumes(role)] {
            let mut command = Command::new(cast.program(role));
            command.args(args).current_dir(&here);
            let finished = Agent::spawn(command).finish();
            assert_eq!(finished.code, Some(EXIT_SCRIPT.into()), "{finished:?}");
            assert_eq!(finished.output, b"");
            let said = format!("esto no es {}", role.name());
            assert!(finished.errors.contains(&said), "{finished:?}");
        }
        assert!(cast.launches(role).unwrap().is_empty());
    }
}

/// Quien le da un guion por su cuenta manda, y entonces los argumentos no se miran.
#[test]
fn con_un_guion_en_el_entorno_no_hace_de_nadie() {
    let cast = cast(&[Order::Exit(1)]);
    let here = folder(&cast, "aquí");
    let script = Script::from([Order::Exit(6)]).save_temp().unwrap();
    let mut command = command(&cast, Role::Codex, &here, &["--no-existe"]);
    command.env(SCRIPT_VAR, script.path());
    let finished = Agent::spawn(command).finish();
    assert_eq!((finished.code, finished.output), (Some(6), vec![]));
    assert!(cast.launches(Role::Codex).unwrap().is_empty());
}

/// Con un reparto que no está, o en el que él no sale, tampoco: no crea nada.
#[test]
fn si_no_sale_en_el_reparto_es_un_error() {
    let cast = Cast::new().unwrap();
    cast.install(Role::Codex, &Script::default()).unwrap();
    let here = folder(&cast, "aquí");
    let claude = cast.program(Role::ClaudeCode);
    fs::rename(cast.program(Role::Codex), &claude).unwrap();
    let mut command = Command::new(claude);
    command.envs(cast.env()).current_dir(&here);
    let finished = Agent::spawn(command).finish();
    assert_eq!(finished.code, Some(EXIT_SCRIPT.into()), "{finished:?}");
    assert!(!cast.dir().join("claude").exists());
    assert!(cast.launches(Role::ClaudeCode).unwrap().is_empty());
}

#[test]
fn hace_lo_que_dice_su_guion_y_cuenta_como_lo_han_lanzado() {
    let cast = cast(&[Order::Write("hola".into()), Order::Size, Order::Exit(3)]);
    let here = folder(&cast, "aquí ñ");
    for role in Role::ALL {
        let copy = here.join("avisos.txt");
        let mut command = command(&cast, role, &here, starts(role));
        command.env(REPORTS_VAR, &copy);
        let agent = Agent::spawn(command);
        let pid = agent.pid();
        let finished = agent.finish();
        // Sus avisos van al reparto, y solo ahí.
        assert!(!copy.exists());
        assert_eq!(finished.code, Some(3), "{finished:?}");
        // Lo primero que se ve es que no es él.
        let first = format!("fake-agent hace de {}", role.name());
        assert!(finished.output.starts_with(first.as_bytes()));
        let id = (role == Role::ClaudeCode).then(|| ID.to_owned());
        let expected = [
            Report::Pid(pid),
            Report::Args(starts(role).join(" ").into()),
            Report::Cwd(here.to_str().unwrap().into()),
            Report::Opened {
                how: Opened::New,
                id,
            },
            Report::Size(None),
        ];
        // En macOS la carpeta temporal es un enlace, y él dice la de verdad.
        #[cfg(unix)]
        let expected = {
            let mut expected = expected;
            let real = here.canonicalize().unwrap();
            expected[2] = Report::Cwd(real.to_str().unwrap().into());
            expected
        };
        assert_eq!(finished.reports(), expected);
        assert_eq!(cast.launches(role).unwrap(), [expected]);
    }
}

/// Cambiarle el guion vale para el arranque siguiente, y los arranques salen en su orden.
#[test]
fn el_guion_se_puede_cambiar_entre_dos_arranques() {
    let cast = cast(&[Order::Exit(1)]);
    let here = folder(&cast, "aquí");
    let play = || play(&cast, Role::Codex, &here, &[]).code;
    assert_eq!(play(), Some(1));
    for number in 2..=11 {
        let env = Order::Env(format!("TG_{number}"));
        let script = Script::from([env, Order::Exit(number)]);
        cast.install(Role::Codex, &script).unwrap();
        assert_eq!(play(), Some(number.into()));
    }
    let launches = cast.launches(Role::Codex).unwrap();
    assert_eq!(launches.len(), 11);
    for (launch, number) in launches[1..].iter().zip(2..) {
        let name = format!("TG_{number}");
        assert_eq!(launch.last(), Some(&Report::Env { name, value: None }));
    }
    // Uno que no se leería igual no se pone.
    let bad = Script::from([Order::Flood(0)]);
    assert!(cast.install(Role::Codex, &bad).is_err());
    assert_eq!(play(), Some(11));
}

/// Muchos a la vez: cada uno en su sitio, y no falta ninguno.
#[test]
fn varios_a_la_vez_no_se_pisan() {
    let cast = cast(&[Order::Remember, Order::Exit(0)]);
    let agents: Vec<_> = (0..12)
        .map(|number| {
            let here = folder(&cast, &number.to_string());
            Agent::spawn(command(&cast, Role::Codex, &here, &["--no-daemon"]))
        })
        .collect();
    let mut pids: Vec<_> = agents.iter().map(Agent::pid).collect();
    for agent in agents {
        assert_eq!(agent.finish().code, Some(0));
    }
    let launches = cast.launches(Role::Codex).unwrap();
    let mut said: Vec<_> = launches
        .iter()
        .map(|launch| match launch[..] {
            [Report::Pid(pid), _, _, Report::Opened { .. }] => pid,
            _ => panic!("{launch:?}"),
        })
        .collect();
    pids.sort_unstable();
    said.sort_unstable();
    assert_eq!(said, pids);
    for number in 0..12 {
        let here = folder(&cast, &number.to_string());
        play(&cast, Role::Codex, &here, resumes(Role::Codex));
        assert_eq!(opened(&cast, Role::Codex), Ok((Opened::Resumed, None)));
    }
}

#[test]
fn entiende_sus_argumentos() {
    let cast = cast(&[]);
    let here = folder(&cast, "aquí");
    for (role, args) in [
        (Role::ClaudeCode, &[][..]),
        (Role::ClaudeCode, &["--session-id", ID, "--model", "uno"]),
        (Role::Codex, &[]),
        (Role::Codex, &["--no-daemon", "--model", "uno"]),
        (Role::Codex, &["--no-daemon", "-c", "a=1", "-c", "b=2"]),
        // `--no-daemon` vale delante y detrás de `resume`.
        (Role::Codex, &["--no-daemon", "resume", "--last"]),
        (Role::OpenCode, &[]),
        (Role::OpenCode, &["--continue", "--standalone"]),
        (Role::OpenCode, &["--standalone", "--model", "uno"]),
    ] {
        let finished = play(&cast, role, &here, args);
        assert_eq!(finished.code, Some(0), "{args:?}: {finished:?}");
        assert!(opened(&cast, role).is_ok());
    }
}

/// Así un cambio en una definición no pasa callado: el agente acaba con un error, y se ve
/// en su terminal.
#[test]
fn lo_que_no_entiende_es_un_error_que_se_ve() {
    let cast = cast(&[Order::Write("no llega".into())]);
    let here = folder(&cast, "aquí");
    for (role, args, reason) in [
        (Role::ClaudeCode, &["--no-existe"][..], "`--no-existe`"),
        (Role::ClaudeCode, &["--continuar"], "`--continuar`"),
        (Role::ClaudeCode, &["hola"], "`hola`"),
        (Role::ClaudeCode, &["--no-daemon"], "`--no-daemon`"),
        (Role::ClaudeCode, &["--session-id"], "le falta"),
        (
            Role::ClaudeCode,
            &["--session-id", "--continue"],
            "le falta",
        ),
        (Role::ClaudeCode, &["--session-id", "hola"], "UUID"),
        (Role::ClaudeCode, &["--continue", "--continue"], "dos veces"),
        (
            Role::ClaudeCode,
            &["--continue", "--session-id", ID],
            "a la vez",
        ),
        (
            Role::ClaudeCode,
            &["--continue", "--resume", ID],
            "a la vez",
        ),
        (Role::ClaudeCode, &["--version", "--continue"], "--version"),
        (Role::Codex, &["--continue"], "`--continue`"),
        (Role::Codex, &["--session-id", ID], "`--session-id`"),
        (Role::Codex, &["--no-daemon", "--no-daemon"], "dos veces"),
        (Role::Codex, &["--last"], "`resume`"),
        (Role::Codex, &["resume", "--no-daemon"], "`--last`"),
        (Role::Codex, &["resume", "--last", ID], ID),
        (Role::Codex, &["-c"], "le falta"),
        (Role::OpenCode, &["--no-daemon"], "`--no-daemon`"),
        (Role::OpenCode, &["--session", ID], "`--session`"),
        (Role::OpenCode, &["resume"], "`resume`"),
        (Role::OpenCode, &["--help"], "`--help`"),
    ] {
        let finished = play(&cast, role, &here, args);
        assert_eq!(finished.code, Some(2), "{args:?}: {finished:?}");
        assert!(finished.errors.contains(reason), "{args:?}: {finished:?}");
        let refused = opened(&cast, role).unwrap_err();
        assert!(refused.contains(reason), "{args:?}: {refused}");
        assert!(!finished.output.ends_with(b"no llega"));
    }
}

/// Un Codex anterior a la 0.156.0 (nota 0015, «paquete P38», punto 10).
#[test]
fn una_version_vieja_no_entiende_lo_que_llego_despues() {
    let cast = cast(&[]);
    let here = folder(&cast, "aquí");
    for (role, arg, said, code) in [
        (Role::Codex, "--no-daemon", "codex-cli 0.155.0", 2),
        (Role::Codex, "--no-daemon", "codex-cli 0.155.9", 2),
        (Role::Codex, "--no-daemon", "codex-cli 0.156.0", 0),
        (Role::Codex, "--no-daemon", "codex-cli 0.156.0-alpha.1", 0),
        (Role::Codex, "--no-daemon", "codex-cli 1.0.0", 0),
        (Role::OpenCode, "--standalone", "1.18.25", 2),
        (Role::OpenCode, "--standalone", "opencode v2.0.0", 0),
        // Si no dice ninguna versión, es de las de ahora.
        (Role::Codex, "--no-daemon", "codex-cli", 0),
        // Una de tres números que no lo son no cuenta.
        (Role::Codex, "--no-daemon", "0.1.x 0.1 0.1.2.3", 0),
    ] {
        cast.set_version(role, said).unwrap();
        let finished = play(&cast, role, &here, &[arg]);
        assert_eq!(finished.code, Some(code), "{said}: {finished:?}");
        // Sin él, cualquiera.
        assert_eq!(play(&cast, role, &here, &[]).code, Some(0), "{said}");
    }
    // También si lo dice la variable de entorno.
    let mut old = command(&cast, Role::Codex, &here, &["--no-daemon"]);
    old.env(VERSION_VAR, "codex-cli 0.155.0");
    assert_eq!(Agent::spawn(old).finish().code, Some(2));
}

#[test]
fn se_acuerda_de_la_conversacion_de_cada_carpeta_aunque_lo_maten() {
    let cast = cast(&[Order::Remember, Order::Write("listo".into()), Order::Hang]);
    let (here, other) = (folder(&cast, "aquí"), folder(&cast, "otra"));
    for role in Role::ALL {
        let id = (role == Role::ClaudeCode).then_some(ID);
        let mut agent = Agent::spawn(command(&cast, role, &here, starts(role)));
        agent.wait_text("listo");
        agent.kill();
        agent.finish();
        assert_eq!(opened(&cast, role), is_new(id));

        cast.install(role, &Script::default()).unwrap();
        assert_eq!(play(&cast, role, &here, resumes(role)).code, Some(0));
        let resumed = Ok((Opened::Resumed, id.map(str::to_owned)));
        assert_eq!(opened(&cast, role), resumed);
        // En otra carpeta no hay ninguna.
        play(&cast, role, &other, resumes(role));
        assert_ne!(opened(&cast, role), resumed);
    }
}

/// Codex y opencode comparan la carpeta tal como está escrita (nota 0015, «paquete P35»,
/// punto 6): si se los lanza unas veces de una forma y otras de otra, no siguen la suya.
#[cfg(windows)]
#[test]
fn la_misma_carpeta_escrita_de_otra_forma_es_otra() {
    let cast = cast(&[Order::Remember]);
    let here = folder(&cast, "Aqui");
    for role in [Role::Codex, Role::OpenCode] {
        play(&cast, role, &here, starts(role));
        for same in ["aqui", "AQUI"] {
            play(&cast, role, &cast.dir().join(same), resumes(role));
            let another = Ok((Opened::Another, None));
            assert_eq!(opened(&cast, role), another, "{role:?}, {same}");
        }
        play(&cast, role, &here, resumes(role));
        assert_eq!(opened(&cast, role), Ok((Opened::Resumed, None)));
    }
}

/// En Linux y macOS, la carpeta actual la da el sistema, ya sin enlaces: por uno se llega a la
/// misma, y ningún test nota que se lance unas veces de una forma y otras de otra.
#[cfg(unix)]
#[test]
fn por_un_enlace_se_llega_a_la_misma_carpeta() {
    let cast = cast(&[Order::Remember]);
    let here = folder(&cast, "aquí");
    let link = cast.dir().join("enlace");
    std::os::unix::fs::symlink(&here, &link).unwrap();
    for role in [Role::Codex, Role::OpenCode] {
        play(&cast, role, &here, starts(role));
        play(&cast, role, &link, resumes(role));
        assert_eq!(opened(&cast, role), Ok((Opened::Resumed, None)));
    }
}

/// Lo que se sabe de cada uno está en la nota 0015: Codex y opencode empiezan otra. De
/// Claude Code no se sabe, y este acaba, que es lo peor que puede pasar.
#[test]
fn sin_ninguna_que_seguir_empieza_otra_o_acaba() {
    let cast = cast(&[Order::Write("sigue".into()), Order::Exit(9)]);
    let here = folder(&cast, "aquí");
    // Uno que arranca y no llega a tener ninguna conversación no deja nada.
    for role in Role::ALL {
        play(&cast, role, &here, starts(role));
    }
    for role in [Role::Codex, Role::OpenCode] {
        let finished = play(&cast, role, &here, resumes(role));
        assert_eq!(opened(&cast, role), Ok((Opened::Another, None)));
        assert_eq!(finished.code, Some(9));
        assert!(finished.output.ends_with(b"sigue"));
    }
    for args in [&["--continue"][..], &["--resume", ID]] {
        let finished = play(&cast, Role::ClaudeCode, &here, args);
        let missing = Ok((Opened::Missing, None));
        assert_eq!(opened(&cast, Role::ClaudeCode), missing, "{args:?}");
        assert_eq!(finished.code, Some(1), "{finished:?}");
        assert!(finished.errors.contains("ninguna conversación"));
        assert!(!finished.output.ends_with(b"sigue"));
    }
}

#[test]
fn claude_code_sigue_la_ultima_de_la_carpeta_o_una_por_su_identificador() {
    let cast = cast(&[Order::Remember]);
    let (here, other) = (folder(&cast, "aquí"), folder(&cast, "otra"));
    let play = |folder: &Path, args: &[&str]| {
        let finished = play(&cast, Role::ClaudeCode, folder, args);
        (opened(&cast, Role::ClaudeCode), finished.code)
    };
    let resumed = |id: &str| (Ok((Opened::Resumed, Some(id.to_owned()))), Some(0));
    for id in [ID, OTHER_ID] {
        assert_eq!(play(&here, &["--session-id", id]).0, is_new(Some(id)));
    }
    assert_eq!(play(&here, &["--continue"]), resumed(OTHER_ID));
    // Por el identificador vale desde cualquier carpeta, y la que se sigue es la última.
    assert_eq!(play(&here, &["--resume", ID]), resumed(ID));
    assert_eq!(play(&here, &["--continue"]), resumed(ID));
    assert_eq!(play(&other, &["--resume", OTHER_ID]), resumed(OTHER_ID));
    assert_eq!(play(&other, &["--continue"]), resumed(OTHER_ID));
    assert_eq!(play(&here, &["--continue"]), resumed(ID));
    // Una nueva con el identificador de otra es un fallo de quien la pide.
    let (refused, code) = play(&here, &["--session-id", ID]);
    assert!(refused.unwrap_err().contains(ID));
    assert_eq!(code, Some(2));
    // Una que empieza sin identificador no se puede pedir, y es la última de su carpeta.
    assert_eq!(play(&here, &[]), (is_new(None), Some(0)));
    let nameless = (Ok((Opened::Resumed, None)), Some(0));
    assert_eq!(play(&here, &["--continue"]), nameless);
}

/// Cada uno tiene las suyas.
#[test]
fn las_conversaciones_de_uno_no_las_ve_otro() {
    let cast = cast(&[Order::Remember]);
    let here = folder(&cast, "aquí");
    play(&cast, Role::Codex, &here, starts(Role::Codex));
    for role in [Role::ClaudeCode, Role::OpenCode] {
        play(&cast, role, &here, resumes(role));
        assert!(!matches!(opened(&cast, role), Ok((Opened::Resumed, _))));
    }
}

#[test]
fn sin_hacer_de_nadie_no_se_acuerda_de_nada() {
    let finished = run([Order::Remember]);
    assert_eq!(finished.code, Some(EXIT_FAILED.into()));
    assert!(finished.errors.contains("`remember`"), "{finished:?}");
}

/// `prompt` es lo que hace un agente mientras espera al usuario.
#[test]
fn espera_a_que_le_escriban_y_sale_con_el_segundo_ctrl_c() {
    let ask = |deaf| Order::Prompt { deaf };
    let play = |orders: Vec<Order>, typed: &[u8]| {
        let mut agent = Agent::start(orders);
        agent.wait_text("listo");
        agent.send(typed);
        let finished = agent.finish();
        assert_eq!(finished.errors, "");
        (finished.code, finished.output)
    };
    let script = |deaf| {
        vec![
            Order::Write("listo".into()),
            ask(deaf),
            Order::Write("sigue".into()),
            ask(deaf),
            Order::Exit(5),
        ]
    };
    let said = |rest: &str| format!("listo{rest}").into_bytes();
    // Cada Intro es un paso, y lo que se escribe delante se dice.
    let both = said("<<0:rx:hola\\x0d>>\r\nsigue<<1:rx:\\x0a>>\r\n");
    assert_eq!(play(script(false), b"hola\r\n"), (Some(5), both));
    // El segundo Ctrl+C acaba bien, y con uno solo no pasa nada.
    let left = said("<<0:rx:\\x03a\\x03>>\r\n");
    assert_eq!(play(script(false), b"\x03a\x03\r\r"), (Some(0), left));
    let one = said("<<0:rx:\\x03\\x0d>>\r\nsigue<<1:rx:\\x03\\x0d>>\r\n");
    assert_eq!(play(script(false), b"\x03\r\x03\r"), (Some(5), one));
    // Sin nadie que escriba, tampoco se queda.
    assert_eq!(play(script(false), b"a").0, Some(0));
    // Sordo, no hay Intro que valga.
    let deaf = said("<<0:rx:a\\x0d\\x0d\\x03\\x03>>\r\n");
    assert_eq!(play(script(true), b"a\r\r\x03\x03"), (Some(0), deaf));
}

#[test]
fn lanza_un_hijo_que_lanza_otro() {
    let mut agent = Agent::start([Order::Family, Order::Hang]);
    let children = agent.wait_for("los dos", |output| {
        let reports = reports(output);
        let children = reports.iter().filter_map(|report| match report {
            Report::Child(pid) => Some(*pid),
            _ => None,
        });
        let children: Vec<_> = children.collect();
        (children.len() == 2).then_some(children)
    });
    assert_ne!(children[0], children[1]);
    assert!(!children.contains(&agent.pid()));
    assert!(children.iter().all(|&pid| is_alive(pid)));
    agent.kill();
    agent.finish();
}
