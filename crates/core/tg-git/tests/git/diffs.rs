//! Lo que hay entre dos árboles: el parche, la lista, un archivo como estaba, y desde dónde se
//! compara.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use tg_git::{DiffOptions, DifferenceKind, ErrorKind, Git, Limits, MAX_FILE, Store, Tree};

use crate::support::{Sandbox, write};

#[track_caller]
fn store(sandbox: &Sandbox, repo: &Path) -> Store {
    let folder = sandbox.path().join("almacén");
    sandbox.git().store(repo, &folder).unwrap()
}

#[track_caller]
fn take(git: &Git, store: &Store) -> Tree {
    let snapshot = git.snapshot(store, &AtomicBool::new(false)).unwrap();
    assert_eq!(snapshot.left_out, []);
    snapshot.tree
}

#[track_caller]
fn patch(git: &Git, from: &Tree, to: &Tree, options: &DiffOptions<'_>) -> String {
    let patch = git.diff(from, to, options).unwrap();
    assert_eq!(patch.too_big, [""; 0].map(PathBuf::from));
    String::from_utf8(patch.bytes).unwrap()
}

/// El mismo parche con la configuración que sea, del usuario o del repositorio, y con cualquier
/// atributo: entre dos árboles no cuenta ninguna.
#[test]
fn el_parche_es_siempre_el_mismo() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("repo");
    let text = "uno\ndos\ntres\ncuatro\n\nseis\n";
    sandbox.commit(&repo, "ñandú.txt", text);
    let store = store(&sandbox, &repo);
    let git = sandbox.git();
    let from = git.head_tree(&store).unwrap();
    write(&repo, "ñandú.txt", &text.replace("seis", "SEIS"));
    let to = take(&git, &store);
    let options = DiffOptions::default();
    let expected = patch(&git, &from, &to, &options);
    let lines: Vec<_> = expected.lines().collect();
    assert_eq!(lines[0], "diff --git a/ñandú.txt b/ñandú.txt");
    assert!(lines[1].starts_with("index ") && lines[1].len() == "index  100644".len() + 82);
    let rest = [
        "--- a/ñandú.txt",
        "+++ b/ñandú.txt",
        "@@ -3,4 +3,4 @@ dos",
        " tres",
        " cuatro",
        // Hay una opción que le quita el espacio a esta.
        " ",
        "-seis",
        "+SEIS",
    ];
    assert_eq!(lines[2..], rest);

    let settings = [
        ("color.ui", "always"),
        ("color.diff", "always"),
        ("core.quotePath", "true"),
        ("core.autocrlf", "true"),
        ("diff.algorithm", "patience"),
        ("diff.context", "0"),
        ("diff.external", "no-hay"),
        ("diff.interHunkContext", "10"),
        ("diff.mnemonicPrefix", "true"),
        ("diff.noprefix", "true"),
        ("diff.renames", "false"),
        ("diff.suppressBlankEmpty", "true"),
        ("diff.malo.command", "no-hay"),
        ("diff.malo.textconv", "no-hay"),
        ("diff.malo.binary", "true"),
    ];
    // Los atributos del usuario, donde los busca git si no se le dice otra cosa.
    write(sandbox.path(), "casa/.config/git/attributes", "* -diff\n");
    assert_eq!(patch(&git, &from, &to, &options), expected);
    let global = sandbox.path().join("global");
    for file in [&global, &repo.join(".git/config")] {
        for (key, value) in settings {
            let args = ["config", "-f", file.to_str().unwrap(), key, value];
            sandbox.run(&repo, &args);
        }
        let env = [("GIT_CONFIG_GLOBAL", global.as_os_str())];
        let git = Git::find(sandbox.env(&env)).unwrap();
        for attributes in ["", "* diff=malo\n", "* -diff\n"] {
            write(&repo, ".gitattributes", attributes);
            assert_eq!(patch(&git, &from, &to, &options), expected);
        }
    }
    // Y para eso no se abre nada de la carpeta: puede no estar.
    for file in ["a.txt", "ñandú.txt", ".gitattributes"] {
        fs::remove_file(repo.join(file)).unwrap();
    }
    assert_eq!(patch(&git, &from, &to, &options), expected);
}

#[test]
fn el_contexto_y_los_archivos_que_se_pidan() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("repo");
    let text = (1..=9).map(|n| format!("{n}\n")).collect::<String>();
    sandbox.commit(&repo, "dentro/b [x].txt", &text);
    sandbox.commit(&repo, "viejo.txt", &text.replace('5', "cinco"));
    let git = sandbox.git();
    let store = store(&sandbox, &repo);
    let from = git.head_tree(&store).unwrap();
    write(&repo, "dentro/b [x].txt", &text.replace('5', "cinco"));
    fs::rename(repo.join("viejo.txt"), repo.join("nuevo.txt")).unwrap();
    write(&repo, "dentro/b x.txt", "otro\n");
    let to = take(&git, &store);

    let path: PathBuf = ["dentro", "b [x].txt"].iter().collect();
    let one = |context| {
        let paths = [path.as_path()];
        let paths = &paths;
        let text = patch(&git, &from, &to, &DiffOptions { context, paths });
        assert_eq!(text.matches("diff --git").count(), 1, "{text}");
        text.lines().filter(|line| line.starts_with(' ')).count()
    };
    assert_eq!([0, 1, 3, u32::MAX].map(one), [0, 2, 6, 8]);

    // El archivo entero es un solo trozo, aunque los cambios estén lejos.
    let far = (0..100).map(|n| format!("{n}\n")).collect::<String>();
    write(&repo, "lejos.txt", &far);
    let before = take(&git, &store);
    write(
        &repo,
        "lejos.txt",
        &far.replace("\n1\n", "\nuno\n").replace("99", "-"),
    );
    let after = take(&git, &store);
    let context = |context| DiffOptions {
        context,
        paths: &[],
    };
    let pieces = [3, u32::MAX].map(|lines| {
        let text = patch(&git, &before, &after, &context(lines));
        text.matches("\n@@ -").count()
    });
    assert_eq!(pieces, [2, 1]);

    // Un cambio de nombre se dice en el parche si van las dos rutas.
    let all = patch(&git, &from, &to, &DiffOptions::default());
    assert!(
        all.contains("rename from viejo.txt\nrename to nuevo.txt\n"),
        "{all}"
    );
    let [new, old] = [Path::new("nuevo.txt"), Path::new("viejo.txt")];
    let ask = |paths: &[&Path]| patch(&git, &from, &to, &DiffOptions { paths, context: 3 });
    assert!(ask(&[new, old]).contains("rename from"));
    assert!(ask(&[new]).contains("new file mode"));
    assert_eq!(ask(&[Path::new("no-está")]), "");
    assert_eq!(patch(&git, &to, &to, &DiffOptions::default()), "");

    // La lista dice de dónde viene.
    let found = git.differences(&from, &to).unwrap();
    let renamed = found.iter().find(|one| one.path == new).unwrap();
    assert_eq!(renamed.kind, DifferenceKind::Renamed { from: old.into() });
}

/// Un archivo no tiene por qué ser UTF-8, y el parche lo lleva como es.
#[test]
fn el_parche_no_pierde_ningun_byte() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("repo");
    let git = sandbox.git();
    let store = store(&sandbox, &repo);
    let from = git.head_tree(&store).unwrap();
    fs::write(repo.join("a.txt"), b"caf\xe9 \r\n\x1b[2J sin salto").unwrap();
    let to = take(&git, &store);
    let bytes = git.diff(&from, &to, &DiffOptions::default()).unwrap().bytes;
    let end = b"\n-uno\n+caf\xe9 \r\n+\x1b[2J sin salto\n\\ No newline at end of file\n";
    assert!(bytes.ends_with(end), "{}", bytes.escape_ascii());
    let read = git.read(&to, Path::new("a.txt")).unwrap();
    assert_eq!(read.unwrap(), fs::read(repo.join("a.txt")).unwrap());
    // Lleva código de quien usa la app, así que no sale en un registro.
    let shown = format!(
        "{:?}",
        git.diff(&from, &to, &DiffOptions::default()).unwrap()
    );
    assert!(!shown.contains("sin salto"), "{shown}");
}

#[test]
fn un_archivo_como_estaba() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("repo");
    sandbox.commit(
        &repo,
        "dentro/ñ a:b.txt".replace(':', ";").as_str(),
        " missing\n",
    );
    sandbox.commit(&repo, "vacío.txt", "");
    let module = sandbox.repo("módulo");
    sandbox.add_submodule(&repo, &module);
    let store = store(&sandbox, &repo);
    let git = sandbox.git();
    let tree = git.head_tree(&store).unwrap();
    let read = |path: &str| git.read(&tree, Path::new(path)).unwrap();
    assert_eq!(read("dentro/ñ a;b.txt").unwrap(), b" missing\n");
    assert_eq!(read("vacío.txt").unwrap(), b"");
    // Ni lo que no está, ni una carpeta, ni un submódulo, que es de otro repositorio.
    for none in [
        "dentro",
        "nada",
        "dentro/nada",
        "a.txt/x",
        "sub",
        "",
        "nada\nmás",
    ] {
        assert_eq!(read(none), None, "{none}");
    }
}

/// Que le falte algo al repositorio no es que el archivo no estuviera.
#[test]
fn si_falta_lo_que_llevaba_un_archivo_se_dice() {
    let sandbox = Sandbox::new();
    let origin = sandbox.repo("origen");
    let repo = sandbox.partial_clone(&origin);
    let store = store(&sandbox, &repo);
    let git = sandbox.git();
    let tree = git.head_tree(&store).unwrap();
    let before = sandbox.objects(&repo);
    let error = git.read(&tree, Path::new("a.txt")).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Failed);
    assert!(error.to_string().contains("«a.txt»"), "{error}");
    let empty = store.empty_tree();
    let error = git
        .diff(&empty, &tree, &DiffOptions::default())
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Failed, "{error}");
    assert_eq!(sandbox.objects(&repo), before, "se ha bajado algo");
}

/// Uno de más de 20 MiB puede estar ya en un commit. No se compara, y no se confunde con uno que
/// no sea de texto.
#[test]
fn de_uno_demasiado_grande_se_dice_cual_es() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("repo");
    let huge = |more: u64| {
        let line = "una línea cualquiera, que se repite\n";
        let count = (MAX_FILE + more) as usize / line.len() + 1;
        line.repeat(count)[..(MAX_FILE + more) as usize].to_owned()
    };
    let store = store(&sandbox, &repo);
    let git = sandbox.git();
    let from = git.head_tree(&store).unwrap();
    fs::write(repo.join("datos.bin"), [0, 1, 2]).unwrap();
    sandbox.commit(&repo, "enorme.txt", &huge(1));
    let to = take(&git, &store);
    let options = DiffOptions::default();
    let patch = git.diff(&from, &to, &options).unwrap();
    assert_eq!(patch.too_big, [PathBuf::from("enorme.txt")]);
    let text = String::from_utf8(patch.bytes).unwrap();
    for file in ["datos.bin", "enorme.txt"] {
        let line = format!("\nBinary files /dev/null and b/{file} differ\n");
        assert!(text.contains(&line), "{text}");
    }
    let read = |tree| {
        let read = git.read(tree, Path::new("enorme.txt"));
        read.map(|bytes| bytes.unwrap().len() as u64)
    };
    let error = read(&to).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::TooMuchOutput);

    // Uno que cabe por poco sí se lee. El parche entero tiene el tope de cualquier respuesta, y si
    // lo pasa no se corta: hay que pedirlo por archivos.
    write(&repo, "enorme.txt", &huge(0));
    let to = take(&git, &store);
    assert_eq!(read(&to).unwrap(), MAX_FILE);
    let error = git.diff(&from, &to, &options).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::TooMuchOutput);
    assert_eq!(error.to_string(), "git ha contestado más de 16 MiB");
    let found = git.differences(&from, &to).unwrap();
    assert_eq!(found.len(), 2);
    let paths = [Path::new("datos.bin")];
    let options = DiffOptions {
        paths: &paths,
        ..options
    };
    assert!(!git.diff(&from, &to, &options).unwrap().bytes.is_empty());
}

#[test]
fn cada_clase_de_diferencia() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("repo");
    sandbox.commit(&repo, "b.txt", "dos\n");
    sandbox.commit(&repo, "c.txt", &"línea\n".repeat(30));
    sandbox.commit(&repo, "tipo.txt", "a.txt");
    let store = store(&sandbox, &repo);
    let git = sandbox.git();
    let from = git.head_tree(&store).unwrap();
    fs::remove_file(repo.join("b.txt")).unwrap();
    write(&repo, "a.txt", "otra\n");
    write(&repo, "nuevo.txt", "nuevo\n");
    fs::rename(repo.join("c.txt"), repo.join("d.txt")).unwrap();
    let id = sandbox.run(&repo, &["rev-parse", "HEAD:tipo.txt"]);
    let entry = format!("120000,{},tipo.txt", id.trim());
    sandbox.run(&repo, &["config", "core.symlinks", "false"]);
    sandbox.run(&repo, &["update-index", "--cacheinfo", &entry]);
    let to = take(&git, &store);
    let found = git.differences(&from, &to).unwrap().into_iter();
    let found: Vec<_> = found.map(|one| (one.path, one.kind)).collect();
    let from = "c.txt".into();
    let expected = [
        ("a.txt", DifferenceKind::Modified),
        ("b.txt", DifferenceKind::Deleted),
        ("d.txt", DifferenceKind::Renamed { from }),
        ("nuevo.txt", DifferenceKind::Added),
        ("tipo.txt", DifferenceKind::Retyped),
    ];
    assert_eq!(found, expected.map(|(path, kind)| (path.into(), kind)));
}

/// Los identificadores se guardan en el disco, y al volver valen con el mismo almacén.
#[test]
fn un_arbol_es_de_un_almacen() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("repo");
    let git = sandbox.git();
    let mine = store(&sandbox, &repo);
    write(&repo, "a.txt", "dos\n");
    let tree = take(&git, &mine);
    let again = store(&sandbox, &repo);
    assert_eq!(again.tree(tree.id()).unwrap(), tree);

    let other = git.store(&repo, &sandbox.path().join("otro")).unwrap();
    let theirs = take(&git, &other);
    assert_eq!(theirs.id(), tree.id());
    assert_ne!(theirs, tree);
    let options = DiffOptions::default();
    for error in [
        git.diff(&tree, &theirs, &options).unwrap_err(),
        git.differences(&theirs, &tree).unwrap_err(),
    ] {
        assert_eq!(error.kind(), ErrorKind::Failed);
        assert!(error.to_string().contains("almacenes distintos"), "{error}");
    }

    let id = tree.id();
    for wrong in [
        "",
        "HEAD",
        "--all",
        &id[1..],
        &format!("{id}0"),
        &"g".repeat(40),
    ] {
        let error = mine.tree(wrong).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::NoTree, "{wrong}");
    }
    // Uno con buena forma que no está se sabe al usarlo.
    let gone = mine.tree(&"1".repeat(40)).unwrap();
    for error in [
        git.diff(&gone, &tree, &options).unwrap_err(),
        git.differences(&tree, &gone).unwrap_err(),
        git.read(&gone, Path::new("a.txt")).unwrap_err(),
    ] {
        assert_eq!(error.kind(), ErrorKind::NoTree, "{error}");
    }
}

#[test]
fn desde_donde_se_compara_una_tarea() {
    let sandbox = Sandbox::new();
    let repo = sandbox.empty_repo("repo");
    let git = sandbox.git();
    let store = store(&sandbox, &repo);
    let main = Some("refs/heads/main");
    let empty = store.empty_tree();
    // Sin commits, todo es nuevo.
    assert_eq!(git.merge_base(&store, main, None).unwrap().unwrap(), empty);
    assert_eq!(git.head_tree(&store).unwrap(), empty);

    let start = sandbox.commit(&repo, "a.txt", "uno\n");
    let expected = git.head_tree(&store).unwrap();
    assert_ne!(expected, empty);
    sandbox.run(&repo, &["checkout", "-q", "-b", "tarea"]);
    sandbox.commit(&repo, "de-la-tarea.txt", "");
    let base = |branch, start| git.merge_base(&store, branch, start).unwrap();
    assert_eq!(base(main, None).unwrap(), expected);
    // Lo que le pase después a la rama de la que salió no cuenta.
    sandbox.run(&repo, &["checkout", "-q", "main"]);
    let later = sandbox.commit(&repo, "después.txt", "");
    sandbox.run(&repo, &["checkout", "-q", "tarea"]);
    assert_eq!(base(main, None).unwrap(), expected);
    // Y si la tarea la trae, el punto es otro, y el commit apuntado ya no sirve.
    sandbox.run(&repo, &["merge", "-q", "-m", "main", "main"]);
    let moved = base(main, Some(&start)).unwrap();
    assert_ne!(moved, expected);
    assert!(
        git.read(&moved, Path::new("después.txt"))
            .unwrap()
            .is_some()
    );

    // Sin la rama, el commit del que salió; y sin ninguno de los dos no se sabe.
    sandbox.run(&repo, &["branch", "-q", "-D", "main"]);
    assert_eq!(base(main, Some(&start)).unwrap(), expected);
    assert_eq!(base(None, Some(&later)).unwrap(), moved);
    assert_eq!(base(main, None), None);
    assert_eq!(base(None, None), None);
    let gone = "1".repeat(40);
    assert_eq!(base(main, Some(&gone)), None);
    // Tampoco si no tienen nada en común.
    sandbox.run(&repo, &["checkout", "-q", "--orphan", "suelta"]);
    sandbox.commit(&repo, "suelta.txt", "");
    assert_eq!(base(Some("refs/heads/tarea"), None), None);
    assert_eq!(
        base(Some("refs/heads/tarea"), Some(&start)).unwrap(),
        expected
    );

    for wrong in ["main", "--all", ""] {
        let error = git.merge_base(&store, Some(wrong), None).unwrap_err();
        assert!(error.to_string().contains("nombre entero"), "{error}");
    }
    for wrong in ["HEAD", "--all", ""] {
        let error = git.merge_base(&store, None, Some(wrong)).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Failed);
    }
}

/// `npm run` pone en el `PATH` una carpeta del repositorio. Preguntar por dos árboles se hace desde
/// el almacén, y el git que hubiera ahí tampoco vale, ni aunque la carpeta ya no esté.
#[test]
fn entre_dos_arboles_tampoco_se_usa_el_git_del_repositorio() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("repo");
    let bin = repo.join("bin");
    crate::program::install(&bin);
    let old = std::env::var_os("PATH").unwrap();
    let path = [bin].into_iter().chain(std::env::split_paths(&old));
    let path = std::env::join_paths(path).unwrap();
    let git = Git::find(sandbox.env(&[("PATH", OsStr::new(&path))])).unwrap();
    let store = git.store(&repo, &sandbox.path().join("almacén")).unwrap();
    let tree = git.head_tree(&store).unwrap();
    let read = git.read(&tree, Path::new("a.txt")).unwrap();
    assert_eq!(read.unwrap(), b"uno\n");
    let limits = Limits::default();
    let empty = store.empty_tree();
    assert_eq!(
        git.with_limits(limits)
            .differences(&empty, &tree)
            .unwrap()
            .len(),
        1
    );
}
