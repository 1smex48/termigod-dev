//! Quitar un worktree, que es borrar una carpeta en la que se ha trabajado.
//!
//! **Lo borra git, y solo después de saber que no se pierde nada o de que el usuario lo haya
//! visto.** Qué se pierde lo dice `losses.rs`. Si git no puede con algo, no se borra a mano.

use std::fs;
use std::io;
use std::path::Path;
use std::thread;
use std::time::Duration;

use tg_git::{ErrorKind, Worktree};

use crate::in_use::{self, Claim};
use crate::mark::Mark;
use crate::place::{Place, is_missing, real};
use crate::{Error, REASON, RemoveMode, Result, WorktreeId, Worktrees};

impl Worktrees {
    pub(crate) fn remove_worktree(&self, id: &WorktreeId, mode: &RemoveMode) -> Result<()> {
        let place = Place::of(&self.root)?;
        if is_gone(&place, &id.path)? {
            return self.let_forget(&place, id);
        }
        place.check(&id.path)?;
        if real(&id.repo).is_ok_and(|repo| repo.starts_with(&id.path)) {
            // Se compararía con ella misma, y nada parecería perderse.
            let why = "la carpeta que se da como la del repositorio está dentro".to_owned();
            return Err(Error::NotOurs(id.path.clone(), why));
        }
        let claim = Claim::take(&place, &id.path)?;
        let _claim = claim.ok_or_else(|| Error::InUse(id.path.clone()))?;
        // Antes de mirar: esperar entre mirar y borrar sería borrar algo que no se ha visto.
        let container = id.path.parent().unwrap_or(&id.path);
        let repository = container.file_name().unwrap_or_default().to_string_lossy();
        let _turn = in_use::turn(&place, &repository)?;

        let entry = self.entry(id)?.ok_or_else(|| {
            let why = "git no la tiene entre los worktrees del repositorio".to_owned();
            Error::NotOurs(id.path.clone(), why)
        })?;
        let is_unfinished = match entry.locked.as_deref() {
            None => false,
            Some(REASON) => true,
            Some(why) => return Err(Error::Locked(id.path.clone(), why.to_owned())),
        };
        let mark = Mark::of(&place, &id.path);
        let is_half = mark.exists();
        if mark.lacks_git() {
            if !is_half {
                let why = "le falta su archivo `.git`; `git worktree repair`, en el repositorio, \
                           se lo vuelve a poner";
                return Err(Error::NotOurs(id.path.clone(), why.to_owned()));
            }
            let restored = mark.restore();
            restored.map_err(|error| failed("volver a poner el `.git` de", &id.path, &error))?;
        }

        // Si no, lo que dijera git podría ser de otra carpeta.
        self.git.check_files(&id.path)?;
        let private = self.git.private(&id.path)?;
        let losses = self.losses(id, &entry, &private, is_half)?;
        let is_accepted = match mode {
            RemoveMode::Safe => losses.iter().len() == 0,
            RemoveMode::Discard(seen) => losses.is_within(seen),
        };
        if !is_accepted {
            return Err(Error::WouldLose(losses));
        }
        if cfg!(windows) {
            check_nothing_is_open(&id.path)?;
        }
        // Desde aquí, si la app muere, solo se puede acabar de quitar.
        let marked = mark.write();
        marked.map_err(|error| failed("apuntar que se quita", &id.path, &error))?;
        if cfg!(windows) {
            for link in self.foreign_links(&id.path, &losses)? {
                let link = id.path.join(link);
                // Con una carpeta, `remove_dir` quita el enlace, y con un archivo, el otro.
                let removed = fs::remove_dir(&link).or_else(|_| fs::remove_file(&link));
                removed.map_err(|error| failed("quitar el enlace", &link, &error))?;
            }
        }
        if is_unfinished {
            self.git.unlock_worktree(&id.repo, &id.path)?;
        }
        // Sin forzarlo, git vuelve a mirar los cambios. Pero entonces no quita una a la que le
        // falten archivos, ni si guarda sitio para los submódulos, aunque esté vacío.
        let force = is_half || private.modules.is_some() || losses.stop_git();
        let removed = self.git.remove_worktree(&id.repo, &id.path, force);

        let is_left = !is_gone(&place, &id.path)?;
        if (is_left || removed.is_err()) && self.entry(id)?.is_some() {
            let is_cut = removed.as_ref().is_err_and(|error| {
                matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::TooMuchOutput)
            });
            // Si git se niega es antes de borrar nada, y la carpeta está como estaba.
            if !(is_cut || is_half || is_unfinished || mark.lacks_git()) {
                let _ = mark.clear();
            }
            return Ok(removed?);
        }
        let _ = mark.clear();
        // Si no ha podido con todo deja de conocerla igual, y a veces no dice que haya fallado.
        if is_left {
            return Err(Error::LeftBehind(id.path.clone()));
        }
        // La del repositorio, si era la última. Con algo dentro no se borra.
        let _ = fs::remove_dir(container);
        Ok(())
    }

    /// Con la carpeta ya borrada no queda nada que quitar, y git la olvida solo. Pero no olvida
    /// nunca una cerrada, y así se queda la que se estaba creando cuando murió la app.
    fn let_forget(&self, place: &Place, id: &WorktreeId) -> Result<()> {
        if is_missing(&id.repo) {
            return Ok(());
        }
        // Otra app puede estar creándola ahora mismo, y git no haber llegado todavía a ella.
        let claim = Claim::take(place, &id.path)?;
        let _claim = claim.ok_or_else(|| Error::InUse(id.path.clone()))?;
        let entry = self.entry(id)?;
        if entry.is_some_and(|entry| entry.locked.as_deref() == Some(REASON)) {
            self.git.unlock_worktree(&id.repo, &id.path)?;
        }
        Ok(())
    }

    /// Lo que git sabe de él.
    fn entry(&self, id: &WorktreeId) -> Result<Option<Worktree>> {
        let mut all = self.git.worktrees(&id.repo)?.into_iter();
        Ok(all.find(|worktree| worktree.path == id.path && !worktree.is_main))
    }
}

pub(crate) fn failed(what: &str, path: &Path, error: &io::Error) -> Error {
    Error::Disk(format!("{what} «{}»", path.display()), error.to_string())
}

/// Si la carpeta ya no está. Si lo que falta es la raíz entera es un error: puede ser un disco
/// sin conectar, con todo dentro.
fn is_gone(place: &Place, path: &Path) -> Result<bool> {
    if is_missing(place.root()) {
        let root = place.root().to_owned();
        return Err(Error::Root(root, "no existe".to_owned()));
    }
    Ok(place.has_shape(path) && is_missing(path))
}

/// Comprueba que nadie tiene abierto nada de `path`, ni está en ella. En Windows git borraría
/// lo demás, dejaría eso y se olvidaría de la carpeta.
///
/// Cambiarle el nombre por el mismo no hace nada, y Windows solo lo permite si no hay nada
/// abierto.
fn check_nothing_is_open(path: &Path) -> Result<()> {
    // Un antivirus abre los archivos un momento.
    for _ in 0..20 {
        if fs::rename(path, path).is_ok() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(50));
    }
    Err(Error::Open(path.to_owned()))
}
