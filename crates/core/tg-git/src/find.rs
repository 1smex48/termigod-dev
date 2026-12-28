//! Qué git se ejecuta.
//!
//! Cómo se recorre el `PATH` y qué cuenta como un programa es de `tg-pty`, igual que para los
//! shells y los agentes. Aquí queda lo que es de git: no usar el que traiga el repositorio.

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use tg_pty::{CommandSpec, is_program, stops};

use crate::{Error, ErrorKind, Result};

/// Solo el ejecutable: a un `git.cmd` habría que pasarlo por `cmd`, que entiende los
/// argumentos a su manera.
const FILE_NAME: &str = if cfg!(windows) { "git.exe" } else { "git" };

/// Si `key` es la variable `name`. En Windows no se distinguen las mayúsculas.
pub(crate) fn is_same(key: &OsStr, name: &str) -> bool {
    if cfg!(windows) {
        key.eq_ignore_ascii_case(name)
    } else {
        key == name
    }
}

/// Las carpetas del `PATH` de ese entorno.
pub(crate) fn folders(env: &[(OsString, OsString)]) -> Vec<PathBuf> {
    // De una repetida vale la última, como al lanzar un programa.
    let path = env.iter().rev().find(|(key, _)| is_same(key, "PATH"));
    let path = path.map(|(_, value)| value.as_os_str()).unwrap_or_default();
    tg_pty::path_folders(path)
}

/// Los git que hay en esas carpetas, en orden.
pub(crate) fn programs(folders: &[PathBuf]) -> impl Iterator<Item = PathBuf> {
    let files = folders.iter().map(|folder| folder.join(FILE_NAME));
    files.filter(|file| is_program(file))
}

/// Qué git se ejecuta en una carpeta, y con qué `PATH`.
pub(crate) struct Chosen<'a> {
    pub(crate) program: &'a Path,
    pub(crate) path: OsString,
}

impl Chosen<'_> {
    /// La orden que lo lanza con esos argumentos.
    pub(crate) fn command(&self, args: &[impl AsRef<OsStr>]) -> CommandSpec {
        CommandSpec::Args {
            program: self.program.to_owned(),
            args: args.iter().map(|arg| arg.as_ref().to_owned()).collect(),
        }
    }
}

/// El primer git que no es del repositorio de `dir`, y las carpetas del `PATH` que tampoco
/// lo son: git busca en ellas los programas de los filtros del usuario. Un repositorio puede
/// traer los suyos y estar en el `PATH`: `npm run` añade `node_modules/.bin`, con la ruta
/// completa.
pub(crate) fn choose<'a>(
    programs: &'a [PathBuf],
    folders: &[PathBuf],
    dir: &Path,
) -> Result<Chosen<'a>> {
    let own = Own::of(dir);
    let program = programs.iter().find(|program| !own.contains(program));
    let program = program.ok_or_else(|| {
        let message = "el único git del `PATH` está dentro del propio repositorio, y no se usa";
        Error::new(ErrorKind::NotFound, message)
    })?;
    let path = std::env::join_paths(folders.iter().filter(|folder| !own.contains(folder)));
    // Solo falla si una lleva dentro el separador, y salen de partir por él.
    let path = path.map_err(|error| {
        let message = format!("el `PATH` no vale: {error}");
        Error::new(ErrorKind::Failed, message)
    })?;
    Ok(Chosen { program, path })
}

/// Las carpetas de un repositorio, como se llega a ellas y sin enlaces por el camino.
struct Own(Vec<PathBuf>);

impl Own {
    /// Las del repositorio en el que está `dir`. Se mira en el disco, porque para
    /// preguntárselo a git hay que haberlo elegido.
    fn of(dir: &Path) -> Self {
        // Git sigue los enlaces, y `dir` puede ser uno que lleve a otro repositorio.
        let real = fs::canonicalize(dir).ok();
        let dirs = [Some(dir), real.as_deref()].into_iter().flatten();
        let mut all = BTreeSet::new();
        for folder in dirs.flat_map(repository_folders) {
            all.extend(fs::canonicalize(&folder));
            all.insert(folder);
        }
        Self(all.into_iter().collect())
    }

    /// Si `path` está dentro, por donde se dice o por donde llevan los enlaces. También si solo
    /// pasa por él: un enlace del repositorio que lleva fuera elige qué se ejecuta.
    fn contains(&self, path: &Path) -> bool {
        let is_inside = |path: &Path| self.0.iter().any(|folder| path.starts_with(folder));
        is_inside(path) || (!self.0.is_empty() && stops(path).iter().any(|stop| is_inside(stop)))
    }
}

/// La carpeta del repositorio más cercano a `dir`, si está en uno, y la del principal si es
/// un worktree o un submódulo.
fn repository_folders(dir: &Path) -> Vec<PathBuf> {
    let has_git = |folder: &&Path| fs::symlink_metadata(folder.join(".git")).is_ok();
    let Some(folder) = dir.ancestors().find(has_git) else {
        return Vec::new();
    };
    let mut folders = vec![folder.to_owned()];
    // `gitdir: …/repo/.git/worktrees/nombre`, o `…/repo/.git/modules/nombre`.
    let data = read_link(&folder.join(".git")).map(|data| folder.join(data));
    if let Some(data) = data {
        let data = fs::canonicalize(&data).unwrap_or(data);
        let is_data = |path: &&Path| path.file_name() == Some(OsStr::new(".git"));
        let main = data.ancestors().find(is_data).and_then(Path::parent);
        folders.extend(main.map(Path::to_owned));
    }
    folders
}

/// Adónde lleva un `.git` que es un archivo.
fn read_link(file: &Path) -> Option<PathBuf> {
    /// Más larga que cualquier ruta.
    const MAX: u64 = 64 * 1024;
    // En Unix, abrir una tubería con nombre espera a que alguien escriba en ella.
    if !fs::metadata(file).ok()?.is_file() {
        return None;
    }
    let mut text = Vec::new();
    let file = fs::File::open(file).ok()?;
    file.take(MAX).read_to_end(&mut text).ok()?;
    let path = text.strip_prefix(b"gitdir: ")?;
    let path = path.strip_suffix(b"\n").unwrap_or(path);
    Some(crate::parse::path(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn del_path_solo_valen_las_rutas_completas() {
        let (separator, folder, other) = if cfg!(windows) {
            (";", r"C:\uno", r"C:sin-barra")
        } else {
            (":", "/uno", "~/dos")
        };
        let path = [folder, "", ".", "dos", other].join(separator);
        let env = [("PATH", "/antes"), ("PATH", &path)];
        let env = env.map(|(name, value)| (name.into(), value.into()));
        assert_eq!(folders(&env), [PathBuf::from(folder)]);
        assert!(folders(&[]).is_empty());
        let lower = [("Path".into(), folder.into())];
        assert_eq!(folders(&lower).len(), usize::from(cfg!(windows)));
    }
}
