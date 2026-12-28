//! Con programas de verdad: `fake-agent` y los shells de este sistema, en sus
//! pseudoterminales, con el núcleo de verdad.
//!
//! Aquí se mira lo que solo se ve con todo junto. Lo que tiene que cumplir cada
//! pieza lo miran los tests de su crate.

use std::ffi::OsString;
use std::process::Command;
use std::sync::Arc;

use tg_pty::CommandSpec;
use tg_testkit::fake_agent::{self, LIFETIME_VAR, Report, Script, ScriptFile, reports};
use tg_types::TerminalId;
use tg_vt::{Key, Modifiers};

use super::support::{Control, Viewer, key, new_backend, open_spec, wait, wait_for};
use crate::{InProcHost, OpenSpec, ProgramExit, TerminalHost};

mod pasting;
mod programs;
mod recording;
mod shells;
#[cfg(windows)]
mod windows;

/// Los pseudoterminales de este sistema. En Windows, los del par que deja
/// `cargo xtask fetch-native`.
#[cfg(windows)]
fn ptys() -> tg_pty::ConptySystem {
    // `crates/core/tg-term`.
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = here.ancestors().nth(3).unwrap();
    tg_pty::ConptySystem::load(&root.join("target/native/conpty-1.25.261109001")).unwrap()
}
#[cfg(unix)]
fn ptys() -> tg_pty::UnixPtySystem {
    tg_pty::UnixPtySystem
}

/// Un anfitrión con los pseudoterminales de este sistema.
fn new_host() -> (InProcHost, Arc<Control>) {
    let control = Arc::new(Control::default());
    (InProcHost::new(ptys(), new_backend(&control)), control)
}

/// El entorno de este proceso, sin acortarle la vida a `fake-agent`: ver
/// [`LIMIT`](super::support::LIMIT).
fn environment() -> Vec<(OsString, OsString)> {
    std::env::vars_os()
        .filter(|(name, _)| name != LIFETIME_VAR)
        .collect()
}

/// Lo que hace falta para lanzar `program`, con el entorno de este proceso.
fn spec_of(program: impl Into<std::path::PathBuf>, args: &[&str]) -> OpenSpec {
    let mut spec = open_spec(CommandSpec::Args {
        program: program.into(),
        args: args.iter().map(OsString::from).collect(),
    });
    spec.spawn.env = environment();
    spec
}

/// Un programa de la carpeta de Windows.
#[cfg(windows)]
fn system_program(name: &str) -> std::path::PathBuf {
    let windows = std::env::var_os("SystemRoot").unwrap();
    std::path::Path::new(&windows).join("System32").join(name)
}

/// Pone esas variables en el entorno de `spec`, en lugar de las que hubiera.
#[cfg(windows)]
fn set_env(spec: &mut OpenSpec, name: &str, value: impl Into<OsString>) {
    let env = &mut spec.spawn.env;
    env.retain(|(old, _)| !old.eq_ignore_ascii_case(name));
    env.push((name.into(), value.into()));
}

/// Un programa en su terminal, y alguien mirándolo. Al soltarlo se cierra el
/// terminal, también si el test falla.
struct Session {
    id: TerminalId,
    viewer: Viewer,
    control: Arc<Control>,
    host: InProcHost,
    /// La carpeta del guion. Se borra lo último, cuando ya no la usa nadie: en
    /// Windows no se puede borrar la carpeta actual de un programa.
    _folder: ScriptFile,
}

impl Session {
    /// Lanza `fake-agent` con ese guion.
    #[track_caller]
    fn start(script: impl Into<Script>) -> Self {
        Self::start_with(script, |_| {})
    }

    /// Lo mismo, con lo que cambie `change`.
    #[track_caller]
    fn start_with(script: impl Into<Script>, change: impl FnOnce(&mut OpenSpec)) -> Self {
        Self::start_in(new_host(), script, change)
    }

    /// Lo mismo, en ese anfitrión.
    #[track_caller]
    fn start_in(
        host: (InProcHost, Arc<Control>),
        script: impl Into<Script>,
        change: impl FnOnce(&mut OpenSpec),
    ) -> Self {
        let folder = script.into().save_temp().unwrap();
        let mut spec = spec_of(fake_agent::path().unwrap(), &[folder.name()]);
        change(&mut spec);
        Self::open(host, folder, spec)
    }

    /// Lanza lo que diga `spec`, en `folder`.
    #[track_caller]
    fn open(
        (host, control): (InProcHost, Arc<Control>),
        folder: ScriptFile,
        mut spec: OpenSpec,
    ) -> Self {
        folder.dir().clone_into(&mut spec.spawn.cwd);
        let id = wait(host.open(spec)).unwrap();
        let mut viewer = Viewer::attach(&host, id);
        viewer.control = Some(Arc::clone(&control));
        Self {
            id,
            viewer,
            control,
            host,
            _folder: folder,
        }
    }

    /// Los avisos de `fake-agent` que han salido por el terminal.
    fn reports(&self) -> Vec<Report> {
        reports(&self.control.output())
    }

    /// Espera el primer aviso del que `pick` saque algo.
    #[track_caller]
    fn report<T>(&mut self, what: &str, pick: impl Fn(&Report) -> Option<T>) -> T {
        let control = &self.control;
        let found = || reports(&control.output()).iter().find_map(&pick);
        self.viewer.until(what, |_| found().is_some());
        found().unwrap()
    }

    /// El número del hijo que lanzó `fake-agent`.
    #[track_caller]
    fn child(&mut self) -> u32 {
        self.report("el hijo", |report| match report {
            Report::Child(pid) => Some(*pid),
            Report::ChildFailed(code) => panic!("el hijo no arranca: {code}"),
            _ => None,
        })
    }

    /// Espera a que salga el programa y a que se haya leído todo lo que escribió:
    /// la salida puede verse antes que sus últimos avisos, y en Linux pasa.
    #[track_caller]
    fn until_end(&mut self) -> ProgramExit {
        self.viewer
            .until("el fin de flujo", |viewer| viewer.output_ended);
        self.viewer.until_exit()
    }

    /// Todo lo que ha leído `fake-agent` del terminal.
    fn received(&self) -> String {
        let received = self
            .reports()
            .into_iter()
            .filter_map(|report| match report {
                Report::Received(bytes) => Some(bytes),
                _ => None,
            });
        String::from_utf8(received.flatten().collect()).unwrap()
    }

    /// Teclea ese texto. Un `\n` es Intro.
    #[track_caller]
    fn type_text(&self, text: &str) {
        for character in text.chars() {
            let pressed = match character {
                '\n' => Key::Enter,
                other => Key::Char(other),
            };
            self.press(pressed, Modifiers::NONE);
        }
    }

    #[track_caller]
    fn press(&self, pressed: Key, mods: Modifiers) {
        wait(self.host.input(self.id, key(pressed, mods))).unwrap();
    }

    #[track_caller]
    fn close(&self) {
        wait(self.host.close(self.id)).unwrap();
    }
}

/// Si ese `fake-agent` sigue vivo. Mira también el nombre, porque el sistema
/// puede haberle dado el número a otro.
fn is_alive(pid: u32) -> bool {
    #[cfg(windows)]
    let mut command = {
        let mut command = Command::new("tasklist");
        command.args(["/NH", "/FI", &format!("PID eq {pid}")]);
        command
    };
    #[cfg(unix)]
    let mut command = {
        let mut command = Command::new("ps");
        command.args(["-o", "stat=", "-o", "comm=", "-p", &pid.to_string()]);
        command
    };
    let output = command.output().unwrap();
    let line = String::from_utf8_lossy(&output.stdout);
    // En Unix, uno que ha acabado y que nadie ha recogido todavía sale con Z.
    !line.starts_with('Z') && line.contains("fake-agent")
}

#[track_caller]
fn wait_gone(pid: u32) {
    let seen = || format!("{pid} sigue vivo");
    wait_for("que no quede ningún programa", seen, || !is_alive(pid));
}

/// Mata un `fake-agent` que un test ha dejado vivo a propósito.
fn kill(pid: u32) {
    if is_alive(pid) {
        #[cfg(windows)]
        let command = ("taskkill", ["/F", "/PID"]);
        #[cfg(unix)]
        let command = ("kill", ["-s", "KILL"]);
        let _ = Command::new(command.0)
            .args(command.1)
            .arg(pid.to_string())
            .output();
    }
}
