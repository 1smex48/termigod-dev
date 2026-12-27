//! Los programas de mentira con los que se mide la latencia: un pseudoterminal
//! ([`Pty`]) sin ConPTY ni ningún proceso, que da los bytes que se le dicen y
//! apunta cuándo. Así lo que se mide es lo de Termigod y no la consola.

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::process::ExitStatus;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use tg_pty::{ExitWaiter, Pty, PtySystem, SpawnSpec};
use tg_vt::GridSize;

/// De dónde sale la hora.
pub(crate) type Now = fn() -> Instant;

/// Lo que el programa escribe de una vez.
#[derive(Debug, Clone)]
pub(crate) struct Step {
    /// Lo que va delante, en las lecturas que hagan falta. No se apunta.
    pub(crate) before: Arc<[u8]>,
    /// Lo que se mide. Sale entero en una sola lectura.
    pub(crate) timed: Vec<u8>,
}

/// Un pseudoterminal con un programa de mentira. No lee su entrada, y solo acaba
/// cuando se lo cierran o cuando no le queda nada que escribir.
pub(crate) struct Program {
    reader: Option<Box<dyn Read + Send>>,
    waiter: Option<Waiter>,
    /// Mientras esté abierto. Al soltarlos se enteran los del otro extremo.
    open: Vec<Sender<()>>,
}

impl Program {
    fn new(reader: impl Read + Send + 'static, mut open: Vec<Sender<()>>) -> Self {
        let (running, closed) = mpsc::channel();
        open.push(running);
        Self {
            reader: Some(Box::new(reader)),
            waiter: Some(Waiter(closed)),
            open,
        }
    }

    /// Uno que escribe los pasos que le llegan por `steps`, y antes de cada uno
    /// está callado `pause`. Acaba cuando no le puede llegar ninguno más.
    ///
    /// Con `clock`, apunta la hora a la que da lo que se mide de cada paso,
    /// **justo antes de que vuelva la lectura que lo lleva**.
    pub(crate) fn script(
        steps: Receiver<Step>,
        pause: Duration,
        clock: Option<(Now, Sender<Instant>)>,
    ) -> Self {
        let script = Script {
            steps,
            pause,
            clock,
            step: None,
            given: 0,
        };
        Self::new(script, Vec::new())
    }

    /// Uno que escribe `block` una y otra vez, tan deprisa como se lea, hasta que
    /// se lo cierran. En `given` cuenta los bytes que ha dado.
    pub(crate) fn flood(block: Arc<[u8]>, given: Arc<AtomicU64>) -> Self {
        let (running, closed) = mpsc::channel();
        let flood = Flood {
            block,
            at: 0,
            given,
            closed,
        };
        Self::new(flood, vec![running])
    }
}

/// Los programas que se van a abrir, en ese orden.
pub(crate) struct Programs(Mutex<VecDeque<Program>>);

impl Programs {
    pub(crate) fn new(programs: impl IntoIterator<Item = Program>) -> Self {
        Self(Mutex::new(programs.into_iter().collect()))
    }
}

impl PtySystem for Programs {
    fn spawn(&self, _: SpawnSpec) -> tg_pty::Result<Box<dyn Pty>> {
        let mut programs = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match programs.pop_front() {
            Some(program) => Ok(Box::new(program)),
            None => Err(tg_pty::Error::new("lanzar el programa", "no queda ninguno")),
        }
    }
}

fn taken() -> tg_pty::Error {
    tg_pty::Error::new("dar un extremo", "ya se ha dado")
}

impl Pty for Program {
    fn take_reader(&mut self) -> tg_pty::Result<Box<dyn Read + Send>> {
        self.reader.take().ok_or_else(taken)
    }

    fn take_writer(&mut self) -> tg_pty::Result<Box<dyn Write + Send>> {
        Ok(Box::new(io::sink()))
    }

    fn resize(&self, _: GridSize) -> tg_pty::Result<()> {
        Ok(())
    }

    fn try_wait(&mut self) -> tg_pty::Result<Option<ExitStatus>> {
        Ok(self.open.is_empty().then(ExitStatus::default))
    }

    fn exit_waiter(&mut self) -> tg_pty::Result<Box<dyn ExitWaiter>> {
        match self.waiter.take() {
            Some(waiter) => Ok(Box::new(waiter)),
            None => Err(taken()),
        }
    }

    fn pid(&self) -> u32 {
        0
    }

    fn kill(&mut self) -> tg_pty::Result<()> {
        self.close()
    }

    fn close(&mut self) -> tg_pty::Result<()> {
        self.open.clear();
        Ok(())
    }
}

/// Espera a que se cierre el pseudoterminal.
struct Waiter(Receiver<()>);

impl ExitWaiter for Waiter {
    fn wait(self: Box<Self>) -> tg_pty::Result<ExitStatus> {
        // Nadie manda nada: vuelve cuando se suelta el otro extremo.
        let _ = self.0.recv();
        Ok(ExitStatus::default())
    }
}

/// Ver [`Program::script`].
struct Script {
    steps: Receiver<Step>,
    pause: Duration,
    clock: Option<(Now, Sender<Instant>)>,
    /// El que está escribiendo, y cuánto ha dado ya de lo que va delante.
    step: Option<Step>,
    given: usize,
}

impl Read for Script {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let step = match self.step.take() {
            Some(step) => step,
            None => {
                let Ok(step) = self.steps.recv() else {
                    return Ok(0);
                };
                if !self.pause.is_zero() {
                    thread::sleep(self.pause);
                }
                self.given = 0;
                step
            }
        };
        let mut before = &step.before[self.given..];
        if !before.is_empty() {
            let count = before.read(buffer)?;
            self.given += count;
            self.step = Some(step);
            return Ok(count);
        }
        let count = step.timed.len();
        buffer
            .get_mut(..count)
            .ok_or_else(|| io::Error::other("lo que se mide no cabe en una lectura"))?
            .copy_from_slice(&step.timed);
        if let Some((now, given)) = &self.clock {
            // Si ya no lo quiere nadie, da igual.
            let _ = given.send(now());
        }
        Ok(count)
    }
}

/// Ver [`Program::flood`].
struct Flood {
    block: Arc<[u8]>,
    at: usize,
    given: Arc<AtomicU64>,
    closed: Receiver<()>,
}

impl Read for Flood {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.closed.try_recv() == Err(TryRecvError::Disconnected) {
            return Ok(0);
        }
        if self.at == self.block.len() {
            self.at = 0;
        }
        let count = (&self.block[self.at..]).read(buffer)?;
        self.at += count;
        self.given.fetch_add(count as u64, Ordering::Relaxed);
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lo que da cada lectura, con sitio para cuatro bytes.
    fn read(reader: &mut dyn Read) -> String {
        let mut buffer = [0; 4];
        let count = reader.read(&mut buffer).unwrap();
        String::from_utf8(buffer[..count].to_vec()).unwrap()
    }

    fn step(before: &str, timed: &str) -> Step {
        Step {
            before: before.as_bytes().into(),
            timed: timed.into(),
        }
    }

    #[test]
    fn lo_que_se_mide_sale_entero_en_su_lectura_y_solo_de_eso_se_apunta_la_hora() {
        let (steps, receiver) = mpsc::channel();
        let (sender, given) = mpsc::channel();
        let clock = Some((Instant::now as Now, sender));
        let mut program = Program::script(receiver, Duration::ZERO, clock);
        let mut reader = program.take_reader().unwrap();
        assert!(program.take_reader().is_err());
        steps.send(step("abcdef", "XY")).unwrap();
        steps.send(step("", "Z")).unwrap();
        drop(steps);

        assert_eq!(read(&mut reader), "abcd");
        assert_eq!(read(&mut reader), "ef");
        assert!(given.try_recv().is_err());
        let before = Instant::now();
        assert_eq!(read(&mut reader), "XY");
        let first = given.try_recv().unwrap();
        assert!(before <= first && first <= Instant::now());
        assert_eq!(read(&mut reader), "Z");
        assert!(first <= given.try_recv().unwrap());
        // No va a haber más.
        assert_eq!(read(&mut reader), "");
        assert!(given.try_recv().is_err());
    }

    #[test]
    fn lo_que_no_cabe_en_una_lectura_no_se_puede_medir() {
        let (steps, receiver) = mpsc::channel();
        let mut program = Program::script(receiver, Duration::ZERO, None);
        steps.send(step("", "abcde")).unwrap();
        let mut reader = program.take_reader().unwrap();
        assert!(reader.read(&mut [0; 4]).is_err());
    }

    #[test]
    fn la_pausa_es_antes_de_apuntar_la_hora() {
        let pause = Duration::from_millis(20);
        let (steps, receiver) = mpsc::channel();
        let (sender, given) = mpsc::channel();
        let clock = Some((Instant::now as Now, sender));
        let mut reader = Program::script(receiver, pause, clock)
            .take_reader()
            .unwrap();
        let start = Instant::now();
        steps.send(step("", "a")).unwrap();
        read(&mut reader);
        assert!(given.try_recv().unwrap() - start >= pause);
    }

    #[test]
    fn la_inundacion_no_para_hasta_que_se_cierra_y_entonces_sale_el_programa() {
        let given = Arc::new(AtomicU64::new(0));
        let mut program = Program::flood(b"abcdef"[..].into(), Arc::clone(&given));
        let mut reader = program.take_reader().unwrap();
        let waiter = program.exit_waiter().unwrap();
        for expected in ["abcd", "ef", "abcd", "ef"] {
            assert_eq!(read(&mut reader), expected);
        }
        assert_eq!(given.load(Ordering::Relaxed), 12);
        assert_eq!(program.try_wait().unwrap(), None);
        // Quien espera a que salga, espera.
        let (sender, exit) = mpsc::channel();
        thread::spawn(move || sender.send(waiter.wait().unwrap()));
        assert!(exit.recv_timeout(Duration::from_millis(20)).is_err());
        program.close().unwrap();
        assert_eq!(read(&mut reader), "");
        assert!(exit.recv().unwrap().success());
        assert!(program.try_wait().unwrap().is_some());
    }

    #[test]
    fn se_abren_en_orden_y_no_hay_mas() {
        let flood = |text: &str| Program::flood(text.as_bytes().into(), Arc::default());
        let programs = Programs::new([flood("a"), flood("b")]);
        let spec = || crate::latency::tests::spec().spawn;
        for expected in ["a", "b"] {
            let mut pty = programs.spawn(spec()).unwrap();
            assert_eq!(read(&mut pty.take_reader().unwrap()), expected);
        }
        assert!(programs.spawn(spec()).is_err());
    }
}
