//! Lanzar un `fake-agent` por tuberías, leer lo que dice y no dejar ningún
//! proceso vivo, tampoco cuando el test falla.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use tg_testkit::fake_agent::{self, Report, Script, ScriptFile, reports};
use tg_testkit::show;

/// Lo que se espera a algo que tiene que pasar. Es largo para que una máquina
/// cargada no haga fallar el test; cuando todo va bien no se nota.
pub const LIMIT: Duration = Duration::from_secs(60);

/// Un `fake-agent` en marcha.
pub struct Agent {
    child: Child,
    stdin: Option<ChildStdin>,
    output: Arc<Mutex<Vec<u8>>>,
    readers: Vec<JoinHandle<()>>,
    errors: Arc<Mutex<Vec<u8>>>,
    /// Su guion. Se suelta el último, cuando el proceso ya no usa la carpeta.
    file: Option<ScriptFile>,
}

/// Lo que dejó al acabar.
#[derive(Debug)]
pub struct Finished {
    pub code: Option<i32>,
    pub output: Vec<u8>,
    pub errors: String,
}

impl Finished {
    pub fn reports(&self) -> Vec<Report> {
        reports(&self.output)
    }
}

/// Lanza `script` y espera a que acabe, con la entrada cerrada.
pub fn run(script: impl Into<Script>) -> Finished {
    Agent::start(script).finish()
}

/// Un `fake-agent` sin argumentos.
pub fn command() -> Command {
    Command::new(fake_agent::path().unwrap())
}

impl Agent {
    pub fn start(script: impl Into<Script>) -> Self {
        Self::start_with(script, |file| {
            let mut command = command();
            command.arg(file.name());
            command
        })
    }

    /// Lo lanza con la orden que dé `command`, en la carpeta del guion.
    pub fn start_with(
        script: impl Into<Script>,
        command: impl FnOnce(&ScriptFile) -> Command,
    ) -> Self {
        let file = script.into().save_temp().unwrap();
        let mut command = command(&file);
        command.current_dir(file.dir());
        let mut agent = Self::spawn(command);
        agent.file = Some(file);
        agent
    }

    /// Lo lanza con esa orden, tal cual.
    pub fn spawn(mut command: Command) -> Self {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let (output, out_reader) = collect(child.stdout.take().unwrap());
        let (errors, err_reader) = collect(child.stderr.take().unwrap());
        Self {
            stdin: child.stdin.take(),
            child,
            output,
            readers: vec![out_reader, err_reader],
            errors,
            file: None,
        }
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// La carpeta de su guion.
    pub fn dir(&self) -> &Path {
        self.file.as_ref().unwrap().dir()
    }

    pub fn send(&mut self, bytes: &[u8]) {
        self.stdin.as_mut().unwrap().write_all(bytes).unwrap();
    }

    pub fn close_input(&mut self) {
        self.stdin = None;
    }

    pub fn output(&self) -> Vec<u8> {
        self.output.lock().unwrap().clone()
    }

    pub fn is_running(&mut self) -> bool {
        self.child.try_wait().unwrap().is_none()
    }

    /// Si la salida no ha dado todavía el fin, porque algún proceso la tiene.
    pub fn output_is_open(&self) -> bool {
        !self.readers[0].is_finished()
    }

    /// Espera a que `ready` encuentre algo en la salida.
    pub fn wait_for<T>(&self, what: &str, ready: impl Fn(&[u8]) -> Option<T>) -> T {
        let start = Instant::now();
        loop {
            let output = self.output();
            if let Some(found) = ready(&output) {
                return found;
            }
            assert!(
                start.elapsed() < LIMIT,
                "no llegó {what}; la salida es «{}» y los errores, «{}»",
                show(&output),
                show(&self.errors.lock().unwrap()),
            );
            thread::sleep(Duration::from_millis(2));
        }
    }

    /// Espera a que escriba `text`.
    pub fn wait_text(&self, text: &str) {
        self.wait_for(text, |output| {
            contains(output, text.as_bytes()).then_some(())
        });
    }

    /// Espera el primer aviso del que `pick` saque algo.
    pub fn wait_report<T>(&self, what: &str, pick: impl Fn(&Report) -> Option<T>) -> T {
        self.wait_for(what, |output| reports(output).iter().find_map(&pick))
    }

    /// Lo mata, sin esperar.
    pub fn kill(&mut self) {
        self.child.kill().unwrap();
    }

    /// Le cierra la entrada, espera a que acabe y da lo que dejó. Mata antes a
    /// sus hijos: en Windows heredan la tubería, y no se cerraría.
    pub fn finish(mut self) -> Finished {
        self.close_input();
        let start = Instant::now();
        let status = loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                break status;
            }
            assert!(
                start.elapsed() < LIMIT,
                "no acaba; la salida es «{}»",
                show(&self.output())
            );
            thread::sleep(Duration::from_millis(2));
        };
        self.kill_children();
        for reader in self.readers.drain(..) {
            reader.join().unwrap();
        }
        Finished {
            code: status.code(),
            output: self.output(),
            errors: String::from_utf8(self.errors.lock().unwrap().clone()).unwrap(),
        }
    }

    fn kill_children(&self) {
        // Aquí se llega también con un test que falla: nada de `unwrap`.
        let output = match self.output.lock() {
            Ok(output) => output.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        };
        for report in reports(&output) {
            if let Report::Child(pid) = report {
                kill_process(pid);
            }
        }
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.kill_children();
    }
}

fn collect(mut from: impl Read + Send + 'static) -> (Arc<Mutex<Vec<u8>>>, JoinHandle<()>) {
    let all = Arc::new(Mutex::new(Vec::new()));
    let into = Arc::clone(&all);
    let reader = thread::spawn(move || {
        let mut buffer = vec![0; 64 * 1024];
        while let Ok(count @ 1..) = from.read(&mut buffer) {
            into.lock().unwrap().extend_from_slice(&buffer[..count]);
        }
    });
    (all, reader)
}

pub fn contains(bytes: &[u8], text: &[u8]) -> bool {
    bytes.windows(text.len()).any(|window| window == text)
}

/// Mata un `fake-agent` por su identificador. Si ese proceso ya no está, no
/// hace nada.
fn kill_process(pid: u32) {
    let mut command = if cfg!(windows) {
        let mut command = Command::new("taskkill");
        // Con el nombre, por si Windows ya le dio el identificador a otro.
        command.args(["/F", "/FI", "IMAGENAME eq fake-agent.exe", "/FI"]);
        command.arg(format!("PID eq {pid}"));
        command
    } else {
        let mut command = Command::new("kill");
        command.args(["-KILL", &pid.to_string()]);
        command
    };
    let _ = command.output();
}

/// Si hay un `fake-agent` vivo con ese identificador.
pub fn is_alive(pid: u32) -> bool {
    if cfg!(windows) {
        let output = Command::new("tasklist")
            .args(["/NH", "/FO", "CSV", "/FI", &format!("PID eq {pid}")])
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).contains("fake-agent.exe")
    } else {
        let status = Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(Stdio::null())
            .status()
            .unwrap();
        status.success()
    }
}

/// Espera a que no quede ese proceso.
pub fn wait_gone(pid: u32) {
    let start = Instant::now();
    while is_alive(pid) {
        assert!(start.elapsed() < LIMIT, "el proceso {pid} sigue vivo");
        thread::sleep(Duration::from_millis(20));
    }
}
