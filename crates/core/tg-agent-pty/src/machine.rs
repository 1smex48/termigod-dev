//! La máquina de verdad: buscar un programa, y preguntarle su versión.

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use tg_agent::{EnvVars, Machine};
use tg_pty::{CommandSpec, Program, ProgramSpec, is_program, path_folders, stops};

/// Lo que se espera a que un agente diga su versión, lo mismo que en `agent-smoke`. Es mucho
/// por la primera vez, en la que un antivirus puede mirar el programa entero: el de Claude Code
/// y el de Codex pasan de 275 MiB.
const ANSWER_TIME: Duration = Duration::from_secs(30);

/// Lo más que puede escribir. Una versión son unas decenas de bytes.
const ANSWER_BYTES: u64 = 64 * 1024;

/// Cada cuánto se mira si ha acabado.
const PAUSE: Duration = Duration::from_millis(10);

/// Lo que se le pone a un agente al que solo se le pregunta la versión: que no escriba
/// colores, y que no se actualice, porque al contestar se mata lo que haya dejado en marcha
/// y se quedaría a medias. A una sesión no se le pone nada de esto.
const ASKING: [(&str, &str); 3] = [
    ("NO_COLOR", "1"),
    ("DISABLE_AUTOUPDATER", "1"),
    ("OPENCODE_DISABLE_AUTOUPDATE", "1"),
];

/// Esta máquina, vista con un entorno.
///
/// [`ask_version`](Machine::ask_version) espera a un programa, medio minuto como mucho: no
/// va en el hilo de la interfaz ni en una tarea. Cuando vuelve, ni él ni lo que haya lanzado
/// siguen en marcha, salvo lo que [`Program`] dice que se escapa en Linux y macOS.
#[derive(Clone)]
pub struct LocalMachine {
    env: EnvVars,
    /// Las carpetas del `PATH` que valen.
    folders: Vec<PathBuf>,
    answer_time: Duration,
}

impl LocalMachine {
    /// Con ese entorno: en su `PATH` se busca, y con él se ejecuta lo que se pregunte.
    pub fn new(env: EnvVars) -> Self {
        let folders = path_folders(env.get("PATH").unwrap_or_default());
        Self {
            env,
            folders,
            answer_time: ANSWER_TIME,
        }
    }

    /// La misma, sin las carpetas del `PATH` que estén dentro de `repositories`, por donde
    /// se dice o por donde lleven los enlaces. Son la raíz del repositorio de una sesión y
    /// la de su worktree: un repositorio puede traer su propio `claude`, y estar en el
    /// `PATH` si la app se abrió con algo como `npm run`.
    ///
    /// Se miran las carpetas, y no cada programa: un enlace suelto que haya puesto el usuario en
    /// una suya, como los de `npm link`, sigue valiendo aunque lleve al repositorio.
    ///
    /// Uno que contenga la carpeta del usuario no cuenta: hay quien la tiene entera en git,
    /// y es ahí donde se instalan los agentes.
    pub fn outside(mut self, repositories: &[PathBuf]) -> Self {
        let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        let home = self.env.get(home).map(Path::new).unwrap_or(Path::new(""));
        let repositories = repositories
            .iter()
            .filter(|folder| !is_inside(home, folder));
        let repositories: Vec<_> = repositories.collect();
        self.folders.retain(|folder| {
            let mut repositories = repositories.iter();
            !repositories.any(|repository| is_inside(folder, repository))
        });
        self
    }

    /// Lo que contesta ese programa, o `None` si no se le puede hacer caso.
    fn ask(&self, program: &Path) -> io::Result<Option<String>> {
        // En la carpeta actual, que puede ser la de un repositorio, no: hay programas que
        // leen de ahí su configuración antes de contestar.
        let Some(folder) = program.parent() else {
            return Ok(None);
        };
        let path = std::env::join_paths(&self.folders).map_err(io::Error::other)?;
        let (answer, said) = unnamed_file(&std::env::temp_dir(), &NEXT)?;
        // De una repetida vale la última.
        let mut env = self.env.clone().into_vec();
        env.push(("PATH".into(), path));
        env.extend(ASKING.map(|(name, value)| (name.into(), value.into())));
        let spec = ProgramSpec {
            command: CommandSpec::Args {
                program: program.to_owned(),
                args: vec!["--version".into()],
            },
            cwd: folder.to_owned(),
            env,
            stdin: None,
            stdout: Some(answer.into()),
            stderr: None,
        };

        let start = Instant::now();
        let mut program = Program::spawn(spec)?;
        // Al salir de aquí con él en marcha, se mata.
        let status = loop {
            if let Some(status) = program.try_wait()? {
                break status;
            }
            if start.elapsed() >= self.answer_time || said.metadata()?.len() > ANSWER_BYTES {
                return Ok(None);
            }
            thread::sleep(PAUSE);
        };
        let mut text = Vec::new();
        said.take(ANSWER_BYTES + 1).read_to_end(&mut text)?;
        let is_answer = status.success() && text.len() as u64 <= ANSWER_BYTES;
        Ok(String::from_utf8(text).ok().filter(|_| is_answer))
    }
}

/// Las carpetas del `PATH` no salen: llevan el nombre de la cuenta del usuario, y [`EnvVars`]
/// tampoco enseña el valor de ninguna variable.
impl fmt::Debug for LocalMachine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LocalMachine")
            .field("env", &self.env)
            .finish_non_exhaustive()
    }
}

impl Machine for LocalMachine {
    fn find(&self, program: &Path) -> Option<PathBuf> {
        // El que da el usuario vale tal como está, también si es un alias de la tienda.
        if program.is_absolute() {
            return program.is_file().then(|| program.to_owned());
        }
        // Solo un nombre: con carpetas delante se saldría de las del `PATH`.
        let name = program.file_name().filter(|name| *name == program)?;
        let mut files = self.folders.iter().map(|folder| folder.join(name));
        files.find(|file| is_program(file))
    }

    fn ask_version(&self, program: &Path) -> Option<String> {
        self.ask(program).ok().flatten()
    }
}

/// Si `path` está en `folder`, o es ella, por donde se dice o por donde llevan los enlaces.
/// También si solo pasa por ella: un enlace que esté ahí elige adónde se va.
fn is_inside(path: &Path, folder: &Path) -> bool {
    let is_real = |folder: PathBuf| stops(path).iter().any(|stop| stop.starts_with(&folder));
    path.starts_with(folder) || fs::canonicalize(folder).is_ok_and(is_real)
}

/// El número del siguiente archivo temporal.
static NEXT: AtomicU32 = AtomicU32::new(0);

/// Un archivo temporal que ya no está en `folder` ni en ninguna otra carpeta: desaparece con
/// quien lo tenga abierto. Con una tubería, un programa que se quedara con ella haría
/// esperar a quien la lee (nota 0018, punto 3).
///
/// Está abierto dos veces, para escribir y para leer: así leer no le mueve el sitio a quien
/// siga escribiendo.
///
/// `tg-git` hace lo mismo con el suyo (`src/run.rs`). Conviene juntarlos.
fn unnamed_file(folder: &Path, next: &AtomicU32) -> io::Result<(File, File)> {
    let process = std::process::id();
    loop {
        let number = next.fetch_add(1, Ordering::Relaxed);
        let path = folder.join(format!("termigod-agente-{process}-{number}"));
        let mut options = File::options();
        // Uno que ya esté, o un enlace que haya puesto otro, no vale.
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        match options.open(&path) {
            Ok(writer) => {
                let reader = File::open(&path);
                fs::remove_file(&path)?;
                return Ok((writer, reader?));
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
}

#[cfg(test)]
mod tests;
