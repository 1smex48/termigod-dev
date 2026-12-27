//! `fake-agent` haciendo de cada agente (`fake_agent::Cast`), con las definiciones de
//! verdad: lo que busca y lanza la app lo entiende él, y sale como sale el agente.
//!
//! Si se cambia una definición de `tg-agent-pty` sin cambiarlo a él, falla aquí.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use tg_agent::{
    AgentAdapter, AgentId, AgentVersion, EnvVars, LaunchPlan, Opening, PlanRequest, Previous,
    Start, TerminalPlan, VersionCheck,
};
use tg_agent_pty::{LocalMachine, PtyAgent, agents};
use tg_testkit::fake_agent::{Cast, Opened, Order, Report, Role, Script, battery};

use crate::support::{Ran, assert_says_nothing, main_screen, read_ctrl_c, received};

/// Su adaptador, que es el de la app.
fn adapter(role: Role) -> PtyAgent {
    let id = AgentId::new(role.id()).unwrap();
    let mut all = agents().unwrap().into_iter();
    all.find(|agent| agent.descriptor().id == id).unwrap()
}

/// El entorno de una app que solo encuentra a los de ese reparto.
fn env(cast: &Cast) -> EnvVars {
    let ours = cast.env().map(|(name, value)| (name.into(), value));
    let kept = std::env::vars_os().filter(|(name, _)| !name.eq_ignore_ascii_case("PATH"));
    EnvVars::new(kept.chain(ours).collect())
}

/// Una sesión de mentira: lo que hace la app para abrirla, sin terminal.
struct Session<'a> {
    cast: &'a Cast,
    role: Role,
    folder: PathBuf,
}

impl Session<'_> {
    /// Lo busca, planea ese arranque y lo lanza. Da el plan y qué conversación abrió.
    #[track_caller]
    fn launch(&self, start: Start<'_>, random: u128) -> (TerminalPlan, Report) {
        let env = env(self.cast);
        let agent = adapter(self.role);
        let machine = LocalMachine::new(env.clone());
        let installation = agent.detect(&machine, None).unwrap();
        assert_eq!(installation.program, self.cast.program(self.role));
        let LaunchPlan::Terminal(plan) = agent.plan(&PlanRequest {
            installation: &installation,
            cwd: &self.folder,
            start,
            env: &env,
            extra_args: &["--model".into(), "uno".into()],
            random,
        });
        let status = Command::new(&plan.program)
            .args(&plan.args)
            .current_dir(&plan.cwd)
            .env_clear()
            .envs(plan.env.apply(&env).into_vec())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let mut last = self.cast.launches(self.role).unwrap().pop().unwrap();
        assert!(status.unwrap().success(), "{last:?}");
        assert_eq!(last.len(), 4, "{last:?}");
        let opened = last.pop().unwrap();
        let args: Vec<_> = plan.args.iter().map(|arg| arg.to_str().unwrap()).collect();
        assert_eq!(last[1], Report::Args(args.join(" ").into()));
        (plan, opened)
    }
}

fn opened(how: Opened, id: Option<&str>) -> Report {
    let id = id.map(str::to_owned);
    Report::Opened { how, id }
}

/// Empezar, seguir en su carpeta y seguir en una compartida, con una versión de ahora y con
/// una de las que no entienden algún argumento.
#[test]
fn entiende_todo_lo_que_planea_la_app() {
    let supported = |a, b, c| VersionCheck::Supported(AgentVersion::new(a, b, c));
    let older = |a, b, c| VersionCheck::Older(AgentVersion::new(a, b, c));
    for (role, said, version) in [
        (Role::ClaudeCode, None, supported(2, 1, 358)),
        (
            Role::ClaudeCode,
            Some("2.0.1 (Claude Code)"),
            older(2, 0, 1),
        ),
        (Role::Codex, None, supported(0, 180, 0)),
        (Role::Codex, Some("codex-cli 0.155.0"), older(0, 155, 0)),
        (Role::OpenCode, None, supported(2, 6, 7)),
        (Role::OpenCode, Some("opencode v1.18.25"), older(1, 18, 25)),
    ] {
        let cast = Cast::new().unwrap();
        cast.install(role, &Script::from([Order::Remember]))
            .unwrap();
        if let Some(said) = said {
            cast.set_version(role, said).unwrap();
        }
        let machine = LocalMachine::new(env(&cast));
        let found = adapter(role).detect(&machine, None).unwrap();
        assert_eq!(found.version, version);

        let folder = cast.dir().join("trabajo");
        fs::create_dir(&folder).unwrap();
        let session = Session {
            cast: &cast,
            role,
            folder,
        };
        let resume = |own_folder, conversation| {
            Start::Resume(Previous {
                conversation,
                own_folder,
                worked: Some(true),
            })
        };
        // En su carpeta, sin que haya ninguna: Claude Code acaba, y lo mira otro test.
        if role != Role::ClaudeCode {
            let (plan, report) = session.launch(resume(true, None), 1);
            assert_eq!(plan.opening, Opening::Resumed);
            assert_eq!(report, opened(Opened::Another, None));
        }
        let (plan, report) = session.launch(Start::New, 2);
        assert_eq!(plan.opening, Opening::New);
        let id = plan.conversation;
        let id_text = id.as_ref().map(|id| id.as_str());
        assert_eq!(report, opened(Opened::New, id_text));
        assert_eq!(id.is_some(), role == Role::ClaudeCode);

        let (plan, report) = session.launch(resume(true, id.as_ref()), 3);
        assert_eq!(plan.opening, Opening::Resumed);
        assert_eq!(report, opened(Opened::Resumed, id_text));

        let (plan, report) = session.launch(resume(false, id.as_ref()), 4);
        if role == Role::ClaudeCode {
            assert_eq!(plan.opening, Opening::Resumed);
            assert_eq!(report, opened(Opened::Resumed, id_text));
        } else {
            assert_eq!(plan.opening, Opening::NotResumed);
            assert_eq!(report, opened(Opened::New, None));
        }
    }
}

/// `agent-smoke` con ese agente, en un terminal de verdad y en esa carpeta.
fn smoke(cast: &Cast, role: Role, folder: &Path) -> Ran {
    let output = Command::new(env!("CARGO_BIN_EXE_agent-smoke"))
        .args(["--agent", role.id(), "--folder", folder.to_str().unwrap()])
        .envs(cast.env())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let ran = Ran {
        code: output.status.code(),
        out: String::from_utf8(output.stdout).unwrap(),
        err: String::from_utf8(output.stderr).unwrap(),
    };
    assert_says_nothing(&ran.out);
    assert_says_nothing(&ran.err);
    ran
}

/// Los tres a la vez, en la misma carpeta de programas y cada uno con su nombre, en el
/// terminal de la app: llegan a su pantalla y salen con los dos Ctrl+C de su definición.
#[test]
fn en_un_terminal_llegan_y_salen_como_los_de_verdad() {
    let cast = Cast::new().unwrap();
    // La pantalla de Claude Code se reconoce por su forma. Lee los Ctrl+C sin pedir el modo
    // crudo: haciendo de un agente ya lo tiene, y sin él lo matarían.
    let claude = [
        Order::Osc7501("state=idle".into()),
        main_screen(),
        read_ctrl_c(),
        read_ctrl_c(),
    ];
    let claude = Script::from(claude);
    for role in Role::ALL {
        let script = match role {
            Role::ClaudeCode => claude.clone(),
            Role::Codex | Role::OpenCode => battery::turn(role),
        };
        cast.install(role, &script).unwrap();
    }
    let visit = |role: Role| {
        let folder = cast.dir().join(format!("en {}", role.id()));
        fs::create_dir(&folder).unwrap();
        // Con la máquina cargada puede no caber en los tres segundos que tiene para salir, y
        // solo entonces se repite. Uno que no llega a su pantalla la espera un minuto: con otro
        // detrás, cargo-nextest mataría el test sin que se viera lo que dice.
        let start = Instant::now();
        loop {
            let ran = smoke(&cast, role, &folder);
            let is_late = ran.out.contains("sigue vivo");
            if !is_late || start.elapsed() > Duration::from_secs(45) {
                break ran;
            }
        }
    };
    let visits = thread::scope(|scope| {
        let visits = Role::ALL.map(|role| scope.spawn(move || visit(role)));
        visits.map(|visit| visit.join().unwrap())
    });
    for (role, ran) in Role::ALL.into_iter().zip(visits) {
        assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
        let last = cast.launches(role).unwrap().pop().unwrap();
        assert_eq!(received(&last), b"\x03\x03");
    }
}

/// Lo que puede enseñar Claude Code (nota 0015, «paquete P38», punto 10).
#[test]
fn el_inicio_de_sesion_se_ve_y_no_se_contesta() {
    let cast = Cast::new().unwrap();
    cast.install(Role::ClaudeCode, &battery::login()).unwrap();
    let folder = cast.dir().join("trabajo");
    fs::create_dir(&folder).unwrap();
    let ran = smoke(&cast, Role::ClaudeCode, &folder);
    assert_eq!((ran.code, ran.err.as_str()), (Some(1), ""), "{}", ran.out);
    for said in ["raíz      en reposo", "el inicio de sesión"] {
        assert!(ran.out.contains(said), "falta «{said}»:\n{}", ran.out);
    }
    let last = cast.launches(Role::ClaudeCode).unwrap().pop().unwrap();
    assert_eq!(received(&last), b"");
}
