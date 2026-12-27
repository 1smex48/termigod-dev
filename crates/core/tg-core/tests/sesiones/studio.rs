//! La carpeta de un usuario que no existe, con un repositorio y tres agentes de mentira.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as Process;
use std::thread;

use tg_agent::AgentId;
use tg_core::{Command, CoreConfig, SessionCommand};
use tg_sessions::{Access, NewSession, Phase, SessionInfo};
use tg_testkit::fake_agent::{Cast, Opened, Report, Role, Script};
use tg_types::{SessionId, SessionState, TerminalId, WaitReason};
use tg_vt::{Key, Modifiers};

use crate::support::{Home, Window};
use crate::traps::Traps;

pub struct Studio {
    /// Al soltarlo no se mata a nadie: los que queden acaban solos, a los dos minutos.
    pub cast: Cast,
    /// Donde los agentes de verdad guardan lo suyo. Nadie las puede tocar.
    traps: [Traps; 3],
    home: Home,
    /// La carpeta de todo, como la dice git: sin enlaces ni nombres cortos por el camino.
    folder: PathBuf,
}

impl Studio {
    pub fn new() -> Self {
        let home = Home::new();
        let folder = plain(fs::canonicalize(home.dir()).unwrap());
        fs::create_dir(folder.join("repo")).unwrap();
        fs::write(folder.join("repo").join("a.txt"), "uno\n").unwrap();
        let traps = [
            Traps::at_home(folder.join("usuario")),
            Traps::in_project(folder.join("repo")),
            Traps::in_project(folder.join("suelta")),
        ];
        let studio = Self {
            cast: Cast::new().unwrap(),
            traps,
            home,
            folder,
        };
        fs::write(studio.path("vacío"), "").unwrap();
        let repo = studio.path("repo");
        studio.git(&repo, &["init", "-q", "-b", "main"]);
        studio.git(&repo, &["add", "-A"]);
        studio.git(&repo, &["commit", "-q", "-m", "x"]);
        studio
    }

    /// La carpeta de todo, tal como la da el sistema.
    pub fn home(&self) -> &Path {
        self.home.dir()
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

    /// Cómo ha arrancado cada vez ese agente.
    pub fn starts(&self, role: Role) -> Vec<Started> {
        let launches = self.cast.launches(role).unwrap();
        launches.iter().map(|said| Started::read(said)).collect()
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
        let user = self.path("usuario");
        let data = user.join("AppData");
        let mut env: Vec<(OsString, OsString)> = Vec::new();
        env.extend(self.cast.env().map(|(name, value)| (name.into(), value)));
        for (name, value) in [
            ("PATH", std::env::join_paths(path).unwrap()),
            ("HOME", user.clone().into()),
            ("USERPROFILE", user.into()),
            ("APPDATA", data.join("Roaming").into()),
            ("LOCALAPPDATA", data.join("Local").into()),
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

    /// Ejecuta git tal cual en esa carpeta, y da lo que dice.
    #[track_caller]
    pub fn git(&self, folder: &Path, args: &[&str]) -> String {
        let mut command = Process::new("git");
        let output = command
            .args(args)
            .current_dir(folder)
            .env_clear()
            .envs(self.config().env)
            .envs([
                ("GIT_AUTHOR_NAME", "Prueba"),
                ("GIT_AUTHOR_EMAIL", "prueba@example.com"),
                ("GIT_COMMITTER_NAME", "Prueba"),
                ("GIT_COMMITTER_EMAIL", "prueba@example.com"),
                // Tras un commit, git deja en marcha su mantenimiento, que escribe en el
                // repositorio mientras el test ya está mirando otra cosa.
                ("GIT_CONFIG_COUNT", "1"),
                ("GIT_CONFIG_KEY_0", "maintenance.auto"),
                ("GIT_CONFIG_VALUE_0", "false"),
            ])
            .output()
            .unwrap();
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "git {args:?}: {errors}");
        String::from_utf8(output.stdout)
            .unwrap()
            .trim_end()
            .to_owned()
    }
}

/// En cada prueba, así que la batería entera se ejecuta con las trampas puestas.
impl Drop for Studio {
    fn drop(&mut self) {
        if !thread::panicking() {
            let changes = self.traps.iter().flat_map(Traps::changes);
            let changes: Vec<_> = changes.collect();
            assert_eq!(changes, [""; 0], "algo ha tocado lo de los agentes");
        }
    }
}

/// Lo que dice un agente al arrancar.
#[derive(Debug, PartialEq, Eq)]
pub struct Started {
    pub args: String,
    pub cwd: PathBuf,
    pub how: Opened,
}

impl Started {
    fn read(said: &[Report]) -> Self {
        let [
            _,
            Report::Args(args),
            Report::Cwd(cwd),
            Report::Opened { how, .. },
            ..,
        ] = said
        else {
            panic!("no arranca como siempre: {said:?}")
        };
        let text = |bytes: &[u8]| str::from_utf8(bytes).unwrap().to_owned();
        Self {
            args: text(args),
            cwd: text(cwd).into(),
            how: *how,
        }
    }
}

/// En qué está una sesión que nadie mira después de cada paso de
/// [`battery::turn`](tg_testkit::fake_agent::battery::turn), que es un Intro.
pub const TURN: [SessionState; 6] = [
    SessionState::Idle,
    SessionState::Working,
    SessionState::NeedsAnswer {
        reason: Some(WaitReason::Permission),
    },
    SessionState::Working,
    SessionState::ReadyForReview { failed: false },
    SessionState::Ended { exit_code: Some(0) },
];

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

    /// Espera a que esté en reposo, y le da tantos pasos de un turno.
    #[track_caller]
    pub fn play(&mut self, id: SessionId, steps: usize) {
        self.until_state(id, TURN[0]);
        for state in &TURN[1..=steps] {
            self.press_enter(self.terminal_of(id));
            self.until_state(id, *state);
        }
    }

    /// Los estados por los que ha pasado su agente, en orden, sin los repetidos.
    pub fn states(&self, id: SessionId) -> Vec<SessionState> {
        let seen = self.photos.iter().filter_map(|photo| photo.get(id));
        let mut states: Vec<_> = seen
            .filter_map(|info| match info.phase {
                Phase::Agent(state) => Some(state),
                _ => None,
            })
            .collect();
        states.dedup();
        states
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
