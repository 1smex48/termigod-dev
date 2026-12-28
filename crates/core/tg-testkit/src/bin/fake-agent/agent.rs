//! Ejecuta un guion, orden a orden.

use std::env;
use std::ffi::OsStr;
use std::io::{self, BufRead, BufReader, ErrorKind};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use signal_hook::SigId;
use signal_hook::consts::SIGINT;
use tg_testkit::fake_agent::{CtrlC, EXIT_FAILED, Order, Report, Role, Script, write_flood};

use crate::acting::Memory;
use crate::composer::{Composer, Until};
use crate::folder;
use crate::input::{Input, Wait};
use crate::output::Output;
use crate::system;
use crate::{Failure, HANG, WITH_CHILD};

/// Cuántos bytes recibidos van en un aviso. Con ellos cabe en 80 columnas,
/// aunque vayan todos con escape.
const RECEIVED_PER_REPORT: usize = 16;

/// Cada cuánto se mira si cambió el tamaño. En Unix hay una señal para eso y
/// en Windows no: así es igual en todos.
const SIZE_POLL: Duration = Duration::from_millis(10);

/// Cada cuánto se mira si llegó Ctrl+C.
const CTRL_C_POLL: Duration = Duration::from_millis(5);

/// Ejecuta `script` y devuelve su código de salida, con el terminal como
/// estaba salvo tras `die`. Un error dice qué orden no se pudo cumplir. Con
/// `acting` hace de ese agente, con esas conversaciones.
pub fn run(script: &Script, output: Output, acting: Option<(Role, Memory)>) -> Result<u8, Failure> {
    let (role, memory) = acting.unzip();
    let failed = |what: &str, error: io::Error| (EXIT_FAILED, format!("{what}: {error}"));
    let mut agent = Agent {
        output: Arc::new(output),
        input: Input::open().map_err(|error| failed("la entrada", error))?,
        ctrl_c: None,
        memory,
        composer: Composer::new(role),
        is_paste_on: false,
    };
    // Antes de la primera orden, y no al esperar: quien ve que está en reposo ya le puede
    // escribir.
    if agent.memory.is_some() && agent.input.is_terminal() {
        let raw = agent.input.terminal.set_raw();
        raw.map_err(|error| failed("el modo crudo", error))?;
    }
    let mut ending = Ok(0);
    let mut orders = script.orders().iter();
    while let Some(order) = orders.next() {
        match order {
            Order::Exit(code) => ending = Ok(*code),
            Order::Die(code) => return Ok(*code),
            Order::Prompt { .. } | Order::WaitPaste(_) | Order::Menu(_) => {
                match agent.wait(order) {
                    Ok(true) => {}
                    Ok(false) => break,
                    Err(error) => {
                        ending = Err(failed(&format!("`{order}`"), error));
                        break;
                    }
                }
            }
            Order::IfReply { timeout_ms, bytes } => {
                match agent.is_answered(milliseconds(*timeout_ms), bytes) {
                    Ok(true) => {}
                    Ok(false) => drop(orders.next()),
                    Err(error) => {
                        ending = Err(failed(&format!("`{order}`"), error));
                        break;
                    }
                }
            }
            _ => {
                if let Err(error) = agent.execute(order) {
                    ending = Err(failed(&format!("`{order}`"), error));
                    break;
                }
            }
        }
    }
    let restored = agent
        .input
        .terminal
        .set_cooked()
        .and(agent.output.restore());
    let code = ending?;
    restored.map_err(|error| failed("al dejar el terminal como estaba", error))?;
    Ok(code)
}

struct Agent {
    output: Arc<Output>,
    input: Input,
    /// Lo que se hace con Ctrl+C, para quitarlo si el guion lo cambia.
    ctrl_c: Option<SigId>,
    /// Las conversaciones del agente del que hace, si hace de uno.
    memory: Option<Memory>,
    /// Donde se le escribe, con el pegado entre corchetes pedido.
    composer: Composer,
    /// Si lo ha pedido.
    is_paste_on: bool,
}

impl Agent {
    fn execute(&mut self, order: &Order) -> io::Result<()> {
        if let Order::Paste(on) = order {
            self.is_paste_on = *on;
        }
        if let Some(bytes) = order.sequence() {
            return self.output.write(&bytes);
        }
        match order {
            Order::Flood(mebibytes) => write_flood(*mebibytes, |block| self.output.write(block)),
            Order::Sleep(ms) => {
                thread::sleep(milliseconds(*ms));
                Ok(())
            }
            Order::Hang => loop {
                thread::park();
            },
            Order::Raw => {
                self.need_terminal()?;
                self.input.terminal.set_raw()
            }
            Order::Cooked => self.input.terminal.set_cooked(),
            Order::Query { timeout_ms, bytes } => self.query(milliseconds(*timeout_ms), bytes),
            Order::Read(marker) => self.read(marker.as_deref()),
            Order::Keys => {
                self.need_terminal()?;
                let output = &self.output;
                self.input
                    .terminal
                    .read_keys(&mut |report| output.report(&report))
            }
            Order::Pid => self.report(Report::Pid(std::process::id())),
            Order::Size => self.report(Report::Size(system::size())),
            Order::WatchSize(ms) => self.watch_size(milliseconds(*ms)),
            Order::Env(name) => self.report(Report::Env {
                name: name.clone(),
                value: env::var_os(name).map(|value| value.as_encoded_bytes().to_vec()),
            }),
            Order::Cwd => self.report(cwd_report(&env::current_dir()?)),
            Order::Args => self.report(args_report()),
            Order::CreateFile { name, bytes } => folder::create(name, bytes),
            Order::ChangeFile { name, bytes } => folder::change(name, bytes),
            Order::DeleteFile(name) => folder::delete(name),
            Order::Commit(message) => self.report(Report::Committed(folder::commit(message)?)),
            Order::OnCtrlC(action) => self.on_ctrl_c(*action),
            Order::Child { detached } => self.child(*detached),
            Order::Family => self.family(),
            Order::Remember => match &self.memory {
                Some(memory) => memory.remember(),
                None => Err(io::Error::other("no hace de ningún agente")),
            },
            // Las que quedan son las que solo escriben, de arriba, y las
            // que cumple `run`.
            _ => Ok(()),
        }
    }

    fn report(&self, report: Report) -> io::Result<()> {
        self.output.report(&report)
    }

    fn need_terminal(&self) -> io::Result<()> {
        if self.input.is_terminal() {
            Ok(())
        } else {
            Err(io::Error::other("la entrada no es un terminal"))
        }
    }

    /// Escribe la consulta y espera la respuesta, en modo crudo si es un terminal.
    /// Da también cuánto tardó.
    fn ask(&mut self, timeout: Duration, bytes: &[u8]) -> io::Result<(Wait, Vec<u8>, Duration)> {
        let was_raw = self.input.terminal.is_raw();
        if self.input.is_terminal() {
            self.input.terminal.set_raw()?;
        }
        let start = Instant::now();
        if !bytes.is_empty() {
            self.output.write(bytes)?;
        }
        let (wait, bytes) = self.input.read_sequence(start + timeout)?;
        let elapsed = start.elapsed();
        if !was_raw {
            self.input.terminal.set_cooked()?;
        }
        Ok((wait, bytes, elapsed))
    }

    /// Si alguien contesta la consulta. Detrás va otra que contestan todos los
    /// terminales: si llega antes su respuesta, no hay nada que esperar. Lo que llegue
    /// delante de una respuesta, como una tecla, se queda para la orden siguiente.
    fn is_answered(&mut self, timeout: Duration, bytes: &[u8]) -> io::Result<bool> {
        let deadline = Instant::now() + timeout;
        let mut query = [bytes, b"\x1b[c"].concat();
        let mut typed = Vec::new();
        let mut answered = false;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let (wait, mut reply, _) = self.ask(left, &query)?;
            let start = reply.iter().position(|&byte| byte == 0x1b);
            typed.extend(reply.drain(..start.unwrap_or(reply.len())));
            if wait != Wait::More || reply.starts_with(b"\x1b[?") && reply.ends_with(b"c") {
                self.input.put_back(typed);
                return Ok(answered);
            }
            answered = true;
            query.clear();
        }
    }

    fn query(&mut self, timeout: Duration, bytes: &[u8]) -> io::Result<()> {
        let (wait, bytes, elapsed) = self.ask(timeout, bytes)?;
        let elapsed_ms = elapsed.as_millis().try_into().unwrap_or(u32::MAX);
        self.report(match wait {
            Wait::More => Report::Reply { elapsed_ms, bytes },
            Wait::Expired | Wait::Ended => Report::NoReply { elapsed_ms, bytes },
        })
    }

    fn read(&mut self, marker: Option<&[u8]>) -> io::Result<()> {
        let output = &self.output;
        let seen = self.input.read_until(marker, |bytes| {
            bytes
                .chunks(RECEIVED_PER_REPORT)
                .try_for_each(|chunk| output.report(&Report::Received(chunk.to_vec())))
        })?;
        self.report(if seen {
            Report::MarkerSeen
        } else {
            Report::InputEnded
        })
    }

    /// Cumple una orden de las que esperan a que le escriban. Da si sigue con la siguiente.
    fn wait(&mut self, order: &Order) -> io::Result<bool> {
        let until = match order {
            Order::Prompt { deaf } if !self.is_paste_on => return self.prompt(*deaf),
            Order::Prompt { deaf: true } => Until::Forever,
            Order::WaitPaste(_) if !self.is_paste_on => {
                return Err(io::Error::other("antes va `paste on`"));
            }
            Order::WaitPaste(pastes) => Until::Pastes(*pastes),
            Order::Menu(options) => Until::Choice(*options),
            _ => Until::Enter,
        };
        self.composer.wait(until, &mut self.input, &self.output)
    }

    /// Espera como un agente a que le escriban, y dice todo lo que le llega. Da si sigue: con
    /// el segundo Ctrl+C, o si ya no va a llegar nada, no.
    ///
    /// En un terminal hace falta el modo crudo, que al hacer de un agente ya está puesto: fuera
    /// de él, un Ctrl+C no se lee.
    fn prompt(&mut self, deaf: bool) -> io::Result<bool> {
        let mut received = Vec::new();
        let mut interrupts = 0;
        let goes_on = loop {
            let Some(byte) = self.input.next_byte()? else {
                break false;
            };
            received.push(byte);
            match byte {
                0x03 if interrupts == 1 => break false,
                0x03 => interrupts += 1,
                b'\r' | b'\n' if !deaf => break true,
                _ => {}
            }
        };
        for chunk in received.chunks(RECEIVED_PER_REPORT) {
            self.report(Report::Received(chunk.to_vec()))?;
        }
        Ok(goes_on)
    }

    fn watch_size(&self, time: Duration) -> io::Result<()> {
        let end = Instant::now() + time;
        let mut last = system::size();
        self.report(Report::Size(last))?;
        while Instant::now() < end {
            thread::sleep(SIZE_POLL);
            let now = system::size();
            if now != last {
                self.report(Report::Size(now))?;
                last = now;
            }
        }
        Ok(())
    }

    fn on_ctrl_c(&mut self, action: CtrlC) -> io::Result<()> {
        let id = match action {
            // Acaba dentro del propio aviso del sistema: funciona aunque el
            // guion esté parado escribiendo en una salida que nadie lee.
            CtrlC::Exit(code) => signal_hook::flag::register_conditional_shutdown(
                SIGINT,
                code.into(),
                Arc::new(AtomicBool::new(true)),
            )?,
            CtrlC::Ignore => {
                let arrived = Arc::new(AtomicBool::new(false));
                let id = signal_hook::flag::register(SIGINT, Arc::clone(&arrived))?;
                let output = Arc::clone(&self.output);
                thread::spawn(move || {
                    let mut count = 0;
                    loop {
                        if arrived.swap(false, Ordering::SeqCst) {
                            count += 1;
                            // Si la salida está cerrada, lo dirá el guion.
                            let _ = output.report(&Report::CtrlC(count));
                        }
                        thread::sleep(CTRL_C_POLL);
                    }
                });
                id
            }
        };
        if let Some(old) = self.ctrl_c.replace(id) {
            signal_hook::low_level::unregister(old);
        }
        Ok(())
    }

    fn child(&self, detached: bool) -> io::Result<()> {
        let mut command = Command::new(env::current_exe()?);
        command.arg(HANG);
        if detached {
            command.stdin(Stdio::null()).stdout(Stdio::null());
            system::detach(&mut command);
        }
        self.launched(&mut command)?;
        Ok(())
    }

    /// Un hijo que lanza otro.
    fn family(&self) -> io::Result<()> {
        let mut command = Command::new(env::current_exe()?);
        command.args([HANG, WITH_CHILD]);
        // Lo que dice al estar en marcha es el identificador del suyo.
        if let Some(said) = self.launched(&mut command)? {
            let grandchild = said.trim().parse();
            self.report(grandchild.map_or(Report::ChildFailed(0), Report::Child))?;
        }
        Ok(())
    }

    /// Lanza un hijo y cuenta si ha arrancado. Da lo que dice al hacerlo.
    fn launched(&self, command: &mut Command) -> io::Result<Option<String>> {
        let (report, said) = match launch(command) {
            Ok((mut child, said)) => {
                let pid = child.id();
                // En Unix, un hijo muerto sigue en la lista de procesos hasta
                // que su padre lo recoge.
                thread::spawn(move || child.wait());
                (Report::Child(pid), Some(said))
            }
            Err(error) => {
                let code = error.raw_os_error().unwrap_or(0);
                (Report::ChildFailed(code), None)
            }
        };
        self.report(report)?;
        Ok(said)
    }
}

/// Los argumentos de este proceso.
pub fn args_report() -> Report {
    let args: Vec<_> = env::args_os().skip(1).collect();
    Report::Args(args.join(OsStr::new(" ")).as_encoded_bytes().to_vec())
}

/// Esa carpeta, que es la actual.
pub fn cwd_report(cwd: &Path) -> Report {
    Report::Cwd(cwd.as_os_str().as_encoded_bytes().to_vec())
}

/// Lanza un `fake-agent --hang` y espera a que diga por su salida de error que
/// está en marcha. Da también lo que dice.
///
/// `spawn` vuelve antes, cuando en Windows el proceso todavía no se ha pegado a
/// la consola: si se cerraba justo entonces, seguía vivo.
///
/// No hace falta un plazo: si el hijo muere, la tubería se cierra, y ninguno
/// de los dos vive más que su límite.
pub fn launch(command: &mut Command) -> io::Result<(Child, String)> {
    let mut child = command.stderr(Stdio::piped()).spawn()?;
    let mut said = String::new();
    if let Some(errors) = child.stderr.take() {
        BufReader::new(errors).read_line(&mut said)?;
    }
    if said.is_empty() {
        return Err(ErrorKind::UnexpectedEof.into());
    }
    Ok((child, said))
}

fn milliseconds(ms: u32) -> Duration {
    Duration::from_millis(ms.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// El hijo, aquí, es este mismo binario de tests: con `--list` acaba sin
    /// escribir nada por la salida de error, y con una opción que no existe
    /// se queja por ella.
    #[test]
    fn lanzar_un_hijo_espera_a_que_diga_que_esta_en_marcha() {
        let launch = |arg: &str| {
            let mut command = Command::new(env::current_exe().unwrap());
            command.arg(arg).stdout(Stdio::null());
            launch(&mut command).map(|(mut child, _)| child.wait().unwrap())
        };
        let error = launch("--list").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
        assert!(!launch("--no-existe").unwrap().success());
    }
}
