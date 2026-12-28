//! Con qué se compara una foto, y qué falta por guardar en un commit.

use std::collections::BTreeSet;
use std::path::PathBuf;

use tg_git::{Difference, DifferenceKind};

use crate::{ChangeSet, FileChange, Review, TreeId};

#[cfg(test)]
mod tests;

/// Qué cambios se enseñan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scope {
    /// Todo lo de la tarea, también lo que el agente haya guardado ya en commits.
    Task,
    /// Solo lo que no está en ningún commit.
    Unsaved,
    /// Lo de después de los últimos comentarios que se mandaron.
    SinceSent,
}

/// De dónde salió lo que se revisa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskStart {
    /// La sesión tiene su worktree, y este es el árbol del que salió: [`tg_git::Git::merge_base`].
    Known(TreeId),
    /// Tiene su worktree, y no se sabe de dónde salió su rama.
    Unknown,
    /// Trabaja en una carpeta compartida: lo que ya está en commits puede ser de cualquiera.
    Shared,
}

/// Con qué se puede comparar la foto de una sesión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comparisons {
    /// Las que hay. **La primera es la que se enseña de serie.**
    pub all: Vec<Comparison>,
    /// No se sabe de dónde salió la rama, y solo se puede ver lo que no está guardado. Hay que
    /// decirlo: si el agente ha hecho ya sus commits, puede no salir nada.
    pub is_start_unknown: bool,
}

/// Una de ellas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comparison {
    /// Qué enseña.
    pub scope: Scope,
    /// Desde qué árbol.
    pub from: TreeId,
}

impl Review {
    /// Con qué se puede comparar. `head` es el árbol del último commit: [`tg_git::Git::head_tree`].
    pub fn comparisons(&self, head: &TreeId, start: &TaskStart) -> Comparisons {
        let task = match start {
            TaskStart::Known(start) => Some((Scope::Task, start)),
            TaskStart::Unknown | TaskStart::Shared => None,
        };
        let unsaved = (Scope::Unsaved, head);
        let sent = self.last_sent().map(|photo| (Scope::SinceSent, photo));
        let all = task.into_iter().chain([unsaved]).chain(sent);
        let all = all.map(|(scope, from)| Comparison {
            scope,
            from: from.clone(),
        });
        Comparisons {
            all: all.collect(),
            is_start_unknown: *start == TaskStart::Unknown,
        }
    }
}

/// Lo que no está en ningún commit, visto desde una comparación.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Unsaved {
    /// Los archivos de la comparación que tienen algo sin guardar, por su [`FileChange::path`]. Los
    /// demás están ya enteros en un commit.
    pub files: BTreeSet<PathBuf>,
    /// Los que tienen algo sin guardar y no salen en la comparación: están como al principio de la
    /// tarea, pero no como en el último commit. **Hay que enseñarlos**, o no se sabría que falta
    /// guardarlos.
    pub others: Vec<PathBuf>,
}

impl ChangeSet {
    /// Cuáles de sus archivos no están guardados del todo. `unsaved` es lo que cambia del último
    /// commit a la misma foto: [`tg_git::Git::differences`].
    pub fn unsaved(&self, unsaved: &[Difference]) -> Unsaved {
        let mut found = Unsaved::default();
        for one in unsaved {
            let from = match &one.kind {
                DifferenceKind::Renamed { from } => Some(from),
                _ => None,
            };
            let has = |file: &&FileChange| {
                let paths = [Some(file.path.as_path()), file.path_before()];
                paths.contains(&Some(&one.path))
                    || from.is_some_and(|from| paths.contains(&Some(from)))
            };
            let mut files = self.files.iter().filter(has).peekable();
            if files.peek().is_none() {
                found.others.push(one.path.clone());
            }
            found.files.extend(files.map(|file| file.path.clone()));
        }
        found
    }
}
