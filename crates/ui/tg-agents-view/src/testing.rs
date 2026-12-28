//! Lo que comparten los tests: sesiones, fotos y lo que se perdería, escritas en corto.

use std::path::PathBuf;

use tg_core::session::{
    Access, AgentDescriptor, AgentId, AgentVersion, AuthPolicy, Branch, Can, DetectError,
    FolderInfo, FoundAgent, GitError, GitInfo, Head, Installation, Leftover, Loss, Losses, Phase,
    Repository, SessionInfo, Sessions, State, Stopped, StoreError, VersionCheck, WorktreeId,
};
use tg_settings::LoadedSettings;
use tg_types::{SessionId, SessionState, WaitReason};

pub(crate) const WORKING: Phase = Phase::Agent(SessionState::Working);
pub(crate) const IDLE: Phase = Phase::Agent(SessionState::Idle);
pub(crate) const UNKNOWN: Phase = Phase::Agent(SessionState::Unknown);
pub(crate) const WAITING: Phase = Phase::Agent(SessionState::NeedsAnswer {
    reason: Some(WaitReason::Permission),
});
pub(crate) const CLOSED: Phase = Phase::Stopped(Stopped::Closed);

pub(crate) const ALIVE: Can = Can {
    resume: false,
    stop: true,
    archive: true,
    remove: false,
};
pub(crate) const STOPPED: Can = Can {
    resume: true,
    stop: false,
    archive: true,
    remove: true,
};

pub(crate) fn id(id: u64) -> SessionId {
    SessionId::new(id)
}

/// La sesión `number`, que se llama «sesión N», en su propia carpeta, con lo que se le puede
/// hacer en esa fase.
pub(crate) fn session(number: u64, project: &str, phase: Phase) -> SessionInfo {
    let can = match &phase {
        Phase::Creating | Phase::Starting => Can {
            stop: true,
            ..Can::default()
        },
        Phase::Agent(SessionState::Ended { .. }) => STOPPED,
        Phase::Agent(_) => ALIVE,
        Phase::Stopped(Stopped::Interrupted) => Can {
            remove: true,
            ..Can::default()
        },
        Phase::Stopped(_) => STOPPED,
    };
    SessionInfo {
        id: id(number),
        name: format!("sesión {number}"),
        agent: AgentId::new("claude-code").unwrap(),
        agent_name: "Claude Code".to_owned(),
        project: PathBuf::from(project),
        folder: Some(PathBuf::from(format!("wt/{number}"))),
        own_folder: true,
        is_working: phase == WORKING,
        phase,
        since: None,
        archived: false,
        terminal: None,
        opening: None,
        version: None,
        git: GitInfo::default(),
        can,
    }
}

/// Una foto de esta app, con las que esperan en su orden.
pub(crate) fn photo(list: impl IntoIterator<Item = SessionInfo>) -> Sessions {
    let list: Vec<_> = list.into_iter().collect();
    let waiting = list.iter().filter(|one| one.phase == WAITING);
    Sessions {
        access: Access::Own,
        waiting: waiting.map(|one| one.id).collect(),
        list,
        ..Sessions::default()
    }
}

pub(crate) fn worktree(name: &str) -> WorktreeId {
    WorktreeId {
        repo: "repos/termigod".into(),
        path: format!("wt/{name}").into(),
    }
}

pub(crate) fn leftover(name: &str, state: State) -> Leftover {
    Leftover {
        id: worktree(name),
        branch: Some(format!("termigod/{name}")),
        state,
    }
}

/// Tantos archivos que se perderían.
pub(crate) fn losses(count: usize) -> Losses {
    let losses = (0..count).map(|at| Loss::New(format!("{at}.txt").into()));
    losses.collect()
}

pub(crate) fn agent(name: &str, found: Result<VersionCheck, DetectError>) -> FoundAgent {
    FoundAgent {
        agent: AgentDescriptor {
            id: AgentId::new(name.to_lowercase().replace(' ', "-")).unwrap(),
            name: name.to_owned(),
            auth: AuthPolicy::AgentOwned,
            minimum_version: AgentVersion::new(2, 1, 0),
            verified: false,
            paste_sign: None,
        },
        found: found.map(|version| Installation {
            program: "agente".into(),
            version,
        }),
    }
}

/// Que el archivo de las sesiones no se puede escribir.
pub(crate) fn not_saved() -> StoreError {
    StoreError::NotSaved {
        path: "datos/Termigod/sessions.json".into(),
        why: "acceso denegado".to_owned(),
    }
}

/// Los ajustes de un archivo con ese texto, que tiene que valer.
pub(crate) fn settings(text: &str) -> LoadedSettings {
    let loaded = tg_settings::parse(text.as_bytes()).unwrap();
    assert_eq!(loaded.problems, []);
    loaded
}

/// Un repositorio en `/web`, en la rama `main` y con esas ramas además.
pub(crate) fn repository(others: &[&str]) -> FolderInfo {
    let names = ["refs/heads/main"]
        .into_iter()
        .chain(others.iter().copied());
    let branches = names.map(|name| Branch {
        full_name: name.to_owned(),
        commit: "a1".to_owned(),
        upstream: None,
    });
    FolderInfo {
        repository: Some(Repository {
            root: "/web".into(),
            main: "/web".into(),
            head: Head {
                branch: Some("main".to_owned()),
                commit: Some("a1".to_owned()),
            },
        }),
        branches: branches.collect(),
        prepare: None,
        problem: None,
    }
}

/// Una carpeta que no está en ningún repositorio.
pub(crate) fn loose_folder() -> FolderInfo {
    FolderInfo {
        repository: None,
        ..repository(&[])
    }
}

/// Que no hay git. No se puede escribir a mano: es lo que dice al buscarlo en ningún sitio.
pub(crate) fn no_git() -> GitError {
    tg_git::Git::find(Vec::new()).unwrap_err()
}
