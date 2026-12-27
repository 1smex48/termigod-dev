//! Qué shells hay y cuál se lanza.
//!
//! De un shell solo se mira su archivo, y en Windows la versión que lleva
//! escrita dentro. No se ejecuta nada ni se lee ninguna configuración.

use std::fs;
use std::path::{Path, PathBuf};

use tg_pty::is_program;
use tg_settings::ShellCommand;

use crate::env::Env;

/// Un shell, con lo que hace falta para lanzarlo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shell {
    /// Cómo se llama, para enseñarlo: `PowerShell 7`, `Windows PowerShell`,
    /// `cmd` o `Git Bash`; en Linux y macOS, el de su archivo, como `zsh`.
    pub name: String,
    /// La ruta completa.
    pub program: PathBuf,
    /// Los argumentos con los que se abre en un terminal.
    pub args: Vec<String>,
    /// La versión, si su archivo la lleva escrita. En Linux y macOS no la lleva
    /// ninguno. La de Windows PowerShell y la de `cmd` son la de Windows.
    pub version: Option<String>,
}

impl Shell {
    fn new(name: impl Into<String>, program: PathBuf, args: &[&str]) -> Self {
        Self {
            name: name.into(),
            program,
            args: args.iter().map(|&arg| arg.to_owned()).collect(),
            version: None,
        }
    }
}

/// Los shells que hay, y el primero es el que se usa si nadie dice otro.
pub(crate) fn detect(env: &Env) -> Vec<Shell> {
    let mut shells = installed(env);
    for shell in &mut shells {
        shell.version = file_version(&shell.program);
    }
    shells
}

/// PowerShell 7, Windows PowerShell, `cmd` y Git Bash.
#[cfg(windows)]
fn installed(env: &Env) -> Vec<Shell> {
    let below = |name: &str, file: &str| Some(Path::new(env.get(name)?).join(file));
    let path = env.path();
    let pwsh = path.iter().map(|folder| folder.join("pwsh.exe"));
    let pwsh = pwsh.chain(below("ProgramFiles", r"PowerShell\7\pwsh.exe"));
    // Nunca un `bash.exe` del `PATH`: el de `System32` es el de WSL. El de Git
    // está dos o tres carpetas por encima de su `git.exe`.
    let gits = path.iter().filter(|dir| is_program(&dir.join("git.exe")));
    let roots = gits.flat_map(|dir| dir.ancestors().skip(1).map(Path::to_owned));
    let roots = roots
        .chain(below("ProgramFiles", "Git"))
        .chain(below("LOCALAPPDATA", r"Programs\Git"));
    let bash = roots
        .filter(|root| root.join(r"usr\bin\msys-2.0.dll").is_file())
        .map(|root| root.join(r"bin\bash.exe"));
    let powershell = below(
        "SystemRoot",
        r"System32\WindowsPowerShell\v1.0\powershell.exe",
    );
    let cmd = below("SystemRoot", r"System32\cmd.exe");
    let shells = [
        ("PowerShell 7", first_program(pwsh), &[][..]),
        ("Windows PowerShell", first_program(powershell), &[]),
        ("cmd", first_program(cmd), &[]),
        // Como lo abre Git para Windows: sin `--login` no pone su `PATH`.
        ("Git Bash", first_program(bash), &["--login", "-i"]),
    ];
    let shells = shells.into_iter();
    shells
        .filter_map(|(name, program, args)| Some(Shell::new(name, program?, args)))
        .collect()
}

#[cfg(windows)]
fn first_program(files: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    files.into_iter().find(|file| is_program(file))
}

/// El de la cuenta, que es `$SHELL`, y `/bin/sh`.
#[cfg(unix)]
fn installed(env: &Env) -> Vec<Shell> {
    // En macOS los terminales abren un shell de inicio de sesión: la app no
    // hereda ningún entorno de shell, y es ahí donde se pone el `PATH`.
    let args: &[&str] = if cfg!(target_os = "macos") {
        &["-l"]
    } else {
        &[]
    };
    let account = env.get("SHELL").map(PathBuf::from);
    let mut shells: Vec<Shell> = Vec::new();
    for program in account.into_iter().chain([PathBuf::from("/bin/sh")]) {
        let is_new = shells.iter().all(|shell| shell.program != program);
        if program.is_absolute() && is_program(&program) && is_new {
            let name = program.file_name().unwrap_or_default().to_string_lossy();
            shells.push(Shell::new(name, program.clone(), args));
        }
    }
    shells
}

/// Lo más que se lee de un programa para ver su versión. Los shells de Windows
/// ocupan menos de 1 MiB.
const MAX_PROGRAM_BYTES: u64 = 16 * 1024 * 1024;

/// La versión que lleva escrita un programa de Windows.
fn file_version(program: &Path) -> Option<String> {
    if !cfg!(windows) || fs::metadata(program).ok()?.len() > MAX_PROGRAM_BYTES {
        return None;
    }
    find_version(&fs::read(program).ok()?)
}

/// Busca el recurso `VS_VERSIONINFO`: su nombre en UTF-16 y, detrás, los números
/// (`VS_FIXEDFILEINFO`), que empiezan por una firma. Con los dos juntos no hace
/// falta entender el resto del archivo.
fn find_version(bytes: &[u8]) -> Option<String> {
    const SIGNATURE: [u8; 4] = 0xfeef_04bd_u32.to_le_bytes();
    // Con su nulo, y dos bytes más para que lo siguiente caiga en un múltiplo de
    // cuatro.
    let name: Vec<u8> = "VS_VERSION_INFO\0\0"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let start = [name.as_slice(), &SIGNATURE].concat();
    let at = bytes.windows(start.len()).position(|part| part == start)?;
    // Detrás de la firma va la versión del formato, y luego la del archivo.
    let numbers = bytes.get(at + start.len() + 4..)?.first_chunk::<8>()?;
    let part = |at: usize| u16::from_le_bytes([numbers[at], numbers[at + 1]]);
    Some(format!("{}.{}.{}.{}", part(2), part(0), part(6), part(4)))
}

/// Qué se lanza y dónde: ya comprobado que está.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Launch {
    pub(crate) program: PathBuf,
    pub(crate) args: Vec<String>,
    pub(crate) cwd: PathBuf,
}

impl Launch {
    /// Decide qué se lanza: el shell que se pide, el de los ajustes o el primero
    /// que haya. El error es para enseñárselo a una persona.
    ///
    /// Lee del disco: no se llama desde una tarea.
    pub(crate) fn find(
        env: &Env,
        asked: Option<Shell>,
        settings: Option<&ShellCommand>,
        cwd: Option<PathBuf>,
    ) -> Result<Self, String> {
        let (program, args) = match (asked, settings) {
            (Some(shell), _) => (shell.program, shell.args),
            (None, Some(shell)) => (find_program(env, shell.program())?, shell.args().to_vec()),
            (None, None) => {
                let mut shells = installed(env).into_iter();
                let shell = shells.next().ok_or("no se encuentra ningún shell")?;
                (shell.program, shell.args)
            }
        };
        let cwd = match cwd {
            Some(cwd) => cwd,
            None => env
                .home()
                .ok_or("no se sabe cuál es la carpeta del usuario")?,
        };
        if !cwd.is_dir() {
            return Err(format!("no existe la carpeta «{}»", cwd.display()));
        }
        Ok(Self { program, args, cwd })
    }
}

/// El archivo del shell que dicen los ajustes, que es una ruta completa o un
/// nombre que se busca en el `PATH`.
///
/// A diferencia de los que se buscan solos, vale lo que haya, también un alias de
/// la tienda de Windows: lo ha pedido el usuario.
fn find_program(env: &Env, program: &str) -> Result<PathBuf, String> {
    let exists = |file: &Path| fs::symlink_metadata(file).is_ok_and(|data| !data.is_dir());
    let path = Path::new(program);
    let (found, place) = if path.is_absolute() {
        (exists(path).then(|| path.to_owned()), "")
    } else {
        let names = file_names(program);
        let files = env.path().into_iter();
        let mut files = files.flat_map(|folder| names.iter().map(move |name| folder.join(name)));
        (
            files.find(|file| exists(file)),
            " en ninguna carpeta del `PATH`",
        )
    };
    found.ok_or_else(|| {
        let mut detail = format!("el shell de los ajustes, «{program}», no está{place}");
        if program.contains(' ') {
            detail += "; si lleva argumentos, no van con el programa: van en `shell.args`";
        }
        detail
    })
}

/// Cómo se puede llamar el archivo de un programa. En Windows el nombre se
/// escribe casi siempre sin su extensión.
fn file_names(program: &str) -> Vec<String> {
    let lower = program.to_ascii_lowercase();
    if !cfg!(windows) || lower.ends_with(".exe") || lower.ends_with(".com") {
        return vec![program.to_owned()];
    }
    vec![format!("{program}.exe"), format!("{program}.com")]
}

#[cfg(test)]
mod tests;
