//! Al parar el núcleo no queda ningún hilo suyo.
//!
//! Va solo en este archivo porque cuenta los hilos del proceso: con otro test al
//! lado, contaría también los de ese.

// Los sistemas en los que `tg-vt-ghostty` no está vacío.
#![cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64"),
))]

#[cfg(test)]
#[allow(dead_code)]
#[path = "programas/support.rs"]
mod support;

#[cfg(test)]
mod tests {
    use std::process::Command as Process;

    use tg_core::{Command, SessionCommand};
    use tg_sessions::Access;
    use tg_testkit::fake_agent::Order;
    use tg_types::Surface;

    use crate::support::*;

    /// Cuántos hilos tiene este proceso, según el sistema. Lo que ejecuta para
    /// saberlo va también con el entorno de `home`, sin nada del usuario.
    fn threads(home: &Home) -> usize {
        let id = std::process::id();
        let mut command = if cfg!(windows) {
            let count = format!("(Get-Process -Id {id}).Threads.Count");
            let args = ["-NoProfile", "-NonInteractive", "-Command", &count];
            let mut command = Process::new("pwsh");
            command.args(args);
            command
        } else {
            // Una línea por hilo.
            let args = if cfg!(target_os = "macos") {
                "-M -p"
            } else {
                "-T -o tid= -p"
            };
            let mut command = Process::new("ps");
            command.args(args.split(' ')).arg(id.to_string());
            command
        };
        let output = command.env_clear().envs(home.config().env).output();
        let output = output.expect("hace falta PowerShell 7 (pwsh) en Windows, y `ps` en Unix");
        let text = String::from_utf8(output.stdout).unwrap();
        if cfg!(windows) {
            text.trim().parse().unwrap()
        } else {
            text.lines().count()
        }
    }

    /// Una vida entera del núcleo, usándolo todo.
    fn live(home: &Home) {
        let mut window = Window::open(home.config());
        let terminal = window.run([Order::Raw, Order::Pid, Order::Hang]);
        window.send(Command::DetectShells);
        let surface = Surface::TerminalFirst;
        window.send(Command::LoadLayout { surface });
        window.send(Command::Session(SessionCommand::Load));
        window.until("las sesiones", |window| {
            window.sessions.access == Access::Own
        });
        let pid = window.pid(terminal);
        window.until("las respuestas", |window| window.others.len() == 3);
        window.core = None;
        window.until_stopped();
        wait_gone(pid);
    }

    #[test]
    fn no_queda_ningun_hilo() {
        let home = agent_home();
        // La primera vez, el sistema puede poner alguno suyo.
        live(&home);
        let before = threads(&home);
        for _ in 0..5 {
            live(&home);
        }
        // El de los ajustes acaba enseguida, pero nadie lo espera.
        wait_for("que acaben los hilos", || threads(&home) <= before);
    }
}
