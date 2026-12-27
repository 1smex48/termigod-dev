//! El entorno: el que da quien arranca el núcleo, y el que ve cada programa.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use tg_agent::EnvVars;

type Vars = Vec<(OsString, OsString)>;

/// Las variables que recibe el núcleo, **sin las que hablan del sitio desde el que se
/// abrió la app**: otro terminal, o un agente. Con ellas se busca todo y se lanza todo,
/// los shells y los agentes.
///
/// En Windows los nombres no distinguen mayúsculas, y de una repetida vale la última, como
/// en `tg-pty`.
pub(crate) struct Env(Vars);

/// Lo que dejó puesto el terminal desde el que se abrió la app, si se abrió desde
/// uno. Hablan de aquel, y hay programas que cambian lo que hacen según cuál sea. Las dos
/// de OSC 7577 son con las que un programa le dice cómo se le reanuda.
const FROM_OTHER_TERMINALS: [&str; 7] = [
    "OSC7577_TOKEN",
    "PROGRAM_RESUME_TOKEN",
    "TERM_PROGRAM",
    "TERM_PROGRAM_VERSION",
    "VTE_VERSION",
    "WT_PROFILE_ID",
    "WT_SESSION",
];

/// Lo que un agente les deja a los programas que lanza, y con lo que otro creería que está
/// dentro de él. Son las de las tres definiciones de `tg-agent-pty`, juntas: cada una quita
/// solo las suyas, y un test compara las dos listas. Se quitan siempre, porque el usuario no
/// las pone.
const FROM_AGENTS: [&str; 24] = [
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
    "OPENCODE",
    "OPENCODE_SESSION_ID",
    "OPENCODE_TERMINAL",
];

/// Con cuál de esas se sabe que la app se abrió desde un agente (nota 0015, paquete P35,
/// punto 7).
const INSIDE_AN_AGENT: [&str; 3] = [INSIDE_CLAUDE_CODE, "CODEX_CI", "OPENCODE"];
const INSIDE_CLAUDE_CODE: &str = "CLAUDECODE";

/// Lo que ponen los agentes y no lleva el nombre de ninguno, con el valor que le dan. Solo
/// se quita si la app se abrió desde uno y vale justo eso: con otro valor la ha puesto el
/// usuario. Con ellas, una sesión saldría sin colores y un `git commit` sin mensaje fallaría.
///
/// De las que van sin valor no se ha leído cuál es, y se quitan valgan lo que valgan.
/// `LANG` y las `LC_…` que pone Codex se quedan: con ellas se entienden las tildes.
const SHARED_BY_AGENTS: [(&str, &[&str]); 11] = [
    ("CARGO_TERM_PROGRESS_WHEN", &[]),
    ("DEBIAN_FRONTEND", &[]),
    ("GH_PAGER", &["cat"]),
    ("GIT_EDITOR", &["false", "true"]),
    ("GIT_PAGER", &["cat"]),
    ("GIT_SEQUENCE_EDITOR", &["false"]),
    ("GIT_TERMINAL_PROMPT", &["0"]),
    ("NO_COLOR", &["1"]),
    ("PAGER", &["cat"]),
    ("PIP_NO_INPUT", &[]),
    ("PIP_PROGRESS_BAR", &[]),
];

/// Lo mismo, de Claude Code y de su app de escritorio, y se quita solo si la app se abrió
/// desde él. Con `NoDefaultCurrentDirectoryInExePath`, `cmd` no encuentra los programas de la
/// carpeta en la que está; las dos de OAuth cambian de dónde se inicia sesión.
///
/// Otras se quedan, porque pueden ser ajustes del usuario y heredarlas no estropea nada:
/// `API_TIMEOUT_MS`, `DISABLE_AUTOUPDATER`, `NODE_USE_SYSTEM_CA` y las `ANTHROPIC_…`.
const SHARED_BY_CLAUDE: [(&str, &[&str]); 5] = [
    ("MCP_CONNECTION_NONBLOCKING", &[]),
    ("MCP_SERVER_CONNECTION_BATCH_SIZE", &[]),
    ("NoDefaultCurrentDirectoryInExePath", &["1"]),
    ("USE_LOCAL_OAUTH", &[]),
    ("USE_STAGING_OAUTH", &[]),
];

/// Cómo empiezan las que la app de escritorio de Claude les pone a sus sesiones, que son
/// muchas y no están escritas en ningún sitio: con una de ellas, la sesión saldría «sin
/// estado». Son los de `agent-smoke`. Como también pueden ser ajustes del usuario, solo se
/// quitan si la app se abrió desde Claude Code.
const CLAUDE_PREFIXES: [&str; 3] = ["CLAUDE_AGENT_", "CLAUDE_CODE_", "CLAUDE_PREVIEW_"];

/// Menos estas, que dicen con qué proveedor entra el usuario: sin ellas el agente le
/// pediría iniciar sesión.
const CLAUDE_PROVIDERS: &str = "CLAUDE_CODE_USE_";

impl Env {
    pub(crate) fn new(all: Vars) -> Self {
        let is_inside = |names: &[&str]| names.iter().any(|name| find(&all, name).is_some());
        let (in_claude, in_agent) = (
            is_inside(&[INSIDE_CLAUDE_CODE]),
            is_inside(&INSIDE_AN_AGENT),
        );
        let is_foreign = |key: &OsStr, value: &OsStr| {
            let mut always = FROM_OTHER_TERMINALS.iter().chain(&FROM_AGENTS);
            let is_shared = |theirs: &[(&str, &[&str])]| {
                theirs.iter().any(|(name, values)| {
                    let is_theirs = values.is_empty() || values.iter().any(|&one| one == value);
                    is_same(key, name) && is_theirs
                })
            };
            let is_claudes = CLAUDE_PREFIXES.iter().any(|start| starts_with(key, start))
                && !starts_with(key, CLAUDE_PROVIDERS)
                || is_shared(&SHARED_BY_CLAUDE);
            always.any(|name| is_same(key, name))
                || in_claude && is_claudes
                || in_agent && is_shared(&SHARED_BY_AGENTS)
        };
        let kept = all.iter().filter(|(key, value)| !is_foreign(key, value));
        Self(kept.cloned().collect())
    }

    /// El valor de una variable, si está y no está vacía.
    pub(crate) fn get(&self, name: &str) -> Option<&OsStr> {
        find(&self.0, name)
    }

    /// Todas, para quien busca y lanza los agentes.
    pub(crate) fn vars(&self) -> EnvVars {
        EnvVars::new(self.0.clone())
    }

    /// Las carpetas del `PATH`. Las que no son una ruta completa no cuentan: la
    /// actual puede ser la de un repositorio ajeno.
    pub(crate) fn path(&self) -> Vec<PathBuf> {
        tg_pty::path_folders(self.get("PATH").unwrap_or_default())
    }

    /// La carpeta del usuario.
    pub(crate) fn home(&self) -> Option<PathBuf> {
        let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        self.get(name).map(PathBuf::from)
    }

    /// El entorno de un shell.
    pub(crate) fn for_program(&self) -> Vars {
        in_our_terminal(self.0.clone())
    }
}

/// Ese entorno, para un programa que corre en uno de nuestros terminales.
pub(crate) fn in_our_terminal(vars: Vars) -> Vars {
    // Una app abierta desde el Finder o desde un escritorio puede no tener
    // idioma, y entonces los shells no entienden las tildes.
    let locale = if ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .any(|name| find(&vars, name).is_some())
    {
        None
    } else if cfg!(target_os = "macos") {
        Some(("LC_CTYPE", "UTF-8"))
    } else if cfg!(unix) {
        Some(("LANG", "C.UTF-8"))
    } else {
        None
    };
    let ours = [("TERM", "xterm-256color"), ("COLORTERM", "truecolor")];
    let ours: Vec<_> = ours.into_iter().chain(locale).collect();
    let is_replaced = |key: &OsStr| ours.iter().any(|(name, _)| is_same(key, name));
    let kept = vars.into_iter().filter(|(key, _)| !is_replaced(key));
    let ours = ours
        .iter()
        .map(|&(name, value)| (name.into(), value.into()));
    kept.chain(ours).collect()
}

/// El valor de una variable, si está y no está vacía.
fn find<'a>(vars: &'a Vars, name: &str) -> Option<&'a OsStr> {
    let mut found = vars.iter().rev();
    let value = found.find_map(|(key, value)| is_same(key, name).then_some(value))?;
    (!value.is_empty()).then_some(value)
}

fn is_same(key: &OsStr, name: &str) -> bool {
    if cfg!(windows) {
        key.eq_ignore_ascii_case(name)
    } else {
        key == name
    }
}

fn starts_with(key: &OsStr, start: &str) -> bool {
    let key = key.as_encoded_bytes().get(..start.len());
    key.is_some_and(|key| {
        if cfg!(windows) {
            key.eq_ignore_ascii_case(start.as_bytes())
        } else {
            key == start.as_bytes()
        }
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use tg_agent::{AgentAdapter, Installation, LaunchPlan, PlanRequest, Start, VersionCheck};

    use super::*;

    fn env(all: &[(&str, &str)]) -> Env {
        Env::new(all.iter().map(|(k, v)| (k.into(), v.into())).collect())
    }

    #[test]
    fn de_una_repetida_vale_la_ultima_y_vacia_no_vale() {
        let env = env(&[("A", "1"), ("A", "2"), ("B", ""), ("a", "3")]);
        let expected = if cfg!(windows) { "3" } else { "2" };
        assert_eq!(env.get("A"), Some(OsStr::new(expected)));
        assert_eq!(env.get("B"), None);
        assert_eq!(env.get("C"), None);
    }

    #[test]
    fn del_path_solo_valen_las_rutas_completas() {
        let (separator, folder) = if cfg!(windows) {
            (";", r"C:\uno")
        } else {
            (":", "/uno")
        };
        let path = [folder, "", ".", "dos"].join(separator);
        assert_eq!(env(&[("PATH", &path)]).path(), [PathBuf::from(folder)]);
        assert!(env(&[]).path().is_empty());
    }

    #[test]
    fn un_programa_ve_nuestro_terminal_y_no_el_de_fuera() {
        let given = [
            ("TERM", "dumb"),
            ("TERM_PROGRAM", "otro"),
            ("WT_SESSION", "x"),
            ("CLAVE", "valor"),
            ("LANG", "es_ES.UTF-8"),
        ];
        let expected = [
            ("CLAVE", "valor"),
            ("LANG", "es_ES.UTF-8"),
            ("TERM", "xterm-256color"),
            ("COLORTERM", "truecolor"),
        ];
        let pairs = |all: &[(&str, &str)]| env(all).0;
        assert_eq!(env(&given).for_program(), pairs(&expected));
        // Sin idioma, se le pone uno que entienda UTF-8. En Windows no hay.
        let mut expected = vec![("TERM", "xterm-256color"), ("COLORTERM", "truecolor")];
        if cfg!(target_os = "macos") {
            expected.push(("LC_CTYPE", "UTF-8"));
        } else if cfg!(unix) {
            expected.push(("LANG", "C.UTF-8"));
        }
        assert_eq!(env(&[]).for_program(), pairs(&expected));
    }

    /// Lo que queda de esas variables, por su nombre.
    fn names(all: &[(&str, &str)]) -> Vec<String> {
        let kept = env(all).0.into_iter();
        kept.map(|(name, _)| name.into_string().unwrap()).collect()
    }

    /// Cada definición quita solo las de su agente. Si una cambia, aquí hay que cambiarla.
    #[test]
    fn se_quitan_las_de_todos_los_agentes_que_se_conocen() {
        let installation = Installation {
            program: "x".into(),
            version: VersionCheck::NoAnswer,
        };
        let mut known = BTreeSet::new();
        for agent in tg_agent_pty::agents().unwrap() {
            let LaunchPlan::Terminal(plan) = agent.plan(&PlanRequest {
                installation: &installation,
                cwd: Path::new("x"),
                start: Start::New,
                env: &EnvVars::default(),
                extra_args: &[],
                random: 0,
            });
            known.extend(plan.env.unset);
        }
        assert_eq!(known, FROM_AGENTS.iter().map(OsString::from).collect());
    }

    /// Abierta desde un escritorio, o desde un terminal corriente, lo que haya puesto el
    /// usuario se queda, aunque valga lo mismo que pondría un agente.
    #[test]
    fn sin_un_agente_alrededor_solo_se_quita_lo_que_nadie_pone_a_mano() {
        let kept = [
            ("NO_COLOR", "1"),
            ("PAGER", "cat"),
            ("DEBIAN_FRONTEND", "x"),
            ("CLAUDE_CODE_DISABLE_TERMINAL_TITLE", "1"),
            ("CLAUDE_CONFIG_DIR", "x"),
            ("ANTHROPIC_API_KEY", "x"),
            ("AGENT", "1"),
        ];
        let gone = [
            ("WT_SESSION", "x"),
            ("OSC7577_TOKEN", "x"),
            ("PROGRAM_RESUME_TOKEN", "x"),
            ("CLAUDE_CODE_SESSION_ID", "x"),
            ("CODEX_THREAD_ID", "x"),
            ("OPENCODE_TERMINAL", "x"),
        ];
        let all = [&kept[..], &gone].concat();
        assert_eq!(names(&all), kept.map(|(name, _)| name));
    }

    /// Se queda lo que puede ser un ajuste del usuario y no estropea nada.
    #[test]
    fn abierta_desde_un_agente_se_quita_lo_que_se_sabe_que_pone_el() {
        let kept = [
            ("PATH", "x"),
            // Con otro valor las ha puesto el usuario.
            ("PAGER", "less"),
            ("GIT_EDITOR", "vim"),
            ("LANG", "C.UTF-8"),
            ("CLAUDE_CONFIG_DIR", "x"),
            ("CLAUDE_CODE_USE_BEDROCK", "1"),
            ("ANTHROPIC_BASE_URL", "x"),
            ("API_TIMEOUT_MS", "1"),
            ("DISABLE_AUTOUPDATER", "1"),
            ("MCP_TIMEOUT", "1"),
            ("NODE_USE_SYSTEM_CA", "1"),
        ];
        let gone = [
            ("NO_COLOR", "1"),
            ("GIT_PAGER", "cat"),
            ("GH_PAGER", "cat"),
            ("GIT_SEQUENCE_EDITOR", "false"),
            ("GIT_TERMINAL_PROMPT", "0"),
            ("DEBIAN_FRONTEND", "lo que sea"),
            ("CARGO_TERM_PROGRESS_WHEN", "lo que sea"),
            ("PIP_NO_INPUT", "lo que sea"),
            ("PIP_PROGRESS_BAR", "lo que sea"),
        ];
        let from_claude = [
            ("CLAUDE_CODE_DISABLE_TERMINAL_TITLE", "1"),
            ("CLAUDE_AGENT_SDK_VERSION", "1"),
            ("CLAUDE_PREVIEW_X", "1"),
            ("MCP_CONNECTION_NONBLOCKING", "lo que sea"),
            ("MCP_SERVER_CONNECTION_BATCH_SIZE", "lo que sea"),
            ("NoDefaultCurrentDirectoryInExePath", "1"),
            ("USE_LOCAL_OAUTH", ""),
            ("USE_STAGING_OAUTH", "1"),
        ];
        let left = |inside: &str| {
            let all = [&kept[..], &gone, &from_claude, &[(inside, "1")]].concat();
            names(&all)
        };
        let mine = kept.map(|(name, _)| name).to_vec();
        assert_eq!(left("CLAUDECODE"), mine);
        // Las de Claude Code, si la app no se abrió desde él, son del usuario.
        let both = [mine, from_claude.map(|(name, _)| name).to_vec()].concat();
        for other in ["CODEX_CI", "OPENCODE"] {
            assert_eq!(left(other), both, "{other}");
        }
        // Los dos valores que se conocen de esta.
        for value in ["true", "false"] {
            let left = names(&[("GIT_EDITOR", value), ("CODEX_CI", "1")]);
            assert_eq!(left, Vec::<String>::new(), "{value}");
        }
        // Vacía es como si no estuviera.
        assert_eq!(names(&[("CODEX_CI", ""), ("NO_COLOR", "1")]), ["NO_COLOR"]);
    }

    #[test]
    fn los_nombres_se_comparan_como_en_cada_sistema() {
        let left = names(&[
            ("claudecode", "1"),
            ("claude_code_x", "1"),
            ("no_color", "1"),
        ]);
        assert_eq!(left.is_empty(), cfg!(windows), "{left:?}");
    }

    /// Un agente recibe el suyo ya cambiado por su definición, y le falta solo el terminal.
    #[test]
    fn a_un_agente_se_le_dice_en_que_terminal_esta() {
        let given = env(&[("TERM", "dumb"), ("LANG", "x"), ("CLAVE", "valor")]);
        let expected = [
            ("LANG", "x"),
            ("CLAVE", "valor"),
            ("TERM", "xterm-256color"),
            ("COLORTERM", "truecolor"),
        ];
        assert_eq!(given.vars().into_vec(), given.0);
        assert_eq!(in_our_terminal(given.vars().into_vec()), env(&expected).0);
    }
}
