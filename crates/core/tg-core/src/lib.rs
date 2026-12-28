//! La fachada del núcleo: lo único con lo que hablan las vistas.
//!
//! [`CoreHandle`] arranca el núcleo, en su hilo y con su runtime, y a partir de
//! ahí todo va por dos sitios: se le mandan [`Command`]s con
//! [`send`](CoreHandle::send) y se reciben [`Event`]s con
//! [`subscribe`](CoreHandle::subscribe). Ninguno de los dos bloquea, y nada de lo
//! que se ve desde fuera es de tokio ni del motor de terminal: una interfaz lo
//! usa con el ejecutor que tenga.
//!
//! Junta lo demás: los ajustes de `tg-settings`, los terminales de `tg-term`
//! con el pseudoterminal de `tg-pty` y el núcleo de `tg-vt-ghostty`, las
//! disposiciones de `tg-types` en el disco, los shells instalados y las sesiones de agentes
//! de `tg-sessions` ([`SessionCommand`], [`Event::Sessions`]). Las decisiones, con sus
//! motivos, están en `docs/decisions/0010-tg-core.md`.
//!
//! # Cómo se usa
//!
//! ```no_run
//! use tg_core::{Command, CoreConfig, CoreHandle, Event, OpenTerminal, Theme};
//! # async fn example(conpty_dir: std::path::PathBuf, theme: Theme) -> Result<(), Box<dyn std::error::Error>> {
//! let config = CoreConfig::for_user(conpty_dir, theme, std::env::vars_os().collect())?;
//! let core = CoreHandle::start(config)?;
//! let mut events = core.subscribe();
//! let terminal = core.new_terminal_id();
//! core.send(Command::Open(OpenTerminal {
//!     terminal,
//!     size: tg_types::GridSize::new(80, 24)?,
//!     cell_px: tg_vt::CellPixels::new(8, 16)?,
//!     cwd: None,
//!     shell: None,
//! }));
//! while let Some(event) = events.next().await {
//!     match event {
//!         Event::Opened { screen, .. } => println!("{:?}", screen.size),
//!         Event::Updated { update, .. } if update.exit.is_some() => core.send(Command::Quit),
//!         Event::Error(error) => eprintln!("{error}"),
//!         _ => {}
//!     }
//! }
//! # Ok(())
//! # }
//! ```
//!
//! Una interfaz que pinta los lee de otra forma, una vez por fotograma: está en
//! [`Events`].

#![warn(missing_docs)]

mod agents;
mod api;
mod engine;
mod env;
mod handle;
mod layouts;
mod mailbox;
mod packaged;
mod shells;
mod terminal;
mod terminals;
#[cfg(test)]
mod tests;

pub use api::{Command, Error, Event, OpenTerminal, Removing, Request, SessionCommand};
pub use engine::MAX_CLOSE;
pub use handle::{CoreConfig, CoreHandle, WorktreesRoot};
pub use layouts::layouts_dir;
pub use mailbox::Events;
pub use shells::Shell;
pub use tg_term::{ProgramExit, TermUpdate, Theme};

/// Lo que va dentro de las órdenes y los eventos de las sesiones de agentes: con esto, una
/// vista no necesita nombrar los crates que las llevan, ni para probarla.
///
/// ```
/// use tg_core::Event;
/// use tg_core::session::{
///     Access, AgentDescriptor, AgentId, AgentVersion, AuthPolicy, Can, DetectError, FolderInfo,
///     FoundAgent, GitErrorKind, GitInfo, Phase, SessionError, SessionInfo, Sessions, Stopped,
/// };
/// use tg_types::SessionId;
///
/// let agent = AgentId::new("claude-code")?;
/// // Una sesión cuyo agente no se ha podido lanzar.
/// let why = SessionError::Agent("Claude Code".to_owned(), DetectError::NotInstalled);
/// let photo = Event::Sessions(std::sync::Arc::new(Sessions {
///     access: Access::Own,
///     list: vec![SessionInfo {
///         id: SessionId::new(1),
///         name: "Arreglar el menú".to_owned(),
///         agent: agent.clone(),
///         agent_name: "Claude Code".to_owned(),
///         project: "/home/ana/proyecto".into(),
///         folder: None,
///         own_folder: false,
///         phase: Phase::Stopped(Stopped::Failed(why)),
///         since: None,
///         is_working: false,
///         archived: false,
///         terminal: None,
///         opening: None,
///         version: None,
///         git: GitInfo::default(),
///         can: Can::default(),
///     }],
///     ..Sessions::default()
/// }));
/// // Un agente que no está.
/// let agents = Event::Agents(vec![FoundAgent {
///     agent: AgentDescriptor {
///         id: agent,
///         name: "Claude Code".to_owned(),
///         auth: AuthPolicy::AgentOwned,
///         minimum_version: AgentVersion::new(2, 1, 295),
///         verified: false,
///         paste_sign: None,
///     },
///     found: Err(DetectError::NotInstalled),
/// }]);
/// // Sin git se puede trabajar igual; si es que no se fía, hay algo que hacer.
/// fn is_not_trusted(folder: &FolderInfo) -> bool {
///     let problem = folder.problem.as_ref();
///     problem.is_some_and(|problem| problem.kind() == GitErrorKind::NotTrusted)
/// }
/// # let _ = (photo, agents, is_not_trusted);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub mod session {
    pub use tg_agent::{
        AgentDescriptor, AgentId, AgentVersion, AuthPolicy, DetectError, Installation, Opening,
        VersionCheck,
    };
    pub use tg_git::{Branch, Distance, Error as GitError, ErrorKind as GitErrorKind, Head};
    pub use tg_sessions::{
        Access, Can, Created, Error as SessionError, FolderInfo, FoundAgent, GitInfo, Leftover,
        NewSession, Phase, Removal, Repository, Resume, Seen, SessionInfo, Sessions, Stopped,
    };
    pub use tg_settings::store::StoreError;
    pub use tg_worktree::{
        Error as WorktreeError, Loss, Losses, PrepareEnd, Prepared, RemoveMode, State, Warning,
        WorktreeId,
    };
}
