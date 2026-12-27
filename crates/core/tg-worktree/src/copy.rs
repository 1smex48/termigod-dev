//! `.worktreeinclude`: los archivos que git ignora y que hacen falta en la carpeta nueva,
//! como un `.env`. Y saber después si siguen iguales.
//!
//! El archivo lo trae el repositorio, así que solo puede pedir lo que ya es suyo: nada que no
//! esté dentro, ni a través de un enlace, y nada que no ignore git.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use tg_git::Git;

use crate::Warning;
use crate::place::{is_missing, real_inside};

/// Tiene la forma de un `.gitignore`. Es el mismo que usa Claude Code.
const FILE_NAME: &str = ".worktreeinclude";

/// Copia de `repo` a `new` lo que dice el `.worktreeinclude` de `repo`, y da lo que no ha
/// podido copiar. No pisa nada.
pub(crate) fn copy_included(
    git: &Git,
    repo: &Path,
    new: &Path,
    stop: &AtomicBool,
) -> Option<Warning> {
    let list = repo.join(FILE_NAME);
    if fs::symlink_metadata(&list).is_err() {
        return None;
    }
    let all = match real_inside(repo, FILE_NAME.as_ref()) {
        Ok(data) if data.is_file() => {
            let all = git.ignored_matching(repo, &list);
            all.map_err(|error| error.to_string())
        }
        Ok(_) => Err("no es un archivo".to_owned()),
        Err(why) => Err(why),
    };
    let not_copied = match all {
        Ok(all) => {
            let each = all.into_iter().filter_map(|file| {
                let copied = if stop.load(Ordering::Relaxed) {
                    Err("se ha parado".to_owned())
                } else {
                    copy_one(repo, new, &file)
                };
                copied.err().map(|why| (file, why))
            });
            each.collect()
        }
        Err(why) => vec![(FILE_NAME.into(), why)],
    };
    (!not_copied.is_empty()).then_some(Warning::NotCopied(not_copied))
}

fn copy_one(repo: &Path, new: &Path, file: &Path) -> Result<(), String> {
    let data = real_inside(repo, file)?;
    if data.is_dir() {
        // Su `.git` puede ser el de otro worktree, y dos carpetas con el mismo se estropean la
        // una a la otra.
        let is_repository = !is_missing(&repo.join(file).join(".git"));
        let why = if is_repository {
            "es otro repositorio"
        } else {
            "no se ha podido leer"
        };
        return Err(why.to_owned());
    }
    if !data.is_file() {
        return Err("no es un archivo".to_owned());
    }
    // Los del repositorio ya están en la carpeta nueva, y uno puede ser un enlace.
    if let Some(folder) = file.parent().filter(|path| *path != Path::new("")) {
        make_folders(new, folder)?;
    }
    let to = new.join(file);
    let written = || -> io::Result<()> {
        let mut from = File::open(repo.join(file))?;
        let mut copy = File::create_new(&to)?;
        let copied = io::copy(&mut from, &mut copy)
            .and_then(|_| fs::set_permissions(&to, data.permissions()));
        if copied.is_err() {
            // Es nuestro, y a medias engañaría a quien lo lea.
            drop(copy);
            let _ = fs::remove_file(&to);
        }
        copied
    };
    written().map_err(|error| match error.kind() {
        io::ErrorKind::AlreadyExists => "ya hay uno".to_owned(),
        _ => error.to_string(),
    })
}

/// Crea `inside` en `root`, carpeta a carpeta: si una es un enlace no se pasa por él.
fn make_folders(root: &Path, inside: &Path) -> Result<(), String> {
    let mut path = PathBuf::new();
    for part in inside.components() {
        path.push(part);
        match fs::create_dir(root.join(&path)) {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => {
                return Err(error.to_string());
            }
            _ => real_inside(root, &path)?,
        };
    }
    Ok(())
}

/// Cuánto se lee como mucho para comparar. Lo que pase de aquí cuenta como distinto.
const MAX_COMPARED: u64 = 64 * 1024 * 1024;

/// Compara lo que hay en un worktree con lo que hay en el repositorio.
pub(crate) struct Comparison<'a> {
    repo: &'a Path,
    worktree: &'a Path,
    left: u64,
}

impl<'a> Comparison<'a> {
    pub(crate) fn new(repo: &'a Path, worktree: &'a Path) -> Self {
        Self {
            repo,
            worktree,
            left: MAX_COMPARED,
        }
    }

    /// Si todo lo que hay en `path` está también en el repositorio, igual. Ante la duda, no.
    pub(crate) fn is_same(&mut self, path: &Path) -> bool {
        let Ok(data) = real_inside(self.worktree, path) else {
            return false;
        };
        if data.is_dir() {
            let Ok(entries) = fs::read_dir(self.worktree.join(path)) else {
                return false;
            };
            // Para no abrir cien mil archivos: si en el repositorio no está, no es igual.
            let is_there = real_inside(self.repo, path).is_ok();
            return is_there
                && entries.into_iter().all(|entry| {
                    entry.is_ok_and(|entry| self.is_same(&path.join(entry.file_name())))
                });
        }
        // Que tampoco se llegue al del repositorio por un enlace: podría llevar aquí.
        let same_size = real_inside(self.repo, path)
            .is_ok_and(|other| other.is_file() && other.len() == data.len());
        // Uno vacío también cuenta algo, para que no haya sin fin.
        let cost = data.len().max(4096);
        if !data.is_file() || !same_size || cost > self.left {
            return false;
        }
        self.left -= cost;
        have_same_bytes(&self.repo.join(path), &self.worktree.join(path)).unwrap_or(false)
    }
}

fn have_same_bytes(one: &PathBuf, other: &PathBuf) -> io::Result<bool> {
    let (mut one, mut other) = (File::open(one)?, File::open(other)?);
    let (mut a, mut b) = (Vec::new(), Vec::new());
    loop {
        const PIECE: u64 = 64 * 1024;
        a.clear();
        b.clear();
        (&mut one).take(PIECE).read_to_end(&mut a)?;
        (&mut other).take(PIECE).read_to_end(&mut b)?;
        if a != b {
            return Ok(false);
        }
        if a.is_empty() {
            return Ok(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La rama puede traer un enlace donde en el repositorio hay una carpeta.
    #[test]
    fn no_se_crea_una_carpeta_a_traves_de_un_enlace() {
        let folder = std::env::temp_dir();
        let folder = folder.join(format!("tg-wt-carpetas-{}", std::process::id()));
        let (new, outside) = (folder.join("nueva"), folder.join("de otro"));
        fs::create_dir_all(new.join("conf")).unwrap();
        fs::create_dir(&outside).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, new.join("enlace")).unwrap();
        #[cfg(windows)]
        {
            let mut command = std::process::Command::new("cmd");
            command.args(["/C", "mklink", "/J"]).arg(new.join("enlace"));
            assert!(command.arg(&outside).output().unwrap().status.success());
        }
        let good = make_folders(&new, Path::new("conf/a/b"));
        let bad = make_folders(&new, Path::new("enlace/a/b"));
        let left = fs::read_dir(&outside).unwrap().count();
        let is_made = new.join("conf/a/b").is_dir();
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!((good, is_made, left), (Ok(()), true, 0));
        assert!(bad.unwrap_err().ends_with("es un enlace"));
    }

    /// Lo que no da tiempo a comparar cuenta como distinto, aunque sea igual.
    #[test]
    fn se_compara_hasta_un_tope() {
        let folder = std::env::temp_dir();
        let folder = folder.join(format!("tg-wt-comparar-{}", std::process::id()));
        let (one, other) = (folder.join("uno"), folder.join("otro"));
        for side in [&one, &other] {
            fs::create_dir_all(side.join("a")).unwrap();
            fs::write(side.join("a/largo"), vec![b'x'; 100_000]).unwrap();
            fs::write(side.join("a/vacío"), "").unwrap();
        }
        let is_same = |left| {
            let mut comparison = Comparison {
                left,
                ..Comparison::new(&one, &other)
            };
            comparison.is_same(Path::new("a"))
        };
        let results = [104_096, 104_095, 4_096].map(is_same);
        // La diferencia está en el segundo trozo.
        let mut text = vec![b'x'; 100_000];
        text[99_999] = b'y';
        fs::write(one.join("a/largo"), text).unwrap();
        let after = is_same(MAX_COMPARED);
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(results, [true, false, false]);
        assert!(!after);
    }
}
