//! Dónde están el archivo de configuración y las grabaciones si nadie dice
//! otra cosa.
//!
//! Son funciones puras: reciben el sistema y cómo leer una variable de entorno,
//! así que los tests prueban los tres sistemas en cualquiera de ellos. La app
//! las llama con [`Os::current`] y `std::env::var_os`. No crean ninguna carpeta.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::PathBuf;

#[cfg(test)]
mod tests;

/// El nombre del archivo de configuración.
const FILE_NAME: &str = "settings.toml";

/// El sistema, en lo que cambia dónde va cada cosa.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Os {
    /// Windows.
    Windows,
    /// macOS.
    MacOs,
    /// Linux, y cualquier otro Unix.
    Linux,
}

impl Os {
    /// El sistema para el que se compiló.
    pub const fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }

    /// `true` si la ruta es absoluta en ese sistema. No sirve
    /// `Path::is_absolute`, que contesta por el sistema en el que corre.
    fn is_absolute(self, path: &OsStr) -> bool {
        match (self, path.as_encoded_bytes()) {
            (Self::Windows, [drive, b':', b'\\' | b'/', ..]) => drive.is_ascii_alphabetic(),
            (Self::Windows, bytes) => bytes.starts_with(br"\\"),
            (Self::MacOs | Self::Linux, bytes) => bytes.starts_with(b"/"),
        }
    }

    /// El valor de una variable, si es una ruta absoluta.
    fn folder(self, var: &impl Fn(&str) -> Option<OsString>, name: &str) -> Option<PathBuf> {
        var(name)
            .filter(|value| self.is_absolute(value))
            .map(PathBuf::from)
    }

    /// Como [`folder`](Self::folder), de una variable que tiene que estar.
    fn required(
        self,
        var: &impl Fn(&str) -> Option<OsString>,
        name: &'static str,
    ) -> Result<PathBuf, MissingFolder> {
        self.folder(var, name)
            .ok_or(MissingFolder { variable: name })
    }
}

/// El archivo de configuración:
///
/// | Sistema | Ruta |
/// |---|---|
/// | Windows | `%APPDATA%\Termigod\settings.toml` |
/// | Linux | `$XDG_CONFIG_HOME/termigod/settings.toml` o, sin esa variable, `$HOME/.config/termigod/settings.toml` |
/// | macOS | `$HOME/.config/termigod/settings.toml` |
///
/// En macOS va en `.config`, y no en `Library/Application Support`, porque es
/// un archivo que se edita a mano y esa carpeta está oculta en el Finder. Y no
/// mira `XDG_CONFIG_HOME`: una app abierta desde el Finder no recibe las
/// variables del shell, y el archivo sería uno u otro según cómo se abriera.
///
/// Falla si falta la variable o no lleva una ruta absoluta; nunca devuelve una
/// ruta relativa.
pub fn settings_file(
    os: Os,
    var: impl Fn(&str) -> Option<OsString>,
) -> Result<PathBuf, MissingFolder> {
    let folder = match os {
        Os::Windows => os.required(&var, "APPDATA")?.join("Termigod"),
        Os::Linux => match os.folder(&var, "XDG_CONFIG_HOME") {
            Some(config) => config.join("termigod"),
            None => os.required(&var, "HOME")?.join(".config").join("termigod"),
        },
        Os::MacOs => os.required(&var, "HOME")?.join(".config").join("termigod"),
    };
    Ok(folder.join(FILE_NAME))
}

/// La carpeta de las grabaciones de sesiones si
/// [`RecordingSettings::directory`](crate::RecordingSettings::directory) no
/// dice otra:
///
/// | Sistema | Ruta |
/// |---|---|
/// | Windows | `%LOCALAPPDATA%\Termigod\recordings` |
/// | Linux | `$XDG_STATE_HOME/termigod/recordings` o, sin esa variable, `$HOME/.local/state/termigod/recordings` |
/// | macOS | `$HOME/Library/Application Support/Termigod/recordings` |
///
/// En Windows no es la de la configuración: `APPDATA` se copia entre equipos en
/// algunas redes, y las grabaciones pesan. Falla como [`settings_file`].
pub fn recordings_dir(
    os: Os,
    var: impl Fn(&str) -> Option<OsString>,
) -> Result<PathBuf, MissingFolder> {
    let folder = match os {
        Os::Windows => os.required(&var, "LOCALAPPDATA")?.join("Termigod"),
        Os::Linux => match os.folder(&var, "XDG_STATE_HOME") {
            Some(state) => state.join("termigod"),
            None => {
                let home = os.required(&var, "HOME")?;
                home.join(".local").join("state").join("termigod")
            }
        },
        Os::MacOs => os
            .required(&var, "HOME")?
            .join("Library")
            .join("Application Support")
            .join("Termigod"),
    };
    Ok(folder.join("recordings"))
}

/// No se sabe dónde va algo, porque falta una variable de entorno o no lleva
/// una ruta absoluta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MissingFolder {
    variable: &'static str,
}

impl MissingFolder {
    /// La variable que hace falta.
    pub fn variable(self) -> &'static str {
        self.variable
    }
}

impl fmt::Display for MissingFolder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "no se sabe cuál es la carpeta de Termigod: la variable `{}` falta o no es una ruta \
             absoluta",
            self.variable
        )
    }
}

impl std::error::Error for MissingFolder {}
