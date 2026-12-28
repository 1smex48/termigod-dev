//! Las sesiones de agentes con un anfitrión y un mundo de mentira: el orden en que sale todo,
//! lo que se queda sin leer y el cierre. El camino de verdad está en `tests/sesiones/`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::time::SystemTime;

use tg_agent::{
    AgentAdapter, AgentId, EnvVars, Installation, LaunchPlan, Machine, Opening, PlanRequest, Start,
    VersionCheck,
};
use tg_git::{Base, Branch, Head};
use tg_pty::{ClosePolicy, CommandSpec};
use tg_sessions::{
    Access, Launch, NewSession, Phase, Removal, Repository, Resume, SessionInfo, Sessions, Stopped,
    Terminals as _,
};
use tg_types::{SessionId, SessionState};
use tg_vt::{ProgramState, ProgramStatus};
use tg_worktree::{RemoveMode, WorktreeId, WorktreeProvider, WorktreeStatus};

use super::*;
use crate::SessionCommand;
use crate::agents::terminals::AgentTerminals;
use crate::terminal::Shared;

/// Lo que cuenta un terminal cuyo programa ha salido bien y no ha dejado nada.
pub(super) fn exited() -> TermUpdate {
    TermUpdate {
        exit: Some(ProgramExit::Code(0)),
        output_ended: true,
        ..TermUpdate::default()
    }
}

/// Lo que cuenta un agente.
fn says(state: ProgramState) -> TermUpdate {
    let status = ProgramStatus {
        state,
        kind: None,
        progress: None,
        id: String::new(),
        app: "SECRETO".to_owned(),
        title: "SECRETO".to_owned(),
        message: "SECRETO".to_owned(),
    };
    TermUpdate {
        events: vec![TermEvent::ProgramStatus(status)],
        ..TermUpdate::default()
    }
}

/// Están los tres agentes, y hay un repositorio con un git que no hace nada.
struct FakeOutside {
    env: EnvVars,
    repository: PathBuf,
    /// Las raíces en las que se han querido mirar o hacer worktrees.
    roots: Arc<Mutex<BTreeSet<PathBuf>>>,
    control: Arc<Control>,
}

struct FakeMachine(Arc<Control>);

impl Machine for FakeMachine {
    fn find(&self, program: &Path) -> Option<PathBuf> {
        self.0.may_panic("buscar");
        Some(std::env::temp_dir().join(program))
    }

    fn ask_version(&self, _: &Path) -> Option<String> {
        let begin = Instant::now();
        while self.0.is_failing("contestar") && begin.elapsed() < LIMIT {
            std::thread::sleep(Duration::from_millis(1));
        }
        None
    }
}

impl Outside for FakeOutside {
    fn env(&self) -> &EnvVars {
        &self.env
    }

    fn now(&self) -> SystemTime {
        self.control.may_panic("reloj");
        SystemTime::now()
    }

    fn random(&self) -> u128 {
        7
    }

    fn machine(&self, _: &[PathBuf]) -> Box<dyn Machine> {
        Box::new(FakeMachine(Arc::clone(&self.control)))
    }

    fn repository(&self, folder: &Path) -> tg_git::Result<Option<Repository>> {
        let root = &self.repository;
        Ok((folder == root).then(|| Repository {
            root: root.clone(),
            main: root.clone(),
            head: Head {
                branch: Some("main".to_owned()),
                commit: None,
            },
        }))
    }

    fn branches(&self, _: &Path) -> tg_git::Result<Vec<Branch>> {
        Ok(Vec::new())
    }

    fn status(&self, _: &Path, _: Base<'_>) -> tg_git::Result<WorktreeStatus> {
        no_git()
    }

    fn changes(&self, _: &Path) -> tg_git::Result<usize> {
        no_git()
    }

    fn worktrees(&self, root: &Path) -> tg_git::Result<Box<dyn WorktreeProvider>> {
        self.roots.lock().unwrap().insert(root.to_owned());
        no_git()
    }
}

/// El error de una máquina sin git, que es el único que se puede montar desde aquí.
fn no_git<T>() -> tg_git::Result<T> {
    let found = tg_git::Git::find(Vec::new());
    Err(found.expect_err("sin `PATH` no hay git"))
}

/// Un núcleo con sus carpetas en una temporal, que se borra al soltarlo.
struct World {
    bench: Bench,
    folder: PathBuf,
    roots: Arc<Mutex<BTreeSet<PathBuf>>>,
    /// La última foto que ha llegado.
    photo: Arc<Sessions>,
    /// Lo demás que ha llegado, en orden, sin los cambios de los terminales.
    others: Vec<Event>,
}

impl Drop for World {
    fn drop(&mut self) {
        self.stop();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

/// La carpeta en la que están todas las suyas.
fn folder_of(config: &CoreConfig) -> PathBuf {
    config.layouts_dir.parent().unwrap().to_owned()
}

/// Una configuración con ese archivo de ajustes.
fn configured(settings: &str) -> CoreConfig {
    let config = config();
    write_settings(&config, settings);
    config
}

fn write_settings(config: &CoreConfig, settings: &str) {
    fs::create_dir_all(folder_of(config)).unwrap();
    fs::write(&config.settings_file, settings).unwrap();
}

impl World {
    /// Uno que ya lleva las sesiones, y son suyas.
    fn new() -> Self {
        Self::with(config(), patience(LIMIT))
    }

    fn with(config: CoreConfig, patience: Patience) -> Self {
        let mut world = Self::asleep(config, patience);
        world.send(SessionCommand::Load);
        world.until("que sean suyas", |world| world.photo.access == Access::Own);
        world
    }

    /// Uno al que nadie ha preguntado por ellas.
    fn asleep(config: CoreConfig, patience: Patience) -> Self {
        let folder = folder_of(&config);
        let repository = folder.join("repo");
        fs::create_dir_all(&repository).unwrap();
        let control = Arc::new(Control::default());
        let host = Fake {
            control: Arc::clone(&control),
            last_id: AtomicU64::new(0),
        };
        let roots: Arc<Mutex<BTreeSet<_>>> = Arc::default();
        let (seen, watched) = (Arc::clone(&roots), Arc::clone(&control));
        let new_outside = move |env| -> Arc<dyn Outside> {
            watched.may_panic("empezar");
            Arc::new(FakeOutside {
                env,
                repository,
                roots: seen,
                control: watched,
            })
        };
        let core = CoreHandle::start_with(config, patience, move |_| Ok(host), new_outside);
        let core = core.unwrap();
        let mut events = core.subscribe();
        assert!(matches!(next(&mut events), Some(Event::Settings(_))));
        Self {
            bench: Bench {
                core: Some(core),
                events,
                control,
            },
            folder,
            roots,
            photo: Arc::default(),
            others: Vec::new(),
        }
    }

    /// Suelta el núcleo y espera a que acabe.
    fn stop(&mut self) {
        if self.bench.core.take().is_some() {
            while next(&mut self.bench.events).is_some_and(|event| event != Event::Stopped) {}
        }
    }

    fn send(&self, command: SessionCommand) {
        self.bench.core().send(Command::Session(command));
    }

    /// Lee el siguiente evento y lo apunta.
    fn read(&mut self) -> Event {
        let event = next(&mut self.bench.events).expect("se ha parado");
        match &event {
            Event::Sessions(photo) => self.photo = Arc::clone(photo),
            Event::Updated { .. } => {}
            other => self.others.push(other.clone()),
        }
        event
    }

    #[track_caller]
    fn until(&mut self, what: &str, is_it: impl Fn(&Self) -> bool) {
        let start = Instant::now();
        while !is_it(self) {
            self.read();
            let is_late = start.elapsed() > LIMIT;
            assert!(
                !is_late,
                "no pasa {what}: {:?} {:?}",
                self.others, self.photo
            );
        }
    }

    /// Todo lo pedido hasta ahora está hecho, y lo que haya contado, leído.
    #[track_caller]
    fn settle(&mut self) {
        let nowhere = self.folder.join("no está");
        let folder = nowhere.clone();
        self.send(SessionCommand::LookAt { folder });
        let is_answer = move |event: &Event| matches!(event, Event::FolderLooked { folder, .. } if *folder == nowhere);
        self.until("la respuesta", |world| world.others.iter().any(&is_answer));
        self.others.retain(|event| !is_answer(event));
    }

    fn info(&self, id: SessionId) -> &SessionInfo {
        self.photo.get(id).expect("no está en la foto")
    }

    fn terminal(&self, id: SessionId) -> Option<TerminalId> {
        self.photo.get(id)?.terminal
    }

    /// Pide crear una en la carpeta de todo, con lo que cambie `change`, y no espera.
    fn ask_to_create(&self, change: impl FnOnce(&mut NewSession)) -> SessionId {
        let id = self.bench.core().new_session_id();
        let mut new = NewSession {
            id,
            agent: AgentId::new("claude-code").unwrap(),
            name: "tarea".to_owned(),
            folder: self.folder.clone(),
            worktree: false,
            from: None,
        };
        change(&mut new);
        self.send(SessionCommand::Create(new));
        id
    }

    /// Crea una y espera a que se conteste.
    #[track_caller]
    fn create(&mut self) -> SessionId {
        let id = self.ask_to_create(|_| {});
        let is_created = |event: &Event| matches!(event, Event::SessionCreated { session, .. } if *session == id);
        self.until("que se cree", |world| world.others.iter().any(is_created));
        self.others.retain(|event| !is_created(event));
        id
    }

    /// La para, la reanuda y espera a que esté otra vez en marcha.
    #[track_caller]
    fn relaunch(&mut self, id: SessionId, what: Resume) {
        self.send(SessionCommand::Stop { session: id });
        self.until("que pare", |world| world.terminal(id).is_none());
        self.until("que se pueda", |world| world.info(id).can.resume);
        self.send(SessionCommand::Resume { session: id, what });
        self.until("que tenga otro", |world| world.terminal(id).is_some());
        self.settle();
    }

    /// Con qué argumentos se abrió lo último que se ha abierto.
    fn last_args(&self) -> Vec<String> {
        let specs = self.bench.control.specs.lock().unwrap();
        let CommandSpec::Args { args, .. } = &specs.last().unwrap().spawn.command else {
            panic!("{specs:?}")
        };
        let args = args.iter().map(|arg| arg.to_str().unwrap().to_owned());
        args.collect()
    }

    fn show(&self, sessions: &[SessionId], in_front: bool) {
        let sessions = sessions.to_vec();
        self.send(SessionCommand::Show { sessions, in_front });
    }

    /// Lo que cuenta el agente que se abrió en el lugar `number`, empezando por cero.
    fn tell(&self, number: u64, state: ProgramState) {
        let inside = TerminalId::new(FIRST_INSIDE + number);
        self.bench.control.tell(inside, says(state));
    }

    #[track_caller]
    fn until_state(&mut self, id: SessionId, state: SessionState) {
        self.until("el estado", |world| {
            let info = world.photo.get(id);
            info.is_some_and(|info| info.phase == Phase::Agent(state))
        });
    }

    fn opened(&self) -> Vec<TerminalId> {
        let opened = self.others.iter().filter_map(|event| match event {
            Event::Opened { terminal, .. } => Some(*terminal),
            _ => None,
        });
        opened.collect()
    }

    fn count(&self, start: &str) -> usize {
        self.bench.control.count(start)
    }
}

/// El primer número que da el anfitrión de mentira.
const FIRST_INSIDE: u64 = 100;

const ENDED_WELL: SessionState = SessionState::Ended { exit_code: Some(0) };

/// La app de hoy no enseña sesiones: no le aparece ninguna carpeta, ni bloquea nada.
#[test]
fn hasta_que_alguien_pregunta_no_se_toca_nada() {
    let mut world = World::asleep(config(), patience(LIMIT));
    let sessions = world.folder.join("sessions");
    let mut late = world.bench.late();
    assert!(matches!(late.next(), Some(Event::Settings(_))));
    world.bench.core().send(Command::DetectShells);
    assert!(matches!(late.next(), Some(Event::Shells(_))));
    assert!(matches!(world.read(), Event::Shells(_)));
    assert!(!sessions.exists());

    // Con la primera orden, la que sea. La primera foto dice que se están leyendo.
    world.show(&[], true);
    assert_eq!(late.next(), Some(Event::Sessions(Arc::default())));
    world.until("que sean suyas", |world| world.photo.access == Access::Own);
    assert!(sessions.is_dir());
    // Quien llega ahora la recibe detrás de los ajustes.
    let mut late = world.bench.late();
    assert!(matches!(late.next(), Some(Event::Settings(_))));
    let photo = Arc::clone(&world.photo);
    assert_eq!(late.next(), Some(Event::Sessions(photo)));
}

/// Una vista busca de qué panel es una pantalla por la sesión que tiene ese terminal. Si la
/// foto llegara después, no lo encontraría y la tiraría.
#[test]
fn la_foto_va_delante_de_la_pantalla_y_de_la_respuesta() {
    let mut world = World::new();
    for _ in 0..20 {
        let before = world.bench.core().new_terminal_id();
        // Que se enseñe se puede pedir antes de que esté.
        let id = world.ask_to_create(|_| {});
        world.show(&[id], false);
        let (mut has_opened, mut has_answered) = (false, false);
        while !(has_opened && has_answered) {
            match world.read() {
                Event::Opened { terminal, .. } => {
                    assert_eq!(world.terminal(id), Some(terminal));
                    // Los números salen del mismo sitio que los de la interfaz.
                    let after = world.bench.core().new_terminal_id();
                    assert!(before < terminal && terminal < after);
                    has_opened = true;
                }
                Event::SessionCreated { session, .. } => {
                    assert_eq!(session, id);
                    assert!(world.terminal(id).is_some());
                    has_answered = true;
                }
                Event::Sessions(_) | Event::Updated { .. } => {}
                other => panic!("{other:?}"),
            }
        }
    }
}

#[test]
fn solo_hacen_fotogramas_las_que_se_ensenan() {
    let mut world = World::new();
    let ids = [(); 3].map(|()| world.create());
    world.tell(0, ProgramState::Working);
    world.until_state(ids[0], SessionState::Working);
    world.settle();
    // Con las tres en marcha y una trabajando, nadie ha pedido ni una pantalla.
    assert_eq!(world.others, []);
    assert_eq!(world.count("siguiente"), 0);

    let terminals = ids.map(|id| world.terminal(id).unwrap());
    world.show(&ids[..2], false);
    world.until("las dos pantallas", |world| world.opened().len() == 2);
    assert_eq!(world.opened(), terminals[..2]);
    // Se teclea en ella como en cualquiera, y también en la que no se ve.
    for terminal in terminals {
        world.bench.paste(terminal, "hola");
    }
    world.bench.control.wait("escribe hola", 3);

    // Quien llega tarde recibe esas dos, con la foto delante.
    let mut late = world.bench.late();
    assert!(matches!(late.next(), Some(Event::Settings(_))));
    assert!(matches!(late.next(), Some(Event::Sessions(_))));
    late.opened(terminals[0]);
    late.opened(terminals[1]);
    drop(late);

    // Al dejar de enseñar la primera se dejan de hacer los suyos, y los de la otra no.
    world.others.clear();
    world.show(&ids[1..2], false);
    world.settle();
    let mut updated = Vec::new();
    while updated.len() < 20 {
        if let Event::Updated { terminal, .. } = world.read() {
            updated.push(terminal);
        }
    }
    assert!(updated.iter().all(|&one| one == terminals[1]));
    // De uno que no se ve no se cuenta ni que ha fallado una tecla.
    world.bench.paste(terminals[0], "lleno");
    world.bench.control.wait("escribe lleno", 1);
    world.settle();
    assert_eq!(world.others, []);
    // Y al volver llega otra pantalla, la de ese momento, y todo una sola vez.
    world.show(&ids[..2], false);
    world.until("la pantalla", |world| !world.opened().is_empty());
    assert_eq!(world.opened(), terminals[..1]);
    world.others.clear();
    world.bench.paste(terminals[0], "lleno");
    world.until("el error", |world| !world.others.is_empty());
    world.settle();
    assert_eq!(world.others.len(), 1, "{:?}", world.others);
}

/// Por mucho que pase, en el buzón de quien no lee hay una foto, una pantalla por sesión que
/// se enseñe y las respuestas, que tienen su tope.
#[test]
fn quien_no_lee_no_acumula_nada_haya_las_sesiones_que_haya() {
    const RELAUNCHES: u64 = 15;
    for count in [10, 50] {
        let mut world = World::new();
        let mut quiet = world.bench.late();
        let ids: Vec<_> = (0..count).map(|_| world.create()).collect();
        for round in 0..20 {
            world.show(&ids, false);
            world.show(&ids[..1], round % 2 == 0);
            for number in 0..count {
                world.tell(number, ProgramState::Working);
                world.tell(number, ProgramState::Idle);
            }
            // Que las órdenes no se junten todas al final.
            world.settle();
        }
        world.show(&ids, false);
        // Cada vez que se relanza una hay otro terminal, y del anterior no queda la pantalla.
        for _ in 0..RELAUNCHES {
            world.relaunch(ids[0], Resume::New);
        }
        for number in (1..count).chain([count + RELAUNCHES - 1]) {
            world.tell(number, ProgramState::Working);
        }
        world.until("que trabajen todas", |world| {
            let mut all = world.photo.list.iter();
            all.all(|info| info.phase == Phase::Agent(SessionState::Working))
        });
        world.settle();

        let mut unread: BTreeMap<&str, usize> = BTreeMap::new();
        let (mut last, mut opened) = (None, BTreeSet::new());
        // Una por sesión creada, y una por vuelta y por cada vez que se ha relanzado.
        let responses = ids.len() + 21 + RELAUNCHES as usize;
        loop {
            // La última le llega a la ventana un instante antes que a este: se espera, y detrás
            // no puede haber nada.
            let event = if unread.get("respuesta") == Some(&responses) {
                quiet.events.try_next()
            } else {
                next(&mut quiet.events)
            };
            let Some(event) = event else { break };
            let kind = match event {
                Event::Settings(_) => "ajustes",
                Event::Sessions(photo) => {
                    last = Some(photo);
                    "foto"
                }
                Event::Opened { terminal, .. } => {
                    opened.insert(terminal);
                    "pantalla"
                }
                // Con leer una pantalla se pide lo siguiente de ese terminal: solo cuenta lo que
                // había. Pero de uno sin pantalla no puede venir nada.
                Event::Updated { terminal, .. } => {
                    assert!(opened.contains(&terminal), "{terminal}");
                    continue;
                }
                Event::SessionCreated { .. } | Event::FolderLooked { .. } => "respuesta",
                other => panic!("{other:?}"),
            };
            *unread.entry(kind).or_default() += 1;
        }
        let expected = [
            ("ajustes", 1),
            ("foto", 1),
            ("pantalla", ids.len()),
            ("respuesta", responses),
        ];
        assert_eq!(unread, expected.into());
        assert_eq!(last, Some(Arc::clone(&world.photo)));
    }
}

/// Como el panel de una sesión es un panel de terminal, al cerrarlo mandaría esto.
#[test]
fn el_terminal_de_una_sesion_no_lo_cierra_la_interfaz() {
    let mut world = World::new();
    let id = world.create();
    let terminal = world.terminal(id).unwrap();
    world.bench.core().send(Command::Close { terminal });
    let detail = "es de una sesión de agente, que se para o se archiva";
    let request = Request::Close(terminal);
    world.bench.error(request, detail, false);
    assert_eq!(world.count("cierra"), 0);
    // Pararla, sí: se le pide antes que salga.
    world.send(SessionCommand::Stop { session: id });
    world.until("que pare", |world| world.terminal(id).is_none());
    let log = world.bench.control.log();
    let at = |call: &str| log.iter().position(|one| one == call).unwrap();
    assert!(at("tecla") < at("cierra"), "{log:?}");
    assert_eq!(world.info(id).phase, Phase::Agent(ENDED_WELL));
    // Y entonces ya no está, como uno cualquiera: cerrarlo otra vez no es un error.
    world.bench.core().send(Command::Close { terminal });
    world.bench.paste(terminal, "a");
    let request = Request::Input(terminal);
    world.bench.error(request, "ya está cerrado", true);
}

/// Se compara con un shell abierto a la vez: solo se distinguen en lo que tienen que
/// distinguirse.
#[test]
fn un_agente_se_abre_como_un_shell_pero_no_se_graba_y_muere_entero() {
    let mut config = configured(
        "[terminal]\nscrollback_lines = 77\n[input]\nwin32_input = false\n\
         [recording]\nenabled = true\n[agents.claude-code]\nargs = ['--de-mas']\n",
    );
    for (name, value) in [("CLAVE", "x"), ("WT_SESSION", "x"), ("CODEX_CI", "1")] {
        config.env.push((name.into(), value.into()));
    }
    let mut world = World::with(config, patience(LIMIT));
    let (size, cell_px) = (size(91), CellPixels::new(9, 18).unwrap());
    world.send(SessionCommand::SetSize { size, cell_px });
    world.create();
    let shell = world.bench.open(91);
    world.until("el shell", |world| world.opened() == [shell]);
    let specs = world.bench.control.specs.lock().unwrap().clone();
    let [agent, shell] = &specs[..] else {
        panic!("{specs:?}")
    };
    assert_eq!((agent.spawn.size, agent.cell_px), (size, cell_px));
    assert_eq!(agent.record_to, None);
    assert_eq!(agent.spawn.on_close, ClosePolicy::KillTree);
    assert!(shell.record_to.is_some());
    assert_eq!(shell.spawn.on_close, ClosePolicy::LeaveDetached);
    let CommandSpec::Args { args, .. } = &agent.spawn.command else {
        panic!("{agent:?}")
    };
    // Lo de más sale de los ajustes, que es el único sitio del que puede salir.
    assert_eq!(args.last().unwrap(), "--de-mas");
    let names: Vec<_> = agent.spawn.env.iter().map(|(name, _)| name).collect();
    assert!(names.iter().any(|&name| name == "CLAVE"), "{names:?}");
    for gone in ["WT_SESSION", "CODEX_CI"] {
        assert!(names.iter().all(|&name| name != gone), "{gone}");
    }
    // Todo lo demás es igual: el entorno, el historial, el teclado y el tema.
    let mut same = agent.clone();
    same.spawn.command = shell.spawn.command.clone();
    same.spawn.cwd = shell.spawn.cwd.clone();
    same.spawn.on_close = shell.spawn.on_close;
    same.record_to = shell.record_to.clone();
    same.cell_px = shell.cell_px;
    assert_eq!(same, *shell);
}

#[test]
fn lo_que_no_se_puede_de_una_sesion_se_dice_con_su_numero() {
    let mut world = World::new();
    let id = SessionId::new(7);
    let removal = Removal::Folder(RemoveMode::Safe);
    let what = Resume::Previous;
    for (command, request) in [
        (
            SessionCommand::Resume { session: id, what },
            Request::ResumeSession(id),
        ),
        (
            SessionCommand::Stop { session: id },
            Request::StopSession(id),
        ),
        (
            SessionCommand::Archive { session: id },
            Request::ArchiveSession(id),
        ),
        (
            SessionCommand::Remove {
                session: id,
                removal,
            },
            Request::RemoveSession(id),
        ),
    ] {
        world.send(command);
        let detail = format!("no existe la sesión {id}");
        // Es una orden que se ha cruzado con otra que la quitaba.
        world.bench.error(request, &detail, true);
        assert_eq!(request.session(), Some(id));
        assert_eq!(request.terminal(), None);
    }
    let nowhere = PathBuf::from("a medias");
    world.send(SessionCommand::RemoveLeftover {
        folder: WorktreeId {
            repo: nowhere.clone(),
            path: nowhere.clone(),
        },
        mode: RemoveMode::Safe,
    });
    let detail = "no existe la carpeta «a medias»";
    world.bench.error(Request::RemoveLeftover, detail, false);
    let id = world.ask_to_create(|new| new.folder = nowhere.clone());
    let detail = "«a medias» no es una ruta completa que se pueda guardar";
    let request = Request::CreateSession(id);
    world.bench.error(request, detail, false);
    // Qué carpeta era va en la respuesta, y no en un error suelto: pueden llegar cruzadas.
    let folder = nowhere.clone();
    world.send(SessionCommand::LookAt { folder });
    let looked = Event::FolderLooked {
        folder: nowhere,
        found: Err(detail.to_owned()),
    };
    assert_eq!(world.bench.next(), Some(looked));
    // Estas dos no tienen nada que contestar.
    world.send(SessionCommand::MarkSeen { session: id });
    world.send(SessionCommand::Refresh { session: id });
    world.settle();
    assert_eq!(world.others, []);
}

/// No se ha podido hacer porque él lo ha parado: ya lo sabe.
#[test]
fn que_el_usuario_pare_una_mientras_nace_no_es_un_error() {
    let mut world = World::new();
    world.bench.control.opens.send_replace(0);
    let id = world.ask_to_create(|_| {});
    world.bench.control.wait("abre", 1);
    world.send(SessionCommand::Stop { session: id });
    world.settle();
    world.bench.control.opens.send_replace(1);
    world.until("que no esté", |world| world.photo.get(id).is_none());
    world.settle();
    assert_eq!(world.others, []);
    // El que ha nacido mientras tanto se cierra.
    assert_eq!((world.count("abierto"), world.count("cierra")), (1, 1));

    // Y al volver a lanzar una, igual.
    world.bench.control.opens.send_replace(1);
    let id = world.create();
    let stop = SessionCommand::Stop { session: id };
    world.send(stop.clone());
    world.until("que pare", |world| world.terminal(id).is_none());
    let what = Resume::New;
    world.send(SessionCommand::Resume { session: id, what });
    world.bench.control.wait("abre", 3);
    world.send(stop);
    world.settle();
    world.bench.control.opens.send_replace(1);
    world.bench.control.wait("cierra", 3);
    world.until("que se deje", |world| world.info(id).can.resume);
    world.settle();
    assert_eq!(world.others, []);
}

/// El gestor no deja nunca de esperar a que se abra uno, pero entonces no se quedaría un agente
/// suelto que no conoce nadie.
#[test]
fn si_nadie_espera_a_que_se_abra_se_cierra() {
    let control = Arc::new(Control::default());
    control.opens.send_replace(0);
    let host = Fake {
        control: Arc::clone(&control),
        last_id: AtomicU64::new(0),
    };
    let terminals = AgentTerminals(Arc::new(Shared::with_host(Ok(host))));
    let launch = Launch {
        program: "agente".into(),
        args: Vec::new(),
        cwd: "carpeta".into(),
        env: EnvVars::default(),
        on_close: tg_agent::ClosePolicy::KillTree,
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    runtime.block_on(async {
        let opening = terminals.open(launch);
        let given_up = tokio::time::timeout(Duration::from_millis(1), opening).await;
        assert!(given_up.is_err());
        control.opens.send_replace(1);
        let start = Instant::now();
        while control.count("cierra") == 0 {
            assert!(start.elapsed() < LIMIT, "{:?}", control.log());
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    });
    assert_eq!(control.count("abierto"), 1);
}

/// La vista no tiene que pedir nada: sigue enseñando esa sesión.
#[test]
fn al_reanudar_llega_sola_la_pantalla_del_terminal_nuevo() {
    let mut world = World::new();
    let id = world.create();
    world.show(&[id], true);
    world.until("la pantalla", |world| world.opened().len() == 1);
    let first = world.terminal(id).unwrap();
    let stop = |world: &mut World| {
        world.send(SessionCommand::Stop { session: id });
        world.until("que pare", |world| world.terminal(id).is_none());
        world.settle();
        world.others.clear();
    };
    stop(&mut world);
    let what = Resume::New;
    world.send(SessionCommand::Resume { session: id, what });
    world.until("la otra pantalla", |world| world.opened().len() == 1);
    let second = world.terminal(id).unwrap();
    assert_ne!(second, first);
    assert_eq!(world.opened(), [second]);

    // Si no se puede, lo dice su fase, y también un error. El que se abrió no se queda.
    stop(&mut world);
    world.bench.control.fail("escuchar");
    world.send(SessionCommand::Resume { session: id, what });
    world.until("el error", |world| !world.others.is_empty());
    let expected = Error {
        request: Request::ResumeSession(id),
        detail: "ha fallado el terminal: no quiere".to_owned(),
        gone: false,
    };
    assert_eq!(world.others, [Event::Error(expected)]);
    let phase = &world.info(id).phase;
    assert!(
        matches!(phase, Phase::Stopped(Stopped::Failed(_))),
        "{phase:?}"
    );
    assert_eq!((world.count("abierto"), world.count("cierra")), (3, 3));
}

/// Qué conversación se abre lo elige el usuario, y no es lo mismo.
#[test]
fn se_sigue_la_conversacion_que_tenia_o_se_empieza_otra() {
    let mut world = World::new();
    let id = world.create();
    assert_eq!(world.info(id).opening, Some(Opening::New));
    // Sin haber trabajado no hay ninguna que seguir.
    world.tell(0, ProgramState::Working);
    world.until_state(id, SessionState::Working);
    let conversation = world.last_args()[1].clone();
    world.relaunch(id, Resume::Previous);
    assert_eq!(world.info(id).opening, Some(Opening::Resumed));
    assert_eq!(world.last_args(), ["--resume", &conversation]);
    world.relaunch(id, Resume::New);
    assert_eq!(world.info(id).opening, Some(Opening::New));
    assert_eq!(world.last_args()[0], "--session-id");
}

/// Archivar una en marcha es pararla bien y, además, apartarla.
#[test]
fn archivar_una_la_para_y_la_aparta() {
    let mut world = World::new();
    let ids = [(); 2].map(|()| world.create());
    world.send(SessionCommand::Archive { session: ids[0] });
    world.until("que pare", |world| world.terminal(ids[0]).is_none());
    world.settle();
    assert_eq!(ids.map(|id| world.info(id).archived), [true, false]);
    assert!(world.terminal(ids[1]).is_some());
    let ending = ["tecla", "cierra"].map(|call| world.count(call));
    assert_eq!((ending, &world.others[..]), ([1, 1], &[][..]));
    // Pararla no la aparta.
    world.send(SessionCommand::Stop { session: ids[1] });
    world.until("que pare", |world| world.terminal(ids[1]).is_none());
    assert!(!world.info(ids[1]).archived);
}

/// La interfaz puede abrir un shell con un número que no ha pedido. El agente no se queda con
/// ese terminal, que es de otro: pararlo no lo pararía a él.
#[test]
fn un_numero_que_ya_ha_usado_la_interfaz_no_es_el_de_un_agente() {
    let mut world = World::new();
    let next = world.bench.core().new_terminal_id().get() + 1;
    let shells = [next, next + 1].map(TerminalId::new);
    for shell in shells {
        world.bench.open_as(shell, 91);
    }
    world.until("los shells", |world| world.opened().len() == 2);
    let id = world.create();
    let terminal = world.terminal(id).unwrap();
    assert!(!shells.contains(&terminal), "{terminal}");
    world.bench.paste(terminal, "hola");
    world.bench.control.wait("escribe hola", 1);
    world.send(SessionCommand::Stop { session: id });
    world.until("que pare", |world| world.terminal(id).is_none());
    assert_eq!(world.info(id).phase, Phase::Agent(ENDED_WELL));
    assert_eq!((world.count("tecla"), world.count("cierra")), (1, 1));
}

/// Si no se dijera, quien espera una respuesta la esperaría siempre. Se cae al empezar, o con
/// una sesión en marcha.
#[test]
fn si_se_cae_quien_lleva_las_sesiones_se_dice_y_se_contesta_a_todo() {
    let detail = "ha fallado Termigod; ciérralo y vuelve a abrirlo";
    let failed = |request| {
        Event::Error(Error {
            request,
            detail: detail.to_owned(),
            gone: false,
        })
    };
    for at_start in [true, false] {
        let mut world = if at_start {
            World::asleep(config(), patience(LIMIT))
        } else {
            let mut world = World::new();
            world.create();
            world
        };
        let what = if at_start { "empezar" } else { "reloj" };
        world.bench.control.fail(what);
        // Lo que se está haciendo al caerse queda dicho con que se ha caído. Lo de detrás puede
        // estar ya pedido, o pedirse después.
        world.send(if at_start {
            SessionCommand::Load
        } else {
            let (session, what) = (SessionId::new(7), Resume::New);
            SessionCommand::Resume { session, what }
        });
        let created = world.ask_to_create(|_| {});
        let session = SessionId::new(7);
        let folder = world.folder.clone();
        world.show(&[session], true);
        world.send(SessionCommand::Stop { session });
        world.send(SessionCommand::FindAgents);
        world.send(SessionCommand::LookAt {
            folder: folder.clone(),
        });
        let is_last = |event: &Event| matches!(event, Event::FolderLooked { .. });
        world.until("la respuesta", |world| world.others.iter().any(is_last));
        let mut expected = vec![failed(Request::LoadSessions)];
        // En el primer caso esta orden se quedó en la cola.
        expected.extend(at_start.then(|| failed(Request::LoadSessions)));
        expected.extend([
            failed(Request::CreateSession(created)),
            failed(Request::StopSession(session)),
            failed(Request::LoadSessions),
            Event::FolderLooked {
                folder,
                found: Err(detail.to_owned()),
            },
        ]);
        assert_eq!(world.others, expected, "{what}");

        // A quien llega después también, y lo demás sigue.
        let mut late = world.bench.late();
        assert!(matches!(late.next(), Some(Event::Settings(_))));
        assert_eq!(late.next(), Some(failed(Request::LoadSessions)));
        world.others.clear();
        let shell = world.bench.open(91);
        world.until("el shell", |world| world.opened() == [shell]);
        // Y al cerrar no se queda nada en marcha: los agentes los cierra el anfitrión.
        world.stop();
        assert_eq!(world.count("cerrado"), 1);
    }
}

/// Con la ventana delante, lo que se está enseñando está visto.
#[test]
fn lo_que_acaba_a_la_vista_no_queda_por_revisar() {
    let mut world = World::new();
    let ids = [(); 2].map(|()| world.create());
    let review = SessionState::ReadyForReview { failed: false };
    for (in_front, state) in [(true, SessionState::Idle), (false, review)] {
        world.show(&ids[..1], in_front);
        // Lo que cuenta un agente no va por el mismo sitio, y podría adelantar a la orden.
        world.settle();
        for number in 0..2 {
            world.tell(number, ProgramState::Working);
        }
        for id in ids {
            world.until_state(id, SessionState::Working);
        }
        for number in 0..2 {
            world.tell(number, ProgramState::Done);
        }
        world.until_state(ids[1], review);
        world.until_state(ids[0], state);
    }
    world.send(SessionCommand::MarkSeen { session: ids[1] });
    world.until_state(ids[1], SessionState::Idle);
    world.show(&ids[..1], true);
    world.until_state(ids[0], SessionState::Idle);
}

#[test]
fn se_reanudan_una_vez_y_solo_si_lo_dicen_los_ajustes() {
    let resume = |resume: bool| format!("[sessions]\nresume_on_start = {resume}\n");
    let config = configured(&resume(true));
    // La carpeta la borra el último.
    let mut first = World::with(config.clone(), patience(LIMIT));
    let id = first.create();
    // Cerrar la app no es pararla.
    first.stop();

    write_settings(&config, &resume(false));
    let mut second = World::with(config.clone(), patience(LIMIT));
    second.send(SessionCommand::Restore);
    second.settle();
    assert_eq!(second.info(id).phase, Phase::Stopped(Stopped::Closed));
    second.stop();

    write_settings(&config, &resume(true));
    let mut third = World::with(config, patience(LIMIT));
    // No arranca, y sigue constando en marcha: la próxima vez que se abra la app se vuelve a
    // intentar. Hasta entonces no, aunque se pida otra vez, como al abrir otra ventana.
    third.bench.control.fail("escuchar");
    let has_failed = |world: &World| {
        let phase = world.photo.get(id).map(|info| &info.phase);
        matches!(phase, Some(Phase::Stopped(Stopped::Failed(_))))
    };
    for _ in 0..2 {
        third.send(SessionCommand::Restore);
        third.until("que falle", has_failed);
        third.settle();
        assert!(has_failed(&third), "{:?}", third.photo);
    }
    assert_eq!(third.count("abierto"), 1);
}

/// Una app con lo suyo aparte no usa la raíz del usuario, aunque lea sus ajustes: vería ahí
/// las carpetas de sus sesiones, y ofrecería quitarlas.
#[test]
fn la_raiz_de_los_worktrees_puede_no_depender_de_los_ajustes() {
    for is_fixed in [false, true] {
        let mut config = config();
        let folder = folder_of(&config);
        let settings = |name: &str| {
            let root = folder.join(name);
            format!("[worktrees]\nroot = '{}'\n", root.display())
        };
        let own = folder.join("la suya");
        if is_fixed {
            config.worktrees_root = WorktreesRoot::Always(own.clone());
        }
        write_settings(&config, &settings("la del usuario"));
        let mut world = World::with(config.clone(), patience(LIMIT));
        let create = |world: &mut World| {
            let repo = folder.join("repo");
            let id = world.ask_to_create(|new| (new.folder, new.worktree) = (repo, true));
            let request = Request::CreateSession(id);
            world.until("el error de git", |world| {
                let mut all = world.others.iter();
                all.any(|event| matches!(event, Event::Error(error) if error.request == request))
            });
        };
        // Al arrancar, y cuando cambian. A la interfaz le llegan los del archivo, tal cual.
        create(&mut world);
        write_settings(&config, &settings("otra del usuario"));
        let other = folder.join("otra del usuario");
        world.until("los ajustes", |world| {
            world.others.iter().any(|event| {
                let Event::Settings(loaded) = event else {
                    return false;
                };
                let root = loaded.settings.worktrees.root.as_ref();
                root.is_some_and(|root| root.as_path() == other)
            })
        });
        create(&mut world);
        let expected = if is_fixed {
            BTreeSet::from([own])
        } else {
            BTreeSet::from([folder.join("la del usuario"), other])
        };
        assert_eq!(*world.roots.lock().unwrap(), expected);
    }
}

/// Buscarlos ejecuta cada uno, y dos vistas pueden pedirlo a la vez.
#[test]
fn los_agentes_se_buscan_una_vez_para_todos() {
    let mut world = World::new();
    // Si acabara antes de que lleguen las tres, la siguiente sería otra búsqueda.
    world.bench.control.fail("contestar");
    for _ in 0..3 {
        world.send(SessionCommand::FindAgents);
    }
    world.settle();
    assert_eq!(world.others, []);
    world.bench.control.mend("contestar");
    world.until("los agentes", |world| !world.others.is_empty());
    world.settle();
    let [Event::Agents(found)] = &world.others[..] else {
        panic!("{:?}", world.others)
    };
    let names: Vec<_> = found.iter().map(|one| &one.agent.name[..]).collect();
    assert_eq!(names, ["Claude Code", "Codex", "opencode"]);
    assert!(found.iter().all(|one| one.found.is_ok()));
    // Después, otra vez: el usuario puede haber instalado uno. También si algo se cae al
    // buscarlos, que se contesta igual, sin el que falle.
    world.bench.control.fail("buscar");
    for _ in 0..2 {
        world.others.clear();
        world.send(SessionCommand::FindAgents);
        world.until("los agentes", |world| !world.others.is_empty());
        assert_eq!(world.others, [Event::Agents(Vec::new())]);
    }
}

#[test]
fn nada_de_lo_que_escribe_un_agente_sale_en_los_eventos() {
    let mut world = World::new();
    let id = world.create();
    world.tell(0, ProgramState::Working);
    world.until_state(id, SessionState::Working);
    world.bench.control.fail("salir");
    let what = Resume::Previous;
    world.send(SessionCommand::Resume { session: id, what });
    world.until("el error", |world| !world.others.is_empty());
    let text = format!("{:?} {:?}", world.photo, world.others);
    assert!(!text.contains("SECRETO"), "{text}");
}

/// Al cerrar: a cada agente se le pide que salga, después se cierra su terminal y lo último es
/// el anfitrión. Mientras tanto no sale ninguna foto, porque un agente al que se le corta el
/// trabajo puede contar que ha terminado, y la interfaz avisaría de ello.
#[test]
fn al_cerrar_se_les_pide_que_salgan_y_no_sale_ninguna_foto() {
    let mut world = World::new();
    let ids = [(); 3].map(|()| world.create());
    for number in 0..3 {
        world.tell(number, ProgramState::Working);
    }
    for id in ids {
        world.until_state(id, SessionState::Working);
    }
    world.settle();
    world.bench.core().send(Command::Quit);
    let events = &mut world.bench.events;
    let rest: Vec<_> = std::iter::from_fn(|| next(events)).collect();
    assert_eq!(rest, [Event::Stopped]);
    let log = world.bench.control.log();
    let start = log.iter().position(|call| call == "tecla").unwrap();
    let mut ending = log[start..].to_vec();
    assert_eq!(ending[6..], ["cerrando", "cerrado"]);
    ending[..6].sort();
    assert_eq!(ending[..3], ["cierra", "cierra", "cierra"]);
    assert_eq!(ending[3..6], ["tecla", "tecla", "tecla"]);
    // Quedan guardadas, y en marcha para la próxima vez.
    let saved = world.folder.join("sessions").join("sessions.json");
    let saved = fs::read_to_string(saved).unwrap();
    assert_eq!(saved.matches("\"running\": true").count(), 3, "{saved}");
}

/// Si uno no se deja matar no se espera siempre: lo que queda lo cierra el anfitrión. Y las
/// sesiones no se sueltan para otra app mientras viva este proceso, porque lanzaría otro
/// agente en la misma conversación.
#[test]
fn si_un_agente_no_muere_se_cierra_igual_y_no_se_sueltan_las_sesiones() {
    let config = config();
    let patience = Patience {
        terminal: LIMIT,
        agents: Duration::from_millis(100),
    };
    let mut world = World::with(config.clone(), patience);
    let id = world.create();
    world.bench.control.fail("salir");
    world.bench.control.fail("morir");
    world.stop();
    // Ni siquiera han pasado los tres segundos que le da la definición para salir: el gestor
    // no ha llegado a cerrar su terminal, y lo cierra el anfitrión.
    let ending = ["tecla", "cierra", "cerrado"].map(|call| world.count(call));
    assert_eq!((ending[1], ending[2]), (0, 1), "{ending:?}");

    let mut other = World::asleep(config, patience);
    other.send(SessionCommand::Load);
    other.until("que las tenga otra", |world| {
        world.photo.access == Access::OtherApp
    });
    assert!(!other.info(id).can.resume);
}

/// Lo que se le da a cada agente para salir cabe de sobra en lo que se espera a todos. Y lo que
/// tarda todo es lo que dicen las notas 0010 y 0014: `tg-app` espera eso y un poco más.
#[test]
fn la_paciencia_al_cerrar_es_mayor_que_la_de_cada_agente() {
    assert_eq!(crate::MAX_CLOSE, Duration::from_secs(35));
    let installation = Installation {
        program: "x".into(),
        version: VersionCheck::NoAnswer,
    };
    for agent in tg_agent_pty::agents().unwrap() {
        let LaunchPlan::Terminal(plan) = agent.plan(&PlanRequest {
            installation: &installation,
            cwd: Path::new("x"),
            start: Start::New,
            env: &EnvVars::default(),
            extra_args: &[],
            random: 0,
        });
        assert!(plan.exit.deadline * 2 < Patience::default().agents);
    }
}
