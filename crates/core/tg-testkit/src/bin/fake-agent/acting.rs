//! Hacer de un agente: qué argumentos entiende, y de qué conversaciones se acuerda.
//!
//! Lo que hace cada uno está leído de sus documentos y de su código (nota 0015, «paquete
//! P35», y `crates/core/tg-agent-pty/agents/`). Está escrito aquí otra vez, y no se lee de
//! allí, para que cambiar una definición se note.

use std::env;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

use tg_testkit::fake_agent::{
    EXIT_FAILED, EXIT_SCRIPT, Opened, Report, Role, RoleFolder, VERSION_VAR,
};

use crate::agent::{self, args_report, cwd_report};
use crate::output::Output;
use crate::{Failure, read_script};

/// Con lo que acaba uno que no entiende sus argumentos. Es lo que hace un Codex anterior a la 0.156.0
/// (nota 0015, «paquete P38», punto 10); de los otros no se sabe.
const REFUSED: u8 = 2;

/// Con lo que acaba uno al que se le pide una conversación que no hay. No se sabe con cuál lo
/// hace Claude Code.
const MISSING: u8 = 1;

/// Hace de `role` con lo que hay en la carpeta de ese reparto, y da su código de salida.
pub fn act(role: Role, cast: &Path, args: &[OsString]) -> Result<u8, Failure> {
    let folder = RoleFolder::new(cast, role);
    let not_cast = |error| {
        let what = format!("no sale en el reparto de {}", cast.display());
        (EXIT_SCRIPT, format!("{what}: {error}"))
    };
    let failed = |what: &str, error: io::Error| (EXIT_FAILED, format!("{what}: {error}"));
    let said = fs::read_to_string(folder.version()).map_err(not_cast)?;
    let said = env::var(VERSION_VAR).unwrap_or(said);
    let notice = format!("fake-agent hace de {}: no es el de verdad", role.name());
    if let [flag] = args
        && flag == "--version"
    {
        // Por la salida de errores, que no mira quien pregunta la versión.
        eprintln!("{notice}");
        println!("{said}");
        return Ok(0);
    }

    let reports = folder.new_launch().map_err(not_cast)?;
    let output = Output::open(Some(reports)).map_err(|error| failed("la salida", error))?;
    let report = |report| {
        let written = output.report(&report);
        written.map_err(|error| failed("los avisos", error))
    };
    let cwd = env::current_dir().map_err(|error| failed("la carpeta actual", error))?;
    let written = output.write(format!("{notice}\r\n").as_bytes());
    written.map_err(|error| failed("la salida", error))?;
    report(Report::Pid(std::process::id()))?;
    report(args_report())?;
    report(cwd_report(&cwd))?;

    let memory = Memory::new(folder.conversations(), &cwd);
    let known = memory
        .known()
        .map_err(|error| failed("las conversaciones", error))?;
    let asked = understand(role, version_in(&said), args);
    let (how, id) = match asked.and_then(|asked| memory.open(role, asked, &known)) {
        Ok(opened) => opened,
        Err(reason) => {
            report(Report::Refused(reason.clone()))?;
            eprintln!("error: {reason}");
            return Ok(REFUSED);
        }
    };
    let opened = Report::Opened {
        how,
        id: id.clone(),
    };
    report(opened)?;
    if how == Opened::Missing {
        eprintln!("no hay ninguna conversación que seguir");
        return Ok(MISSING);
    }
    let script = read_script(folder.script().as_os_str())?;
    let memory = Memory { id, ..memory };
    agent::run(&script, output, Some((role, memory)))
}

/// Tres números, que se comparan en orden.
type Version = [u32; 3];

/// La primera versión que hay en lo que contesta a `--version`, sin lo que lleve detrás de un
/// guion. Si no hay ninguna, no se sabe cuál es.
fn version_in(said: &str) -> Option<Version> {
    said.split_whitespace().find_map(|word| {
        let word = word.trim_start_matches('v').split('-').next()?;
        let numbers: Result<Vec<u32>, _> = word.split('.').map(str::parse).collect();
        numbers.ok()?.try_into().ok()
    })
}

/// Un argumento que entiende.
struct Known {
    name: &'static str,
    /// Si detrás va su valor, en otro argumento.
    has_value: bool,
    /// Desde qué versión.
    since: Version,
}

fn flag(name: &'static str) -> Known {
    Known {
        name,
        has_value: false,
        since: [0; 3],
    }
}

fn since(since: Version, name: &'static str) -> Known {
    Known {
        since,
        ..flag(name)
    }
}

fn valued(name: &'static str) -> Known {
    Known {
        has_value: true,
        ..flag(name)
    }
}

/// Los que entiende cada uno: los que le da Termigod, el que le añade `agent-smoke` a Codex
/// y `--model`, para que un test pueda darle alguno de los del usuario. De los tres,
/// `--model` está de memoria.
fn known(role: Role) -> Vec<Known> {
    match role {
        Role::ClaudeCode => vec![
            valued("--session-id"),
            flag("--continue"),
            valued("--resume"),
            valued("--model"),
        ],
        Role::Codex => vec![
            flag("resume"),
            since([0, 156, 0], "--no-daemon"),
            flag("--last"),
            valued(CONFIG),
            valued("--model"),
        ],
        Role::OpenCode => vec![
            since([2, 0, 0], "--standalone"),
            flag("--continue"),
            valued("--model"),
        ],
    }
}

/// El único que puede ir más de una vez.
const CONFIG: &str = "-c";

/// Qué conversación se le pide.
#[derive(Debug, PartialEq, Eq)]
enum Asked {
    /// Una nueva, con ese identificador si se lo eligen.
    New(Option<String>),
    /// La última de la carpeta.
    Latest,
    /// La que tiene ese identificador.
    ById(String),
}

/// Lo que se le pide con esos argumentos, o por qué no se entienden.
fn understand(role: Role, version: Option<Version>, args: &[OsString]) -> Result<Asked, String> {
    let known = known(role);
    let mut given: Vec<(&str, String)> = Vec::new();
    let mut args = args.iter().map(|arg| arg.to_string_lossy().into_owned());
    while let Some(arg) = args.next() {
        let understood = |known: &&Known| {
            known.name == arg && version.is_none_or(|version| version >= known.since)
        };
        let known = known.iter().find(understood);
        let known = known.ok_or_else(|| format!("no se entiende `{arg}`"))?;
        if known.name != CONFIG && given.iter().any(|(name, _)| *name == known.name) {
            return Err(format!("`{arg}` va dos veces"));
        }
        let value = if known.has_value {
            let value = args.next().filter(|value| !value.starts_with('-'));
            value.ok_or_else(|| format!("a `{arg}` le falta lo que lleva detrás"))?
        } else {
            String::new()
        };
        given.push((known.name, value));
    }
    let value = |wanted: &str| {
        let mut given = given.iter();
        let found = given.find(|(name, _)| *name == wanted);
        found.map(|(_, value)| value.clone())
    };
    let wants_latest = value("--continue").is_some();
    match role {
        Role::ClaudeCode => match (value("--session-id"), wants_latest, value("--resume")) {
            (Some(id), false, None) if !is_uuid(&id) => Err(format!("`{id}` no es un UUID")),
            (id, false, None) => Ok(Asked::New(id)),
            (None, true, None) => Ok(Asked::Latest),
            (None, false, Some(id)) => Ok(Asked::ById(id)),
            _ => Err("se le piden dos conversaciones a la vez".to_owned()),
        },
        Role::Codex => match (value("resume"), value("--last")) {
            (None, None) => Ok(Asked::New(None)),
            (Some(_), Some(_)) => Ok(Asked::Latest),
            (Some(_), None) => {
                Err("`resume` sin `--last` enseña una lista para elegir, y aquí no la hay".into())
            }
            (None, Some(_)) => Err("`--last` va con `resume`".to_owned()),
        },
        Role::OpenCode if wants_latest => Ok(Asked::Latest),
        Role::OpenCode => Ok(Asked::New(None)),
    }
}

fn is_uuid(id: &str) -> bool {
    let is_hex = |part: &str| part.bytes().all(|byte| byte.is_ascii_hexdigit());
    let parts = id.split('-');
    let lengths: Vec<_> = parts.clone().map(str::len).collect();
    lengths == [8, 4, 4, 4, 12] && parts.into_iter().all(is_hex)
}

/// Las conversaciones que ha tenido en cada carpeta, en un archivo de la de su reparto.
pub struct Memory {
    file: PathBuf,
    /// La carpeta actual, como se guarda.
    here: String,
    /// El identificador de la conversación que tiene abierta.
    id: Option<String>,
}

/// Una de las que se acuerda: su identificador, si lo eligió alguien, y su carpeta.
type Conversation = (Option<String>, String);

/// Lo que va en el sitio del identificador de una que no lo tiene.
const NAMELESS: &str = "-";

impl Memory {
    fn new(file: PathBuf, cwd: &Path) -> Self {
        Self {
            file,
            // La carpeta, tal como está escrita: Codex y opencode las comparan así (nota
            // 0015, «paquete P35», punto 6), y en Windows la misma puede estarlo de dos
            // formas. En los demás, el sistema la da ya sin enlaces.
            here: format!("{cwd:?}"),
            id: None,
        }
    }

    /// Las que hay, de la más vieja a la última.
    fn known(&self) -> io::Result<Vec<Conversation>> {
        let text = match fs::read_to_string(&self.file) {
            Err(error) if error.kind() == ErrorKind::NotFound => String::new(),
            text => text?,
        };
        let lines = text.lines().filter_map(|line| line.split_once(' '));
        let lines = lines.map(|(id, folder)| {
            let id = Some(id.to_owned()).filter(|id| id != NAMELESS);
            (id, folder.to_owned())
        });
        Ok(lines.collect())
    }

    /// Cuál abre de las que se acuerda, o por qué no puede ser.
    fn open(
        &self,
        role: Role,
        asked: Asked,
        known: &[Conversation],
    ) -> Result<(Opened, Option<String>), String> {
        let has = |wanted: &String| known.iter().any(|(id, _)| id.as_ref() == Some(wanted));
        Ok(match asked {
            Asked::New(Some(id)) if has(&id) => {
                return Err(format!("ya hay una conversación que se llama {id}"));
            }
            Asked::New(id) => (Opened::New, id),
            Asked::ById(id) if has(&id) => (Opened::Resumed, Some(id)),
            Asked::ById(_) => (Opened::Missing, None),
            Asked::Latest => {
                let mut newest = known.iter().rev();
                match newest.find(|(_, folder)| *folder == self.here) {
                    Some((id, _)) => (Opened::Resumed, id.clone()),
                    // De Claude Code no se sabe: su documentación no lo dice.
                    None if role == Role::ClaudeCode => (Opened::Missing, None),
                    None => (Opened::Another, None),
                }
            }
        })
    }

    /// Apunta que en esta carpeta hay una conversación, la que tiene abierta.
    pub fn remember(&self) -> io::Result<()> {
        let id = self.id.as_deref().unwrap_or(NAMELESS);
        let line = format!("{id} {}\n", self.here);
        let mut options = OpenOptions::new();
        let mut file = options.append(true).create(true).open(&self.file)?;
        // De una vez, porque puede haber otro apuntando la suya.
        file.write_all(line.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_version_son_tres_numeros_donde_esten() {
        for (said, expected) in [
            ("2.1.358 (Claude Code)", Some([2, 1, 358])),
            ("codex-cli 0.180.0", Some([0, 180, 0])),
            ("codex-cli 0.163.0-alpha.1\n", Some([0, 163, 0])),
            ("opencode v2.6.7", Some([2, 6, 7])),
            ("1.18.25", Some([1, 18, 25])),
            ("otra cosa", None),
            ("1.2 1.2.3.4 1..2 1.2.x", None),
            ("", None),
        ] {
            assert_eq!(version_in(said), expected, "{said}");
        }
    }

    #[test]
    fn un_uuid_tiene_su_forma() {
        assert!(is_uuid("0f8fad5b-d9cb-469f-a165-70867728950e"));
        for id in [
            "",
            "hola",
            "0f8fad5bd9cb469fa16570867728950e",
            "0f8fad5b-d9cb-469f-a165-70867728950",
            "0f8fad5b-d9cb-469f-a165-70867728950g",
            "0f8fad5b-d9cb-469f-a165-70867728950e-",
        ] {
            assert!(!is_uuid(id), "{id}");
        }
    }
}
