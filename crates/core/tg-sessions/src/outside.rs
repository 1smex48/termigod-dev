//! Lo que el gestor no hace él: abrir terminales, y hablar con git, con la máquina y con el
//! reloj.

use std::collections::hash_map::RandomState;
use std::ffi::OsString;
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use tg_agent::{ClosePolicy, EnvVars, Machine};
use tg_agent_pty::LocalMachine;
use tg_git::{Base, Branch, ErrorKind, Git, Head};
use tg_types::TerminalId;
use tg_vt::KeyEvent;
use tg_worktree::{WorktreeProvider, WorktreeStatus, Worktrees};

/// Quien abre los terminales de las sesiones. Lo cumple `tg-core`.
pub trait Terminals: Send + Sync + 'static {
    /// Lo que pasa en uno, sin fotogramas ([`TerminalHost::listen`](tg_term::TerminalHost::listen)).
    type Updates: tg_term::Updates;

    /// Abre uno con ese programa y lo escucha. El número que da es el que ve la interfaz, y al
    /// volver **ya se le puede escribir y mirar**: va enseguida en
    /// [`SessionInfo::terminal`](crate::SessionInfo::terminal).
    ///
    /// - El tamaño, el tema y lo demás lo elige quien abre.
    /// - **No se graba**, aunque los ajustes pidan grabar los terminales: de un agente no se
    ///   guarda nada de lo que escribe.
    /// - Si se deja de esperar, el terminal se cierra.
    fn open(
        &self,
        launch: Launch,
    ) -> impl Future<Output = tg_term::Result<(TerminalId, Self::Updates)>> + Send;

    /// Le manda una tecla, como si la pulsara el usuario.
    fn press(
        &self,
        terminal: TerminalId,
        key: KeyEvent,
    ) -> impl Future<Output = tg_term::Result<()>> + Send;

    /// Lo cierra, como [`TerminalHost::close`](tg_term::TerminalHost::close): sin esperar a que
    /// acabe el programa, que se sabe por sus actualizaciones, y sin error si ya lo está.
    ///
    /// Con un error, **lo que significa depende de cuál**. Si es
    /// [`is_closed`](tg_term::Error::is_closed), ese terminal no existe y no va a contar nada: se
    /// da por acabado en el acto. Con cualquier otro, algo no se ha dejado matar y el terminal
    /// sigue cerrándose: se espera a la actualización con
    /// [`ended`](tg_term::TermUpdate::ended), que tiene que llegar siempre.
    fn close(&self, terminal: TerminalId) -> impl Future<Output = tg_term::Result<()>> + Send;
}

/// Qué se lanza en un terminal. **No tiene `Debug`**: dentro van el entorno y los argumentos del
/// usuario, y en cualquiera de los dos puede haber una clave.
#[derive(Clone, PartialEq, Eq)]
pub struct Launch {
    /// La ruta completa del programa.
    pub program: PathBuf,
    /// Sus argumentos, cada uno entero.
    pub args: Vec<OsString>,
    /// En qué carpeta.
    pub cwd: PathBuf,
    /// Su entorno, ya con los cambios que pide el agente. Falta lo que diga del terminal quien
    /// lo abre, como `TERM`.
    pub env: EnvVars,
    /// Qué pasa al cerrarlo con lo que haya lanzado.
    pub on_close: ClosePolicy,
}

/// Lo de fuera que bloquea o que no se repite. Los tests ponen uno de mentira.
///
/// Todo menos [`env`](Self::env), [`now`](Self::now) y [`random`](Self::random) se llama desde
/// un hilo que puede esperar.
pub trait Outside: Send + Sync + 'static {
    /// El entorno que tendría un agente, **ya sin las variables que hablan de otros terminales
    /// ni de otros agentes**. Es el único que se usa para todo.
    fn env(&self) -> &EnvVars;

    /// La hora.
    fn now(&self) -> SystemTime;

    /// 128 bits al azar, distintos cada vez.
    fn random(&self) -> u128;

    /// Donde se buscan los agentes, sin las carpetas del `PATH` que estén dentro de `without`.
    fn machine(&self, without: &[PathBuf]) -> Box<dyn Machine>;

    /// El repositorio de una carpeta, o `None` si no está en ninguno.
    fn repository(&self, folder: &Path) -> tg_git::Result<Option<Repository>>;

    /// Las ramas de un repositorio.
    fn branches(&self, folder: &Path) -> tg_git::Result<Vec<Branch>>;

    /// La rama y el adelanto. No abre ningún archivo.
    fn status(&self, folder: &Path, base: Base<'_>) -> tg_git::Result<WorktreeStatus>;

    /// Cuántos archivos tienen cambios. **Los abre**: nunca mientras algo trabaje ahí.
    fn changes(&self, folder: &Path) -> tg_git::Result<usize>;

    /// Quien hace los worktrees en esa raíz.
    fn worktrees(&self, root: &Path) -> tg_git::Result<Box<dyn WorktreeProvider>>;
}

/// Un repositorio, visto desde una carpeta suya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    /// La raíz de la copia de trabajo en la que está esa carpeta.
    pub root: PathBuf,
    /// La de la principal. En un submódulo, y en un repositorio sin archivos, la misma que
    /// `root`.
    pub main: PathBuf,
    /// La rama y el commit de `root`.
    pub head: Head,
}

/// El de verdad. Sin git instalado vale igual: falla solo lo que lo necesita.
#[derive(Debug)]
pub struct LocalOutside {
    env: EnvVars,
    git: tg_git::Result<Git>,
}

impl LocalOutside {
    /// Con ese entorno se buscan los agentes, se le pregunta a git, se ejecuta la orden de
    /// preparación y se lanzan las sesiones.
    pub fn new(env: EnvVars) -> Self {
        let git = Git::find(env.clone().into_vec());
        Self { env, git }
    }

    fn git(&self) -> tg_git::Result<&Git> {
        self.git.as_ref().map_err(Clone::clone)
    }
}

impl Outside for LocalOutside {
    fn env(&self) -> &EnvVars {
        &self.env
    }

    fn now(&self) -> SystemTime {
        SystemTime::now()
    }

    fn random(&self) -> u128 {
        // Cada `RandomState` lleva una clave distinta, que sale del sistema.
        let half = || u128::from(RandomState::new().build_hasher().finish());
        (half() << 64) | half()
    }

    fn machine(&self, without: &[PathBuf]) -> Box<dyn Machine> {
        Box::new(LocalMachine::new(self.env.clone()).outside(without))
    }

    fn repository(&self, folder: &Path) -> tg_git::Result<Option<Repository>> {
        let git = self.git()?;
        let root = match git.root(folder) {
            Err(error) if error.kind() == ErrorKind::NotRepository => return Ok(None),
            root => root?,
        };
        let first = git.worktrees(&root)?.into_iter().next();
        // La principal de un submódulo es la carpeta en la que se guardan sus datos, y la de un
        // repositorio `bare` no tiene archivos: no son sitios en los que trabajar.
        let main = first
            .map(|first| first.path)
            .filter(|main| git.root(main).is_ok_and(|found| found == *main))
            .unwrap_or_else(|| root.clone());
        let head = git.head(&root)?;
        Ok(Some(Repository { root, main, head }))
    }

    fn branches(&self, folder: &Path) -> tg_git::Result<Vec<Branch>> {
        self.git()?.branches(folder)
    }

    fn status(&self, folder: &Path, base: Base<'_>) -> tg_git::Result<WorktreeStatus> {
        let git = self.git()?;
        Ok(WorktreeStatus {
            head: git.head(folder)?,
            distance: git.distance(folder, base)?,
        })
    }

    fn changes(&self, folder: &Path) -> tg_git::Result<usize> {
        let git = self.git()?;
        git.check_files(folder)?;
        Ok(git.changes(folder)?.len())
    }

    fn worktrees(&self, root: &Path) -> tg_git::Result<Box<dyn WorktreeProvider>> {
        let env = self.env.clone().into_vec();
        let git = Git::find(env.clone())?;
        Ok(Box::new(Worktrees::new(git, root.to_owned(), env)))
    }
}
