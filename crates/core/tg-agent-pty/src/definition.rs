//! Lo que cambia de un agente a otro, leído de su archivo TOML.
//!
//! Se rechaza lo que sobra, lo que falta y lo que no se entiende: una errata aquí es un
//! agente que se lanza mal.

use std::collections::BTreeMap;
use std::fmt;

use serde::Deserialize;
use tg_agent::{AgentId, AgentVersion, CommentMode, PasteSign, VersionCheck};

/// Dónde va, en los argumentos, el identificador de la conversación.
const CONVERSATION: &str = "{conversation}";

/// Dónde va, en lo que contesta a `--version`, el número.
const VERSION: &str = "{version}";

/// Lo que cambia de un agente a otro.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Definition {
    pub(crate) id: AgentId,
    pub(crate) name: String,
    pub(crate) program: ProgramName,
    pub(crate) verified: bool,
    #[serde(deserialize_with = "version")]
    pub(crate) minimum_version: AgentVersion,
    pub(crate) version_answer: VersionAnswer,
    pub(crate) unset_env: Vec<VarName>,
    pub(crate) args: Args,
    pub(crate) exit: Exit,
    pub(crate) review_comments: ReviewComments,
}

impl Definition {
    pub(crate) fn parse(text: &str) -> Result<Self, DefinitionError> {
        toml::from_str(text).map_err(|error| DefinitionError(error.to_string()))
    }
}

/// Por qué no vale una definición. No pasa con las que trae Termigod: las lee un test.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefinitionError(String);

impl fmt::Display for DefinitionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "la definición de un agente no vale: {}", self.0)
    }
}

impl std::error::Error for DefinitionError {}

fn version<'de, D: serde::Deserializer<'de>>(from: D) -> Result<AgentVersion, D::Error> {
    let text = String::deserialize(from)?;
    AgentVersion::parse(&text).ok_or_else(|| serde::de::Error::custom("no son tres números"))
}

/// Cómo se llama su programa, sin la extensión que lleva en Windows.
#[derive(Debug, Deserialize)]
#[serde(try_from = "String")]
pub(crate) struct ProgramName(pub(crate) String);

impl TryFrom<String> for ProgramName {
    type Error = &'static str;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_');
        if !name.is_empty() && name.bytes().all(is_plain) {
            Ok(Self(name))
        } else {
            Err("el programa es un nombre, sin carpetas ni extensión")
        }
    }
}

/// El nombre de una variable de entorno.
#[derive(Debug, Deserialize)]
#[serde(try_from = "String")]
pub(crate) struct VarName(pub(crate) String);

impl TryFrom<String> for VarName {
    type Error = &'static str;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        if name.is_empty() || name.contains('=') {
            return Err("no es el nombre de una variable");
        }
        Ok(Self(name))
    }
}

/// Lo que contesta a `--version`: lo que va delante del número, y lo que va detrás.
#[derive(Debug, Deserialize)]
#[serde(try_from = "String")]
pub(crate) struct VersionAnswer {
    before: String,
    after: String,
}

impl TryFrom<String> for VersionAnswer {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let (before, after) = text
            .split_once(VERSION)
            .filter(|(_, after)| !after.contains(VERSION))
            .ok_or("lleva `{version}` una vez")?;
        Ok(Self {
            before: before.to_owned(),
            after: after.to_owned(),
        })
    }
}

impl VersionAnswer {
    /// La versión, si alguna de las líneas de `said` tiene esta forma.
    pub(crate) fn find(&self, said: &str) -> Option<AgentVersion> {
        said.lines().find_map(|line| {
            let number = line.trim().strip_prefix(&self.before)?;
            AgentVersion::parse(number.strip_suffix(&self.after)?)
        })
    }
}

/// Con qué argumentos se lanza.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, try_from = "RawArgs")]
pub(crate) struct Args {
    /// Una conversación nueva. Lleva el identificador si el agente deja elegirlo.
    pub(crate) new: ArgList,
    /// La última de la carpeta, si sabe.
    pub(crate) resume_latest: Option<ArgList>,
    /// Una por su identificador, si sabe.
    pub(crate) resume_by_id: Option<ArgList>,
    /// Desde qué versión entiende algunos de los de arriba.
    since: BTreeMap<String, AgentVersion>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawArgs {
    new: ArgList,
    resume_latest: Option<ArgList>,
    resume_by_id: Option<ArgList>,
    #[serde(default)]
    since: BTreeMap<String, String>,
}

impl TryFrom<RawArgs> for Args {
    type Error = &'static str;

    fn try_from(raw: RawArgs) -> Result<Self, Self::Error> {
        let count = |args: &Option<ArgList>| args.as_ref().map(ArgList::conversations);
        if raw.new.conversations() > 1 {
            return Err("`new` lleva `{conversation}` una vez como mucho");
        }
        if count(&raw.resume_latest).is_some_and(|count| count > 0) {
            return Err("`resume_latest` no lleva `{conversation}`: no se sabe cuál es");
        }
        if count(&raw.resume_by_id).is_some_and(|count| count != 1) {
            return Err("`resume_by_id` lleva `{conversation}` una vez");
        }
        let resumes = raw.resume_latest.iter().chain(&raw.resume_by_id);
        let lists: Vec<_> = resumes.chain([&raw.new]).collect();
        let since = raw.since.into_iter().map(|(arg, version)| {
            if !lists.iter().any(|list| list.has(&arg)) {
                return Err("`since` lleva un argumento que no está en ninguna lista");
            }
            let version = AgentVersion::parse(&version);
            Ok((arg, version.ok_or("en `since` van tres números")?))
        });
        let since = since.collect::<Result<_, _>>()?;
        Ok(Self {
            new: raw.new,
            resume_latest: raw.resume_latest,
            resume_by_id: raw.resume_by_id,
            since,
        })
    }
}

impl Args {
    /// Los de `list`, que es una de las tres, con ese identificador donde lo lleven y sin
    /// los que esa versión no entiende: con uno así acaba nada más empezar. Si no se sabe
    /// qué versión es, van todos.
    pub(crate) fn fill(
        &self,
        list: &ArgList,
        conversation: &str,
        version: VersionCheck,
    ) -> Vec<String> {
        let mut args = list.fill(conversation);
        if let VersionCheck::Older(version) | VersionCheck::Supported(version) = version {
            args.retain(|arg| self.since.get(arg).is_none_or(|since| version >= *since));
        }
        args
    }
}

/// Una lista de argumentos.
#[derive(Debug, Deserialize)]
pub(crate) struct ArgList(Vec<Arg>);

impl ArgList {
    fn conversations(&self) -> usize {
        let conversations = self.0.iter().filter(|arg| matches!(arg, Arg::Conversation));
        conversations.count()
    }

    fn has(&self, wanted: &str) -> bool {
        let mut args = self.0.iter();
        args.any(|arg| matches!(arg, Arg::Fixed(text) if text == wanted))
    }

    pub(crate) fn takes_conversation(&self) -> bool {
        self.conversations() > 0
    }

    fn fill(&self, conversation: &str) -> Vec<String> {
        let args = self.0.iter().map(|arg| match arg {
            Arg::Fixed(text) => text,
            Arg::Conversation => conversation,
        });
        args.map(str::to_owned).collect()
    }
}

/// Un argumento entero.
#[derive(Debug, Deserialize)]
#[serde(try_from = "String")]
enum Arg {
    Fixed(String),
    Conversation,
}

impl TryFrom<String> for Arg {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        if text == CONVERSATION {
            Ok(Self::Conversation)
        } else if text.contains(['{', '}']) {
            Err("lo único que se pone es `{conversation}`, y es un argumento entero")
        } else {
            Ok(Self::Fixed(text))
        }
    }
}

/// Cómo se le pide que salga.
#[derive(Debug, Deserialize)]
#[serde(try_from = "RawExit")]
pub(crate) struct Exit {
    pub(crate) steps: Vec<Step>,
    pub(crate) deadline_ms: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawExit {
    steps: Vec<Step>,
    deadline_ms: u64,
}

/// Un paso para salir.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Step {
    Press(ExitKey),
    WaitMs(u64),
}

/// Las teclas con las que se sale.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum ExitKey {
    CtrlC,
}

impl TryFrom<RawExit> for Exit {
    type Error = &'static str;

    fn try_from(raw: RawExit) -> Result<Self, Self::Error> {
        let waits = raw.steps.iter().map(|step| match step {
            Step::Press(_) => 0,
            Step::WaitMs(wait) => *wait,
        });
        if waits.fold(0, u64::saturating_add) >= raw.deadline_ms {
            return Err("los pasos no caben en el plazo");
        }
        Ok(Self {
            steps: raw.steps,
            deadline_ms: raw.deadline_ms,
        })
    }
}

/// Cómo se le dan los comentarios de una revisión.
#[derive(Debug, Deserialize)]
#[serde(try_from = "RawReviewComments")]
pub(crate) struct ReviewComments {
    pub(crate) deliver: CommentMode,
    /// Lo que enseña al recibirlos, si se sabe. Está siempre si `deliver` pide el Intro.
    pub(crate) sign: Option<PasteSign>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawReviewComments {
    deliver: CommentMode,
    sign: Option<String>,
    /// La enseña solo si el texto pasa de tantos caracteres. Sin esto, siempre.
    sign_over_chars: Option<usize>,
}

impl TryFrom<RawReviewComments> for ReviewComments {
    type Error = &'static str;

    fn try_from(raw: RawReviewComments) -> Result<Self, Self::Error> {
        let sign = match (raw.sign, raw.sign_over_chars) {
            (Some(text), over) => {
                let sign = PasteSign::new(text, over.unwrap_or(0));
                Some(sign.ok_or("`sign` son de 5 a 40 caracteres ASCII, sin espacios a los lados")?)
            }
            (None, Some(_)) => return Err("`sign_over_chars` va con `sign`"),
            (None, None) => None,
        };
        if raw.deliver == CommentMode::Send && sign.is_none() {
            return Err("con `deliver = \"send\"` hace falta `sign`: sin verla no se pulsa Intro");
        }
        Ok(Self {
            deliver: raw.deliver,
            sign,
        })
    }
}

#[cfg(test)]
mod tests;
