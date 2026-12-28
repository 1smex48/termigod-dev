//! Lo que sabe hacer un agente que corre en un terminal, por lo que dice su definición.

use std::path::{Path, PathBuf};
use std::time::Duration;

use tg_agent::{
    AgentAdapter, AgentCaps, AgentDescriptor, AuthPolicy, ClosePolicy, ConversationId, DetectError,
    EnvChanges, EnvVars, ExitRequest, ExitStep, Installation, LaunchPlan, Machine, Opening,
    PlanRequest, Start, TerminalPlan, VersionCheck,
};
use tg_vt::{Key, KeyAction, KeyEvent, Modifiers};

use crate::DefinitionError;
use crate::definition::{Args, Definition, Exit, ExitKey, Step};

/// Claude Code, Codex y opencode, en ese orden.
///
/// El error es que una definición está mal escrita, y con las que trae Termigod no pasa:
/// lo mira un test.
pub fn agents() -> Result<Vec<PtyAgent>, DefinitionError> {
    [
        include_str!("../agents/claude-code.toml"),
        include_str!("../agents/codex.toml"),
        include_str!("../agents/opencode.toml"),
    ]
    .into_iter()
    .map(PtyAgent::new)
    .collect()
}

/// Un agente que corre en un terminal, sin modificar.
#[derive(Debug)]
pub struct PtyAgent {
    descriptor: AgentDescriptor,
    definition: Definition,
}

impl PtyAgent {
    fn new(definition: &str) -> Result<Self, DefinitionError> {
        let definition = Definition::parse(definition)?;
        let descriptor = AgentDescriptor {
            id: definition.id.clone(),
            name: definition.name.clone(),
            // En un terminal no hay otra forma.
            auth: AuthPolicy::AgentOwned,
            minimum_version: definition.minimum_version,
            verified: definition.verified,
            paste_sign: definition.review_comments.sign.clone(),
        };
        Ok(Self {
            descriptor,
            definition,
        })
    }

    fn check_version(&self, said: Option<&str>) -> VersionCheck {
        let Some(said) = said else {
            return VersionCheck::NoAnswer;
        };
        match self.definition.version_answer.find(said) {
            None => VersionCheck::Unreadable,
            Some(version) if version < self.definition.minimum_version => {
                VersionCheck::Older(version)
            }
            Some(version) => VersionCheck::Supported(version),
        }
    }

    /// Los argumentos de una conversación nueva, y su identificador, si lo elige Termigod.
    fn new_conversation(
        &self,
        random: u128,
        version: VersionCheck,
    ) -> (Vec<String>, Option<ConversationId>) {
        let id = uuid::Builder::from_random_bytes(random.to_be_bytes());
        let id = id.into_uuid().to_string();
        let Args { new, .. } = &self.definition.args;
        let args = self.definition.args.fill(new, &id, version);
        let id = ConversationId::new(id).ok();
        (args, id.filter(|_| new.takes_conversation()))
    }
}

impl AgentAdapter for PtyAgent {
    fn descriptor(&self) -> &AgentDescriptor {
        &self.descriptor
    }

    fn capabilities(&self) -> AgentCaps {
        AgentCaps {
            // Todos: su versión mínima es la primera que lo hace.
            reports_status: true,
            resumes_latest: self.definition.args.resume_latest.is_some(),
            resumes_by_id: self.definition.args.resume_by_id.is_some(),
            review_comments: self.definition.review_comments.deliver,
        }
    }

    fn detect(
        &self,
        machine: &dyn Machine,
        chosen: Option<&Path>,
    ) -> Result<Installation, DetectError> {
        let name = chosen.unwrap_or(Path::new(&self.definition.program.0));
        let mut names = file_names(name).into_iter();
        let program = names.find_map(|name| machine.find(&name));
        let program = program.ok_or_else(|| match chosen {
            Some(chosen) => DetectError::ChosenNotFound {
                program: chosen.to_owned(),
            },
            None => DetectError::NotInstalled,
        })?;
        if !is_executable(&program) {
            return Err(DetectError::NeedsExecutable { found: program });
        }
        let version = self.check_version(machine.ask_version(&program).as_deref());
        Ok(Installation { program, version })
    }

    fn plan(&self, request: &PlanRequest<'_>) -> LaunchPlan {
        let args = &self.definition.args;
        let version = request.installation.version;
        let fresh = |opening| {
            let (args, id) = self.new_conversation(request.random, version);
            (args, opening, id)
        };
        let (args, opening, conversation) = match request.start {
            Start::New => fresh(Opening::New),
            // Nunca trabajó: no hay nada que reanudar.
            Start::Resume(previous) if previous.worked == Some(false) => fresh(Opening::New),
            Start::Resume(previous) => {
                // En su propia carpeta, la última es la suya, y vale también si el usuario
                // cambió de conversación. En una compartida puede ser la de otra sesión.
                let latest = args.resume_latest.as_ref().filter(|_| previous.own_folder);
                let by_id = args.resume_by_id.as_ref().zip(previous.conversation);
                let resumed = match (latest, by_id) {
                    (Some(latest), _) => Some(args.fill(latest, "", version)),
                    (None, Some((by_id, id))) => Some(args.fill(by_id, id.as_str(), version)),
                    (None, None) => None,
                };
                match resumed {
                    Some(args) => (args, Opening::Resumed, previous.conversation.cloned()),
                    None => fresh(Opening::NotResumed),
                }
            }
        };
        // Los del usuario, detrás: los que van con un subcomando valen también para él, y
        // uno que admita varios valores no se come los nuestros.
        let args = args.into_iter().map(Into::into);
        let args = args.chain(request.extra_args.iter().cloned()).collect();
        let unset = self.definition.unset_env.iter();
        LaunchPlan::Terminal(TerminalPlan {
            program: request.installation.program.clone(),
            args,
            cwd: request.cwd.to_owned(),
            env: EnvChanges {
                set: EnvVars::default(),
                unset: unset.map(|name| name.0.clone().into()).collect(),
            },
            on_close: ClosePolicy::KillTree,
            exit: exit_request(&self.definition.exit),
            opening,
            conversation,
        })
    }
}

fn has_extension(program: &Path, extension: &str) -> bool {
    let found = program.extension();
    found.is_some_and(|found| found.eq_ignore_ascii_case(extension))
}

/// Con qué nombres puede estar ese programa, y el primero que haya es el que cuenta. En
/// Windows se escribe sin su extensión, y el ejecutable va antes que los guiones que deja
/// npm, esté en la carpeta que esté: a ellos no se les puede lanzar.
fn file_names(program: &Path) -> Vec<PathBuf> {
    if !cfg!(windows) || has_extension(program, "exe") {
        return vec![program.to_owned()];
    }
    let with = |extension: &str| {
        let mut name = program.as_os_str().to_owned();
        name.push(extension);
        name.into()
    };
    vec![with(".exe"), with(".cmd"), with(".bat"), program.to_owned()]
}

/// Si se puede lanzar sin pasarlo por un shell.
fn is_executable(program: &Path) -> bool {
    if cfg!(windows) {
        has_extension(program, "exe")
    } else {
        !has_extension(program, "cmd") && !has_extension(program, "bat")
    }
}

fn exit_request(exit: &Exit) -> ExitRequest {
    let steps = exit.steps.iter().map(|step| match step {
        Step::Press(ExitKey::CtrlC) => ExitStep::Press(ctrl_c()),
        Step::WaitMs(wait) => ExitStep::Wait(Duration::from_millis(*wait)),
    });
    ExitRequest {
        steps: steps.collect(),
        deadline: Duration::from_millis(exit.deadline_ms),
    }
}

fn ctrl_c() -> KeyEvent {
    KeyEvent {
        key: Key::Char('c'),
        mods: Modifiers::CTRL,
        consumed_mods: Modifiers::NONE,
        text: None,
        unshifted: Some('c'),
        action: KeyAction::Press,
        physical: None,
    }
}

#[cfg(test)]
mod tests;
