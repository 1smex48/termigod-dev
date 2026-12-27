//! La implementación de Windows, sobre el par de ConPTY empaquetado.
//!
//! Sale de `spikes/s4-conpty/src/pty_own.rs` y `win.rs`, el prototipo, con los
//! arreglos que pidió la nota 0003 («Decisiones (2026-12-17)», puntos 1, 3 y
//! 5). Lo que cuida cada módulo:
//!
//! - `pair`: el par, comprobado y cargado una vez por proceso, y su anfitrión.
//! - `console`: el pseudoterminal, sus flags y su cierre en otro hilo.
//! - `resize`: los cambios de tamaño, en otro.
//! - `job`: el árbol de programas y la política de cierre.
//! - `attached`: los que siguen en el terminal aunque salieran del árbol.
//! - `command`: la ruta, la línea, el entorno y la carpeta.
//! - `process`: el programa, que nace suspendido y dentro de su job.
//! - `program`: uno sin terminal, que usa `command`, `process` y `job`.
//! - `pipe`: las dos tuberías, que se acaban cuando acaba el anfitrión.
//!
//! El escritor es el mismo que en Unix: la cola de `src/queue.rs`.

mod attached;
mod command;
mod console;
mod job;
mod pair;
mod pipe;
mod process;
pub(crate) mod program;
mod resize;

use std::io::{self, Read, Write};
use std::os::windows::io::{AsHandle, OwnedHandle};
use std::path::Path;
use std::process::ExitStatus;
use std::sync::Arc;

use tg_types::GridSize;
use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;

use self::attached::Attached;
use self::command::Command;
use self::console::{PseudoConsole, coord, width_flags};
use self::job::Job;
use self::pair::Pair;
use self::pipe::{HostPipe, PipeReader};
use self::process::{Link, Process, Suspended};
use crate::queue::QueueWriter;
use crate::{ClosePolicy, Error, ExitWaiter, Pty, PtySystem, Result, SpawnSpec};

/// Lo que se pedía cuando falla algo de [`PtySystem::spawn`].
const SPAWN: &str = "lanzar el programa";

/// Los pseudoterminales de Windows, sobre el par de ConPTY empaquetado.
pub struct ConptySystem {
    pair: &'static Pair,
}

impl ConptySystem {
    /// Carga el par de la carpeta `dir`, donde tienen que estar `conpty.dll` y
    /// `OpenConsole.exe`, los dos de la versión 1.25.2611.9001 (paquete
    /// 1.25.261109001). `dir` es una ruta completa.
    ///
    /// Es un error que falte uno, que sea de otra versión, que no se pueda
    /// cargar o que este proceso tenga ya otra `conpty.dll`. El ConPTY que trae
    /// Windows no se usa nunca en su lugar.
    ///
    /// Se carga una vez por proceso: pedir otra vez la misma carpeta da lo
    /// mismo, y pedir otra es un error.
    pub fn load(dir: &Path) -> Result<Self> {
        Ok(Self {
            pair: pair::load(dir)?,
        })
    }

    fn open(&self, spec: &SpawnSpec, flags: u32) -> Result<ConptyPty> {
        // Lo que no depende de Windows, antes de crear nada.
        let size = coord(SPAWN, spec.size)?;
        let mut command = Command::new(&spec.command, &spec.cwd, &spec.env)?;

        hear_ctrl_c()?;
        let (input, output) = (pipe::input()?, pipe::output()?);
        let mut console = PseudoConsole::open(self.pair, size, input.host, output.host, flags)?;
        let host = Arc::new(console.host()?);
        let input = HostPipe::new(input.ours, Arc::clone(&host))?;
        let output = HostPipe::new(output.ours, Arc::clone(&host))?;
        // Desde aquí, lo que falle suelta el programa sin que haya ejecutado
        // nada, y muere.
        let job = Job::new(spec.on_close)?;
        let program = Suspended::create(&mut command, Link::Console(&console), &job)?;
        console.release()?;
        let process = program.resume()?;
        job.started(spec.on_close)?;
        console.started(&process);
        Ok(ConptyPty {
            console: Some(console),
            host,
            killed: false,
            on_close: spec.on_close,
            job,
            process,
            output: Some(output),
            input: Some(input),
        })
    }
}

impl PtySystem for ConptySystem {
    fn spawn(&self, spec: SpawnSpec) -> Result<Box<dyn Pty>> {
        let flags = width_flags(spec.glyph_width);
        Ok(Box::new(self.open(&spec, flags)?))
    }
}

/// Deja que Ctrl+C les llegue a los programas del terminal.
///
/// Un proceso hereda de quien lo lanza que se ignore Ctrl+C, y este pudo
/// heredarlo también: lo hacen los que crea `CREATE_NEW_PROCESS_GROUP`, como
/// los que lanzan algunos agentes. No hay forma de saber si estaba así, y la
/// función no toca los manejadores que tenga puestos este proceso (nota 0006,
/// «Observaciones para otras notas»).
fn hear_ctrl_c() -> Result<()> {
    // SAFETY: sin manejador, solo cambia una marca de este proceso.
    if unsafe { SetConsoleCtrlHandler(None, 0) } == 0 {
        return Err(Error::system(
            SPAWN,
            "no se pudo dejar pasar Ctrl+C",
            &io::Error::last_os_error(),
        ));
    }
    Ok(())
}

struct ConptyPty {
    /// `None` cuando ya se cerró. Soltarlo lo cierra en otro hilo.
    console: Option<PseudoConsole>,
    host: Arc<OwnedHandle>,
    /// Si ya se ha llamado a [`Pty::kill`].
    killed: bool,
    on_close: ClosePolicy,
    job: Job,
    process: Process,
    output: Option<HostPipe>,
    input: Option<HostPipe>,
}

impl ConptyPty {
    /// Acaba con el anfitrión si ya se ha matado y se ha cerrado, en el orden que
    /// sea: ya no se va a escribir nada que importe.
    ///
    /// Si no, seguiría ahí mientras un programa que no usa el terminal tenga
    /// handles suyos heredados, y el lector no llegaría al final. Cerrar después
    /// de matar no basta: lo que se mata puede no haber muerto todavía cuando le
    /// llega el cierre. Lo que estuviera arrancando ya no puede conectarse, y no
    /// arranca.
    fn end_host(&self) {
        if self.killed && self.console.is_none() {
            process::kill(self.host.as_handle());
        }
    }
}

impl Drop for ConptyPty {
    /// Al soltarse el job, una sesión de agente moriría de todas formas, pero
    /// entonces la mata Windows y sus programas acaban con el código 0, como si
    /// hubieran acabado bien.
    fn drop(&mut self) {
        // Si falla no hay a quién decírselo, y queda lo que hace Windows.
        let _ = self.close();
    }
}

impl Pty for ConptyPty {
    fn take_reader(&mut self) -> Result<Box<dyn Read + Send>> {
        let pipe = take(&mut self.output, "tomar el lector")?;
        Ok(Box::new(PipeReader(pipe)))
    }

    fn take_writer(&mut self) -> Result<Box<dyn Write + Send>> {
        let pipe = take(&mut self.input, "tomar el escritor")?;
        // Al acabar suelta la tubería, y eso es el fin de la entrada.
        Ok(Box::new(QueueWriter::start(pipe, || ())?))
    }

    fn resize(&self, size: GridSize) -> Result<()> {
        match &self.console {
            Some(console) => console.resize(size),
            None => Err(Error::new("redimensionar", "ya está cerrado")),
        }
    }

    fn try_wait(&mut self) -> Result<Option<ExitStatus>> {
        self.process.wait(0)
    }

    fn exit_waiter(&mut self) -> Result<Box<dyn ExitWaiter>> {
        Ok(Box::new(self.process.clone()))
    }

    fn pid(&self) -> u32 {
        self.process.pid
    }

    fn kill(&mut self) -> Result<()> {
        // Antes que el job, para saber a quién se mata y encontrar lo que
        // acababa de crear.
        let mut attached = Attached::new(&self.host, &self.process);
        let killed = attached.kill();
        self.killed = true;
        self.job.kill()?;
        self.end_host();
        // Sin anfitrión no puede llegar nadie más.
        if self.console.is_some() {
            attached.keep_killing()?;
        }
        killed
    }

    fn close(&mut self) -> Result<()> {
        let Some(console) = self.console.take() else {
            return Ok(());
        };
        let killed = match self.on_close {
            ClosePolicy::LeaveDetached => Ok(()),
            // Antes de que les llegue el aviso de cierre, para que el código de
            // salida sea siempre el mismo.
            ClosePolicy::KillTree => self.job.kill(),
        };
        drop(console);
        self.end_host();
        killed
    }
}

fn take(end: &mut Option<HostPipe>, operation: &str) -> Result<HostPipe> {
    end.take()
        .ok_or_else(|| Error::new(operation, "ya se había entregado"))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use super::*;
    use crate::{CommandSpec, GlyphWidth};

    /// Tiempo de sobra para que un programa acabe, en milisegundos.
    const LIMIT: u32 = 60_000;

    fn system() -> ConptySystem {
        // `crates/core/tg-pty`.
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(3)
            .unwrap();
        ConptySystem::load(&root.join("target/native/conpty-1.25.261109001")).unwrap()
    }

    /// Este mismo binario de tests, para que diga los que tiene y acabe.
    fn list_tests() -> SpawnSpec {
        SpawnSpec {
            command: CommandSpec::Args {
                program: std::env::current_exe().unwrap(),
                args: vec!["--list".into()],
            },
            cwd: PathBuf::from(env!("CARGO_MANIFEST_DIR")),
            env: std::env::vars_os().collect(),
            size: GridSize::new(300, 24).unwrap(),
            glyph_width: GlyphWidth::Grapheme,
            on_close: ClosePolicy::KillTree,
        }
    }

    /// Lo pide la nota 0006 («Observaciones para otras notas»): otro proyecto
    /// abre con flags 0 para no quedarse esperando a saber dónde está el cursor,
    /// y aun así contesta a `ESC[6n` al arrancar.
    ///
    /// Con este par no hace falta: no lo pregunta. Pregunta `ESC[c`, y arranca
    /// aunque nadie conteste. `spawn` no usa nunca los flags 0, porque siempre
    /// dice cómo se mide la anchura.
    #[test]
    fn con_flags_0_arranca_sin_que_nadie_conteste() {
        let mut pty = system().open(&list_tests(), 0).unwrap();
        let mut reader = pty.take_reader().unwrap();
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let mut output = Vec::new();
            reader.read_to_end(&mut output).unwrap();
            sender.send(output)
        });
        let limit = Duration::from_millis(LIMIT.into());
        let output = receiver.recv_timeout(limit).unwrap();
        let output = String::from_utf8_lossy(&output);
        assert!(output.contains("con_flags_0_arranca"), "{output:?}");
        assert!(output.contains("\x1b[c"), "{output:?}");
        assert!(!output.contains("\x1b[6n"), "{output:?}");
        let status = pty.process.wait(LIMIT).unwrap().unwrap();
        assert_eq!(status.code(), Some(0));
    }

    /// Un pseudoterminal sin programa, y los extremos de este proceso.
    fn console() -> (PseudoConsole, impl Sized) {
        let (input, output) = (pipe::input().unwrap(), pipe::output().unwrap());
        let console = PseudoConsole::open(
            system().pair,
            coord(SPAWN, list_tests().size).unwrap(),
            input.host,
            output.host,
            width_flags(GlyphWidth::Grapheme),
        );
        (console.unwrap(), (input.ours, output.ours))
    }

    /// Un programa recién creado, su job y lo que hay que tener mientras tanto: el
    /// pseudoterminal en el que está.
    fn suspended(policy: ClosePolicy) -> (Suspended, Job, impl Sized) {
        let (console, ends) = console();
        let spec = list_tests();
        let mut command = Command::new(&spec.command, &spec.cwd, &spec.env).unwrap();
        let job = Job::new(policy).unwrap();
        let program = Suspended::create(&mut command, Link::Console(&console), &job).unwrap();
        (program, job, (console, ends))
    }

    /// Antes se mira que el archivo esté, así que solo pasaría si se va justo
    /// entre las dos cosas.
    #[test]
    fn otro_anfitrion_es_un_error() {
        let (console, _ends) = console();
        console.host().unwrap();
        let other = Path::new(r"C:\otra\OpenConsole.exe");
        let error = system().pair.expecting(other).host(console.raw());
        let error = error.unwrap_err();
        assert!(error.detail().contains(r"\OpenConsole.exe», y"), "{error}");
        assert!(error.detail().contains(r"«C:\otra\"), "{error}");
        assert!(error.detail().contains("reinicie"), "{error}");
    }

    /// Al que matan mientras lanza un programa no le da tiempo a nada, y Windows cierra sus
    /// handles. Si el programa no estuviera ya en su job, o no fuera de los que matan al
    /// cerrarse, se quedaría parado para siempre. Con un proceso al que matan de verdad, en
    /// `tests/conpty/killed.rs`.
    #[test]
    fn nace_dentro_de_su_job() {
        for policy in [ClosePolicy::LeaveDetached, ClosePolicy::KillTree] {
            let (program, job, _guard) = suspended(policy);
            let process = program.process.clone();
            assert_eq!(process.wait(100).unwrap(), None);
            drop(job);
            let status = process.wait(LIMIT).unwrap();
            // Con el código que pone Windows, y no con el de `Suspended` al soltarlo.
            assert_eq!(status.and_then(|status| status.code()), Some(0));
            drop(program);
        }
    }

    /// Es lo que pasa si falla algo después de crearlo.
    #[test]
    fn lo_que_no_llega_a_arrancar_muere() {
        let (program, _job, _guard) = suspended(ClosePolicy::KillTree);
        let process = program.process.clone();
        assert_eq!(process.wait(100).unwrap(), None);
        drop(program);
        let status = process.wait(LIMIT).unwrap().unwrap();
        assert_eq!(status.code(), Some(job::KILLED as i32));
    }

    #[test]
    fn no_poder_ponerlo_en_marcha_es_un_error() {
        // Un handle que no es de un hilo no se puede poner en marcha.
        let (mut program, _job, _guard) = suspended(ClosePolicy::KillTree);
        let process = program.process.clone();
        program.thread = program.as_handle().try_clone_to_owned().unwrap();
        let error = program.resume().err().unwrap();
        assert!(error.detail().contains("poner en marcha"), "{error}");
        let status = process.wait(LIMIT).unwrap().unwrap();
        assert_eq!(status.code(), Some(job::KILLED as i32));
    }
}
