//! Una carpeta temporal con un repositorio y un agente, y una app encima.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::Duration;

use tg_agent::{AgentAdapter, AgentId, ClosePolicy, EnvVars};
use tg_git::Git;
use tg_pty::{CommandSpec, GlyphWidth, SpawnSpec};
use tg_sessions::{
    Access, Launch, LocalOutside, NewSession, Phase, SessionInfo, SessionManager, Sessions,
    SessionsConfig, Terminals, Watch, new_session_id,
};
use tg_settings::LoadedSettings;
use tg_term::{HiddenQueries, InProcHost, InProcUpdates, OpenSpec, TerminalHost, Theme};
use tg_testkit::fake_agent::{Cast, Report, Role, Script};
use tg_types::{GridSize, SessionId, SessionState, TerminalId};
use tg_vt::{
    CellPixels, ColorScheme, InputConfig, InputEvent, Key, KeyAction, KeyEvent, Modifiers, Palette,
    Rgb, TerminalColors, TerminalOptions,
};
use tg_vt_ghostty::GhosttyBackend;
use tg_worktree::Worktrees;

/// De sobra para que pase algo, también en una máquina cargada.
const LIMIT: Duration = Duration::from_secs(60);

/// Una carpeta temporal que se borra al soltarla, con espacios y tildes en el nombre, y un
/// reparto en el que Claude Code es `fake-agent`.
pub struct Sandbox {
    folder: PathBuf,
    env: Vec<(OsString, OsString)>,
    /// Se suelta antes de borrar la carpeta: mata a los que queden, que pueden estar en ella.
    cast: Option<Cast>,
}

impl Sandbox {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        // Sin enlaces ni nombres cortos por el camino: git dice las rutas así.
        let temp = plain(fs::canonicalize(std::env::temp_dir()).unwrap());
        let process = std::process::id();
        let folder = loop {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let folder = temp.join(format!("tg-ses ñ-{process}-{number}"));
            match fs::create_dir(&folder) {
                Ok(()) => break folder,
                // La dejó otro proceso con el mismo identificador.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("{error}"),
            }
        };
        for name in ["casa", "suelta", "repo"] {
            fs::create_dir(folder.join(name)).unwrap();
        }
        fs::write(folder.join("vacío"), "").unwrap();
        let cast = Cast::new().unwrap();
        let env = environment(&folder, &cast);
        let sandbox = Self {
            folder,
            env,
            cast: Some(cast),
        };
        sandbox.git("repo", &["init", "-q", "-b", "main"]);
        fs::write(sandbox.path("repo").join("a.txt"), "uno\n").unwrap();
        sandbox.git("repo", &["add", "-A"]);
        sandbox.git("repo", &["commit", "-q", "-m", "x"]);
        sandbox
    }

    /// Una carpeta de dentro, escrita como en este sistema.
    pub fn path(&self, name: &str) -> PathBuf {
        let parts = name.split('/').filter(|&part| part != ".");
        parts.fold(self.folder.clone(), |path, part| path.join(part))
    }

    pub fn outside(&self) -> LocalOutside {
        LocalOutside::new(EnvVars::new(self.env.clone()))
    }

    /// Quien quitaría una carpeta desde otra ventana, con esa raíz en sus ajustes.
    pub fn worktrees(&self, root: &str) -> Worktrees {
        let git = Git::find(self.env.clone()).unwrap();
        Worktrees::new(git, self.path(root), self.env.clone())
    }

    /// Ejecuta git tal cual, para preparar algo, y da lo que dice.
    #[track_caller]
    pub fn git(&self, folder: &str, args: &[&str]) -> String {
        let mut command = Command::new("git");
        command
            .args(args)
            .current_dir(self.path(folder))
            .env_clear()
            .envs(self.env.iter().cloned())
            // Clonar pide un shell, que no está en el del reparto. Aquí solo se ejecuta git.
            .env("PATH", std::env::var_os("PATH").unwrap())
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
            ]);
        let output = command.output().unwrap();
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "git {args:?}: {errors}");
        String::from_utf8(output.stdout).unwrap()
    }

    pub fn cast(&self) -> &Cast {
        self.cast.as_ref().unwrap()
    }

    /// Lo que hará el agente la próxima vez que se lance.
    pub fn set_script(&self, script: &Script) {
        self.cast().install(Role::ClaudeCode, script).unwrap();
    }

    /// Lo último que dijo al arrancar: sus argumentos, y qué conversación ha abierto.
    #[track_caller]
    pub fn last_launch(&self) -> (String, Report) {
        let launches = self.cast().launches(Role::ClaudeCode).unwrap();
        let said = launches.last().unwrap();
        let args = said.iter().find_map(|report| match report {
            Report::Args(args) => Some(String::from_utf8(args.clone()).unwrap()),
            _ => None,
        });
        let is_opened = |report: &&Report| matches!(report, Report::Opened { .. });
        (args.unwrap(), said.iter().find(is_opened).unwrap().clone())
    }

    /// Lo que hay en todos los archivos de una carpeta, con sus nombres.
    pub fn everything_in(&self, name: &str) -> String {
        let mut all = String::new();
        for entry in fs::read_dir(self.path(name)).unwrap() {
            let path = entry.unwrap().path();
            all += &format!("{}\n", path.file_name().unwrap().display());
            // El que está bloqueado no se deja leer, y siempre está vacío.
            let text = fs::read(&path).unwrap_or_default();
            all += &String::from_utf8_lossy(&text);
        }
        all
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        self.cast = None;
        // Un programa recién muerto puede tener todavía aquí su carpeta actual.
        for _ in 0..50 {
            if fs::remove_dir_all(&self.folder).is_ok() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

/// El que tendría un agente. En el `PATH`, la carpeta del reparto y, detrás, la de git.
fn environment(folder: &Path, cast: &Cast) -> Vec<(OsString, OsString)> {
    let is_kept = |name: &OsStr| {
        let name = name.to_string_lossy().to_uppercase();
        !name.starts_with("GIT_") && !name.starts_with("TG_") && name != "XDG_CONFIG_HOME"
    };
    let mut env: Vec<_> = std::env::vars_os()
        .filter(|(name, _)| is_kept(name) && !name.eq_ignore_ascii_case("PATH"))
        .collect();
    let git = format!("git{}", std::env::consts::EXE_SUFFIX);
    let path = std::env::var_os("PATH").unwrap();
    let mut folders = std::env::split_paths(&path);
    let git = folders.find(|folder| folder.join(&git).is_file());
    let path = [cast.programs(), git.expect("hace falta git en el PATH")];
    let (home, empty) = (folder.join("casa"), folder.join("vacío"));
    env.extend(cast.env().map(|(name, value)| (name.into(), value)));
    for (name, value) in [
        ("PATH", std::env::join_paths(path).unwrap()),
        ("TERM", "xterm-256color".into()),
        ("HOME", home.clone().into()),
        ("USERPROFILE", home.into()),
        ("GIT_CONFIG_GLOBAL", empty.clone().into()),
        ("GIT_CONFIG_SYSTEM", empty.into()),
        ("GIT_CONFIG_NOSYSTEM", "1".into()),
        ("GIT_CEILING_DIRECTORIES", folder.into()),
    ] {
        env.push((name.into(), value));
    }
    env
}

/// La ruta sin el prefijo que le pone Windows al quitarle los enlaces.
fn plain(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|path| path.strip_prefix(r"\\?\")) {
        Some(short) => short.into(),
        None => path,
    }
}

/// Lo que hará `tg-core`, sin una interfaz detrás.
pub struct Host(pub Arc<InProcHost>);

impl Host {
    fn new() -> Self {
        #[cfg(windows)]
        let ptys = {
            // `crates/core/tg-sessions`.
            let here = Path::new(env!("CARGO_MANIFEST_DIR"));
            let root = here.ancestors().nth(3).unwrap();
            tg_pty::ConptySystem::load(&root.join("target/native/conpty-1.25.261109001")).unwrap()
        };
        #[cfg(unix)]
        let ptys = tg_pty::UnixPtySystem;
        Self(Arc::new(InProcHost::new(ptys, |size, options, input| {
            Ok(Box::new(GhosttyBackend::new(size, options, input)?))
        })))
    }
}

impl Terminals for Host {
    type Updates = InProcUpdates;

    async fn open(&self, launch: Launch) -> tg_term::Result<(TerminalId, InProcUpdates)> {
        let gray = Rgb::new(9, 9, 9);
        let spec = OpenSpec {
            spawn: SpawnSpec {
                command: CommandSpec::Args {
                    program: launch.program,
                    args: launch.args,
                },
                cwd: launch.cwd,
                env: launch.env.into_vec(),
                size: GridSize::new(200, 40).unwrap(),
                glyph_width: GlyphWidth::Grapheme,
                on_close: match launch.on_close {
                    ClosePolicy::KillTree => tg_pty::ClosePolicy::KillTree,
                    ClosePolicy::LeaveDetached => tg_pty::ClosePolicy::LeaveDetached,
                },
            },
            cell_px: CellPixels::new(8, 16).unwrap(),
            options: TerminalOptions {
                scrollback_lines: 100,
                scrollback_max_bytes: None,
                grapheme_clustering: true,
                resize_pulls_scrollback: tg_vt_ghostty::RESIZE_PULLS_SCROLLBACK,
                kitty_image_storage_limit: 0,
            },
            input: InputConfig::default(),
            theme: Theme {
                scheme: ColorScheme::Dark,
                colors: TerminalColors {
                    foreground: gray,
                    background: gray,
                    cursor: gray,
                    palette: Palette::xterm([gray; 16]),
                },
            },
            record_to: None,
            hidden_queries: HiddenQueries::default(),
        };
        let id = self.0.open(spec).await?;
        Ok((id, self.0.listen(id).await?))
    }

    async fn press(&self, terminal: TerminalId, key: KeyEvent) -> tg_term::Result<()> {
        self.0.input(terminal, InputEvent::Key(key)).await
    }

    async fn close(&self, terminal: TerminalId) -> tg_term::Result<()> {
        self.0.close(terminal).await
    }
}

/// Una app en marcha, con su runtime.
pub struct App {
    runtime: tokio::runtime::Runtime,
    pub manager: SessionManager<Host>,
    watch: Watch,
    host: Arc<InProcHost>,
}

impl App {
    /// La abre, y espera a que las sesiones sean suyas.
    pub fn start(sandbox: &Sandbox, folder: &str) -> Self {
        let mut runtime = tokio::runtime::Builder::new_current_thread();
        let runtime = runtime.enable_time().build().unwrap();
        let config = SessionsConfig {
            folder: sandbox.path(folder),
            worktrees_root: sandbox.path("wt"),
        };
        let agents = tg_agent_pty::agents().unwrap().into_iter();
        let agents = agents.map(|agent| Arc::new(agent) as Arc<dyn AgentAdapter>);
        let outside = sandbox.outside();
        let host = Host::new();
        let inside = Arc::clone(&host.0);
        let manager = runtime.block_on(async {
            SessionManager::start(
                config,
                Arc::new(LoadedSettings::default()),
                agents.collect(),
                host,
                Arc::new(outside),
            )
        });
        let watch = manager.subscribe();
        let mut app = Self {
            runtime,
            manager,
            watch,
            host: inside,
        };
        app.until("que sean suyas", |now| now.access == Access::Own);
        app
    }

    /// El usuario cambia en los ajustes la raíz de los worktrees.
    pub fn set_root(&self, root: &Path) {
        let text = format!("[worktrees]\nroot = '{}'\n", root.display());
        let loaded = tg_settings::parse(text.as_bytes()).unwrap();
        assert_eq!(loaded.problems, []);
        self.manager.set_settings(Arc::new(loaded));
    }

    /// El usuario pulsa Intro en ese terminal: con cada uno, el agente da un paso de su guion.
    pub fn enter(&self, terminal: TerminalId) {
        let key = InputEvent::Key(KeyEvent {
            key: Key::Enter,
            mods: Modifiers::NONE,
            consumed_mods: Modifiers::NONE,
            text: None,
            unshifted: None,
            action: KeyAction::Press,
            physical: None,
        });
        self.wait(self.host.input(terminal, key)).unwrap();
    }

    /// Deja de atender nada, como si el proceso muriera. Los agentes mueren con él.
    pub fn die(self) {
        self.runtime.shutdown_background();
        drop(self.manager);
        assert_eq!(Arc::strong_count(&self.host), 1);
        drop(self.host);
    }

    #[track_caller]
    pub fn wait<T>(&self, work: impl Future<Output = T>) -> T {
        let done = self
            .runtime
            .block_on(async { tokio::time::timeout(LIMIT, work).await });
        done.expect("no acaba")
    }

    #[track_caller]
    pub fn until(&mut self, what: &str, is_it: impl Fn(&Sessions) -> bool) -> Arc<Sessions> {
        let watch = &mut self.watch;
        let wait = async {
            let mut now = watch.now();
            while !is_it(&now) {
                now = watch.changed().await.unwrap();
            }
            now
        };
        let seen = self
            .runtime
            .block_on(async { tokio::time::timeout(LIMIT, wait).await });
        match seen {
            Ok(seen) => seen,
            Err(_) => panic!("no pasa {what}: {:#?}", self.watch.now()),
        }
    }

    /// Espera a que el agente de una sesión esté en ese estado, y la da.
    #[track_caller]
    pub fn until_state(
        &mut self,
        id: SessionId,
        is_it: impl Fn(SessionState) -> bool,
    ) -> SessionInfo {
        let now = self.until("el estado", |now| {
            let phase = now.get(id).map(|session| &session.phase);
            matches!(phase, Some(Phase::Agent(state)) if is_it(*state))
        });
        now.get(id).unwrap().clone()
    }

    /// Crea una y espera a que se lance.
    #[track_caller]
    pub fn create(&self, folder: PathBuf, name: &str, worktree: bool) -> SessionId {
        let id = new_session_id(std::time::SystemTime::now());
        let new = NewSession {
            id,
            agent: AgentId::new("claude-code").unwrap(),
            name: name.to_owned(),
            folder,
            worktree,
            from: None,
        };
        self.wait(self.manager.create(new)).unwrap();
        id
    }
}
