//! Crear y quitar worktrees, y lo que se mira antes de quitar uno.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tg_git::{
    ChangeKind, ErrorKind, Git, Limits, NewWorktree, Private, Result, Skipped, SpecialKind,
};

use crate::support::{LIMIT, Sandbox, link_folder, write};

/// Un repositorio con dos commits, y el identificador del primero.
fn repo(sandbox: &Sandbox) -> (PathBuf, String) {
    let repo = sandbox.empty_repo("un repo con ñ");
    let first = sandbox.commit(&repo, "dentro/a b.txt", "uno\n");
    sandbox.commit(&repo, "c.txt", "dos\n");
    (repo, first)
}

fn new<'a>(path: &'a Path, branch: &'a str, start: Option<&'a str>) -> NewWorktree<'a> {
    NewWorktree {
        path,
        branch,
        start,
        reason: "a medias",
    }
}

/// Las dos órdenes seguidas.
fn add(git: &Git, repo: &Path, new: &NewWorktree<'_>) -> Result<Skipped> {
    git.add_worktree(repo, new)?;
    git.fill_worktree(new.path)
}

#[test]
fn se_crea_con_sus_archivos_y_cerrado() {
    let sandbox = Sandbox::new();
    let git = sandbox.git();
    let (repo, first) = repo(&sandbox);
    let path = sandbox.path().join("carpeta nueva").join("w ñ");
    let skipped = add(&git, &repo, &new(&path, "termigod/x", Some(&first)));
    assert_eq!(skipped.unwrap(), Skipped::default());
    let text = fs::read_to_string(path.join("dentro").join("a b.txt"));
    assert_eq!(text.unwrap(), "uno\n");
    assert!(!path.join("c.txt").exists());
    assert_eq!(git.changes(&path).unwrap(), []);
    let head = git.head(&path).unwrap();
    assert_eq!(head.branch.as_deref(), Some("termigod/x"));
    assert_eq!(head.commit.as_deref(), Some(first.as_str()));
    // No sigue a ninguna: un `git push` del agente no iría a la rama de la que salió.
    let branches = git.branches(&repo).unwrap();
    let branch = branches.iter().find(|branch| branch.name() == "termigod/x");
    assert_eq!(branch.unwrap().upstream, None);

    let is_locked = || git.worktrees(&repo).unwrap()[1].locked.clone();
    assert_eq!(is_locked().as_deref(), Some("a medias"));
    git.remove_worktree(&repo, &path, true).unwrap_err();
    git.unlock_worktree(&repo, &path).unwrap();
    assert_eq!(is_locked(), None);
    git.remove_worktree(&repo, &path, false).unwrap();
    assert!(!path.exists());
    assert_eq!(git.worktrees(&repo).unwrap().len(), 1);
    // La rama se queda, y se puede usar otra vez.
    let again = add(&git, &repo, &new(&path, "termigod/x", None));
    assert_eq!(again.unwrap(), Skipped::default());
    assert_eq!(git.head(&path).unwrap(), head);
}

/// Git pone detrás de cada archivo del remoto la rama a la que sigue, si se le pide por su
/// nombre o si el usuario lo quiere siempre.
#[test]
fn la_configuracion_del_usuario_no_le_pone_a_quien_seguir() {
    let sandbox = Sandbox::new();
    let git = sandbox.git();
    let (repo, first) = repo(&sandbox);
    sandbox.run(&repo, &["config", "branch.autoSetupMerge", "always"]);
    let path = sandbox.path().join("w");
    add(&git, &repo, &new(&path, "x", Some(&first))).unwrap();
    let branches = git.branches(&repo).unwrap();
    assert!(branches.iter().all(|branch| branch.upstream.is_none()));
}

/// Lo que ya había no se toca.
#[test]
fn en_una_carpeta_con_algo_no_se_crea() {
    let sandbox = Sandbox::new();
    let git = sandbox.git();
    let (repo, first) = repo(&sandbox);
    let path = sandbox.folder("w");
    write(&path, "mío.txt", "mío");
    let error = add(&git, &repo, &new(&path, "x", Some(&first)));
    assert_eq!(error.unwrap_err().kind(), ErrorKind::Failed);
    assert_eq!(fs::read_to_string(path.join("mío.txt")).unwrap(), "mío");
    assert_eq!(git.worktrees(&repo).unwrap().len(), 1);
}

/// A un clon parcial le pueden faltar archivos, y no se le piden al remoto.
#[test]
fn si_faltan_archivos_se_dice() {
    let sandbox = Sandbox::new();
    let git = sandbox.git();
    let (origin, first) = repo(&sandbox);
    let repo = sandbox.partial_clone(&origin);
    let path = sandbox.path().join("w");
    let before = sandbox.objects(&repo);
    git.add_worktree(&repo, &new(&path, "x", Some(&first)))
        .unwrap();
    let filled = git.fill_worktree(&path);
    assert_eq!(sandbox.objects(&repo), before, "se ha bajado algo");
    let error = filled.unwrap_err().to_string();
    assert!(error.contains("es un clon parcial"), "{error}");
    // Con ellos sí.
    sandbox.run(&repo, &["checkout", "-q", "main"]);
    git.fill_worktree(&path).unwrap();
    assert!(path.join("dentro").join("a b.txt").exists());
}

/// La configuración del repositorio puede decir que los archivos de la carpeta nueva están en
/// otra, y sacarlos escribiría encima de lo que hubiera.
#[test]
fn los_archivos_no_se_sacan_en_otra_carpeta() {
    let sandbox = Sandbox::new();
    let git = sandbox.git();
    let (repo, first) = repo(&sandbox);
    let other = sandbox.folder("de otro");
    write(&other, "c.txt", "valioso");
    let path = sandbox.path().join("w");
    git.add_worktree(&repo, &new(&path, "x", Some(&first)))
        .unwrap();
    sandbox.run(&repo, &["config", "extensions.worktreeConfig", "true"]);
    let args = [
        "config",
        "--worktree",
        "core.worktree",
        other.to_str().unwrap(),
    ];
    sandbox.run(&path, &args);
    let error = git.fill_worktree(&path).unwrap_err().to_string();
    assert!(error.contains("de otro»"), "{error}");
    assert!(git.check_files(&path).is_err());
    git.check_files(&repo).unwrap();
    assert_eq!(fs::read_to_string(other.join("c.txt")).unwrap(), "valioso");
}

/// Git escribe los datos de un worktree archivo a archivo, y otro que los lea a medias falla.
#[test]
fn a_otro_que_se_esta_creando_se_le_espera() {
    let sandbox = Sandbox::new();
    let git = sandbox.git();
    let (repo, first) = repo(&sandbox);
    let [path, other] = ["w", "otro"].map(|name| sandbox.path().join(name));
    for (path, branch) in [(&path, "x"), (&other, "y")] {
        add(&git, &repo, &new(path, branch, Some(&first))).unwrap();
        git.unlock_worktree(&repo, path).unwrap();
    }
    let file = repo.join(".git/worktrees/w/commondir");
    let text = fs::read(&file).unwrap();
    // Lo deja a medias mientras empieza `order`.
    let meanwhile = |order: &(dyn Fn() + Sync)| {
        fs::write(&file, "").unwrap();
        std::thread::scope(|scope| {
            scope.spawn(order);
            std::thread::sleep(Duration::from_millis(200));
            // De golpe, y no escribiéndolo: así no se lee otra vez a medias.
            let whole = sandbox.path().join("entero");
            fs::write(&whole, &text).unwrap();
            // En Windows no se puede mientras git lo tiene abierto.
            while fs::rename(&whole, &file).is_err() {}
        });
    };
    fs::write(&file, "").unwrap();
    assert_eq!(
        git.worktrees(&repo).unwrap_err().kind(),
        ErrorKind::HalfMade
    );
    meanwhile(&|| assert_eq!(git.worktrees(&repo).unwrap().len(), 3));
    meanwhile(&|| git.remove_worktree(&repo, &other, false).unwrap());
    assert!(!other.exists() && path.exists());
}

/// El plazo de una consulta no vale para sacar un repositorio entero.
#[test]
fn escribir_tiene_su_propio_plazo() {
    let sandbox = Sandbox::new();
    let (repo, _) = repo(&sandbox);
    // Un filtro del usuario que tarda. Sin él, en Linux puede darle tiempo a acabar; y acaba
    // mucho antes que el plazo de las consultas: con ese, el worktree se crearía.
    let first = sandbox.commit(&repo, ".gitattributes", "c.txt filter=lento\n");
    let global = "[filter \"lento\"]\n\tsmudge = sleep 10\n";
    write(sandbox.path(), "global", global);
    let global = sandbox.path().join("global");
    let env = sandbox.env(&[("GIT_CONFIG_GLOBAL", global.as_os_str())]);
    let path = sandbox.path().join("w");
    let limits = Limits {
        time: LIMIT,
        writing: Duration::ZERO,
        ..Limits::default()
    };
    let git = Git::find(env).unwrap().with_limits(limits);
    let error = add(&git, &repo, &new(&path, "x", Some(&first)));
    assert_eq!(error.unwrap_err().kind(), ErrorKind::TimedOut);
    git.changes(&repo).unwrap();
}

/// Git comprueba él también que no haya nada nuevo, aunque el usuario lo tenga escondido.
#[test]
fn sin_forzar_git_se_niega_si_hay_algo() {
    let sandbox = Sandbox::new();
    let git = sandbox.git();
    let (repo, first) = repo(&sandbox);
    sandbox.run(&repo, &["config", "status.showUntrackedFiles", "no"]);
    let path = sandbox.path().join("w");
    add(&git, &repo, &new(&path, "x", Some(&first))).unwrap();
    git.unlock_worktree(&repo, &path).unwrap();
    write(&path, "nuevo.txt", "mío");
    let error = git.remove_worktree(&repo, &path, false).unwrap_err();
    assert!(error.to_string().contains("untracked"), "{error}");
    assert!(path.join("nuevo.txt").exists());
    git.remove_worktree(&repo, &path, true).unwrap();
    assert!(!path.exists());
}

#[test]
fn se_ve_todo_lo_que_se_perderia() {
    let sandbox = Sandbox::new();
    let git = sandbox.git();
    let (repo, _) = repo(&sandbox);
    assert_eq!(git.leftovers(&repo).unwrap(), []);
    sandbox.commit(&repo, ".gitignore", "*.log\nfuera/\n");
    for file in ["fuera/1", "fuera/2", "zona/x.log", "zona/y", "solo/z.log"] {
        write(&repo, file, "");
    }
    write(&repo, "c.txt", "otra cosa\n");
    let mut found: Vec<_> = git
        .leftovers(&repo)
        .unwrap()
        .into_iter()
        .map(|change| (change.path, change.kind))
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    let expected = [
        ("c.txt", ChangeKind::Tracked),
        ("fuera", ChangeKind::Ignored),
        ("solo/z.log", ChangeKind::Ignored),
        ("zona", ChangeKind::Untracked),
        ("zona/x.log", ChangeKind::Ignored),
    ];
    assert_eq!(found, expected.map(|(path, kind)| (path.into(), kind)));
    let kinds = |changes: Vec<tg_git::Change>| changes.into_iter().map(|change| change.kind);
    let mut kinds = kinds(git.changes(&repo).unwrap());
    assert!(kinds.all(|kind| kind != ChangeKind::Ignored));
}

#[test]
fn lo_que_git_no_mira_se_ve() {
    let sandbox = Sandbox::new();
    let git = sandbox.git();
    let (repo, _) = repo(&sandbox);
    assert_eq!(git.specials(&repo).unwrap(), []);
    let module = sandbox.repo("módulo");
    sandbox.add_submodule(&repo, &module);
    sandbox.commit(&repo, "d.txt", "");
    sandbox.run(&repo, &["update-index", "--assume-unchanged", "c.txt"]);
    sandbox.run(&repo, &["update-index", "--skip-worktree", "d.txt"]);
    let found = git.specials(&repo).unwrap();
    let found: Vec<_> = found.iter().map(|s| (s.path.as_path(), s.kind)).collect();
    let expected = [
        ("c.txt", SpecialKind::Unwatched),
        ("d.txt", SpecialKind::Unwatched),
        ("sub", SpecialKind::Submodule),
    ];
    assert_eq!(found, expected.map(|(path, kind)| (Path::new(path), kind)));
}

/// Lo que guarda fuera de su carpeta, que se borra con ella.
#[test]
fn lo_que_es_solo_de_un_worktree() {
    let sandbox = Sandbox::new();
    let git = sandbox.git();
    let (repo, first) = repo(&sandbox);
    let path = sandbox.path().join("w");
    add(&git, &repo, &new(&path, "x", Some(&first))).unwrap();
    let ask = || git.private(&path).unwrap();
    assert_eq!(ask(), Private::default());

    let data = repo.join(".git/worktrees/w");
    let modules = Some(data.join("modules"));
    fs::create_dir_all(data.join("modules/vacío/dentro")).unwrap();
    assert_eq!((ask().modules, ask().submodules), (modules, vec![]));
    write(&data, "modules/sub/HEAD", "");
    write(&data, "modules/sub/modules/otro/HEAD", "");
    write(&data, "modules/libs/uno/HEAD", "");
    let mut submodules = ask().submodules;
    submodules.sort();
    assert_eq!(submodules, ["libs/uno", "sub"].map(PathBuf::from));

    for folder in ["rebase-merge", "rebase-apply"] {
        fs::create_dir(data.join(folder)).unwrap();
        assert_eq!((ask().is_rebasing, ask().stashes), (true, vec![]));
        write(&data, &format!("{folder}/autostash"), &format!("{first}\n"));
        assert_eq!(ask().stashes, [first.as_str()]);
        // Algo que no se entiende no es que no haya nada.
        write(&data, &format!("{folder}/autostash"), "x\n");
        assert_eq!(git.private(&path).unwrap_err().kind(), ErrorKind::Failed);
        fs::remove_dir_all(data.join(folder)).unwrap();
    }
    sandbox.run(&path, &["update-ref", "MERGE_AUTOSTASH", &first]);
    assert_eq!((ask().is_rebasing, ask().stashes), (false, vec![first]));
    // El principal tiene lo suyo.
    assert_eq!(git.private(&repo).unwrap(), Private::default());
}

#[test]
fn se_sabe_si_un_commit_es_de_alguien() {
    let sandbox = Sandbox::new();
    let git = sandbox.git();
    let (repo, first) = repo(&sandbox);
    assert!(git.is_in_a_ref(&repo, &first).unwrap());
    sandbox.run(&repo, &["checkout", "-q", "--detach"]);
    let loose = sandbox.commit(&repo, "suelto.txt", "");
    // Es donde está la carpeta, y eso no cuenta.
    assert!(!git.is_in_a_ref(&repo, &loose).unwrap());
    for refs in ["refs/tags/t", "refs/remotes/origin/r", "refs/heads/b"] {
        sandbox.run(&repo, &["update-ref", refs, &loose]);
        assert!(git.is_in_a_ref(&repo, &loose).unwrap(), "{refs}");
        sandbox.run(&repo, &["update-ref", "-d", refs]);
    }
    let error = git.is_in_a_ref(&repo, "--all").unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Failed);
}

/// Hace falta que lo digan los dos: el archivo y el `.gitignore`.
#[test]
fn de_lo_ignorado_sale_lo_que_se_pide() {
    let sandbox = Sandbox::new();
    let git = sandbox.git();
    let repo = sandbox.repo("repo");
    sandbox.commit(&repo, ".gitignore", ".env*\nfuera/\n");
    for file in [
        ".env",
        ".env.local",
        "fuera/b/c d",
        "fuera/e",
        "solo/.env",
        "sin ignorar",
    ] {
        write(&repo, file, "");
    }
    let nested = sandbox.empty_repo("repo/fuera/otro");
    write(&nested, "x", "");
    write(sandbox.path(), "secreto", "");
    let patterns = sandbox.path().join("qué copiar");
    let ask = |text: &str| {
        fs::write(&patterns, text).unwrap();
        let mut all = git.ignored_matching(&repo, &patterns).unwrap();
        all.sort();
        all
    };
    let paths = |all: &[&str]| all.iter().map(PathBuf::from).collect::<Vec<_>>();
    assert_eq!(ask(""), paths(&[]));
    let all = paths(&[".env", "solo/.env"]);
    assert_eq!(ask("# nada\n.env\na.txt\nsin*\n"), all);
    #[cfg(unix)]
    {
        // Windows no los deja usar.
        write(&repo, "fuera/:(glob)x", "");
        write(&repo, ".env:(top)", "");
        assert_eq!(ask("*(glob)x\n"), paths(&["fuera/:(glob)x"]));
        fs::remove_file(repo.join("fuera/:(glob)x")).unwrap();
        fs::remove_file(repo.join(".env:(top)")).unwrap();
    }
    assert_eq!(ask(".env*\n!.env.local\n"), all);
    let expected = paths(&[".env", "fuera/b/c d"]);
    assert_eq!(ask("/.env\nfuera/b/*\n"), expected);
    // Como en el `.gitignore`: según el sistema, las mayúsculas no se distinguen.
    let is_same = cfg!(any(windows, target_os = "macos"));
    assert_eq!(ask(".ENV\n"), if is_same { all } else { paths(&[]) });
    let expected = paths(&["fuera/b/c d", "fuera/e", "fuera/otro"]);
    assert_eq!(ask("fuera/\n"), expected);
    // Un repositorio de dentro es una carpeta.
    assert_eq!(ask("otro/\n"), paths(&["fuera/otro"]));
    // Nada de esto sale del repositorio.
    let outside = sandbox.path().join("secreto");
    let outside = outside.to_str().unwrap();
    let slashes = outside.replace('\\', "/");
    assert_eq!(
        ask(&format!("../secreto\n{outside}\n{slashes}\n")),
        paths(&[])
    );
}

/// En Windows, git entraría en una unión como si fuera una carpeta: aquí podría leer lo de fuera,
/// y en una que lleva a la raíz daría vueltas.
#[test]
fn de_un_enlace_sale_el_enlace() {
    let sandbox = Sandbox::new();
    let git = sandbox.git();
    let repo = sandbox.repo("repo");
    sandbox.commit(&repo, ".gitignore", "enlace\nfuera/\n");
    write(&sandbox.folder("aparte"), "secreto", "");
    write(&repo, "fuera/dentro/secreto", "");
    link_folder(&repo.join("enlace"), &sandbox.path().join("aparte"));
    link_folder(&repo.join("fuera/uno"), &repo);
    link_folder(&repo.join("fuera/dentro/dos"), &repo);
    let patterns = sandbox.path().join("qué copiar");
    let ask = |text: &str| {
        fs::write(&patterns, text).unwrap();
        let mut all = git.ignored_matching(&repo, &patterns).unwrap();
        all.sort();
        all
    };
    let paths = |all: &[&str]| all.iter().map(PathBuf::from).collect::<Vec<_>>();
    assert_eq!(ask("enlace\n"), paths(&["enlace"]));
    assert_eq!(ask("secreto\n"), paths(&["fuera/dentro/secreto"]));
    let expected = paths(&["fuera/dentro/dos", "fuera/dentro/secreto", "fuera/uno"]);
    assert_eq!(ask("fuera/\n"), expected);
}

/// Los del usuario y los del repositorio dicen qué ignora git, y no qué se quiere copiar.
#[test]
fn los_demas_patrones_no_cuentan_como_pedidos() {
    let sandbox = Sandbox::new();
    let git = sandbox.git();
    let repo = sandbox.repo("repo");
    sandbox.commit(&repo, ".gitignore", "a.log\n!e.log\n");
    write(&repo, ".git/info/exclude", "b.log\nd.log\n");
    write(sandbox.path(), "míos", "c.log\n");
    let mine = sandbox.path().join("míos");
    sandbox.run(
        &repo,
        &["config", "core.excludesFile", mine.to_str().unwrap()],
    );
    for file in ["a.log", "b.log", "c.log", "d.log", "e.log"] {
        write(&repo, file, "");
    }
    let patterns = sandbox.path().join("qué copiar");
    fs::write(&patterns, "[c-e].log\n").unwrap();
    let mut found = git.ignored_matching(&repo, &patterns).unwrap();
    found.sort();
    assert_eq!(found, ["c.log", "d.log"].map(PathBuf::from));
}

#[test]
fn los_archivos_que_tiene() {
    let sandbox = Sandbox::new();
    let (repo, _) = repo(&sandbox);
    write(&repo, "nuevo", "");
    fs::remove_file(repo.join("c.txt")).unwrap();
    let files = Git::files(&sandbox.git(), &repo).unwrap();
    assert_eq!(files, ["c.txt", "dentro/a b.txt"].map(PathBuf::from));
}
