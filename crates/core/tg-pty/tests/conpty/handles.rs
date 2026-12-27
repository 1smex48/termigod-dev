//! Quién se lleva los handles de quién: los programas del terminal, ninguno de
//! este proceso; y lo que lance a la vez otra parte de este proceso, copias de
//! los del terminal.

use std::io::Read;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;

use tg_pty::ClosePolicy;
use tg_testkit::fake_agent::{self, Order};
use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
use windows_sys::Win32::System::Threading::DETACHED_PROCESS;

use crate::support::{BY_CONSOLE, LIMIT, Session, environment, in_own_process};

/// Programas que no son de ningún terminal, como los que lanza la app por su
/// cuenta: servidores de lenguaje, git o agentes por tubería. Al soltarlos se
/// matan.
struct Outsiders(Vec<Child>);

impl Outsiders {
    /// Los lanza uno detrás de otro hasta que `stop` lo diga, o hasta que haya
    /// bastantes.
    fn launch(stop: &AtomicBool) -> Self {
        let mut all = Self(Vec::new());
        while !stop.load(Ordering::Relaxed) && all.0.len() < 60 {
            let mut command = Command::new(fake_agent::path().unwrap());
            command.arg("--hang").envs(environment());
            // Con una tubería, como casi todos, y sin consola, que sería otro
            // proceso más.
            command
                .stdin(Stdio::piped())
                .creation_flags(DETACHED_PROCESS);
            command.stdout(Stdio::null()).stderr(Stdio::null());
            all.0.push(command.spawn().unwrap());
        }
        all
    }
}

impl Drop for Outsiders {
    fn drop(&mut self) {
        for child in &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Mientras `conpty.dll` lanza su anfitrión hay copias heredables de los
/// extremos de las tuberías, y la biblioteca estándar lanza los programas con
/// todo lo heredable: el que nazca en ese momento se las queda tanto como viva.
#[test]
fn un_programa_ajeno_lanzado_a_la_vez_no_retiene_el_fin_de_flujo() {
    const TEST: &str = "handles::un_programa_ajeno_lanzado_a_la_vez_no_retiene_el_fin_de_flujo";
    in_own_process(TEST, 0, |_| {
        fake_agent::path().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let launchers: Vec<_> = (0..2)
            .map(|_| {
                let stop = Arc::clone(&stop);
                thread::spawn(move || Outsiders::launch(&stop))
            })
            .collect();
        // La mitad acaba sola, y a la otra mitad hay que cerrarla.
        let mut sessions: Vec<_> = (0..12)
            .map(|index| {
                let last = [Order::Exit(3), Order::Hang][index % 2].clone();
                Session::start_with([Order::Write("adiós".into()), last], |spec| {
                    spec.on_close = ClosePolicy::LeaveDetached;
                })
            })
            .collect();
        stop.store(true, Ordering::Relaxed);
        let mut outsiders: Vec<_> = launchers
            .into_iter()
            .map(|launcher| launcher.join().unwrap())
            .collect();
        for (index, session) in sessions.iter_mut().enumerate() {
            session.wait_text("adiós");
            if index % 2 == 0 {
                assert_eq!(session.finish(), Some(3));
            } else {
                session.pty().close().unwrap();
                assert_eq!(session.finish(), Some(BY_CONSOLE));
            }
            session.wait_input_gone();
        }
        let mut outsiders = outsiders.iter_mut().flat_map(|all| &mut all.0);
        assert!(outsiders.all(|child| child.try_wait().unwrap().is_none()));
    });
}

#[test]
fn el_programa_no_hereda_ningun_handle() {
    // Aparte, porque también se lo quedaría lo que lance cualquier otro test.
    in_own_process("handles::el_programa_no_hereda_ningun_handle", 0, |_| {
        let (mut from, into) = std::io::pipe().unwrap();
        // SAFETY: el handle está abierto, y solo cambia si se hereda.
        let inheritable = unsafe {
            SetHandleInformation(
                into.as_raw_handle(),
                HANDLE_FLAG_INHERIT,
                HANDLE_FLAG_INHERIT,
            )
        };
        assert_ne!(inheritable, 0);
        let mut session = Session::start([Order::Write("listo".into()), Order::Hang]);
        session.wait_text("listo");
        // Si el programa tuviera una copia, no se acabaría mientras él viva.
        drop(into);
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || sender.send(from.read(&mut [0]).unwrap()));
        assert_eq!(receiver.recv_timeout(LIMIT).unwrap(), 0);
        assert_eq!(session.pty().try_wait().unwrap(), None);
    });
}
