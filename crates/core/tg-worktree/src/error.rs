//! El error de este crate y su `Result`.

use std::fmt;
use std::path::PathBuf;

use crate::Losses;

/// Lo que devuelve todo.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Por qué no se ha podido. Su texto es una frase para una persona, sin mayúscula ni punto
/// final.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Lo que ha dicho git.
    Git(tg_git::Error),
    /// La carpeta de los worktrees no vale, y por qué.
    Root(PathBuf, String),
    /// La carpeta que tocaría es demasiado larga para Windows. No se ha creado nada.
    TooLong {
        /// Cuál sería.
        folder: PathBuf,
        /// Cuántos caracteres tiene.
        length: usize,
        /// Cuántos puede tener.
        max: usize,
    },
    /// El repositorio todavía no tiene ningún commit del que sacar una rama.
    NoCommits,
    /// No hay ninguna rama con ese nombre.
    NoBranch(String),
    /// Hay una rama que se llama `termigod`, y git no deja crear otra debajo de ella.
    NameTaken(String),
    /// Hay demasiadas tareas con ese nombre.
    TooMany(String),
    /// La carpeta no es de un worktree de Termigod, y por qué. No se toca.
    NotOurs(PathBuf, String),
    /// Hay una sesión en marcha en ella, o la está tocando otra ventana.
    InUse(PathBuf),
    /// Se quedó a medio quitar, o alguien ha borrado su `.git`: no se puede trabajar en ella.
    Broken(PathBuf),
    /// Alguien la ha cerrado con `git worktree lock`, y su motivo, que puede estar en blanco.
    Locked(PathBuf, String),
    /// Se perdería esto, que no está en ningún otro sitio.
    WouldLose(Losses),
    /// Un programa tiene abierto algo de dentro, y en Windows no se podría borrar entera.
    Open(PathBuf),
    /// Git ya no la conoce, pero no ha podido borrarla entera. Lo que queda no se toca.
    LeftBehind(PathBuf),
    /// Un fallo del disco: qué se estaba haciendo y qué ha dicho el sistema.
    Disk(String, String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Git(error) => write!(f, "{error}"),
            Self::Root(root, why) => {
                let root = root.display();
                write!(
                    f,
                    "la carpeta de los worktrees, «{root}», no vale: {why}; se cambia en los \
                     ajustes"
                )
            }
            Self::TooLong {
                folder,
                length,
                max,
            } => write!(
                f,
                "la carpeta «{}» tendría {length} caracteres, y en Windows no puede pasar de \
                 {max}; pon en los ajustes una carpeta de worktrees más corta",
                folder.display()
            ),
            Self::NoCommits => f.write_str(
                "el repositorio todavía no tiene ningún commit, y una rama tiene que salir de \
                 uno; haz el primero y vuelve a probar",
            ),
            Self::NoBranch(name) => write!(f, "no hay ninguna rama que se llame «{name}»"),
            Self::NameTaken(name) => write!(
                f,
                "hay una rama que se llama «{name}», y git no deja crear otras que empiecen por \
                 «{name}/»; cámbiale el nombre"
            ),
            Self::TooMany(name) => {
                write!(
                    f,
                    "hay demasiadas tareas que se llaman «{name}»; usa otro nombre"
                )
            }
            Self::NotOurs(path, why) => {
                write!(f, "no se toca «{}»: {why}", path.display())
            }
            Self::InUse(path) => write!(
                f,
                "«{}» se está usando en una sesión, de esta ventana o de otra",
                path.display()
            ),
            Self::Broken(path) => write!(
                f,
                "a «{}» le faltan archivos, porque se quedó a medio quitar o porque alguien ha \
                 borrado su `.git`; acaba de quitarla",
                path.display()
            ),
            Self::Locked(path, why) => {
                let path = path.display();
                write!(f, "«{path}» está cerrada con `git worktree lock`")?;
                if !why.is_empty() {
                    write!(f, ": {why}")?;
                }
                Ok(())
            }
            Self::WouldLose(losses) => {
                f.write_str("se perdería lo que solo está ahí: ")?;
                show_some(f, &losses.iter().collect::<Vec<_>>())
            }
            Self::Open(path) => write!(
                f,
                "un programa tiene abierto algo de «{}»; ciérralo y vuelve a probar",
                path.display()
            ),
            Self::LeftBehind(path) => write!(
                f,
                "git ya no conoce «{}», pero no ha podido borrarla entera; lo que queda hay que \
                 borrarlo a mano",
                path.display()
            ),
            Self::Disk(what, why) => write!(f, "no se pudo {what}: {why}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Git(error) => Some(error),
            _ => None,
        }
    }
}

impl From<tg_git::Error> for Error {
    fn from(error: tg_git::Error) -> Self {
        Self::Git(error)
    }
}

/// Los tres primeros, y cuántos más hay.
pub(crate) fn show_some<T: fmt::Display>(f: &mut fmt::Formatter<'_>, all: &[T]) -> fmt::Result {
    const SHOWN: usize = 3;
    for (at, one) in all.iter().take(SHOWN).enumerate() {
        let comma = if at > 0 { ", " } else { "" };
        write!(f, "{comma}{one}")?;
    }
    match all.len().saturating_sub(SHOWN) {
        0 => Ok(()),
        more => write!(f, " y {more} más"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Loss;

    #[test]
    fn de_una_lista_larga_se_ensenan_tres() {
        let lose = |count: usize| {
            let losses = (0..count).map(|at| Loss::New(format!("{at}.txt").into()));
            Error::WouldLose(losses.collect()).to_string()
        };
        let start = "se perdería lo que solo está ahí: «0.txt», que git no conoce";
        assert_eq!(lose(1), start);
        assert!(
            lose(3).ends_with("«2.txt», que git no conoce"),
            "{}",
            lose(3)
        );
        assert!(
            lose(5).ends_with("«2.txt», que git no conoce y 2 más"),
            "{}",
            lose(5)
        );
    }
}
