//! Un reparto: los agentes de mentira que hay en una carpeta, y qué hace cada uno.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use super::temp::TempFolder;
use super::{Report, Role, Script, path, reports};

/// La variable de entorno con la carpeta de un reparto ([`Cast`]). Con ella, un
/// `fake-agent` que se llame como un agente hace de él.
pub const CAST_VAR: &str = "TG_FAKE_AGENT_CAST";

/// Los agentes de mentira de un test, en una carpeta temporal que se borra al soltarlo. Lo
/// que se haya lanzado se mata antes: en Windows no se borra la de uno que sigue vivo.
///
/// Los programas están todos en la misma carpeta, cada uno con su nombre, y es la única del
/// `PATH` que da [`env`](Self::env): así se encuentran como los de verdad, y a los de verdad
/// no los encuentra nadie. De qué se acuerda cada uno, y lo que dice, se queda también aquí.
///
/// ```no_run
/// use tg_testkit::fake_agent::{Cast, Opened, Report, Role, battery};
///
/// let cast = Cast::new()?;
/// let codex = cast.install(Role::Codex, &battery::turn(Role::Codex))?;
/// // Un test de `tg-core` le da `cast.env()` al núcleo, y es él quien lo busca y lo lanza.
/// let status = std::process::Command::new(codex)
///     .arg("--no-daemon")
///     .envs(cast.env())
///     .stdin(std::process::Stdio::null())
///     .status()?;
/// assert!(status.success());
/// let launch = &cast.launches(Role::Codex)?[0];
/// assert!(launch.contains(&Report::Args("--no-daemon".into())));
/// assert!(launch.contains(&Report::Opened { how: Opened::New, id: None }));
/// # Ok::<_, std::io::Error>(())
/// ```
#[derive(Debug)]
pub struct Cast(TempFolder);

impl Cast {
    /// Uno sin ningún agente.
    pub fn new() -> io::Result<Self> {
        let cast = Self(TempFolder::new()?);
        fs::create_dir(cast.programs())?;
        Ok(cast)
    }

    /// Pone a ese agente, que al arrancar hará lo que diga `script`, y da la ruta de su
    /// programa. Si ya estaba, cambia lo que hace desde el arranque siguiente, y nada más.
    ///
    /// Falla si `fake-agent` no fuera a leer ese mismo guion, como
    /// [`Script::save_temp`].
    pub fn install(&self, role: Role, script: &Script) -> io::Result<PathBuf> {
        let text = script.checked_text()?;
        let folder = self.folder(role);
        let program = self.program(role);
        if !folder.version().exists() {
            fs::create_dir_all(folder.launches())?;
            install(&program)?;
            self.set_version(role, role.answer())?;
        }
        replace(&folder.script(), &text)?;
        Ok(program)
    }

    /// Cambia lo que contesta ese agente a `--version`, entero, y con ello qué argumentos
    /// entiende. De serie es [`Role::answer`]. Antes hay que ponerlo.
    pub fn set_version(&self, role: Role, said: &str) -> io::Result<()> {
        replace(&self.folder(role).version(), said)
    }

    /// Su carpeta. Quien quiera puede poner ahí las suyas, con otro nombre.
    pub fn dir(&self) -> &Path {
        self.0.path()
    }

    /// La carpeta de los programas, para quien necesite más de una en su `PATH`.
    pub fn programs(&self) -> PathBuf {
        self.dir().join("bin")
    }

    /// Dónde está el programa de ese agente, si se ha puesto.
    pub fn program(&self, role: Role) -> PathBuf {
        self.programs().join(role.file())
    }

    /// Lo que cambia en el entorno de quien los busca y de ellos: un `PATH` con una sola
    /// carpeta, la de los programas, y [`CAST_VAR`].
    pub fn env(&self) -> [(&'static str, OsString); 2] {
        [
            ("PATH", self.programs().into()),
            (CAST_VAR, self.dir().into()),
        ]
    }

    /// Lo que ha dicho ese agente en cada arranque hasta ahora, en su orden. Preguntarle la
    /// versión no es arrancar.
    ///
    /// Empieza siempre por [`Pid`](Report::Pid), [`Args`](Report::Args) y
    /// [`Cwd`](Report::Cwd), y sigue con [`Opened`](Report::Opened) o, si no entiende sus
    /// argumentos, con [`Refused`](Report::Refused). De uno que acaba de arrancar puede
    /// faltar todavía algo.
    pub fn launches(&self, role: Role) -> io::Result<Vec<Vec<Report>>> {
        let folder = self.folder(role);
        let mut launches = Vec::new();
        loop {
            match fs::read(folder.launch(launches.len())) {
                Ok(said) => launches.push(reports(&said)),
                Err(error) if error.kind() == ErrorKind::NotFound => return Ok(launches),
                Err(error) => return Err(error),
            }
        }
    }

    fn folder(&self, role: Role) -> RoleFolder {
        RoleFolder::new(self.dir(), role)
    }
}

/// Lo que hay de un agente en la carpeta de un reparto. Es para el propio `fake-agent`: un
/// test usa [`Cast`].
#[derive(Debug, Clone)]
pub struct RoleFolder(PathBuf);

impl RoleFolder {
    /// La de `role` en la carpeta de ese reparto.
    pub fn new(cast: &Path, role: Role) -> Self {
        Self(cast.join(role.program()))
    }

    /// El guion de lo que hace al arrancar.
    pub fn script(&self) -> PathBuf {
        self.0.join("guion.txt")
    }

    /// Lo que contesta a `--version`.
    pub fn version(&self) -> PathBuf {
        self.0.join("version.txt")
    }

    /// Las conversaciones de las que se acuerda.
    pub fn conversations(&self) -> PathBuf {
        self.0.join("conversaciones.txt")
    }

    fn launches(&self) -> PathBuf {
        self.0.join("avisos")
    }

    fn launch(&self, number: usize) -> PathBuf {
        self.launches().join(format!("{number}.txt"))
    }

    /// Un archivo nuevo para lo que diga en este arranque.
    pub fn new_launch(&self) -> io::Result<File> {
        let mut number = 0;
        loop {
            match File::create_new(self.launch(number)) {
                Err(error) if error.kind() == ErrorKind::AlreadyExists => number += 1,
                file => return file,
            }
        }
    }
}

/// Pone `fake-agent` en ese sitio, donde no puede haber nada: con otro nombre, hace de otro
/// programa.
///
/// En Unix es un enlace, porque Linux no ejecuta un archivo que alguien acaba de escribir si
/// entre tanto ha nacido otro proceso, que lo tiene abierto un momento («Text file busy»).
pub fn install(program: &Path) -> io::Result<()> {
    let from = path().map_err(io::Error::other)?;
    #[cfg(unix)]
    return std::os::unix::fs::symlink(from, program);
    #[cfg(not(unix))]
    return fs::copy(from, program).map(drop);
}

/// Escribe un archivo de forma que quien lo lea vea el de antes o el nuevo, entero.
fn replace(file: &Path, text: &str) -> io::Result<()> {
    let new = file.with_extension("nuevo");
    fs::write(&new, text)?;
    fs::rename(new, file)
}
