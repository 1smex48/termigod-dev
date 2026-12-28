//! Un pseudoterminal de mentira: el «programa» es el test.

use std::io::{self, Read, Write};
use std::process::ExitStatus;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use tg_pty::{CommandSpec, ExitWaiter, Pty, PtySystem, SpawnSpec};
use tg_testkit::show;
use tg_types::{GridSize, TerminalId};

use super::support::{Control, Viewer, new_backend, open_spec, wait, wait_for};
use crate::{InProcHost, OpenSpec, TerminalHost};

/// El otro lado del pseudoterminal: lo que haría el programa.
pub struct Program {
    control: Arc<Control>,
    output: Mutex<Option<mpsc::Sender<Event<Vec<u8>>>>>,
    exit: Mutex<Option<mpsc::Sender<Event<ExitStatus>>>>,
    /// Lo que ha recibido por su entrada.
    input: Mutex<Vec<u8>>,
    /// Cuántas cosas ha escrito, y a cuántas se ha ido el lector.
    written: AtomicUsize,
    fetched: AtomicUsize,
    /// Ya no le cabe más.
    pub full: AtomicBool,
    /// No hace caso de que le cierren el terminal.
    pub deaf: AtomicBool,
    /// Ni se deja matar.
    pub immortal: AtomicBool,
    /// Cuántas veces va a fallar cambiarle el tamaño.
    pub failed_resizes: AtomicUsize,
    /// Cerrarlo da un error, y no se entera.
    pub fail_close: AtomicBool,
    /// Matarlo da un error, y sigue vivo.
    pub fail_kill: AtomicBool,
}

/// Lo que le llega al hilo que lee lo que escribe el programa, y al que espera a
/// que salga.
enum Event<T> {
    Got(T),
    Fails,
    Panics,
}

impl<T> Event<T> {
    fn resolve(self) -> io::Result<T> {
        match self {
            Self::Got(value) => Ok(value),
            Self::Fails => Err(io::Error::other("lo pide el test")),
            Self::Panics => panic!("lo pide el test"),
        }
    }
}

impl Program {
    #[track_caller]
    pub fn write(&self, bytes: impl AsRef<[u8]>) {
        self.send(Event::Got(bytes.as_ref().to_vec()));
    }

    /// Leer lo que escribe da un error.
    pub fn fail_output(&self) {
        self.send(Event::Fails);
    }

    /// El hilo que lee lo que escribe entra en pánico.
    pub fn panic_output(&self) {
        self.send(Event::Panics);
    }

    #[track_caller]
    fn send(&self, output: Event<Vec<u8>>) {
        self.written.fetch_add(1, Ordering::Relaxed);
        let sender = self.output.lock().unwrap();
        sender.as_ref().unwrap().send(output).unwrap();
    }

    /// Espera a que todo lo que ha escrito esté en la cola del actor: el lector ya ha ido a
    /// por lo siguiente.
    #[track_caller]
    pub fn wait_read(&self) {
        let [written, fetched] = [&self.written, &self.fetched];
        wait_for("que se lea lo escrito", String::new, || {
            fetched.load(Ordering::Relaxed) > written.load(Ordering::Relaxed)
        });
    }

    /// Sale con ese código, pero deja a otro usando el terminal.
    pub fn exit(&self, code: u8) {
        self.leave(Event::Got(status(code)));
    }

    /// Sale, y no se puede saber cómo.
    pub fn vanish(&self) {
        self.leave(Event::Fails);
    }

    /// El hilo que espera a que salga entra en pánico.
    pub fn panic_exit(&self) {
        self.leave(Event::Panics);
    }

    fn leave(&self, how: Event<ExitStatus>) {
        if let Some(exit) = self.exit.lock().unwrap().take() {
            let _ = exit.send(how);
        }
    }

    /// No va a escribir nadie más.
    pub fn end_output(&self) {
        *self.output.lock().unwrap() = None;
    }

    fn die(&self, code: u8) {
        self.exit(code);
        self.end_output();
    }

    /// Lo que ha recibido, y lo olvida. Vacío si no ha recibido nada.
    pub fn take_input(&self) -> String {
        let input = std::mem::take(&mut *self.input.lock().unwrap());
        if input.is_empty() {
            return String::new();
        }
        show(&input)
    }

    /// Espera a recibir exactamente eso.
    #[track_caller]
    pub fn wait_input(&self, expected: &str) {
        let seen = || show(&self.input.lock().unwrap());
        wait_for(expected, seen, || {
            !self.input.lock().unwrap().is_empty() && seen().len() >= expected.len()
        });
        assert_eq!(self.take_input(), expected);
    }
}

/// Cómo acaba un programa que sale con `code`.
pub fn status(code: u8) -> ExitStatus {
    #[cfg(unix)]
    return std::os::unix::process::ExitStatusExt::from_raw(i32::from(code) << 8);
    #[cfg(windows)]
    return std::os::windows::process::ExitStatusExt::from_raw(code.into());
}

/// Lanza programas de mentira. Los que nacen están en `born`.
struct FakeSystem {
    control: Arc<Control>,
    born: mpsc::Sender<Arc<Program>>,
}

/// Lanzar esto es un error.
pub const MISSING: &str = "no-existe";

impl PtySystem for FakeSystem {
    fn spawn(&self, spec: SpawnSpec) -> tg_pty::Result<Box<dyn Pty>> {
        self.control.note(format!(
            "lanza de {}x{}",
            spec.size.cols(),
            spec.size.rows()
        ));
        if let CommandSpec::Args { program, .. } = &spec.command
            && program.ends_with(MISSING)
        {
            return Err(tg_pty::Error::new("lanzar el programa", "no existe"));
        }
        let (output, reader) = mpsc::channel();
        let (exit, waiter) = mpsc::channel();
        let program = Arc::new(Program {
            control: Arc::clone(&self.control),
            output: Mutex::new(Some(output)),
            exit: Mutex::new(Some(exit)),
            input: Mutex::default(),
            written: 0.into(),
            fetched: 0.into(),
            full: false.into(),
            deaf: false.into(),
            immortal: false.into(),
            failed_resizes: 0.into(),
            fail_close: false.into(),
            fail_kill: false.into(),
        });
        let _ = self.born.send(Arc::clone(&program));
        Ok(Box::new(FakePty {
            program: Arc::clone(&program),
            reader: Some(FakeReader {
                program: Arc::clone(&program),
                from: reader,
                left: Vec::new(),
                _done: Done(Arc::clone(&self.control)),
            }),
            waiter: Some(FakeWaiter {
                from: waiter,
                _done: Done(Arc::clone(&self.control)),
            }),
            closed: false,
        }))
    }
}

struct FakePty {
    program: Arc<Program>,
    reader: Option<FakeReader>,
    waiter: Option<FakeWaiter>,
    closed: bool,
}

/// Lo que da el pseudoterminal cuando falla.
fn refused() -> tg_pty::Result<()> {
    Err(tg_pty::Error::new("obedecer", "lo pide el test"))
}

impl Pty for FakePty {
    fn take_reader(&mut self) -> tg_pty::Result<Box<dyn Read + Send>> {
        Ok(Box::new(self.reader.take().unwrap()))
    }

    fn take_writer(&mut self) -> tg_pty::Result<Box<dyn Write + Send>> {
        Ok(Box::new(FakeWriter(Arc::clone(&self.program))))
    }

    fn resize(&self, size: GridSize) -> tg_pty::Result<()> {
        let size = format!("pty a {}x{}", size.cols(), size.rows());
        self.program.control.note(size);
        let left = &self.program.failed_resizes;
        let one_less = |left: usize| left.checked_sub(1);
        match left.try_update(Ordering::Relaxed, Ordering::Relaxed, one_less) {
            Ok(_) => refused(),
            Err(_) => Ok(()),
        }
    }

    fn try_wait(&mut self) -> tg_pty::Result<Option<ExitStatus>> {
        unimplemented!("el actor no pregunta: espera")
    }

    fn exit_waiter(&mut self) -> tg_pty::Result<Box<dyn ExitWaiter>> {
        Ok(Box::new(self.waiter.take().unwrap()))
    }

    fn pid(&self) -> u32 {
        1
    }

    fn kill(&mut self) -> tg_pty::Result<()> {
        self.program.control.note("mata");
        if self.program.fail_kill.load(Ordering::Relaxed) {
            return refused();
        }
        if !self.program.immortal.load(Ordering::Relaxed) {
            self.program.die(9);
        }
        Ok(())
    }

    fn close(&mut self) -> tg_pty::Result<()> {
        if !std::mem::replace(&mut self.closed, true) {
            self.program.control.note("cierra");
            if self.program.fail_close.load(Ordering::Relaxed) {
                return refused();
            }
            if !self.program.deaf.load(Ordering::Relaxed) {
                self.program.die(1);
            }
        }
        Ok(())
    }
}

impl Drop for FakePty {
    fn drop(&mut self) {
        let _ = self.close();
        self.program.control.note("suelta el pty");
    }
}

/// Apunta que uno de los dos hilos ha acabado con lo suyo.
struct Done(Arc<Control>);

impl Drop for Done {
    fn drop(&mut self) {
        self.0.watchers_done.fetch_add(1, Ordering::Relaxed);
    }
}

struct FakeReader {
    program: Arc<Program>,
    from: mpsc::Receiver<Event<Vec<u8>>>,
    left: Vec<u8>,
    _done: Done,
}

impl Read for FakeReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.left.is_empty() {
            self.program.fetched.fetch_add(1, Ordering::Relaxed);
            // Si no va a llegar nada más, se ha acabado.
            let next = self.from.recv().unwrap_or(Event::Got(Vec::new()));
            self.left = next.resolve()?;
        }
        let count = self.left.len().min(buffer.len());
        buffer[..count].copy_from_slice(&self.left[..count]);
        self.left.drain(..count);
        Ok(count)
    }
}

struct FakeWriter(Arc<Program>);

impl Write for FakeWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.0.full.load(Ordering::Relaxed) {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "la cola está llena",
            ));
        }
        self.0.control.note(format!("escribe {}", show(bytes)));
        self.0.input.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for FakeWriter {
    fn drop(&mut self) {
        self.0.control.note("suelta el escritor");
    }
}

struct FakeWaiter {
    from: mpsc::Receiver<Event<ExitStatus>>,
    _done: Done,
}

impl ExitWaiter for FakeWaiter {
    fn wait(self: Box<Self>) -> tg_pty::Result<ExitStatus> {
        let how = self.from.recv().unwrap_or(Event::Fails).resolve();
        how.map_err(|_| tg_pty::Error::new("esperar al programa", "no se sabe"))
    }
}

/// Un anfitrión con pseudoterminales de mentira.
pub struct Fake {
    pub control: Arc<Control>,
    pub born: mpsc::Receiver<Arc<Program>>,
    pub host: InProcHost,
}

impl Fake {
    pub fn new() -> Self {
        let control = Arc::new(Control::default());
        let (sender, born) = mpsc::channel();
        let system = FakeSystem {
            control: Arc::clone(&control),
            born: sender,
        };
        let mut host = InProcHost::new(system, new_backend(&control));
        // Más de lo que tarda ningún test: el que mira el plazo pone otro. Y un test
        // que falla con un programa que no hace caso no se queda colgado.
        host.timing.close = Duration::from_secs(30);
        host.timing.kill = Duration::from_secs(30);
        Self {
            control,
            born,
            host,
        }
    }

    pub fn spec() -> OpenSpec {
        open_spec(CommandSpec::Args {
            program: "/programa".into(),
            args: Vec::new(),
        })
    }

    /// Abre un terminal y da también su programa.
    #[track_caller]
    pub fn open(&self) -> (TerminalId, Arc<Program>) {
        let id = wait(self.host.open(Self::spec())).unwrap();
        (id, self.born.recv().unwrap())
    }

    /// Lo mismo, con alguien mirándolo.
    #[track_caller]
    pub fn open_viewed(&self) -> (TerminalId, Arc<Program>, Viewer) {
        let (id, program) = self.open();
        let viewer = Viewer::attach(&self.host, id);
        (id, program, viewer)
    }

    /// Las llamadas que importan: ni los trozos de bytes ni los fotogramas.
    pub fn take_calls(&self) -> Vec<String> {
        self.control.take_log(&["bytes", "fotograma"])
    }
}
