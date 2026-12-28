//! Encontrar un agente y preparar cómo se lanza.
//!
//! Qué programa es y con qué argumentos lo dicen las definiciones de `tg-agent-pty`, que
//! son las que usa la app: así se prueba lo mismo. De él solo se miran el ejecutable y su
//! versión. Nada de su configuración se lee ni se cambia, y de las variables de entorno
//! solo se tocan las que dicen [`for_agent`], su definición y [`NO_UPDATE_VARS`]. Sin ninguna
//! cuenta es al revés: solo le llegan las que dice [`EmptyHome`].

use std::env;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use tg_agent::{
    AgentAdapter, EnvChanges, EnvVars, Installation, LaunchPlan, PlanRequest, Start, TerminalPlan,
    VersionCheck,
};
use tg_agent_pty::{LocalMachine, PtyAgent, agents};

use crate::home::EmptyHome;

/// Variables con las que un agente dice a lo que lanza que está dentro de él. Las
/// demás suyas empiezan por uno de [`AGENT_PREFIXES`].
const AGENT_VARS: [&str; 4] = ["CLAUDECODE", "AI_AGENT", "CLAUDE_PID", "CLAUDE_EFFORT"];
const AGENT_PREFIXES: [&str; 3] = ["CLAUDE_CODE_", "CLAUDE_AGENT_", "CLAUDE_PREVIEW_"];

/// Las que dejó puestas el terminal desde el que se lanza esto: hablan de aquel, y no
/// del que se prueba. Son las que quita también `tg-core`, y las dos de OSC 7577, con las
/// que un agente le diría a aquel cómo se le reanuda (nota 0015).
const TERMINAL_VARS: [&str; 9] = [
    "TERM",
    "COLORTERM",
    "TERM_PROGRAM",
    "TERM_PROGRAM_VERSION",
    "VTE_VERSION",
    "WT_PROFILE_ID",
    "WT_SESSION",
    "OSC7577_TOKEN",
    "PROGRAM_RESUME_TOKEN",
];

/// Para que no se actualice al probarlo, Claude Code y opencode. La app no las pone: eso
/// es cosa del usuario (nota 0015, «paquete P35», punto 3).
const NO_UPDATE_VARS: [&str; 2] = ["DISABLE_AUTOUPDATER", "OPENCODE_DISABLE_AUTOUPDATE"];

/// Lo mismo para Codex, que lo mira en su configuración. Vale solo para ese arranque, y le
/// quita también su diálogo de actualización.
const NO_UPDATE_ARGS: (&str, [&str; 2]) = ("codex", ["-c", "check_for_update_on_startup=false"]);

/// Lo que se pone además al lanzarlo sin ninguna cuenta, para que no mande datos de uso. Claude
/// Code lo mira en el entorno (https://code.claude.com/docs/en/env-vars.md) y Codex, en su
/// configuración (https://developers.openai.com/codex/config-reference). opencode no manda
/// ninguno si no se le dice adónde, con `OTEL_EXPORTER_OTLP_ENDPOINT`, que no le llega
/// (`packages/util/src/observability.ts`, etiqueta `v2.6.7`).
const NO_USAGE_VAR: &str = "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC";
const NO_USAGE_ARGS: [&str; 2] = ["-c", "analytics.enabled=false"];

/// Un entorno: los nombres y sus valores.
pub type Vars = Vec<(OsString, OsString)>;

/// Qué se conoce de las pantallas de un agente, para ver en ellas dónde está.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screens {
    /// Todas: es Claude Code ([`look`](crate::screen::look)).
    Known,
    /// Ninguna. Solo se sabe lo que cuente.
    Unknown,
    /// La primera, sin cuenta ([`first_look`](crate::screen::first_look)).
    First,
}

/// Un agente instalado, listo para lanzarlo.
pub struct Agent {
    adapter: PtyAgent,
    machine: LocalMachine,
    installation: Installation,
    /// El entorno, sin los cambios de su definición.
    env: EnvVars,
    /// La carpeta en la que se lanza.
    cwd: PathBuf,
    /// Si se lanza sin ninguna cuenta.
    without_account: bool,
}

/// Los nombres con los que se pide cada agente, el primero el de serie.
pub fn names() -> Result<Vec<String>, String> {
    let agents = agents().map_err(|error| error.to_string())?;
    let name = |agent: &PtyAgent| agent.descriptor().id.as_str().to_owned();
    Ok(agents.iter().map(name).collect())
}

impl Agent {
    /// Busca en el `PATH` el agente `name`, que es de los de [`names`], y le pregunta la
    /// versión, sin abrirlo. El error es para enseñarlo, y no lleva la carpeta del usuario.
    pub fn find(name: &str, cwd: PathBuf, stop: &AtomicBool) -> Result<Self, String> {
        let env = for_agent(env::vars_os().collect());
        Self::find_with(name, cwd, env, false, stop)
    }

    /// Lo mismo, para lanzarlo sin ninguna cuenta, en la carpeta de trabajo de `home`.
    pub fn find_without_account(
        name: &str,
        home: &EmptyHome,
        stop: &AtomicBool,
    ) -> Result<Self, String> {
        let mut env = for_agent(home.env(env::vars_os().collect()));
        env.push((NO_USAGE_VAR.into(), "1".into()));
        Self::find_with(name, home.work(), env, true, stop)
    }

    fn find_with(
        name: &str,
        cwd: PathBuf,
        env: Vars,
        without_account: bool,
        stop: &AtomicBool,
    ) -> Result<Self, String> {
        let agents = agents().map_err(|error| error.to_string())?;
        let mut agents = agents.into_iter();
        let adapter = agents.find(|agent| agent.descriptor().id.as_str() == name);
        let adapter = adapter.ok_or("no se conoce ese agente")?;
        let no_update = EnvChanges {
            set: EnvVars::new(NO_UPDATE_VARS.map(|name| (name.into(), "1".into())).into()),
            unset: Vec::new(),
        };
        let env = no_update.apply(&EnvVars::new(env));
        // Uno que traiga el propio repositorio no cuenta, como en la app.
        let repositories = [root().to_owned(), cwd.clone()];
        let machine = LocalMachine::new(env.clone()).outside(&repositories);
        let failed = |problem: String| format!("{}: {problem}", adapter.descriptor().name);
        let found = adapter.detect(&machine, None);
        let installation = found.map_err(|error| failed(without_home(&error.to_string())))?;
        // Preguntar la versión puede tardar, y no se corta con el primer Ctrl+C.
        if stop.load(Ordering::SeqCst) {
            return Err(failed("parado con Ctrl+C".to_owned()));
        }
        Ok(Self {
            adapter,
            machine,
            installation,
            env,
            cwd,
            without_account,
        })
    }

    pub fn cwd(&self) -> &Path {
        &self.cwd
    }

    /// Qué se conoce de sus pantallas.
    pub fn screens(&self) -> Screens {
        if self.adapter.descriptor().id.as_str() == "claude-code" {
            Screens::Known
        } else if self.without_account {
            Screens::First
        } else {
            Screens::Unknown
        }
    }

    /// Lo que lanzaría la app, y además lo que evita que se actualice.
    pub fn plan(&self, start: Start<'_>) -> TerminalPlan {
        let (codex, args) = NO_UPDATE_ARGS;
        let is_codex = self.adapter.descriptor().id.as_str() == codex;
        let more: &[&str] = if self.without_account {
            &NO_USAGE_ARGS
        } else {
            &[]
        };
        let extra: Vec<_> = args.iter().chain(more).map(OsString::from).collect();
        let LaunchPlan::Terminal(plan) = self.adapter.plan(&PlanRequest {
            installation: &self.installation,
            cwd: &self.cwd,
            start,
            env: &self.env,
            extra_args: if is_codex { &extra } else { &[] },
            random: random(),
        });
        plan
    }

    /// El entorno entero con el que se lanza eso.
    pub fn env(&self, plan: &TerminalPlan) -> Vars {
        plan.env.apply(&self.env).into_vec()
    }

    /// Le vuelve a preguntar la versión, por si se ha actualizado solo, y da la de ahora si
    /// es otra.
    pub fn other_version(&self) -> Option<String> {
        let now = self.adapter.detect(&self.machine, None).ok();
        let now = now.map_or(VersionCheck::NoAnswer, |now| now.version);
        (now != self.installation.version).then(|| self.shown(now))
    }

    fn shown(&self, version: VersionCheck) -> String {
        match version {
            VersionCheck::Supported(version) => format!(" {version}"),
            VersionCheck::Older(version) => format!(
                " {version}, anterior a la {}: puede no contar su estado o no entender sus \
                 argumentos",
                self.adapter.descriptor().minimum_version
            ),
            // Lo que haya dicho lo ha escrito otro programa: no se repite.
            VersionCheck::Unreadable => ", que no dice una versión que se entienda".to_owned(),
            VersionCheck::NoAnswer => ", que no contesta a `--version`".to_owned(),
        }
    }
}

/// Su nombre y su versión.
impl fmt::Display for Agent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let version = self.shown(self.installation.version);
        write!(f, "{}{version}", self.adapter.descriptor().name)
    }
}

/// 128 bits al azar, para el identificador de una conversación nueva. Son los que usa la
/// biblioteca estándar para sus tablas, que los saca del sistema.
fn random() -> u128 {
    let half = || u128::from(RandomState::new().build_hasher().finish());
    (half() << 64) | half()
}

/// La raíz del repositorio.
pub fn root() -> &'static Path {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    // `crates/core/tg-testkit`.
    crate_dir.ancestors().nth(3).unwrap_or(crate_dir)
}

/// Ese texto con `~` donde diga la carpeta del usuario, para poder enseñarlo.
pub fn without_home(text: &str) -> String {
    let home = env::home_dir().unwrap_or_default();
    hide(text, &home.to_string_lossy())
}

/// En Windows y en macOS da igual cómo se escriban las mayúsculas, y en Windows también
/// con qué barras. Se tapa así en todos: que sobre no enseña nada. Lo que no se conoce
/// es el nombre corto de Windows, `NOMBRE~1`.
fn hide(text: &str, home: &str) -> String {
    let home = home.trim_end_matches(is_slash);
    if home.is_empty() {
        return text.to_owned();
    }
    let mut shown = String::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        if let Some(after) = strip_path(rest, home) {
            shown.push('~');
            rest = after;
        } else {
            shown.push(first);
            rest = &rest[first.len_utf8()..];
        }
    }
    shown
}

fn is_slash(c: char) -> bool {
    c == '/' || c == '\\'
}

/// Lo que sigue a esa ruta en `text`, si empieza por ella.
fn strip_path<'a>(text: &'a str, path: &str) -> Option<&'a str> {
    let mut rest = text;
    let mut after_slash = false;
    for expected in path.chars() {
        // Unas barras seguidas cuentan como una: una ruta escrita con `{:?}` las lleva
        // dobles, y una de la red empieza por dos.
        if is_slash(expected) {
            let found = rest.trim_start_matches(is_slash);
            if !after_slash && found.len() == rest.len() {
                return None;
            }
            (rest, after_slash) = (found, true);
            continue;
        }
        after_slash = false;
        let found = rest.chars().next()?;
        rest = &rest[found.len_utf8()..];
        if !found.to_lowercase().eq(expected.to_lowercase()) {
            return None;
        }
    }
    Some(rest)
}

/// El entorno que ve el agente: el de aquí, sin lo que deja puesto otro agente si esto
/// corre dentro de uno, y con el terminal que se prueba.
///
/// Las variables `CLAUDE_CODE_…` son también ajustes que puede poner el usuario. Por
/// eso solo se quitan si hay un agente alrededor, que es cuando pueden no ser suyas.
/// Ninguna otra se toca, tampoco `CLAUDE_CONFIG_DIR` ni `ANTHROPIC_…`.
fn for_agent(vars: Vars) -> Vars {
    let inside_agent = vars
        .iter()
        .any(|(name, _)| is_one_of(name, &["CLAUDECODE", "AI_AGENT"]));
    let is_dropped = |name: &OsStr| {
        is_one_of(name, &TERMINAL_VARS)
            || inside_agent
                && (is_one_of(name, &AGENT_VARS)
                    || AGENT_PREFIXES
                        .iter()
                        .any(|prefix| starts_with(name, prefix)))
    };
    let ours = [("TERM", "xterm-256color"), ("COLORTERM", "truecolor")];
    vars.into_iter()
        .filter(|(name, _)| !is_dropped(name))
        .chain(ours.map(|(name, value)| (name.into(), value.into())))
        .collect()
}

pub fn is_one_of(name: &OsStr, names: &[&str]) -> bool {
    names.iter().any(|other| {
        if cfg!(windows) {
            name.eq_ignore_ascii_case(other)
        } else {
            name == *other
        }
    })
}

pub fn starts_with(name: &OsStr, prefix: &str) -> bool {
    let name = name.as_encoded_bytes();
    name.get(..prefix.len()).is_some_and(|start| {
        if cfg!(windows) {
            start.eq_ignore_ascii_case(prefix.as_bytes())
        } else {
            start == prefix.as_bytes()
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(vars: &[(&str, &str)]) -> Vars {
        vars.iter()
            .map(|(name, value)| (name.into(), value.into()))
            .collect()
    }

    /// Los nombres que quedan de esos.
    fn kept(names: &[&str]) -> Vec<String> {
        let vars = names.iter().map(|name| (name.into(), "x".into()));
        let env = for_agent(vars.collect());
        let names = env.into_iter().map(|(name, _)| name.into_string().unwrap());
        names.collect()
    }

    #[test]
    fn dentro_de_otro_agente_se_quita_lo_que_es_de_el() {
        let of_agent = [
            "AI_AGENT",
            "CLAUDE_PID",
            "CLAUDE_EFFORT",
            "CLAUDE_CODE_ENTRYPOINT",
            "CLAUDE_CODE_SESSION_ID",
            "CLAUDE_AGENT_SDK_VERSION",
            "CLAUDE_PREVIEW_X",
        ];
        let of_user = [
            "PATH",
            "CLAUDE_CONFIG_DIR",
            "ANTHROPIC_BASE_URL",
            "CLAUDE_CODIGO",
            "MCP_TIMEOUT",
        ];
        let ours = ["TERM", "COLORTERM"];
        let all = [&["CLAUDECODE"][..], &of_agent, &of_user].concat();
        assert_eq!(kept(&all), [&of_user[..], &ours].concat());
        // Con cualquiera de las dos basta.
        assert_eq!(kept(&of_agent), ours);
        // Sin ninguna, las ha puesto el usuario.
        let set_by_user = [&of_agent[1..], &of_user].concat();
        assert_eq!(kept(&set_by_user), [&set_by_user[..], &ours].concat());
    }

    #[test]
    fn el_terminal_es_el_que_se_prueba_y_no_el_de_fuera() {
        let env = for_agent(vars(&[
            ("TERM", "dumb"),
            ("TERM_PROGRAM", "vscode"),
            ("WT_SESSION", "x"),
            ("LANG", "es_ES.UTF-8"),
        ]));
        let expected = vars(&[
            ("LANG", "es_ES.UTF-8"),
            ("TERM", "xterm-256color"),
            ("COLORTERM", "truecolor"),
        ]);
        assert_eq!(env, expected);
    }

    #[test]
    fn la_carpeta_del_usuario_no_se_dice() {
        let home = r"C:\Users\Nombre";
        for (text, expected) in [
            (r"falta C:\Users\Nombre\x.dll", r"falta ~\x.dll"),
            (r#"falta "C:\\Users\\Nombre\\x.dll""#, r#"falta "~\\x.dll""#),
            // Es la misma carpeta, escrita de otra forma.
            (r"falta c:\users\NOMBRE\x.dll", r"falta ~\x.dll"),
            ("C:/Users/Nombre/x.dll, C:/Users/Nombre", "~/x.dll, ~"),
            (r"C:\Users\Nom", r"C:\Users\Nom"),
            (r"ñ C:\Users\Otro\Nombre", r"ñ C:\Users\Otro\Nombre"),
            ("nada", "nada"),
        ] {
            assert_eq!(hide(text, home), expected);
        }
        assert_eq!(hide("/home/n/x", "/home/n"), "~/x");
        // Una que está en la red.
        let net = r"\\servidor\Nombre";
        assert_eq!(hide(r"falta \\servidor\Nombre\x", net), r"falta ~\x");
        assert_eq!(hide(r"falta \\\\servidor\\nombre\\x", net), r"falta ~\\x");
        assert_eq!(hide(r"servidor\Nombre", net), r"servidor\Nombre");
        assert_eq!(hide("ÑU/ñu/ñ", "ñu"), "~/~/ñ");
        assert_eq!(hide("abc", ""), "abc");
        assert_eq!(hide("/x", "/"), "/x");
    }

    /// Cada mitad, la mitad de las veces. De 64 000 bits, que salgan menos de 28 800 o más de
    /// 35 200 no pasa nunca: son 25 veces lo que se desvían.
    #[test]
    fn los_bits_al_azar_no_salen_mas_de_un_lado_que_del_otro() {
        let numbers: Vec<u128> = (0..1000).map(|_| random()).collect();
        for half in [0, 64] {
            let ones = |number: &u128| ((number >> half) as u64).count_ones();
            let ones: u32 = numbers.iter().map(ones).sum();
            assert!((28_800..=35_200).contains(&ones), "{half}: {ones}");
        }
    }

    #[test]
    fn la_raiz_es_la_del_repositorio() {
        assert!(root().join("Cargo.lock").is_file());
        assert!(root().join("crates/core/tg-testkit").is_dir());
    }
}
