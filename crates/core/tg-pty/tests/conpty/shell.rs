//! Un shell de verdad dentro del pseudoterminal: dónde está, con qué entorno
//! arranca y cómo se le escribe.
//!
//! Nada es del usuario que ejecuta los tests: los tres arrancan sin perfiles
//! ni archivos de inicio, el entorno se monta aquí entero y las carpetas de
//! usuario son una temporal, donde acaban el historial y las cachés.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use tg_pty::{ClosePolicy, CommandSpec, GlyphWidth, GridSize, SpawnSpec};
use tg_testkit::fake_agent::{self, Report, Script, ScriptFile, reports};

use crate::support::{LIMIT, Session, Watched, find};

/// Los shells en los que tiene que funcionar todo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    Pwsh,
    Cmd,
    Bash,
}

/// Lo que escriben los tres cuando esperan una orden.
const PROMPT: &str = "[listo] ";

/// La carpeta en la que arrancan. Lleva todo lo que cambia de un shell a otro:
/// espacios, tildes y signos que son de su sintaxis.
const FOLDER: &str = "mi carpeta (ñandú) & más";

impl Shell {
    /// Su ruta. Si falta es un error, que dice cómo se instala: ninguno se
    /// salta.
    pub fn program(self) -> PathBuf {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let in_path: Vec<_> = std::env::split_paths(&path).collect();
        self.find(&in_path, |name| std::env::var_os(name), Path::is_file)
            .unwrap_or_else(|| panic!("{}", self.missing()))
    }

    fn missing(self) -> &'static str {
        match self {
            Self::Pwsh => {
                "falta PowerShell 7 (pwsh.exe): se instala con \
                 «winget install --id Microsoft.PowerShell»"
            }
            Self::Cmd => "falta cmd.exe en la carpeta de sistema de Windows",
            Self::Bash => {
                "falta Git Bash (bin\\bash.exe de Git para Windows): se instala con \
                 «winget install --id Git.Git»"
            }
        }
    }

    /// Lo busca en las carpetas del `PATH` y donde lo deja su instalador.
    fn find(
        self,
        in_path: &[PathBuf],
        variable: impl Fn(&str) -> Option<OsString>,
        is_file: impl Fn(&Path) -> bool,
    ) -> Option<PathBuf> {
        let below = |name: &str, dir: &str| variable(name).map(|base| Path::new(&base).join(dir));
        let mut candidates = Vec::new();
        match self {
            Self::Pwsh => {
                candidates.extend(in_path.iter().map(|dir| dir.join("pwsh.exe")));
                candidates.extend(below("ProgramFiles", r"PowerShell\7\pwsh.exe"));
            }
            Self::Cmd => candidates.extend(below("SystemRoot", r"System32\cmd.exe")),
            // Nunca un `bash.exe` del `PATH`: el de `System32` es el de WSL. El
            // de Git está dos o tres carpetas más arriba que su `git.exe`.
            Self::Bash => {
                let gits = in_path.iter().filter(|dir| is_file(&dir.join("git.exe")));
                let mut roots: Vec<_> = gits
                    .flat_map(|dir| dir.ancestors().skip(1).map(Path::to_owned))
                    .collect();
                roots.extend(below("ProgramFiles", "Git"));
                roots.extend(below("LOCALAPPDATA", r"Programs\Git"));
                roots.retain(|root| is_file(&root.join(r"usr\bin\msys-2.0.dll")));
                candidates.extend(roots.iter().map(|root| root.join(r"bin\bash.exe")));
            }
        }
        candidates.into_iter().find(|path| is_file(path))
    }

    /// Los argumentos con los que se queda esperando órdenes.
    fn interactive(self) -> Vec<OsString> {
        match self {
            Self::Pwsh => vec![
                "-NoLogo".into(),
                "-NoProfile".into(),
                "-NoExit".into(),
                "-Command".into(),
                format!("function prompt {{ '{PROMPT}' }}").into(),
            ],
            Self::Cmd => vec!["/d".into()],
            Self::Bash => vec!["--noprofile".into(), "--norc".into()],
        }
    }

    /// El archivo donde guarda lo que se escribe, desde la carpeta de usuario.
    /// `cmd` no lo guarda.
    pub fn history(self) -> Option<&'static str> {
        match self {
            Self::Pwsh => Some(
                r"AppData\Roaming\Microsoft\Windows\PowerShell\PSReadLine\ConsoleHost_history.txt",
            ),
            Self::Cmd => None,
            Self::Bash => Some(".bash_history"),
        }
    }
}

/// La carpeta de usuario de un shell, que se borra al soltarla.
pub struct Home(ScriptFile);

impl Home {
    pub fn new() -> Self {
        // Con la carpeta de un guion vale: es temporal y solo de este test.
        let scratch = Script::default().save_temp().unwrap();
        fs::remove_file(scratch.path()).unwrap();
        let home = Self(scratch);
        for dir in [
            FOLDER,
            "Temp",
            "Documents",
            r"AppData\Local",
            r"AppData\Roaming",
        ] {
            fs::create_dir_all(home.dir().join(dir)).unwrap();
        }
        home
    }

    pub fn dir(&self) -> &Path {
        self.0.dir()
    }

    /// Donde arranca el shell.
    pub fn folder(&self) -> PathBuf {
        self.dir().join(FOLDER)
    }

    /// El entorno entero. De este proceso salen solo las rutas de Windows.
    fn environment(&self) -> Vec<(OsString, OsString)> {
        let own = |name: &str| std::env::var_os(name).unwrap_or_else(|| panic!("falta {name}"));
        let root = PathBuf::from(own("SystemRoot"));
        let system = root.join("System32");
        // Con su carpeta en el `PATH` se escribe igual en los tres.
        let agent = fake_agent::path().unwrap();
        let path = std::env::join_paths([agent.parent().unwrap(), &system, &root]).unwrap();
        let mut all: Vec<(OsString, OsString)> = vec![
            ("SystemRoot".into(), root.clone().into()),
            ("ProgramFiles".into(), own("ProgramFiles")),
            ("ComSpec".into(), system.join("cmd.exe").into()),
            ("PATHEXT".into(), ".COM;.EXE;.BAT;.CMD".into()),
            ("PATH".into(), path),
            ("PROMPT".into(), PROMPT.into()),
            ("PS1".into(), PROMPT.into()),
            // Que PowerShell no use la red.
            ("POWERSHELL_UPDATECHECK".into(), "Off".into()),
            ("POWERSHELL_TELEMETRY_OPTOUT".into(), "1".into()),
        ];
        for (name, dir) in [
            ("USERPROFILE", ""),
            ("HOME", ""),
            ("APPDATA", r"AppData\Roaming"),
            ("LOCALAPPDATA", r"AppData\Local"),
            ("TEMP", "Temp"),
            ("TMP", "Temp"),
        ] {
            all.push((name.into(), self.dir().join(dir).into()));
        }
        all
    }

    /// Lo que hay que lanzar para ejecutar `command` como desde una pestaña.
    pub fn spec(&self, command: CommandSpec) -> SpawnSpec {
        SpawnSpec {
            command,
            cwd: self.folder(),
            env: self.environment(),
            size: GridSize::new(120, 30).unwrap(),
            glyph_width: GlyphWidth::Grapheme,
            on_close: ClosePolicy::LeaveDetached,
        }
    }
}

impl Drop for Home {
    /// Windows no la deja borrar mientras quede un programa en ella, así que
    /// esto comprueba también que no queda ninguno.
    fn drop(&mut self) {
        let start = Instant::now();
        while let Err(error) = fs::remove_dir_all(self.dir()) {
            if start.elapsed() > LIMIT {
                assert!(
                    thread::panicking(),
                    "no se puede borrar la carpeta: {error}"
                );
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}

/// Una pestaña con su shell, esperando órdenes.
pub struct Tab {
    pub session: Session,
    /// La carpeta en la que está el shell.
    pub folder: PathBuf,
    /// Hasta dónde se ha mirado la salida en busca del prompt.
    seen: usize,
    /// Dónde empieza en la salida lo de la última orden.
    since: usize,
    scripts: u32,
    // Se suelta la última, cuando ya se ha matado todo.
    pub home: Home,
}

impl Tab {
    /// Una pestaña de usuario.
    pub fn open(shell: Shell) -> Self {
        Self::open_with(shell, |_| {})
    }

    /// Lo mismo, con lo que cambie `change`.
    pub fn open_with(shell: Shell, change: impl FnOnce(&mut SpawnSpec)) -> Self {
        let home = Home::new();
        let mut spec = home.spec(CommandSpec::Args {
            program: shell.program(),
            args: shell.interactive(),
        });
        change(&mut spec);
        let mut tab = Self {
            session: Session::open(spec).unwrap(),
            folder: home.folder(),
            seen: 0,
            since: 0,
            scripts: 0,
            home,
        };
        tab.wait_prompt();
        tab
    }

    /// Escribe una orden y pulsa Intro.
    ///
    /// Las órdenes son cortas a propósito: el editor de línea de PowerShell y el
    /// de Git Bash van letra a letra, y con todos los núcleos ocupados cada una
    /// puede tardar más de medio segundo.
    pub fn enter(&mut self, line: &str) {
        self.since = self.session.output().len();
        self.session.send(format!("{line}\r").as_bytes());
    }

    /// Escribe la orden que ejecuta un guion de `fake-agent`.
    pub fn agent(&mut self, orders: impl Into<Script>) {
        let name = format!("g{}", self.scripts);
        self.scripts += 1;
        fs::write(self.folder.join(&name), orders.into().to_string()).unwrap();
        self.enter(&format!("fake-agent {name}"));
    }

    /// Lo mismo, hasta que vuelve el prompt.
    pub fn run(&mut self, orders: impl Into<Script>) {
        self.agent(orders);
        self.wait_prompt();
    }

    /// Lo que ha salido desde que se escribió la última orden.
    pub fn output(&self) -> Vec<u8> {
        self.session.output().split_off(self.since)
    }

    /// Los avisos de esa orden.
    pub fn reports(&self) -> Vec<Report> {
        reports(&self.output())
    }

    /// Espera el primero del que `pick` saque algo.
    pub fn wait_report<T>(&self, what: &str, pick: impl Fn(&Report) -> Option<T>) -> T {
        self.session.wait_for(what, |output| {
            reports(&output[self.since..]).iter().find_map(&pick)
        })
    }

    /// El `fake-agent` en marcha, si su guion empieza por `pid`.
    pub fn program(&self) -> Watched {
        let pid = self.wait_report("su identificador", |report| match report {
            &Report::Pid(pid) => Some(pid),
            _ => None,
        });
        Watched::open(pid).unwrap()
    }

    /// Espera a que el shell vuelva a pedir una orden.
    pub fn wait_prompt(&mut self) {
        let next = self
            .session
            .wait_for("el prompt", |output| next_prompt(output, self.seen));
        self.seen = next;
    }

    /// Lo mismo, y `false` si en vez de pedirla acaba.
    pub fn prompt_or_end(&mut self) -> bool {
        let start = Instant::now();
        loop {
            let ended = self.session.has_ended();
            if let Some(next) = next_prompt(&self.session.output(), self.seen) {
                self.seen = next;
                return true;
            }
            if ended {
                return false;
            }
            assert!(start.elapsed() < LIMIT, "ni pide otra orden ni acaba");
            thread::sleep(Duration::from_millis(2));
        }
    }
}

/// Dónde acaba el primer prompt que hay en `output` detrás de `seen`. Es lo
/// último que escribe el shell, y delante puede haber muchos megas.
fn next_prompt(output: &[u8], seen: usize) -> Option<usize> {
    let from = seen.max(output.len().saturating_sub(4096));
    let at = find(&output[from..], PROMPT.as_bytes())?;
    Some(from + at + PROMPT.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cada_shell_se_busca_donde_puede_estar() {
        let find = |shell: Shell, in_path: &[&str], files: &[&str]| {
            let in_path: Vec<_> = in_path.iter().map(PathBuf::from).collect();
            let variable = |name: &str| match name {
                "SystemRoot" => Some(r"C:\Windows".into()),
                "ProgramFiles" => Some(r"C:\Programas".into()),
                "LOCALAPPDATA" => Some(r"C:\yo\Local".into()),
                _ => None,
            };
            let is_file = |path: &Path| files.iter().any(|file| path == Path::new(file));
            shell.find(&in_path, variable, is_file)
        };
        let system = r"C:\Windows\System32";
        let found = |path: &str| Some(PathBuf::from(path));

        let installed = r"C:\Programas\PowerShell\7\pwsh.exe";
        let own = r"D:\pwsh\pwsh.exe";
        let files = [installed, own];
        assert_eq!(find(Shell::Pwsh, &[system, r"D:\pwsh"], &files), found(own));
        assert_eq!(find(Shell::Pwsh, &[system], &files), found(installed));
        assert_eq!(find(Shell::Pwsh, &[system], &[]), None);

        let cmd = r"C:\Windows\System32\cmd.exe";
        assert_eq!(find(Shell::Cmd, &[r"D:\otro"], &[cmd]), found(cmd));

        // El de WSL no vale, ni un `git.exe` que no sea el de Git para Windows.
        let wsl = r"C:\Windows\System32\bash.exe";
        let other = [wsl, r"D:\otro\bin\git.exe", r"D:\otro\bin\bash.exe"];
        assert_eq!(find(Shell::Bash, &[system, r"D:\otro\bin"], &other), None);
        for (root, in_path) in [
            (r"D:\Git", r"D:\Git\cmd"),
            (r"D:\Git", r"D:\Git\mingw64\bin"),
            (r"C:\Programas\Git", system),
            (r"C:\yo\Local\Programs\Git", system),
        ] {
            let bash = format!(r"{root}\bin\bash.exe");
            let runtime = format!(r"{root}\usr\bin\msys-2.0.dll");
            let git = format!(r"{in_path}\git.exe");
            let files = [wsl, &bash, &runtime, &git];
            assert_eq!(find(Shell::Bash, &[system, in_path], &files), found(&bash));
        }
    }

    #[test]
    fn si_falta_uno_se_dice_cual_y_como_se_instala() {
        for (shell, name, how) in [
            (
                Shell::Pwsh,
                "pwsh.exe",
                "winget install --id Microsoft.PowerShell",
            ),
            (Shell::Cmd, "cmd.exe", "carpeta de sistema"),
            (Shell::Bash, "Git Bash", "winget install --id Git.Git"),
        ] {
            let message = shell.missing();
            assert!(message.contains(name) && message.contains(how), "{message}");
        }
    }
}
