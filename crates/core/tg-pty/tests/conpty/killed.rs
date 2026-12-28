//! Que maten a la app justo mientras lanza un programa: cuando ya existe y todavía no ha
//! ejecutado nada. Si entonces no está en un job que lo mate, se queda parado para siempre.
//!
//! El instante no se deja a la suerte. Quien lanza es otro proceso, y este, su depurador:
//! lo para cuando va a hacer la primera llamada con el programa recién creado, y lo mata
//! sin dejar que la haga.

use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Child, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use tg_pty::{ClosePolicy, CommandSpec, Program, ProgramSpec, PtySystem};
use tg_testkit::fake_agent;
use windows_sys::Win32::Foundation::{
    DBG_CONTINUE, DBG_EXCEPTION_NOT_HANDLED, EXCEPTION_BREAKPOINT, EXCEPTION_SINGLE_STEP,
};
use windows_sys::Win32::System::Diagnostics::Debug::{
    CONTEXT, CONTEXT_DEBUG_REGISTERS_AMD64, ContinueDebugEvent, DEBUG_EVENT, DebugBreak,
    EXCEPTION_DEBUG_EVENT, EXIT_PROCESS_DEBUG_EVENT, SetThreadContext, WaitForDebugEvent,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Threading::{DEBUG_ONLY_THIS_PROCESS, THREAD_SET_CONTEXT};
use windows_sys::core::{s, w};

use crate::support::{
    LIMIT, Watched, created_by, first_thread, is_part, is_suspended, open_thread, part_command,
    processes, spec, system,
};

/// Lo que se puede hacer con un programa que nace parado: meterlo en un job y ponerlo en
/// marcha. Son las direcciones de las dos funciones, que hasta que se reinicia Windows son
/// las mismas en todos los procesos.
fn next_calls() -> [u64; 2] {
    [s!("AssignProcessToJobObject"), s!("ResumeThread")].map(|name| {
        // SAFETY: los dos nombres acaban en cero, y esa DLL está en todos los procesos.
        let found = unsafe { GetProcAddress(GetModuleHandleW(w!("kernel32.dll")), name) };
        found.unwrap() as usize as u64
    })
}

/// Hace que el hilo `id`, que está parado, avise cuando vaya a hacer una de esas llamadas.
fn stop_before(id: u32, calls: [u64; 2]) {
    /// Windows la quiere alineada, y la de `windows-sys` no lo está.
    #[repr(align(16))]
    struct Aligned(CONTEXT);
    let context = Aligned(CONTEXT {
        ContextFlags: CONTEXT_DEBUG_REGISTERS_AMD64,
        Dr0: calls[0],
        Dr1: calls[1],
        // Los dos primeros, y que salten al ir a ejecutar lo que hay ahí.
        Dr7: 0b101,
        ..Default::default()
    });
    let thread = open_thread(id, THREAD_SET_CONTEXT);
    // SAFETY: el handle está abierto, con permiso para esto, y de `context` solo se miran
    // los registros de depuración.
    let set = unsafe { SetThreadContext(thread.as_raw_handle(), &context.0) };
    assert_ne!(set, 0);
}

/// Deja seguir a `launcher` hasta que ha creado un `fake-agent`, y lo mata ahí. Da ese
/// `fake-agent`, que está parado.
fn kill_while_launching(launcher: &mut Child) -> Watched {
    let mut created = None;
    loop {
        let mut event = DEBUG_EVENT::default();
        // SAFETY: `event` recibe el resultado.
        let arrived = unsafe { WaitForDebugEvent(&mut event, LIMIT.as_millis() as u32) };
        assert_ne!(arrived, 0, "no llega a crear nada");
        let mut answer = DBG_CONTINUE;
        if event.dwDebugEventCode == EXCEPTION_DEBUG_EVENT {
            // SAFETY: es lo que llevan los avisos de esa clase.
            let exception = unsafe { event.u.Exception.ExceptionRecord };
            match exception.ExceptionCode {
                // Uno lo da Windows cuando arranca, y el otro, `launch`.
                EXCEPTION_BREAKPOINT => stop_before(event.dwThreadId, next_calls()),
                EXCEPTION_SINGLE_STEP => {
                    let me = launcher.id();
                    let mut children = processes().into_iter();
                    let child = children
                        .find(|child| child.parent == me && child.name.starts_with("fake-agent"));
                    let child = child.expect("ya tendría que existir");
                    assert!(is_suspended(first_thread(child.pid)));
                    created = Watched::open(child.pid);
                    // No vuelve a ejecutar nada, tampoco la llamada que iba a hacer.
                    launcher.kill().unwrap();
                }
                _ => answer = DBG_EXCEPTION_NOT_HANDLED,
            }
        }
        // SAFETY: no recibe punteros.
        let continued = unsafe { ContinueDebugEvent(event.dwProcessId, event.dwThreadId, answer) };
        assert_ne!(continued, 0);
        if event.dwDebugEventCode == EXIT_PROCESS_DEBUG_EVENT {
            return created.expect("ha acabado sin crear nada");
        }
    }
}

/// Avisa a quien lo depura, y lanza `fake-agent` como diga `part`.
fn launch(part: &str) {
    let command = CommandSpec::Args {
        program: fake_agent::path().unwrap(),
        args: vec!["--hang".into()],
    };
    let mut spec = spec(command);
    let system = system();
    // SAFETY: no recibe nada. Quien lo depura lo deja seguir.
    unsafe { DebugBreak() };
    match part {
        "programa" => {
            let program = Program::spawn(ProgramSpec {
                command: spec.command,
                cwd: spec.cwd,
                env: spec.env,
                stdin: None,
                stdout: None,
                stderr: None,
            });
            drop(program.unwrap());
        }
        "agente" => drop(system.spawn(spec).unwrap()),
        _ => {
            spec.on_close = ClosePolicy::LeaveDetached;
            drop(system.spawn(spec).unwrap());
        }
    }
}

#[test]
fn si_lo_matan_mientras_lanza_algo_no_queda_nada() {
    const TEST: &str = "killed::si_lo_matan_mientras_lanza_algo_no_queda_nada";
    const PARTS: [&str; 3] = ["programa", "agente", "usuario"];
    if let Some(part) = PARTS.into_iter().find(|part| is_part(TEST, part)) {
        return launch(part);
    }
    // Puede compilarlo, y con el depurador puesto tardaría más.
    fake_agent::path().unwrap();
    for part in PARTS {
        let mut launcher = part_command(TEST, part)
            .creation_flags(DEBUG_ONLY_THIS_PROCESS)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        // Todavía no ha hecho nada: espera a quien lo depura.
        let strangers = created_by(launcher.id(), &[]);
        // Si se queda, muere al soltarlo.
        let created = kill_while_launching(&mut launcher);
        launcher.wait().unwrap();
        // Lo mata Windows con su job, y ese es el código que pone.
        assert_eq!(created.wait_gone(), 0, "{part}");
        // Y tampoco queda el anfitrión, si tenía un terminal.
        let start = Instant::now();
        loop {
            let left = created_by(launcher.id(), &strangers);
            if left.is_empty() {
                break;
            }
            assert!(start.elapsed() < LIMIT, "{part}: {left:?}");
            thread::sleep(Duration::from_millis(5));
        }
    }
}
