//! Un pseudoterminal con un programa dentro, casi siempre `fake-agent`, lo que
//! se mira de él y la forma de no dejar nada vivo, tampoco cuando el test falla.

use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use tg_pty::{ClosePolicy, CommandSpec, ConptySystem, GlyphWidth, GridSize, Pty, PtySystem};
use tg_pty::{Result, SpawnSpec};
use tg_testkit::fake_agent::{
    self, EXIT_EXPIRED, LIFETIME_MS, LIFETIME_VAR, Report, Script, ScriptFile, reports,
};
use tg_testkit::show;
use windows_sys::Win32::Foundation::{
    DBG_CONTINUE, DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE, INVALID_HANDLE_VALUE,
    WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::Diagnostics::Debug::{
    ContinueDebugEvent, DEBUG_EVENT, DebugActiveProcess, DebugActiveProcessStop,
    LOAD_DLL_DEBUG_EVENT, WaitForDebugEvent,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, GetCurrentProcess, GetExitCodeProcess, GetProcessId, OpenProcess, OpenThread,
    PROCESS_DUP_HANDLE, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    QueryFullProcessImageNameW, ResumeThread, SuspendThread, THREAD_SUSPEND_RESUME,
    TerminateProcess, WaitForSingleObject,
};

/// Lo que se espera a algo que tiene que pasar. Es largo para que una máquina
/// cargada no haga fallar el test; cuando todo va bien no se nota.
///
/// Es la mitad de lo que vive `fake-agent` como mucho. Si fuera lo mismo, un
/// programa que nadie mata acabaría solo justo antes de que venciera la espera,
/// y el test pasaría.
pub const LIMIT: Duration = Duration::from_secs(60);
const _: () = assert!(LIMIT.as_millis() * 2 <= LIFETIME_MS as u128);

/// `STATUS_CONTROL_C_EXIT`, el código de lo que acaba por un aviso de la
/// consola, sea Ctrl+C o el de cierre, sin hacer nada con él.
pub const BY_CONSOLE: i32 = 0xc000_013a_u32 as i32;

/// El código de lo que se mata con el árbol.
pub const KILLED: i32 = 1;

/// Lo que no puede tardar una llamada que no bloquea, tampoco en una máquina
/// cargada.
pub const AT_ONCE: Duration = Duration::from_secs(1);

/// La carpeta del par, donde lo deja `cargo xtask fetch-native`.
pub fn pair_dir() -> PathBuf {
    // `crates/core/tg-pty`.
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .unwrap();
    root.join("target/native/conpty-1.25.261109001")
}

pub fn system() -> ConptySystem {
    ConptySystem::load(&pair_dir()).unwrap()
}

/// El entorno de este proceso, sin acortarle la vida a `fake-agent` ni a sus
/// hijos: ver [`LIMIT`].
pub fn environment() -> Vec<(OsString, OsString)> {
    std::env::vars_os()
        .filter(|(name, _)| name != LIFETIME_VAR)
        .collect()
}

/// Escribe hasta que sea un error.
pub fn wait_write_error(writer: &mut dyn Write) {
    let start = Instant::now();
    while writer.write_all(b"a").is_ok() {
        assert!(start.elapsed() < LIMIT, "se sigue pudiendo escribir");
        thread::sleep(Duration::from_millis(2));
    }
}

/// Lo que devuelve `action`, que no puede pararse a esperar a nadie. El plazo es
/// largo por si la máquina va cargada: lo que se para aquí no vuelve nunca.
pub fn without_blocking<T: Send + 'static>(action: impl FnOnce() -> T + Send + 'static) -> T {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || sender.send(action()));
    receiver.recv_timeout(Duration::from_secs(20)).unwrap()
}

/// Lo normal para lanzar `command`: 80 por 24, por grafemas y matando el árbol
/// al cerrar.
pub fn spec(command: CommandSpec) -> SpawnSpec {
    SpawnSpec {
        command,
        cwd: std::env::temp_dir(),
        env: environment(),
        size: GridSize::new(80, 24).unwrap(),
        glyph_width: GlyphWidth::Grapheme,
        on_close: ClosePolicy::KillTree,
    }
}

/// Lo que hay que lanzar para ejecutar `script`, en la carpeta del guion. El
/// archivo tiene que seguir ahí hasta que el programa lo lea.
pub fn spec_of(script: impl Into<Script>) -> (SpawnSpec, ScriptFile) {
    let file = script.into().save_temp().unwrap();
    let mut spec = spec(CommandSpec::Args {
        program: fake_agent::path().unwrap(),
        args: vec![file.name().into()],
    });
    spec.cwd = file.dir().to_owned();
    (spec, file)
}

/// Un programa en su pseudoterminal, con un hilo que guarda lo que pinta y
/// contesta como un terminal a las dos preguntas que hay que contestar siempre.
pub struct Session {
    pty: Option<Box<dyn Pty>>,
    writer: Writer,
    screen: Arc<Mutex<Screen>>,
    /// Despierta al lector cuando se quita [`Screen::limit`].
    resumed: Arc<Condvar>,
    reader: Option<JoinHandle<()>>,
    // Se suelta el último, cuando ningún proceso usa ya la carpeta.
    pub file: Option<ScriptFile>,
}

type Writer = Arc<Mutex<Option<Box<dyn Write + Send>>>>;

#[derive(Default)]
struct Screen {
    output: Vec<u8>,
    /// Con esta salida guardada, el lector deja de leer.
    limit: Option<usize>,
    ended: bool,
}

/// Cómo contesta el terminal a cada pregunta.
const ANSWERS: [(&[u8], &[u8]); 2] = [(b"\x1b[c", b"\x1b[?62;22c"), (b"\x1b[6n", b"\x1b[1;1R")];

impl Session {
    /// Lanza `script`.
    pub fn start(script: impl Into<Script>) -> Self {
        Self::start_with(script, |_| {})
    }

    /// Lo mismo, con lo que cambie `change`.
    pub fn start_with(script: impl Into<Script>, change: impl FnOnce(&mut SpawnSpec)) -> Self {
        let (mut spec, file) = spec_of(script);
        change(&mut spec);
        let mut session = Self::open(spec).unwrap();
        session.file = Some(file);
        session
    }

    pub fn open(spec: SpawnSpec) -> Result<Self> {
        let mut pty = system().spawn(spec)?;
        let writer = pty.take_writer()?;
        Ok(Self::read(pty, writer))
    }

    /// Empieza a leer de `pty`, cuyo escritor es `writer`.
    pub fn read(mut pty: Box<dyn Pty>, writer: Box<dyn Write + Send>) -> Self {
        let mut from = pty.take_reader().unwrap();
        let writer: Writer = Arc::new(Mutex::new(Some(writer)));
        let screen = Arc::new(Mutex::new(Screen::default()));
        let resumed = Arc::new(Condvar::new());
        let (into, answers) = (Arc::clone(&screen), Arc::clone(&writer));
        let wake = Arc::clone(&resumed);
        let reader = thread::spawn(move || {
            let mut buffer = vec![0; 64 * 1024];
            // Hasta dónde se ha mirado si hay preguntas.
            let mut looked = 0;
            loop {
                let count = from.read(&mut buffer).unwrap();
                let mut screen = into.lock().unwrap();
                if count == 0 {
                    screen.ended = true;
                    break;
                }
                screen.output.extend_from_slice(&buffer[..count]);
                while let Some((at, len, answer)) = question(&screen.output[looked..]) {
                    looked += at + len;
                    if let Some(writer) = &mut *answers.lock().unwrap() {
                        // Si está ya cerrado, no hay a quién contestar.
                        let _ = writer.write_all(answer);
                    }
                }
                // Una pregunta puede llegar partida.
                looked = looked.max(screen.output.len().saturating_sub(3));
                while screen
                    .limit
                    .is_some_and(|limit| screen.output.len() >= limit)
                {
                    screen = wake.wait(screen).unwrap();
                }
            }
        });
        Self {
            pty: Some(pty),
            writer,
            screen,
            resumed,
            reader: Some(reader),
            file: None,
        }
    }

    pub fn pty(&mut self) -> &mut dyn Pty {
        self.pty.as_deref_mut().unwrap()
    }

    /// Suelta el `Pty` y nada más.
    pub fn drop_pty(&mut self) {
        self.pty = None;
    }

    pub fn send(&self, bytes: &[u8]) {
        let mut writer = self.writer.lock().unwrap();
        writer.as_mut().unwrap().write_all(bytes).unwrap();
    }

    /// Espera a que escribir sea un error, porque ya no hay nadie.
    pub fn wait_input_gone(&self) {
        let mut writer = self.writer.lock().unwrap();
        wait_write_error(writer.as_mut().unwrap());
    }

    /// Suelta el escritor.
    pub fn close_input(&self) {
        *self.writer.lock().unwrap() = None;
    }

    /// Desde que lleguen `more` bytes más, nadie lee la salida.
    pub fn stop_reading_after(&self, more: usize) {
        let mut screen = self.screen.lock().unwrap();
        screen.limit = Some(screen.output.len() + more);
    }

    /// Espera a que el lector se pare donde dijo
    /// [`stop_reading_after`](Self::stop_reading_after).
    pub fn wait_not_reading(&self) {
        let limit = self.screen.lock().unwrap().limit.unwrap();
        self.wait_for("bastante salida", |output| {
            (output.len() >= limit).then_some(())
        });
    }

    /// Vuelve a leer.
    pub fn read_again(&self) {
        self.screen.lock().unwrap().limit = None;
        self.resumed.notify_all();
    }

    pub fn output(&self) -> Vec<u8> {
        self.screen.lock().unwrap().output.clone()
    }

    pub fn reports(&self) -> Vec<Report> {
        reports(&self.output())
    }

    /// Todo lo que `fake-agent` dice haber recibido, junto.
    pub fn received(&self) -> Vec<u8> {
        let bytes = self
            .reports()
            .into_iter()
            .filter_map(|report| match report {
                Report::Received(bytes) => Some(bytes),
                _ => None,
            });
        bytes.collect::<Vec<_>>().concat()
    }

    pub fn has_ended(&self) -> bool {
        self.screen.lock().unwrap().ended
    }

    /// Espera a que `ready` encuentre algo en la salida.
    pub fn wait_for<T>(&self, what: &str, ready: impl Fn(&[u8]) -> Option<T>) -> T {
        let start = Instant::now();
        loop {
            let ended = self.has_ended();
            let output = self.output();
            if let Some(found) = ready(&output) {
                return found;
            }
            assert!(
                start.elapsed() < LIMIT && !ended,
                "no llegó {what}{}; la salida es «{}»",
                if ended { " y ya no puede llegar" } else { "" },
                show(&output),
            );
            thread::sleep(Duration::from_millis(2));
        }
    }

    pub fn wait_text(&self, text: &str) {
        self.wait_for(text, |output| {
            contains(output, text.as_bytes()).then_some(())
        });
    }

    /// Espera el primer aviso del que `pick` saque algo.
    pub fn wait_report<T>(&self, what: &str, pick: impl Fn(&Report) -> Option<T>) -> T {
        self.wait_for(what, |output| reports(output).iter().find_map(&pick))
    }

    /// Espera a que `fake-agent` diga que lanzó un hijo, o el error que le dio.
    pub fn child_pid(&self) -> std::result::Result<u32, i32> {
        self.wait_report("el hijo", |report| match report {
            Report::Child(pid) => Some(Ok(*pid)),
            Report::ChildFailed(code) => Some(Err(*code)),
            _ => None,
        })
    }

    /// El hijo que lanzó `fake-agent`.
    pub fn child(&self) -> Watched {
        Watched::open(self.child_pid().unwrap()).unwrap()
    }

    /// Espera a que salga el hijo directo.
    pub fn wait_exit(&mut self) -> ExitStatus {
        let start = Instant::now();
        loop {
            if let Some(status) = self.pty().try_wait().unwrap() {
                not_expired(status.code());
                return status;
            }
            assert!(
                start.elapsed() < LIMIT,
                "no sale; la salida es «{}»",
                show(&self.output())
            );
            thread::sleep(Duration::from_millis(2));
        }
    }

    /// Espera al fin de flujo.
    pub fn wait_end(&mut self) {
        let start = Instant::now();
        while !self.has_ended() {
            assert!(
                start.elapsed() < LIMIT,
                "el fin de flujo no llega; la salida es «{}»",
                show(&self.output())
            );
            thread::sleep(Duration::from_millis(2));
        }
        if let Some(reader) = self.reader.take() {
            reader.join().unwrap();
        }
    }

    /// Espera a que salga y al fin de flujo.
    pub fn finish(&mut self) -> Option<i32> {
        let status = self.wait_exit();
        self.wait_end();
        status.code()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // Aquí se llega también con un test que falla: nada de `unwrap`.
        if let Some(pty) = &mut self.pty {
            let _ = pty.kill();
        }
        self.pty = None;
        let mut screen = self.screen.lock().unwrap_or_else(PoisonError::into_inner);
        // El lector acaba cuando lee el final, y sin él el anfitrión no se va.
        screen.limit = None;
        let output = screen.output.clone();
        drop(screen);
        self.resumed.notify_all();
        for report in reports(&output) {
            if let Report::Child(pid) = report {
                // Al soltarlo lo mata.
                drop(Watched::open(pid));
            }
        }
    }
}

/// La primera pregunta que hay en `output`: dónde, cuánto ocupa y su respuesta.
fn question(output: &[u8]) -> Option<(usize, usize, &'static [u8])> {
    ANSWERS
        .iter()
        .filter_map(|(question, answer)| {
            let at = find(output, question)?;
            Some((at, question.len(), *answer))
        })
        .min_by_key(|(at, ..)| *at)
}

pub fn find(bytes: &[u8], text: &[u8]) -> Option<usize> {
    bytes.windows(text.len()).position(|window| window == text)
}

pub fn contains(bytes: &[u8], text: &[u8]) -> bool {
    find(bytes, text).is_some()
}

/// Acabar por su límite de vida es que nadie lo mató.
fn not_expired(code: Option<i32>) {
    assert_ne!(
        code,
        Some(EXIT_EXPIRED.into()),
        "acabó él solo, por la edad"
    );
}

fn open_process(pid: u32, access: u32) -> Option<OwnedHandle> {
    // SAFETY: solo recibe números, y da un handle nuevo o nulo.
    let raw = unsafe { OpenProcess(access, 0, pid) };
    // SAFETY: es nuevo y no lo tiene nadie más.
    (!raw.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(raw) })
}

/// La ruta del programa de un proceso, o `None` si no se puede saber.
fn image(process: &OwnedHandle) -> Option<PathBuf> {
    let mut path = vec![0; 32_768];
    let mut len = path.len() as u32;
    // SAFETY: el handle está abierto y `path` mide lo que se dice.
    let named = unsafe {
        QueryFullProcessImageNameW(process.as_raw_handle(), 0, path.as_mut_ptr(), &mut len)
    };
    (named != 0).then(|| OsString::from_wide(&path[..len as usize]).into())
}

/// Un `fake-agent` que no es hijo de este proceso. Al soltarlo lo mata, si
/// sigue vivo.
pub struct Watched(OwnedHandle);

impl Watched {
    /// `None` si ya no está. Windows puede haberle dado su número a otro
    /// programa, y a ese no se le toca.
    pub fn open(pid: u32) -> Option<Self> {
        let access = PROCESS_SYNCHRONIZE | PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION;
        let process = open_process(pid, access)?;
        let name = image(&process)?.file_name()?.to_str()?.to_owned();
        name.starts_with("fake-agent").then_some(Self(process))
    }

    fn wait(&self, milliseconds: u32) -> bool {
        // SAFETY: el handle está abierto.
        match unsafe { WaitForSingleObject(self.0.as_raw_handle(), milliseconds) } {
            WAIT_OBJECT_0 => true,
            WAIT_TIMEOUT => false,
            other => panic!("no se puede esperar al proceso: {other}"),
        }
    }

    pub fn pid(&self) -> u32 {
        // SAFETY: el handle está abierto.
        unsafe { GetProcessId(self.0.as_raw_handle()) }
    }

    pub fn is_alive(&self) -> bool {
        !self.wait(0)
    }

    /// Espera a que acabe, y dice con qué código.
    pub fn wait_gone(&self) -> i32 {
        assert!(self.wait(LIMIT.as_millis() as u32), "sigue vivo");
        let mut code = 0;
        // SAFETY: el handle está abierto y `code` recibe el resultado.
        let known = unsafe { GetExitCodeProcess(self.0.as_raw_handle(), &mut code) };
        assert_ne!(known, 0);
        not_expired(Some(code as i32));
        code as i32
    }
}

impl Drop for Watched {
    fn drop(&mut self) {
        // SAFETY: el handle está abierto y se abrió con permiso para esto.
        unsafe { TerminateProcess(self.0.as_raw_handle(), 1) };
    }
}

/// Un programa parado a medio arrancar: ha empezado, y no se ha conectado aún a
/// su consola. Lo tiene parado este hilo, que es su depurador.
pub struct Halfway(u32);

impl Halfway {
    /// `pid` es un programa creado con `CREATE_SUSPENDED`.
    pub fn hold(pid: u32) -> Self {
        // SAFETY: no recibe punteros.
        assert_ne!(unsafe { DebugActiveProcess(pid) }, 0);
        let halfway = Self(pid);
        resume_thread(first_thread(pid));
        // Los primeros avisos cuentan lo que ya había, con sus hilos suspendidos.
        // El que se busca lo da un hilo en marcha: que ha cargado una DLL. Si no
        // se le contesta, ahí se queda, antes de inicializarla.
        loop {
            let mut event = DEBUG_EVENT::default();
            // SAFETY: `event` recibe el resultado.
            let arrived = unsafe { WaitForDebugEvent(&mut event, LIMIT.as_millis() as u32) };
            assert_ne!(arrived, 0, "el programa {pid} no arranca");
            if event.dwDebugEventCode == LOAD_DLL_DEBUG_EVENT && !is_suspended(event.dwThreadId) {
                return halfway;
            }
            // SAFETY: no recibe punteros.
            let continued = unsafe { ContinueDebugEvent(pid, event.dwThreadId, DBG_CONTINUE) };
            assert_ne!(continued, 0);
        }
    }

    pub fn resume(self) {
        // SAFETY: no recibe punteros.
        assert_ne!(unsafe { DebugActiveProcessStop(self.0) }, 0);
    }
}

/// Copias de los handles del programa `pid`. Mientras existan, su consola lo
/// cuenta dentro aunque haya muerto.
pub fn copy_handles(pid: u32) -> Vec<OwnedHandle> {
    let process = open_process(pid, PROCESS_DUP_HANDLE).unwrap();
    // Los números de los handles van de cuatro en cuatro. Un programa recién
    // arrancado tiene unas decenas.
    let copies = (4..0x1000).step_by(4).filter_map(|number| {
        let mut copy = null_mut();
        // SAFETY: los dos procesos están abiertos y `copy` recibe el resultado.
        // Si ese número no es de ningún handle, es un error y nada más.
        let copied = unsafe {
            DuplicateHandle(
                process.as_raw_handle(),
                number as HANDLE,
                GetCurrentProcess(),
                &mut copy,
                0,
                0,
                DUPLICATE_SAME_ACCESS,
            )
        };
        // SAFETY: es un handle recién creado, que no tiene nadie más.
        (copied != 0).then(|| unsafe { OwnedHandle::from_raw_handle(copy) })
    });
    copies.collect()
}

/// El primer hilo que Windows da del programa `pid`.
pub fn first_thread(pid: u32) -> u32 {
    // SAFETY: el resultado se mira antes de usarlo.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    assert_ne!(snapshot, INVALID_HANDLE_VALUE);
    // SAFETY: es un handle recién creado, que no tiene nadie más.
    let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot) };
    let mut entry = THREADENTRY32 {
        dwSize: size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    // SAFETY: el handle está abierto y `entry` lleva su tamaño.
    let mut more = unsafe { Thread32First(snapshot.as_raw_handle(), &mut entry) };
    while more != 0 && entry.th32OwnerProcessID != pid {
        // SAFETY: lo mismo.
        more = unsafe { Thread32Next(snapshot.as_raw_handle(), &mut entry) };
    }
    assert_ne!(more, 0, "el programa {pid} no está");
    entry.th32ThreadID
}

/// El hilo `id`, para hacerle lo que diga `access`.
pub fn open_thread(id: u32, access: u32) -> OwnedHandle {
    // SAFETY: no se hereda; el resultado se mira antes de usarlo.
    let thread = unsafe { OpenThread(access, 0, id) };
    assert!(!thread.is_null());
    // SAFETY: es un handle recién creado, que no tiene nadie más.
    unsafe { OwnedHandle::from_raw_handle(thread) }
}

fn resume_thread(id: u32) {
    // SAFETY: el handle está abierto, con permiso para esto.
    let before = unsafe { ResumeThread(open_thread(id, THREAD_SUSPEND_RESUME).as_raw_handle()) };
    assert_ne!(before, u32::MAX);
}

pub fn is_suspended(id: u32) -> bool {
    // SAFETY: el handle está abierto, con permiso para esto.
    let before = unsafe { SuspendThread(open_thread(id, THREAD_SUSPEND_RESUME).as_raw_handle()) };
    assert_ne!(before, u32::MAX);
    resume_thread(id);
    before > 0
}

/// La variable que le dice a este binario qué parte de qué test le toca.
const PART_VAR: &str = "TG_PTY_TEST_PARTE";

/// La variable con la carpeta de [`in_own_process`].
const SCRATCH_VAR: &str = "TG_PTY_TEST_CARPETA";

/// Si este proceso existe para hacer la parte `part` de `test`.
///
/// Algunos tests lanzan otra vez este mismo binario para que ejecute solo ese
/// test: unos, porque cambian o cuentan algo que es de todo el proceso, y con
/// `cargo test` los demás están en el mismo; otros, para tener dentro del
/// pseudoterminal un programa que hace lo que `fake-agent` no hace.
pub fn is_part(test: &str, part: &str) -> bool {
    std::env::var(PART_VAR).is_ok_and(|value| value == format!("{test} {part}"))
}

/// Los argumentos con los que este binario ejecuta solo `test`, y la variable
/// con la que hace la parte `part`.
fn part(test: &str, part: &str) -> (Vec<OsString>, (OsString, OsString)) {
    let args = [test, "--exact", "--nocapture", "--test-threads=1", "--"].map(OsString::from);
    (
        args.into(),
        (PART_VAR.into(), format!("{test} {part}").into()),
    )
}

/// Lo que hay que lanzar para que esa parte se haga en un pseudoterminal. `extra`
/// son argumentos de más: para el binario de tests, nombres de tests que no hay.
pub fn part_spec(test: &str, part_name: &str, extra: &[&str]) -> SpawnSpec {
    let (mut args, variable) = part(test, part_name);
    args.extend(extra.iter().map(OsString::from));
    let mut spec = spec(CommandSpec::Args {
        program: std::env::current_exe().unwrap(),
        args,
    });
    spec.env.push(variable);
    spec
}

/// Dice algo desde un pseudoterminal, en un aviso como los de `fake-agent`.
pub fn say(name: &str, value: impl AsRef<[u8]>) {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let report = Report::Env {
        name: name.to_owned(),
        value: Some(value.as_ref().to_vec()),
    };
    println!("<<{number}:{report}>>");
}

impl Session {
    /// Espera lo que diga [`say`] con ese nombre.
    pub fn said(&self, name: &str) -> Vec<u8> {
        self.wait_report(name, |report| match report {
            Report::Env {
                name: found,
                value: Some(value),
            } if found == name => Some(value.clone()),
            _ => None,
        })
    }

    pub fn said_number(&self, name: &str) -> u32 {
        String::from_utf8(self.said(name)).unwrap().parse().unwrap()
    }
}

/// Las variables con las que este binario hace esa parte si se le da solo el
/// nombre del test, sin las opciones de [`part`]: para escribirlo en un shell.
pub fn part_variables(test: &str, part_name: &str) -> [(OsString, OsString); 2] {
    let (_, variable) = part(test, part_name);
    [variable, ("RUST_TEST_NOCAPTURE".into(), "1".into())]
}

/// Desde dentro de un pseudoterminal, lanza un programa que no usa el terminal y
/// que no ha pedido soltarse del árbol, y dice cuál es. Es como uno con ventana
/// propia; aquí, uno de consola con la suya, sin ventana. `agent` es
/// `fake-agent`.
pub fn launch_outsider(agent: impl AsRef<OsStr>) -> Child {
    let mut other = Command::new(agent)
        .arg("--hang")
        .creation_flags(CREATE_NO_WINDOW)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Dice «listo» cuando está en marcha.
    other.stderr.take().unwrap().read_exact(&mut [0]).unwrap();
    say("otro", other.id().to_string());
    other
}

/// Este mismo binario, para que haga la parte `part_name` de `test`.
pub fn part_command(test: &str, part_name: &str) -> Command {
    let (args, variable) = part(test, part_name);
    let mut command = Command::new(std::env::current_exe().unwrap());
    command.args(args).envs([variable]);
    command
}

/// Ejecuta `body` en un proceso aparte. `test` es el nombre entero del test que
/// llama. `body` recibe una carpeta vacía, que se borra cuando ese proceso ya
/// no está: él no podría borrar una DLL que tenga cargada.
pub fn in_own_process(test: &str, creation_flags: u32, body: impl FnOnce(&Path)) {
    const PART: &str = "aparte";
    if is_part(test, PART) {
        return body(Path::new(&std::env::var_os(SCRATCH_VAR).unwrap()));
    }
    // Con la carpeta de un guion vale: es temporal y se borra sola.
    let scratch = Script::default().save_temp().unwrap();
    std::fs::remove_file(scratch.path()).unwrap();
    let mut child = part_command(test, PART)
        .env(SCRATCH_VAR, scratch.dir())
        .creation_flags(creation_flags)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stdout = collect(child.stdout.take().unwrap());
    let stderr = collect(child.stderr.take().unwrap());
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if start.elapsed() > LIMIT + LIMIT / 2 {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        thread::sleep(Duration::from_millis(2));
    };
    let (stdout, stderr) = (stdout.join().unwrap(), stderr.join().unwrap());
    // Con el nombre mal escrito no se ejecuta nada, y eso también acaba bien.
    let passed = status.is_some_and(|status| status.success()) && stdout.contains("1 passed");
    assert!(passed, "{status:?}\n{stdout}\n{stderr}");
}

fn collect(mut from: impl Read + Send + 'static) -> JoinHandle<String> {
    thread::spawn(move || {
        let mut all = Vec::new();
        let _ = from.read_to_end(&mut all);
        String::from_utf8_lossy(&all).into_owned()
    })
}

/// Un proceso de la lista de Windows.
#[derive(Debug)]
pub struct Listed {
    pub pid: u32,
    pub parent: u32,
    /// El nombre del archivo.
    pub name: String,
}

impl Listed {
    /// La ruta del programa, o `None` si ya no está.
    pub fn path(&self) -> Option<PathBuf> {
        image(&open_process(self.pid, PROCESS_QUERY_LIMITED_INFORMATION)?)
    }
}

/// Los que ha creado `pid` y no están en `strangers`, que es lo que esto mismo daba antes de que
/// pudiera crear ninguno.
///
/// De cada proceso, Windows guarda el número de quien lo creó aunque ese ya no esté, y ese número
/// se lo puede dar a otro: a un programa recién lanzado le salen a veces hijos que no son suyos.
pub fn created_by(pid: u32, strangers: &[Listed]) -> Vec<Listed> {
    let mut all = processes();
    all.retain(|one| one.parent == pid && strangers.iter().all(|other| other.pid != one.pid));
    all
}

/// Los procesos que hay.
pub fn processes() -> Vec<Listed> {
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut all = Vec::new();
    // SAFETY: la foto es un handle nuevo, y `entry` dice su tamaño.
    unsafe {
        let raw = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        assert_ne!(raw, INVALID_HANDLE_VALUE);
        let snapshot = OwnedHandle::from_raw_handle(raw);
        let mut more = Process32FirstW(snapshot.as_raw_handle(), &mut entry);
        while more != 0 {
            let name = entry.szExeFile.split(|&unit| unit == 0).next().unwrap();
            all.push(Listed {
                pid: entry.th32ProcessID,
                parent: entry.th32ParentProcessID,
                name: String::from_utf16_lossy(name),
            });
            more = Process32NextW(snapshot.as_raw_handle(), &mut entry);
        }
    }
    all
}
