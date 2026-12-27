//! Un `/bin/sh` interactivo de verdad, con un trabajo en segundo plano y otro
//! detenido: cada uno está en su grupo de procesos.

use rustix::process::Signal;
use tg_pty::ClosePolicy;
use tg_testkit::fake_agent::{self, Order, Report};

use crate::support::{Session, Watched, killed_by, spec, spec_of, wait_stopped};

/// Un shell con dos trabajos: uno en segundo plano, que no hace caso de SIGHUP,
/// como con `nohup`, y otro detenido con Ctrl+Z.
fn shell_with_jobs(policy: ClosePolicy) -> (Session, Watched, Watched) {
    let (_, file) = spec_of([Order::Pid, Order::Hang]);
    let mut spec = spec("/bin/sh", &["-i"]);
    spec.on_close = policy;
    file.dir().clone_into(&mut spec.cwd);
    // Una carpeta vacía como la del usuario, y ninguna variable suya: no lee ni
    // escribe su configuración ni su historial.
    spec.env = [
        ("HOME", file.dir().to_str().unwrap()),
        ("HISTFILE", ""),
        ("PATH", "/usr/bin:/bin"),
        ("PS1", "listo> "),
        ("TERM", "dumb"),
        ("AGENTE", fake_agent::path().unwrap().to_str().unwrap()),
    ]
    .map(|(name, value)| (name.into(), value.into()))
    .into();
    let mut session = Session::open(spec).unwrap();
    session.wait_text("listo> ");
    session.send("(trap '' HUP; exec \"$AGENTE\" --hang) &\r");
    // Lo que escribe el propio `fake-agent`, en su línea.
    session.wait_text("listo\r\n");
    // El eco de esto no parece un aviso.
    session.send("printf '<<%s:child:%s>>\\n' 1000 $!\r");
    let background = session.child();
    session.send(format!("\"$AGENTE\" {}\r", file.name()));
    let stopped = Watched::open(session.wait_report("su número", |report| match report {
        Report::Pid(pid) => Some(*pid),
        _ => None,
    }));
    session.send("\x1a");
    wait_stopped(stopped.pid());
    session.file = Some(file);
    (session, background, stopped)
}

#[test]
fn matar_un_shell_mata_todos_sus_trabajos() {
    let (mut session, background, stopped) = shell_with_jobs(ClosePolicy::LeaveDetached);
    session.pty().kill().unwrap();
    session.finish_with(killed_by(Signal::KILL));
    background.wait_gone();
    stopped.wait_gone();
}

#[test]
fn cerrar_una_sesion_de_agente_mata_todos_los_trabajos_de_su_shell() {
    let (mut session, background, stopped) = shell_with_jobs(ClosePolicy::KillTree);
    session.pty().close().unwrap();
    session.finish_with(killed_by(Signal::KILL));
    background.wait_gone();
    stopped.wait_gone();
}

/// Como en cualquier terminal: acaba el shell, y con él lo que está detenido,
/// aunque lo suelto siga con el terminal abierto.
#[test]
fn cerrar_un_shell_de_usuario_deja_vivo_lo_que_no_hace_caso_del_aviso() {
    let (mut session, background, stopped) = shell_with_jobs(ClosePolicy::LeaveDetached);
    session.pty().close().unwrap();
    session.finish_with(killed_by(Signal::HUP));
    stopped.wait_gone();
    background.survives();
    // Hasta que se mata lo que quede en la sesión.
    session.pty().kill().unwrap();
    background.wait_gone();
}
