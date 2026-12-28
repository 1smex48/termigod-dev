//! La foto de una carpeta: qué entra, qué se queda fuera, y que no toca nada.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use tg_git::{
    Difference, DifferenceKind, Error, ErrorKind, Git, LeftOut, LeftOutReason, Limits, MAX_FILE,
    Snapshot, Store, Tree,
};

use crate::queries::set_readable;
use crate::support::{
    LIMIT, Sandbox, age, everything_in, for_shell, set_date, write, write_script,
};

/// Un repositorio y el almacén de sus fotos.
struct Photo {
    sandbox: Sandbox,
    repo: PathBuf,
    git: Git,
    store: Store,
}

impl Photo {
    #[track_caller]
    fn of(sandbox: Sandbox, repo: PathBuf) -> Self {
        let git = sandbox.git();
        let store = git.store(&repo, &sandbox.path().join("almacén")).unwrap();
        Self {
            sandbox,
            repo,
            git,
            store,
        }
    }

    /// Con un commit, que tiene el archivo `a.txt`.
    #[track_caller]
    fn new() -> Self {
        let sandbox = Sandbox::new();
        let repo = sandbox.repo("un repo con ñ");
        Self::of(sandbox, repo)
    }

    #[track_caller]
    fn try_take(&self) -> Result<Snapshot, Error> {
        self.git.snapshot(&self.store, &AtomicBool::new(false))
    }

    #[track_caller]
    fn take(&self) -> Snapshot {
        self.try_take().unwrap()
    }

    /// Una foto en la que no se queda nada fuera, que no ha tocado el repositorio y que es lo
    /// que iría al commit.
    #[track_caller]
    fn take_whole(&self) -> Tree {
        let before = everything_in(&self.repo.join(".git"));
        let snapshot = self.take();
        assert!(everything_in(&self.repo.join(".git")) == before, "lo toca");
        assert_eq!(snapshot.left_out, []);
        let expected = self.sandbox.plain_tree(&self.repo, &[]);
        assert_eq!(snapshot.tree.id(), expected, "no es lo que iría al commit");
        snapshot.tree
    }

    /// Qué cambia de un árbol a otro, por su ruta.
    #[track_caller]
    fn between(&self, from: &Tree, to: &Tree) -> Vec<(PathBuf, DifferenceKind)> {
        let all = self.git.differences(from, to).unwrap().into_iter();
        all.map(|Difference { path, kind }| (path, kind)).collect()
    }

    /// Lo que no está guardado en un commit, según la foto.
    #[track_caller]
    fn unsaved(&self, snapshot: &Snapshot) -> Vec<(PathBuf, DifferenceKind)> {
        let head = self.git.head_tree(&self.store).unwrap();
        self.between(&head, &snapshot.tree)
    }

    fn run(&self, args: &[&str]) -> String {
        self.sandbox.run(&self.repo, args)
    }

    #[track_caller]
    fn text(&self, tree: &Tree, path: &str) -> Option<String> {
        let bytes = self.git.read(tree, Path::new(path)).unwrap();
        bytes.map(|bytes| String::from_utf8(bytes).unwrap())
    }
}

fn left_out(path: &str, reason: LeftOutReason) -> LeftOut {
    let path = path.into();
    LeftOut { path, reason }
}

fn paths<const N: usize>(all: [(&str, DifferenceKind); N]) -> [(PathBuf, DifferenceKind); N] {
    all.map(|(path, kind)| (path.into(), kind))
}

/// Que ese archivo no se pueda leer mientras no se suelte lo que da: en Windows, porque otro
/// programa lo tiene abierto en exclusiva. En los demás, quien lo puede todo lo lee igual.
#[cfg(windows)]
#[track_caller]
fn block(file: &Path) -> fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    let mut options = fs::File::options();
    options.read(true).share_mode(0);
    options.open(file).unwrap()
}

#[cfg(unix)]
struct Blocked(PathBuf);

#[cfg(unix)]
#[track_caller]
fn block(file: &Path) -> Blocked {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(file, fs::Permissions::from_mode(0o000)).unwrap();
    Blocked(file.to_owned())
}

#[cfg(unix)]
impl Drop for Blocked {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o644));
    }
}

/// La fecha de un archivo.
fn date(path: &Path) -> SystemTime {
    fs::metadata(path).unwrap().modified().unwrap()
}

#[test]
fn cada_clase_de_cambio_y_lo_que_va_de_una_foto_a_otra() {
    let photo = Photo::new();
    let (sandbox, repo) = (&photo.sandbox, &photo.repo);
    write(repo, "movido.txt", &"una línea que no cambia\n".repeat(20));
    for file in ["b c.txt", "borrado.txt", "dentro/más/x.txt"] {
        sandbox.commit(repo, file, &format!("{file}\n"));
    }
    let clean = photo.take_whole();
    assert_eq!(clean, photo.git.head_tree(&photo.store).unwrap());

    write(repo, "b c.txt", "otra cosa\n");
    fs::remove_file(repo.join("borrado.txt")).unwrap();
    fs::rename(repo.join("movido.txt"), repo.join("adónde va.txt")).unwrap();
    fs::write(repo.join("datos.bin"), [0, 159, 146, 150]).unwrap();
    write(repo, "ñandú nuevo.txt", "nuevo\n");
    write(repo, "dentro/más/y.txt", "nuevo\n");
    // Preparado para el commit, y cambiado después otra vez: cuenta lo que hay en la carpeta.
    write(repo, "a.txt", "dos\n");
    photo.run(&["add", "a.txt"]);
    write(repo, "a.txt", "tres\n");
    write(repo, ".git/info/exclude", "*.log\n");
    write(repo, "x.log", "ignorado\n");
    let status = photo.run(&["--no-optional-locks", "status", "--porcelain"]);

    let first = photo.take_whole();
    assert_eq!(photo.between(&clean, &first), {
        let from = "movido.txt".into();
        paths([
            ("a.txt", DifferenceKind::Modified),
            ("adónde va.txt", DifferenceKind::Renamed { from }),
            ("b c.txt", DifferenceKind::Modified),
            ("borrado.txt", DifferenceKind::Deleted),
            ("datos.bin", DifferenceKind::Added),
            ("dentro/más/y.txt", DifferenceKind::Added),
            ("ñandú nuevo.txt", DifferenceKind::Added),
        ])
    });
    assert_eq!(photo.text(&first, "a.txt").unwrap(), "tres\n");
    let after = photo.run(&["--no-optional-locks", "status", "--porcelain"]);
    assert_eq!(after, status);

    // Sin nada nuevo es la misma, y con algo sale solo eso.
    assert_eq!(photo.take().tree, first);
    write(repo, "b c.txt", "y otra\n");
    fs::remove_file(repo.join("ñandú nuevo.txt")).unwrap();
    let second = photo.take_whole();
    let expected = paths([
        ("b c.txt", DifferenceKind::Modified),
        ("ñandú nuevo.txt", DifferenceKind::Deleted),
    ]);
    assert_eq!(photo.between(&first, &second), expected);
}

/// Al guardar algo que ya tiene, `git add` le cambia la fecha a lo que haya: al objeto, o al
/// paquete entero en el que esté. Aquí hay de todo eso: un archivo tocado sin cambiarlo, uno que
/// vuelve a lo de antes, uno nuevo igual que otro y una carpeta que queda como estuvo.
#[test]
fn no_le_cambia_la_fecha_a_nada_del_repositorio() {
    for is_packed in [false, true] {
        let photo = Photo::new();
        let repo = &photo.repo;
        photo.sandbox.commit(repo, "d/b.txt", "primero\n");
        photo.sandbox.commit(repo, "d/b.txt", "segundo\n");
        if is_packed {
            photo.run(&["repack", "-adq"]);
        }
        age(&repo.join(".git"));
        write(repo, "d/b.txt", "primero\n");
        write(repo, "a.txt", "uno\n");
        write(repo, "igual que otro.txt", "segundo\n");
        let before = everything_in(&repo.join(".git"));
        let tree = photo.take_whole();
        assert_eq!(photo.take().tree, tree);
        // `take_whole` ha acabado llamando a un git corriente, y ese sí se la cambia: si no,
        // este test no probaría nada.
        let after = everything_in(&repo.join(".git"));
        assert!(
            before
                .iter()
                .any(|(path, (date, _))| after[path].0 != *date)
        );
    }
}

/// Un archivo con saltos de Windows en el repositorio no se convierte al guardarlo. Git lo sabe
/// mirando el que ya tiene: si no lo encontrara, la foto diría que ha cambiado entero.
#[test]
fn los_saltos_de_linea_salen_como_en_el_commit() {
    let all = [
        ("core.autocrlf", "true", ""),
        ("core.autocrlf", "input", ""),
        ("core.safecrlf", "true", "* text=auto\n"),
        ("core.eol", "crlf", "*.txt text\n"),
    ];
    thread::scope(|scope| {
        for one in all {
            scope.spawn(move || line_ends(one));
        }
    });
}

#[track_caller]
fn line_ends((key, value, attributes): (&str, &str, &str)) {
    let photo = Photo::new();
    let repo = &photo.repo;
    for file in ["windows.txt", "tocado.txt", "mezcla.txt"] {
        photo.sandbox.commit(repo, file, "uno\r\ndos\r\n");
    }
    photo
        .sandbox
        .commit(repo, "sub/.gitattributes", "*.md eol=crlf\n");
    photo.sandbox.commit(repo, "sub/x.md", "uno\n");
    if !attributes.is_empty() {
        write(repo, ".gitattributes", attributes);
    }
    photo.run(&["config", key, value]);
    write(repo, "windows.txt", "uno\r\ndos\r\ntres\r\n");
    write(repo, "tocado.txt", "uno\r\ndos\r\n");
    write(repo, "mezcla.txt", "uno\r\ndos\n");
    write(repo, "nuevo.txt", "uno\r\n");
    // Con los atributos borrados, git usa los que tiene guardados.
    fs::remove_file(repo.join("sub").join(".gitattributes")).unwrap();
    write(repo, "sub/x.md", "uno\r\ndos\r\n");
    // Git se niega a guardar nada si se le pide que avise de los saltos: no se le pide.
    let is_safe = key == "core.safecrlf";
    let before = everything_in(&repo.join(".git"));
    let snapshot = photo.take();
    assert!(everything_in(&repo.join(".git")) == before, "{key}={value}");
    assert_eq!(snapshot.left_out, []);
    if is_safe {
        photo.run(&["config", key, "false"]);
    }
    let expected = photo.sandbox.plain_tree(repo, &[]);
    assert_eq!(snapshot.tree.id(), expected, "{key}={value}");
}

/// Si no puede abrir un `.gitattributes`, git usa el que tiene guardado, que en la carpeta no ha
/// cambiado. Si tampoco lo encontrara seguiría sin ninguno, y no lo diría.
#[test]
fn unos_atributos_que_no_se_pueden_leer_cuentan_igual() {
    let photo = Photo::new();
    let repo = &photo.repo;
    // En Linux y macOS, quitarle el permiso le cambia una fecha, y sin esto parecería cambiado.
    photo.run(&["config", "core.trustctime", "false"]);
    write(repo, "dentro/.gitattributes", "*.md text\n");
    write(repo, ".gitattributes", "*.txt text\n");
    let old = SystemTime::now() - Duration::from_secs(1000);
    for folder in ["", "dentro"] {
        set_date(&repo.join(folder).join(".gitattributes"), old);
    }
    photo.sandbox.commit(repo, "a.txt", "uno\n");
    write(repo, "a.txt", "dos\r\n");
    write(repo, "dentro/nuevo.md", "tres\r\n");
    let files = ["", "dentro"].map(|folder| repo.join(folder).join(".gitattributes"));
    let blocked = files.each_ref().map(|file| block(file));
    if fs::read(&files[0]).is_ok() {
        return;
    }
    let tree = photo.take_whole();
    assert_eq!(photo.text(&tree, "a.txt").unwrap(), "dos\n");
    assert_eq!(photo.text(&tree, "dentro/nuevo.md").unwrap(), "tres\n");
    drop(blocked);
}

/// Con `attr.tree`, los atributos son los de un commit, y no los de la carpeta ni los del índice.
#[test]
fn los_atributos_pueden_ser_los_de_un_commit() {
    let photo = Photo::new();
    let repo = &photo.repo;
    photo
        .sandbox
        .commit(repo, "dentro/.gitattributes", "*.md text\n");
    write(repo, ".gitattributes", "*.txt text\n");
    photo
        .sandbox
        .commit(repo, "dentro/.gitattributes", "*.md -text\n");
    write(repo, "nuevo.txt", "uno\r\n");
    write(repo, "dentro/nuevo.md", "dos\r\n");
    for (name, expected) in [
        ("HEAD~1", ["uno\r\n", "dos\n"]),
        // El de esa carpeta es entonces el de la raíz.
        ("HEAD~1:dentro", ["uno\r\n", "dos\n"]),
        // Si no está, git no hace caso.
        ("no-hay", ["uno\n", "dos\r\n"]),
        ("", ["uno\n", "dos\r\n"]),
    ] {
        photo.run(&["config", "attr.tree", name]);
        let tree = photo.take_whole();
        let found = ["nuevo.txt", "dentro/nuevo.md"];
        let found = found.map(|path| photo.text(&tree, path).unwrap());
        assert_eq!(found, expected, "{name}");
    }
}

/// Un cambio que deja el archivo con el mismo tamaño y la misma fecha se nota porque la fecha del
/// índice es también esa. Si la copia del índice tuviera otra, no.
#[test]
fn un_cambio_en_el_mismo_instante_que_el_indice_se_ve() {
    let split: &[&str] = &["update-index", "--split-index"];
    let sparse = &[
        "sparse-checkout",
        "set",
        "--cone",
        "--sparse-index",
        "dentro",
    ];
    for how in [&["status"][..], split, sparse] {
        let photo = Photo::new();
        let repo = &photo.repo;
        photo.sandbox.commit(repo, "fuera/x.txt", "uno\n");
        photo.run(how);
        let (index, file) = (repo.join(".git/index"), repo.join("a.txt"));
        let now = SystemTime::now() - Duration::from_secs(5);
        set_date(&file, now);
        photo.run(&["update-index", "--refresh"]);
        set_date(&index, now);
        write(repo, "a.txt", "DOS\n");
        set_date(&file, now);
        let snapshot = photo.take();
        let text = photo.text(&snapshot.tree, "a.txt");
        assert_eq!(text.unwrap(), "DOS\n", "{how:?}");
    }
}

/// Con todos los archivos en el mismo instante que el índice, que es como los deja un `git clone`
/// donde las fechas van por segundos, git los guardaría todos otra vez. Y con una fecha que todavía
/// no ha llegado, siempre.
#[test]
fn lo_que_no_ha_cambiado_no_se_copia_al_almacen() {
    let photo = Photo::new();
    let repo = &photo.repo;
    for at in 0..5 {
        write(repo, &format!("{at}.txt"), &format!("{at}\r\n"));
    }
    let tomorrow = SystemTime::now() + Duration::from_secs(24 * 3600);
    set_date(&repo.join("1.txt"), tomorrow);
    photo.sandbox.commit(repo, "b.txt", "dos\r\n");
    photo.run(&["config", "core.autocrlf", "true"]);
    set_date(
        &repo.join(".git/index"),
        SystemTime::UNIX_EPOCH + Duration::from_secs(1 << 30),
    );
    let objects = photo.sandbox.path().join("almacén/git/objects");
    let loose = || {
        let all = everything_in(&objects).into_keys();
        let is_loose = |path: &PathBuf| path.is_file() && !path.parent().unwrap().ends_with("pack");
        all.filter(is_loose).count()
    };
    let snapshot = photo.take();
    assert_eq!(snapshot.tree, photo.git.head_tree(&photo.store).unwrap());
    assert_eq!(loose(), 0);
    // De uno nuevo, él y la carpeta en la que está.
    write(repo, "nuevo.txt", "nuevo\n");
    photo.take_whole();
    assert_eq!(loose(), 2);
}

#[test]
fn sin_ningun_commit() {
    let sandbox = Sandbox::new();
    let repo = sandbox.empty_repo("repo");
    let photo = Photo::of(sandbox, repo);
    let empty = photo.take_whole();
    assert_eq!(empty, photo.git.head_tree(&photo.store).unwrap());
    write(&photo.repo, "preparado.txt", "uno\n");
    photo.run(&["add", "."]);
    write(&photo.repo, "dentro/nuevo.txt", "dos\n");
    let tree = photo.take_whole();
    let expected = paths([
        ("dentro/nuevo.txt", DifferenceKind::Added),
        ("preparado.txt", DifferenceKind::Added),
    ]);
    assert_eq!(photo.between(&empty, &tree), expected);
}

/// Deja una fusión a medias, con `a.txt` en conflicto y `ours` como lo de aquí.
#[track_caller]
fn start_merge(photo: &Photo, ours: &str) {
    let (sandbox, repo) = (&photo.sandbox, &photo.repo);
    photo.run(&["checkout", "-q", "-b", "otra"]);
    sandbox.commit(repo, "a.txt", "otra\n");
    photo.run(&["checkout", "-q", "main"]);
    sandbox.commit(repo, "a.txt", ours);
    let merge = sandbox.command(repo, &["merge", "-q", "otra"]).output();
    assert!(!merge.unwrap().status.success());
}

#[test]
fn una_fusion_a_medias_sigue_como_estaba() {
    let photo = Photo::new();
    photo.run(&["config", "core.autocrlf", "true"]);
    start_merge(&photo, "main\r\n");
    let status = photo.run(&["--no-optional-locks", "status", "--porcelain"]);
    let tree = photo.take_whole();
    let text = photo.text(&tree, "a.txt").unwrap();
    assert!(text.contains("<<<<<<<"), "{text}");
    let after = photo.run(&["--no-optional-locks", "status", "--porcelain"]);
    assert_eq!(after, status);
    assert!(photo.repo.join(".git/MERGE_HEAD").exists());
}

/// Sin commits, `git add` falla; con commits, entra solo un enlace al suyo, y nada de lo que hay
/// dentro. Un submódulo sí entra, y de él se ve en qué commit está.
#[test]
fn un_repositorio_de_dentro_se_aparta_y_un_submodulo_no() {
    let photo = Photo::new();
    let (sandbox, repo) = (&photo.sandbox, &photo.repo);
    let module = sandbox.repo("módulo");
    sandbox.add_submodule(repo, &module);
    sandbox.commit(repo, "archivo", "uno\n");
    let clean = photo.take_whole();
    assert_eq!(photo.take().submodules, [PathBuf::from("sub")]);

    // Donde había un archivo de git, que se queda como estaba.
    fs::remove_file(repo.join("archivo")).unwrap();
    sandbox.repo("un repo con ñ/archivo");

    let without = sandbox.empty_repo("un repo con ñ/sin [commits]");
    write(&without, "x.txt", "no se ve\n");
    sandbox.repo("un repo con ñ/dentro/!con ñ");
    write(repo, "dentro/otro.txt", "sí se ve\n");
    write(repo, "nuevo.txt", "sí se ve\n");
    sandbox.commit(&repo.join("sub"), "b.txt", "");
    write(&repo.join("sub"), "c.txt", "esto no se dice\n");
    let snapshot = photo.take();
    let expected = [
        left_out("archivo", LeftOutReason::Repository),
        left_out("dentro/!con ñ", LeftOutReason::Repository),
        left_out("sin [commits]", LeftOutReason::Repository),
    ];
    assert_eq!(snapshot.left_out, expected);
    let expected = paths([
        ("dentro/otro.txt", DifferenceKind::Added),
        ("nuevo.txt", DifferenceKind::Added),
        ("sub", DifferenceKind::Modified),
    ]);
    assert_eq!(photo.between(&clean, &snapshot.tree), expected);
}

/// Con cualquiera de las dos marcas, o con `ignore = all`, `git add` se salta un submódulo que ha
/// cambiado de commit y acaba bien. Lo último lo dice un archivo de la carpeta.
#[test]
fn un_submodulo_que_git_no_mira_se_dice() {
    let photo = Photo::new();
    let (sandbox, repo) = (&photo.sandbox, &photo.repo);
    let module = sandbox.repo("módulo");
    sandbox.add_submodule(repo, &module);
    let expected = [left_out("sub", LeftOutReason::Unwatched)];
    sandbox.commit(&repo.join("sub"), "b.txt", "");
    for flag in ["assume-unchanged", "skip-worktree"] {
        photo.run(&["update-index", &format!("--{flag}"), "sub"]);
        let snapshot = photo.take();
        assert_eq!(snapshot.left_out, expected, "{flag}");
        assert_eq!(photo.unsaved(&snapshot), []);
        photo.run(&["update-index", &format!("--no-{flag}"), "sub"]);
    }

    let ignore = ["config", "-f", ".gitmodules", "submodule.sub.ignore", "all"];
    photo.run(&ignore);
    let modified = paths([(".gitmodules", DifferenceKind::Modified)]);
    let snapshot = photo.take();
    assert_eq!(snapshot.left_out, expected);
    assert_eq!(photo.unsaved(&snapshot), modified);
    // Y si además hay uno que no se puede leer, cada uno lleva su motivo.
    write(repo, "a.txt", "dos\n");
    let blocked = block(&repo.join("a.txt"));
    if fs::read(repo.join("a.txt")).is_err() {
        let snapshot = photo.take();
        let [sub] = expected;
        let expected = [left_out("a.txt", LeftOutReason::Unreadable), sub];
        assert_eq!(snapshot.left_out, expected);
        assert_eq!(photo.unsaved(&snapshot), modified);
    }
    drop(blocked);
}

/// Un archivo de mentira de más de 20 MiB, que no ocupa nada en el disco.
#[track_caller]
fn write_huge(path: &Path, more: u64) {
    let file = fs::File::create(path).unwrap();
    file.set_len(MAX_FILE + more).unwrap();
}

#[test]
fn uno_enorme_se_aparta_y_se_dice_cuanto_ocupa() {
    let photo = Photo::new();
    let repo = &photo.repo;
    photo.sandbox.commit(repo, "b.txt", "dos\n");
    write_huge(&repo.join("a.txt"), 1);
    write_huge(&repo.join("nuevo.bin"), 1024 * 1024);
    write(repo, "b.txt", "tres\n");
    let snapshot = photo.take();
    let expected = [
        left_out("a.txt", LeftOutReason::TooBig(MAX_FILE + 1)),
        left_out("nuevo.bin", LeftOutReason::TooBig(MAX_FILE + 1024 * 1024)),
    ];
    assert_eq!(snapshot.left_out, expected);
    // El que ya estaba sale como si no hubiera cambiado: por eso hay que decirlo.
    let expected = paths([("b.txt", DifferenceKind::Modified)]);
    assert_eq!(photo.unsaved(&snapshot), expected);

    // El que llega justo al tope, sí.
    fs::remove_file(repo.join("nuevo.bin")).unwrap();
    write_huge(&repo.join("a.txt"), 0);
    let snapshot = photo.take();
    assert_eq!(snapshot.left_out, []);
    let modified = DifferenceKind::Modified;
    let expected = paths([("a.txt", modified.clone()), ("b.txt", modified)]);
    assert_eq!(photo.unsaved(&snapshot), expected);
}

/// Uno en conflicto que se aparta sigue en conflicto en el índice, y así no hay árbol: va lo que
/// había en la rama.
#[test]
fn uno_en_conflicto_tambien_se_puede_apartar() {
    let photo = Photo::new();
    start_merge(&photo, "main\n");
    write_huge(&photo.repo.join("a.txt"), 1);
    let snapshot = photo.take();
    let reason = LeftOutReason::TooBig(MAX_FILE + 1);
    assert_eq!(snapshot.left_out, [left_out("a.txt", reason)]);
    assert_eq!(photo.text(&snapshot.tree, "a.txt").unwrap(), "main\n");

    // Si en la rama estaba borrado, no está.
    photo.run(&["merge", "--abort"]);
    fs::remove_file(photo.repo.join("a.txt")).unwrap();
    photo.run(&["commit", "-q", "-a", "-m", "borrado"]);
    let mut merge = photo.sandbox.command(&photo.repo, &["merge", "-q", "otra"]);
    assert!(!merge.output().unwrap().status.success());
    write_huge(&photo.repo.join("a.txt"), 1);
    let snapshot = photo.take();
    assert_eq!(snapshot.left_out.len(), 1);
    assert_eq!(photo.text(&snapshot.tree, "a.txt"), None);
}

/// Otro programa los tiene abiertos en exclusiva.
#[cfg(windows)]
#[test]
fn uno_que_no_se_puede_leer_se_aparta() {
    let photo = Photo::new();
    let repo = &photo.repo;
    write(repo, "a.txt", "dos\n");
    write(repo, "b.txt", "nuevo\n");
    write(repo, "c.txt", "nuevo\n");
    let locked = ["a.txt", "b.txt"].map(|name| block(&repo.join(name)));
    let snapshot = photo.take();
    let expected = [
        left_out("a.txt", LeftOutReason::Unreadable),
        left_out("b.txt", LeftOutReason::Unreadable),
    ];
    assert_eq!(snapshot.left_out, expected);
    let expected = paths([("c.txt", DifferenceKind::Added)]);
    assert_eq!(photo.unsaved(&snapshot), expected);
    drop(locked);
    assert_eq!(photo.take().left_out, []);
}

/// Un archivo sin permiso, y una carpeta en la que no se puede mirar, con uno que git sigue y otro
/// nuevo.
#[cfg(unix)]
#[test]
fn uno_que_no_se_puede_leer_se_aparta() {
    use std::os::unix::fs::PermissionsExt;
    let photo = Photo::new();
    let repo = &photo.repo;
    photo.sandbox.commit(repo, "cerrada/uno.txt", "uno\n");
    photo.sandbox.commit(repo, "medio/uno.txt", "uno\n");
    for file in [
        "a.txt",
        "b.txt",
        "c.txt",
        "cerrada/uno.txt",
        "cerrada/dos.txt",
    ] {
        write(repo, file, "otra cosa\n");
    }
    write(repo, "medio/uno.txt", "otra cosa\n");
    let set = |name: &str, mode| {
        fs::set_permissions(repo.join(name), fs::Permissions::from_mode(mode)).unwrap();
    };
    set("a.txt", 0o000);
    set("b.txt", 0o000);
    set("cerrada", 0o000);
    // Se puede leer qué hay, y nada más.
    set("medio", 0o444);
    // Quien lo puede todo los abre igual.
    let is_closed = fs::read(repo.join("a.txt")).is_err();
    let snapshot = photo.try_take();
    set("cerrada", 0o755);
    set("medio", 0o755);
    if !is_closed {
        return;
    }
    let snapshot = snapshot.unwrap();
    let expected = ["a.txt", "b.txt", "cerrada", "medio/uno.txt"];
    let expected = expected.map(|path| left_out(path, LeftOutReason::Unreadable));
    assert_eq!(snapshot.left_out, expected);
    let expected = paths([("c.txt", DifferenceKind::Added)]);
    assert_eq!(photo.unsaved(&snapshot), expected);
}

/// Git avisa, se la salta y acaba bien, también al guardar. Con ella se aparta lo que lleve dentro,
/// lo nuevo y lo que git ya tenía.
#[test]
fn una_carpeta_que_no_se_puede_abrir_se_aparta_entera() {
    let photo = Photo::new();
    let repo = &photo.repo;
    photo.sandbox.commit(repo, "cerrada/uno.txt", "uno\n");
    for file in ["c.txt", "cerrada/uno.txt", "cerrada/dos.txt"] {
        write(repo, file, "otra cosa\n");
    }
    let folder = repo.join("cerrada");
    set_readable(&folder, false);
    // Quien lo puede todo la abre igual.
    let is_closed = fs::read_dir(&folder).is_err();
    let snapshot = photo.try_take();
    set_readable(&folder, true);
    if !is_closed {
        return;
    }
    let snapshot = snapshot.unwrap();
    let expected = [left_out("cerrada", LeftOutReason::Unreadable)];
    assert_eq!(snapshot.left_out, expected);
    let expected = paths([("c.txt", DifferenceKind::Added)]);
    assert_eq!(photo.unsaved(&snapshot), expected);
}

/// Un `> nul` lanzado desde Git Bash deja un archivo que se llama así, y con él `git add` no
/// guarda nada de nada.
#[cfg(windows)]
#[test]
fn uno_con_un_nombre_que_windows_no_admite_se_aparta() {
    let photo = Photo::new();
    let repo = &photo.repo;
    write(repo, "a.txt", "dos\n");
    fs::create_dir(repo.join("sub")).unwrap();
    let real = fs::canonicalize(repo).unwrap();
    for name in ["nul", r"sub\aux", "punto."] {
        fs::write(real.join(name), "x").unwrap();
    }
    let snapshot = photo.take();
    let expected = ["nul", "punto.", "sub/aux"];
    let expected = expected.map(|path| left_out(path, LeftOutReason::Unreadable));
    assert_eq!(snapshot.left_out, expected);
    let expected = paths([("a.txt", DifferenceKind::Modified)]);
    assert_eq!(photo.unsaved(&snapshot), expected);
}

/// Con un archivo que no está escrito como dicen sus atributos, tampoco guarda nada.
#[test]
fn uno_que_git_se_niega_a_guardar_se_aparta() {
    let photo = Photo::new();
    let repo = &photo.repo;
    let attributes = "*.txt working-tree-encoding=UTF-16\n";
    write(repo, ".gitattributes", attributes);
    write(repo, "sin su marca.txt", "hola");
    write(repo, "z.md", "nuevo\n");
    let snapshot = photo.take();
    let expected = [left_out("sin su marca.txt", LeftOutReason::Unreadable)];
    assert_eq!(snapshot.left_out, expected);
    let expected = paths([
        (".gitattributes", DifferenceKind::Added),
        ("z.md", DifferenceKind::Added),
    ]);
    assert_eq!(photo.unsaved(&snapshot), expected);
    // Pero si son muchos, algo más pasa, y se dice.
    for at in 0..30 {
        write(repo, &format!("{at}.txt"), "hola");
    }
    let error = photo.try_take().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Failed);
    assert!(error.to_string().contains("BOM is required"), "{error}");
}

/// Un filtro del repositorio no se ejecuta, así que un archivo suyo cambiado no se puede comparar:
/// saldría sin cifrar, por ejemplo.
#[test]
fn lo_que_pasa_por_un_filtro_del_repositorio_se_aparta() {
    let photo = Photo::new();
    let repo = &photo.repo;
    assert_eq!(photo.git.own_filters(repo).unwrap(), [""; 0]);
    let attributes = "*.secreto filter=cifra=do\n*.otro filter=del-usuario\n";
    write(repo, "igual.secreto", "cifrado\n");
    photo.sandbox.commit(repo, "x.secreto", "cifrado\n");
    photo.sandbox.commit(repo, ".gitattributes", attributes);
    write(
        repo,
        ".git/filtro",
        "[filter \"cifra=do\"]\n\tclean = false\n\trequired = true\n",
    );
    photo.run(&["config", "include.path", "filtro"]);
    assert_eq!(photo.git.own_filters(repo).unwrap(), ["cifra=do"]);
    write(repo, "x.secreto", "la clave\n");
    write(repo, "dentro/nuevo.secreto", "otra clave\n");
    write(repo, "a.txt", "dos\n");
    write(repo, "b.otro", "dos\n");
    let snapshot = photo.take();
    let reason = || LeftOutReason::Filtered("cifra=do".to_owned());
    let expected = [
        left_out("dentro/nuevo.secreto", reason()),
        left_out("x.secreto", reason()),
    ];
    assert_eq!(snapshot.left_out, expected);
    let expected = paths([
        ("a.txt", DifferenceKind::Modified),
        ("b.otro", DifferenceKind::Added),
    ]);
    assert_eq!(photo.unsaved(&snapshot), expected);
}

/// De lo que git tiene orden de no mirar no se sabe si ha cambiado.
#[test]
fn lo_que_git_no_mira_se_dice() {
    let photo = Photo::new();
    let repo = &photo.repo;
    for file in ["b.txt", "c.txt", "d.txt"] {
        photo.sandbox.commit(repo, file, "uno\n");
    }
    photo.run(&["update-index", "--assume-unchanged", "b.txt"]);
    photo.run(&["update-index", "--skip-worktree", "c.txt", "d.txt"]);
    for file in ["b.txt", "c.txt"] {
        write(repo, file, "esto no se ve\n");
    }
    // Uno que ni está es lo que hace `git sparse-checkout`: no hay nada que decir.
    fs::remove_file(repo.join("d.txt")).unwrap();
    let snapshot = photo.take();
    let expected = [
        left_out("b.txt", LeftOutReason::Unwatched),
        left_out("c.txt", LeftOutReason::Unwatched),
    ];
    assert_eq!(snapshot.left_out, expected);
    assert_eq!(photo.unsaved(&snapshot), []);
}

/// Cien fotos, y el repositorio está igual, byte a byte y con las mismas fechas. Entre unas y otras
/// cambia un archivo de Git LFS, que él copia donde diga `lfs.storage`.
///
/// Van de diez en diez a la vez y en el mismo almacén, que también tiene que poder ser. Aun así
/// **tarda más de cinco segundos en Windows**, donde cada foto son ocho o nueve programas: son cien
/// porque lo pide el criterio 4 de `docs/plan-hito-3.md`.
#[test]
fn cien_fotos_no_tocan_el_repositorio() {
    const ROUNDS: usize = 10;
    let sandbox = Sandbox::new();
    let repo = sandbox.empty_repo("repo");
    let global = sandbox.lfs_config();
    let env = [("GIT_CONFIG_GLOBAL", global.as_os_str())];
    write(
        &repo,
        ".gitattributes",
        "*.bin filter=lfs diff=lfs merge=lfs -text\n",
    );
    write(&repo, "x.bin", "de Git LFS\n");
    write(&repo, "dentro/b.txt", "dos\n");
    for args in [&["add", "-A"][..], &["commit", "-q", "-m", "uno"]] {
        let output = sandbox.command(&repo, args).envs(env).output().unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    let git = Git::find(sandbox.env(&env)).unwrap();
    let folder = sandbox.path().join("almacén");
    let store = git.store(&repo, &folder).unwrap();
    let data = repo.join(".git");
    assert!(data.join("lfs").join("objects").exists());
    age(&data);
    let before = everything_in(&data);
    let mut trees = Vec::new();
    for round in 0..ROUNDS {
        write(&repo, "x.bin", &format!("la vuelta {round}\n"));
        write(&repo, "nuevo.bin", &"x".repeat(round));
        write(&repo, "dentro/b.txt", &format!("{}\n", round % 3));
        let taken: Vec<_> = thread::scope(|scope| {
            let take = || git.snapshot(&store, &AtomicBool::new(false));
            let all: Vec<_> = (0..10).map(|_| scope.spawn(take)).collect();
            all.into_iter().map(|one| one.join().unwrap()).collect()
        });
        for snapshot in taken {
            let snapshot = snapshot.unwrap();
            assert_eq!(snapshot.left_out, []);
            trees.push(snapshot.tree);
        }
    }
    let after = everything_in(&data);
    assert!(after.keys().eq(before.keys()), "hay algo de más o de menos");
    for (path, file) in &before {
        assert!(after[path] == *file, "ha cambiado {}", path.display());
    }
    assert_eq!(trees.len(), 100);
    for same in trees.chunks(10) {
        assert!(same.iter().all(|tree| *tree == same[0]));
    }
    trees.dedup();
    assert_eq!(trees.len(), ROUNDS);
    // En el árbol está lo que Git LFS deja en el repositorio, y de lo que copia no queda nada.
    let pointer = git.read(&trees[1], Path::new("x.bin")).unwrap().unwrap();
    assert!(pointer.starts_with(b"version https://git-lfs"));
    let kept = everything_in(&folder);
    assert!(kept.values().all(|(_, inside)| inside != b"la vuelta 1\n"));
    let expected = sandbox.plain_tree(&repo, &env);
    assert_eq!(trees.last().unwrap().id(), expected);
}

/// En Windows, un enlace de git suele ser un archivo con la ruta dentro, porque crear uno de
/// verdad pide permiso.
#[test]
fn un_enlace_es_adonde_lleva_y_no_lo_que_hay_alli() {
    let photo = Photo::new();
    let repo = &photo.repo;
    #[cfg(unix)]
    let link = |to: &str| {
        let _ = fs::remove_file(repo.join("enlace"));
        std::os::unix::fs::symlink(to, repo.join("enlace")).unwrap();
    };
    #[cfg(windows)]
    let link = |to: &str| fs::write(repo.join("enlace"), to).unwrap();
    if cfg!(windows) {
        photo.run(&["config", "core.symlinks", "false"]);
        write(photo.sandbox.path(), "destino", "a.txt");
        let file = photo.sandbox.path().join("destino");
        let id = photo.run(&["hash-object", "-w", file.to_str().unwrap()]);
        let entry = format!("120000,{},enlace", id.trim());
        photo.run(&["update-index", "--add", "--cacheinfo", &entry]);
        photo.run(&["commit", "-q", "-m", "enlace"]);
    } else {
        link("a.txt");
        photo.run(&["add", "-A"]);
        photo.run(&["commit", "-q", "-m", "enlace"]);
    }
    link("no hay nada ahí");
    let tree = photo.take_whole();
    assert_eq!(photo.text(&tree, "enlace").unwrap(), "no hay nada ahí");
    let from = photo.git.head_tree(&photo.store).unwrap();
    let modified = paths([("enlace", DifferenceKind::Modified)]);
    assert_eq!(photo.between(&from, &tree), modified);
    fs::remove_file(repo.join("enlace")).unwrap();
}

/// Sin `core.longpaths`, git no abre en Windows una carpeta de más de 259 caracteres.
#[test]
fn una_ruta_larga() {
    let photo = Photo::new();
    let long = ["x"; 3].map(|x| x.repeat(100)).join("/");
    let file = format!("{long}/ñ.txt");
    write(&photo.repo, &file, "uno\n");
    let tree = photo.take_whole();
    assert_eq!(photo.text(&tree, &file).unwrap(), "uno\n");
    let expected = paths([(&*file, DifferenceKind::Added)]);
    let from = photo.git.head_tree(&photo.store).unwrap();
    assert_eq!(photo.between(&from, &tree), expected);
}

/// Los objetos de un repositorio pueden estar en otro, y la ruta de cualquiera de los dos puede
/// llevar lo que separa las rutas en la variable con la que se le dicen a git.
#[test]
fn un_repositorio_que_toma_los_objetos_de_otro() {
    let name = if cfg!(windows) {
        "uno; y 'dos' ñ"
    } else {
        "uno:\"dos\" \\n y\ntres"
    };
    let sandbox = Sandbox::new();
    // Un salto de línea en la ruta del primero no lo admite ni `git clone --shared`.
    let origin = sandbox.repo(&format!("{} (origen)", name.replace('\n', " ")));
    sandbox.commit(&origin, "dentro/b.txt", "uno\r\ndos\r\n");
    let to = format!("{name} (copia)");
    let from = origin.to_str().unwrap();
    sandbox.run(sandbox.path(), &["clone", "-q", "--shared", from, &to]);
    let repo = sandbox.path().join(to);
    let photo = Photo::of(sandbox, repo);
    photo.run(&["config", "core.autocrlf", "true"]);
    age(&origin.join(".git"));
    let before = everything_in(&origin.join(".git"));
    write(&photo.repo, "dentro/b.txt", "uno\r\ndos\r\ntres\r\n");
    write(&photo.repo, "otro.txt", "uno\n");
    let snapshot = photo.take();
    assert!(everything_in(&origin.join(".git")) == before);
    assert_eq!(snapshot.left_out, []);
    let head = photo.git.head_tree(&photo.store).unwrap();
    let options = tg_git::DiffOptions::default();
    let patch = photo.git.diff(&head, &snapshot.tree, &options).unwrap();
    let text = String::from_utf8(patch.bytes).unwrap();
    assert!(text.contains(" dos\r\n+tres\r\n"), "{text}");
    let expected = photo.sandbox.plain_tree(&photo.repo, &[]);
    assert_eq!(snapshot.tree.id(), expected);
}

/// La de un worktree es la suya, y no la del principal. Y desde una subcarpeta, la entera.
#[test]
fn en_un_worktree_y_desde_una_subcarpeta() {
    let sandbox = Sandbox::new();
    let main = sandbox.repo("repo");
    let path = sandbox.path().join("w");
    let args = ["worktree", "add", "-q", "-b", "b", path.to_str().unwrap()];
    sandbox.run(&main, &args);
    write(&main, "a.txt", "del principal\n");
    write(&path, "a.txt", "del worktree\n");
    write(&path, "dentro/b.txt", "dos\n");
    let before = everything_in(&main.join(".git"));
    let photo = Photo::of(sandbox, path.join("dentro"));
    let snapshot = photo.take();
    assert!(everything_in(&main.join(".git")) == before);
    let expected = paths([
        ("a.txt", DifferenceKind::Modified),
        ("dentro/b.txt", DifferenceKind::Added),
    ]);
    assert_eq!(photo.unsaved(&snapshot), expected);
    let text = photo.text(&snapshot.tree, "a.txt");
    assert_eq!(text.unwrap(), "del worktree\n");
}

/// Con el índice partido en dos, git le cambia la fecha a la parte común cada vez que la lee. Y si se
/// lo pide la configuración, parte también la copia, y deja la parte común en el repositorio.
#[test]
fn con_el_indice_partido() {
    let photo = Photo::new();
    let repo = &photo.repo;
    photo.sandbox.commit(repo, "b.txt", "dos\n");
    photo.run(&["config", "core.splitIndex", "true"]);
    photo.run(&["update-index", "--split-index"]);
    write(repo, "preparado.txt", "tres\n");
    photo.run(&["add", "preparado.txt"]);
    let shared = || {
        let all = fs::read_dir(repo.join(".git")).unwrap();
        let mut all = all.map(|entry| entry.unwrap().path());
        let is_shared = |path: &PathBuf| path.to_str().unwrap().contains("sharedindex.");
        all.find(is_shared).unwrap()
    };
    set_date(&shared(), date(&shared()) - Duration::from_secs(1000));
    write(repo, "b.txt", "DOS\n");
    let before = everything_in(&repo.join(".git"));
    let snapshot = photo.take();
    assert!(everything_in(&repo.join(".git")) == before);
    let expected = paths([
        ("b.txt", DifferenceKind::Modified),
        ("preparado.txt", DifferenceKind::Added),
    ]);
    assert_eq!(photo.unsaved(&snapshot), expected);
}

/// Al volver a juntarlo, git compara los dudosos sin los atributos del repositorio. Con ellos, este
/// archivo ha cambiado sin que nadie lo toque: al guardarlo se le quitarían los saltos de Windows.
#[test]
fn con_el_indice_partido_y_otros_atributos() {
    let photo = Photo::new();
    let repo = &photo.repo;
    photo.sandbox.commit(repo, "x.txt", "uno\r\n");
    let old = SystemTime::now() - Duration::from_secs(5);
    set_date(&repo.join("x.txt"), old);
    photo.run(&["update-index", "--split-index", "--refresh"]);
    set_date(&repo.join(".git/index"), old);
    write(repo, ".gitattributes", "*.txt text\n");
    let tree = photo.take_whole();
    assert_eq!(photo.text(&tree, "x.txt").unwrap(), "uno\n");
}

/// Con el índice disperso, lo que no está en la carpeta es una sola línea. Si a git le falta con
/// qué desplegarla, se la salta y acaba bien: la foto diría que se ha borrado.
#[test]
fn con_el_indice_disperso() {
    let photo = Photo::new();
    let repo = &photo.repo;
    write(repo, "fuera/.gitattributes", "* text=auto\n");
    write(repo, "fuera/.gitignore", "*.log\n");
    write(repo, "fuera/más/uno.txt", "uno\r\n");
    write(repo, "fuera/dos.txt", "dos\n");
    photo.sandbox.commit(repo, "dentro/x.txt", "uno\n");
    let set = [
        "sparse-checkout",
        "set",
        "--cone",
        "--sparse-index",
        "dentro",
    ];
    photo.run(&set);
    let entries = photo.run(&["ls-files", "--sparse", "--stage"]);
    assert!(entries.contains("\tfuera/\n"), "no es disperso: {entries}");
    assert!(!repo.join("fuera").exists());
    write(repo, "dentro/x.txt", "dos\n");
    // Los atributos de su carpeta solo están en el índice, y dicen que se convierta. Y lo que se
    // ignora, también.
    write(repo, "fuera/nuevo.txt", "nuevo\r\n");
    write(repo, "fuera/nuevo.log", "ignorado\n");
    let before = everything_in(&repo.join(".git"));
    let snapshot = photo.take();
    assert!(everything_in(&repo.join(".git")) == before);
    assert_eq!(snapshot.left_out, []);
    let expected = paths([
        ("dentro/x.txt", DifferenceKind::Modified),
        ("fuera/nuevo.txt", DifferenceKind::Added),
    ]);
    assert_eq!(photo.unsaved(&snapshot), expected);
    let text = photo.text(&snapshot.tree, "fuera/nuevo.txt");
    assert_eq!(text.unwrap(), "nuevo\n");
}

/// A un clon parcial le falta lo que hay en las carpetas que no ha sacado nadie, y no se necesita.
#[test]
fn a_un_clon_parcial_le_puede_faltar_lo_que_no_esta_en_la_carpeta() {
    let sandbox = Sandbox::new();
    let origin = sandbox.repo("origen");
    sandbox.commit(&origin, "fuera/.gitattributes", "* text\n");
    let repo = sandbox.partial_clone(&origin);
    sandbox.run(&repo, &["read-tree", "HEAD"]);
    let skip = ["update-index", "--skip-worktree", "a.txt"];
    let skip = [&skip[..], &["fuera/.gitattributes"]].concat();
    sandbox.run(&repo, &skip);
    let photo = Photo::of(sandbox, repo);
    write(&photo.repo, "nuevo.txt", "uno\n");
    let before = photo.sandbox.objects(&photo.repo);
    let snapshot = photo.take();
    assert_eq!(snapshot.left_out, []);
    let expected = paths([("nuevo.txt", DifferenceKind::Added)]);
    assert_eq!(photo.unsaved(&snapshot), expected);
    let after = photo.sandbox.objects(&photo.repo);
    assert_eq!(after, before, "se ha bajado algo");
}

/// Con los identificadores largos.
#[test]
fn un_repositorio_con_sha_256() {
    let sandbox = Sandbox::new();
    let repo = sandbox.folder("repo");
    sandbox.run(
        &repo,
        &["init", "-q", "-b", "main", "--object-format=sha256"],
    );
    let photo = Photo::of(sandbox, repo);
    let empty = photo.git.head_tree(&photo.store).unwrap();
    photo.sandbox.commit(&photo.repo, "a.txt", "uno\n");
    write(&photo.repo, "a.txt", "dos\n");
    let tree = photo.take_whole();
    assert_eq!(tree.id().len(), 64);
    let expected = paths([("a.txt", DifferenceKind::Added)]);
    assert_eq!(photo.between(&empty, &tree), expected);
    assert_eq!(photo.text(&tree, "a.txt").unwrap(), "dos\n");
}

/// Se trabaja con una copia, así que da igual que otro git tenga bloqueado el de verdad.
#[test]
fn con_el_indice_bloqueado_por_otro() {
    let photo = Photo::new();
    let lock = photo.repo.join(".git").join("index.lock");
    fs::write(&lock, "de otro").unwrap();
    write(&photo.repo, "a.txt", "dos\n");
    let snapshot = photo.take();
    assert_eq!(photo.text(&snapshot.tree, "a.txt").unwrap(), "dos\n");
    assert_eq!(fs::read(&lock).unwrap(), b"de otro");
}

/// Se vuelve a hacer. Lo que se pierde son las fotos de antes, y se dice.
#[test]
fn un_almacen_borrado_a_mano() {
    let photo = Photo::new();
    write(&photo.repo, "a.txt", "dos\n");
    let old = photo.take().tree;
    fs::remove_dir_all(photo.sandbox.path().join("almacén")).unwrap();
    let head = photo.git.head_tree(&photo.store).unwrap();
    for error in [
        photo.git.differences(&head, &old).unwrap_err(),
        photo.git.read(&old, Path::new("a.txt")).unwrap_err(),
    ] {
        assert_eq!(error.kind(), ErrorKind::NoTree, "{error}");
    }
    // Lo que es del repositorio sigue ahí.
    assert_eq!(photo.text(&head, "a.txt").unwrap(), "uno\n");
    let new = photo.take().tree;
    assert_eq!(new, old);
    assert_eq!(photo.text(&old, "a.txt").unwrap(), "dos\n");
}

/// No es que no se puedan leer los archivos: es que no se pueden guardar, y sin eso no hay foto.
#[test]
fn si_no_se_puede_escribir_en_el_almacen_es_un_error() {
    let photo = Photo::new();
    photo.take();
    // Donde git haría una carpeta hay un archivo.
    let objects = photo.sandbox.path().join("almacén/git/objects");
    for at in 0..=255 {
        let folder = objects.join(format!("{at:02x}"));
        if !folder.exists() {
            fs::write(folder, "").unwrap();
        }
    }
    write(&photo.repo, "a.txt", "dos\n");
    let error = photo.try_take().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Failed);
    assert!(error.to_string().contains("no se pudo guardar"), "{error}");
}

/// En Windows, dos fotos a la vez que guardan lo mismo se estorban un momento. Aquí estorba un
/// archivo donde iría la carpeta, hasta que se ve que git lo ha intentado dos veces.
#[test]
fn si_no_se_puede_escribir_solo_un_momento_se_intenta_otra_vez() {
    let photo = Photo::new();
    photo.take();
    let objects = photo.sandbox.path().join("almacén/git/objects");
    let blocks = (0..=255).map(|at| objects.join(format!("{at:02x}")));
    let blocks: Vec<_> = blocks.filter(|folder| !folder.exists()).collect();
    for block in &blocks {
        fs::write(block, "").unwrap();
    }
    // Un filtro del usuario, que apunta cada vez que git va a guardar el archivo.
    write(&photo.repo, ".git/info/attributes", "*.md filter=cuenta\n");
    write(&photo.repo, "nuevo.md", "dos\n");
    let marks = photo.sandbox.path().join("veces");
    let shown = for_shell(&marks);
    let order = format!("[filter \"cuenta\"]\n\tclean = \"echo x >> '{shown}'; cat\"\n");
    write(photo.sandbox.path(), "global", &order);
    let global = photo.sandbox.path().join("global");
    let env = [("GIT_CONFIG_GLOBAL", global.as_os_str())];
    let git = Git::find(photo.sandbox.env(&env)).unwrap();
    let start = Instant::now();
    let snapshot = thread::scope(|scope| {
        let taking = scope.spawn(|| git.snapshot(&photo.store, &AtomicBool::new(false)));
        let count = || {
            fs::read_to_string(&marks)
                .unwrap_or_default()
                .lines()
                .count()
        };
        while count() < 2 && !taking.is_finished() && start.elapsed() < LIMIT {
            thread::sleep(Duration::from_millis(1));
        }
        for block in &blocks {
            fs::remove_file(block).unwrap();
        }
        taking.join().unwrap()
    });
    let snapshot = snapshot.unwrap();
    assert_eq!(snapshot.left_out, []);
    assert_eq!(photo.text(&snapshot.tree, "nuevo.md").unwrap(), "dos\n");
}

/// Lo mismo si quien no puede guardar es Git LFS. Lo dice con las palabras del sistema y en su
/// idioma, y git lo da por un archivo que no pasa el filtro. Hace de él un guion que dice lo mismo.
#[test]
fn si_no_puede_escribir_git_lfs_tambien_es_un_error() {
    let photo = Photo::new();
    write(&photo.repo, ".gitattributes", "*.bin filter=lfs\n");
    write(&photo.repo, "x.bin", "uno\n");
    let bin = photo.sandbox.folder("bin");
    let said = "Error cleaning Git LFS object: write $(git config lfs.storage)/tmp/1: Disco lleno.";
    write_script(&bin, "lfs", &format!("echo \"{said}\" >&2\nexit 2"));
    let order = format!(
        "[filter \"lfs\"]\n\tclean = \"sh '{}'\"\n\trequired = true\n",
        for_shell(&bin.join("lfs"))
    );
    write(photo.sandbox.path(), "global", &order);
    let global = photo.sandbox.path().join("global");
    let env = [("GIT_CONFIG_GLOBAL", global.as_os_str())];
    let git = Git::find(photo.sandbox.env(&env)).unwrap();
    let error = git.snapshot(&photo.store, &AtomicBool::new(false));
    let error = error.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Failed);
    let error = error.to_string();
    assert!(error.contains("no se pudo guardar"), "{error}");
    // Si se queja de otra cosa, lo que falla es ese archivo.
    write_script(&bin, "lfs", "echo 'Error cleaning: x.bin' >&2\nexit 2");
    let snapshot = git.snapshot(&photo.store, &AtomicBool::new(false));
    let expected = [left_out("x.bin", LeftOutReason::Unreadable)];
    assert_eq!(snapshot.unwrap().left_out, expected);
}

/// Lo que hay en el almacén de una foto a medio hacer.
fn half_made(photo: &Photo) -> Vec<PathBuf> {
    let all = fs::read_dir(photo.sandbox.path().join("almacén/git")).unwrap();
    let all = all.map(|entry| entry.unwrap().path());
    let is_temporary = |path: &PathBuf| path.file_name().unwrap().to_str().unwrap().contains("tmp");
    all.filter(is_temporary).collect()
}

#[test]
fn se_puede_parar_y_no_deja_nada_a_medias() {
    let photo = Photo::new();
    // De otro tamaño, o git ya lo pasaría por el filtro para saber si ha cambiado.
    write(&photo.repo, "a.txt", "dos y tres\n");
    let error = photo.git.snapshot(&photo.store, &AtomicBool::new(true));
    assert_eq!(error.unwrap_err().kind(), ErrorKind::Stopped);
    assert_eq!(half_made(&photo), [""; 0].map(PathBuf::from));

    // Con un filtro del usuario que no acaba nunca, y que avisa de que ha empezado.
    write(&photo.repo, ".gitattributes", "*.txt filter=lento\n");
    let mark = photo.sandbox.path().join("empezado");
    let order = format!(
        "[filter \"lento\"]\n\tclean = \"touch '{}'; sleep 600\"\n",
        for_shell(&mark)
    );
    write(photo.sandbox.path(), "global", &order);
    let global = photo.sandbox.path().join("global");
    let env = [("GIT_CONFIG_GLOBAL", global.as_os_str())];
    let git = Git::find(photo.sandbox.env(&env)).unwrap();
    let stop = AtomicBool::new(false);
    let start = Instant::now();
    let answer = thread::scope(|scope| {
        let taking = scope.spawn(|| git.snapshot(&photo.store, &stop));
        while !mark.exists() && start.elapsed() < LIMIT {
            thread::sleep(Duration::from_millis(5));
        }
        stop.store(true, Ordering::Relaxed);
        taking.join().unwrap()
    });
    assert_eq!(answer.unwrap_err().kind(), ErrorKind::Stopped);
    assert!(start.elapsed() < LIMIT);
    assert_eq!(half_made(&photo), [""; 0].map(PathBuf::from));

    // Guardar tiene su propio plazo, porque un antivirus mira los archivos uno a uno.
    let limits = Limits {
        writing: Duration::from_secs(2),
        ..Limits::default()
    };
    let error = git
        .with_limits(limits)
        .snapshot(&photo.store, &AtomicBool::new(false));
    let error = error.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::TimedOut);
    assert_eq!(error.to_string(), "git no ha contestado en 2 s");
    // Y después se puede sacar otra.
    photo.take();
}

/// Si la app muere a medias, queda su carpeta. Se quita al día siguiente, y no antes, porque puede
/// ser de otra app que esté en ello.
#[test]
fn lo_que_dejo_una_foto_a_medias_se_quita_despues() {
    let photo = Photo::new();
    let data = photo.sandbox.path().join("almacén/git");
    let (old, recent) = (data.join("tmp-1-1"), data.join("tmp-1-2"));
    for folder in [&old, &recent] {
        write(folder, "index", "");
    }
    let date = SystemTime::now() - Duration::from_secs(2 * 24 * 3600);
    let set_date_of_folder = |folder: &Path| {
        #[cfg(unix)]
        fs::File::open(folder).unwrap().set_modified(date).unwrap();
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // Así se abre una carpeta.
            const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
            let mut options = fs::File::options();
            options.write(true).custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
            options.open(folder).unwrap().set_modified(date).unwrap();
        }
    };
    set_date_of_folder(&old);
    // Y lo que estaba escribiendo git cuando lo mataron, que lo deja de solo lectura.
    let objects = data.join("objects");
    let names = ["ab/tmp_obj_", "pack/tmp_pack_", "pack/tmp_idx_"];
    for name in names {
        for (end, date) in [("viejo", date), ("nuevo", SystemTime::now())] {
            let name = format!("{name}{end}");
            write(&objects, &name, "a medias");
            let file = objects.join(name);
            let mut permissions = fs::metadata(&file).unwrap().permissions();
            permissions.set_readonly(true);
            fs::set_permissions(&file, permissions).unwrap();
            set_date(&file, date);
        }
    }
    // Con `core.fsyncMethod=batch`, en una carpeta.
    let batch = objects.join("tmp_objdir-bulk-fsync-viejo");
    write(&batch, "ab/cdef", "");
    set_date_of_folder(&batch);
    // Lo que está entero no se toca, tenga la fecha que tenga.
    write(&objects, "ab/entero", "");
    set_date(&objects.join("ab/entero"), date);
    photo.take();
    assert_eq!(half_made(&photo), [recent]);
    let mut left: Vec<_> = everything_in(&objects).into_keys().collect();
    left.retain(|path| path.is_file() && !path.to_str().unwrap().contains("pack-"));
    let mut expected = names
        .map(|name| objects.join(format!("{name}nuevo")))
        .to_vec();
    expected.push(objects.join("ab/entero"));
    for paths in [&mut left, &mut expected] {
        for path in &mut *paths {
            *path = path.components().collect();
        }
        paths.sort();
    }
    assert_eq!(left, expected);
}

/// El almacén es de quien llama, pero dentro del repositorio lo tocaría, y saldría en la foto.
#[test]
fn donde_no_puede_estar_el_almacen() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("repo");
    let worktree = sandbox.path().join("w");
    let path = worktree.to_str().unwrap();
    sandbox.run(&repo, &["worktree", "add", "-q", "--detach", path]);
    let git = sandbox.git();
    let before = everything_in(sandbox.path());
    for (dir, folder) in [
        (&repo, "repo/fotos"),
        (&repo, "repo/no/hay/nada"),
        (&repo, "repo/.git/fotos"),
        // Los datos de un worktree están en el principal.
        (&worktree, "w/fotos"),
        (&worktree, "repo/.git/fotos"),
        // Y en las demás carpetas del repositorio saldría como algo nuevo.
        (&worktree, "repo/fotos"),
        (&repo, "w/fotos"),
    ] {
        let error = git.store(dir, &sandbox.path().join(folder)).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Failed);
        assert!(
            error.to_string().contains("dentro del repositorio"),
            "{error}"
        );
    }
    let error = git.store(&repo, Path::new("fotos")).unwrap_err();
    assert!(error.to_string().contains("ruta completa"), "{error}");
    let error = git.store(sandbox.path(), &sandbox.path().join("fotos"));
    assert_eq!(error.unwrap_err().kind(), ErrorKind::NotRepository);
    assert!(everything_in(sandbox.path()) == before);
    // Una carpeta de trabajo que alguien borró a mano ya no es del repositorio, aunque git la tenga
    // apuntada.
    fs::remove_dir_all(&worktree).unwrap();
    git.store(&repo, &sandbox.path().join("fotos")).unwrap();
    git.store(&repo, &worktree.join("fotos")).unwrap();
    git.store(&repo, &worktree.join("otras")).unwrap();
}

/// Cada repositorio tiene que tener el suyo. Si no, se juntan los objetos y no se estropea nada;
/// pero con identificadores de otra clase habría que cambiarle el formato, y las fotos que ya
/// tuviera no se podrían leer.
#[test]
fn el_almacen_de_otro_repositorio() {
    let photo = Photo::new();
    write(&photo.repo, "a.txt", "dos\n");
    let tree = photo.take().tree;
    let folder = photo.sandbox.path().join("almacén");
    let other = photo.sandbox.folder("otro");
    let init = ["init", "-q", "-b", "main", "--object-format=sha256"];
    photo.sandbox.run(&other, &init);
    let before = everything_in(&folder);
    let error = photo.git.store(&other, &folder).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Failed);
    assert!(error.to_string().contains("de otro repositorio"), "{error}");
    assert!(everything_in(&folder) == before);
    assert_eq!(photo.text(&tree, "a.txt").unwrap(), "dos\n");

    let same = photo.sandbox.repo("otro de la misma");
    write(&same, "a.txt", "tres\n");
    let theirs = photo.git.store(&same, &folder).unwrap();
    let theirs = photo.git.snapshot(&theirs, &AtomicBool::new(false));
    let theirs = theirs.unwrap().tree;
    assert_eq!(photo.text(&theirs, "a.txt").unwrap(), "tres\n");
    assert_eq!(photo.text(&tree, "a.txt").unwrap(), "dos\n");
    assert_eq!(photo.take().tree, tree);

    let folder = photo.sandbox.path().join("almacén del otro");
    photo.git.store(&other, &folder).unwrap();
    let error = photo.git.store(&photo.repo, &folder).unwrap_err();
    assert!(error.to_string().contains("de otro repositorio"), "{error}");
}

/// Solo lo puede leer su dueño, aunque el repositorio pida otra cosa.
#[cfg(unix)]
#[test]
fn el_almacen_es_solo_de_su_dueno() {
    use std::os::unix::fs::PermissionsExt;
    let photo = Photo::new();
    // Que cualquiera pueda escribir en las carpetas de los objetos.
    photo.run(&["config", "core.sharedRepository", "0666"]);
    write(&photo.repo, "a.txt", "dos\n");
    photo.take();
    let folder = photo.sandbox.path().join("almacén");
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    for folder in [folder.clone(), folder.join("git")] {
        assert_eq!(mode(&folder), 0o700);
    }
    let made = everything_in(&folder.join("git/objects")).into_keys();
    let open: Vec<_> = made.filter(|path| mode(path) & 0o002 != 0).collect();
    assert_eq!(open, [""; 0].map(PathBuf::from));
}

/// La configuración de un repositorio puede decir que sus archivos son los de otra carpeta, y la
/// foto llevaría lo que hubiera en ella.
#[test]
fn si_los_archivos_son_de_otra_carpeta_no_hay_foto() {
    let photo = Photo::new();
    let other = photo.sandbox.folder("otra");
    write(&other, "a.txt", "de otro\n");
    let above = photo.sandbox.path().to_str().unwrap().to_owned();
    for folder in [other.to_str().unwrap(), &above] {
        photo.run(&["config", "core.worktree", folder]);
        let folder = photo.sandbox.path().join("otro almacén");
        for error in [
            photo.try_take().unwrap_err(),
            photo.git.store(&photo.repo, &folder).unwrap_err(),
        ] {
            assert!(error.to_string().contains("`core.worktree`"), "{error}");
        }
    }
}

/// En Linux y macOS, un nombre puede llevar cualquier byte.
#[cfg(unix)]
#[test]
fn nombres_raros() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let photo = Photo::new();
    let mut names: Vec<&[u8]> = vec![b"con\nsalto \" y \\", b":(exclude)x", b"*"];
    if cfg!(target_os = "linux") {
        names.push(b"no \xff utf");
    }
    let mut paths: Vec<_> = names.iter().map(|name| OsStr::from_bytes(name)).collect();
    paths.sort();
    for path in &paths {
        fs::write(photo.repo.join(path), "uno\n").unwrap();
    }
    let huge = OsStr::from_bytes(b"enorme\n[a]*");
    write_huge(&photo.repo.join(huge), 1);
    write(&photo.repo, "enorme\na", "no se aparta\n");
    let snapshot = photo.take();
    let reason = LeftOutReason::TooBig(MAX_FILE + 1);
    let path = huge.into();
    assert_eq!(snapshot.left_out, [LeftOut { path, reason }]);
    let found: Vec<_> = photo.unsaved(&snapshot).into_iter().collect();
    let found: Vec<_> = found.iter().map(|(path, _)| path.as_os_str()).collect();
    paths.push(OsStr::new("enorme\na"));
    paths.sort();
    assert_eq!(found, paths);
    for path in paths {
        let text = photo.git.read(&snapshot.tree, Path::new(path)).unwrap();
        assert!(text.is_some(), "{path:?}");
    }
}
