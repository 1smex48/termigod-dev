//! Dónde van las carpetas, y que lo que se toque esté ahí de verdad.
//!
//! **De fuera de la raíz no se borra nada.** Una ruta puede empezar por ella y llevar a otro
//! sitio, si alguien ha puesto un enlace por el camino: por eso no basta con comparar.

use std::ffi::OsString;
use std::fs::{self, Metadata};
use std::io;
use std::path::{Component, Path, PathBuf};

use tg_settings::{MissingFolder, Os, recordings_dir};

use crate::{Error, Result};

/// La carpeta de los worktrees si los ajustes no dicen otra:
///
/// | Sistema | Ruta |
/// |---|---|
/// | Windows | `%LOCALAPPDATA%\Termigod\wt` |
/// | Linux | `$XDG_STATE_HOME/termigod/wt` o, sin esa variable, `$HOME/.local/state/termigod/wt` |
/// | macOS | `$HOME/.local/state/termigod/wt` |
///
/// En macOS no va con los demás datos de la app, porque esa carpeta se llama `Application
/// Support` y hay herramientas que no entienden un espacio en una ruta. Falla si falta la
/// variable de la que sale.
pub fn default_root(
    os: Os,
    var: impl Fn(&str) -> Option<OsString>,
) -> Result<PathBuf, MissingFolder> {
    let folder = if os == Os::MacOs {
        // Una app abierta desde el Finder no recibe las variables del shell.
        let only_home = |name: &str| var(name).filter(|_| name == "HOME");
        recordings_dir(Os::Linux, only_home)?
    } else {
        recordings_dir(os, var)?
    };
    Ok(folder.with_file_name("wt"))
}

/// Lo más larga que puede ser la carpeta de un worktree en Windows. Git no crea una de más
/// de 215 (`docs/plan-hito-2.md`, «Rutas largas»).
const MAX_FOLDER: usize = 200;

/// Lo más largo que puede ser un archivo en Windows para un programa corriente.
const MAX_FILE: usize = 259;

/// La carpeta de los worktrees, sin enlaces por el camino.
#[derive(Debug, Clone)]
pub(crate) struct Place {
    root: PathBuf,
}

impl Place {
    /// La carpeta puede no existir todavía. No la crea.
    pub(crate) fn of(root: &Path) -> Result<Self> {
        let is_normal = |part| !matches!(part, Component::ParentDir | Component::CurDir);
        if !root.is_absolute() || !root.components().all(is_normal) {
            let why = "no es una ruta completa".to_owned();
            return Err(Error::Root(root.to_owned(), why));
        }
        for folder in root.ancestors() {
            match real(folder) {
                Ok(real) => {
                    // Es el principio de la ruta, así que el resto está.
                    let rest = root.strip_prefix(folder).unwrap_or(Path::new(""));
                    // Sin la barra que deja juntarla con nada.
                    let root = real.join(rest).components().collect();
                    return Ok(Self { root });
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(Error::Root(root.to_owned(), error.to_string())),
            }
        }
        let why = "no existe el disco".to_owned();
        Err(Error::Root(root.to_owned(), why))
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    /// La carpeta de una tarea.
    pub(crate) fn folder(&self, repository: &str, task: &str) -> Result<PathBuf> {
        let folder = self.root.join(repository).join(task);
        let length = length(&folder);
        if cfg!(windows) && length > MAX_FOLDER {
            return Err(Error::TooLong {
                folder,
                length,
                max: MAX_FOLDER,
            });
        }
        Ok(folder)
    }

    /// Si `path` tiene la forma de la carpeta de una tarea.
    pub(crate) fn has_shape(&self, path: &Path) -> bool {
        let inside = path.strip_prefix(&self.root).unwrap_or(Path::new(""));
        let parts: Vec<_> = inside.components().collect();
        matches!(parts[..], [Component::Normal(_), Component::Normal(_)])
    }

    /// Comprueba que `path` es la carpeta de una tarea y que está de verdad dentro de la raíz.
    pub(crate) fn check(&self, path: &Path) -> Result<()> {
        let wrong = |why: &str| Err(Error::NotOurs(path.to_owned(), why.to_owned()));
        if !self.has_shape(path) {
            let root = self.root.display();
            return wrong(&format!(
                "no está en «{root}», la carpeta de los worktrees; si la has cambiado en los \
                 ajustes, vuelve a poner la de antes"
            ));
        }
        let inside = path.strip_prefix(&self.root).unwrap_or(path);
        match real_inside(&self.root, inside) {
            Ok(data) if !data.is_dir() => return wrong("no es una carpeta"),
            Ok(_) => {}
            Err(why) => return wrong(&why),
        }
        // Y por si algo más, como otra unidad montada, lleva a otra parte.
        match real(path) {
            Ok(real) if real == path => Ok(()),
            Ok(real) => wrong(&format!("en realidad es «{}»", real.display())),
            Err(error) => wrong(&error.to_string()),
        }
    }
}

/// Si no hay nada en `path`. Si no se puede saber, lo hay.
pub(crate) fn is_missing(path: &Path) -> bool {
    let data = fs::symlink_metadata(path);
    data.is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
}

/// Lo que hay en `inside`, contado desde `root`, si no se llega a ello por un enlace ni lo es.
/// En Windows cuentan también las uniones. El error dice por qué no.
pub(crate) fn real_inside(root: &Path, inside: &Path) -> Result<Metadata, String> {
    let mut path = root.to_owned();
    let mut found = None;
    for part in inside.components() {
        if !matches!(part, Component::Normal(_)) {
            return Err("la ruta sale de la carpeta".to_owned());
        }
        path.push(part);
        let data = fs::symlink_metadata(&path).map_err(|error| error.to_string())?;
        if data.is_symlink() {
            return Err(format!("«{}» es un enlace", path.display()));
        }
        found = Some(data);
    }
    found.ok_or_else(|| "la ruta está vacía".to_owned())
}

/// La ruta sin enlaces ni nombres cortos, como la dice git: sin el prefijo que pone Windows.
pub(crate) fn real(path: &Path) -> io::Result<PathBuf> {
    let path = fs::canonicalize(path)?;
    let Some(text) = path.to_str().and_then(|path| path.strip_prefix(r"\\?\")) else {
        return Ok(path);
    };
    Ok(match text.strip_prefix(r"UNC\") {
        Some(share) => format!(r"\\{share}").into(),
        None => text.into(),
    })
}

/// Cuántos caracteres cuenta Windows.
fn length(path: &Path) -> usize {
    path.to_string_lossy().encode_utf16().count()
}

/// Los archivos que, dentro de `folder`, son demasiado largos para un programa corriente de
/// Windows: cuántos, y el más largo.
pub(crate) fn long_files(folder: &Path, files: Vec<PathBuf>) -> Option<(usize, PathBuf)> {
    let start = length(folder) + 1;
    let long = files.into_iter().map(|file| (start + length(&file), file));
    let long: Vec<_> = long.filter(|(length, _)| *length > MAX_FILE).collect();
    let count = long.len();
    let longest = long.into_iter().max_by_key(|(length, _)| *length);
    longest.map(|(_, file)| (count, file))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn donde_van_en_cada_sistema() {
        let var = |name: &str| {
            let value = match name {
                "LOCALAPPDATA" => r"C:\Users\yo\AppData\Local",
                "XDG_STATE_HOME" => "/estado",
                "HOME" => "/casa/yo",
                _ => return None,
            };
            Some(value.into())
        };
        let text = |os| {
            let root = default_root(os, var).unwrap();
            root.to_str().unwrap().replace('\\', "/")
        };
        assert_eq!(text(Os::Windows), "C:/Users/yo/AppData/Local/Termigod/wt");
        assert_eq!(text(Os::Linux), "/estado/termigod/wt");
        // Sin espacios, y sin mirar una variable que a veces está y a veces no.
        assert_eq!(text(Os::MacOs), "/casa/yo/.local/state/termigod/wt");
        let error = default_root(Os::MacOs, |_| None).unwrap_err();
        assert_eq!(error.variable(), "HOME");
    }

    #[test]
    fn la_raiz_es_una_ruta_completa() {
        let up = std::env::temp_dir().join("..").join("x");
        for wrong in [Path::new("wt"), Path::new(""), &up] {
            assert!(
                matches!(Place::of(wrong), Err(Error::Root(..))),
                "{wrong:?}"
            );
        }
    }

    #[test]
    fn un_archivo_de_259_caracteres_todavia_cabe() {
        // Con su barra son 10 caracteres, y el cohete cuenta por dos.
        let folder = Path::new("/12345678");
        let file = |length: usize| PathBuf::from(format!("🚀{}", "a".repeat(length - 12)));
        assert_eq!(long_files(folder, vec![file(259)]), None);
        let files = vec![file(260), file(300), file(20)];
        assert_eq!(long_files(folder, files), Some((2, file(300))));
    }
}
