//! Lo que comparten el `Pty`, su lector, su escritor y los hilos de un
//! pseudoterminal: el maestro, el programa y cómo se acaba todo.
//!
//! Cerrar un terminal tiene dos partes, y aquí van separadas para que el lector
//! pueda leer hasta el final:
//!
//! 1. **El aviso** ([`hang_up`](Terminal::hang_up)): SIGHUP y SIGCONT a quien
//!    los recibiría si se cerrara el maestro, que sigue abierto.
//! 2. **Colgar** ([`finish`](Terminal::finish)): soltar el maestro. Es cuando
//!    el programa ya ha acabado, cuando se le mata, o con el aviso si ya no hay
//!    lector o si el aviso solo lo puede dar el sistema. Lo que siga con el
//!    terminal abierto se queda sin él, como con cualquier terminal que se
//!    cierra, y el lector acaba aunque no quiera soltarlo.
//!
//! El programa, al acabar, se queda como zombi hasta que se suelta el `Pty`. Así
//! su identificador, que es también el de su grupo y el de su sesión, no pasa a
//! ser de otro, y `kill` no puede matar a quien no es: es lo que hace en Windows
//! tener abierto el handle del proceso.

use std::io::{PipeReader, PipeWriter, Write};
use std::os::fd::OwnedFd;
use std::os::unix::process::ExitStatusExt;
use std::process::ExitStatus;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use rustix::event::{PollFd, PollFlags, poll};
use rustix::io::Errno;
use rustix::process::{
    Pid, Signal, WaitId, WaitIdOptions, WaitIdStatus, WaitOptions, kill_process,
    kill_process_group, test_kill_process, waitid, waitpid,
};
use rustix::termios::tcgetpgrp;

use super::processes;
use super::tree::{Tree, has_group};
use crate::{Error, Result};

/// Lo que se pedía cuando falla [`Terminal::kill`].
const KILL: &str = "matar los programas";

/// Lo que se espera antes de volver a preguntar algo que el sistema ha
/// contestado sin decir nada útil, para no gastar un núcleo entero.
const PAUSE: Duration = Duration::from_millis(10);

pub(super) struct Terminal {
    /// El hijo directo, que es el líder de su grupo y de su sesión.
    pub(super) pid: Pid,
    /// Si se ha colgado.
    finished: AtomicBool,
    /// Una tubería que tiene algo que leer desde que se cuelga, y que nadie
    /// lee: despierta a todos los que esperan al terminal.
    notice: (PipeReader, PipeWriter),
    state: Mutex<State>,
    exited: Condvar,
}

struct State {
    /// `None` cuando ya se colgó. Cada uno que lo usa tiene su copia mientras.
    master: Option<Arc<OwnedFd>>,
    /// Cómo acabó el programa. Es un error si no se puede saber.
    exit: Option<Result<ExitStatus>>,
    /// Si se ha dado el aviso de cierre.
    hung_up: bool,
    /// Si se ha soltado el lector: ya nadie va a leer el final.
    reader_gone: bool,
    /// Si se ha soltado el `Pty`.
    released: bool,
}

impl Terminal {
    pub(super) fn new(pid: Pid, master: OwnedFd, notice: (PipeReader, PipeWriter)) -> Self {
        Self {
            pid,
            finished: AtomicBool::new(false),
            notice,
            state: Mutex::new(State {
                master: Some(Arc::new(master)),
                exit: None,
                hung_up: false,
                reader_gone: false,
                released: false,
            }),
            exited: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// El maestro, si no se ha colgado.
    pub(super) fn master(&self) -> Option<Arc<OwnedFd>> {
        self.lock().master.clone()
    }

    pub(super) fn is_finished(&self) -> bool {
        self.finished.load(Ordering::SeqCst)
    }

    /// Se ha soltado el lector: desde ahora, el aviso de cierre también cuelga.
    /// Dice si ya se había dado.
    pub(super) fn lose_reader(&self) -> bool {
        let mut state = self.lock();
        state.reader_gone = true;
        state.hung_up
    }

    /// Espera a que `master` esté listo para `what`, o a que se cuelgue. Puede
    /// volver antes de tiempo. Da lo que tiene el maestro.
    pub(super) fn wait_ready(&self, master: &OwnedFd, what: PollFlags) -> PollFlags {
        let mut fds = [
            PollFd::new(master, what),
            PollFd::new(&self.notice.0, PollFlags::IN),
        ];
        let result = poll(&mut fds, None);
        let found = fds[0].revents();
        if result.is_err() || found.contains(PollFlags::NVAL) {
            thread::sleep(PAUSE);
        }
        found
    }

    /// Da el aviso de cierre, una sola vez. Cuelga ya si no hay nada que
    /// esperar: el programa ha acabado, nadie va a leer lo último que diga, o
    /// el aviso solo se lo puede dar el sistema.
    pub(super) fn hang_up(&self) {
        let mut state = self.lock();
        if std::mem::replace(&mut state.hung_up, true) {
            return;
        }
        // Con el cerrojo, para que nadie recoja al programa mientras tanto.
        let warned = state.exit.is_none() && self.warn(&state);
        let finish = !warned || state.reader_gone;
        drop(state);
        if finish {
            self.finish();
        }
    }

    /// Avisa al programa y al grupo en primer plano, que son los que se enteran
    /// cuando se cierra de verdad un terminal: el programa, por el sistema, y el
    /// otro, cuando el programa acaba. A lo que un shell tenga en segundo plano
    /// se lo dice él, si quiere; y a lo que esté detenido, el shell o el sistema,
    /// cuando el shell acaba.
    ///
    /// Da `false` si el programa no admite señales de este proceso, porque es de
    /// otro usuario, como `sudo`. El sistema sí se las manda, al colgar.
    fn warn(&self, state: &State) -> bool {
        let front = state.master.as_ref().and_then(|master| self.front(master));
        let refused = test_kill_process(self.pid) == Err(Errno::PERM);
        // SIGCONT, para que se entere también uno que esté detenido.
        for signal in [Signal::HUP, Signal::CONT] {
            // Si ya no están, no hay a quién avisar.
            if front != Some(self.pid) {
                let _ = kill_process(self.pid, signal);
            }
            if let Some(front) = front {
                let _ = kill_process_group(front, signal);
            }
        }
        !refused
    }

    /// El grupo de procesos en primer plano.
    ///
    /// El terminal se acuerda de su número aunque ya no quede nadie en él, y
    /// podría ser de otro: solo vale si hay alguien de esta sesión.
    fn front(&self, master: &OwnedFd) -> Option<Pid> {
        let front = tcgetpgrp(master).ok()?;
        let (group, session) = (front.as_raw_pid(), self.pid.as_raw_pid());
        let ours = front == self.pid || has_group(&processes::list().ok()?, group, session);
        ours.then_some(front)
    }

    /// Mata la sesión del programa y cuelga. Con `whole`, mata también a sus
    /// descendientes que pidieron una sesión propia.
    pub(super) fn kill(&self, whole: bool) -> Result<()> {
        let mut state = self.lock();
        state.hung_up = true;
        let killed = match &state.exit {
            // Nadie guarda ya su número.
            Some(Err(error)) => Err(Error::new(
                KILL,
                format!("no se sabe cuáles son: {}", error.detail()),
            )),
            _ => kill_tree(self.pid, whole),
        };
        drop(state);
        self.finish();
        killed
    }

    /// Cuelga: suelta el maestro y avisa a los que lo están usando para que lo
    /// suelten también. Colgar otra vez no hace nada.
    pub(super) fn finish(&self) {
        let master = self.lock().master.take();
        if !self.finished.swap(true, Ordering::SeqCst) {
            // Cabe siempre: no se escribe nada más.
            let _ = (&self.notice.1).write_all(&[0]);
        }
        drop(master);
    }

    /// Espera a que acabe el programa. Es lo que hace su hilo.
    pub(super) fn watch(&self) {
        let exit = wait(self.pid);
        let mut state = self.lock();
        state.exit = Some(exit);
        self.collect(&state);
        let hung_up = state.hung_up;
        drop(state);
        self.exited.notify_all();
        if hung_up {
            self.finish();
        }
    }

    /// Se ha soltado el `Pty`: ya nadie va a matar a nadie.
    pub(super) fn release(&self) {
        let mut state = self.lock();
        state.released = true;
        self.collect(&state);
    }

    /// Recoge al programa si ha acabado y ya no hace falta que guarde su
    /// número. Pasa una sola vez: cuando llega lo segundo de las dos cosas.
    fn collect(&self, state: &State) {
        if state.released && matches!(state.exit, Some(Ok(_))) {
            // Ha acabado, así que no espera a nada.
            while let Err(Errno::INTR) = waitpid(Some(self.pid), WaitOptions::empty()) {}
        }
    }

    /// Cómo acabó el programa, si ha acabado.
    pub(super) fn exit(&self) -> Option<Result<ExitStatus>> {
        self.lock().exit.clone()
    }

    /// Lo mismo, esperando a que acabe.
    pub(super) fn wait_exit(&self) -> Result<ExitStatus> {
        let mut state = self.lock();
        loop {
            if let Some(exit) = &state.exit {
                return exit.clone();
            }
            state = self
                .exited
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// Mata los programas de la sesión `root` y, con `whole`, a sus descendientes
/// que tienen otra. No espera a que acaben.
///
/// Primero los detiene a todos y después los mata. Uno detenido no lanza otros,
/// y sus hijos lo siguen siendo; si se matara según se encuentran, los hijos de
/// uno muerto pasarían a serlo de otro, y al que tiene su propia sesión ya no se
/// le reconocería.
pub(super) fn kill_tree(root: Pid, whole: bool) -> Result<()> {
    let mut tree = Tree::new(root.as_raw_pid(), whole);
    let mut stopped = Vec::new();
    let stopping = each_new(&mut tree, |pid| {
        let _ = kill_process(pid, Signal::STOP);
        stopped.push(pid);
    });
    let mut denied = None;
    let mut kill = |pid: Pid| match kill_process(pid, Signal::KILL) {
        Ok(()) | Err(Errno::SRCH) => {}
        // Por ejemplo, uno lanzado con `sudo`. Los demás mueren igual.
        Err(errno) => {
            let detail = format!("no se pudo matar el proceso {}", pid.as_raw_pid());
            denied.get_or_insert_with(|| Error::system(KILL, detail, &errno.into()));
        }
    };
    // El grupo del programa, por si no se pudo saber cuáles son.
    let _ = kill_process_group(root, Signal::KILL);
    stopped.into_iter().for_each(&mut kill);
    // Al morir el padre de uno detenido, el sistema puede volver a ponerlo en
    // marcha, y le da tiempo a lanzar otro.
    let killing = each_new(&mut tree, &mut kill);
    stopping.and(killing)?;
    denied.map_or(Ok(()), Err)
}

/// Llama a `action` con cada uno de los de `tree`, hasta que no aparecen más.
fn each_new(tree: &mut Tree, mut action: impl FnMut(Pid)) -> Result<()> {
    /// Muchas más de las que hacen falta: `action` no los deja lanzar otros.
    const ROUNDS: usize = 100;
    let mut quiet = 0;
    for _ in 0..ROUNDS {
        let all = processes::list()
            .map_err(|error| Error::system(KILL, "no se pudo saber cuáles son", &error))?;
        let found = tree.next(&all);
        // Dos veces seguidas sin nadie, porque uno puede nacer mientras se hace
        // la lista.
        quiet = if found.is_empty() { quiet + 1 } else { 0 };
        if quiet == 2 {
            return Ok(());
        }
        found
            .into_iter()
            .filter_map(Pid::from_raw)
            .for_each(&mut action);
    }
    Err(Error::new(KILL, "siguen naciendo otros"))
}

/// Espera a que acabe `pid`, sin recogerlo.
fn wait(pid: Pid) -> Result<ExitStatus> {
    loop {
        let options = WaitIdOptions::EXITED | WaitIdOptions::NOWAIT;
        match waitid(WaitId::Pid(pid), options) {
            Ok(Some(status)) => {
                if let Some(status) = exit_status(&status) {
                    return Ok(status);
                }
            }
            Ok(None) | Err(Errno::INTR) => {}
            Err(errno) => {
                return Err(Error::system(
                    "esperar al programa",
                    "otra parte de este proceso ya lo había recogido",
                    &errno.into(),
                ));
            }
        }
        // El macOS 10.12 volvía también cuando el programa estaba solo detenido.
        thread::sleep(PAUSE);
    }
}

/// `None` si no ha acabado.
pub(super) fn exit_status(status: &WaitIdStatus) -> Option<ExitStatus> {
    let raw = match (status.exit_status(), status.terminating_signal()) {
        // macOS guarda más bits que los 8 que cuentan.
        (Some(code), _) => (code & 0xff) << 8,
        (None, Some(signal)) => signal | if status.dumped() { 0x80 } else { 0 },
        (None, None) => return None,
    };
    Some(ExitStatus::from_raw(raw))
}

#[cfg(test)]
mod tests {
    use tg_types::GridSize;

    use super::*;
    use crate::unix::launch;

    /// Uno de otro usuario, como `sudo`, no admite señales de este proceso. Con
    /// el terminal abierto no se enteraría nunca de que se cierra.
    #[test]
    fn si_no_se_puede_avisar_al_programa_se_cuelga_en_el_momento() {
        let mut all = processes::list().unwrap();
        // De los primeros que nacieron, que no van a acabar mientras tanto.
        all.sort_by_key(|process| process.pid);
        let other = all
            .into_iter()
            // El 1 no: una señal «al grupo 1» les llega a todos los procesos.
            .filter(|process| process.pid > 1)
            .filter_map(|process| Pid::from_raw(process.pid))
            .find(|&pid| test_kill_process(pid) == Err(Errno::PERM));
        // Quien puede avisar a todos, como `root`, no tiene este problema.
        let Some(other) = other else {
            return;
        };
        let size = GridSize::new(80, 24).unwrap();
        let (master, _programs) = launch::terminal(size).unwrap();
        let terminal = Terminal::new(other, master, std::io::pipe().unwrap());
        assert!(!terminal.is_finished());
        terminal.hang_up();
        assert!(terminal.is_finished(), "{other:?} no se entera");
        assert!(terminal.master().is_none());
    }
}
