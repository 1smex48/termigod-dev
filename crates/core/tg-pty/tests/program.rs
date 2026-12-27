//! Un programa sin terminal, con todo lo que lanza: que al acabar, al matarlo y al
//! soltarlo no quede ninguno.
//!
//! No usa ConPTY ni un pseudoterminal: solo procesos.
#![allow(unsafe_code)]

#[cfg(test)]
mod tests {
    use std::io;
    use std::path::PathBuf;
    use std::process::{Command, ExitStatus, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};

    use tg_pty::Program;
    use tg_testkit::fake_agent::{
        self, LIFETIME_MS, LIFETIME_VAR, Order, REPORTS_VAR, Report, Script, ScriptFile, reports,
    };

    /// De sobra para que pase algo, también en una máquina cargada, y la mitad de lo
    /// que vive `fake-agent`: si acaba solo, el test ya ha fallado.
    const LIMIT: Duration = Duration::from_secs(60);
    const _: () = assert!(LIMIT.as_millis() * 2 <= LIFETIME_MS as u128);

    /// Un guion de `fake-agent`, y el archivo en el que deja sus avisos.
    struct Fake {
        script: ScriptFile,
    }

    impl Fake {
        fn new(orders: impl Into<Vec<Order>>) -> Self {
            let script = Script::from(orders).save_temp().unwrap();
            Self { script }
        }

        fn reports_file(&self) -> PathBuf {
            self.script.dir().join("avisos")
        }

        fn command(&self) -> Command {
            let mut command = Command::new(fake_agent::path().unwrap());
            command
                .arg(self.script.name())
                .current_dir(self.script.dir())
                .env(REPORTS_VAR, self.reports_file())
                .env_remove(LIFETIME_VAR)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            command
        }

        fn spawn(&self) -> Program {
            Program::spawn(self.command()).unwrap()
        }

        /// Espera al primer aviso que valga para `pick`.
        fn wait_report<T>(&self, pick: impl Fn(&Report) -> Option<T>) -> T {
            wait("un aviso", || {
                let text = std::fs::read(self.reports_file()).unwrap_or_default();
                reports(&text).iter().find_map(&pick)
            })
        }

        /// El identificador de un proceso suyo, ya en marcha.
        fn wait_pid(&self) -> u32 {
            self.wait_report(|report| match report {
                Report::Pid(pid) => Some(*pid),
                _ => None,
            })
        }

        fn wait_child(&self) -> u32 {
            self.wait_report(|report| match report {
                Report::Child(pid) => Some(*pid),
                Report::ChildFailed(error) => panic!("el hijo no arrancó: {error}"),
                _ => None,
            })
        }
    }

    /// Espera a que `ready` dé algo.
    #[track_caller]
    fn wait<T>(what: &str, mut ready: impl FnMut() -> Option<T>) -> T {
        let start = Instant::now();
        loop {
            if let Some(value) = ready() {
                return value;
            }
            assert!(start.elapsed() < LIMIT, "no llega {what}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[track_caller]
    fn wait_exit(program: &mut Program) -> ExitStatus {
        wait("el final del programa", || program.try_wait().unwrap())
    }

    /// Un proceso, que se puede mirar aunque ya haya acabado.
    #[cfg(windows)]
    struct Watched(std::os::windows::io::OwnedHandle);

    #[cfg(windows)]
    impl Watched {
        fn new(pid: u32) -> Self {
            use std::os::windows::io::{FromRawHandle, OwnedHandle};
            use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE};
            // SAFETY: solo recibe números, y da un handle nuevo o nulo.
            let raw = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
            assert!(!raw.is_null(), "no se puede abrir el proceso {pid}");
            // SAFETY: es nuevo y no lo tiene nadie más.
            Self(unsafe { OwnedHandle::from_raw_handle(raw) })
        }

        fn is_alive(&self) -> bool {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::Foundation::WAIT_TIMEOUT;
            use windows_sys::Win32::System::Threading::WaitForSingleObject;
            // SAFETY: el handle está abierto.
            unsafe { WaitForSingleObject(self.0.as_raw_handle(), 0) == WAIT_TIMEOUT }
        }
    }

    #[cfg(unix)]
    struct Watched(rustix::process::Pid);

    #[cfg(unix)]
    impl Watched {
        fn new(pid: u32) -> Self {
            Self(rustix::process::Pid::from_raw(pid.try_into().unwrap()).unwrap())
        }

        /// Uno que ha acabado y que nadie ha recogido cuenta como vivo: lo recoge el
        /// sistema cuando se queda sin padre, y puede tardar un momento.
        fn is_alive(&self) -> bool {
            rustix::process::test_kill_process(self.0).is_ok()
        }
    }

    #[track_caller]
    fn wait_gone(watched: &Watched, who: &str) {
        wait(&format!("la muerte de {who}"), || {
            (!watched.is_alive()).then_some(())
        });
    }

    #[test]
    fn dice_como_acabo() {
        let fake = Fake::new([Order::Exit(3)]);
        let mut program = fake.spawn();
        assert_eq!(wait_exit(&mut program).code(), Some(3));
        // Preguntar otra vez da lo mismo.
        assert_eq!(program.try_wait().unwrap().unwrap().code(), Some(3));
    }

    #[test]
    fn mientras_sigue_vivo_no_dice_nada_y_no_espera() {
        let fake = Fake::new([Order::Pid, Order::Hang]);
        let mut program = fake.spawn();
        let watched = Watched::new(fake.wait_pid());
        assert_eq!(program.try_wait().unwrap(), None);
        assert!(watched.is_alive());
    }

    #[test]
    fn al_matarlo_mueren_el_y_su_hijo() {
        let fake = Fake::new([Order::Pid, Order::Child { detached: false }, Order::Hang]);
        let mut program = fake.spawn();
        let (parent, child) = (fake.wait_pid(), fake.wait_child());
        let (parent, child) = (Watched::new(parent), Watched::new(child));
        program.kill();
        // Ya no está: `kill` espera.
        assert!(!parent.is_alive());
        assert!(!program.try_wait().unwrap().unwrap().success());
        wait_gone(&child, "el hijo");
        // Matarlo otra vez no hace nada.
        program.kill();
    }

    #[test]
    fn al_soltarlo_mueren_el_y_su_hijo() {
        let fake = Fake::new([Order::Pid, Order::Child { detached: false }, Order::Hang]);
        let program = fake.spawn();
        let (parent, child) = (fake.wait_pid(), fake.wait_child());
        let (parent, child) = (Watched::new(parent), Watched::new(child));
        drop(program);
        assert!(!parent.is_alive());
        wait_gone(&child, "el hijo");
    }

    /// Un hijo que se queda en marcha cuando el programa acaba bien no lo ve nadie.
    #[test]
    fn lo_que_deja_en_marcha_al_acabar_muere() {
        // Acaba cuando se le cierra la entrada, ya con el hijo a la vista.
        let (input, ours) = io::pipe().unwrap();
        let fake = Fake::new([
            Order::Child { detached: false },
            Order::Read(None),
            Order::Exit(0),
        ]);
        let mut command = fake.command();
        command.stdin(input);
        let mut program = Program::spawn(command).unwrap();
        let child = Watched::new(fake.wait_child());
        assert!(child.is_alive());
        drop(ours);
        assert!(wait_exit(&mut program).success());
        wait_gone(&child, "el hijo");
    }

    /// En Windows, el job no deja salir a nadie.
    #[cfg(windows)]
    #[test]
    fn un_hijo_no_puede_soltarse() {
        let fake = Fake::new([Order::Child { detached: true }, Order::Exit(0)]);
        let mut program = fake.spawn();
        let error = fake.wait_report(|report| match report {
            Report::ChildFailed(error) => Some(*error),
            Report::Child(pid) => panic!("se ha soltado el {pid}"),
            _ => None,
        });
        assert_eq!(error, 5);
        assert!(wait_exit(&mut program).success());
    }

    /// En Unix, el hijo suelto está en otro grupo de procesos, pero en la misma
    /// sesión, que es lo que se mata.
    #[cfg(unix)]
    #[test]
    fn al_matarlo_muere_tambien_un_hijo_de_otro_grupo() {
        let fake = Fake::new([Order::Child { detached: true }, Order::Hang]);
        let mut program = fake.spawn();
        let child = Watched::new(fake.wait_child());
        program.kill();
        wait_gone(&child, "el hijo suelto");
    }

    /// Sin terminal, el programa no puede preguntar nada en el de quien abrió la app.
    #[cfg(unix)]
    #[test]
    fn tiene_su_propia_sesion() {
        use rustix::process::getsid;
        let fake = Fake::new([Order::Pid, Order::Hang]);
        let _program = fake.spawn();
        let Watched(pid) = Watched::new(fake.wait_pid());
        assert_eq!(getsid(Some(pid)).unwrap(), pid);
    }

    #[test]
    fn uno_que_no_esta_es_no_encontrado() {
        let fake = Fake::new([Order::Exit(0)]);
        let missing = Command::new(fake.script.dir().join("no-esta"));
        let error = Program::spawn(missing).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }
}
