//! Lo de fuera, de mentira: apunta cada llamada, y falla o se para donde diga el test.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

use tg_agent::{
    AgentAdapter, AgentCaps, AgentDescriptor, AgentId, AgentVersion, AuthPolicy, ClosePolicy,
    CommentMode, ConversationId, DetectError, EnvChanges, EnvVars, ExitRequest, ExitStep,
    Installation, LaunchPlan, Machine, Opening, PlanRequest, Start, TerminalPlan, VersionCheck,
};
use tg_git::{Base, Branch, Distance, Head};
use tg_settings::LoadedSettings;
use tg_term::{ProgramExit, TermUpdate, Updates};
use tg_types::{SessionId, SessionState, TerminalId};
use tg_vt::{
    Key, KeyAction, KeyEvent, Modifiers, ProgramState, ProgramStatus, StatusKind, TermEvent,
};
use tg_worktree::{
    InUse, Listed, Loss, PrepareEnd, Prepared, RemoveMode, State, TaskSpec, WorktreeId,
    WorktreeProvider, WorktreeStatus,
};
use tokio::sync::{mpsc, watch};

use crate::{
    Access, Launch, NewSession, Outside, Phase, Repository, SessionInfo, SessionManager, Sessions,
    SessionsConfig, Terminals, Watch,
};

/// Lo que se espera a algo que tiene que pasar en otro hilo.
const LIMIT: Duration = Duration::from_secs(30);

/// Los segundos desde 1970 en los que empieza cada test. Cada vez que se pregunta la hora, pasa
/// uno.
const START: u64 = 1_798_000_000;

/// Ejecuta un test con el reloj parado.
pub fn run(test: impl AsyncFnOnce(Arc<World>)) {
    let world = World::new();
    let mut runtime = tokio::runtime::Builder::new_current_thread();
    let runtime = runtime.enable_time().start_paused(true).build().unwrap();
    runtime.block_on(test(Arc::clone(&world)));
    // Lo que esté en otro hilo acaba antes de borrar la carpeta.
    world.let_go_all();
    runtime.shutdown_timeout(LIMIT);
}

pub struct World {
    folder: PathBuf,
    env: EnvVars,
    state: Mutex<Inside>,
    /// Para quien espera en un hilo.
    changed: Condvar,
    /// Para quien espera en una tarea.
    tick: watch::Sender<()>,
}

#[derive(Default)]
struct Inside {
    log: Vec<String>,
    held: BTreeSet<&'static str>,
    failing: BTreeMap<&'static str, usize>,
    clock: u64,
    last_terminal: u64,
    terminals: BTreeMap<TerminalId, mpsc::UnboundedSender<TermUpdate>>,
    trees: Vec<Listed>,
    /// Las carpetas principales de los repositorios, además de `repo`.
    repositories: Vec<PathBuf>,
    /// Cuántas consultas de git hay ahora, y las más que ha habido a la vez.
    asking: usize,
    most_asking: usize,
}

impl World {
    fn new() -> Arc<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("tg-gestor-{}-{number}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&folder);
        for name in ["repo", "suelta"] {
            fs::create_dir_all(folder.join(name)).unwrap();
        }
        // Git dice las rutas así, y la carpeta temporal puede tener enlaces o nombres cortos.
        let folder = crate::launch::real(folder);
        let env = [("CLAVE", "secreta"), ("DE_OTRO_AGENTE", "1")];
        let env = env.map(|(name, value)| (name.into(), value.into()));
        Arc::new(Self {
            folder,
            env: EnvVars::new(env.to_vec()),
            state: Mutex::default(),
            changed: Condvar::new(),
            tick: watch::Sender::default(),
        })
    }

    fn state(&self) -> MutexGuard<'_, Inside> {
        self.state.lock().unwrap()
    }

    /// Una carpeta de dentro.
    pub fn path(&self, name: &str) -> PathBuf {
        name.split('/')
            .fold(self.folder.clone(), |path, part| path.join(part))
    }

    /// La ruta contada desde aquí, con `/`.
    pub fn short(&self, path: &Path) -> String {
        let path = path.strip_prefix(&self.folder).unwrap_or(path);
        path.to_string_lossy().replace('\\', "/")
    }

    /// Una app nueva sobre esa carpeta, ya con las sesiones suyas.
    pub async fn app_in(self: &Arc<Self>, folder: &str) -> App {
        let mut app = self.start_in(folder);
        app.until("que sean suyas", |now| now.access == Access::Own)
            .await;
        app
    }

    pub async fn app(self: &Arc<Self>) -> App {
        self.app_in("sesiones").await
    }

    pub fn start_in(self: &Arc<Self>, folder: &str) -> App {
        let config = SessionsConfig {
            folder: self.path(folder),
            worktrees_root: self.path("wt"),
        };
        let agents: [Arc<dyn AgentAdapter>; 2] = [
            // Los ajustes solo admiten los agentes que se conocen.
            Arc::new(FakeAgent::new("claude-code", "El agente", true)),
            Arc::new(FakeAgent::new("codex", "El callado", false)),
        ];
        let terminals = FakeTerminals(Arc::clone(self));
        let manager = SessionManager::start(
            config,
            Arc::new(LoadedSettings::default()),
            agents.to_vec(),
            terminals,
            Arc::new(FakeOutside(Arc::clone(self))),
        );
        App {
            world: Arc::clone(self),
            watch: manager.subscribe(),
            manager,
        }
    }

    /// Lo que quedaría en el disco si la app muriera ahora: una copia en otra carpeta, sin que
    /// mande nadie en ella.
    pub fn copy_disk(&self, to: &str) {
        let to = self.path(to);
        fs::create_dir_all(&to).unwrap();
        let from = self.path("sesiones").join("sessions.json");
        if from.exists() {
            fs::copy(from, to.join("sessions.json")).unwrap();
        }
    }

    pub fn write_disk(&self, text: &str) {
        fs::create_dir_all(self.path("sesiones")).unwrap();
        fs::write(self.path("sesiones/sessions.json"), text).unwrap();
    }

    pub fn read_disk(&self) -> serde_json::Value {
        let text = fs::read(self.path("sesiones/sessions.json")).unwrap();
        serde_json::from_slice(&text).unwrap()
    }

    fn note(&self, call: impl Into<String>) {
        self.state().log.push(call.into());
        self.tick.send_replace(());
    }

    /// Las llamadas que empiezan así.
    pub fn calls(&self, start: &str) -> Vec<String> {
        let log = self.state().log.clone();
        log.into_iter()
            .filter(|call| call.starts_with(start))
            .collect()
    }

    /// Lo apuntado hasta ahora, menos lo que mira git de fondo, que va por su cuenta. Lo olvida.
    pub fn take_log(&self) -> Vec<String> {
        let log = std::mem::take(&mut self.state().log);
        let is_background = |call: &String| {
            let mut starts = ["status ", "changes ", "list", "repository "].iter();
            starts.any(|start| call.starts_with(start))
        };
        log.into_iter()
            .filter(|call| !is_background(call))
            .collect()
    }

    /// Espera a que haya tantas llamadas que empiecen así. No es para lo que tenga que esperar
    /// antes a un plazo: eso, con un `sleep` delante.
    pub async fn wait(&self, start: &str, count: usize) {
        let begin = std::time::Instant::now();
        while self.calls(start).len() < count {
            let log = self.state().log.clone();
            assert!(begin.elapsed() < LIMIT, "falta «{start}» en {log:#?}");
            // Puede estar en otro hilo, y con uno parado el reloj de tokio no corre solo. Va al
            // paso del de verdad: más deprisa, en una máquina cargada se pasarían los plazos.
            std::thread::sleep(Duration::from_millis(1));
            tokio::time::advance(Duration::from_millis(1)).await;
        }
    }

    /// Desde ahora, quien llegue a eso se para ahí.
    pub fn hold(&self, what: &'static str) {
        self.state().held.insert(what);
    }

    pub fn let_go(&self, what: &'static str) {
        self.state().held.remove(what);
        self.changed.notify_all();
        self.tick.send_replace(());
    }

    fn let_go_all(&self) {
        self.state().held.clear();
        self.changed.notify_all();
        self.tick.send_replace(());
    }

    /// Las próximas `times` veces, eso falla.
    pub fn fail(&self, what: &'static str, times: usize) {
        self.state().failing.insert(what, times);
    }

    /// Apunta una llamada desde un hilo que puede esperar, y da si tiene que ir bien.
    fn call(&self, what: &'static str, more: &str) -> bool {
        self.note(format!("{what} {more}").trim_end());
        let state = self.state();
        let is_held = |state: &mut Inside| state.held.contains(what);
        let waited = self.changed.wait_timeout_while(state, LIMIT, is_held);
        let (mut state, time) = waited.unwrap();
        let is_stuck = time.timed_out();
        let is_good = !must_fail(&mut state, what);
        // Soltándolo antes: los demás lo siguen usando.
        drop(state);
        assert!(!is_stuck, "nadie ha soltado «{what}»");
        is_good
    }

    /// Lo mismo, desde una tarea.
    async fn call_async(&self, what: &'static str, more: &str) -> bool {
        self.note(format!("{what} {more}").trim_end());
        let mut tick = self.tick.subscribe();
        while self.state().held.contains(what) {
            tick.changed().await.unwrap();
        }
        !must_fail(&mut self.state(), what)
    }

    fn now(&self) -> SystemTime {
        let mut state = self.state();
        state.clock += 1;
        SystemTime::UNIX_EPOCH + Duration::from_secs(START + state.clock)
    }

    /// El agente de ese terminal cuenta algo.
    pub fn send(&self, terminal: TerminalId, update: TermUpdate) {
        let _ = self.state().terminals[&terminal].send(update);
    }

    /// Un informe de cada, todos juntos. El identificador en blanco es el del propio agente.
    pub fn report(&self, terminal: TerminalId, reports: &[(&str, ProgramState)]) {
        let events = reports.iter().map(|&(id, state)| {
            TermEvent::ProgramStatus(ProgramStatus {
                state,
                kind: None,
                progress: None,
                id: id.to_owned(),
                app: "SECRETO".to_owned(),
                title: "SECRETO".to_owned(),
                message: "SECRETO".to_owned(),
            })
        });
        let update = TermUpdate {
            events: events.collect(),
            ..TermUpdate::default()
        };
        self.send(terminal, update);
    }

    /// El agente espera algo, y dice qué.
    pub fn ask_for(&self, terminal: TerminalId, kind: StatusKind) {
        let status = ProgramStatus {
            state: ProgramState::Blocked,
            kind: Some(kind),
            progress: None,
            id: String::new(),
            app: String::new(),
            title: String::new(),
            message: String::new(),
        };
        let update = TermUpdate {
            events: vec![TermEvent::ProgramStatus(status)],
            ..TermUpdate::default()
        };
        self.send(terminal, update);
    }

    /// El agente acaba con ese código, y no queda nada en el terminal.
    pub fn exit(&self, terminal: TerminalId, code: i32) {
        let update = TermUpdate {
            exit: Some(ProgramExit::Code(code)),
            output_ended: true,
            ..TermUpdate::default()
        };
        self.send(terminal, update);
    }

    /// Hay un worktree en ese estado, sin que lo haya creado ninguna app de aquí.
    pub fn put_tree(&self, name: &str, state: State) {
        let path = self.path("wt/repo").join(name);
        fs::create_dir_all(&path).unwrap();
        self.state().trees.push(self.listed(path, state));
    }

    /// El nombre de esa carpeta escrito de otra forma: con otras mayúsculas en Windows, y por un
    /// enlace en los demás.
    pub fn other_way(&self, name: &str) -> String {
        #[cfg(windows)]
        let other = name.to_uppercase();
        #[cfg(unix)]
        let other = {
            let other = format!("enlace a {}", name.replace('/', " "));
            std::os::unix::fs::symlink(self.path(name), self.path(&other)).unwrap();
            other
        };
        assert!(self.path(&other).is_dir());
        other
    }

    /// Desde ahora, esa carpeta es un repositorio.
    pub fn git_init(&self, name: &str) {
        self.state().repositories.push(self.path(name));
    }

    /// La copia de trabajo en la que está una carpeta, y la principal de su repositorio.
    fn checkout(&self, folder: &Path) -> Option<(PathBuf, PathBuf)> {
        let state = self.state();
        let trees = state
            .trees
            .iter()
            .map(|tree| (&tree.id.path, &tree.id.repo));
        let repository = self.path("repo");
        let mains = state.repositories.iter().chain([&repository]);
        let mut all = trees.chain(mains.map(|main| (main, main)));
        let found = all.find(|(root, _)| folder.starts_with(root));
        found.map(|(root, main)| (root.clone(), main.clone()))
    }

    pub fn set_tree(&self, name: &str, new: State) {
        let mut state = self.state();
        let mut trees = state.trees.iter_mut();
        trees
            .find(|tree| tree.id.path.ends_with(name))
            .unwrap()
            .state = new;
    }

    fn listed(&self, path: PathBuf, state: State) -> Listed {
        let name = path.file_name().unwrap().to_str().unwrap();
        Listed {
            head: Head {
                branch: Some(format!("termigod/{name}")),
                commit: None,
            },
            id: WorktreeId {
                repo: self.path("repo"),
                path,
            },
            state,
        }
    }

    pub fn most_asking(&self) -> usize {
        self.state().most_asking
    }
}

fn must_fail(state: &mut Inside, what: &str) -> bool {
    match state.failing.get_mut(what) {
        Some(times) if *times > 0 => {
            *times -= 1;
            true
        }
        _ => false,
    }
}

impl Drop for World {
    fn drop(&mut self) {
        // Un antivirus abre los archivos un momento.
        for _ in 0..50 {
            if fs::remove_dir_all(&self.folder).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Una app: su gestor, y lo que ve de él.
pub struct App {
    pub world: Arc<World>,
    pub manager: SessionManager<FakeTerminals>,
    pub watch: Watch,
}

impl App {
    /// Espera a que se vea algo.
    #[track_caller]
    pub fn until(
        &mut self,
        what: impl Into<String>,
        is_it: impl Fn(&Sessions) -> bool,
    ) -> impl Future<Output = Arc<Sessions>> {
        let caller = std::panic::Location::caller();
        let what = what.into();
        async move {
            let mut now = self.watch.now();
            let wait = async {
                while !is_it(&now) {
                    now = self.watch.changed().await.unwrap();
                }
            };
            // Una hora del reloj parado: si no queda nada que hacer, pasa en el acto.
            let is_seen = tokio::time::timeout(Duration::from_secs(3600), wait).await;
            assert!(is_seen.is_ok(), "{caller}: no pasa {what}: {now:#?}");
            now
        }
    }

    /// Espera a que una sesión esté en esa fase.
    #[track_caller]
    pub fn until_phase(&mut self, id: u64, phase: Phase) -> impl Future<Output = SessionInfo> {
        let id = SessionId::new(id);
        let wanted = phase.clone();
        let seen = self.until(format!("{phase:?}"), move |now| {
            now.get(id).is_some_and(|session| session.phase == wanted)
        });
        async move { seen.await.get(id).unwrap().clone() }
    }

    #[track_caller]
    pub fn info(&mut self, id: u64) -> SessionInfo {
        let now = self.watch.now();
        now.get(SessionId::new(id)).unwrap().clone()
    }

    /// Deja que acabe todo lo que se esté haciendo, sin que pase ningún plazo de los largos.
    pub async fn settle(&self) {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }

    /// Lo mismo cuando algo está parado en un hilo, que para también el reloj: un rato de verdad.
    /// Es solo para comprobar que algo **no** pasa.
    pub async fn settle_blocked(&self) {
        for _ in 0..50 {
            std::thread::sleep(Duration::from_millis(1));
            tokio::task::yield_now().await;
        }
    }

    /// Crea una en un worktree, y la da con el agente en marcha y en reposo.
    pub async fn create(&mut self, id: u64, name: &str) -> SessionInfo {
        let new = self.new_session(id, name);
        self.manager.create(new).await.unwrap();
        self.idle(id).await
    }

    /// El agente de una dice que está en reposo.
    pub async fn idle(&mut self, id: u64) -> SessionInfo {
        let terminal = self.info(id).terminal.unwrap();
        self.world.report(terminal, &[("", ProgramState::Idle)]);
        self.until_phase(id, Phase::Agent(SessionState::Idle)).await
    }

    pub fn new_session(&self, id: u64, name: &str) -> NewSession {
        NewSession {
            id: SessionId::new(id),
            agent: AgentId::new("claude-code").unwrap(),
            name: name.to_owned(),
            folder: self.world.path("repo"),
            worktree: true,
            from: None,
        }
    }

    /// El usuario cambia en los ajustes la raíz de los worktrees.
    pub fn set_root(&self, name: &str) {
        let text = format!(
            "[worktrees]\nroot = '{}'\n",
            self.world.path(name).display()
        );
        let loaded = tg_settings::parse(text.as_bytes()).unwrap();
        assert_eq!(loaded.problems, []);
        self.manager.set_settings(Arc::new(loaded));
    }

    /// Una en la carpeta que elige el usuario.
    pub fn loose_session(&self, id: u64, folder: &str) -> NewSession {
        NewSession {
            folder: self.world.path(folder),
            worktree: false,
            ..self.new_session(id, "")
        }
    }

    /// Lo que hay de una sesión en el disco.
    pub fn saved(&self, id: u64) -> serde_json::Value {
        let disk = self.world.read_disk();
        let sessions = disk["sessions"].as_array().unwrap().iter();
        let mut sessions = sessions.filter(|session| session["id"] == id);
        sessions.next().cloned().unwrap_or_default()
    }
}

/// Un agente que sabe seguir una conversación de las dos formas, o de ninguna.
struct FakeAgent {
    descriptor: AgentDescriptor,
    can_resume: bool,
}

impl FakeAgent {
    fn new(id: &str, name: &str, can_resume: bool) -> Self {
        Self {
            descriptor: AgentDescriptor {
                id: AgentId::new(id).unwrap(),
                name: name.to_owned(),
                auth: AuthPolicy::AgentOwned,
                minimum_version: AgentVersion::new(1, 0, 0),
                verified: false,
                paste_sign: None,
            },
            can_resume,
        }
    }
}

impl AgentAdapter for FakeAgent {
    fn descriptor(&self) -> &AgentDescriptor {
        &self.descriptor
    }

    fn capabilities(&self) -> AgentCaps {
        AgentCaps {
            reports_status: true,
            resumes_latest: self.can_resume,
            resumes_by_id: self.can_resume,
            review_comments: CommentMode::Paste,
        }
    }

    fn detect(
        &self,
        machine: &dyn Machine,
        chosen: Option<&Path>,
    ) -> Result<Installation, DetectError> {
        let name = chosen.unwrap_or(Path::new(self.descriptor.id.as_str()));
        let program = machine.find(name).ok_or(DetectError::NotInstalled)?;
        Ok(Installation {
            program,
            version: VersionCheck::Supported(AgentVersion::new(1, 2, 3)),
        })
    }

    fn plan(&self, request: &PlanRequest<'_>) -> LaunchPlan {
        let new = format!("c{}", request.random);
        let fresh = |opening| {
            (
                vec!["nueva".to_owned(), new.clone()],
                opening,
                Some(&new[..]),
            )
        };
        let (args, opening, conversation) = match request.start {
            Start::New => fresh(Opening::New),
            Start::Resume(previous) if previous.worked == Some(false) => fresh(Opening::New),
            Start::Resume(previous) => {
                let id = previous.conversation.map(ConversationId::as_str);
                let args = match id {
                    _ if !self.can_resume => None,
                    _ if previous.own_folder => Some(vec!["última".to_owned()]),
                    id => id.map(|id| vec!["seguir".to_owned(), id.to_owned()]),
                };
                match args {
                    Some(args) => (args, Opening::Resumed, id),
                    None => fresh(Opening::NotResumed),
                }
            }
        };
        let args = args.into_iter().map(OsString::from);
        LaunchPlan::Terminal(TerminalPlan {
            program: request.installation.program.clone(),
            args: args.chain(request.extra_args.iter().cloned()).collect(),
            cwd: request.cwd.to_owned(),
            env: EnvChanges {
                set: EnvVars::default(),
                unset: vec!["DE_OTRO_AGENTE".into()],
            },
            on_close: ClosePolicy::KillTree,
            exit: ExitRequest {
                steps: vec![
                    ExitStep::Press(ctrl_c()),
                    ExitStep::Wait(Duration::from_millis(400)),
                    ExitStep::Press(ctrl_c()),
                ],
                deadline: Duration::from_secs(3),
            },
            opening,
            conversation: conversation.map(|id| ConversationId::new(id).unwrap()),
        })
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

pub struct FakeTerminals(Arc<World>);

pub struct FakeUpdates(mpsc::UnboundedReceiver<TermUpdate>);

impl Updates for FakeUpdates {
    async fn next(&mut self) -> Option<TermUpdate> {
        self.0.recv().await
    }
}

impl Terminals for FakeTerminals {
    type Updates = FakeUpdates;

    async fn open(&self, launch: Launch) -> tg_term::Result<(TerminalId, FakeUpdates)> {
        let world = &self.0;
        assert_eq!(launch.on_close, ClosePolicy::KillTree);
        assert_eq!(launch.env.get("CLAVE").unwrap(), "secreta");
        assert_eq!(launch.env.get("DE_OTRO_AGENTE"), None);
        let args: Vec<_> = launch
            .args
            .iter()
            .map(|arg| arg.to_str().unwrap())
            .collect();
        let what = format!("{} en {}", args.join(" "), world.short(&launch.cwd));
        if !world.call_async("open", &what).await {
            return Err(tg_term::Error::new("abrir", "no quiere"));
        }
        let mut state = world.state();
        state.last_terminal += 1;
        let terminal = TerminalId::new(state.last_terminal);
        let (sender, receiver) = mpsc::unbounded_channel();
        state.terminals.insert(terminal, sender);
        Ok((terminal, FakeUpdates(receiver)))
    }

    async fn press(&self, terminal: TerminalId, key: KeyEvent) -> tg_term::Result<()> {
        assert_eq!(key, ctrl_c());
        if !self.0.call_async("press", &terminal.to_string()).await {
            // Es que este sale con esa tecla.
            self.0.exit(terminal, 0);
        }
        Ok(())
    }

    async fn close(&self, terminal: TerminalId) -> tg_term::Result<()> {
        if !self.0.call_async("close", &terminal.to_string()).await {
            return Err(tg_term::Error::closed("cerrar", "no existe"));
        }
        if must_fail(&mut self.0.state(), "kill") {
            // Sigue cerrándose, y ya dirá cómo acaba.
            return Err(tg_term::Error::new("cerrar", "algo no se deja matar"));
        }
        let update = TermUpdate {
            exit: Some(ProgramExit::Code(1)),
            output_ended: true,
            ended: true,
            ..TermUpdate::default()
        };
        self.0.send(terminal, update);
        Ok(())
    }
}

struct FakeOutside(Arc<World>);

struct FakeMachine(Arc<World>);

impl Machine for FakeMachine {
    fn find(&self, program: &Path) -> Option<PathBuf> {
        let name = program.to_str().unwrap();
        self.0
            .call("detect", name)
            .then(|| self.0.path("bin").join(name))
    }

    fn ask_version(&self, _: &Path) -> Option<String> {
        None
    }
}

fn git_error() -> tg_git::Error {
    // Es la única forma de tener uno sin lanzar git.
    tg_git::Git::find(Vec::new()).unwrap_err()
}

impl FakeOutside {
    /// Una consulta de git. Da si tiene que ir bien.
    fn ask(&self, what: &'static str, folder: &Path) -> tg_git::Result<()> {
        let world = &self.0;
        {
            let mut state = world.state();
            state.asking += 1;
            state.most_asking = state.most_asking.max(state.asking);
        }
        let is_good = world.call(what, &world.short(folder));
        world.state().asking -= 1;
        is_good.then_some(()).ok_or_else(git_error)
    }
}

impl Outside for FakeOutside {
    fn env(&self) -> &EnvVars {
        &self.0.env
    }

    fn now(&self) -> SystemTime {
        self.0.now()
    }

    fn random(&self) -> u128 {
        let mut state = self.0.state();
        state.clock += 1;
        state.clock.into()
    }

    fn machine(&self, without: &[PathBuf]) -> Box<dyn Machine> {
        let mut without: Vec<_> = without.iter().map(|path| self.0.short(path)).collect();
        without.sort();
        without.dedup();
        self.0.note(format!("without {}", without.join(" ")));
        Box::new(FakeMachine(Arc::clone(&self.0)))
    }

    /// Con «text» en los fallos, su carpeta principal no se puede guardar.
    fn repository(&self, folder: &Path) -> tg_git::Result<Option<Repository>> {
        if !self.0.call("repository", &self.0.short(folder)) {
            return Err(git_error());
        }
        let is_bad = must_fail(&mut self.0.state(), "text");
        let found = self.0.checkout(folder).map(|(root, main)| Repository {
            root,
            main: if is_bad { not_text(&main) } else { main },
            head: Head {
                branch: Some("main".to_owned()),
                commit: None,
            },
        });
        Ok(found)
    }

    fn branches(&self, _: &Path) -> tg_git::Result<Vec<Branch>> {
        if must_fail(&mut self.0.state(), "branches") {
            return Err(git_error());
        }
        Ok(vec![Branch {
            full_name: "refs/heads/main".to_owned(),
            commit: "0".to_owned(),
            upstream: None,
        }])
    }

    fn status(&self, folder: &Path, base: Base<'_>) -> tg_git::Result<WorktreeStatus> {
        self.ask("status", folder)?;
        let name = folder.file_name().unwrap().to_str().unwrap();
        Ok(WorktreeStatus {
            head: Head {
                branch: Some(format!("rama-de-{name}")),
                commit: None,
            },
            distance: match base {
                Base::Ref("refs/heads/main") => Some(Distance {
                    ahead: 2,
                    behind: 1,
                }),
                _ => None,
            },
        })
    }

    fn changes(&self, folder: &Path) -> tg_git::Result<usize> {
        self.ask("changes", folder)?;
        Ok(3)
    }

    fn worktrees(&self, root: &Path) -> tg_git::Result<Box<dyn WorktreeProvider>> {
        // Como el de verdad: la carpeta de cada uno sale sin enlaces.
        let root = crate::launch::real(root.to_owned());
        Ok(Box::new(FakeTrees(Arc::clone(&self.0), root)))
    }
}

/// Una ruta que no es de texto.
pub fn not_text(folder: &Path) -> PathBuf {
    #[cfg(windows)]
    let name = std::os::windows::ffi::OsStringExt::from_wide(&[0xD800]);
    #[cfg(unix)]
    let name = std::os::unix::ffi::OsStringExt::from_vec(vec![0xff]);
    let name: OsString = name;
    folder.join(name)
}

struct FakeTrees(Arc<World>, PathBuf);

impl FakeTrees {
    /// Como el de verdad: de fuera de su raíz no toca nada.
    fn check(&self, folder: &Path) -> tg_worktree::Result<()> {
        if folder.starts_with(&self.1) {
            return Ok(());
        }
        let why = "no está en la raíz".to_owned();
        Err(tg_worktree::Error::NotOurs(folder.to_owned(), why))
    }
}

impl WorktreeProvider for FakeTrees {
    /// La orden de preparación no se ejecuta: se apunta. Con «link» en los fallos, la raíz lleva
    /// por un enlace a una carpeta que no se puede guardar.
    fn create(
        &self,
        repo: &Path,
        task: &TaskSpec,
        stop: &AtomicBool,
    ) -> tg_worktree::Result<tg_worktree::Created> {
        let world = &self.0;
        let from = task.from.as_deref().unwrap_or("su rama");
        let mut what = format!("{} de {from} en {}", task.task, world.short(repo));
        if let Some(order) = &task.prepare {
            what += &format!(" con «{order}»");
        }
        if !world.call("create", &what) {
            return Err(tg_worktree::Error::NoCommits);
        }
        let path = self.1.join("repo").join(&task.task);
        fs::create_dir_all(&path).unwrap();
        let listed = world.listed(path.clone(), State::Ready);
        world.state().trees.push(listed);
        world.call("created", &task.task);
        let is_stopped = stop.load(Ordering::Relaxed);
        let is_bad = must_fail(&mut world.state(), "link");
        Ok(tg_worktree::Created {
            id: WorktreeId {
                repo: repo.to_owned(),
                path: if is_bad { not_text(&path) } else { path },
            },
            branch: format!("termigod/{}", task.task),
            commit: "0".to_owned(),
            warnings: vec![tg_worktree::Warning::SkippedHook],
            prepared: is_stopped.then(|| Prepared {
                end: PrepareEnd::Stopped,
                output: String::new(),
            }),
            in_use: InUse::nothing(),
        })
    }

    /// Lo que da es lo que había al pedirla, aunque se pare en «list». Con «lists» en los fallos
    /// no se puede mirar.
    fn list(&self, repo: &Path) -> tg_worktree::Result<Vec<Listed>> {
        let what = format!("{} en {}", self.0.short(repo), self.0.short(&self.1));
        let trees = self.0.state().trees.clone();
        let must_fail = must_fail(&mut self.0.state(), "lists");
        self.0.call("list", &what);
        if must_fail {
            return Err(tg_worktree::Error::Broken(repo.to_owned()));
        }
        let is_here = |tree: &Listed| tree.id.path.starts_with(&self.1);
        Ok(trees.into_iter().filter(is_here).collect())
    }

    /// Con «claim» en los fallos, otra ventana la está quitando.
    fn take(&self, id: &WorktreeId) -> tg_worktree::Result<InUse> {
        let is_good = self.0.call("take", &self.0.short(&id.path));
        self.check(&id.path)?;
        if must_fail(&mut self.0.state(), "claim") {
            return Err(tg_worktree::Error::InUse(id.path.clone()));
        }
        let broken = || tg_worktree::Error::Broken(id.path.clone());
        is_good.then(InUse::nothing).ok_or_else(broken)
    }

    fn status(&self, _: &WorktreeId, _: Base<'_>) -> tg_worktree::Result<WorktreeStatus> {
        unreachable!("se mira por la carpeta, con `Outside::status`")
    }

    fn changes(&self, _: &WorktreeId) -> tg_worktree::Result<Vec<tg_git::Change>> {
        unreachable!("se mira por la carpeta, con `Outside::changes`")
    }

    /// Con «remove» en los fallos hay algo que se perdería, y confirmándolo se quita. Con
    /// «open», un programa tiene algo abierto.
    fn remove(&self, id: &WorktreeId, mode: &RemoveMode) -> tg_worktree::Result<()> {
        self.check(&id.path)?;
        let (world, path) = (&self.0, id.path.clone());
        let how = match mode {
            RemoveMode::Safe => "sin perder",
            RemoveMode::Discard(_) => "confirmado",
        };
        let is_clean = world.call("remove", &format!("{} {how}", world.short(&path)));
        if must_fail(&mut world.state(), "open file") {
            return Err(tg_worktree::Error::Open(path));
        }
        if *mode == RemoveMode::Safe && !is_clean {
            let losses = [Loss::New("nota.txt".into())];
            return Err(tg_worktree::Error::WouldLose(losses.into_iter().collect()));
        }
        world.state().trees.retain(|tree| tree.id.path != path);
        if must_fail(&mut world.state(), "leave behind") {
            return Err(tg_worktree::Error::LeftBehind(path));
        }
        let _ = fs::remove_dir_all(path);
        Ok(())
    }
}
