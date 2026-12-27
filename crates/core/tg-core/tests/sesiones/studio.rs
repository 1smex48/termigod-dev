//! La carpeta de un usuario que no existe, con un repositorio y tres agentes de mentira.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as Process;

use tg_agent::AgentId;
use tg_core::{Command, CoreConfig, SessionCommand};
use tg_sessions::{Access, NewSession, Phase, SessionInfo};
use tg_testkit::fake_agent::{Cast, Report, Role, Script};
use tg_types::{SessionId, SessionState, TerminalId};
use tg_vt::{Key, Modifiers};

use crate::support::{Home, Window};

pub struct Studio {
    /// Se suelta antes que la carpeta: mata a los que queden, que pueden estar en ella.
    pub cast: Cast,
    home: Home,
    /// La carpeta de todo, como la dice git: sin enlaces ni nombres cortos por el camino.
    folder: PathBuf,
}

impl Studio {
    pub fn new() -> Self {
        let home = Home::new();
        let folder = plain(fs::canonicalize(home.dir()).unwrap());
        let studio = Self {
            cast: Cast::new().unwrap(),
            home,
            folder,
        };
        for name in ["repo", "suelta"] {
            fs::create_dir(studio.path(name)).unwrap();
        }
        fs::write(studio.path("vacío"), "").unwrap();
        studio.git(&["init", "-q", "-b", "main"]);
        fs::write(studio.path("repo").join("a.txt"), "uno\n").unwrap();
        studio.git(&["add", "-A"]);
        studio.git(&["commit", "-q", "-m", "x"]);
        studio
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    pub fn write_settings(&self, text: &str) {
        fs::write(self.home.settings_file(), text).unwrap();
    }

    /// Lo que hará ese agente la próxima vez que se lance.
    pub fn install(&self, role: Role, script: &Script) {
        self.cast.install(role, script).unwrap();
    }

    /// Lo que dijo ese agente en su último arranque.
    pub fn last_launch(&self, role: Role) -> Vec<Report> {
        self.cast.launches(role).unwrap().pop().unwrap()
    }

    /// Los identificadores del último arranque de ese agente y de lo que lanzó.
    pub fn pids(&self, role: Role) -> Vec<u32> {
        let said = self.last_launch(role).into_iter();
        let pids = said.filter_map(|report| match report {
            Report::Pid(pid) | Report::Child(pid) => Some(pid),
            _ => None,
        });
        pids.collect()
    }

    /// La del núcleo. En el `PATH`, los agentes de mentira y, detrás, git.
    pub fn config(&self) -> CoreConfig {
        let mut config = self.home.config();
        config.env.extend(self.env());
        config
    }

    fn env(&self) -> Vec<(OsString, OsString)> {
        let git = format!("git{}", std::env::consts::EXE_SUFFIX);
        let path = std::env::var_os("PATH").unwrap();
        let mut folders = std::env::split_paths(&path);
        let git = folders.find(|folder| folder.join(&git).is_file());
        let path = [
            self.cast.programs(),
            git.expect("hace falta git en el PATH"),
        ];
        let empty = OsString::from(self.path("vacío"));
        let mut env: Vec<(OsString, OsString)> = Vec::new();
        env.extend(self.cast.env().map(|(name, value)| (name.into(), value)));
        for (name, value) in [
            ("PATH", std::env::join_paths(path).unwrap()),
            ("GIT_CONFIG_GLOBAL", empty.clone()),
            ("GIT_CONFIG_SYSTEM", empty),
            ("GIT_CONFIG_NOSYSTEM", "1".into()),
            ("GIT_CEILING_DIRECTORIES", self.folder.clone().into()),
            ("LANG", "C.UTF-8".into()),
        ] {
            env.push((name.into(), value));
        }
        env
    }

    /// Ejecuta git tal cual en el repositorio, para prepararlo.
    #[track_caller]
    fn git(&self, args: &[&str]) {
        let mut command = Process::new("git");
        let output = command
            .args(args)
            .current_dir(self.path("repo"))
            .env_clear()
            .envs(self.config().env)
            .envs([
                ("GIT_AUTHOR_NAME", "Prueba"),
                ("GIT_AUTHOR_EMAIL", "prueba@example.com"),
                ("GIT_COMMITTER_NAME", "Prueba"),
                ("GIT_COMMITTER_EMAIL", "prueba@example.com"),
            ])
            .output()
            .unwrap();
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "git {args:?}: {errors}");
    }
}

/// La ruta sin el prefijo que le pone Windows al quitarle los enlaces.
fn plain(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|path| path.strip_prefix(r"\\?\")) {
        Some(short) => short.into(),
        None => path,
    }
}

/// Lo que hace una ventana con las sesiones.
impl Window {
    /// Una que las lleva, y son suyas.
    #[track_caller]
    pub fn open_with_sessions(config: CoreConfig) -> Self {
        let mut window = Self::open(config);
        window.ask(SessionCommand::Load);
        window.until("que las sesiones sean suyas", |window| {
            window.sessions.access == Access::Own
        });
        window
    }

    pub fn ask(&self, command: SessionCommand) {
        self.send(Command::Session(command));
    }

    /// Pide crear una con ese agente en esa carpeta.
    pub fn create(&self, role: Role, folder: &Path, worktree: bool) -> SessionId {
        let id = self.core.as_ref().unwrap().new_session_id();
        self.ask(SessionCommand::Create(NewSession {
            id,
            agent: AgentId::new(role.id()).unwrap(),
            name: "Mi tarea".to_owned(),
            folder: folder.to_owned(),
            worktree,
            from: None,
        }));
        id
    }

    pub fn press_enter(&self, terminal: TerminalId) {
        self.press(terminal, Key::Enter, Modifiers::NONE);
    }

    pub fn show(&self, sessions: &[SessionId], in_front: bool) {
        let sessions = sessions.to_vec();
        self.ask(SessionCommand::Show { sessions, in_front });
    }

    pub fn session(&self, id: SessionId) -> &SessionInfo {
        self.sessions.get(id).expect("no está esa sesión")
    }

    pub fn terminal_of(&self, id: SessionId) -> TerminalId {
        self.session(id).terminal.expect("no tiene terminal")
    }

    /// Espera a que el agente de una sesión esté en ese estado.
    #[track_caller]
    pub fn until_state(&mut self, id: SessionId, state: SessionState) {
        self.until("el estado de una sesión", |window| {
            let info = window.sessions.get(id);
            info.is_some_and(|info| info.phase == Phase::Agent(state))
        });
    }
}
