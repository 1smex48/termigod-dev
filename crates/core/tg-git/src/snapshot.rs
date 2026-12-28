//! La foto de una carpeta: todo lo que hay en ella, guardado como un árbol de git, sin que el
//! repositorio se entere.
//!
//! Es lo que haría `git add -A` y `git write-tree`, pero con una copia del índice y mandando lo
//! nuevo al almacén ([`Store`]). El árbol es el mismo que tendría el commit. Hecho sin más, **deja
//! el repositorio con otras fechas y, a veces, la foto mal**. Lo que hay que saber, probado con git
//! 2.55.0:
//!
//! - **Git le cambia la fecha a un objeto que ya tiene** en lugar de guardarlo otra vez, aunque sea
//!   de otra carpeta: al archivo suelto, o al paquete entero. Así que quien guarda no ve los
//!   objetos del repositorio (los lee del almacén y de [`Work`]).
//! - **Pero necesita algunos.** Con `core.autocrlf` o `text=auto` mira si el archivo que tenía llevaba
//!   saltos de Windows, y si no lo encuentra no se queja: lo guarda convertido, y sale cambiado
//!   entero. Por eso se le copia antes lo que tiene de cada archivo que ha cambiado, los
//!   `.gitignore` que no estén en la carpeta, que los lee de ahí, y todos los `.gitattributes`: usa
//!   los guardados si no puede abrir los de la carpeta, y si tampoco los encuentra no lo dice.
//! - **`git add` vuelve a guardar los archivos dudosos**, los que tienen la fecha del índice o una
//!   posterior, aunque no hayan cambiado. Un `git status` antes los resuelve, y dice también qué hay
//!   que mirar. La copia del índice lleva la fecha del de verdad, o un cambio hecho en ese mismo
//!   segundo no se vería.
//! - **Con el índice partido** (`core.splitIndex`), solo leerlo le cambia la fecha a la parte común; y
//!   con el índice disperso (`index.sparse`), si faltan los árboles se come carpetas y acaba bien.
//!   La copia se hace entera antes de nada.
//! - **`git write-tree` hace otra vez los árboles que no encuentra.** Los del último commit se copian
//!   al almacén la primera vez, todos juntos: escribir dos mil archivos sueltos tarda segundos.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::{Duration, SystemTime};

use crate::command::Settings;
use crate::parse::{Dirty, DirtyFile, Entry};
use crate::run::{self, Output};
use crate::store::{ALTERNATES, Places, Work, alternate};
use crate::{Error, ErrorKind, Git, Limits, Result, Store, Tree, parse};

/// Lo más que puede ocupar un archivo, en bytes: 20 MiB. Uno mayor no entra en una foto, y si ya
/// estaba en un commit no se saca qué ha cambiado.
pub const MAX_FILE: u64 = 20 * 1024 * 1024;

/// Una foto, y lo que hay que decir de ella.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// Lo que hay en la carpeta.
    pub tree: Tree,
    /// Lo que no ha entrado, por orden. **Hay que enseñarlo**: de un archivo que git ya tenía, en
    /// el árbol está lo de antes, como si no hubiera cambiado; uno nuevo no está; y de una carpeta,
    /// las dos cosas con todo lo que lleve dentro.
    pub left_out: Vec<LeftOut>,
    /// Los submódulos. De cada uno está en qué commit va, si no sale en
    /// [`left_out`](Self::left_out), y nada de lo que haya cambiado dentro.
    pub submodules: Vec<PathBuf>,
}

/// Algo que no ha entrado en una foto.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftOut {
    /// La ruta desde la raíz.
    pub path: PathBuf,
    /// Por qué.
    pub reason: LeftOutReason,
}

/// Por qué algo no ha entrado en una foto.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum LeftOutReason {
    /// Es una carpeta con su propio repositorio, y no un submódulo. Git metería un enlace a su
    /// commit, y nada de lo que hay dentro.
    Repository,
    /// Pasa de [`MAX_FILE`]. Lleva lo que ocupa en la carpeta, en bytes, también si es de Git LFS.
    TooBig(u64),
    /// Git no ha podido con él: otro programa lo tiene abierto, no hay permiso, se llama de una
    /// forma que Windows no admite, como `nul`, o cambió mientras se sacaba la foto.
    Unreadable,
    /// Pasa por un filtro que pone el repositorio, como el de `git-crypt`, que no se ejecuta: sin
    /// él, lo que hay en la carpeta no se puede comparar. Lleva el nombre del filtro.
    Filtered(String),
    /// Git tiene orden de no mirarlo, con `assume-unchanged` o `skip-worktree`, y puede no haber
    /// cambiado. O es un submódulo que sí, y la orden es `ignore = all`, que suele estar en
    /// `.gitmodules`.
    Unwatched,
}

/// Cuántas veces se aparta un archivo que hace fallar a `git add` y se vuelve a intentar. Si son
/// más, lo que pasa es otra cosa.
const MAX_CULPRITS: usize = 10;

/// `git status`, con cada archivo nuevo y no solo su carpeta.
const STATUS: [&str; 8] = [
    "status",
    "--porcelain=v2",
    "-z",
    "--branch",
    "--no-ahead-behind",
    "--untracked-files=all",
    "--ignore-submodules=dirty",
    "--no-renames",
];

/// Los atributos de una carpeta.
const ATTRIBUTES: &[u8] = b".gitattributes";

/// Lo demás que se lee del índice cuando no está en la carpeta.
const READ_FROM_INDEX: [&[u8]; 2] = [b".gitignore", b".lfsconfig"];

impl Git {
    /// Saca una foto de la carpeta de `store`: lo que git ya tiene, cambiado o no, y lo nuevo que no
    /// ignora. **No toca el repositorio**, ni la fecha de nada suyo, ni ejecuta nada que traiga.
    ///
    /// Pasa lo mismo si otro git tiene bloqueado el índice, si hay una fusión a medias o si se
    /// sacan dos a la vez.
    ///
    /// **Abre los archivos de la carpeta**, como [`changes`](Self::changes): no se hace mientras un
    /// programa esté trabajando en ella. Si algo cambia mientras tanto, cada archivo va como estaba
    /// cuando git lo leyó.
    ///
    /// Lo nuevo se copia al almacén, así que puede tardar: guardar tiene el plazo de
    /// [`Limits::writing`], y se puede parar con `stop`, que da [`ErrorKind::Stopped`]. Si se
    /// para o falla no hay foto, y lo que ya se hubiera copiado se aprovecha en la siguiente. El
    /// archivo que estuviera a medias se queda ahí, y lo borra la primera foto de pasado un día.
    pub fn snapshot(&self, store: &Store, stop: &AtomicBool) -> Result<Snapshot> {
        store.prepare()?;
        let places = self.places(store.root())?;
        let (mut settings, programs) = self.without_programs(&places.root)?;
        let attributes = match programs.attributes {
            Some(name) => self.attributes_tree(&places.root, &name)?,
            None => None,
        };
        if let Some(tree) = &attributes {
            settings = settings.and("attr.tree", tree);
        }
        let work = Work::new(store).map_err(|error| store.failed(&error))?;
        let settings = settings
            // Lo que copia Git LFS, a su sitio y no a `.git/lfs`.
            .and("lfs.storage", work.lfs())
            // Solo sirve para avisar, o para negarse a guardar. No cambia lo que se guarda.
            .and("core.safecrlf", "false")
            .and("core.sharedRepository", "false")
            // La parte común de un índice partido la deja siempre en el repositorio.
            .and("core.splitIndex", "false")
            .and("index.sparse", "false")
            .and_env("GIT_INDEX_FILE", work.index());
        let photo = Photo {
            git: self,
            store,
            places,
            work,
            settings,
            filters: programs.of_repository,
            attributes,
            stop,
        };
        photo.take()
    }

    /// El árbol del que salen los atributos con `attr.tree = name`. Si no está, git no hace caso.
    fn attributes_tree(&self, dir: &Path, name: &str) -> Result<Option<String>> {
        // En dos veces: detrás de `HEAD:carpeta` no se puede pedir que sea un árbol.
        match self.commit(dir, name)? {
            Some(id) => self.commit(dir, &format!("{id}^{{tree}}")),
            None => Ok(None),
        }
    }

    /// Los filtros que pone el repositorio de `dir`, por su nombre. No se ejecutan, así que de los
    /// archivos que pasen por ellos no se sabe qué ha cambiado, y guardarlos en un commit sin
    /// ellos los estropearía.
    ///
    /// Si el repositorio le dice a Git LFS que ejecute algo suyo, están también los del usuario.
    pub fn own_filters(&self, dir: &Path) -> Result<Vec<String>> {
        let names = self.unsafe_programs(dir)?.of_repository.into_iter();
        Ok(names
            .map(|name| name.to_string_lossy().into_owned())
            .collect())
    }
}

/// Una foto mientras se saca.
struct Photo<'a> {
    git: &'a Git,
    store: &'a Store,
    places: Places,
    work: Work,
    settings: Settings,
    /// Los filtros que no se ejecutan.
    filters: BTreeSet<OsString>,
    /// El árbol del que salen los atributos, si no es de la carpeta.
    attributes: Option<String>,
    stop: &'a AtomicBool,
}

/// Lo que se va apartando.
#[derive(Default)]
struct Aside {
    /// Las rutas como las escribe git, para decirle que no las mire.
    patterns: Vec<u8>,
    all: BTreeMap<PathBuf, LeftOutReason>,
}

impl Aside {
    fn push(&mut self, path: &[u8], reason: LeftOutReason) {
        self.patterns.extend(without(path));
        self.all.insert(parse::path(path), reason);
    }

    /// Si está apartado, él o una carpeta en la que esté.
    fn contains(&self, path: &[u8]) -> bool {
        let path = parse::path(path);
        path.ancestors().any(|path| self.all.contains_key(path))
    }
}

/// Lo que le dice a `git add` que no mire esa ruta, ni lo que tenga dentro.
fn without(path: &[u8]) -> Vec<u8> {
    [b":(top,exclude,literal)", path, b"\0"].concat()
}

impl Photo<'_> {
    fn take(&self) -> Result<Snapshot> {
        self.copy_index()?;
        let before = self.date_of_index()?;
        let status = self.status()?;
        if self.date_of_index()? != before {
            // Git lo ha escrito otra vez, y con eso ha resuelto los dudosos: los iguales están
            // comparados, y de los otros ha apuntado que no lo son. Con una fecha lejana no vuelve
            // a dudar de ninguno. Esta, de 2038, la admiten todos los discos.
            let far = SystemTime::UNIX_EPOCH + Duration::from_secs(i32::MAX as u64);
            let tomorrow = SystemTime::now() + Duration::from_secs(24 * 3600);
            self.set_date(far.max(tomorrow))?;
        }
        let list = ["ls-files", "-z", "-v", "--stage"];
        let index = self.ask(&list, self.git.list_limits(), None)?;
        let index = index.success(self.dir())?;
        let index = parse::entries(&index)?;
        let dirty = parse::dirty(status.answer())?;

        let mut aside = self.unwatched(&index);
        let mut skipped = self.skipped(&status)?;
        // Una carpeta, antes que lo que tenga dentro.
        skipped.sort_unstable();
        for path in skipped {
            if !aside.contains(path) {
                aside.push(path, LeftOutReason::Unreadable);
            }
        }
        for file in &dirty.files {
            if let Some(reason) = self.why_not(file).filter(|_| !aside.contains(file.path)) {
                aside.push(file.name(), reason);
            }
        }
        self.leave_filtered(&dirty, &mut aside)?;

        self.copy_trees(&dirty)?;
        if dirty.files.iter().any(|file| !aside.contains(file.path)) {
            self.copy_kept(&dirty, &index, &aside)?;
            self.add(&dirty, &index, &mut aside)?;
        }
        self.resolve(&dirty, &aside)?;
        let tree = self.store_only(&["write-tree", "--missing-ok"], None)?;
        let tree = parse::commit(&tree.success(self.dir())?)?;

        let left_out = aside.all.into_iter();
        let left_out = left_out.map(|(path, reason)| LeftOut { path, reason });
        let submodules = index.iter().filter(|entry| entry.is_submodule());
        let mut submodules: Vec<_> = submodules.map(|entry| parse::path(entry.path)).collect();
        submodules.dedup();
        Ok(Snapshot {
            tree: self.store.tree(&tree)?,
            left_out: left_out.collect(),
            submodules,
        })
    }

    fn dir(&self) -> &Path {
        &self.places.root
    }

    /// Le pide algo a git en la carpeta, con la copia del índice y sin nada que escribir.
    fn ask(&self, args: &[&str], limits: Limits, input: Option<&[u8]>) -> Result<Output> {
        self.launch(args, &self.settings, limits, input)
    }

    /// Lo mismo, viendo solo los objetos del almacén y los que se le hayan copiado aparte: lo que
    /// escribe va al almacén, y a los del repositorio no los puede tocar.
    ///
    /// En Windows no se puede guardar un objeto mientras otra foto guarda el mismo, así que se
    /// intenta otra vez: entonces ya está.
    fn store_only(&self, args: &[&str], input: Option<&[u8]>) -> Result<Output> {
        const ATTEMPTS: u32 = 10;
        let settings = self.settings.clone();
        let settings = settings
            .and_env("GIT_OBJECT_DIRECTORY", self.store.objects())
            .and_env(ALTERNATES, alternate(&self.work.objects())?);
        let mut attempts = 0;
        loop {
            let output = self.launch(args, &settings, self.writing(), input)?;
            let is_bad = output.code() != Some(0);
            let why = why_not_saved(output.errors(), self.work.folder()).filter(|_| is_bad);
            let Some(why) = why else { return Ok(output) };
            attempts += 1;
            if attempts == ATTEMPTS {
                return Err(self.store.failed(&why));
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Copia objetos del repositorio a la carpeta de objetos `to`, en un paquete. `ids` son sus
    /// identificadores, uno por línea.
    fn copy_objects(&self, ids: &[u8], to: &Path) -> Result<()> {
        let settings = self.settings.clone();
        let settings = settings
            .and_env("GIT_OBJECT_DIRECTORY", to)
            .and_env(ALTERNATES, alternate(&self.places.objects)?);
        let name = to.join("pack").join("pack");
        // Sin buscar parecidos entre ellos, que tarda más de lo que ahorra.
        let args = ["pack-objects", "-q", "--window=0"].map(OsStr::new);
        let args = [&args[..], &[name.as_os_str()]].concat();
        let output = self.launch(&args, &settings, self.writing(), Some(ids))?;
        output.success(self.dir()).map(drop)
    }

    fn launch(
        &self,
        args: &[impl AsRef<OsStr>],
        settings: &Settings,
        limits: Limits,
        input: Option<&[u8]>,
    ) -> Result<Output> {
        let input = input.map(run::input).transpose();
        let input = input.map_err(|error| self.store.failed(&error))?;
        let stop = Some(self.stop);
        self.git
            .launch_until(self.dir(), args, settings, limits, input, stop)
    }

    fn writing(&self) -> Limits {
        Limits {
            time: self.git.limits.writing,
            ..self.git.limits
        }
    }

    /// Copia el índice, entero y con su fecha.
    fn copy_index(&self) -> Result<()> {
        let failed = |error: io::Error| {
            let message = format!("no se pudo leer el índice del repositorio: {error}");
            Error::new(ErrorKind::Failed, message)
        };
        let mut bytes = Vec::new();
        let date = match fs::File::open(&self.places.index) {
            // Todavía no se ha preparado nada.
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(failed(error)),
            // Las dos cosas del mismo archivo: git no lo cambia, pone otro en su sitio.
            Ok(mut file) => {
                file.read_to_end(&mut bytes).map_err(failed)?;
                file.metadata().and_then(|data| data.modified())
            }
        };
        let date = date.map_err(failed)?;
        let written = fs::write(self.work.index(), &bytes);
        written.map_err(|error| self.store.failed(&error))?;
        // Puede ser que solo salga en un nombre: entonces se hace de más, y no pasa nada.
        let has = |mark: &[u8]| bytes.windows(mark.len()).any(|part| part == mark);
        if has(b"link") && self.copy_shared_index().map_err(failed)? {
            // Desde aquí, para que lo busque aquí y no le cambie la fecha al de verdad.
            let folder = self.work.folder().as_os_str();
            let args = ["--git-dir", "update-index", "--no-split-index"].map(OsStr::new);
            let args = [args[0], folder, args[1], args[2]];
            let output = self.launch(&args, &self.settings, self.git.limits, None)?;
            output.success(self.dir())?;
        }
        if has(b"sdir") {
            self.expand_index()?;
        }
        // Lo último, porque git la acaba de escribir: con ella sabe de cuáles tiene que dudar.
        self.set_date(date)
    }

    /// Pone en la copia del índice todos los archivos de las carpetas que lleve en una sola línea.
    /// Al hacerlo, git le cambia la fecha a sus árboles, así que trabaja con una copia de ellos.
    fn expand_index(&self) -> Result<()> {
        let settings = self.settings.clone();
        let settings = settings
            .and("index.sparse", "true")
            // Que no mire si hay algo de eso en la carpeta: lo desplegaría él antes de contestar.
            .and("sparse.expectFilesOutsideOfPatterns", "true");
        let args = ["ls-files", "-z", "-v", "--stage", "--sparse"];
        let output = self.launch(&args, &settings, self.git.list_limits(), None)?;
        let output = output.success(self.dir())?;
        let folders = parse::entries(&output)?.into_iter();
        let folders: Vec<_> = folders
            .filter(Entry::is_folder)
            .map(|entry| entry.id)
            .collect();
        if folders.is_empty() {
            return Ok(());
        }
        let trees = self.trees_in(&folders.join(&b'\n'))?;
        self.copy_objects(&trees, &self.work.objects())?;
        let output = self.store_only(&["update-index", "--force-write-index"], None)?;
        output.success(self.dir()).map(drop)
    }

    /// Los árboles que hay dentro de esos, y ellos, uno por línea.
    fn trees_in(&self, trees: &[u8]) -> Result<Vec<u8>> {
        let args = [
            "rev-list",
            "--objects",
            "--no-object-names",
            "--filter=blob:none",
            "--stdin",
        ];
        let output = self.ask(&args, self.git.list_limits(), Some(trees))?;
        output.success(self.dir())
    }

    /// Copia la parte común de un índice partido, y deja su carpeta como la de un repositorio. Dice
    /// si había alguna.
    fn copy_shared_index(&self) -> io::Result<bool> {
        let mut is_any = false;
        let folder = self.places.index.parent();
        for entry in folder.map(fs::read_dir).into_iter().flatten().flatten() {
            let name = entry?.file_name();
            if name.to_string_lossy().starts_with("sharedindex.") {
                let bytes = fs::read(self.places.index.with_file_name(&name))?;
                fs::write(self.work.folder().join(name), bytes)?;
                is_any = true;
            }
        }
        if is_any {
            fs::create_dir(self.work.folder().join("refs"))?;
            for name in ["HEAD", "config"] {
                fs::copy(self.store.data().join(name), self.work.folder().join(name))?;
            }
        }
        Ok(is_any)
    }

    /// La fecha de la copia del índice, si hay.
    fn date_of_index(&self) -> Result<Option<SystemTime>> {
        match fs::metadata(self.work.index()).and_then(|data| data.modified()) {
            Ok(date) => Ok(Some(date)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(self.store.failed(&error)),
        }
    }

    fn set_date(&self, date: SystemTime) -> Result<()> {
        let file = fs::File::options().write(true).open(self.work.index());
        file.and_then(|file| file.set_modified(date))
            .map_err(|error| self.store.failed(&error))
    }

    /// Qué hay en la carpeta que no esté igual en el índice. Resuelve de paso los dudosos, y para
    /// apuntarlo en la copia tiene que poder bloquearla.
    fn status(&self) -> Result<Output> {
        let settings = self.settings.clone().and_env("GIT_OPTIONAL_LOCKS", "1");
        let output = self.launch(&STATUS, &settings, self.git.list_limits(), None)?;
        if output.code() == Some(0) {
            return Ok(output);
        }
        output
            .success(self.dir())
            .and(Err(Error::unexpected("los cambios")))
    }

    /// Lo que git tiene orden de no mirar, también si es un submódulo. Uno que ni está en la
    /// carpeta, porque alguien ha pedido que no esté, no tiene nada que decir.
    fn unwatched(&self, index: &[Entry<'_>]) -> Aside {
        let mut aside = Aside::default();
        for entry in index.iter().filter(|entry| entry.is_unwatched()) {
            let is_there = || self.metadata(entry.path).is_ok();
            if !entry.is_sparse() || is_there() {
                aside.push(entry.path, LeftOutReason::Unwatched);
            }
        }
        aside
    }

    fn metadata(&self, path: &[u8]) -> io::Result<fs::Metadata> {
        fs::symlink_metadata(self.dir().join(parse::path(path)))
    }

    /// Lo que dice git que no ha podido mirar: carpetas, y archivos que ya tenía.
    fn skipped<'a>(&self, status: &'a Output) -> Result<Vec<&'a [u8]>> {
        let paths = Error::skipped(status.errors()).unwrap_or_default();
        // Por ahí hablan también los filtros del usuario, y un nombre puede llevar un salto de
        // línea. Si no es algo que esté en la carpeta, no se sabe qué se ha dejado.
        let is_there = |path: &&[u8]| {
            let data = self.metadata(path);
            !path.is_empty() && data.map_or_else(|error| !is_missing(&error), |_| true)
        };
        match Error::incomplete(status.errors()) {
            Some(error) if paths.is_empty() || !paths.iter().all(is_there) => Err(error),
            _ => Ok(paths),
        }
    }

    /// Por qué no puede entrar, por lo que se ve sin abrirlo.
    fn why_not(&self, file: &DirtyFile<'_>) -> Option<LeftOutReason> {
        if file.is_repository {
            return Some(LeftOutReason::Repository);
        }
        match self.metadata(file.path) {
            Ok(data) if data.is_file() && data.len() > MAX_FILE => {
                Some(LeftOutReason::TooBig(data.len()))
            }
            // Uno borrado también es un cambio.
            Err(error) if !is_missing(&error) => Some(LeftOutReason::Unreadable),
            _ => None,
        }
    }

    /// Aparta los que pasan por un filtro de los que no se ejecutan.
    fn leave_filtered(&self, dirty: &Dirty<'_>, aside: &mut Aside) -> Result<()> {
        let mut asked = Vec::new();
        let files = dirty.files.iter().filter(|file| !file.is_submodule());
        for file in files.filter(|file| !aside.contains(file.path)) {
            asked.extend(file.path);
            asked.push(0);
        }
        if self.filters.is_empty() || asked.is_empty() {
            return Ok(());
        }
        let args = ["check-attr", "-z", "--stdin", "filter"];
        let output = self.ask(&args, self.git.list_limits(), Some(&asked))?;
        for (path, filter) in parse::attributes(&output.success(self.dir())?)? {
            if let Some(filter) = filter.filter(|filter| self.filters.contains(filter)) {
                let filter = filter.to_string_lossy().into_owned();
                aside.push(path, LeftOutReason::Filtered(filter));
            }
        }
        Ok(())
    }

    /// Copia al almacén los árboles del último commit, si es la primera foto. Solo es por no
    /// tardar: el que falte lo hace git otra vez.
    fn copy_trees(&self, dirty: &Dirty<'_>) -> Result<()> {
        let packs = fs::read_dir(self.store.objects().join("pack"));
        let mut packs = packs.into_iter().flatten().flatten();
        let is_done = packs.any(|entry| entry.path().extension() == Some("idx".as_ref()));
        let Some(commit) = dirty.commit.filter(|_| !is_done) else {
            return Ok(());
        };
        let trees = self.trees_in(&[commit, b"^{tree}"].concat());
        let copied = trees.and_then(|trees| self.copy_objects(&trees, &self.store.objects()));
        match copied {
            // A un clon parcial le pueden faltar, y puede estar haciéndolo otra foto.
            Err(error) if error.kind() == ErrorKind::Failed => Ok(()),
            done => done,
        }
    }

    /// Le copia a git lo que va a necesitar leer del repositorio: lo que tiene de cada archivo que
    /// ha cambiado, los atributos, y lo demás que lee y no esté en la carpeta.
    fn copy_kept(&self, dirty: &Dirty<'_>, index: &[Entry<'_>], aside: &Aside) -> Result<()> {
        let files = dirty.files.iter();
        let files = files.filter(|file| !file.is_submodule() && !aside.contains(file.path));
        let changed = files.filter_map(|file| file.kept.map(|(_, id)| id));
        let is_read = |entry: &&Entry<'_>| {
            // Si no está ni la carpeta, no hay nada en ella que guardar.
            let has_folder = || {
                let path = parse::path(entry.path);
                let folder = path.parent().map(|folder| self.dir().join(folder));
                folder.is_some_and(|folder| folder.is_dir())
            };
            // Los atributos, siempre: otro programa puede tener abierto el archivo.
            let is_read = entry.name() == ATTRIBUTES
                || (entry.is_unwatched() && READ_FROM_INDEX.contains(&entry.name()));
            is_read && has_folder()
        };
        let read = index.iter().filter(is_read).map(|entry| entry.id);
        let of_tree = match &self.attributes {
            Some(tree) => self.attributes_in(tree)?,
            None => Vec::new(),
        };
        let of_tree = of_tree.iter().map(Vec::as_slice);
        let ids: BTreeSet<_> = changed.chain(read).chain(of_tree).collect();
        if ids.is_empty() {
            return Ok(());
        }
        let ids = ids.into_iter().collect::<Vec<_>>().join(&b'\n');
        self.copy_objects(&ids, &self.work.objects())
    }

    /// Los atributos que hay en ese árbol, y las carpetas, por las que se llega a ellos.
    fn attributes_in(&self, tree: &str) -> Result<Vec<Vec<u8>>> {
        // Como `git ls-files --stage -v`, con otra marca.
        let format = "--format=- %(objectmode) %(objectname) 0%x09%(path)";
        let args = ["ls-tree", "-r", "-t", "-z", "--full-tree", format, tree];
        let output = self.ask(&args, self.git.list_limits(), None)?;
        let output = output.success(self.dir())?;
        let all = parse::entries(&output)?.into_iter();
        let all = all.filter(|entry| entry.is_folder() || entry.name() == ATTRIBUTES);
        let all = all.map(|entry| entry.id.to_vec());
        Ok(all.chain([tree.as_bytes().to_vec()]).collect())
    }

    /// Mete en la copia del índice todo lo que no esté apartado, y aparta lo que no pueda leer.
    fn add(&self, dirty: &Dirty<'_>, index: &[Entry<'_>], aside: &mut Aside) -> Result<()> {
        // Lo que un repositorio tenga fuera de `sparse-checkout` y alguien haya escrito, también.
        let args = [
            "add",
            "--all",
            "--sparse",
            "--ignore-errors",
            "--pathspec-from-file=-",
            "--pathspec-file-nul",
        ];
        // De un submódulo que sigue en el mismo commit no hay nada que guardar, y para saber si ha
        // cambiado algo dentro lanzaría ahí otro git, con la configuración de ese repositorio.
        let is_same = |entry: &&Entry<'_>| {
            entry.is_submodule() && !dirty.files.iter().any(|file| file.path == entry.path)
        };
        let same = index.iter().filter(is_same);
        let same: Vec<u8> = same.flat_map(|entry| without(entry.path)).collect();
        let mut files = dirty.files.iter();
        let has_submodule = files.any(|file| file.is_submodule() && !aside.contains(file.path));
        let mut culprits = 0;
        loop {
            let left = dirty.files.iter().map(|file| file.path);
            let left: Vec<_> = left.filter(|path| !aside.contains(path)).collect();
            if left.is_empty() {
                return Ok(());
            }
            let patterns = [&b":(top)\0"[..], &same, &aside.patterns].concat();
            let output = self.store_only(&args, Some(&patterns))?;
            match output.code() {
                Some(0) if !has_submodule => return Ok(()),
                // Ha guardado lo demás. Los que no son los que siguen sin estar igual. De un
                // submódulo que tiene orden de saltarse no se queja, ni acaba con un 1.
                Some(code @ (0 | 1)) => {
                    let status = self.status()?;
                    for file in parse::dirty(status.answer())?.files {
                        if aside.contains(file.path) {
                            continue;
                        }
                        if file.is_submodule() {
                            aside.push(file.name(), LeftOutReason::Unwatched);
                        } else if code == 1 {
                            let reason = self.why_not(&file).unwrap_or(LeftOutReason::Unreadable);
                            aside.push(file.name(), reason);
                        }
                    }
                    return Ok(());
                }
                // Con algunos no sigue ni con `--ignore-errors`, y dice cuál es.
                _ => {
                    let culprit = culprit(output.errors(), &left);
                    let Some(path) = culprit.filter(|_| culprits < MAX_CULPRITS) else {
                        return output.success(self.dir()).map(drop);
                    };
                    culprits += 1;
                    aside.push(path, LeftOutReason::Unreadable);
                }
            }
        }
    }

    /// Con algo en conflicto no hay árbol. De lo que se haya apartado estándolo, va lo de aquí.
    fn resolve(&self, dirty: &Dirty<'_>, aside: &Aside) -> Result<()> {
        let mut lines = Vec::new();
        let files = dirty.files.iter().filter(|file| file.is_conflicted);
        for file in files.filter(|file| aside.contains(file.path)) {
            // Primero se quita, y luego se pone.
            let none = b"0".repeat(self.store.empty_tree().id().len());
            lines.extend([b"0 ", &none[..], b"\t", file.path, b"\0"].concat());
            if let Some((mode, id)) = file.kept {
                lines.extend([mode, b" ", id, b"\t", file.path, b"\0"].concat());
            }
        }
        if lines.is_empty() {
            return Ok(());
        }
        let output = self.store_only(&["update-index", "-z", "--index-info"], Some(&lines))?;
        output.success(self.dir()).map(drop)
    }
}

/// Que no está, ni él ni quizá su carpeta.
fn is_missing(error: &io::Error) -> bool {
    use io::ErrorKind::{NotADirectory, NotFound};
    matches!(error.kind(), NotFound | NotADirectory)
}

/// Si lo que falla no es leer un archivo sino guardarlo, la línea que lo dice: git acaba igual en
/// los dos casos, y la foto saldría sin nada y sin decir por qué.
///
/// También puede ser Git LFS quien no pueda, y él lo dice con las palabras del sistema y en su
/// idioma: se le conoce porque nombra algo de `work`, la carpeta de la foto.
fn why_not_saved(said: &[u8], work: &Path) -> Option<String> {
    const SIGNS: [&str; 7] = [
        "No space left on device",
        "Disk quota exceeded",
        "unable to create temporary file",
        "insufficient permission for adding an object",
        "unable to write",
        "unable to deflate",
        "failed to write",
    ];
    let said = String::from_utf8_lossy(said);
    let mut lines = said.lines();
    // Solo el nombre: las barras pueden ir de otra forma.
    let work = work.file_name().unwrap_or_default().to_string_lossy();
    let is_sign =
        |line: &&str| SIGNS.iter().any(|sign| line.contains(sign)) || line.contains(&*work);
    let line = lines.find(is_sign)?;
    Some(crate::error::reason(line))
}

/// Cuál de esos archivos dice git que le impide seguir: `fatal: unable to stat 'nul': …`, o
/// `fatal: a.txt: clean filter 'x' failed`.
fn culprit<'a>(said: &[u8], files: &[&'a [u8]]) -> Option<&'a [u8]> {
    const FATAL: &[u8] = b"fatal: ";
    let at = said.windows(FATAL.len()).rposition(|part| part == FATAL)?;
    let said = &said[at + FATAL.len()..];
    let is_named = |path: &&&[u8]| {
        let quoted = [b"'", **path, b"'"].concat();
        said.starts_with(&[path, &b": "[..]].concat())
            || said.windows(quoted.len()).any(|part| part == quoted)
    };
    files.iter().find(is_named).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_sabe_que_archivo_no_deja_seguir() {
        let files = [&b"a.txt"[..], b"b/a.txt", b"nul", b"con\nsalto"];
        for (said, expected) in [
            (
                "fatal: unable to stat 'nul': No such file or directory\n",
                Some("nul"),
            ),
            (
                "error: a.txt\nfatal: b/a.txt: clean filter 'x' failed\n",
                Some("b/a.txt"),
            ),
            (
                "fatal: BOM is required in 'con\nsalto' if encoded as UTF-16\n",
                Some("con\nsalto"),
            ),
            // El que se nombra antes no es, y uno que no está en la lista tampoco.
            (
                "error: open(\"a.txt\"): x\nfatal: unable to stat 'c.txt': x\n",
                None,
            ),
            ("error: 'a.txt'\n", None),
        ] {
            let found = culprit(said.as_bytes(), &files);
            assert_eq!(found, expected.map(str::as_bytes), "{said}");
        }
    }

    /// Los textos de git 2.55.0, y el de un disco lleno, que es el del sistema. El de Git LFS 3.7.1
    /// es el de no poder abrir ahí un archivo, en un Windows en español.
    #[test]
    fn no_poder_guardar_no_es_no_poder_leer() {
        let why_not_saved = |said: &str| why_not_saved(said.as_bytes(), Path::new("/a b/tmp-1-2"));
        for (line, rest) in [
            (
                "error: unable to create temporary file: No space left on device",
                "error: a.txt: failed to insert into database",
            ),
            (
                "Error cleaning Git LFS object: open C:\\a b\\tmp-1-2\\lfs\\tmp\\19: El sistema no \
                 puede encontrar la ruta especificada.",
                "error: external filter 'git-lfs filter-process' failed\n\
                 fatal: a.bin: clean filter 'lfs' failed",
            ),
        ] {
            let expected = line.trim_start_matches("error: ");
            let found = why_not_saved(&format!("{line}\n{rest}\n"));
            assert_eq!(found.as_deref(), Some(expected));
        }
        let said =
            "error: open(\"a.txt\"): Permission denied\nerror: unable to index file 'a.txt'\n";
        assert_eq!(why_not_saved(said), None);
    }
}
