//! Qué se lanza: los argumentos, el entorno, la carpeta, los descriptores, las
//! señales y lo que no se puede lanzar.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::mem::MaybeUninit;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::ptr::null_mut;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use rustix::io::{Errno, FdFlags, fcntl_setfd};
use rustix::process::{Signal, WaitOptions, waitpid};
use tg_pty::{ClosePolicy, CommandSpec, PtySystem, UnixPtySystem};
use tg_testkit::fake_agent::{self, CtrlC, LIFETIME_VAR, Order, Report};

use crate::support::{
    LIMIT, Session, exited, give_up, in_own_process, is_part, killed_by, part_spec, say, spec,
    spec_of, wait_until,
};

#[test]
fn cada_argumento_llega_igual() {
    const TEST: &str = "launch::cada_argumento_llega_igual";
    const ARGS: [&str; 10] = [
        "llano",
        "",
        "con espacio",
        "\tcon\ttabuladores\t",
        "dos\nlíneas",
        r#"di "hola" y 'adiós'"#,
        r"\\ C:\con espacio\",
        "$HOME `id` $(id) * ? ~ & | ; < > !",
        "--opción=x",
        "ñandú 🙂",
    ];
    if is_part(TEST, "dentro") {
        let args = std::env::args_os().skip_while(|arg| arg != "--").skip(1);
        args.enumerate()
            .for_each(|(index, arg)| say(&index.to_string(), arg.as_bytes()));
        return say("fin", "");
    }
    let session = Session::open(part_spec(TEST, "dentro", &ARGS)).unwrap();
    for (index, arg) in ARGS.iter().enumerate() {
        assert_eq!(session.said(&index.to_string()), arg.as_bytes(), "{arg}");
    }
}

/// Lo que dice `fake-agent` de cada variable de `names`.
fn variables(names: &[&str], env: &[(&str, &OsStr)]) -> Vec<Option<Vec<u8>>> {
    let orders: Vec<_> = names
        .iter()
        .map(|name| Order::Env((*name).to_owned()))
        .collect();
    let mut session = Session::start_with(orders, |spec| {
        spec.env = env
            .iter()
            .map(|(name, value)| (name.into(), value.into()))
            .collect();
    });
    session.finish_with(exited(0));
    let reports = session.reports().into_iter();
    let found: Vec<_> = reports
        .map(|report| match report {
            Report::Env { value, .. } => value,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(found.len(), names.len());
    found
}

#[test]
fn el_entorno_es_el_que_se_da_y_nada_mas() {
    // Con el entorno mezclado se verían.
    assert!(std::env::var_os("PATH").is_some());
    assert!(std::env::var_os("HOME").is_some());
    let names = ["TG_UNA", "tg_una", "TG_VACIA", "TG_RARA", "PATH", "HOME"];
    let rare = OsStr::from_bytes(b"\xff\x01=\xc3");
    let env = [
        ("TG_VACIA", OsStr::new("")),
        ("TG_UNA", OsStr::new("la de antes")),
        ("tg_una", OsStr::new("otra")),
        ("TG_UNA", OsStr::new("a=b; ñ 🙂 $HOME")),
        ("TG_RARA", rare),
        (LIFETIME_VAR, OsStr::new("60000")),
    ];
    let expected = [
        Some("a=b; ñ 🙂 $HOME".as_bytes()),
        Some(b"otra"),
        Some(b""),
        Some(rare.as_bytes()),
        None,
        None,
    ];
    assert_eq!(
        variables(&names, &env),
        expected.map(|value| value.map(<[u8]>::to_vec))
    );
    // Uno vacío no es «el de este proceso».
    assert_eq!(
        variables(&["PATH", "HOME", "TERM"], &[]),
        [None, None, None]
    );
}

#[test]
fn el_programa_y_su_carpeta_pueden_llevar_espacios_y_tildes() {
    let (mut spec, file) = spec_of([Order::Cwd, Order::Exit(4)]);
    let dir = file.dir().join("mi carpeta (ñandú) & más");
    fs::create_dir(&dir).unwrap();
    let CommandSpec::Args { program, args } = &mut spec.command else {
        panic!();
    };
    let link = dir.join("un programa");
    symlink(&*program, &link).unwrap();
    *program = link;
    args[0] = file.path().into();
    spec.cwd.clone_from(&dir);
    let mut session = Session::open(spec).unwrap();
    session.finish_with(exited(4));
    // La carpeta temporal de macOS está detrás de un enlace.
    let real = dir.canonicalize().unwrap();
    let expected = Report::Cwd(real.as_os_str().as_bytes().into());
    assert_eq!(session.reports(), [expected]);
}

/// Cuántos descriptores tiene abiertos este proceso.
pub fn open_descriptors() -> usize {
    (0..4096)
        // SAFETY: solo recibe números, y con uno que no está abierto da un
        // error.
        .filter(|&fd| unsafe { libc::fcntl(fd, libc::F_GETFD) } != -1)
        .count()
}

/// Mira que este proceso no tiene ningún hijo, ni vivo ni sin recoger.
fn assert_no_children() {
    let error = waitpid(None, WaitOptions::NOHANG).err();
    assert_eq!(error, Some(Errno::CHILD), "queda algún hijo");
}

#[test]
fn lo_que_no_se_puede_lanzar_es_un_error_y_no_deja_nada() {
    const TEST: &str = "launch::lo_que_no_se_puede_lanzar_es_un_error_y_no_deja_nada";
    in_own_process(TEST, || {
        let agent = fake_agent::path().unwrap();
        let (_, file) = spec_of([Order::Hang]);
        // Una carpeta y un archivo que no es un programa.
        let (dir, text) = (file.dir(), &*file.path());
        let missing = &*dir.join("no-está");
        let (run, enter) = ("no se puede ejecutar «", "usar la carpeta «");
        let cases = [
            (missing, dir, run, Some(Errno::NOENT)),
            (dir, dir, run, Some(Errno::ACCESS)),
            (text, dir, run, Some(Errno::ACCESS)),
            (&*agent, missing, enter, Some(Errno::NOENT)),
            (&*agent, text, enter, Some(Errno::NOTDIR)),
            (Path::new("sh"), dir, "completa del programa", None),
            (&*agent, Path::new("."), "completa de la carpeta", None),
        ];
        // El primero abre lo que la biblioteca estándar deja abierto.
        for round in 0..2 {
            let before = open_descriptors();
            for (program, cwd, what, errno) in cases {
                let mut spec = spec(program, &["--hang"]);
                spec.cwd = cwd.into();
                let error = UnixPtySystem.spawn(spec).err().unwrap();
                assert!(error.detail().contains(what), "{what}: {error}");
                assert_eq!(error.os_error(), errno.map(Errno::raw_os_error), "{error}");
                assert_eq!(error.operation(), "lanzar el programa");
            }
            // Una línea ya montada es cosa de Windows.
            let mut spec = spec("/bin/sh", &[]);
            spec.command = CommandSpec::Line {
                program: "/bin/sh".into(),
                line: OsString::from("sh -c true"),
            };
            let error = UnixPtySystem.spawn(spec).err().unwrap();
            assert!(error.detail().contains("solo se puede"), "{error}");
            assert_no_children();
            if round == 1 {
                // El hilo que lo intentó puede estar todavía acabando.
                wait_until("quedan descriptores abiertos", || {
                    open_descriptors() <= before
                });
            }
        }
    });
}

/// Una sesión de agente muere en Linux con el hilo que la lanzó, así que ese
/// hilo no puede ser el de quien llama.
#[test]
fn el_programa_sigue_aunque_acabe_el_hilo_que_lo_pidio() {
    let (spec, _file) = spec_of([Order::Write("listo".into()), Order::Hang]);
    assert_eq!(spec.on_close, ClosePolicy::KillTree);
    let mut session = thread::spawn(|| Session::open(spec).unwrap())
        .join()
        .unwrap();
    session.wait_text("listo");
    thread::sleep(Duration::from_millis(200));
    session.still_running();
}

#[test]
fn el_programa_no_hereda_ningun_descriptor() {
    // Aparte, porque también se lo quedaría lo que lance cualquier otro test.
    in_own_process("launch::el_programa_no_hereda_ningun_descriptor", || {
        let (mut from, into) = std::io::pipe().unwrap();
        // Ahora la hereda lo que se lance.
        fcntl_setfd(&into, FdFlags::empty()).unwrap();
        let mut session = Session::start([Order::Write("listo".into()), Order::Hang]);
        session.wait_text("listo");
        // Si el programa tuviera una copia, no se acabaría mientras él viva.
        drop(into);
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || sender.send(std::io::Read::read(&mut from, &mut [0]).unwrap()));
        let read = receiver.recv_timeout(LIMIT);
        assert_eq!(read, Ok(0), "el programa tiene la tubería de este proceso");
        session.still_running();
    });
}

/// Ignora y bloquea lo que un proceso hereda al lanzarlo con `nohup` o desde un
/// hilo que no quiere señales.
fn ignore_and_block_signals() {
    const SIGNALS: [i32; 6] = [
        libc::SIGHUP,
        libc::SIGINT,
        libc::SIGQUIT,
        libc::SIGTERM,
        libc::SIGTSTP,
        libc::SIGWINCH,
    ];
    let mut set = MaybeUninit::uninit();
    // SAFETY: `sigemptyset` da valor a `set` antes de que se use, y todo lo
    // demás recibe señales que existen.
    unsafe {
        libc::sigemptyset(set.as_mut_ptr());
        for signal in SIGNALS {
            assert_ne!(libc::signal(signal, libc::SIG_IGN), libc::SIG_ERR);
            libc::sigaddset(set.as_mut_ptr(), signal);
        }
        let blocked = libc::pthread_sigmask(libc::SIG_BLOCK, set.as_ptr(), null_mut());
        assert_eq!(blocked, 0);
    }
}

#[test]
fn las_senales_llegan_aunque_este_proceso_las_ignore_y_las_bloquee() {
    const TEST: &str = "launch::las_senales_llegan_aunque_este_proceso_las_ignore_y_las_bloquee";
    in_own_process(TEST, || {
        ignore_and_block_signals();
        let start = |orders: &[Order]| {
            let session = Session::start_with(orders, |spec| {
                spec.on_close = ClosePolicy::LeaveDetached;
            });
            session.wait_text("listo");
            session
        };
        let ready = || Order::Write("listo".into());

        let mut session = start(&[ready(), Order::Hang]);
        session.send("\x03");
        session.finish_with(killed_by(Signal::INT));

        let mut session = start(&[ready(), Order::Hang]);
        session.pty().close().unwrap();
        session.finish_with(killed_by(Signal::HUP));

        // El que la ignora sigue, y el que la atiende acaba como quiere.
        let mut session = start(&[
            Order::OnCtrlC(CtrlC::Ignore),
            ready(),
            Order::Read(Some("\n".into())),
            Order::OnCtrlC(CtrlC::Exit(6)),
            Order::Write("casi".into()),
            Order::Hang,
        ]);
        session.send("\x03");
        session.wait_report("el aviso de Ctrl+C", |report| {
            (*report == Report::CtrlC(1)).then_some(())
        });
        session.send("sigue\r");
        session.wait_text("casi");
        session.send("\x03");
        session.finish_with(exited(6));
    });
}

/// Otro hilo lanza programas mientras se abren y se cierran terminales. Si uno
/// se quedara con una copia del maestro, el terminal no se colgaría al cerrarlo;
/// y con una del otro extremo, no habría fin de flujo.
#[test]
fn un_programa_ajeno_lanzado_a_la_vez_no_se_queda_con_el_terminal() {
    const TEST: &str = "launch::un_programa_ajeno_lanzado_a_la_vez_no_se_queda_con_el_terminal";
    in_own_process(TEST, || {
        // Casi siempre basta con la primera.
        if !(0..3).any(|_| open_among_outsiders()) {
            give_up("`spawn` se ha parado tres veces seguidas, y tendría que ser muy raro");
        }
    });
}

/// `false` si `spawn` se ha quedado esperando a que acabe un programa ajeno, que
/// en macOS puede pasar y no es lo que se mira aquí: lo dice la documentación de
/// `PtySystem::spawn`, y el motivo está en la biblioteca estándar.
fn open_among_outsiders() -> bool {
    /// Lo normal son unos milisegundos.
    const STUCK: Duration = Duration::from_secs(20);
    const SESSIONS: usize = 12;
    let agent = fake_agent::path().unwrap();
    let (stop, stopped) = mpsc::channel::<()>();
    let launcher = thread::spawn(move || {
        let mut all = Vec::new();
        while stopped.try_recv() == Err(mpsc::TryRecvError::Empty) && all.len() < 60 {
            let null = || File::options().read(true).write(true).open("/dev/null");
            let mut command = std::process::Command::new(&agent);
            command.arg("--hang").stdin(null().unwrap());
            command.stdout(null().unwrap()).stderr(null().unwrap());
            all.push(command.spawn().unwrap());
        }
        all
    });
    // En otro hilo, por si se para. La mitad acaba sola, y a la otra mitad hay
    // que cerrarla.
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        for index in 0..SESSIONS {
            let last = [Order::Exit(3), Order::Hang][index % 2].clone();
            let session = Session::start_with([Order::Write("adiós".into()), last], |spec| {
                spec.on_close = ClosePolicy::LeaveDetached;
            });
            // Si ya no la espera nadie, al soltarla se mata.
            if sender.send(session).is_err() {
                return;
            }
        }
    });
    let mut sessions = Vec::new();
    let mut stuck = None;
    while sessions.len() < SESSIONS && stuck.is_none() {
        match receiver.recv_timeout(STUCK) {
            Ok(session) => sessions.push(session),
            Err(error) => stuck = Some(error),
        }
    }
    drop(stop);
    let mut outsiders = launcher.join().unwrap();
    let known = cfg!(target_os = "macos") && stuck == Some(RecvTimeoutError::Timeout);
    if let Some(error) = stuck
        && !known
    {
        let opened = sessions.len();
        give_up(&format!(
            "tras abrir {opened}, el siguiente no llega: {error}"
        ));
    }
    if stuck.is_none() {
        for (index, session) in sessions.iter_mut().enumerate() {
            session.wait_text("adiós");
            if index % 2 == 0 {
                session.finish_with(exited(3));
            } else {
                session.pty().close().unwrap();
                session.finish_with(killed_by(Signal::HUP));
            }
            session.wait_input_gone();
        }
    }
    for child in &mut outsiders {
        assert_eq!(child.try_wait().unwrap(), None);
        child.kill().unwrap();
        child.wait().unwrap();
    }
    stuck.is_none()
}
