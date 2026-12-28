//! El almacén de las fotos: la carpeta en la que va lo que tienen de nuevo.
//!
//! Por dentro es un repositorio de git sin archivos, `git/`, que tiene los objetos nuevos y lee
//! los demás en el de verdad. Así entre dos árboles se pregunta desde aquí: no cuentan ni la
//! configuración del repositorio ni sus atributos, y no se abre nada de su carpeta.
//!
//! **Lleva trozos del código de quien usa la app.** Dónde va lo decide quien llama. Las carpetas se
//! crean solo para su dueño, y de aquí no sale nada.

use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, SystemTime};

use crate::command::Settings;
use crate::run::{self, NEXT, Output};
use crate::{Error, ErrorKind, Git, Limits, MAX_FILE, Result, find, parse};

/// Dónde se guardan las fotos de una carpeta. Lo da [`Git::store`].
///
/// Crece con cada foto, y nadie lo limpia: cuando ya no hagan falta, se borra la carpeta entera.
#[derive(Clone)]
pub struct Store(Arc<Inside>);

struct Inside {
    /// La raíz de la carpeta de trabajo.
    root: PathBuf,
    folder: PathBuf,
    /// Los objetos del repositorio.
    objects: PathBuf,
    is_sha256: bool,
    /// El git que se eligió al abrirlo, y su `PATH`. Desde el almacén no se ve cuál es el
    /// repositorio, y el que trae él no se usa.
    program: PathBuf,
    path: OsString,
}

/// Lo que había en una carpeta en un momento, o en un commit. Es de un [`Store`], y solo se compara
/// con otro del mismo.
#[derive(Clone, PartialEq, Eq)]
pub struct Tree {
    id: String,
    store: Store,
}

impl Tree {
    /// Su identificador, para guardarlo. Con él y su almacén se vuelve a tener:
    /// [`Store::tree`].
    ///
    /// Es el mismo que tendría en el repositorio: el del commit que se hiciera con todo.
    pub fn id(&self) -> &str {
        &self.id
    }

    pub(crate) fn store(&self) -> &Store {
        &self.store
    }
}

impl fmt::Debug for Tree {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Tree").field(&self.id).finish()
    }
}

/// Solo dónde está: lo demás lleva el `PATH` de quien usa la app.
impl fmt::Debug for Store {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Store").field(&self.0.folder).finish()
    }
}

impl PartialEq for Store {
    fn eq(&self, other: &Self) -> bool {
        self.0.folder == other.0.folder && self.0.objects == other.0.objects
    }
}

impl Eq for Store {}

/// Dónde tiene cada cosa el repositorio de una carpeta.
pub(crate) struct Places {
    pub(crate) root: PathBuf,
    pub(crate) index: PathBuf,
    pub(crate) objects: PathBuf,
    is_sha256: bool,
}

impl Git {
    /// Prepara el almacén de las fotos de `dir` en `folder`, que se crea si no está, o abre el que
    /// ya haya. Es de la carpeta de trabajo entera, aunque `dir` sea una subcarpeta.
    ///
    /// `folder` tiene que ser una ruta completa de fuera del repositorio y de todas sus carpetas de
    /// trabajo, y **lo que se guarde ahí es código de quien usa la app**: elegir una que solo pueda
    /// leer él es de quien llama. Dentro se crea otra, `git`.
    ///
    /// **Cada carpeta de trabajo, la suya.** Que sea la de otra solo se nota, y es un error, si los
    /// identificadores son de otra clase. Si no, se juntan las fotos de las dos.
    pub fn store(&self, dir: &Path, folder: &Path) -> Result<Store> {
        let places = self.places(dir)?;
        let shown = folder.display();
        if !folder.is_absolute() {
            let message = format!("«{shown}» no es una ruta completa");
            return Err(Error::new(ErrorKind::Failed, message));
        }
        // Todavía puede no existir, ni ella ni las de encima.
        let real = folder
            .ancestors()
            .find_map(|path| fs::canonicalize(path).ok());
        let is_inside = |place: &Path| {
            let place = fs::canonicalize(place).ok()?;
            Some(real.as_ref()?.starts_with(place))
        };
        // En otra carpeta de trabajo del repositorio saldría como algo nuevo. Una que git da por
        // perdida ya no es suya.
        let others = self.worktrees(dir)?.into_iter();
        let mut others = others.filter(|other| other.prunable.is_none());
        // De la suya y del `.git`, si no se sabe es que sí.
        if is_inside(&places.root) != Some(false)
            || places.objects.parent().and_then(is_inside) != Some(false)
            || others.any(|other| is_inside(&other.path) == Some(true))
        {
            let message = format!("«{shown}» está dentro del repositorio, y ahí no se guarda nada");
            return Err(Error::new(ErrorKind::Failed, message));
        }
        let chosen = find::choose(&self.programs, &self.folders, dir)?;
        let store = Store(Arc::new(Inside {
            root: places.root,
            folder: folder.to_owned(),
            objects: places.objects,
            is_sha256: places.is_sha256,
            program: chosen.program.to_owned(),
            path: chosen.path,
        }));
        store.prepare()?;
        Ok(store)
    }

    /// Dónde está todo lo de `dir`. Es un error si sus archivos son, para git, los de otra
    /// carpeta: la foto llevaría lo que hubiera en ella.
    pub(crate) fn places(&self, dir: &Path) -> Result<Places> {
        const WHAT: [&[&str]; 4] = [
            &["--show-toplevel"],
            &["--git-path", "index"],
            &["--git-path", "objects"],
            &["--show-object-format"],
        ];
        let ask = |what: &[&str]| {
            let args = [&["rev-parse", "--path-format=absolute"], what].concat();
            self.ask(dir, &args)?.success(dir)
        };
        let all = ask(&WHAT.concat())?;
        let lines: Vec<_> = all.split_inclusive(|&byte| byte == b'\n').collect();
        // Con un salto de línea en una ruta salen de más, y hay que preguntarlas una a una.
        let [root, index, objects, format] = match <[&[u8]; 4]>::try_from(lines) {
            Ok(lines) => lines.map(<[u8]>::to_vec),
            Err(_) => {
                let [root, index, objects, format] = WHAT.map(ask);
                [root?, index?, objects?, format?]
            }
        };
        let root = parse::root(&root)?;
        // Donde está el `.git`, que es de donde la saca git si nadie le dice otra cosa.
        let real = fs::canonicalize(dir).ok();
        let has_git = |folder: &&Path| fs::symlink_metadata(folder.join(".git")).is_ok();
        let expected = real
            .as_deref()
            .and_then(|dir| dir.ancestors().find(has_git));
        if expected.is_none() || expected != fs::canonicalize(&root).ok().as_deref() {
            return Err(Error::misplaced(dir, &root));
        }
        Ok(Places {
            root,
            index: parse::root(&index)?,
            objects: parse::root(&objects)?,
            is_sha256: format.starts_with(b"sha256"),
        })
    }

    /// Pregunta algo desde el almacén, sin la configuración de nadie.
    pub(crate) fn ask_store(
        &self,
        store: &Store,
        args: &[impl AsRef<std::ffi::OsStr>],
        limits: Limits,
        input: Option<&[u8]>,
    ) -> Result<Output> {
        store.prepare()?;
        let inside = &*store.0;
        // Dentro de un archivo no puede haber nada, y nadie puede ponerlo.
        let nowhere = inside.program.join("ninguna");
        let settings = Settings::default()
            // Las rutas salen como son, y no con cada tilde en octal.
            .and("core.quotePath", "false")
            // De lo que pase de ahí no se saca qué cambia: sale como si no fuera de texto.
            .and("core.bigFileThreshold", MAX_FILE.to_string())
            .and("core.attributesFile", &nowhere)
            .and_env("GIT_ATTR_NOSYSTEM", "1")
            .and_env("GIT_CONFIG_NOSYSTEM", "1")
            .and_env("GIT_CONFIG_GLOBAL", &nowhere)
            .and_env("GIT_CONFIG_SYSTEM", &nowhere)
            .and_env(ALTERNATES, alternate(&inside.objects)?);
        let chosen = find::Chosen {
            program: &inside.program,
            path: inside.path.clone(),
        };
        let args: Vec<_> = std::iter::once("--git-dir=.".as_ref())
            .chain(args.iter().map(AsRef::as_ref))
            .collect();
        let input = input.map(run::input).transpose();
        let input = input.map_err(|error| store.failed(&error))?;
        let env = self.environment(&chosen, &settings);
        run::run(
            chosen.command(&args),
            env,
            &store.data(),
            limits,
            input,
            None,
        )
    }
}

/// La variable en la que se le dice a git dónde hay más objetos.
pub(crate) const ALTERNATES: &str = "GIT_ALTERNATE_OBJECT_DIRECTORIES";

/// Una ruta, como la quiere [`ALTERNATES`]: las separa por `;` en Windows y por `:` en los demás, y
/// si una empieza por comillas la lee como una cadena de C.
pub(crate) fn alternate(path: &Path) -> Result<OsString> {
    let mut quoted = vec![b'"'];
    for byte in parse::bytes(path) {
        quoted.extend(b"\"\\".contains(&byte).then_some(b'\\'));
        quoted.push(byte);
    }
    quoted.push(b'"');
    parse::os_string(&quoted).ok_or_else(|| Error::unexpected("sus carpetas"))
}

impl Store {
    /// El árbol que tenía ese identificador, que es [`Tree::id`]. Si ya no está en el almacén se
    /// sabe al usarlo, con [`ErrorKind::NoTree`].
    pub fn tree(&self, id: &str) -> Result<Tree> {
        let length = if self.0.is_sha256 { 64 } else { 40 };
        let is_digit = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
        if id.len() != length || !id.bytes().all(is_digit) {
            return Err(Error::no_tree());
        }
        Ok(Tree {
            id: id.to_owned(),
            store: self.clone(),
        })
    }

    /// El árbol de una carpeta vacía: comparado con él, todo es nuevo. Git lo conoce sin que esté
    /// en ningún sitio.
    pub fn empty_tree(&self) -> Tree {
        let id = if self.0.is_sha256 {
            "6ef19b41225c5369f1c104d45d8d85efa9b057b53b14b4b9b939dd74decc5321"
        } else {
            "4b825dc642cb6eb9a060e54bf8d69288fbee4904"
        };
        Tree {
            id: id.to_owned(),
            store: self.clone(),
        }
    }

    /// La raíz de la carpeta de la que son las fotos.
    pub fn root(&self) -> &Path {
        &self.0.root
    }

    /// El repositorio sin archivos.
    pub(crate) fn data(&self) -> PathBuf {
        self.0.folder.join("git")
    }

    pub(crate) fn objects(&self) -> PathBuf {
        self.data().join("objects")
    }

    /// Que haya todo lo que tiene que haber. Alguien puede haberlo borrado.
    pub(crate) fn prepare(&self) -> Result<()> {
        let data = self.data();
        let config = data.join("config");
        let is_sha256 = self.0.is_sha256;
        // Si se le cambiara, las fotos que tiene ya no se podrían leer.
        if fs::read(&config).is_ok_and(|now| now == config_text(!is_sha256).as_bytes()) {
            let folder = self.0.folder.display();
            let message = format!("en «{folder}» están las fotos de otro repositorio");
            return Err(Error::new(ErrorKind::Failed, message));
        }
        let prepare = || {
            create_private(&data.join("refs"))?;
            create_private(&data.join("objects").join("pack"))?;
            write_once(&config, config_text(is_sha256).as_bytes())?;
            write_once(&data.join("HEAD"), b"ref: refs/heads/main\n")
        };
        prepare().map_err(|error| self.failed(&error))
    }

    /// Que en él no se puede guardar.
    pub(crate) fn failed(&self, why: &dyn fmt::Display) -> Error {
        let folder = self.0.folder.display();
        let message = format!("no se pudo guardar la foto en «{folder}»: {why}");
        Error::new(ErrorKind::Failed, message)
    }
}

/// La configuración del repositorio sin archivos.
fn config_text(is_sha256: bool) -> &'static str {
    if is_sha256 {
        "[core]\n\trepositoryFormatVersion = 1\n\tbare = true\n\
         [extensions]\n\tobjectFormat = sha256\n"
    } else {
        "[core]\n\trepositoryFormatVersion = 0\n\tbare = true\n"
    }
}

/// Crea una carpeta, con las de encima que falten, para que no entre nadie más. En Windows hereda
/// los permisos de la que la contiene.
fn create_private(folder: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.recursive(true).create(folder)
}

/// Deja `text` en el archivo si no es lo que ya tiene. Aparece entero, porque otra foto puede
/// estar leyéndolo.
fn write_once(file: &Path, text: &[u8]) -> io::Result<()> {
    if fs::read(file).is_ok_and(|now| now == text) {
        return Ok(());
    }
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let temporary = file.with_extension(format!("tmp-{}-{number}", std::process::id()));
    fs::write(&temporary, text)?;
    let renamed = fs::rename(&temporary, file);
    if renamed.is_err() {
        let _ = fs::remove_file(&temporary);
        // La otra foto lo ha dejado antes, y lo tiene abierto.
        if fs::read(file).is_ok_and(|now| now == text) {
            return Ok(());
        }
    }
    renamed
}

/// Lo que hace falta mientras se saca una foto: la copia del índice, lo que tiene git de los
/// archivos que han cambiado, y lo que copie Git LFS. Se borra al soltarlo.
pub(crate) struct Work(PathBuf);

impl Work {
    pub(crate) fn new(store: &Store) -> io::Result<Self> {
        let data = store.data();
        remove_abandoned(&data);
        let work = loop {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let folder = data.join(format!("{WORK}{}-{number}", std::process::id()));
            if !folder.exists() {
                create_private(&folder)?;
                break Self(folder);
            }
        };
        create_private(&work.objects().join("pack"))?;
        Ok(work)
    }

    pub(crate) fn folder(&self) -> &Path {
        &self.0
    }

    pub(crate) fn index(&self) -> PathBuf {
        self.0.join("index")
    }

    pub(crate) fn objects(&self) -> PathBuf {
        self.0.join("objects")
    }

    /// Adónde copia Git LFS los archivos que limpia. No los lee nadie: en el árbol va el texto que
    /// dice cuáles son. Y si dos fotos a la vez lo compartieran, en Windows fallaría alguna.
    pub(crate) fn lfs(&self) -> PathBuf {
        self.0.join("lfs")
    }
}

/// Cómo empieza el nombre de su carpeta.
const WORK: &str = "tmp-";

impl Drop for Work {
    fn drop(&mut self) {
        // En Windows, un programa recién muerto o el antivirus pueden tener algo abierto.
        for _ in 0..10 {
            if fs::remove_dir_all(&self.0).is_ok() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Borra lo que quedó a medias: la carpeta de una foto, si murió la app, y lo que estuviera
/// escribiendo git, también si se le paró o venció su plazo. Eso puede ocupar tanto como un archivo
/// de la carpeta, y se llama `tmp_obj_…`, `tmp_pack_…` o, si es una carpeta, `tmp_objdir-…`.
///
/// Solo lo de hace más de un día: lo demás puede ser de otra foto que se está sacando ahora.
fn remove_abandoned(data: &Path) {
    const DAY: Duration = Duration::from_secs(24 * 3600);
    let list = |folder: PathBuf| fs::read_dir(folder).into_iter().flatten().flatten();
    let objects = data.join("objects");
    let folders = list(objects.clone()).map(|entry| entry.path());
    let all = list(data.to_owned()).chain(list(objects));
    for entry in all.chain(folders.flat_map(list)) {
        // Lo que está entero son letras de la `a` a la `f` y números, o empieza por `pack-`.
        if !entry.file_name().to_string_lossy().starts_with("tmp") {
            continue;
        }
        let date = entry.metadata().and_then(|data| data.modified()).ok();
        let age = date.and_then(|date| SystemTime::now().duration_since(date).ok());
        if age.is_some_and(|age| age > DAY) {
            let path = entry.path();
            // Si no se puede, ya se podrá la próxima vez.
            let _ = fs::remove_file(&path).or_else(|_| fs::remove_dir_all(&path));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn una_ruta_con_lo_que_las_separa_va_entre_comillas() {
        let quoted = |path: &str| alternate(Path::new(path)).unwrap().into_string().unwrap();
        assert_eq!(quoted("/a:b;c ñ"), "\"/a:b;c ñ\"");
        assert_eq!(quoted("/a\"b"), "\"/a\\\"b\"");
        let expected = if cfg!(windows) {
            "\"C:/a/b\""
        } else {
            "\"C:\\\\a\\\\b\""
        };
        assert_eq!(quoted(r"C:\a\b"), expected);
    }
}
