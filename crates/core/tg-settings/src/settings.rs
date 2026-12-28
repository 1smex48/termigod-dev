//! Los ajustes, con sus valores de serie.
//!
//! Los que salen de una decisión escrita citan de dónde; los demás son
//! provisionales, y la nota 0008 dice cuáles.

use std::collections::BTreeMap;
use std::fmt;

use crate::{
    AbsolutePath, FontFamily, FontSize, Keybindings, MinContrast, PrepareCommands, Problem,
    ProblemKind, ProgramName, ScrollbackLines, ShellCommand,
};

/// La configuración entera: los valores de serie con lo que escribió el usuario
/// por encima.
///
/// Cada campo es una sección del archivo y se llama igual que ella. `default()`
/// es la configuración sin archivo.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Settings {
    /// El aspecto de la app.
    pub appearance: AppearanceSettings,
    /// La fuente del terminal.
    pub font: FontSettings,
    /// Lo propio de los terminales.
    pub terminal: TerminalSettings,
    /// El programa de un terminal nuevo. `None`: lo elige la app entre los que
    /// encuentre instalados.
    pub shell: Option<ShellCommand>,
    /// Los formatos de teclado que se usan con los programas.
    pub input: InputSettings,
    /// La grabación de sesiones.
    pub recording: RecordingSettings,
    /// Las sesiones de agentes.
    pub sessions: SessionSettings,
    /// Las carpetas de trabajo de las tareas.
    pub worktrees: WorktreeSettings,
    /// Lo que hay puesto para cada agente.
    pub agents: AgentsSettings,
    /// Los atajos del usuario, sin los de serie.
    pub keybindings: Keybindings,
}

/// El aspecto de la app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AppearanceSettings {
    /// Modo claro u oscuro.
    pub theme: Theme,
    /// Cuánto se anima.
    pub motion: Motion,
    /// El cursor parpadea. Encendido de serie
    /// (`docs/identidad-visual.md`, punto 6). Con el movimiento reducido no
    /// parpadea aunque esté encendido.
    pub cursor_blink: bool,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            theme: Theme::default(),
            motion: Motion::default(),
            cursor_blink: true,
        }
    }
}

/// Modo claro u oscuro.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Theme {
    /// El que tenga puesto el sistema, también si cambia con la app abierta.
    #[default]
    System,
    /// Claro.
    Light,
    /// Oscuro.
    Dark,
}

impl Theme {
    pub(crate) const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    /// Como se escribe en el archivo, sin las comillas.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
}

impl fmt::Display for Theme {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "\"{}\"", self.as_str())
    }
}

/// Cuánto se anima la app (`docs/identidad-visual.md`, punto 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Motion {
    /// Lo que diga el sistema.
    #[default]
    System,
    /// Nada se anima.
    Reduced,
    /// Todo se anima, diga lo que diga el sistema.
    Full,
}

impl Motion {
    pub(crate) const ALL: [Self; 3] = [Self::System, Self::Reduced, Self::Full];

    /// Como se escribe en el archivo, sin las comillas.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Reduced => "reduced",
            Self::Full => "full",
        }
    }
}

impl fmt::Display for Motion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "\"{}\"", self.as_str())
    }
}

/// La fuente del terminal, que tiene que ser de ancho fijo. La de la interfaz
/// no se elige aquí.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FontSettings {
    /// La familia.
    pub family: FontFamily,
    /// El tamaño.
    pub size: FontSize,
}

/// Lo propio de los terminales.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TerminalSettings {
    /// El contraste mínimo del texto con su fondo, que aplica quien pinta. El
    /// del texto atenuado, que de serie es 3, lo deduce él.
    pub min_contrast: MinContrast,
    /// Las líneas de historial. Un terminal ya abierto conserva las que tenía:
    /// el núcleo las recibe al construirse.
    pub scrollback_lines: ScrollbackLines,
}

/// Qué formatos de teclado se usan si el programa los pide.
///
/// Son los dos interruptores de `tg_vt::InputConfig`, con los mismos nombres y
/// los mismos valores de serie. Es otro tipo porque este crate está por debajo
/// de `tg-vt` y no depende de él: los junta `tg-core`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct InputSettings {
    /// El teclado kitty.
    pub kitty_keyboard: bool,
    /// win32-input-mode.
    pub win32_input: bool,
}

impl Default for InputSettings {
    fn default() -> Self {
        Self {
            kitty_keyboard: true,
            win32_input: true,
        }
    }
}

/// La grabación de sesiones, apagada de serie.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RecordingSettings {
    /// Se graba.
    pub enabled: bool,
    /// Dónde. `None`: en [`recordings_dir`](crate::recordings_dir).
    pub directory: Option<AbsolutePath>,
}

/// Las sesiones de agentes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SessionSettings {
    /// Al abrir la app se reanudan las que estaban en marcha. Encendido de serie.
    pub resume_on_start: bool,
    /// De qué avisa el sistema cuando la ventana no está delante.
    pub notifications: Notifications,
}

impl Default for SessionSettings {
    fn default() -> Self {
        Self {
            resume_on_start: true,
            notifications: Notifications::default(),
        }
    }
}

/// De qué estados de una sesión avisa el sistema.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Notifications {
    /// De los dos: necesita respuesta, y está lista para revisar.
    #[default]
    All,
    /// Solo de que necesita respuesta.
    Waiting,
    /// De ninguno.
    Off,
}

impl Notifications {
    pub(crate) const ALL: [Self; 3] = [Self::All, Self::Waiting, Self::Off];

    /// Como se escribe en el archivo, sin las comillas.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Waiting => "waiting",
            Self::Off => "off",
        }
    }
}

impl fmt::Display for Notifications {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "\"{}\"", self.as_str())
    }
}

/// Las carpetas de trabajo de las tareas. Vale para las que se creen desde entonces.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WorktreeSettings {
    /// Dónde van. `None`: en `tg_worktree::default_root`.
    pub root: Option<AbsolutePath>,
    /// La orden que prepara cada una, según su repositorio.
    pub prepare: PrepareCommands,
}

/// Los agentes que se conocen, con el nombre de su definición en `tg-agent-pty`. Este crate
/// no depende de aquel: un test compara la lista con sus archivos.
pub(crate) const AGENT_IDS: [&str; 3] = ["claude-code", "codex", "opencode"];

/// Lo que ha puesto el usuario para cada agente.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AgentsSettings(pub(crate) BTreeMap<String, AgentSettings>);

impl AgentsSettings {
    /// Lo de uno, por el nombre con el que se guarda (`claude-code`). De uno del que no hay
    /// nada escrito, lo de serie.
    pub fn get(&self, id: &str) -> &AgentSettings {
        static UNSET: AgentSettings = AgentSettings {
            program: None,
            args: Vec::new(),
            review_comments: None,
        };
        self.0.get(id).unwrap_or(&UNSET)
    }
}

/// Lo que ha puesto el usuario para un agente. Su programa y sus argumentos valen desde la
/// próxima vez que se lance, también al reanudar una sesión.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AgentSettings {
    /// Su programa. `None`: el que se encuentre. Con uno puesto se mira ese y ningún otro.
    pub program: Option<ProgramName>,
    /// Argumentos de más, cada uno entero y sin mirarlos.
    ///
    /// **Pueden cambiar los permisos del agente**, y es cosa del usuario: no se quita
    /// ninguno. Pero salen solo de su archivo: Termigod no añade aquí nada, y ni un
    /// repositorio ni la interfaz pueden hacerlo.
    pub args: Vec<String>,
    /// Cómo se le dan los comentarios de una revisión, desde los próximos. `None`: como diga su
    /// definición, que es de `tg-agent-pty` y aquí no se conoce.
    pub review_comments: Option<ReviewComments>,
}

/// Cómo se le dan a un agente los comentarios de una revisión, que se escriben en su terminal.
///
/// Son los tres casos de `tg_agent::CommentMode`, con los mismos nombres. Es otro tipo por lo
/// mismo que [`InputSettings`]: los junta quien use los dos crates. No tiene valor de serie,
/// porque depende del agente.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReviewComments {
    /// Se pegan y se pulsa Intro. Solo cuando se ve que el agente los tiene en su cuadro: si no
    /// se ve, o de ese agente no se sabe cómo verlo, se quedan pegados y se dice.
    Send,
    /// Se pegan, y el Intro lo pulsa el usuario.
    Paste,
    /// No se escribe nada en su terminal.
    Off,
}

impl ReviewComments {
    pub(crate) const ALL: [Self; 3] = [Self::Send, Self::Paste, Self::Off];

    /// Como se escribe en el archivo, sin las comillas.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Send => "send",
            Self::Paste => "paste",
            Self::Off => "off",
        }
    }
}

impl fmt::Display for ReviewComments {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "\"{}\"", self.as_str())
    }
}

/// Unos ajustes con los problemas del archivo del que salieron.
///
/// `default()` es lo que hay sin archivo: los valores de serie y ningún
/// problema.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LoadedSettings {
    /// Los ajustes en vigor.
    pub settings: Settings,
    /// Lo que hay que decirle al usuario de su archivo, en el orden en que
    /// aparece en él.
    pub problems: Vec<Problem>,
}

impl LoadedSettings {
    /// `true` si el archivo no se pudo leer o no es TOML, y los ajustes son los
    /// de antes.
    pub fn is_rejected(&self) -> bool {
        self.problems
            .iter()
            .any(|problem| problem.kind() == ProblemKind::FileRejected)
    }
}
