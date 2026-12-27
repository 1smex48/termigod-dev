//! Lo que solo está en la carpeta de un worktree, y se perdería al quitarla.
//!
//! Git dice una parte: los cambios, los archivos nuevos y lo que ignora. **De lo demás no avisa
//! nunca**, ni con `git status --ignored`, así que se busca aquí: lo que haya en un submódulo,
//! aunque no esté iniciado, los archivos que tiene orden de no mirar, otro repositorio metido en
//! una carpeta suya, lo que guarda fuera de la carpeta y un commit que no sea de ninguna rama.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{self, Metadata};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};

use tg_git::{ChangeKind, Private, SpecialKind, Worktree};

use crate::copy::Comparison;
use crate::place::is_missing;
use crate::remove::failed;
use crate::{Result, WorktreeId, Worktrees};

/// Algo que solo está en la carpeta de un worktree, y que se pierde al quitarla. Las rutas se
/// cuentan desde ella. Su texto es para una persona.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Loss {
    /// Un archivo con cambios sin guardar en un commit.
    Changed(PathBuf),
    /// Un archivo nuevo, o una carpeta, que git no conoce.
    New(PathBuf),
    /// Uno que git ignora y que no está igual en el repositorio. Puede ser algo que se vuelve a
    /// hacer solo, como `node_modules`, o un `.env` cambiado.
    Ignored(PathBuf),
    /// Uno que git tiene orden de no mirar (`assume-unchanged` o `skip-worktree`): puede haber
    /// cambiado, y no lo dice.
    Unwatched(PathBuf),
    /// Un submódulo con algo dentro, o uno que ya no está y cuyos commits siguen guardados.
    /// Con la carpeta se borra todo.
    Submodule(PathBuf),
    /// Una carpeta en la que alguien ha hecho otro repositorio, con todos sus commits.
    Repository(PathBuf),
    /// El commit en el que está, que no es de ninguna rama ni de ninguna etiqueta.
    Commit(String),
    /// Un commit en el que git ha apartado cambios sin guardar mientras hace algo, con
    /// `--autostash`. No lo nombra nadie más.
    Stash(String),
    /// Un `rebase` o un `git am` a medias: se pierde lo que le quedaba por hacer.
    Rebase,
}

impl Loss {
    fn path(&self) -> Option<&Path> {
        match self {
            Self::Changed(path)
            | Self::New(path)
            | Self::Ignored(path)
            | Self::Unwatched(path)
            | Self::Submodule(path)
            | Self::Repository(path) => Some(path),
            Self::Commit(_) | Self::Stash(_) | Self::Rebase => None,
        }
    }

    /// Si git, sin forzarlo, se negaría por esto.
    fn stops_git(&self) -> bool {
        matches!(self, Self::Changed(_) | Self::New(_) | Self::Submodule(_))
    }
}

impl fmt::Display for Loss {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Como los enseña git.
        let short = |id: &'_ str| id.get(..10).unwrap_or(id).to_owned();
        let (path, what) = match self {
            Self::Changed(path) => (path, "con cambios sin guardar"),
            Self::New(path) => (path, "que git no conoce"),
            Self::Ignored(path) => (path, "que git ignora"),
            Self::Unwatched(path) => (path, "que git tiene orden de no mirar"),
            Self::Submodule(path) => (path, "que es un submódulo, con lo que tenga y sus commits"),
            Self::Repository(path) => (path, "que es otro repositorio, con sus commits"),
            Self::Commit(id) => {
                return write!(f, "el commit {}, que no es de ninguna rama", short(id));
            }
            Self::Stash(id) => {
                let id = short(id);
                return write!(f, "el commit {id}, con cambios que git ha apartado");
            }
            Self::Rebase => return f.write_str("un `rebase` o un `git am` a medias"),
        };
        write!(f, "«{}», {what}", path.display())
    }
}

/// Lo que se perdería, y cómo estaba al mirarlo: con ella se confirma, en
/// [`RemoveMode::Discard`](crate::RemoveMode::Discard).
///
/// De cada archivo se apunta el tamaño y la fecha, y de una carpeta, los de todo lo que lleva
/// dentro. Si algo cambia después de enseñársela al usuario ya no vale, aunque la lista se lea
/// igual.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Losses(BTreeMap<Loss, u64>);

impl Losses {
    /// Cada cosa, en orden.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &Loss> {
        self.0.keys()
    }

    /// Si todo esto estaba ya en `seen`, y sigue igual.
    pub(crate) fn is_within(&self, seen: &Self) -> bool {
        let mut all = self.0.iter();
        all.all(|(loss, stamp)| seen.0.get(loss) == Some(stamp))
    }

    pub(crate) fn stop_git(&self) -> bool {
        self.iter().any(Loss::stops_git)
    }

    /// Añade `loss`, que está en `path`.
    fn add(&mut self, loss: Loss, path: &Path) -> Result<()> {
        let stamp = match fs::symlink_metadata(path) {
            Ok(data) => stamp(path, &data),
            // Un archivo que alguien ha borrado también es un cambio.
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(1),
            Err(error) => Err(error),
        };
        let stamp = stamp.map_err(|error| failed("mirar todo lo que hay en", path, &error))?;
        // Un submódulo está en dos sitios.
        let all = self.0.entry(loss).or_default();
        *all = all.wrapping_add(stamp);
        Ok(())
    }

    fn add_name(&mut self, loss: Loss) {
        self.0.insert(loss, 0);
    }
}

/// Para un [`WorktreeProvider`](crate::WorktreeProvider) de mentira. El de verdad no la acepta
/// para confirmar: no dice cómo estaba nada.
impl FromIterator<Loss> for Losses {
    fn from_iter<T: IntoIterator<Item = Loss>>(all: T) -> Self {
        Self(all.into_iter().map(|loss| (loss, 0)).collect())
    }
}

/// Una huella de lo que hay en `path`: los nombres, los tamaños y las fechas, sin abrir ningún
/// archivo ni pasar por un enlace.
fn stamp(path: &Path, data: &Metadata) -> io::Result<u64> {
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    if data.is_dir() {
        // El orden en que salen puede cambiar.
        let mut all: u64 = 0;
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            all = all.wrapping_add(stamp(&entry.path(), &entry.metadata()?)?);
        }
        all.hash(&mut hasher);
    } else {
        (data.len(), data.modified()?).hash(&mut hasher);
    }
    Ok(hasher.finish())
}

impl Worktrees {
    /// Todo lo que se perdería. Si algo no se puede mirar es un error.
    ///
    /// Con `is_half` ya se empezó a quitar: el archivo de git que falte lo borró él.
    pub(crate) fn losses(
        &self,
        id: &WorktreeId,
        entry: &Worktree,
        private: &Private,
        is_half: bool,
    ) -> Result<Losses> {
        let (git, path) = (&self.git, &id.path);
        let mut losses = Losses::default();
        let mut original = Comparison::new(&id.repo, path);
        for change in git.leftovers(path)? {
            let file = path.join(&change.path);
            let loss = match change.kind {
                ChangeKind::Tracked | ChangeKind::Conflicted if is_half && is_missing(&file) => {
                    continue;
                }
                ChangeKind::Tracked | ChangeKind::Conflicted => Loss::Changed(change.path),
                ChangeKind::Untracked => Loss::New(change.path),
                // Lo que se copió del repositorio al crearla sigue allí.
                ChangeKind::Ignored if original.is_same(&change.path) => continue,
                ChangeKind::Ignored => Loss::Ignored(change.path),
            };
            losses.add(loss, &file)?;
        }
        for special in git.specials(path)? {
            let file = path.join(&special.path);
            let loss = match special.kind {
                SpecialKind::Unwatched => Loss::Unwatched(special.path),
                // Sin iniciar es una carpeta vacía, y de lo que alguien ponga ahí git no dice nada.
                SpecialKind::Submodule => Loss::Submodule(special.path),
                SpecialKind::Link => continue,
            };
            let is_empty = is_empty(&file);
            if !is_empty.map_err(|error| failed("mirar", &file, &error))? {
                losses.add(loss, &file)?;
            }
        }
        if let Some(modules) = &private.modules {
            for name in &private.submodules {
                losses.add(Loss::Submodule(name.clone()), &modules.join(name))?;
            }
        }
        let listed = losses.iter().filter_map(Loss::path).collect();
        let hidden = Hidden::find(path, &listed)?;
        for folder in hidden.repositories {
            let data = path.join(&folder).join(".git");
            losses.add(Loss::Repository(folder), &data)?;
        }
        // En los demás sistemas git los ve.
        if cfg!(windows) && !hidden.links.is_empty() {
            let ours = self.own_links(path)?;
            for link in hidden.links.into_iter().filter(|link| !ours.contains(link)) {
                let file = path.join(&link);
                losses.add(Loss::New(link), &file)?;
            }
        }
        if let (None, Some(commit)) = (&entry.head.branch, &entry.head.commit)
            && !git.is_in_a_ref(&id.repo, commit)?
        {
            losses.add_name(Loss::Commit(commit.clone()));
        }
        for commit in &private.stashes {
            losses.add_name(Loss::Stash(commit.clone()));
        }
        if private.is_rebasing {
            losses.add_name(Loss::Rebase);
        }
        Ok(losses)
    }

    /// Los enlaces que hay que quitar antes de que git borre la carpeta, cuando ya se sabe que se
    /// pierde `losses`: todos, menos los que ha puesto git y siguen ahí.
    ///
    /// En Windows git no quita una unión, y según la versión podría borrar lo que hay al otro
    /// lado.
    pub(crate) fn foreign_links(&self, path: &Path, losses: &Losses) -> Result<Vec<PathBuf>> {
        let mut links = Hidden::find(path, &BTreeSet::new())?.links;
        if !links.is_empty() {
            let ours = self.own_links(path)?;
            let is_changed = |link: &Path| losses.0.contains_key(&Loss::Changed(link.to_owned()));
            links.retain(|link| !ours.contains(link) || is_changed(link));
        }
        Ok(links)
    }

    /// Los que git tiene por enlaces, sean lo que sean en el disco.
    fn own_links(&self, path: &Path) -> Result<BTreeSet<PathBuf>> {
        let specials = self.git.specials(path)?.into_iter();
        let links = specials.filter(|special| special.kind == SpecialKind::Link);
        Ok(links.map(|special| special.path).collect())
    }
}

/// Si en `path` no hay nada, o es una carpeta vacía.
fn is_empty(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(data) if data.is_dir() => Ok(fs::read_dir(path)?.next().is_none()),
        Ok(_) => Ok(false),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(error) => Err(error),
    }
}

/// Lo que hay en una carpeta de git y él no nombra.
#[derive(Default)]
struct Hidden {
    /// Los enlaces. En Windows una unión es para git una carpeta más: si alguien cambia una suya
    /// por una unión a otra igual, dice que no hay cambios.
    links: Vec<PathBuf>,
    /// Las carpetas que tienen dentro algo que se llama `.git`, menos la raíz.
    repositories: Vec<PathBuf>,
}

impl Hidden {
    /// Mira en `root`, sin pasar por un enlace ni entrar en lo que está en `skipped`.
    fn find(root: &Path, skipped: &BTreeSet<&Path>) -> Result<Self> {
        let mut found = Self::default();
        let look = found.look(root, Path::new(""), skipped);
        look.map_err(|error| failed("mirar todo lo que hay en", root, &error))?;
        Ok(found)
    }

    fn look(&mut self, root: &Path, inside: &Path, skipped: &BTreeSet<&Path>) -> io::Result<()> {
        for entry in fs::read_dir(root.join(inside))? {
            let entry = entry?;
            let (name, kind) = (entry.file_name(), entry.file_type()?);
            let path = inside.join(&name);
            if skipped.contains(path.as_path()) {
                continue;
            }
            // Git no distingue las mayúsculas si el disco no las distingue.
            if name.eq_ignore_ascii_case(".git") {
                if inside != Path::new("") {
                    self.repositories.push(inside.to_owned());
                }
            } else if kind.is_symlink() {
                self.links.push(path);
            } else if kind.is_dir() {
                self.look(root, &path, skipped)?;
            }
        }
        Ok(())
    }
}
