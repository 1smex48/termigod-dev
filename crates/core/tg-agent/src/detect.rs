//! Si un agente está instalado: su programa y su versión, y nada más.

use std::fmt;
use std::path::{Path, PathBuf};

/// Lo único que un adaptador puede preguntarle a la máquina.
///
/// Son las dos cosas que `AGENTS.md` deja mirar de un agente, su binario y su
/// versión: con esto delante no hay forma de abrir un archivo suyo. Quien lo
/// implementa de verdad lanza procesos; en un test es una lista.
pub trait Machine {
    /// Busca un programa y da su ruta completa.
    ///
    /// Con un nombre de archivo, con su extensión, lo busca en las carpetas del
    /// `PATH`, y nunca en la actual, que puede ser la de un repositorio ajeno. Con
    /// una ruta completa, la da si ahí hay un archivo. Con una relativa, nada.
    fn find(&self, program: &Path) -> Option<PathBuf>;

    /// Ejecuta ese programa con `--version`, y con nada más, y da lo que contesta.
    ///
    /// `None` si no arranca, si no acaba en el plazo que ponga quien lo implementa,
    /// si falla o si lo que escribe no es texto. Lo que da lo ha escrito otro
    /// programa: de ahí se saca un número y no se enseña ni se registra.
    fn ask_version(&self, program: &Path) -> Option<String>;
}

/// Un agente instalado, listo para lanzarlo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installation {
    /// La ruta completa de su programa.
    pub program: PathBuf,
    /// Qué se sabe de su versión.
    pub version: VersionCheck,
}

/// Qué se sabe de la versión de un agente. Con cualquiera de estas se lanza: menos
/// con la primera, se avisa de que puede no decir su estado o no entender los
/// argumentos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VersionCheck {
    /// Es la mínima o una posterior.
    Supported(AgentVersion),
    /// Es anterior a la mínima
    /// ([`AgentDescriptor::minimum_version`](crate::AgentDescriptor::minimum_version)).
    Older(AgentVersion),
    /// Contestó, y no se entiende.
    Unreadable,
    /// No contestó.
    NoAnswer,
}

/// Una versión: tres números. Se comparan en orden.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AgentVersion {
    major: u32,
    minor: u32,
    patch: u32,
}

impl AgentVersion {
    /// Crea una versión.
    pub const fn new(major: u32, minor: u32, patch: u32) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    /// Lee `2.1.346`. Lo que lleve detrás de un `-` o de un `+`, como en
    /// `0.180.0-alpha.3`, no cuenta. `None` si no son tres números.
    ///
    /// Qué trozo de lo que contesta un agente es su versión lo sabe su adaptador:
    /// cada uno lo escribe a su manera.
    pub fn parse(text: &str) -> Option<Self> {
        let numbers = text.split(['-', '+']).next()?;
        let mut numbers = numbers.split('.').map(|number| number.parse().ok());
        let version = Self::new(numbers.next()??, numbers.next()??, numbers.next()??);
        numbers.next().is_none().then_some(version)
    }
}

impl fmt::Display for AgentVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// Por qué no se puede usar un agente. El texto es para enseñárselo al usuario: lleva
/// rutas de su máquina, y no es para un registro.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetectError {
    /// No está en ninguna carpeta del `PATH`.
    NotInstalled,
    /// El usuario puso un programa en sus ajustes, y no está.
    ChosenNotFound {
        /// El que puso.
        program: PathBuf,
    },
    /// Está, pero como un `.cmd` o un `.bat`, que Termigod no lanza: los lee
    /// `cmd.exe`, y un argumento podría colar una orden.
    NeedsExecutable {
        /// El que se encontró.
        found: PathBuf,
    },
}

impl fmt::Display for DetectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotInstalled => f.write_str("no está en el PATH"),
            Self::ChosenNotFound { program } => {
                write!(f, "no hay ningún programa en «{}»", program.display())
            }
            Self::NeedsExecutable { found } => write!(
                f,
                "«{}» es un archivo de órdenes, y Termigod necesita el ejecutable del agente",
                found.display()
            ),
        }
    }
}

impl std::error::Error for DetectError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn una_version_son_tres_numeros() {
        for (text, expected) in [
            ("2.1.346", (2, 1, 346)),
            ("0.180.0", (0, 180, 0)),
            ("0.180.0-alpha.3", (0, 180, 0)),
            ("1.2.3+abc.4", (1, 2, 3)),
            ("4294967295.0.0", (u32::MAX, 0, 0)),
        ] {
            let (major, minor, patch) = expected;
            let version = AgentVersion::new(major, minor, patch);
            assert_eq!(AgentVersion::parse(text), Some(version), "{text}");
        }
        for text in [
            "",
            "2",
            "2.1",
            "2.1.",
            "2..1",
            ".1.2",
            "2.1.3.4",
            "v2.1.3",
            "+2.1.3",
            "2.+1.3",
            "2.1.3 ",
            " 2.1.3",
            "2.1.3 (Claude Code)",
            "2.1.x",
            "2.1.\u{663}",
            "4294967296.0.0",
            "-1.2.3",
        ] {
            assert_eq!(AgentVersion::parse(text), None, "se aceptó «{text}»");
        }
    }

    #[test]
    fn las_versiones_se_comparan_como_numeros_y_no_como_texto() {
        let sorted = ["0.99.9", "1.9.10", "1.10.0", "2.1.95", "2.1.295", "10.0.0"];
        let versions = sorted.map(|text| AgentVersion::parse(text).unwrap());
        assert!(versions.is_sorted_by(|a, b| a < b), "{versions:?}");
        assert_eq!(versions.map(|version| version.to_string()), sorted);
    }

    #[test]
    fn cada_error_dice_que_pasa_y_con_que_archivo() {
        for (error, expected) in [
            (DetectError::NotInstalled, "no está en el PATH"),
            (
                DetectError::ChosenNotFound {
                    program: "mi agente".into(),
                },
                "no hay ningún programa en «mi agente»",
            ),
            (
                DetectError::NeedsExecutable {
                    found: "agente.cmd".into(),
                },
                "«agente.cmd» es un archivo de órdenes, y Termigod necesita el ejecutable \
                 del agente",
            ),
        ] {
            assert_eq!(error.to_string(), expected);
        }
    }
}
