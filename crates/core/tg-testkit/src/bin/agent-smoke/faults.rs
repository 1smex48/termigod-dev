//! Un arranque con un pseudoterminal de mentira, para lo que con uno de verdad no se
//! puede provocar: que falle él, o que cerrarlo no salga bien.

// Los sistemas en los que hay núcleo de terminal, como en `native`.
#![cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64"),
))]

use std::io::{self, Read, Write};
use std::process::ExitStatus;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use tg_agent::{EnvChanges, ExitRequest, ExitStep, Opening, TerminalPlan};
use tg_pty::{ClosePolicy, CommandSpec, Error, ExitWaiter, Pty, PtySystem, Result, SpawnSpec};
use tg_types::GridSize;
use tg_vt::{Key, KeyAction, KeyEvent, Modifiers};

use crate::asked::{Asked, QUERIES};
use crate::journal::Journal;
use crate::messages::Message;
use crate::native::host_on;
use crate::program::Screens;
use crate::screen::Dialog;
use crate::visit::{Answers, Launch, Phase, Problem, Reason, Visit, Waits, with_agent};

/// Lo que no se puede decir nunca.
const SECRET: &str = "SECRETO";

/// Un programa que enseña la pantalla principal desde el principio, y acaba bien con el
/// primer Ctrl+C o al cerrar su terminal.
#[derive(Clone, Default)]
struct Program {
    /// Cuántas veces cambia algo en su pantalla, cada 100 ms.
    changes: u8,
    /// Leer lo que escribe da un error.
    unreadable: bool,
    /// Cerrar su terminal da un error.
    unclosable: bool,
    /// Enseña además el pie de un diálogo.
    asks: bool,
    /// Lo que le ha llegado.
    received: Arc<Mutex<Vec<u8>>>,
    gone: Arc<(Mutex<bool>, Condvar)>,
}

impl Program {
    fn end(&self) {
        *self.gone.0.lock().unwrap() = true;
        self.gone.1.notify_all();
    }

    fn wait_end(&self) {
        let gone = self.gone.0.lock().unwrap();
        drop(self.gone.1.wait_while(gone, |gone| !*gone).unwrap());
    }
}

impl PtySystem for Program {
    fn spawn(&self, _: SpawnSpec) -> Result<Box<dyn Pty>> {
        Ok(Box::new(self.clone()))
    }
}

impl Pty for Program {
    fn take_reader(&mut self) -> Result<Box<dyn Read + Send>> {
        if self.unreadable {
            return Ok(Box::new(Unreadable));
        }
        let rule = "─".repeat(120);
        let first = if self.asks { "Esc to cancel" } else { SECRET };
        let screen = io::Cursor::new(format!("{first}\r\n{rule}\r\n> {SECRET}\r\n{rule}"));
        let changes = Changes(self.changes);
        Ok(Box::new(screen.chain(changes).chain(End(self.clone()))))
    }

    fn take_writer(&mut self) -> Result<Box<dyn Write + Send>> {
        Ok(Box::new(Keyboard(self.clone())))
    }

    fn resize(&self, _: GridSize) -> Result<()> {
        Ok(())
    }

    fn try_wait(&mut self) -> Result<Option<ExitStatus>> {
        let gone = *self.gone.0.lock().unwrap();
        Ok(gone.then(ExitStatus::default))
    }

    fn exit_waiter(&mut self) -> Result<Box<dyn ExitWaiter>> {
        Ok(Box::new(End(self.clone())))
    }

    fn pid(&self) -> u32 {
        1
    }

    fn kill(&mut self) -> Result<()> {
        self.end();
        Ok(())
    }

    fn close(&mut self) -> Result<()> {
        self.end();
        if self.unclosable {
            return Err(Error::new("cerrarlo", SECRET));
        }
        Ok(())
    }
}

struct Changes(u8);

impl Read for Changes {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let Some(left) = self.0.checked_sub(1) else {
            return Ok(0);
        };
        thread::sleep(Duration::from_millis(100));
        self.0 = left;
        format!("\x1b[1;1H{left:03}").as_bytes().read(buffer)
    }
}

struct Unreadable;

impl Read for Unreadable {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::other(SECRET))
    }
}

/// Espera a que acabe el programa: es el final de lo que escribe, y su salida.
struct End(Program);

impl Read for End {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        self.0.wait_end();
        Ok(0)
    }
}

impl ExitWaiter for End {
    fn wait(self: Box<Self>) -> Result<ExitStatus> {
        self.0.wait_end();
        Ok(ExitStatus::default())
    }
}

struct Keyboard(Program);

impl Write for Keyboard {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.received.lock().unwrap().extend_from_slice(bytes);
        if bytes.contains(&3) {
            self.0.end();
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn plan() -> TerminalPlan {
    let ctrl_c = KeyEvent {
        key: Key::Char('c'),
        mods: Modifiers::CTRL,
        consumed_mods: Modifiers::NONE,
        text: None,
        unshifted: Some('c'),
        action: KeyAction::Press,
        physical: None,
    };
    TerminalPlan {
        program: "claude".into(),
        args: vec!["--uno".into(), "dos".into()],
        cwd: "carpeta".into(),
        env: EnvChanges::default(),
        on_close: tg_agent::ClosePolicy::KillTree,
        exit: ExitRequest {
            steps: vec![
                ExitStep::Press(ctrl_c.clone()),
                ExitStep::Wait(Duration::from_millis(400)),
                ExitStep::Press(ctrl_c),
            ],
            deadline: Duration::from_secs(3),
        },
        opening: Opening::New,
        conversation: None,
    }
}

fn launch(answers: Answers) -> Launch {
    let env = vec![("TERM".into(), "x".into())];
    Launch::of(plan(), env, Screens::Known, answers)
}

/// Un arranque de ese programa, con ese plazo para su pantalla principal. Da si dejó de
/// cambiar.
fn visit(program: Program, timeout: Duration) -> std::result::Result<bool, Problem> {
    with(program, timeout, |visit, start| {
        let arrival = visit.arrive(start, timeout)?;
        visit.leave()?;
        Ok(arrival.still)
    })
}

/// Abre ese programa, hace eso con él, contando desde esa hora, y lo cierra.
fn with<T>(
    program: Program,
    timeout: Duration,
    work: impl FnOnce(&mut Visit<'_, '_>, Instant) -> std::result::Result<T, Problem>,
) -> std::result::Result<T, Problem> {
    let host = host_on(program, &Arc::new(Asked::default()));
    let start = Instant::now();
    let waits = Waits {
        arrive: timeout,
        quiet: Duration::from_secs(1),
        turn: Duration::from_secs(1),
    };
    let never = AtomicBool::new(false);
    let mut journal = Journal::silent(start);
    let launch = launch(Answers::default());
    with_agent(
        &host,
        launch,
        &mut journal,
        start,
        &waits,
        &never,
        |visit| work(visit, start),
    )
}

/// La pantalla principal se ve casi al momento, pero sigue cambiando cuando vence el
/// plazo, y para creérsela tiene que estar un segundo quieta.
#[test]
fn lo_que_se_ve_a_tiempo_se_deja_asentar_aunque_venza_el_plazo() {
    let program = Program {
        changes: 12,
        ..Program::default()
    };
    let still = visit(program, Duration::from_millis(900));
    assert!(still.unwrap_or_else(|problem| panic!("{problem}")));
}

/// Se dice que ha fallado, y no lo que diga él, que puede llevar algo de la pantalla.
#[test]
fn si_falla_el_terminal_se_dice_sin_decir_como() {
    let program = Program {
        unreadable: true,
        ..Program::default()
    };
    // Puede fallar antes o después de empezar a mirarlo.
    let problem = visit(program, Duration::from_secs(60)).err().unwrap();
    assert_eq!(problem.reason, Reason::Broken, "{problem}");
    assert!(!problem.leftovers);
    assert!(!problem.to_string().contains(SECRET), "{problem}");
}

/// Quien manda un mensaje ya ha mirado si hay algún diálogo. Al ir a teclear se mira otra vez:
/// se ha podido abrir entre una cosa y otra.
#[test]
fn a_un_dialogo_no_le_llega_ni_la_primera_letra() {
    let program = Program {
        asks: true,
        ..Program::default()
    };
    let received = Arc::clone(&program.received);
    let sent = with(program, Duration::from_secs(60), |visit, _| {
        visit.send(Message::fake())
    });
    let problem = sent.err().unwrap();
    assert_eq!(problem.phase, Phase::Typing);
    assert_eq!(problem.reason, Reason::Dialog(Dialog::Other), "{problem}");
    assert_eq!(*received.lock().unwrap(), b"");
}

/// El programa ha salido bien, pero no se sabe si queda alguno de los suyos.
#[test]
fn si_no_se_puede_cerrar_se_avisa_de_que_quedan_programas() {
    let program = Program {
        unclosable: true,
        ..Program::default()
    };
    let problem = visit(program, Duration::from_secs(60)).err().unwrap();
    assert_eq!(problem.phase, Phase::Leaving);
    assert_eq!(problem.reason, Reason::NotClosed);
    assert!(problem.leftovers);
    assert!(!problem.to_string().contains(SECRET), "{problem}");
}

#[test]
fn se_abre_como_un_agente_de_la_app_y_sin_grabar_nada() {
    let launch = launch(Answers::default());
    assert_eq!(launch.exit, plan().exit);
    let spec = launch.spec;
    let command = CommandSpec::Args {
        program: plan().program,
        args: plan().args,
    };
    assert_eq!(spec.spawn.command, command);
    assert_eq!(spec.spawn.cwd, plan().cwd);
    assert_eq!(spec.spawn.env, [("TERM".into(), "x".into())]);
    assert_eq!(spec.spawn.on_close, ClosePolicy::KillTree);
    assert_eq!(spec.record_to, None);
    // Lo que contesta la app: todo menos las imágenes.
    assert_eq!(spec.hidden_queries, Answers::default().hidden);
    assert_eq!(spec.options.kitty_image_storage_limit, 0);

    for query in QUERIES {
        let hidden = query.hidden();
        let answers = Answers {
            hidden,
            images: true,
        };
        let spec = self::launch(answers).spec;
        assert_eq!(spec.hidden_queries, hidden);
        assert_ne!(spec.options.kitty_image_storage_limit, 0);
    }
}
