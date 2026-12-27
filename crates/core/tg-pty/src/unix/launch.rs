//! Abrir un pseudoterminal y convertir un proceso nuevo en su programa.

use std::ffi::OsString;
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::{BorrowedFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::ptr::null_mut;

use rustix::fs::{Access, Mode, OFlags, access, open};
use rustix::io::Errno;
use rustix::process::{Pid, Resource, getpid, getrlimit, ioctl_tiocsctty, setsid};
use rustix::pty::{grantpt, ptsname, unlockpt};
use rustix::termios::{InputModes, OptionalActions, Winsize, tcgetattr, tcsetattr, tcsetwinsize};
use tg_types::GridSize;

use super::SPAWN;
use super::check::Step;
use crate::{ClosePolicy, Error, Result, SpawnSpec};

/// Abre un pseudoterminal de tamaño `size`. Da el extremo de este proceso, el
/// maestro, y el de los programas.
pub(super) fn terminal(size: GridSize) -> Result<(OwnedFd, OwnedFd)> {
    let failed = |errno: Errno| {
        Error::system(
            SPAWN,
            "no se pudo abrir un pseudoterminal",
            &io::Error::from(errno),
        )
    };
    // Los dos nacen sin que los herede nadie: si se dijera después, un programa
    // que lanzara otro hilo entre medias se quedaría con el maestro, y el
    // terminal no se cerraría mientras viviera. Por eso no se usa `openpt`, que
    // en macOS no deja pedirlo; allí también abre este archivo.
    let flags = OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC;
    let master = open("/dev/ptmx", flags, Mode::empty()).map_err(failed)?;
    grantpt(&master).map_err(failed)?;
    unlockpt(&master).map_err(failed)?;
    let name = ptsname(&master, Vec::new()).map_err(failed)?;
    let programs = open(name, flags, Mode::empty()).map_err(failed)?;

    // Lo que sigue necesita el otro extremo abierto: en macOS, sin él el maestro
    // no admite un tamaño, y el modo vuelve a ser el de siempre cuando lo cierra
    // el último.
    tcsetwinsize(&programs, winsize(size)).map_err(failed)?;
    // El modo es el del sistema, con eco y por líneas. Lo que se añade es que
    // borrar una letra borre todos sus bytes.
    let mut modes = tcgetattr(&programs).map_err(failed)?;
    modes.input_modes |= InputModes::IUTF8;
    tcsetattr(&programs, OptionalActions::Now, &modes).map_err(failed)?;
    // Para poder esperar a la vez al terminal y a que se cuelgue.
    rustix::io::ioctl_fionbio(&master, true).map_err(failed)?;
    Ok((master, programs))
}

pub(super) fn winsize(size: GridSize) -> Winsize {
    Winsize {
        ws_row: size.rows(),
        ws_col: size.cols(),
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}

/// Lo que hay que lanzar para que el programa de `spec`, que es `program` con
/// `args`, tenga `terminal`.
///
/// Con [`ClosePolicy::KillTree`], en Linux el sistema mata el programa cuando
/// acaba **el hilo** que lo lanza: tiene que ser uno que viva más que él.
pub(super) fn command(
    spec: &SpawnSpec,
    (program, args): (&Path, &[OsString]),
    terminal: OwnedFd,
) -> Result<Command> {
    let copy = || {
        terminal
            .try_clone()
            .map_err(|error| Error::system(SPAWN, "no se pudo abrir el pseudoterminal", &error))
    };
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(&spec.cwd)
        .env_clear()
        .envs(spec.env.iter().map(|(name, value)| (name, value)))
        .stdin(copy()?)
        .stdout(copy()?)
        .stderr(terminal);
    let birth = Birth {
        parent: (spec.on_close == ClosePolicy::KillTree).then(getpid),
        // Uno abierto con un número mayor, porque el límite era otro, se
        // escaparía. Sin límite, o con uno enorme, mirarlos todos tardaría.
        end: getrlimit(Resource::Nofile)
            .current
            .map_or(MANY, |limit| limit.min(MANY as u64) as i32),
    };
    // SAFETY: `prepare` solo hace llamadas al sistema que se pueden hacer entre
    // `fork` y `exec`, y no reserva memoria ni espera a ningún cerrojo, que
    // podría tener otro hilo que ya no existe en el proceso nuevo.
    unsafe { command.pre_exec(move || birth.prepare()) };
    Ok(command)
}

/// Más descriptores de los que tiene abiertos nadie.
const MANY: i32 = 65_536;

/// Lo que necesita saber el proceso nuevo, calculado antes de que nazca.
struct Birth {
    /// Este proceso, si el programa tiene que morir con él.
    parent: Option<Pid>,
    /// El primer descriptor que seguro que no está abierto.
    end: i32,
}

impl Birth {
    /// Se ejecuta en el proceso nuevo, cuando la biblioteca estándar ya le ha
    /// puesto el terminal de entrada, de salida y de errores y la carpeta.
    fn prepare(&self) -> io::Result<()> {
        listen_to_signals();
        // Antes que `setsid`, para que no haya un momento en el que el programa
        // no sea de nadie.
        #[cfg(target_os = "linux")]
        if let Some(parent) = self.parent {
            use rustix::process::{Signal, getppid, set_parent_process_death_signal};
            set_parent_process_death_signal(Some(Signal::KILL)).map_err(at(Step::DieWithUs))?;
            // Si este proceso acabó antes de pedirlo, ya no llegará.
            if getppid() != Some(parent) {
                return Err(at(Step::DieWithUs)(Errno::SRCH));
            }
        }
        #[cfg(not(target_os = "linux"))]
        let _ = self.parent;
        setsid().map_err(at(Step::Session))?;
        // SAFETY: la entrada de este proceso está abierta, y nadie la cierra
        // mientras tanto.
        let terminal = unsafe { BorrowedFd::borrow_raw(libc::STDIN_FILENO) };
        ioctl_tiocsctty(terminal).map_err(at(Step::Terminal))?;
        self.leave_only_the_terminal();
        Ok(())
    }

    /// Hace que el programa no reciba ningún descriptor más que los tres suyos.
    ///
    /// Los de este crate ya nacen así, pero este proceso puede tener otros: los
    /// de una biblioteca, o los que heredó de quien lo lanzó. No se cierran: uno
    /// de ellos es con el que la biblioteca estándar cuenta los errores.
    fn leave_only_the_terminal(&self) {
        const FIRST: i32 = libc::STDERR_FILENO + 1;
        #[cfg(target_os = "linux")]
        {
            // SAFETY: solo recibe números, y cambia una marca de los
            // descriptores de este proceso, que nadie más usa. Por su número,
            // porque glibc no tiene la función hasta la 2.34.
            let done = unsafe {
                libc::syscall(
                    libc::SYS_close_range,
                    FIRST as libc::c_uint,
                    libc::c_uint::MAX,
                    libc::CLOSE_RANGE_CLOEXEC,
                )
            };
            // Un Linux anterior al 5.11 no la tiene, o no con esa opción.
            if done == 0 {
                return;
            }
        }
        for fd in FIRST..self.end {
            // SAFETY: igual que arriba. Con uno que no está abierto da un error.
            unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
        }
    }
}

/// El error de un paso, con el número que lo cuenta. No reserva memoria.
fn at(step: Step) -> impl Fn(Errno) -> io::Error {
    move |errno| io::Error::from_raw_os_error(step.code(errno.raw_os_error()))
}

/// Deja todas las señales como en un programa recién lanzado.
///
/// Un programa hereda las que ignora y las que tiene bloqueadas quien lo lanza,
/// y con la de Ctrl+C ignorada no se podría parar nada de lo que hubiera en el
/// terminal. Este proceso pudo heredarlas también, por ejemplo de `nohup`, y un
/// hilo de la app puede tener alguna bloqueada.
fn listen_to_signals() {
    let mut none = MaybeUninit::<libc::sigset_t>::uninit();
    // SAFETY: las tres se pueden llamar entre `fork` y `exec`. `signal` con un
    // número que no es de una señal, o con uno que no se puede cambiar, da un
    // error y no hace nada; `sigemptyset` da valor a `none` antes de que se lea.
    unsafe {
        for signal in 1..=64 {
            libc::signal(signal, libc::SIG_DFL);
        }
        libc::sigemptyset(none.as_mut_ptr());
        libc::sigprocmask(libc::SIG_SETMASK, none.as_ptr(), null_mut());
    }
}

/// Lo que dice `spawn` cuando el programa no llega a arrancar.
pub(super) fn not_started(program: &Path, cwd: &Path, error: &io::Error) -> Error {
    let Some(code) = error.raw_os_error() else {
        return Error::system(SPAWN, "no se pudo crear el proceso", error);
    };
    let (step, errno) = Step::split(code);
    let detail = match step {
        Some(step) => format!("no se pudo {}", step.what()),
        // El número no dice cuál de las dos cosas fue.
        None if !cwd.is_dir() || access(cwd, Access::EXEC_OK).is_err() => {
            format!("no se puede usar la carpeta «{}»", cwd.display())
        }
        None => format!("no se puede ejecutar «{}»", program.display()),
    };
    Error::system(SPAWN, detail, &io::Error::from_raw_os_error(errno))
}
