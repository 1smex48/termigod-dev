//! Lo que contesta cada consulta.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use tg_git::{Base, Change, ChangeKind, Distance, ErrorKind, Git, Head};

use crate::support::{Sandbox, write};

fn on(branch: &str, commit: &str) -> Head {
    Head {
        branch: Some(branch.to_owned()),
        commit: Some(commit.to_owned()),
    }
}

/// Lo que ha cambiado, en orden.
#[track_caller]
fn changes(sandbox: &Sandbox, dir: &Path) -> Vec<(PathBuf, ChangeKind)> {
    let mut all: Vec<_> = sandbox
        .git()
        .changes(dir)
        .unwrap()
        .into_iter()
        .map(|Change { path, kind }| (path, kind))
        .collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}

#[test]
fn un_repositorio_sin_commits() {
    let sandbox = Sandbox::new();
    let repo = sandbox.empty_repo("repo");
    let git = sandbox.git();
    assert_eq!(git.root(&repo).unwrap(), repo);
    let head = Head {
        branch: Some("main".to_owned()),
        commit: None,
    };
    assert_eq!(git.head(&repo).unwrap(), head);
    assert_eq!(git.changes(&repo).unwrap(), []);
    assert_eq!(git.branches(&repo).unwrap(), []);
    let worktrees = git.worktrees(&repo).unwrap();
    assert_eq!(worktrees.len(), 1);
    assert_eq!((&worktrees[0].path, &worktrees[0].head), (&repo, &head));
    // No hay con qué comparar, y tampoco si la otra rama sí existe.
    assert_eq!(git.distance(&repo, Base::Upstream).unwrap(), None);
    let other = sandbox.repo("otro");
    sandbox.run(&repo, &["fetch", "-q", other.to_str().unwrap(), "main:x"]);
    let base = Base::Ref("refs/heads/x");
    assert_eq!(git.distance(&repo, base).unwrap(), None);
}

#[test]
fn con_la_rama_suelta() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("repo");
    let commit = sandbox.commit(&repo, "b.txt", "dos\n");
    let git = sandbox.git();
    assert_eq!(git.head(&repo).unwrap(), on("main", &commit));
    sandbox.run(&repo, &["checkout", "-q", "--detach"]);
    let head = Head {
        branch: None,
        commit: Some(commit),
    };
    assert_eq!(git.head(&repo).unwrap(), head);
    assert_eq!(git.worktrees(&repo).unwrap()[0].head, head);
    assert_eq!(git.distance(&repo, Base::Upstream).unwrap(), None);
    // Con una rama sí se puede comparar.
    let base = Base::Ref("refs/heads/main");
    let same = Distance {
        ahead: 0,
        behind: 0,
    };
    assert_eq!(git.distance(&repo, base).unwrap(), Some(same));
}

#[test]
fn desde_una_subcarpeta_se_ve_el_repositorio_entero() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("repo");
    sandbox.commit(&repo, "dentro/más/b.txt", "dos\n");
    write(&repo, "nuevo.txt", "");
    let folder = repo.join("dentro").join("más");
    assert_eq!(sandbox.git().root(&folder).unwrap(), repo);
    let expected = [("nuevo.txt".into(), ChangeKind::Untracked)];
    assert_eq!(changes(&sandbox, &folder), expected);
}

#[test]
fn cada_clase_de_cambio() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("un repo con ñ");
    for file in ["b c.txt", "borrado.txt", "movido.txt", "preparado.txt"] {
        sandbox.commit(&repo, file, &format!("{file}\n"));
    }
    assert_eq!(changes(&sandbox, &repo), []);
    write(&repo, "b c.txt", "otra cosa\n");
    fs::remove_file(repo.join("borrado.txt")).unwrap();
    write(&repo, "preparado.txt", "otra cosa\n");
    sandbox.run(&repo, &["add", "preparado.txt"]);
    // Un cambio de nombre son dos cambios.
    sandbox.run(&repo, &["mv", "movido.txt", "adónde.txt"]);
    write(&repo, "ñandú nuevo.txt", "");
    // Lo que git ignora no es un cambio, y una carpeta nueva cuenta como uno.
    write(&repo, ".git/info/exclude", "*.log\n");
    write(&repo, "x.log", "");
    write(&repo, "zona/1.txt", "");
    write(&repo, "zona/2.txt", "");
    let expected = [
        ("adónde.txt", ChangeKind::Tracked),
        ("b c.txt", ChangeKind::Tracked),
        ("borrado.txt", ChangeKind::Tracked),
        ("movido.txt", ChangeKind::Tracked),
        ("preparado.txt", ChangeKind::Tracked),
        ("zona", ChangeKind::Untracked),
        ("ñandú nuevo.txt", ChangeKind::Untracked),
    ];
    assert_eq!(
        changes(&sandbox, &repo),
        expected.map(|(path, kind)| (PathBuf::from(path), kind))
    );
}

#[test]
fn un_conflicto() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("repo");
    sandbox.run(&repo, &["checkout", "-q", "-b", "otra"]);
    sandbox.commit(&repo, "a.txt", "otra\n");
    sandbox.run(&repo, &["checkout", "-q", "main"]);
    sandbox.commit(&repo, "a.txt", "main\n");
    let merge = sandbox.command(&repo, &["merge", "-q", "otra"]).output();
    assert!(!merge.unwrap().status.success());
    let expected = [("a.txt".into(), ChangeKind::Conflicted)];
    assert_eq!(changes(&sandbox, &repo), expected);
}

/// Windows no arranca ningún programa en una carpeta de más de 258 caracteres, y lo
/// que dice es que el nombre no vale.
#[cfg(windows)]
#[test]
fn una_carpeta_demasiado_larga_para_ejecutar_nada() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("repo");
    let long = repo.join("x".repeat(120)).join("y".repeat(120));
    fs::create_dir_all(&long).unwrap();
    let error = sandbox.git().root(&long).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Failed);
    let said = error.to_string();
    assert!(said.starts_with("la ruta «"), "{said}");
    assert!(
        said.ends_with("» es demasiado larga para ejecutar git en ella"),
        "{said}"
    );
}

/// Sin `core.longpaths`, git no abre en Windows una carpeta de más de 259 caracteres: lo
/// dice por la salida de errores, se la salta y acaba bien.
#[test]
fn lo_que_esta_en_una_ruta_larga_tambien_cuenta() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("repo");
    let long = ["x"; 3].map(|x| x.repeat(100)).join("/");
    write(&repo, &format!("{long}/nuevo.txt"), "");
    let untracked = [(
        long.split_once('/').unwrap().0.into(),
        ChangeKind::Untracked,
    )];
    assert_eq!(changes(&sandbox, &repo), untracked);
    let args = ["-c", "core.longpaths=true"];
    sandbox.run(&repo, &[&args[..], &["add", "-A"]].concat());
    let commit = ["commit", "-q", "-m", "larga"];
    sandbox.run(&repo, &[&args[..], &commit].concat());
    assert_eq!(changes(&sandbox, &repo), []);
    write(&repo, &format!("{long}/nuevo.txt"), "otra cosa");
    write(&repo, &format!("{long}/otro.txt"), "");
    let file = |name: &str| Path::new(&long).join(name).components().collect();
    let expected = [
        (file("nuevo.txt"), ChangeKind::Tracked),
        (file("otro.txt"), ChangeKind::Untracked),
    ];
    assert_eq!(changes(&sandbox, &repo), expected);
}

/// Quita o devuelve el permiso de leer una carpeta.
#[track_caller]
pub fn set_readable(folder: &Path, is_readable: bool) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if is_readable { 0o755 } else { 0o000 };
        fs::set_permissions(folder, fs::Permissions::from_mode(mode)).unwrap();
    }
    #[cfg(windows)]
    {
        // «Todos», que se llama distinto en cada idioma.
        let args = if is_readable {
            ["/remove:d", "*S-1-1-0"]
        } else {
            ["/deny", "*S-1-1-0:(RD)"]
        };
        let mut command = std::process::Command::new("icacls");
        assert!(
            command
                .arg(folder)
                .args(args)
                .output()
                .unwrap()
                .status
                .success()
        );
    }
}

/// Git avisa, sigue con lo demás y acaba bien. Decir que no hay cambios sería dejar que
/// alguien borrase la carpeta con ellos.
#[test]
fn una_carpeta_que_no_se_puede_abrir_no_es_que_no_haya_cambios() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("repo");
    let folder = repo.join("cerrada");
    write(&folder, "nuevo.txt", "");
    set_readable(&folder, false);
    // Quien lo puede todo la abre igual.
    let is_closed = fs::read_dir(&folder).is_err();
    let answer = sandbox.git().changes(&repo);
    set_readable(&folder, true);
    if !is_closed {
        return;
    }
    let error = answer.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Failed);
    assert_eq!(
        error.to_string(),
        "git no ha podido mirarlo todo: could not open directory 'cerrada/': Permission denied"
    );
}

/// De un archivo que sigue lo dice de otra forma.
#[cfg(unix)]
#[test]
fn ni_un_archivo_que_no_se_puede_mirar() {
    use std::os::unix::fs::PermissionsExt;
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("repo");
    sandbox.commit(&repo, "cerrada/b.txt", "dos\n");
    write(&repo, "cerrada/b.txt", "otra cosa\n");
    let folder = repo.join("cerrada");
    let set = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
    // Se puede leer qué hay, y nada más.
    set(0o444);
    let is_closed = fs::metadata(folder.join("b.txt")).is_err();
    let answer = sandbox.git().changes(&repo);
    set(0o755);
    if is_closed {
        let error = answer.unwrap_err();
        let expected = "git no ha podido mirarlo todo: cerrada/b.txt: Permission denied";
        assert_eq!(error.to_string(), expected);
    }
}

/// En Windows no se puede crear un archivo así, y en macOS solo el del salto.
#[cfg(unix)]
#[test]
fn nombres_con_saltos_de_linea_y_que_no_son_utf_8() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("con\nsalto");
    let mut names: Vec<&[u8]> = vec![b"dos\n1 .M l\xc3\xadneas"];
    if cfg!(target_os = "linux") {
        names.push(b"no \xff utf");
    }
    for name in &names {
        fs::write(repo.join(OsStr::from_bytes(name)), "").unwrap();
    }
    assert_eq!(sandbox.git().root(&repo).unwrap(), repo);
    let expected: Vec<_> = names
        .iter()
        .map(|name| (OsStr::from_bytes(name).into(), ChangeKind::Untracked))
        .collect();
    assert_eq!(changes(&sandbox, &repo), expected);
}

/// La configuración puede pedirle a git que calle cosas, y quien va a borrar una
/// carpeta tiene que saberlas.
#[test]
fn la_configuracion_no_esconde_cambios() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("repo");
    let module = sandbox.repo("módulo");
    sandbox.add_submodule(&repo, &module);
    assert_eq!(changes(&sandbox, &repo), []);
    for (name, value) in [
        ("status.showUntrackedFiles", "no"),
        ("submodule.sub.ignore", "all"),
        ("diff.ignoreSubmodules", "all"),
        // Estas añaden líneas que no son un archivo.
        ("status.showStash", "true"),
        ("status.branch", "true"),
        ("status.renames", "copies"),
    ] {
        sandbox.run(&repo, &["config", name, value]);
    }
    write(&repo, "a.txt", "guardado aparte\n");
    sandbox.run(&repo, &["stash", "-q"]);
    write(&repo, "nuevo.txt", "");
    sandbox.commit(&repo.join("sub"), "b.txt", "");
    let expected = [
        ("nuevo.txt".into(), ChangeKind::Untracked),
        ("sub".into(), ChangeKind::Tracked),
    ];
    assert_eq!(changes(&sandbox, &repo), expected);
}

#[test]
fn cuanto_adelanta_y_atrasa() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("repo");
    let git = sandbox.git();
    sandbox.run(&repo, &["checkout", "-q", "-b", "otra"]);
    sandbox.commit(&repo, "b.txt", "");
    sandbox.run(&repo, &["checkout", "-q", "-b", "tarea", "main"]);
    sandbox.commit(&repo, "c.txt", "");
    sandbox.commit(&repo, "d.txt", "");
    let distance = |base| git.distance(&repo, base).unwrap();
    let expected = Some(Distance {
        ahead: 2,
        behind: 1,
    });
    assert_eq!(distance(Base::Ref("refs/heads/otra")), expected);
    assert_eq!(distance(Base::Ref("refs/heads/no-está")), None);
    // Sin rama a la que siga no hay nada que decir.
    assert_eq!(distance(Base::Upstream), None);
    sandbox.run(&repo, &["branch", "-q", "-u", "otra"]);
    assert_eq!(distance(Base::Upstream), expected);
    // La que seguía ya no está.
    sandbox.run(&repo, &["branch", "-q", "-D", "otra"]);
    assert_eq!(distance(Base::Upstream), None);
}

/// Con un nombre corto, `--all` o `main` podrían ser otra cosa.
#[test]
fn para_comparar_hace_falta_el_nombre_entero() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("repo");
    for name in ["main", "--all", ""] {
        let error = sandbox.git().distance(&repo, Base::Ref(name)).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Failed);
        assert!(error.to_string().contains(&format!("«{name}»")), "{error}");
    }
}

#[test]
fn los_worktrees_y_uno_borrado_a_mano() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("repo");
    let commit = sandbox.run(&repo, &["rev-parse", "HEAD"]).trim().to_owned();
    let names = ["con espacios y ñ", "borrado", "cerrado", "suelto"];
    let paths = names.map(|name| sandbox.path().join(name));
    for (path, branch) in paths.iter().zip(["tarea/ñ", "b", "c", "--detach"]) {
        let path = path.to_str().unwrap();
        let args: &[_] = if branch.starts_with('-') {
            &[branch, path]
        } else {
            &["-b", branch, path]
        };
        sandbox.run(&repo, &[&["worktree", "add", "-q"], args].concat());
    }
    let [spaces, gone, locked, detached] = &paths;
    fs::remove_dir_all(gone).unwrap();
    let lock = ["worktree", "lock", "--reason", "en un\nUSB"];
    sandbox.run(&repo, &[&lock[..], &[locked.to_str().unwrap()]].concat());

    let git = sandbox.git();
    let all = git.worktrees(&repo).unwrap();
    let find = |path: &Path| all.iter().find(|worktree| worktree.path == path).unwrap();
    assert_eq!(all.len(), 5);
    // El principal es el primero, y el único.
    assert_eq!(all[0].path, repo);
    let main: Vec<_> = all.iter().filter(|worktree| worktree.is_main).collect();
    assert_eq!(main, [&all[0]]);
    assert_eq!(find(spaces).head, on("tarea/ñ", &commit));
    assert_eq!(find(detached).head.branch, None);
    assert_eq!(find(locked).locked.as_deref(), Some("en un\nUSB"));
    assert_eq!(find(gone).head, on("b", &commit));
    assert!(find(gone).prunable.is_some());
    for worktree in &all {
        assert_eq!(worktree.prunable.is_some(), worktree.path == *gone);
        assert_eq!(worktree.locked.is_some(), worktree.path == *locked);
        assert!(!worktree.is_bare);
    }

    // Desde uno se ven los mismos, y su raíz y su rama son las suyas.
    assert_eq!(git.worktrees(spaces).unwrap(), all);
    assert_eq!(git.root(spaces).unwrap(), *spaces);
    assert_eq!(git.head(spaces).unwrap(), on("tarea/ñ", &commit));
    // En el que ya no está no se puede preguntar.
    let error = git.head(gone).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NoFolder);
}

/// Git da la carpeta en la que guarda el submódulo, y no la de sus archivos.
#[test]
fn el_principal_de_un_submodulo_no_es_su_carpeta() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("repo");
    let module = sandbox.repo("módulo");
    sandbox.add_submodule(&repo, &module);
    let sub = repo.join("sub");
    let git = sandbox.git();
    assert_eq!(git.root(&sub).unwrap(), sub);
    let all = git.worktrees(&sub).unwrap();
    let data = repo.join(".git").join("modules").join("sub");
    assert_eq!((all.len(), &all[0].path), (1, &data));
    assert!(all[0].is_main && !all[0].is_bare);
}

#[test]
fn un_worktree_que_perdio_su_repositorio() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("repo");
    let worktree = sandbox.path().join("w");
    let path = worktree.to_str().unwrap();
    sandbox.run(&repo, &["worktree", "add", "-q", "-b", "b", path]);
    fs::rename(&repo, sandbox.path().join("movido")).unwrap();
    let error = sandbox.git().head(&worktree).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NotRepository, "{error}");
}

#[test]
fn las_ramas_de_aqui_y_las_de_fuera() {
    let sandbox = Sandbox::new();
    let from = sandbox.repo("origen");
    sandbox.run(&from, &["branch", "tarea/ñ"]);
    let clone = ["clone", "-q", "origen", "copia"];
    sandbox.run(sandbox.path(), &clone);
    let repo = sandbox.path().join("copia");
    sandbox.run(&repo, &["branch", "-q", "--no-track", "aquí"]);
    let commit = sandbox.run(&repo, &["rev-parse", "HEAD"]);
    let all = sandbox.git().branches(&repo).unwrap();
    assert!(all.iter().all(|branch| branch.commit == commit.trim()));
    // `origin/HEAD` no es una rama, sino otro nombre de una.
    let seen: Vec<_> = all
        .iter()
        .map(|branch| {
            (
                branch.name(),
                branch.is_remote(),
                branch.upstream.as_deref(),
            )
        })
        .collect();
    let expected = [
        ("aquí", false, None),
        ("main", false, Some("refs/remotes/origin/main")),
        ("origin/main", true, None),
        ("origin/tarea/ñ", true, None),
    ];
    assert_eq!(seen, expected);
    assert_eq!(all[0].full_name, "refs/heads/aquí");
}

/// Una rama estropeada, por ejemplo por un apagón, no impide ver las demás.
#[test]
fn una_rama_estropeada_no_sale() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("repo");
    sandbox.run(&repo, &["branch", "rota"]);
    write(&repo, ".git/refs/heads/rota", "");
    let all = sandbox.git().branches(&repo).unwrap();
    let names: Vec<_> = all.iter().map(|branch| branch.name()).collect();
    assert_eq!(names, ["main"]);
}

/// Hasta dónde se busca un repositorio lo dice quien abrió la app.
#[test]
fn no_se_busca_mas_arriba_de_lo_que_se_diga() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("repo");
    let folder = sandbox.folder("repo/dentro");
    assert_eq!(sandbox.git().root(&folder).unwrap(), repo);
    let env = sandbox.env(&[("GIT_CEILING_DIRECTORIES", repo.as_os_str())]);
    let error = Git::find(env).unwrap().root(&folder).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NotRepository);
}

#[test]
fn lo_que_no_es_un_repositorio() {
    let sandbox = Sandbox::new();
    let git = sandbox.git();
    let folder = sandbox.folder("nada");
    let error = git.root(&folder).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NotRepository);
    let said = format!(
        "«{}» no está en ningún repositorio de git",
        folder.display()
    );
    assert_eq!(error.to_string(), said);
    assert_eq!(git.changes(&folder).unwrap_err(), error);

    let missing = sandbox.path().join("no está");
    for missing in [&missing, Path::new("."), Path::new("")] {
        let error = git.root(missing).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::NoFolder);
        assert!(
            error.to_string().starts_with("no existe la carpeta «"),
            "{error}"
        );
    }
}

/// Puede venir dentro de otro, como un archivo más, y con su propia configuración.
#[test]
fn un_repositorio_sin_archivos_no_vale_pero_sus_worktrees_si() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("repo");
    let bare = repo.join("datos.git");
    let to = bare.to_str().unwrap();
    sandbox.run(&repo, &["clone", "-q", "--bare", ".", to]);
    let git = sandbox.git();
    for error in [git.root(&bare).unwrap_err(), git.head(&bare).unwrap_err()] {
        assert_eq!(error.kind(), ErrorKind::NotRepository);
        assert!(error.to_string().contains("no tiene archivos"), "{error}");
    }
    let worktree = sandbox.path().join("w");
    let path = worktree.to_str().unwrap();
    sandbox.run(&bare, &["worktree", "add", "-q", "-b", "b", path]);
    let all = git.worktrees(&worktree).unwrap();
    assert_eq!((&all[0].path, all[0].is_bare), (&bare, true));
    assert_eq!((&all[1].path, all[1].is_bare), (&worktree, false));
    assert_eq!(git.changes(&worktree).unwrap(), []);
}

/// Un `git status` corriente guarda en el índice lo que ha averiguado, y para eso lo
/// bloquea: si un agente hace un commit en ese momento, le falla.
#[test]
fn ninguna_consulta_toca_el_indice() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo("repo");
    let (index, lock) = (repo.join(".git/index"), repo.join(".git/index.lock"));
    // Con otra fecha y lo mismo dentro, git quiere apuntar la fecha nueva.
    let touch = || {
        let file = fs::File::options()
            .write(true)
            .open(repo.join("a.txt"))
            .unwrap();
        let before = SystemTime::now() - Duration::from_secs(3600);
        file.set_modified(before).unwrap();
    };
    touch();
    let before = fs::read(&index).unwrap();
    let git = sandbox.git();
    let ask = || {
        git.root(&repo).unwrap();
        git.head(&repo).unwrap();
        assert_eq!(git.changes(&repo).unwrap(), []);
        git.worktrees(&repo).unwrap();
        git.branches(&repo).unwrap();
        let base = Base::Ref("refs/heads/main");
        git.distance(&repo, base).unwrap().unwrap();
    };
    ask();
    assert!(!lock.exists());
    assert_eq!(fs::read(&index).unwrap(), before);
    // Con el índice bloqueado por otro, contestan igual y no se lo quitan.
    fs::write(&lock, "de otro").unwrap();
    ask();
    assert_eq!(fs::read(&lock).unwrap(), b"de otro");
    fs::remove_file(&lock).unwrap();
    assert_eq!(fs::read(&index).unwrap(), before);
    // Para estar seguros de que el test lo notaría.
    sandbox.run(&repo, &["status"]);
    assert_ne!(fs::read(&index).unwrap(), before);
}
