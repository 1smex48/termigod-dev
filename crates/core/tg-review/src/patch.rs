//! Lo que cambia de una foto a otra, archivo a archivo.

use std::collections::BTreeSet;
use std::fmt;
use std::ops::Range;
use std::path::{Path, PathBuf};

use tg_git::{Difference, DifferenceKind, LeftOut, Patch};

use crate::{TreeId, parse};

#[cfg(test)]
mod tests;

/// Lo que cambia de un árbol a otro.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeSet {
    /// El de antes.
    pub from: TreeId,
    /// El de ahora, que suele ser la última foto.
    pub to: TreeId,
    /// Los archivos que cambian, en el orden de git.
    pub files: Vec<FileChange>,
    /// Lo que no ha entrado en [`to`](Self::to), con su motivo. **Hay que enseñarlo**: de un archivo
    /// que git ya tenía, en la foto está lo de antes, como si no hubiera cambiado.
    pub left_out: Vec<LeftOut>,
}

/// Un archivo que no es igual en un árbol que en otro.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    /// La ruta desde la raíz: la de ahora, o la que tenía si se ha borrado.
    pub path: PathBuf,
    /// Qué le ha pasado. Con un cambio de nombre lleva la ruta de antes.
    pub kind: DifferenceKind,
    /// Qué clase de archivo era, si el parche lo dice.
    pub mode_before: Option<FileMode>,
    /// Qué clase de archivo es, si el parche lo dice. No lo dice de uno que solo cambia de nombre.
    pub mode_after: Option<FileMode>,
    /// Lo que lleva dentro.
    pub content: Content,
}

/// Qué clase de archivo es para git.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileMode {
    /// Uno corriente.
    Regular,
    /// Uno que se puede ejecutar.
    Executable,
    /// Un enlace. Lo que lleva dentro es adónde.
    Link,
    /// Un submódulo. Lo que lleva dentro es una línea que dice en qué commit está; de lo que haya
    /// cambiado en su carpeta no se sabe nada.
    Submodule,
}

/// Qué ha cambiado dentro de un archivo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    /// Sus trozos, en orden. Ninguno es que dentro no ha cambiado nada: solo el nombre o los
    /// permisos, o que está vacío.
    Text(Vec<Hunk>),
    /// No es de texto, y no se dice qué ha cambiado.
    Binary,
    /// Pasa de [`tg_git::MAX_FILE`], y no se ha comparado.
    TooBig,
    /// No se ha pedido todavía ([`ChangeSet::list`]). Se sabe que el archivo cambia, y no en qué.
    Unread,
}

/// Un trozo de un archivo: las líneas que cambian, con las que las rodean.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    /// Qué líneas ocupaba, contando desde la 1. Si está vacío, lo nuevo va delante de esa.
    pub before: Range<u32>,
    /// Qué líneas ocupa. Si está vacío, lo quitado estaba delante de esa.
    pub after: Range<u32>,
    /// Sus líneas. En cada cambio, lo quitado va antes que lo nuevo.
    pub lines: Vec<Line>,
}

/// Una línea de un trozo.
#[derive(Clone, PartialEq, Eq)]
pub struct Line {
    /// De dónde es.
    pub kind: LineKind,
    /// Lo que pone, sin el salto final. Son bytes, y puede acabar en un retorno de carro.
    pub text: Vec<u8>,
    /// Si acaba en un salto de línea. Solo la última de un archivo puede no tenerlo.
    pub ends: bool,
}

/// No enseña lo que pone: es código de quien usa la app.
impl fmt::Debug for Line {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}({} bytes)", self.kind, self.text.len())
    }
}

/// De qué lado es una línea.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LineKind {
    /// Está igual en los dos.
    Same,
    /// Se ha quitado.
    Removed,
    /// Es nueva.
    Added,
}

/// Por qué no se entiende un parche. Su texto no lleva nada de lo que pone en él.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatchError {
    /// No tiene la forma que escribe git.
    Broken {
        /// En qué línea del parche, contando desde la 1.
        line: usize,
        /// Qué le pasa.
        why: &'static str,
    },
    /// Trae un archivo que no está en la lista, o al que le ha pasado otra cosa. Es lo que sale si
    /// de un cambio de nombre se pide solo una de las dos rutas.
    NotListed,
}

impl fmt::Display for PatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Broken { line, why } => {
                write!(f, "no se entiende el parche de git: {why} (línea {line})")
            }
            Self::NotListed => f.write_str("el parche no es de los archivos que se habían pedido"),
        }
    }
}

impl std::error::Error for PatchError {}

impl ChangeSet {
    /// Lo que dice un parche entero, y lo que se ha quedado fuera de la foto `to`.
    ///
    /// O se entiende todo o es un error: nunca sale con un archivo de menos.
    pub fn read(
        from: TreeId,
        to: TreeId,
        patch: &Patch,
        left_out: Vec<LeftOut>,
    ) -> Result<Self, PatchError> {
        Ok(Self {
            from,
            to,
            files: files(patch)?,
            left_out,
        })
    }

    /// Solo qué archivos cambian, sin lo de dentro. Es para cuando el parche entero no cabe: se
    /// parte de [`tg_git::Git::differences`] y se va [completando](Self::fill).
    pub fn list(from: TreeId, to: TreeId, files: &[Difference], left_out: Vec<LeftOut>) -> Self {
        let files = files.iter().map(|file| FileChange {
            path: file.path.clone(),
            kind: file.kind.clone(),
            mode_before: None,
            mode_after: None,
            content: Content::Unread,
        });
        Self {
            from,
            to,
            files: files.collect(),
            left_out,
        }
    }

    /// Pone lo de dentro de los archivos que trae `patch`, que es de los mismos dos árboles. Si
    /// falla no cambia nada.
    pub fn fill(&mut self, patch: &Patch) -> Result<(), PatchError> {
        let found = files(patch)?.into_iter().map(|file| {
            let is_same = |one: &FileChange| one.path == file.path && one.kind == file.kind;
            let place = self.files.iter().position(is_same);
            Ok((place.ok_or(PatchError::NotListed)?, file))
        });
        let found: Vec<_> = found.collect::<Result<_, _>>()?;
        for (place, file) in found {
            self.files[place] = file;
        }
        Ok(())
    }

    /// El archivo que tiene esa ruta en [`FileChange::path`].
    pub fn file(&self, path: &Path) -> Option<&FileChange> {
        self.files.iter().find(|file| file.path == path)
    }

    /// El archivo que tenía esa ruta en el árbol de antes.
    pub(crate) fn file_before(&self, path: &Path) -> Option<&FileChange> {
        let mut files = self.files.iter();
        files.find(|file| file.path_before() == Some(path))
    }

    /// Si no ha entrado en la foto, él o una carpeta en la que esté.
    pub(crate) fn is_left_out(&self, path: &Path) -> bool {
        self.left_out
            .iter()
            .any(|left| path.starts_with(&left.path))
    }
}

fn files(patch: &Patch) -> Result<Vec<FileChange>, PatchError> {
    let mut files = parse::files(&patch.bytes)?;
    let too_big: BTreeSet<_> = patch.too_big.iter().collect();
    for file in &mut files {
        if file.content == Content::Binary && too_big.contains(&file.path) {
            file.content = Content::TooBig;
        }
    }
    Ok(files)
}

impl FileChange {
    /// Dónde estaba, si no es nuevo.
    pub fn path_before(&self) -> Option<&Path> {
        match &self.kind {
            DifferenceKind::Added => None,
            DifferenceKind::Renamed { from } => Some(from),
            _ => Some(&self.path),
        }
    }

    /// Dónde está, si no se ha borrado.
    pub fn path_after(&self) -> Option<&Path> {
        (self.kind != DifferenceKind::Deleted).then_some(self.path.as_path())
    }

    /// Sus trozos. Ninguno, si no se han comparado.
    pub fn hunks(&self) -> &[Hunk] {
        match &self.content {
            Content::Text(hunks) => hunks,
            Content::Binary | Content::TooBig | Content::Unread => &[],
        }
    }

    /// La última línea que tiene en cada lado, si el parche las trae todas: en los nuevos, los
    /// borrados y los que pasan a ser de otra clase. Un 0 es que ahí no hay ninguna.
    pub(crate) fn last_lines(&self) -> Option<[u32; 2]> {
        use DifferenceKind::{Added, Deleted, Retyped};
        let Content::Text(hunks) = &self.content else {
            return None;
        };
        let ends = |hunk: &Hunk| [&hunk.before, &hunk.after].map(|lines| lines.end - 1);
        let is_whole = matches!(self.kind, Added | Deleted | Retyped);
        is_whole.then(|| hunks.last().map_or([0, 0], ends))
    }

    /// Cuántas líneas nuevas tiene.
    pub fn added(&self) -> usize {
        self.count(LineKind::Added)
    }

    /// Cuántas líneas se le han quitado.
    pub fn removed(&self) -> usize {
        self.count(LineKind::Removed)
    }

    fn count(&self, kind: LineKind) -> usize {
        let lines = self.hunks().iter().flat_map(|hunk| &hunk.lines);
        lines.filter(|line| line.kind == kind).count()
    }
}

/// Un cambio dentro de un trozo: lo quitado y lo que va en su sitio, sin nada igual entre medias.
pub(crate) struct Run<'a> {
    /// El número de la primera línea quitada, o de la que va detrás si no se ha quitado ninguna.
    before: u32,
    /// El número de la primera nueva, o de la que va detrás si no hay ninguna.
    after: u32,
    pub(crate) removed: Vec<&'a Line>,
    pub(crate) added: Vec<&'a Line>,
}

impl Run<'_> {
    /// Los números de las líneas quitadas.
    pub(crate) fn lines_before(&self) -> Range<u32> {
        self.before..self.before + self.removed.len() as u32
    }

    /// Los números de las nuevas.
    pub(crate) fn lines_after(&self) -> Range<u32> {
        self.after..self.after + self.added.len() as u32
    }

    /// La línea nueva que va en el sitio de la quitada `index`: la que ocupa el mismo puesto, que
    /// es como las pone el visor una al lado de la otra. `None` si se han quitado más de las que se
    /// han puesto.
    pub(crate) fn beside(&self, index: usize) -> Option<u32> {
        self.lines_after().nth(index)
    }
}

/// Una parte de un archivo, sin dejar nada entre una y otra.
pub(crate) enum Piece<'a> {
    /// Unas líneas que siguen igual.
    Same {
        /// Sus números de antes.
        before: Range<u32>,
        /// El que tiene ahora la primera.
        after: u32,
    },
    Changed(Run<'a>),
}

impl Piece<'_> {
    /// Los números que tenían sus líneas.
    pub(crate) fn lines_before(&self) -> Range<u32> {
        match self {
            Self::Same { before, .. } => before.clone(),
            Self::Changed(run) => run.lines_before(),
        }
    }
}

impl Hunk {
    /// Lo que sigue igual y lo que cambia, en orden.
    pub(crate) fn pieces(&self) -> Vec<Piece<'_>> {
        let (mut before, mut after) = (self.before.start, self.after.start);
        let is_same = |line: &Line| line.kind == LineKind::Same;
        let groups = self.lines.chunk_by(|a, b| is_same(a) == is_same(b));
        let pieces = groups.map(|group| {
            if is_same(&group[0]) {
                let count = group.len() as u32;
                let piece = Piece::Same {
                    before: before..before + count,
                    after,
                };
                (before, after) = (before + count, after + count);
                return piece;
            }
            let of = |kind| group.iter().filter(move |line| line.kind == kind);
            let run = Run {
                before,
                after,
                removed: of(LineKind::Removed).collect(),
                added: of(LineKind::Added).collect(),
            };
            (before, after) = (run.lines_before().end, run.lines_after().end);
            Piece::Changed(run)
        });
        pieces.collect()
    }

    /// Solo lo que cambia.
    pub(crate) fn runs(&self) -> impl Iterator<Item = Run<'_>> {
        self.pieces().into_iter().filter_map(|piece| match piece {
            Piece::Same { .. } => None,
            Piece::Changed(run) => Some(run),
        })
    }
}
