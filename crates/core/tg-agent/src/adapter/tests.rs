//! Un agente de mentira que hace con el trait lo mismo que harán los de verdad
//! (paquete P35 de `docs/plan-hito-2.md`): si cabe aquí, cabe allí.

use std::cell::RefCell;
use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use tg_vt::{Key, KeyAction, KeyEvent, Modifiers};

use super::*;
use crate::{
    ClosePolicy, CommentDelivery, ConversationId, EnvChanges, EnvVars, ExitRequest, ExitStep,
    Opening, Previous, Start, TerminalPlan, VersionCheck,
};

const MINIMUM: AgentVersion = AgentVersion::new(2, 1, 295);

struct Pretend {
    descriptor: AgentDescriptor,
    review_comments: CommentMode,
}

impl Pretend {
    fn new() -> Self {
        Self::receiving(CommentMode::Paste, None)
    }

    /// Uno al que los comentarios de una revisión se le dan así, y que enseña esa señal.
    fn receiving(review_comments: CommentMode, paste_sign: Option<PasteSign>) -> Self {
        let descriptor = AgentDescriptor {
            id: AgentId::new("pretend").unwrap(),
            name: "De mentira".to_owned(),
            auth: AuthPolicy::AgentOwned,
            minimum_version: MINIMUM,
            verified: false,
            paste_sign,
        };
        Self {
            descriptor,
            review_comments,
        }
    }
}

impl AgentAdapter for Pretend {
    fn descriptor(&self) -> &AgentDescriptor {
        &self.descriptor
    }

    fn capabilities(&self) -> AgentCaps {
        AgentCaps {
            reports_status: true,
            resumes_latest: true,
            resumes_by_id: false,
            review_comments: self.review_comments,
        }
    }

    fn detect(
        &self,
        machine: &dyn Machine,
        chosen: Option<&Path>,
    ) -> Result<Installation, DetectError> {
        let program = match chosen {
            Some(chosen) => {
                let program = chosen.to_owned();
                machine
                    .find(chosen)
                    .ok_or(DetectError::ChosenNotFound { program })?
            }
            None => match machine.find(Path::new("pretend.exe")) {
                Some(program) => program,
                None => machine
                    .find(Path::new("pretend.cmd"))
                    .ok_or(DetectError::NotInstalled)?,
            },
        };
        // También el que eligió el usuario.
        let extension = program.extension().unwrap_or_default();
        if ["cmd", "bat"]
            .iter()
            .any(|script| extension.eq_ignore_ascii_case(script))
        {
            return Err(DetectError::NeedsExecutable { found: program });
        }
        let version = match machine.ask_version(&program) {
            None => VersionCheck::NoAnswer,
            Some(said) => match said.strip_prefix("pretend ").and_then(AgentVersion::parse) {
                None => VersionCheck::Unreadable,
                Some(found) if found < MINIMUM => VersionCheck::Older(found),
                Some(found) => VersionCheck::Supported(found),
            },
        };
        Ok(Installation { program, version })
    }

    fn plan(&self, request: &PlanRequest<'_>) -> LaunchPlan {
        let fresh = ConversationId::new(format!("{:032x}", request.random)).unwrap();
        // Lo que no se sabe cuenta como que sí.
        let may_exist = |previous: Previous<'_>| previous.worked != Some(false);
        let (mut args, opening, conversation) = match request.start {
            Start::Resume(previous) if may_exist(previous) && previous.own_folder => {
                let kept = previous.conversation.cloned();
                (vec!["--continue".into()], Opening::Resumed, kept)
            }
            start => {
                let lost = matches!(start, Start::Resume(previous) if may_exist(previous));
                let opening = if lost {
                    Opening::NotResumed
                } else {
                    Opening::New
                };
                let args = vec!["--session-id".into(), fresh.as_str().into()];
                (args, opening, Some(fresh))
            }
        };
        args.extend(request.extra_args.iter().cloned());
        let mut env = EnvChanges {
            unset: vec!["PRETEND_INSIDE".into()],
            ..EnvChanges::default()
        };
        // Lo que tenga puesto el usuario manda.
        if request.env.get("PRETEND_UPDATES").is_none() {
            env.set = EnvVars::new(vec![("PRETEND_UPDATES".into(), "no".into())]);
        }
        let ctrl_c = ExitStep::Press(KeyEvent {
            key: Key::Char('c'),
            mods: Modifiers::CTRL,
            consumed_mods: Modifiers::NONE,
            text: None,
            unshifted: Some('c'),
            action: KeyAction::Press,
            physical: None,
        });
        LaunchPlan::Terminal(TerminalPlan {
            program: request.installation.program.clone(),
            args,
            cwd: request.cwd.to_owned(),
            env,
            on_close: ClosePolicy::KillTree,
            exit: ExitRequest {
                steps: vec![
                    ctrl_c.clone(),
                    ExitStep::Wait(Duration::from_millis(400)),
                    ctrl_c,
                ],
                deadline: Duration::from_secs(3),
            },
            opening,
            conversation,
        })
    }
}

/// Una máquina con esos programas, y lo que contesta cada uno. Apunta a quién se le
/// ha preguntado.
struct List<'a> {
    programs: &'a [(&'a str, Option<&'a str>)],
    asked: RefCell<Vec<PathBuf>>,
}

impl Machine for List<'_> {
    fn find(&self, program: &Path) -> Option<PathBuf> {
        let mut all = self.programs.iter();
        all.find(|(name, _)| Path::new(name) == program)
            .map(|_| Path::new("dir").join(program))
    }

    fn ask_version(&self, program: &Path) -> Option<String> {
        self.asked.borrow_mut().push(program.to_owned());
        let mut all = self.programs.iter();
        let (_, said) = all.find(|(name, _)| Path::new("dir").join(name) == program)?;
        said.map(str::to_owned)
    }
}

/// Lo que da `detect`, y a qué programas se les ha preguntado la versión.
fn detect(
    programs: &[(&str, Option<&str>)],
    chosen: Option<&str>,
) -> (Result<Installation, DetectError>, Vec<PathBuf>) {
    let machine = List {
        programs,
        asked: RefCell::default(),
    };
    // Por el objeto, que es como lo va a tener el gestor de sesiones.
    let agent: Box<dyn AgentAdapter> = Box::new(Pretend::new());
    let found = agent.detect(&machine, chosen.map(Path::new));
    (found, machine.asked.into_inner())
}

#[test]
fn se_detecta_sin_lanzar_ningun_proceso() {
    let installed = |name: &str, version| {
        let program = Path::new("dir").join(name);
        Ok(Installation { program, version })
    };
    let supported = VersionCheck::Supported(AgentVersion::new(2, 1, 346));
    let older = VersionCheck::Older(AgentVersion::new(2, 1, 294));
    for (said, version) in [
        (Some("pretend 2.1.346"), supported),
        (Some("pretend 2.1.295"), VersionCheck::Supported(MINIMUM)),
        (Some("pretend 2.1.294"), older),
        (Some("hola"), VersionCheck::Unreadable),
        (None, VersionCheck::NoAnswer),
    ] {
        let (found, _) = detect(&[("pretend.exe", said)], None);
        assert_eq!(found, installed("pretend.exe", version), "{said:?}");
    }

    let said = Some("pretend 2.1.346");
    let programs = [("pretend.exe", None), ("otro.exe", said)];
    let (found, asked) = detect(&programs, Some("otro.exe"));
    assert_eq!(found, installed("otro.exe", supported));
    assert_eq!(asked, [Path::new("dir").join("otro.exe")]);
}

/// Y a lo que no se puede lanzar no se le pregunta nada.
#[test]
fn si_no_se_puede_usar_se_dice_por_que() {
    let said = Some("pretend 2.1.346");
    for (programs, chosen, error) in [
        (&[][..], None, DetectError::NotInstalled),
        (
            &[("pretend.cmd", said)],
            None,
            DetectError::NeedsExecutable {
                found: Path::new("dir").join("pretend.cmd"),
            },
        ),
        (
            &[("pretend.exe", said)],
            Some("otro.exe"),
            DetectError::ChosenNotFound {
                program: "otro.exe".into(),
            },
        ),
        // También si lo eligió el usuario, y se llame como se llame.
        (
            &[("Mi Agente.CMD", said)],
            Some("Mi Agente.CMD"),
            DetectError::NeedsExecutable {
                found: Path::new("dir").join("Mi Agente.CMD"),
            },
        ),
        (
            &[("pretend.exe", said), ("pretend.bat", said)],
            Some("pretend.bat"),
            DetectError::NeedsExecutable {
                found: Path::new("dir").join("pretend.bat"),
            },
        ),
    ] {
        assert_eq!(detect(programs, chosen), (Err(error), vec![]));
    }
}

/// El plan de una sesión que empieza o sigue así, con esos argumentos y ese entorno.
fn plan(start: Start<'_>, extra_args: &[OsString], env: &EnvVars) -> TerminalPlan {
    let installation = Installation {
        program: "dir/pretend.exe".into(),
        version: VersionCheck::NoAnswer,
    };
    let LaunchPlan::Terminal(plan) = Pretend::new().plan(&PlanRequest {
        installation: &installation,
        cwd: Path::new("tareas/una; rm -rf \"$HOME\""),
        start,
        env,
        extra_args,
        random: 0xabc,
    });
    plan
}

#[test]
fn dice_que_lanzar_segun_como_empiece_la_sesion() {
    let old = ConversationId::new("vieja").unwrap();
    let new = format!("{:032x}", 0xabc);
    let fresh = ["--session-id", &new];
    let (yes, no) = (Some(true), Some(false));
    let previous = |own_folder, worked| {
        Start::Resume(Previous {
            conversation: Some(&old),
            own_folder,
            worked,
        })
    };
    for (start, args, opening, conversation) in [
        (Start::New, &fresh[..], Opening::New, new.as_str()),
        (
            previous(true, yes),
            &["--continue"],
            Opening::Resumed,
            "vieja",
        ),
        (previous(false, yes), &fresh, Opening::NotResumed, &new),
        (previous(true, no), &fresh, Opening::New, &new),
        (previous(false, no), &fresh, Opening::New, &new),
        // Un agente que no cuenta su estado: puede haber una conversación, así que se
        // intenta, o se dice que no.
        (
            previous(true, None),
            &["--continue"],
            Opening::Resumed,
            "vieja",
        ),
        (previous(false, None), &fresh, Opening::NotResumed, &new),
    ] {
        let plan = plan(start, &[], &EnvVars::default());
        assert_eq!(plan.args, args, "{start:?}");
        assert_eq!(plan.opening, opening, "{start:?}");
        let conversation = ConversationId::new(conversation).unwrap();
        assert_eq!(plan.conversation, Some(conversation), "{start:?}");
    }
}

/// Lo que escribe el usuario llega entero: ni se parte por los espacios ni se junta en
/// una línea.
#[test]
fn lo_que_escribe_el_usuario_va_entero_y_sin_interpretar() {
    let extra = ["dos palabras", "\"comillas\" & del *", "", "--modelo=ñ"].map(OsString::from);
    let plan = plan(Start::New, &extra, &EnvVars::default());
    assert_eq!(plan.args[2..], extra);
    assert_eq!(plan.cwd, Path::new("tareas/una; rm -rf \"$HOME\""));
}

#[test]
fn el_entorno_del_usuario_se_mira_y_no_se_copia() {
    let user = [
        ("PRETEND_UPDATES", "sí"),
        ("PRETEND_INSIDE", "1"),
        ("A", "b"),
    ];
    let user = EnvVars::new(user.map(|(k, v)| (k.into(), v.into())).to_vec());
    let changes = plan(Start::New, &[], &user).env;
    assert_eq!(changes.set, EnvVars::default());
    let env = changes.apply(&user);
    assert_eq!(env.get("PRETEND_INSIDE"), None);
    assert_eq!(env.get("PRETEND_UPDATES").unwrap(), "sí");
    let changes = plan(Start::New, &[], &EnvVars::default()).env;
    assert_eq!(changes.set.get("PRETEND_UPDATES").unwrap(), "no");
}

/// Un plan puede acabar en un registro. Lo que lleva dentro del usuario, no.
#[test]
fn al_mostrar_un_plan_no_salen_los_argumentos_ni_los_valores_del_entorno() {
    let extra = ["--api-key".into(), "secreto-1".into()];
    let mut plan = plan(Start::New, &extra, &EnvVars::default());
    plan.env.set = EnvVars::new(vec![("CLAVE".into(), "secreto-2".into())]);
    let plan = LaunchPlan::Terminal(plan);
    let text = format!("{plan:?} {plan:#?}");
    assert!(text.contains("4 sin enseñar"), "{text}");
    assert!(text.contains("CLAVE") && text.contains("pretend.exe"));
    assert!(
        !text.contains("secreto") && !text.contains("--api-key"),
        "{text}"
    );
}

/// Manda lo que haya puesto el usuario; si no ha puesto nada, lo del agente. Y **sin señal no se
/// pulsa Intro**, lo pida quien lo pida: se pega, y queda dicho que se había pedido.
#[test]
fn que_se_hace_con_los_comentarios_de_una_revision() {
    use CommentMode::{Off, Paste, Send};
    let sign = PasteSign::new("[Pegado", 0).unwrap();
    let send = CommentDelivery::Send(&sign);
    let paste = CommentDelivery::Paste {
        sign_missing: false,
    };
    let refused = CommentDelivery::Paste { sign_missing: true };
    let off = CommentDelivery::Off;
    for (own, chosen, with_sign, without_sign) in [
        (Send, None, send, refused),
        (Paste, None, paste, paste),
        (Off, None, off, off),
        (Send, Some(Send), send, refused),
        (Paste, Some(Send), send, refused),
        (Off, Some(Send), send, refused),
        (Send, Some(Paste), paste, paste),
        (Paste, Some(Paste), paste, paste),
        (Off, Some(Paste), paste, paste),
        (Send, Some(Off), off, off),
        (Paste, Some(Off), off, off),
        (Off, Some(Off), off, off),
    ] {
        for (sign, expected) in [(Some(&sign), with_sign), (None, without_sign)] {
            let agent = Pretend::receiving(own, sign.cloned());
            let found = CommentDelivery::of(&agent, chosen);
            assert_eq!(found, expected, "{own:?}, {chosen:?}, {sign:?}");
        }
    }
}

#[test]
fn un_adaptador_se_puede_compartir_entre_hilos() {
    fn is_shared<T: Send + Sync + ?Sized>() {}
    is_shared::<dyn AgentAdapter>();
}
