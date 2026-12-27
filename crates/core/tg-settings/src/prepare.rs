//! Las órdenes que preparan la carpeta de una tarea, cada una para un repositorio.

use std::fs;
use std::path::{Path, PathBuf};

use crate::AbsolutePath;
use crate::value::PrepareCommand;

#[cfg(test)]
mod tests;

/// La orden de preparación de cada repositorio.
///
/// **Sale solo de los ajustes del usuario.** Un repositorio no puede traer la suya: se
/// ejecuta sin preguntar.
///
/// Un repositorio se nombra por su carpeta, y una orden vale para esa y para ninguna otra: ni
/// para las que tenga dentro, ni para la que la contiene, ni para una copia.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PrepareCommands(pub(crate) Vec<(AbsolutePath, PrepareCommand)>);

impl PrepareCommands {
    /// La orden de un repositorio, por la carpeta de su copia de trabajo principal: la de uno
    /// de sus worktrees es otra carpeta, y no la tiene.
    ///
    /// Dos rutas son la misma carpeta si lo dice el disco. Así da igual cómo estén escritas:
    /// las barras, un enlace por el camino y, donde el sistema no las distingue, las
    /// mayúsculas. Si hay dos órdenes para la misma, vale la primera del archivo. Si el disco
    /// no lo dice, porque la carpeta ya no está por ejemplo, su orden vale solo para esa misma
    /// ruta, escrita igual, y nunca para otra.
    ///
    /// Mira en el disco, así que con una carpeta de red que no contesta puede tardar: no se
    /// llama desde el hilo de la interfaz.
    pub fn for_repository(&self, folder: &Path) -> Option<&str> {
        let folder = real(folder);
        let mut commands = self.0.iter();
        let found = commands.find(|(repository, _)| real(repository.as_path()) == folder);
        found.map(|(_, command)| command.as_str())
    }
}

/// La ruta como la tiene el disco. Tal cual si no lo dice, porque no está o porque hay unidades
/// que no lo saben.
fn real(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_owned())
}
