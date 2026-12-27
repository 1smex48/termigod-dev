//! Los programas pegados a un pseudoterminal, estén o no en su job.
//!
//! Matar el job no basta en un terminal de usuario. MSYS, y con él Git Bash,
//! lanza todo con `CREATE_BREAKAWAY_FROM_JOB` en cuanto el job lo deja: lo que
//! se ejecuta en el shell está fuera del job, aunque siga en su terminal (nota
//! 0003, «Decisiones (2026-12-24), paquete P14, segundo cambio»).

use std::collections::HashMap;
use std::io;
use std::os::windows::io::{AsHandle, AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};
use std::ptr::null_mut;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Wdk::System::Threading::{NtQueryInformationProcess, PROCESSINFOCLASS};
use windows_sys::Win32::Foundation::{FILETIME, INVALID_HANDLE_VALUE, WAIT_TIMEOUT};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CREATE_TOOLHELP_SNAPSHOT_FLAGS, CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW,
    Process32NextW, TH32CS_SNAPPROCESS, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First,
    Thread32Next,
};
use windows_sys::Win32::System::Threading::{
    GetProcessId, GetProcessTimes, OpenProcess, OpenThread, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_TERMINATE, ResumeThread, SuspendThread, THREAD_SUSPEND_RESUME, WaitForSingleObject,
};

use super::process::{self, Process};
use crate::{Error, Result};

/// `ProcessConsoleHostProcess`: el anfitrión de la consola en la que está un
/// proceso. No está en la documentación de Microsoft. Si un Windows dejara de
/// entenderlo, `kill` volvería a matar solo el job, y lo dirían los tests.
const CONSOLE_HOST: PROCESSINFOCLASS = 49;

/// Cuántas veces seguidas se mira, como mucho, si han aparecido más. Uno que
/// lance programas sin parar no puede parar a quien mata.
const PASSES: usize = 16;

/// Lo que espera [`Attached::keep_killing`] cada vez, en milisegundos. Entre
/// todas, unos diez segundos.
const WAITS: [u32; 10] = [10, 20, 40, 80, 160, 320, 640, 1280, 2560, 5120];

/// Los programas pegados a un terminal, para matarlos.
pub(super) struct Attached {
    host: Arc<OwnedHandle>,
    /// El hijo directo.
    first: Process,
    /// Los que ya se han matado. Mientras estén aquí, Windows no le da su
    /// identificador a otro.
    killed: HashMap<u32, OwnedHandle>,
}

impl Attached {
    /// `host` es el anfitrión del terminal, y `first`, el hijo directo.
    pub(super) fn new(host: &Arc<OwnedHandle>, first: &Process) -> Self {
        Self {
            host: Arc::clone(host),
            first: first.clone(),
            killed: HashMap::new(),
        }
    }

    /// Mata el hijo directo y los que hay ahora. No espera a que acaben. A los
    /// que no deja abrir Windows, como uno elevado, no los toca.
    pub(super) fn kill(&mut self) -> Result<()> {
        self.kill_among(running)
    }

    /// Lo mismo, con lo que da `running` cada vez que se mira qué programas hay.
    fn kill_among(&mut self, mut running: impl FnMut() -> Result<Vec<(u32, u32)>>) -> Result<()> {
        process::kill(self.first.as_handle());
        for _ in 0..PASSES {
            // Uno pudo lanzar otro justo antes de morir: se repite hasta que no
            // haya ninguno nuevo.
            let before = self.killed.len();
            for (pid, creator) in running()? {
                if !self.killed.contains_key(&pid)
                    && let Some(process) = open(pid)
                    && (self.has(&process) || self.abandoned(pid, &process, creator)?)
                {
                    process::kill(process.as_handle());
                    self.killed.insert(pid, process);
                }
            }
            if self.killed.len() == before {
                break;
            }
        }
        Ok(())
    }

    /// Si `process` está en el terminal.
    fn has(&self, process: &OwnedHandle) -> bool {
        // SAFETY: el handle está abierto, y mientras lo esté nadie más tiene ese
        // identificador.
        let host = unsafe { GetProcessId(self.host.as_raw_handle()) };
        console_host(process) == Some(host)
    }

    /// Si lo creó uno de los que se matan y está sin arrancar. MSYS crea los
    /// programas suspendidos y los suelta después; si muere entre medias, ya no
    /// los suelta nadie. A uno en marcha, como el que tiene ventana, no lo toca.
    fn abandoned(&self, pid: u32, process: &OwnedHandle, creator: u32) -> Result<bool> {
        let creator = if creator == self.first.pid {
            Some(self.first.as_handle())
        } else {
            self.killed.get(&creator).map(AsHandle::as_handle)
        };
        let ours = creator.is_some_and(|creator| created_after(process.as_handle(), creator));
        Ok(ours && suspended(pid)?)
    }

    /// Sigue matando en otro hilo los que lleguen, hasta que acabe el anfitrión
    /// o pasen unos diez segundos.
    ///
    /// Un programa no está en el terminal hasta que arranca, y mientras tanto no
    /// se distingue de uno que no lo va a usar nunca. Con la máquina cargada
    /// pasa de verdad. Lo normal es que el anfitrión acabe enseguida, porque no
    /// le queda nadie, y el hilo con él.
    pub(super) fn keep_killing(mut self) -> Result<()> {
        thread::Builder::new()
            .name("tg-pty-matar".to_owned())
            .spawn(move || {
                for wait in WAITS {
                    // SAFETY: el handle está abierto.
                    let ended = unsafe { WaitForSingleObject(self.host.as_raw_handle(), wait) };
                    if ended != WAIT_TIMEOUT || self.kill().is_err() {
                        break;
                    }
                }
            })
            .map_err(|error| {
                Error::system("matar los programas", "no se pudo crear su hilo", &error)
            })?;
        Ok(())
    }
}

/// Todos los procesos que hay: el identificador de cada uno y el de quien lo
/// creó.
fn running() -> Result<Vec<(u32, u32)>> {
    let snapshot = snapshot(TH32CS_SNAPPROCESS)?;
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut all = Vec::new();
    // SAFETY: el handle está abierto y `entry` lleva su tamaño.
    let mut more = unsafe { Process32FirstW(snapshot.as_raw_handle(), &mut entry) };
    while more != 0 {
        all.push((entry.th32ProcessID, entry.th32ParentProcessID));
        // SAFETY: lo mismo.
        more = unsafe { Process32NextW(snapshot.as_raw_handle(), &mut entry) };
    }
    Ok(all)
}

/// Si el proceso `pid` tiene algún hilo y están todos suspendidos.
fn suspended(pid: u32) -> Result<bool> {
    let snapshot = snapshot(TH32CS_SNAPTHREAD)?;
    let mut entry = THREADENTRY32 {
        dwSize: size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    let mut any = false;
    // SAFETY: el handle está abierto y `entry` lleva su tamaño.
    let mut more = unsafe { Thread32First(snapshot.as_raw_handle(), &mut entry) };
    while more != 0 {
        if entry.th32OwnerProcessID == pid {
            if !thread_suspended(entry.th32ThreadID) {
                return Ok(false);
            }
            any = true;
        }
        // SAFETY: lo mismo.
        more = unsafe { Thread32Next(snapshot.as_raw_handle(), &mut entry) };
    }
    Ok(any)
}

/// Windows no deja mirarlo sin más: suspenderlo una vez de más dice cuántas
/// llevaba, y se deshace en el acto.
fn thread_suspended(id: u32) -> bool {
    // SAFETY: no se hereda; el resultado se mira antes de usarlo.
    let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, id) };
    if thread.is_null() {
        return false;
    }
    // SAFETY: es un handle recién creado, que no tiene nadie más.
    let thread = unsafe { OwnedHandle::from_raw_handle(thread) };
    // SAFETY: el handle está abierto, con permiso para esto.
    let before = unsafe { SuspendThread(thread.as_raw_handle()) };
    if before == u32::MAX {
        return false;
    }
    // SAFETY: lo mismo.
    unsafe { ResumeThread(thread.as_raw_handle()) };
    before > 0
}

fn snapshot(what: CREATE_TOOLHELP_SNAPSHOT_FLAGS) -> Result<OwnedHandle> {
    // SAFETY: el resultado se mira antes de usarlo.
    let snapshot = unsafe { CreateToolhelp32Snapshot(what, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Err(Error::system(
            "matar los programas",
            "no se pudo saber cuáles hay",
            &io::Error::last_os_error(),
        ));
    }
    // SAFETY: es un handle recién creado, que no tiene nadie más.
    Ok(unsafe { OwnedHandle::from_raw_handle(snapshot) })
}

fn open(pid: u32) -> Option<OwnedHandle> {
    let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE;
    // SAFETY: no se hereda; el resultado se mira antes de usarlo.
    let process = unsafe { OpenProcess(access, 0, pid) };
    // SAFETY: es un handle recién creado, que no tiene nadie más.
    (!process.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(process) })
}

/// Si `process` nació después que `other`. Windows guarda el número de quien
/// creó un proceso aunque ya no esté, y ese número puede tenerlo ahora otro más
/// nuevo, que no lo creó.
fn created_after(process: BorrowedHandle, other: BorrowedHandle) -> bool {
    let created = |process: BorrowedHandle| {
        let [mut created, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
        // SAFETY: el handle está abierto y las cuatro reciben el resultado.
        let known = unsafe {
            GetProcessTimes(
                process.as_raw_handle(),
                &mut created,
                &mut ended,
                &mut kernel,
                &mut user,
            )
        };
        (known != 0).then_some((created.dwHighDateTime, created.dwLowDateTime))
    };
    let (Some(process), Some(other)) = (created(process), created(other)) else {
        return false;
    };
    process >= other
}

/// Espera a que `program`, recién creado en un terminal, esté en su consola, o
/// `limit` como mucho: uno con ventana no llega nunca. Vuelve también si acaba o
/// si Windows no sabe decirlo.
pub(super) fn wait_started(program: &Process, limit: Duration) {
    let start = Instant::now();
    while console(&program.handle).is_some_and(|console| host_in(console).is_none())
        && start.elapsed() < limit
        && matches!(program.wait(1), Ok(None))
    {}
}

/// El anfitrión de la consola en la que está `process`, si está en una.
fn console_host(process: &OwnedHandle) -> Option<u32> {
    host_in(console(process)?)
}

/// El anfitrión que dice lo que da [`console`], si dice alguno.
///
/// Lo dice el bit de abajo. Sin él, el número es el de quien creó el proceso: si
/// ya no está, Windows ha podido dárselo después a un anfitrión nuestro.
fn host_in(console: usize) -> Option<u32> {
    const ATTACHED: usize = 1;
    // Los identificadores son múltiplos de cuatro, y los dos bits de abajo,
    // marcas. Quien arranca sin consola se queda con el bit y un cero.
    let host = console as u32 & !3;
    (console & ATTACHED != 0 && host != 0).then_some(host)
}

/// Lo que apunta Windows de la consola de `process`, o `None` si no lo dice.
fn console(process: &OwnedHandle) -> Option<usize> {
    let mut value = 0usize;
    // SAFETY: el handle está abierto y `value` recibe el resultado, que mide lo
    // que se dice.
    let status = unsafe {
        NtQueryInformationProcess(
            process.as_raw_handle(),
            CONSOLE_HOST,
            (&raw mut value).cast(),
            size_of_val(&value) as u32,
            null_mut(),
        )
    };
    (status >= 0).then_some(value)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command};

    use tg_testkit::fake_agent;
    use windows_sys::Win32::System::Threading::{
        CREATE_NO_WINDOW, CREATE_SUSPENDED, DETACHED_PROCESS,
    };

    use super::*;

    /// Un programa que no hace nada, y que muere al soltarlo.
    struct Idle(Child, OwnedHandle);

    impl Idle {
        fn start(flags: u32) -> Self {
            let mut command = Command::new(fake_agent::path().unwrap());
            let child = command.arg("--hang").creation_flags(flags);
            let child = child.spawn().unwrap();
            let process = open(child.id()).unwrap();
            Self(child, process)
        }

        fn pid(&self) -> u32 {
            self.0.id()
        }

        fn process(&self) -> Process {
            Process {
                handle: Arc::new(self.0.as_handle().try_clone_to_owned().unwrap()),
                pid: self.pid(),
            }
        }

        /// El anfitrión de su consola, cuando ya está en ella.
        fn wait_host(&self) -> u32 {
            let start = Instant::now();
            loop {
                if let Some(host) = console_host(&self.1) {
                    return host;
                }
                assert!(start.elapsed() < Duration::from_secs(30));
                thread::sleep(Duration::from_millis(2));
            }
        }
    }

    impl Drop for Idle {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// Windows da entonces el número de quien lo creó. Si ese ya no está, el
    /// número puede ser ahora el de un anfitrión nuestro.
    #[test]
    fn quien_no_esta_en_una_consola_no_tiene_anfitrion() {
        let none = Idle::start(DETACHED_PROCESS);
        let own = Idle::start(CREATE_NO_WINDOW);
        let start = Instant::now();
        let host = own.wait_host();
        assert!(running().unwrap().iter().any(|(pid, _)| *pid == host));
        assert_ne!(host, std::process::id());
        // Ni antes de arrancar ni después.
        while start.elapsed() < Duration::from_millis(200) {
            assert_eq!(console_host(&none.1), None);
            thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn se_espera_a_que_arranque_y_no_mas_de_la_cuenta() {
        const LIMIT: Duration = Duration::from_secs(30);
        let wait = |program: &Process, limit| {
            let start = Instant::now();
            wait_started(program, limit);
            start.elapsed()
        };
        let started = Idle::start(CREATE_NO_WINDOW);
        assert!(wait(&started.process(), LIMIT) < LIMIT);
        assert!(console_host(&started.1).is_some());
        // Uno que no llega a ninguna consola, hasta el límite.
        let limit = Duration::from_millis(100);
        for flags in [DETACHED_PROCESS, CREATE_NO_WINDOW | CREATE_SUSPENDED] {
            let mut never = Idle::start(flags);
            assert!(wait(&never.process(), limit) >= limit);
            // Y si muere, deja de esperar.
            let process = never.process();
            never.0.kill().unwrap();
            assert!(wait(&process, LIMIT) < LIMIT);
        }
    }

    #[test]
    fn el_creador_es_mas_viejo() {
        let child = Idle::start(DETACHED_PROCESS);
        let own = open(std::process::id()).unwrap();
        let (own, child) = (own.as_handle(), child.1.as_handle());
        assert!(created_after(child, own));
        assert!(!created_after(own, child));
    }

    /// Git Bash: el hijo directo es solo un lanzador, y quien crea los programas
    /// es otro. Qué hay cada vez lo dice el test, porque depende de quién llegue
    /// antes: si uno lanza otro justo antes de morir, ese se ve al mirar otra vez.
    #[test]
    fn de_lo_que_creo_uno_del_terminal_solo_mata_lo_suspendido() {
        let launcher = Idle::start(DETACHED_PROCESS);
        let older = Idle::start(DETACHED_PROCESS | CREATE_SUSPENDED);
        // El reloj con el que Windows apunta cuándo nació cada uno puede ir a
        // saltos de 16 ms.
        thread::sleep(Duration::from_millis(50));
        let shell = Idle::start(CREATE_NO_WINDOW);
        let working = Idle::start(DETACHED_PROCESS);
        let late = Idle::start(DETACHED_PROCESS | CREATE_SUSPENDED);
        let mut attached = Attached {
            host: Arc::new(open(shell.wait_host()).unwrap()),
            first: launcher.process(),
            killed: HashMap::new(),
        };

        let mut looks = 0;
        let running = || {
            looks += 1;
            let mut all = vec![(shell.pid(), launcher.pid())];
            // `older` no lo pudo crear `shell`: ese número era antes de otro.
            let created = [&older, &working, &late];
            let created = &created[..if looks == 1 { 2 } else { 3 }];
            all.extend(created.iter().map(|idle| (idle.pid(), shell.pid())));
            Ok(all)
        };
        attached.kill_among(running).unwrap();
        let killed: BTreeSet<_> = attached.killed.keys().copied().collect();
        assert_eq!(killed, BTreeSet::from([shell.pid(), late.pid()]));
    }
}
