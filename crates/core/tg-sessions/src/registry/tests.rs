use std::time::Duration;

use tg_agent::AgentId;
use tg_vt::ProgramState;

use super::*;

/// Un agente que ha contado eso, con lo que se supiera de la conversación que sigue.
fn run(resumed: Option<Option<bool>>, said: &[ProgramState], has_ended: bool) -> Run {
    let mut tracker = StatusTracker::new();
    for &state in said {
        tracker.report(&ProgramStatus {
            state,
            kind: None,
            progress: None,
            id: String::new(),
            app: String::new(),
            title: String::new(),
            message: String::new(),
        });
    }
    if has_ended {
        tracker.process_ended(ProcessExit::Code(0));
    }
    Run {
        terminal: TerminalId::new(1),
        tracker,
        exit: ExitRequest {
            steps: Vec::new(),
            deadline: Duration::ZERO,
        },
        in_use: None,
        resumed,
        has_other_way: false,
        has_exited: has_ended,
        output_ended: has_ended,
    }
}

/// La tabla de la nota 0015, punto 11: un «no» perdería la conversación sin decirlo, así que solo
/// se dice si es seguro.
#[test]
fn si_ha_trabajado_en_su_conversacion() {
    use ProgramState::{Idle, Working};
    let (yes, no, unknown) = (Some(true), Some(false), None);
    let worked = &[Working, Idle][..];
    for (resumed, said, alive, ended) in [
        // Una conversación nueva: solo cuenta lo de ahora.
        (None, &[][..], unknown, unknown),
        (None, &[Idle], unknown, no),
        (None, worked, yes, yes),
        // La de antes, en la que había trabajado.
        (Some(yes), &[], yes, yes),
        (Some(yes), &[Idle], yes, yes),
        (Some(yes), worked, yes, yes),
        // La de antes, y no se sabía.
        (Some(unknown), &[], unknown, unknown),
        (Some(unknown), &[Idle], unknown, unknown),
        (Some(unknown), worked, yes, yes),
        (Some(no), &[Idle], unknown, no),
        (Some(no), &[], unknown, unknown),
    ] {
        let case = format!("{resumed:?} {said:?}");
        assert_eq!(run(resumed, said, false).worked(), alive, "{case}, vivo");
        assert_eq!(run(resumed, said, true).worked(), ended, "{case}, acabado");
    }
}

#[test]
fn el_nombre_es_una_linea_que_se_puede_leer() {
    let folder = Path::new("/proyectos/web");
    for (typed, expected) in [
        ("Arreglar el menú", "Arreglar el menú"),
        ("  a\tb\r\nc\u{1b}[2J ", "abc[2J"),
        ("", "web"),
        (" \n ", "web"),
    ] {
        assert_eq!(name(typed, folder), expected);
    }
    let long = "ñ".repeat(500);
    assert_eq!(name(&long, folder), "ñ".repeat(200));
    assert_eq!(name("", Path::new("/")), "/");
}

#[test]
fn que_ruta_se_puede_guardar() {
    let here = std::env::temp_dir();
    assert_eq!(check_path(&here), Ok(()));
    for bad in ["", "repo", "./repo"] {
        assert_eq!(
            check_path(Path::new(bad)),
            Err(Error::BadFolder(bad.into()))
        );
    }
    #[cfg(windows)]
    let name = std::os::windows::ffi::OsStringExt::from_wide(&[0xD800]);
    #[cfg(unix)]
    let name = std::os::unix::ffi::OsStringExt::from_vec(vec![0xff]);
    let name: std::ffi::OsString = name;
    let bad = here.join(name);
    assert_eq!(check_path(&bad), Err(Error::BadFolder(bad)));
}

/// Una sola sesión, de un agente que ya no se conoce porque se guardó con otra versión de la app.
fn one_unknown(id: SessionId) -> Saved {
    let record = Record {
        id,
        agent: AgentId::new("antiguo").unwrap(),
        name: "x".to_owned(),
        folder: Some(std::env::temp_dir()),
        repository: None,
        worktree: None,
        launch: Launched {
            running: true,
            ..Launched::never()
        },
        archived: false,
    };
    Saved {
        sessions: vec![record],
        ..Saved::default()
    }
}

/// Acabado el agente, lo que haya lanzado puede seguir trabajando en la carpeta.
#[test]
fn la_carpeta_se_suelta_cuando_ya_no_queda_nada_en_el_terminal() {
    let id = SessionId::new(1);
    let mut registry = Registry::default();
    registry.own(one_unknown(id), &[]);
    registry.sessions[0].run = Some(Run {
        in_use: Some(InUse::nothing()),
        ..run(None, &[], false)
    });
    let is_held = |registry: &Registry| {
        let run = registry.sessions[0].run.as_ref().unwrap();
        (
            run.in_use.is_some(),
            registry.is_used(&std::env::temp_dir()),
        )
    };
    let it = (id, TerminalId::new(1));
    registry.saw_end(it, true, false);
    assert_eq!(is_held(&registry), (true, true));
    registry.saw_end(it, true, true);
    assert_eq!(is_held(&registry), (false, false));
}

#[test]
fn una_sesion_de_un_agente_desconocido_se_ve_y_no_se_lanza() {
    let id = SessionId::new(1);
    let saved = one_unknown(id);
    let mut registry = Registry::default();
    registry.own(saved.clone(), &[]);
    let now = SystemTime::UNIX_EPOCH;
    assert_eq!(registry.begin_restore(now), []);
    let error = registry.begin_resume(id, now).unwrap_err();
    assert_eq!(error, Error::UnknownAgent(AgentId::new("antiguo").unwrap()));
    let photo = registry.photo();
    let info = photo.get(id).unwrap();
    assert_eq!(info.agent_name, "antiguo");
    assert!(!info.can.resume && info.can.remove && info.can.archive);
    // Y no se pierde: una versión que lo conozca la sabrá lanzar.
    assert_eq!(registry.saved(), Some(saved));
}

/// Lo que no está en marcha se dibuja como lo que está más cerca.
#[test]
fn con_que_estado_se_dibuja_cada_fase() {
    let ended = SessionState::Ended { exit_code: None };
    for (phase, state) in [
        (Phase::Creating, SessionState::Unknown),
        (Phase::Starting, SessionState::Unknown),
        (Phase::Agent(SessionState::Working), SessionState::Working),
        (Phase::Stopped(Stopped::Closed), ended),
        (Phase::Stopped(Stopped::Interrupted), ended),
        (Phase::Stopped(Stopped::Failed(Error::Crashed)), ended),
    ] {
        assert_eq!(phase.state(), state);
    }
}

/// Las carpetas son `raíz/repositorio/tarea`, y no vale que una raíz esté dentro de otra.
#[test]
fn de_que_raiz_es_un_worktree() {
    let roots = ["/wt", "/antes/wt", "/wt/corta"].map(PathBuf::from);
    for (folder, root) in [
        ("/wt/web/menu", "/wt"),
        ("/antes/wt/web/menu", "/antes/wt"),
        ("/wt/corta/web/menu", "/wt/corta"),
        // De ninguna, y entonces lo dice quien la use.
        ("/proyectos/web", "/wt"),
        ("/", "/wt"),
    ] {
        assert_eq!(root_of(&roots, Path::new(folder)), Path::new(root));
    }
}

/// En una unidad de red, la carpeta se queda como la escribió el usuario, y git dice otra ruta.
#[test]
fn la_copia_que_dice_git_puede_no_parecerse_a_la_carpeta() {
    let id = SessionId::new(1);
    let mut registry = Registry::default();
    registry.own(one_unknown(id), &[]);
    let root = PathBuf::from("/servidor/web");
    let found = Repository {
        root: root.clone(),
        main: root.clone(),
        head: tg_git::Head {
            branch: None,
            commit: None,
        },
    };
    registry.answer(id, Ok(Some(found)));
    registry.sessions[0].run = Some(run(None, &[ProgramState::Working], false));
    assert_eq!(usage(&registry.sessions, &root), Usage::Busy);
    let elsewhere = Path::new("/servidor/otra");
    assert_eq!(usage(&registry.sessions, elsewhere), Usage::Free);
}
