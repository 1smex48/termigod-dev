//! Un pseudoterminal con `fake-agent` dentro, lo que se mira de él y la forma
//! de no dejar nada vivo, tampoco cuando el test falla.
//!
//! Ningún test espera sin límite, y el que se rinde dice qué esperaba, qué
//! había salido por el terminal y qué procesos quedan.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, kill_process};
use tg_pty::{ClosePolicy, CommandSpec, ExitWaiter, GlyphWidth, GridSize, Pty, PtySystem};
use tg_pty::{Result, SpawnSpec, UnixPtySystem};
use tg_testkit::fake_agent::{
    self, EXIT_EXPIRED, LIFETIME_MS, LIFETIME_VAR, Report, Script, ScriptFile, reports,
};
use tg_testkit::show;

/// Tiempo de sobra para que pase algo, también en una máquina cargada. Es la
/// mitad de lo que vive `fake-agent`: si algo que hay que matar acaba solo, el
/// test ya ha fallado. Y cargo-nextest mata los tests a los 120 segundos.
pub const LIMIT: Duration = Duration::from_secs(60);
const _: () = assert!(LIMIT.as_millis() * 2 <= LIFETIME_MS as u128);

/// Lo que no puede tardar una llamada que no bloquea, tampoco en una máquina
/// cargada.
pub const AT_ONCE: Duration = Duration::from_secs(1);

pub const POLICIES: [ClosePolicy; 2] = [ClosePolicy::LeaveDetached, ClosePolicy::KillTree];

/// Acabar con un código.
pub fn exited(code: u8) -> ExitStatus {
    ExitStatus::from_raw(i32::from(code) << 8)
}

/// Acabar por una señal.
pub fn killed_by(signal: Signal) -> ExitStatus {
    ExitStatus::from_raw(signal.as_raw())
}

/// Cómo acaba, al cerrar, un programa que no hace nada con el aviso.
pub fn closed(policy: ClosePolicy) -> ExitStatus {
    killed_by(match policy {
        ClosePolicy::LeaveDetached => Signal::HUP,
        ClosePolicy::KillTree => Signal::KILL,
    })
}

/// El entorno de este proceso, sin acortarle la vida a `fake-agent` ni a sus
/// hijos: ver [`LIMIT`].
pub fn environment() -> Vec<(OsString, OsString)> {
    std::env::vars_os()
        .filter(|(name, _)| name != LIFETIME_VAR)
        .collect()
}

/// Todos los procesos, para el mensaje de un test que falla.
fn all_processes() -> String {
    let ps = Command::new("ps")
        .args(["-A", "-o", "pid,ppid,pgid,stat,tty,command"])
        .output();
    match ps {
        Ok(output) => String::from_utf8_lossy(&output.stdout).into_owned(),
        Err(error) => format!("no se puede ejecutar `ps`: {error}"),
    }
}

/// Se rinde, y dice todo lo que se sabe: puede que solo se vea en el registro
/// del CI. Las que llevan `track_caller` dicen además la línea del test.
#[track_caller]
pub fn give_up(what: &str) -> ! {
    panic!("{what}\n\nLos procesos que hay:\n{}", all_processes());
}

/// Lo mismo, con lo que salió por el terminal.
#[track_caller]
pub fn give_up_after(what: &str, output: &[u8]) -> ! {
    /// Lo que se enseña, para que el registro se pueda leer.
    const SHOWN: usize = 16 * 1024;
    let last = &output[output.len().saturating_sub(SHOWN)..];
    give_up(&format!(
        "{what}\n\nPor el terminal salieron {} bytes; los últimos {} son «{}»",
        output.len(),
        last.len(),
        show(last)
    ));
}

/// Espera a que `ready` sea verdad.
#[track_caller]
pub fn wait_until(what: &str, ready: impl Fn() -> bool) {
    let start = Instant::now();
    while !ready() {
        if start.elapsed() > LIMIT {
            give_up(what);
        }
        thread::sleep(Duration::from_millis(5));
    }
}

/// Escribe hasta que sea un error.
#[track_caller]
pub fn wait_write_error(writer: &mut dyn Write) {
    let start = Instant::now();
    while writer.write_all(b"a").is_ok() {
        if start.elapsed() > LIMIT {
            give_up("se sigue pudiendo escribir");
        }
        thread::sleep(Duration::from_millis(2));
    }
}

/// Lo que devuelve `action`, que no puede pararse a esperar a nadie. El plazo es
/// largo por si la máquina va cargada: lo que se para aquí no vuelve nunca.
#[track_caller]
pub fn without_blocking<T: Send + 'static>(action: impl FnOnce() -> T + Send + 'static) -> T {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || sender.send(action()));
    match receiver.recv_timeout(Duration::from_secs(20)) {
        Ok(value) => value,
        Err(error) => give_up(&format!("se ha parado, o ha fallado antes: {error}")),
    }
}

/// Lee de `reader` hasta que sale `text`, y lo devuelve para seguir con él.
#[track_caller]
pub fn read_until(mut reader: Box<dyn Read + Send>, text: &'static str) -> Box<dyn Read + Send> {
    let output = Arc::new(Mutex::new(Vec::new()));
    let into = Arc::clone(&output);
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut buffer = [0; 1024];
        while let count @ 1.. = reader.read(&mut buffer).unwrap() {
            let mut output = into.lock().unwrap();
            output.extend_from_slice(&buffer[..count]);
            if contains(&output, text.as_bytes()) {
                // Si ya se ha rendido, da igual.
                let _ = sender.send(reader);
                return;
            }
        }
    });
    let what = match receiver.recv_timeout(LIMIT) {
        Ok(reader) => return reader,
        Err(RecvTimeoutError::Timeout) => format!("no llega «{text}»"),
        Err(RecvTimeoutError::Disconnected) => {
            format!("no llegó «{text}», y ya no puede llegar")
        }
    };
    let output = output.lock().unwrap_or_else(PoisonError::into_inner);
    give_up_after(&what, &output);
}

/// Espera con `waiter` a que salga el programa, que tiene que acabar así. Es
/// para cuando no hay una [`Session`], que además dice qué salió.
#[track_caller]
pub fn wait_with(waiter: Box<dyn ExitWaiter>, expected: ExitStatus) {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || sender.send(waiter.wait()));
    let status = receiver.recv_timeout(LIMIT);
    if status != Ok(Ok(expected)) {
        give_up(&format!(
            "el programa tenía que acabar con «{expected}», y es {status:?}"
        ));
    }
}

/// Lo normal para lanzar un programa: 80 por 24 y matando el árbol al cerrar.
pub fn spec(program: impl AsRef<Path>, args: &[&str]) -> SpawnSpec {
    SpawnSpec {
        command: CommandSpec::Args {
            program: program.as_ref().to_owned(),
            args: args.iter().map(OsString::from).collect(),
        },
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
    let mut spec = spec(fake_agent::path().unwrap(), &[file.name()]);
    spec.cwd = file.dir().to_owned();
    (spec, file)
}

/// Un `fake-agent` que no hace caso de SIGHUP. Dice «listo» cuando ya está en
/// marcha.
pub fn deaf_spec(policy: ClosePolicy) -> SpawnSpec {
    let agent = fake_agent::path().unwrap();
    // Lo que se ignora se hereda.
    let order = r#"trap '' HUP; exec "$0" --hang"#;
    let mut spec = spec("/bin/sh", &["-c", order, agent.to_str().unwrap()]);
    spec.on_close = policy;
    spec
}

/// Un programa en su pseudoterminal, con un hilo que guarda lo que pinta.
pub struct Session {
    pty: Option<Box<dyn Pty>>,
    writer: Option<Box<dyn Write + Send>>,
    screen: Arc<Mutex<Screen>>,
    reader: Option<JoinHandle<()>>,
    // Se suelta el último.
    pub file: Option<ScriptFile>,
}

#[derive(Default)]
struct Screen {
    output: Vec<u8>,
    ended: bool,
}

impl Session {
    /// Lanza `script`.
    #[track_caller]
    pub fn start(script: impl Into<Script>) -> Self {
        Self::start_with(script, |_| {})
    }

    /// Lo mismo, con lo que cambie `change`.
    #[track_caller]
    pub fn start_with(script: impl Into<Script>, change: impl FnOnce(&mut SpawnSpec)) -> Self {
        let (mut spec, file) = spec_of(script);
        change(&mut spec);
        let mut session = Self::open(spec).unwrap();
        session.file = Some(file);
        session
    }

    pub fn open(spec: SpawnSpec) -> Result<Self> {
        let mut pty = UnixPtySystem.spawn(spec)?;
        let reader = pty.take_reader()?;
        let writer = pty.take_writer()?;
        Ok(Self::read(pty, reader, writer))
    }

    /// Empieza a leer de `reader`, que es, como `writer`, de `pty`.
    pub fn read(
        pty: Box<dyn Pty>,
        mut reader: Box<dyn Read + Send>,
        writer: Box<dyn Write + Send>,
    ) -> Self {
        let screen = Arc::new(Mutex::new(Screen::default()));
        let into = Arc::clone(&screen);
        let reader = thread::spawn(move || {
            let mut buffer = vec![0; 64 * 1024];
            loop {
                let count = reader.read(&mut buffer).unwrap();
                let mut screen = into.lock().unwrap();
                screen.output.extend_from_slice(&buffer[..count]);
                if count == 0 {
                    screen.ended = true;
                    break;
                }
            }
        });
        Self {
            pty: Some(pty),
            writer: Some(writer),
            screen,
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

    #[track_caller]
    pub fn send(&mut self, bytes: impl AsRef<[u8]>) {
        let writer = self.writer.as_mut().unwrap();
        writer.write_all(bytes.as_ref()).unwrap();
    }

    /// Espera a que escribir sea un error, porque ya no hay nadie.
    #[track_caller]
    pub fn wait_input_gone(&mut self) {
        wait_write_error(self.writer.as_mut().unwrap());
    }

    /// Suelta el escritor.
    pub fn close_input(&mut self) {
        self.writer = None;
    }

    pub fn output(&self) -> Vec<u8> {
        self.screen.lock().unwrap().output.clone()
    }

    pub fn reports(&self) -> Vec<Report> {
        reports(&self.output())
    }

    pub fn has_ended(&self) -> bool {
        self.screen.lock().unwrap().ended
    }

    /// Se rinde, con lo que haya salido.
    #[track_caller]
    fn give_up(&self, what: &str) -> ! {
        give_up_after(what, &self.output());
    }

    /// Espera a que `ready` encuentre algo en la salida.
    #[track_caller]
    pub fn wait_for<T>(&self, what: &str, ready: impl Fn(&[u8]) -> Option<T>) -> T {
        let start = Instant::now();
        loop {
            // Antes de copiar la salida: si ya se había acabado, está entera.
            let ended = self.has_ended();
            let output = self.output();
            if let Some(found) = ready(&output) {
                return found;
            }
            if ended {
                self.give_up(&format!("no llegó {what}, y ya no puede llegar"));
            }
            if start.elapsed() > LIMIT {
                self.give_up(&format!("no llega {what}"));
            }
            thread::sleep(Duration::from_millis(2));
        }
    }

    #[track_caller]
    pub fn wait_text(&self, text: &str) {
        self.wait_for(&format!("«{text}»"), |output| {
            contains(output, text.as_bytes()).then_some(())
        });
    }

    /// Espera el primer aviso del que `pick` saque algo.
    #[track_caller]
    pub fn wait_report<T>(&self, what: &str, pick: impl Fn(&Report) -> Option<T>) -> T {
        self.wait_for(what, |output| reports(output).iter().find_map(&pick))
    }

    /// Los números de los hijos que lanzó `fake-agent`, cuando ya hay `count`.
    #[track_caller]
    pub fn child_pids(&self, count: usize) -> Vec<u32> {
        self.wait_for("el aviso de los hijos", |output| {
            let pids: Vec<_> = reports(output)
                .into_iter()
                .filter_map(|report| match report {
                    Report::Child(pid) => Some(pid),
                    _ => None,
                })
                .collect();
            (pids.len() == count).then_some(pids)
        })
    }

    /// Los hijos que lanzó `fake-agent`, que siguen vivos.
    #[track_caller]
    pub fn children(&self, count: usize) -> Vec<Watched> {
        let pids = self.child_pids(count).into_iter();
        pids.map(Watched::open).collect()
    }

    /// El único hijo que lanzó `fake-agent`.
    #[track_caller]
    pub fn child(&self) -> Watched {
        self.children(1).remove(0)
    }

    /// Mira que el hijo directo no ha salido.
    #[track_caller]
    pub fn still_running(&mut self) {
        let status = self.pty().try_wait();
        if status != Ok(None) {
            self.give_up(&format!(
                "el programa tenía que seguir en marcha, y es {status:?}"
            ));
        }
    }

    /// Espera a que salga el hijo directo, que tiene que acabar así.
    #[track_caller]
    pub fn exit_with(&mut self, expected: ExitStatus) {
        let start = Instant::now();
        let status = loop {
            match self.pty().try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if start.elapsed() < LIMIT => thread::sleep(Duration::from_millis(2)),
                other => {
                    let pid = self.pty().pid();
                    self.give_up(&format!("el programa, {pid}, no sale: {other:?}"));
                }
            }
        };
        if status == expected {
            return;
        }
        // El motivo suele ser lo último que dijo: que dé tiempo a leerlo.
        let start = Instant::now();
        while !self.has_ended() && start.elapsed() < AT_ONCE {
            thread::sleep(Duration::from_millis(2));
        }
        let expired = status.code() == Some(EXIT_EXPIRED.into());
        self.give_up(&format!(
            "el programa tenía que acabar con «{expected}», y acabó con «{status}»{}",
            if expired {
                ": él solo, por la edad"
            } else {
                ""
            }
        ));
    }

    /// Espera al fin de flujo.
    #[track_caller]
    pub fn wait_end(&mut self) {
        let start = Instant::now();
        while !self.has_ended() {
            if self.reader.as_ref().is_none_or(JoinHandle::is_finished) && !self.has_ended() {
                self.give_up("falló el hilo que lee");
            }
            if start.elapsed() > LIMIT {
                self.give_up("el fin de flujo no llega");
            }
            thread::sleep(Duration::from_millis(2));
        }
        if let Some(reader) = self.reader.take() {
            reader.join().unwrap();
        }
    }

    /// Espera a que salga, que tiene que ser así, y al fin de flujo.
    #[track_caller]
    pub fn finish_with(&mut self, expected: ExitStatus) {
        self.exit_with(expected);
        self.wait_end();
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // Aquí se llega también con un test que falla: nada de `unwrap`.
        if let Some(pty) = &mut self.pty {
            let _ = pty.kill();
        }
        self.pty = None;
        let output = match self.screen.lock() {
            Ok(screen) => screen.output.clone(),
            Err(poisoned) => poisoned.into_inner().output.clone(),
        };
        for report in reports(&output) {
            if let Report::Child(pid) = report {
                // Al soltarlo lo mata.
                drop(Watched::unchecked(pid));
            }
        }
    }
}

pub fn find(bytes: &[u8], text: &[u8]) -> Option<usize> {
    bytes.windows(text.len()).position(|window| window == text)
}

pub fn contains(bytes: &[u8], text: &[u8]) -> bool {
    find(bytes, text).is_some()
}

/// El estado de un `fake-agent`, como lo escribe `ps`, o `None` si ha acabado:
/// si no está, si es un zombi que nadie ha recogido todavía o si su número es ya
/// de otro.
fn state(pid: u32) -> Option<String> {
    let output = Command::new("ps")
        .args(["-o", "stat=", "-o", "comm=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    let line = String::from_utf8_lossy(&output.stdout);
    let (state, name) = line.trim().split_once(' ')?;
    (!state.starts_with('Z') && name.contains("fake-agent")).then(|| state.to_owned())
}

/// Espera a que ese `fake-agent` esté detenido, como con Ctrl+Z.
///
/// No es de [`Watched`] a propósito: un `Watched` que solo existiera para
/// preguntar esto lo mataría al acabar la línea.
#[track_caller]
pub fn wait_stopped(pid: u32) {
    wait_until(&format!("{pid} no se detiene"), || {
        state(pid).is_some_and(|state| state.starts_with('T'))
    });
}

/// Un `fake-agent` que no es hijo de este proceso. **Al soltarlo lo mata**, si
/// sigue vivo: va siempre en una variable, y no vale para uno que tenga que
/// seguir.
#[derive(Debug)]
pub struct Watched(u32);

impl Watched {
    /// El `fake-agent` que tiene ese número, que tiene que estar en marcha.
    #[track_caller]
    pub fn open(pid: u32) -> Self {
        let watched = Self(pid);
        if !watched.is_alive() {
            give_up(&format!("{pid} no es un `fake-agent` en marcha"));
        }
        watched
    }

    /// Uno que puede haber acabado ya.
    pub fn unchecked(pid: u32) -> Self {
        Self(pid)
    }

    pub fn pid(&self) -> u32 {
        self.0
    }

    pub fn is_alive(&self) -> bool {
        state(self.0).is_some()
    }

    /// Espera a que acabe.
    #[track_caller]
    pub fn wait_gone(&self) {
        wait_until(&format!("{} sigue vivo", self.0), || !self.is_alive());
    }

    /// Mira que sigue vivo después de darle tiempo a morir.
    #[track_caller]
    pub fn survives(&self) {
        thread::sleep(Duration::from_millis(200));
        if !self.is_alive() {
            give_up(&format!("{} no sigue vivo", self.0));
        }
    }
}

impl Drop for Watched {
    fn drop(&mut self) {
        // Nada de `unwrap`: puede ser un test que falla.
        if let Ok(raw) = i32::try_from(self.0)
            && let Some(pid) = Pid::from_raw(raw)
            && self.is_alive()
        {
            let _ = kill_process(pid, Signal::KILL);
        }
    }
}

/// La variable que le dice a este binario qué parte de qué test le toca.
const PART_VAR: &str = "TG_PTY_TEST_PARTE";

/// Si este proceso existe para hacer la parte `part` de `test`.
///
/// Algunos tests lanzan otra vez este mismo binario para que ejecute solo ese
/// test: unos, porque cambian o cuentan algo que es de todo el proceso, y con
/// `cargo test` los demás están en el mismo; otros, para tener dentro del
/// pseudoterminal un programa que hace lo que `fake-agent` no hace.
pub fn is_part(test: &str, part: &str) -> bool {
    std::env::var(PART_VAR).is_ok_and(|value| value == format!("{test} {part}"))
}

/// Los argumentos con los que este binario ejecuta solo `test`. Los que vayan
/// detrás son, para él, nombres de tests que no hay.
fn part_args(test: &str) -> [&str; 5] {
    [test, "--exact", "--nocapture", "--test-threads=1", "--"]
}

fn part_variable(test: &str, part: &str) -> (OsString, OsString) {
    (PART_VAR.into(), format!("{test} {part}").into())
}

/// Lo que hay que lanzar para que esa parte se haga en un pseudoterminal. `extra`
/// son argumentos de más.
pub fn part_spec(test: &str, part: &str, extra: &[&str]) -> SpawnSpec {
    let args = [&part_args(test)[..], extra].concat();
    let mut spec = spec(std::env::current_exe().unwrap(), &args);
    spec.env.push(part_variable(test, part));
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
    #[track_caller]
    pub fn said(&self, name: &str) -> Vec<u8> {
        self.wait_report(&format!("el aviso «{name}»"), |report| match report {
            Report::Env {
                name: found,
                value: Some(value),
            } if found == name => Some(value.clone()),
            _ => None,
        })
    }

    #[track_caller]
    pub fn said_number(&self, name: &str) -> u32 {
        String::from_utf8(self.said(name)).unwrap().parse().unwrap()
    }
}

/// Este mismo binario, para que haga la parte `part` de `test`.
pub fn part_command(test: &str, part: &str) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(part_args(test))
        .envs([part_variable(test, part)]);
    command
}

/// Ejecuta `body` en un proceso aparte. `test` es el nombre entero del test que
/// llama.
#[track_caller]
pub fn in_own_process(test: &str, body: impl FnOnce()) {
    const PART: &str = "aparte";
    if is_part(test, PART) {
        return body();
    }
    let mut child = part_command(test, PART)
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
    // Los de un programa que se quedó vivo con ellos no se acabarían.
    let (stdout, stderr) = (stdout(), stderr());
    // Con el nombre mal escrito no se ejecuta nada, y eso también acaba bien.
    let passed = status.is_some_and(|status| status.success()) && stdout.contains("1 passed");
    assert!(passed, "{status:?}\n{stdout}\n{stderr}");
}

/// Lee `from` en otro hilo. Lo que devuelve da lo que se haya leído, y espera a
/// que se acabe 10 segundos como mucho.
fn collect(mut from: impl Read + Send + 'static) -> impl FnOnce() -> String {
    let all = Arc::new(Mutex::new(Vec::new()));
    let into = Arc::clone(&all);
    let reader = thread::spawn(move || {
        let mut buffer = [0; 4096];
        while let Ok(count @ 1..) = from.read(&mut buffer) {
            into.lock().unwrap().extend_from_slice(&buffer[..count]);
        }
    });
    move || {
        let start = Instant::now();
        while !reader.is_finished() && start.elapsed() < Duration::from_secs(10) {
            thread::sleep(Duration::from_millis(2));
        }
        String::from_utf8_lossy(&all.lock().unwrap()).into_owned()
    }
}
