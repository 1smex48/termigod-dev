//! Lo que hay entre dos fotos, y desde dónde se compara una carpeta.
//!
//! Se pregunta desde el almacén, así que **la respuesta depende solo de los dos árboles**: ni la
//! configuración ni los atributos de nadie cambian el parche, y no se abre nada de la carpeta. Se
//! puede hacer mientras algo trabaja en ella.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::{Path, PathBuf};

use crate::run::{self, Output};
use crate::{Error, ErrorKind, Git, Limits, MAX_FILE, Result, Store, Tree, parse};

/// Qué se quiere ver en un parche.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiffOptions<'a> {
    /// Cuántas líneas iguales van alrededor de cada cambio. Con [`u32::MAX`] va el archivo
    /// entero.
    pub context: u32,
    /// De qué archivos, por su ruta desde la raíz. Ninguno es todos. Para ver un cambio de nombre
    /// hacen falta las dos rutas; con una sale como nuevo o como borrado.
    ///
    /// Van en la orden, y en Windows no caben más de 32.000 caracteres entre todas.
    pub paths: &'a [&'a Path],
}

impl Default for DiffOptions<'_> {
    /// Todos los archivos, con tres líneas alrededor.
    fn default() -> Self {
        Self {
            context: 3,
            paths: &[],
        }
    }
}

/// Lo que hay entre dos árboles.
#[derive(Clone, PartialEq, Eq)]
pub struct Patch {
    /// El parche, como lo escribe git: con `a/` y `b/`, los cambios de nombre y los
    /// identificadores enteros.
    ///
    /// **Son bytes porque un archivo puede llevar cualquiera**: ni las líneas ni las rutas tienen
    /// por qué ser UTF-8. Una ruta con comillas, barras invertidas o caracteres de control va entre
    /// comillas, escrita como una cadena de C.
    pub bytes: Vec<u8>,
    /// Los que pasan de [`MAX_FILE`], antes o después. En el parche salen como si no fueran de
    /// texto, y por eso se dice cuáles son.
    pub too_big: Vec<PathBuf>,
}

/// No enseña el parche: es código de quien usa la app.
impl fmt::Debug for Patch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Patch")
            .field("bytes", &self.bytes.len())
            .field("too_big", &self.too_big)
            .finish()
    }
}

/// Un archivo que no es igual en un árbol que en otro.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Difference {
    /// La ruta desde la raíz, la de después.
    pub path: PathBuf,
    /// Qué le pasa.
    pub kind: DifferenceKind,
}

/// Qué le pasa a un archivo de un árbol a otro.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DifferenceKind {
    /// Es nuevo.
    Added,
    /// Ya no está.
    Deleted,
    /// Ha cambiado lo que lleva dentro, o si se puede ejecutar.
    Modified,
    /// Es el que antes estaba en otro sitio, igual o parecido.
    Renamed {
        /// Dónde estaba.
        from: PathBuf,
    },
    /// Era un archivo y ahora es un enlace o un submódulo, o al revés.
    Retyped,
}

/// Lo más que se le pide a git, que hace la cuenta en 32 bits: con más, donde un `long` tenga 64
/// saldría negativo *(deducido)*.
const MAX_CONTEXT: u32 = 1_000_000_000;

impl Git {
    /// El parche que lleva de `from` a `to`. Si son iguales está vacío.
    ///
    /// Si pasa de [`Limits::output`] es un error, [`ErrorKind::TooMuchOutput`], y no un trozo:
    /// entonces se pide por archivos, y cuáles son lo dice [`differences`](Self::differences).
    pub fn diff(&self, from: &Tree, to: &Tree, options: &DiffOptions<'_>) -> Result<Patch> {
        // Una línea de un archivo lleva siempre algo delante, así que esta es de git.
        const BINARY: &[u8] = b"\nBinary files ";
        let context = format!("-U{}", options.context.min(MAX_CONTEXT));
        let args = [
            "--patch",
            "--full-index",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            &context,
        ];
        let bytes = self.compare(from, to, &args, options.paths, self.limits)?;
        let has_binary = bytes.windows(BINARY.len()).any(|part| part == BINARY);
        let too_big = if has_binary {
            self.too_big(from, to, options.paths)?
        } else {
            Vec::new()
        };
        Ok(Patch { bytes, too_big })
    }

    /// Qué archivos cambian de `from` a `to`, por orden de ruta.
    pub fn differences(&self, from: &Tree, to: &Tree) -> Result<Vec<Difference>> {
        let raw = self.raw(from, to, &[])?;
        let raw = parse::raw(&raw)?.into_iter();
        Ok(raw.map(|raw| raw.difference).collect())
    }

    /// Lo que llevaba dentro un archivo, por su ruta desde la raíz. `None` si no estaba, o si era
    /// una carpeta o un submódulo. De uno de Git LFS es el texto que dice cuál es, y de un enlace,
    /// adónde lleva.
    ///
    /// Si pasa de [`MAX_FILE`] es un error, [`ErrorKind::TooMuchOutput`].
    pub fn read(&self, tree: &Tree, path: &Path) -> Result<Option<Vec<u8>>> {
        /// Lo que pone git delante y detrás.
        const AROUND: u64 = 1024;
        let limits = Limits {
            output: MAX_FILE + AROUND,
            ..self.limits
        };
        let name = [tree.id().as_bytes(), b":", &parse::bytes(path), b"\0"].concat();
        let store = tree.store();
        let args = ["cat-file", "--batch", "-z"];
        let output = self.ask_store(store, &args, limits, Some(&name))?;
        if let Some((kind, inside)) = parse::object(&output.success(store.root())?) {
            if inside.len() as u64 > MAX_FILE {
                return Err(run::too_much(MAX_FILE));
            }
            return Ok((kind == b"blob").then(|| inside.to_vec()));
        }
        // Que no lo encuentre puede ser también que falte el árbol, o lo que llevaba el archivo.
        let args = ["ls-tree", "-z", tree.id(), "--"].map(OsStr::new);
        let pattern = literal(path)?;
        let args = [&args[..], &[&pattern]].concat();
        let entry = found(self.ask_store(store, &args, self.limits, None)?, store)?;
        if entry.starts_with(b"100") || entry.starts_with(b"120") {
            let path = path.display();
            let message = format!("al repositorio le falta lo que llevaba «{path}»");
            return Err(Error::new(ErrorKind::Failed, message));
        }
        Ok(None)
    }

    /// El árbol del último commit: lo que cambia de él a una foto es lo que no está guardado. Sin
    /// commits, el de una carpeta vacía.
    pub fn head_tree(&self, store: &Store) -> Result<Tree> {
        match self.commit(store.root(), "HEAD")? {
            Some(commit) => self.tree_of(store, &commit),
            None => Ok(store.empty_tree()),
        }
    }

    /// Desde dónde se compara todo lo de una tarea, también lo que ya esté en commits: el punto en
    /// el que su rama se separó de `branch`, la rama de la que salió, por su nombre entero. Si esa
    /// ya no está, el commit `start`, que es del que salió. Y sin ningún commit todavía, el de una
    /// carpeta vacía.
    ///
    /// `None` es que no se sabe, porque no hay ni una cosa ni la otra. **Hay que decirlo**:
    /// comparando solo con el último commit, lo que ya esté guardado no saldría.
    pub fn merge_base(
        &self,
        store: &Store,
        branch: Option<&str>,
        start: Option<&str>,
    ) -> Result<Option<Tree>> {
        let dir = store.root();
        let branch = branch.map(full_name).transpose()?;
        let start = start.map(|id| parse::commit(id.as_bytes())).transpose()?;
        let Some(head) = self.commit(dir, "HEAD")? else {
            return Ok(Some(store.empty_tree()));
        };
        let branch = branch.map(|name| self.commit(dir, name)).transpose()?;
        if let Some(branch) = branch.flatten() {
            // Contesta 1 si no tienen nada en común.
            let output = self.ask(dir, &["merge-base", &branch, &head])?;
            if let Some(base) = output.success_or_nothing(dir)? {
                return self.tree_of(store, &parse::commit(&base)?).map(Some);
            }
        }
        let start = start.map(|id| self.commit(dir, &format!("{id}^{{commit}}")));
        let start = start.transpose()?.flatten();
        start.map(|start| self.tree_of(store, &start)).transpose()
    }

    fn tree_of(&self, store: &Store, commit: &str) -> Result<Tree> {
        let tree = self.commit(store.root(), &format!("{commit}^{{tree}}"))?;
        store.tree(&tree.ok_or_else(|| Error::unexpected("un commit"))?)
    }

    fn raw(&self, from: &Tree, to: &Tree, paths: &[&Path]) -> Result<Vec<u8>> {
        let args = ["--raw", "-z", "--no-abbrev"];
        self.compare(from, to, &args, paths, self.list_limits())
    }

    fn compare(
        &self,
        from: &Tree,
        to: &Tree,
        args: &[&str],
        paths: &[&Path],
        limits: Limits,
    ) -> Result<Vec<u8>> {
        let store = from.store();
        if store != to.store() {
            let message = "son fotos de almacenes distintos, y no se pueden comparar";
            return Err(Error::new(ErrorKind::Failed, message));
        }
        let mut all = ["diff-tree", "-r", "-M"].map(OsString::from).to_vec();
        all.extend(args.iter().map(OsString::from));
        all.extend([from.id(), to.id(), "--"].map(OsString::from));
        for path in paths {
            all.push(literal(path)?);
        }
        found(self.ask_store(store, &all, limits, None)?, store)
    }

    /// Los que pasan de [`MAX_FILE`] en alguno de los dos árboles.
    fn too_big(&self, from: &Tree, to: &Tree, paths: &[&Path]) -> Result<Vec<PathBuf>> {
        let raw = self.raw(from, to, paths)?;
        let files = parse::raw(&raw)?.into_iter();
        let files: Vec<_> = files.filter(|raw| !raw.is_submodule).collect();
        let mut asked = Vec::new();
        for id in files.iter().flat_map(|raw| raw.ids) {
            asked.extend([id, b"\n"].concat());
        }
        let args = ["cat-file", "--batch-check=%(objectsize)"];
        let output = self.ask_store(from.store(), &args, self.list_limits(), Some(&asked))?;
        let sizes = output.success(from.store().root())?;
        let sizes = String::from_utf8_lossy(&sizes);
        // Del identificador todo ceros, que es que no lo hay, contesta que no está.
        let sizes: Vec<u64> = sizes
            .lines()
            .map(|line| line.parse().unwrap_or(0))
            .collect();
        let files = files.into_iter().zip(sizes.chunks(2));
        let files = files.filter(|(_, sizes)| sizes.iter().any(|&size| size > MAX_FILE));
        Ok(files.map(|(raw, _)| raw.difference.path).collect())
    }
}

/// Lo que contesta, si están los árboles por los que se le ha preguntado.
fn found(output: Output, store: &Store) -> Result<Vec<u8>> {
    let said = String::from_utf8_lossy(output.errors());
    let is_missing = said.contains("bad object ") || said.contains("not a tree object");
    if is_missing && output.code() != Some(0) {
        return Err(Error::no_tree());
    }
    output.success(store.root())
}

/// Esa ruta y nada más, aunque lleve algo que para git sea un patrón.
fn literal(path: &Path) -> Result<OsString> {
    let pattern = [&b":(literal)"[..], &parse::bytes(path)].concat();
    parse::os_string(&pattern).ok_or_else(|| Error::unexpected("una ruta"))
}

/// El nombre, si es el entero de una rama. Uno corto, o `--all`, podría ser otra cosa.
pub(crate) fn full_name(name: &str) -> Result<&str> {
    if name.starts_with("refs/") {
        return Ok(name);
    }
    let message = format!("«{name}» no es el nombre entero de una rama");
    Err(Error::new(ErrorKind::Failed, message))
}
