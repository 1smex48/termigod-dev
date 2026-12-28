//! Qué se detecta y qué se lanza con cada agente, sin ningún proceso.

use std::cell::RefCell;
use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use tg_agent::{
    AgentVersion, CommentDelivery, CommentMode, ConversationId, EnvVars, ExitStep, LaunchPlan,
    PasteSign, Previous, TerminalPlan,
};
use tg_vt::{Key, KeyAction, Modifiers};

use super::*;

/// Uno de los de serie.
fn agent(id: &str) -> PtyAgent {
    let mut all = agents().unwrap().into_iter();
    all.find(|agent| agent.descriptor.id.as_str() == id)
        .unwrap()
}

const IDS: [&str; 3] = ["claude-code", "codex", "opencode"];

#[test]
fn los_de_serie_son_tres_y_ninguno_se_ha_probado() {
    let all = agents().unwrap();
    let said = all.iter().map(|agent| {
        let AgentDescriptor {
            id,
            name,
            auth: AuthPolicy::AgentOwned,
            minimum_version,
            verified,
            // Lo mira `a_los_tres_se_les_pega_y_el_intro_lo_pulsa_el_usuario`.
            paste_sign: _,
        } = agent.descriptor();
        let caps = agent.capabilities();
        let caps = (caps.reports_status, caps.resumes_latest, caps.resumes_by_id);
        let version = minimum_version.to_string();
        (id.as_str(), name.as_str(), version, *verified, caps)
    });
    let expected = [
        ("claude-code", "Claude Code", "2.1.295", (true, true, true)),
        ("codex", "Codex", "0.163.0", (true, true, false)),
        ("opencode", "opencode", "2.1.0", (true, true, false)),
    ];
    let expected = expected.map(|(id, name, version, caps)| {
        let version = version.to_owned();
        (id, name, version, false, caps)
    });
    assert_eq!(said.collect::<Vec<_>>(), expected);
}

/// Ninguno se ha probado, así que con ninguno se pulsa Intro si no lo pide el usuario. Y como de
/// los tres se sabe qué enseñan, puede pedirlo.
#[test]
fn a_los_tres_se_les_pega_y_el_intro_lo_pulsa_el_usuario() {
    // Lo que enseña cada uno, y con cuántos caracteres empieza a enseñarlo.
    for (id, sign, shown_from) in [
        ("claude-code", "[Pasted text", 1),
        ("codex", "[Pasted Content", 1_001),
        ("opencode", "[Pasted ~", 1),
    ] {
        let agent = agent(id);
        assert_eq!(agent.capabilities().review_comments, CommentMode::Paste);
        let paste = CommentDelivery::Paste {
            sign_missing: false,
        };
        assert_eq!(CommentDelivery::of(&agent, None), paste, "{id}");
        let expected = PasteSign::new(sign, shown_from - 1).unwrap();
        let sent = CommentDelivery::of(&agent, Some(CommentMode::Send));
        assert_eq!(sent, CommentDelivery::Send(&expected), "{id}");
        assert_eq!(expected.shown_for(&"ñ".repeat(shown_from)), Some(sign));
        assert_eq!(expected.shown_for(&"ñ".repeat(shown_from - 1)), None);
    }
}

/// Lo que dice la definición es lo que se hace: el día que una pida el Intro, se pulsa.
#[test]
fn lo_que_diga_la_definicion_llega_a_quien_pregunta() {
    let codex = include_str!("../../agents/codex.toml");
    for (written, mode) in [("send", CommentMode::Send), ("off", CommentMode::Off)] {
        let text = codex.replace("deliver = \"paste\"", &format!("deliver = \"{written}\""));
        let agent = PtyAgent::new(&text).unwrap();
        assert_eq!(agent.capabilities().review_comments, mode);
    }
}

/// Una máquina con esos programas en su `PATH`, y lo que contesta cada uno. Apunta a
/// quién se le ha preguntado.
struct List<'a> {
    programs: &'a [(&'a str, Option<&'a str>)],
    asked: RefCell<Vec<PathBuf>>,
}

/// La carpeta en la que están.
const FOLDER: &str = "carpeta";

impl Machine for List<'_> {
    fn find(&self, program: &Path) -> Option<PathBuf> {
        let mut all = self.programs.iter();
        all.find(|(name, _)| Path::new(name) == program)
            .map(|_| Path::new(FOLDER).join(program))
    }

    fn ask_version(&self, program: &Path) -> Option<String> {
        self.asked.borrow_mut().push(program.to_owned());
        let mut all = self.programs.iter();
        let (_, said) = all.find(|(name, _)| Path::new(FOLDER).join(name) == program)?;
        said.map(str::to_owned)
    }
}

/// Lo que da `detect`, y a cuántos programas se les ha preguntado la versión.
fn detect(
    id: &str,
    programs: &[(&str, Option<&str>)],
    chosen: Option<&str>,
) -> (Result<Installation, DetectError>, usize) {
    let machine = List {
        programs,
        asked: RefCell::default(),
    };
    let agent: Box<dyn AgentAdapter> = Box::new(agent(id));
    let found = agent.detect(&machine, chosen.map(Path::new));
    (found, machine.asked.into_inner().len())
}

/// El nombre de un ejecutable en este sistema.
fn exe(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

#[test]
fn cada_uno_dice_su_version_a_su_manera() {
    let supported = |a, b, c| VersionCheck::Supported(AgentVersion::new(a, b, c));
    let older = |a, b, c| VersionCheck::Older(AgentVersion::new(a, b, c));
    let cases = [
        ("claude", "2.1.346 (Claude Code)\n", supported(2, 1, 346)),
        ("claude", "2.1.295 (Claude Code)", supported(2, 1, 295)),
        ("claude", "2.1.294 (Claude Code)\n", older(2, 1, 294)),
        ("claude", "2.1.346\n", VersionCheck::Unreadable),
        ("codex", "codex-cli 0.180.0\n", supported(0, 180, 0)),
        ("codex", "codex-cli 0.163.0-alpha.1\n", supported(0, 163, 0)),
        ("codex", "codex-cli 0.162.1\r\n", older(0, 162, 1)),
        ("codex", "codex-cli\n", VersionCheck::Unreadable),
        ("codex", "2.1.346 (Claude Code)\n", VersionCheck::Unreadable),
        ("opencode", "opencode v2.6.7\n", supported(2, 6, 7)),
        ("opencode", "opencode v2.0.32\n", older(2, 0, 32)),
        ("opencode", "opencode 2.6.7\n", VersionCheck::Unreadable),
        // Un aviso delante no la tapa.
        (
            "opencode",
            "aviso: 1.2.3\n\n  opencode v2.6.7  \nadiós\n",
            supported(2, 6, 7),
        ),
        ("codex", "", VersionCheck::Unreadable),
        ("codex", "codex-cli 0.180", VersionCheck::Unreadable),
        (
            "codex",
            "codex-cli 99999999999.0.0",
            VersionCheck::Unreadable,
        ),
    ];
    for (program, said, version) in cases {
        let id = if program == "claude" {
            "claude-code"
        } else {
            program
        };
        let name = exe(program);
        // Con cualquier versión se puede lanzar.
        let expected = Installation {
            program: Path::new(FOLDER).join(&name),
            version,
        };
        let found = detect(id, &[(&name, Some(said))], None);
        assert_eq!(found, (Ok(expected), 1), "{said:?}");
    }
    let name = exe("codex");
    let (found, _) = detect("codex", &[(&name, None)], None);
    assert_eq!(found.unwrap().version, VersionCheck::NoAnswer);
}

/// Lo que no es un ejecutable se dice, y no se le pregunta nada.
#[test]
fn un_archivo_de_ordenes_no_se_lanza() {
    let said = Some("codex-cli 0.180.0\n");
    let needs = |found: &str| {
        let found = Path::new(FOLDER).join(found);
        Err(DetectError::NeedsExecutable { found })
    };
    // Elegidos por el usuario, en todos los sistemas.
    for name in ["codex.cmd", "Mi Codex.BAT"] {
        assert_eq!(
            detect("codex", &[(name, said)], Some(name)),
            (needs(name), 0)
        );
    }
    let detected = |programs: &[&str], chosen| {
        let programs: Vec<_> = programs.iter().map(|&name| (name, said)).collect();
        detect("codex", &programs, chosen)
    };
    let missing = Err(DetectError::NotInstalled);
    if !cfg!(windows) {
        // Ahí el programa se llama como se llama, y lo que lleve `.cmd` es de otro.
        assert_eq!(detected(&["codex.cmd", "codex.exe"], None), (missing, 0));
        return;
    }
    // Lo que deja npm en una carpeta. El guion sin extensión es para Git Bash.
    let npm = ["codex", "codex.cmd", "codex.ps1"];
    assert_eq!(detected(&npm, None), (needs("codex.cmd"), 0));
    assert_eq!(detected(&npm, Some("codex")), (needs("codex.cmd"), 0));
    assert_eq!(detected(&npm, Some("codex.ps1")), (needs("codex.ps1"), 0));
    assert_eq!(detected(&["codex.bat"], None), (needs("codex.bat"), 0));
    assert_eq!(detected(&["codex"], None), (needs("codex"), 0));
    assert_eq!(detected(&["codex.ps1"], None), (missing, 0));
    // Con el ejecutable en otra carpeta, se usa él.
    let (found, asked) = detected(&["codex.cmd", "codex.exe"], None);
    let program = Path::new(FOLDER).join("codex.exe");
    assert_eq!((found.unwrap().program, asked), (program, 1));
}

#[test]
fn el_que_elige_el_usuario_se_mira_solo_el() {
    let said = Some("opencode v2.6.7\n");
    let (name, other) = (exe("opencode"), exe("mío 2.0"));
    let programs = [(name.as_str(), None), (&other, said)];
    // Escrito con su extensión o sin ella.
    for chosen in [other.as_str(), "mío 2.0"] {
        let (found, asked) = detect("opencode", &programs, Some(chosen));
        let expected = Installation {
            program: Path::new(FOLDER).join(&other),
            version: VersionCheck::Supported(AgentVersion::new(2, 6, 7)),
        };
        assert_eq!((found, asked), (Ok(expected), 1));
    }
    if cfg!(windows) {
        let (found, asked) = detect(
            "opencode",
            &[("Mío.EXE", said), ("Mío.EXE.exe", said)],
            Some("Mío.EXE"),
        );
        let program = Path::new(FOLDER).join("Mío.EXE");
        assert_eq!((found.unwrap().program, asked), (program, 1));
    }
    let (found, asked) = detect("opencode", &programs, Some("otro"));
    let program = "otro".into();
    let expected = Err(DetectError::ChosenNotFound { program });
    assert_eq!((found, asked), (expected, 0));
    let missing = Err(DetectError::NotInstalled);
    assert_eq!(detect("codex", &programs, None), (missing, 0));
}

/// Los bits al azar de los tests, y el identificador que sale de ellos: un UUID de los
/// que son al azar, que llevan un 4 y un 8, 9, a o b en su sitio.
const RANDOM: u128 = 0x0123_4567_89ab_cdef_0123_4567_89ab_cdef;
const UUID: &str = "01234567-89ab-4def-8123-456789abcdef";

/// Una carpeta que un agente podría leer como otra cosa.
const CWD: &str = "--dangerously-skip-permissions";

fn plan(id: &str, start: Start<'_>, extra: &[OsString]) -> TerminalPlan {
    plan_with(id, VersionCheck::NoAnswer, start, extra)
}

fn plan_with(
    id: &str,
    version: VersionCheck,
    start: Start<'_>,
    extra: &[OsString],
) -> TerminalPlan {
    let installation = Installation {
        program: "carpeta/programa".into(),
        version,
    };
    let LaunchPlan::Terminal(plan) = agent(id).plan(&PlanRequest {
        installation: &installation,
        cwd: Path::new(CWD),
        start,
        env: &EnvVars::default(),
        extra_args: extra,
        random: RANDOM,
    });
    plan
}

/// Cómo puede estar la sesión que se abre, sin contar las que se sabe que no llegaron a
/// trabajar.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Case {
    New,
    /// En su propio worktree.
    Own,
    /// En una carpeta de más gente, sabiendo su conversación.
    Shared,
    /// Lo mismo, sin saberla.
    SharedUnknown,
}

/// Los argumentos de cada caso, enteros: aquí se ve todo lo que Termigod le dice a un
/// agente. Lo que se añada tiene que salir aquí, y **ninguno puede tocar sus permisos**.
#[test]
fn que_se_lanza_en_cada_caso() {
    use Case::{New, Own, Shared, SharedUnknown};
    let kept = ConversationId::new("ses_vieja").unwrap();
    let new = &["--session-id", UUID][..];
    let (yes, no) = (Opening::Resumed, Opening::NotResumed);
    let table = [
        ("claude-code", New, new, Opening::New, Some(UUID)),
        ("claude-code", Own, &["--continue"], yes, Some("ses_vieja")),
        (
            "claude-code",
            Shared,
            &["--resume", "ses_vieja"],
            yes,
            Some("ses_vieja"),
        ),
        ("claude-code", SharedUnknown, new, no, Some(UUID)),
        ("codex", New, &["--no-daemon"], Opening::New, None),
        (
            "codex",
            Own,
            &["resume", "--no-daemon", "--last"],
            yes,
            Some("ses_vieja"),
        ),
        ("codex", Shared, &["--no-daemon"], no, None),
        ("codex", SharedUnknown, &["--no-daemon"], no, None),
        ("opencode", New, &["--standalone"], Opening::New, None),
        (
            "opencode",
            Own,
            &["--standalone", "--continue"],
            yes,
            Some("ses_vieja"),
        ),
        ("opencode", Shared, &["--standalone"], no, None),
        ("opencode", SharedUnknown, &["--standalone"], no, None),
    ];
    // Lo que ponga el usuario va detrás, entero y sin mirarlo, también si cambia los
    // permisos: es suyo.
    let extra = [
        "--dangerously-skip-permissions",
        "dos palabras",
        "",
        "\"&%PATH%",
    ]
    .map(OsString::from);
    for (id, case, args, opening, conversation) in table {
        let previous = |worked| Previous {
            conversation: (case != SharedUnknown).then_some(&kept),
            own_folder: case == Own,
            worked,
        };
        // No saber si trabajó cuenta como que sí.
        let starts = match case {
            New => vec![Start::New],
            _ => [Some(true), None]
                .map(|worked| Start::Resume(previous(worked)))
                .into(),
        };
        for start in starts {
            let (bare, with_extra) = (plan(id, start, &[]), plan(id, start, &extra));
            assert_eq!(bare.args, args, "{id}, {case:?}");
            assert_eq!(with_extra.args[..args.len()], bare.args);
            assert_eq!(with_extra.args[args.len()..], extra);
            assert_eq!(bare.opening, opening, "{id}, {case:?}");
            let known = bare.conversation.as_ref().map(ConversationId::as_str);
            assert_eq!(known, conversation, "{id}, {case:?}");
        }
        // Si se sabe que no llegó a trabajar, no hay nada que reanudar ni que contar.
        let start = match case {
            New => Start::New,
            _ => Start::Resume(previous(Some(false))),
        };
        assert_eq!(plan(id, start, &extra), plan(id, Start::New, &extra));
    }
}

/// Las versiones de antes de que hubiera un servidor compartido no entienden cómo se les
/// pide que no lo usen: un Codex anterior a la 0.156.0 acaba con un error nada más empezar.
#[test]
fn a_una_version_vieja_no_se_le_da_lo_que_no_entiende() {
    let own = Start::Resume(Previous {
        conversation: None,
        own_folder: true,
        worked: Some(true),
    });
    let none: &[&str] = &[];
    for (id, version, new, resumed) in [
        ("codex", (0, 152, 0), none, &["resume", "--last"][..]),
        ("codex", (0, 155, 9), none, &["resume", "--last"]),
        (
            "codex",
            (0, 156, 0),
            &["--no-daemon"],
            &["resume", "--no-daemon", "--last"],
        ),
        ("opencode", (1, 18, 25), none, &["--continue"]),
        (
            "opencode",
            (2, 0, 0),
            &["--standalone"],
            &["--standalone", "--continue"],
        ),
    ] {
        let (a, b, c) = version;
        let version = VersionCheck::Older(AgentVersion::new(a, b, c));
        let args = |start| plan_with(id, version, start, &[]).args;
        assert_eq!(args(Start::New), new, "{id} {version:?}");
        assert_eq!(args(own), resumed, "{id} {version:?}");
    }
}

/// En su worktree, la última de ahí es la suya aunque no se sepa cuál es.
#[test]
fn en_su_worktree_no_hace_falta_saber_la_conversacion() {
    for id in IDS {
        let start = Start::Resume(Previous {
            conversation: None,
            own_folder: true,
            worked: Some(true),
        });
        let plan = plan(id, start, &[]);
        assert_eq!((plan.opening, plan.conversation), (Opening::Resumed, None));
    }
}

/// La carpeta es la del proceso, y no un argumento: por mucho que empiece por un guion,
/// el agente no la lee.
#[test]
fn la_carpeta_no_es_un_argumento() {
    for id in IDS {
        let plan = plan(id, Start::New, &[]);
        assert_eq!(plan.cwd, Path::new(CWD));
        assert_eq!(plan.program, Path::new("carpeta/programa"));
        assert!(!plan.args.iter().any(|arg| arg == CWD), "{id}");
    }
}

#[test]
fn se_quitan_las_variables_del_agente_y_no_las_del_usuario() {
    let users = [
        "PATH",
        "AGENT",
        "ANTHROPIC_API_KEY",
        "CLAUDE_CODE_DISABLE_TERMINAL_TITLE",
        "CLAUDE_CONFIG_DIR",
        "CODEX_HOME",
        "CODEX_SANDBOX",
        "DISABLE_AUTOUPDATER",
        "OPENCODE_CONFIG",
        "OPENCODE_DISABLE_AUTOUPDATE",
    ];
    let claude = [
        "AI_AGENT",
        "CLAUDECODE",
        "CLAUDE_CODE_BRIDGE_SESSION_ID",
        "CLAUDE_CODE_CHILD_SESSION",
        "CLAUDE_CODE_ENTRYPOINT",
        "CLAUDE_CODE_MESSAGING_SOCKET",
        "CLAUDE_CODE_MESSAGING_TOKEN",
        "CLAUDE_CODE_SESSION_ID",
        "CLAUDE_EFFORT",
        "CLAUDE_JOB_DIR",
        "CLAUDE_PID",
    ];
    let codex = [
        "CODEX_APPLY_PATCH_PRESERVE_LINE_ENDINGS",
        "CODEX_CI",
        "CODEX_PERMISSION_PROFILE",
        "CODEX_SESSION_ID",
        "CODEX_SHELL",
        "CODEX_THREAD_ID",
        "CODEX_TOOL_CALL_ID",
        "CODEX_TUI_RECORD_SESSION",
        "CODEX_TUI_SESSION_LOG_PATH",
        "CODEX_VERSION",
    ];
    let opencode = [
        "AI_AGENT",
        "OPENCODE",
        "OPENCODE_SESSION_ID",
        "OPENCODE_TERMINAL",
    ];
    for (id, own) in [
        ("claude-code", &claude[..]),
        ("codex", &codex),
        ("opencode", &opencode),
    ] {
        let vars = users
            .iter()
            .chain(own)
            .map(|name| (name.into(), "x".into()));
        let changes = plan(id, Start::New, &[]).env;
        let left = changes.apply(&EnvVars::new(vars.collect())).into_vec();
        let left: Vec<_> = left.into_iter().map(|(name, _)| name).collect();
        assert_eq!(left, users, "{id}");
        // No se pone ninguna: que el agente se actualice o no es cosa del usuario.
        assert_eq!(changes.set, EnvVars::default(), "{id}");
    }
}

#[test]
fn se_sale_con_dos_ctrl_c_y_se_cierra_el_arbol() {
    for id in IDS {
        let plan = plan(id, Start::New, &[]);
        assert_eq!(plan.on_close, ClosePolicy::KillTree);
        assert_eq!(plan.exit.deadline, Duration::from_secs(3));
        let [
            ExitStep::Press(one),
            ExitStep::Wait(wait),
            ExitStep::Press(two),
        ] = &plan.exit.steps[..]
        else {
            panic!("{:?}", plan.exit.steps);
        };
        assert_eq!(*wait, Duration::from_millis(400));
        assert_eq!(one, two);
        assert_eq!((one.key, one.mods), (Key::Char('c'), Modifiers::CTRL));
        assert_eq!((one.action, &one.text), (KeyAction::Press, &None));
    }
}
