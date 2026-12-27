//! Crear uno, y lo que ya había.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::Duration;

use tg_git::{Base, Distance};
use tg_worktree::{Error, RemoveMode, State, TaskSpec, Warning, WorktreeProvider};

use crate::support::{Sandbox, link_folder, read, task, tree, write};

#[test]
fn uno_nuevo_tiene_su_carpeta_y_su_rama() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let worktrees = sandbox.worktrees();
    // Desde una subcarpeta es lo mismo.
    let created = sandbox.create(&sandbox.folder("Mi repo ñ/src"), "Arreglar el menú 🚀");
    assert_eq!(created.id.repo, repo);
    assert_eq!(created.branch, "termigod/arreglar-el-menu");
    assert_eq!((&created.warnings[..], &created.prepared), (&[][..], &None));
    let path = &created.id.path;
    let inside: Vec<_> = path.strip_prefix(sandbox.root()).unwrap().iter().collect();
    assert_eq!(inside[1], "arreglar-el-menu");
    let container = inside[0].to_str().unwrap();
    assert!(container.starts_with("mi-repo-n-"), "{container}");
    assert_eq!(read(path, "a.txt"), "uno\n");
    assert_eq!(worktrees.changes(&created.id).unwrap(), []);

    // La rama de la que sale no se mueve, y la suya avanza sola.
    sandbox.commit(path, "b.txt", "dos\n");
    let base = Base::Ref("refs/heads/main");
    let status = worktrees.status(&created.id, base).unwrap();
    assert_eq!(status.head.branch.as_deref(), Some(created.branch.as_str()));
    let ahead = Distance {
        ahead: 1,
        behind: 0,
    };
    assert_eq!(status.distance, Some(ahead));
    let head = sandbox.git().head(&repo).unwrap();
    assert_eq!(head.commit, Some(created.commit));

    let listed = worktrees.list(&repo).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, created.id);
    assert_eq!(listed[0].state, State::Ready);
    assert_eq!(listed[0].head, status.head);
}

#[test]
fn dos_con_el_mismo_nombre_se_numeran() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let all = ["Menú", "menu", "MENÚ!"].map(|name| sandbox.create(&repo, name));
    let branches = all.each_ref().map(|created| created.branch.as_str());
    assert_eq!(
        branches,
        ["termigod/menu", "termigod/menu-2", "termigod/menu-3"]
    );
    for created in &all {
        let folder = created.id.path.file_name().unwrap().to_str().unwrap();
        assert_eq!(created.branch, format!("termigod/{folder}"));
    }
}

/// Cada uno con su `Worktrees`, como dos apps.
#[test]
fn varios_a_la_vez_no_se_pisan() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let all: Vec<_> = thread::scope(|scope| {
        let threads: Vec<_> = (0..5)
            .map(|_| scope.spawn(|| sandbox.create(&repo, "menu")))
            .collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    });
    let branches: BTreeSet<_> = all.iter().map(|created| &created.branch).collect();
    let paths: BTreeSet<_> = all.iter().map(|created| &created.id.path).collect();
    assert_eq!((branches.len(), paths.len()), (5, 5));
    for created in &all {
        assert_eq!(read(&created.id.path, "a.txt"), "uno\n");
        assert_eq!(sandbox.worktrees().changes(&created.id).unwrap(), []);
    }
}

/// Si otra app está creando una, se espera, y se mira lo que hay después y no antes.
#[test]
fn se_espera_a_la_otra_app() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let first = sandbox.create(&repo, "x");
    let container = first.id.path.parent().unwrap().file_name().unwrap();
    let turn = fs::File::open(sandbox.root().join(".uso").join(container)).unwrap();
    turn.lock().unwrap();
    let second = thread::scope(|scope| {
        let creating = scope.spawn(|| sandbox.create(&repo, "y"));
        thread::sleep(Duration::from_millis(500));
        assert!(!creating.is_finished());
        assert_eq!(sandbox.worktrees().list(&repo).unwrap().len(), 1);
        sandbox.commit(&first.id.path, "b.txt", "");
        sandbox.run(&first.id.path, &["branch", "termigod/y"]);
        turn.unlock().unwrap();
        creating.join().unwrap()
    });
    assert_eq!(second.branch, "termigod/y-2");
}

/// Los que Windows no deja usar en una carpeta, o git en una rama.
#[test]
fn cualquier_nombre_vale() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    for (name, expected) in [
        ("CON", "termigod/tarea-con"),
        ("", "termigod/tarea"),
        ("🚀", "termigod/tarea-2"),
    ] {
        let created = sandbox.create(&repo, name);
        assert_eq!(created.branch, expected);
        assert_eq!(read(&created.id.path, "a.txt"), "uno\n");
    }
}

#[test]
fn sin_commits_se_dice_y_no_se_toca_el_disco() {
    let sandbox = Sandbox::new();
    let repo = sandbox.empty_repo("repo");
    let error = sandbox.try_create(&repo, "x").unwrap_err();
    assert_eq!(error, Error::NoCommits);
    assert!(!sandbox.root().exists());
    // Ni en una carpeta que no es un repositorio.
    let error = sandbox.try_create(&sandbox.folder("nada"), "x");
    assert!(matches!(error, Err(Error::Git(_))), "{error:?}");
}

#[test]
fn sale_de_la_rama_que_se_diga() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    sandbox.run(&repo, &["checkout", "-q", "-b", "otra"]);
    let commit = sandbox.commit(&repo, "b.txt", "dos\n");
    sandbox.run(&repo, &["checkout", "-q", "main"]);
    let create = |from: &str| {
        let task = TaskSpec {
            from: Some(from.to_owned()),
            ..task("x")
        };
        let stop = AtomicBool::new(false);
        sandbox.worktrees().create(&repo, &task, &stop)
    };
    let created = create("refs/heads/otra").unwrap();
    assert_eq!(created.commit, commit);
    assert_eq!(read(&created.id.path, "b.txt"), "dos\n");
    for wrong in ["refs/heads/nada", "otra", "--detach", "HEAD"] {
        assert_eq!(
            create(wrong).unwrap_err(),
            Error::NoBranch(wrong.to_owned())
        );
    }
}

/// Una rama que dejó un intento que falló es como si no estuviera. Una con algo, no.
#[test]
fn una_rama_que_ya_esta() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let old = sandbox.run(&repo, &["rev-parse", "HEAD"]);
    sandbox.commit(&repo, "b.txt", "dos\n");
    for branch in [
        "termigod/libre",
        "Termigod/Mayusculas",
        "termigod/dentro/de",
    ] {
        sandbox.run(&repo, &["branch", branch]);
    }
    sandbox.run(&repo, &["branch", "termigod/vieja", old.trim()]);
    let aside = sandbox.path().join("aparte");
    let args = ["worktree", "add", "-q", "-b", "termigod/usada"];
    sandbox.run(&repo, &[&args[..], &[aside.to_str().unwrap()]].concat());
    for (name, expected) in [
        ("libre", "termigod/libre"),
        // Ya la tiene el de antes.
        ("libre", "termigod/libre-2"),
        ("mayusculas", "termigod/mayusculas-2"),
        ("dentro", "termigod/dentro-2"),
        ("vieja", "termigod/vieja-2"),
        // La tiene alguien en otra carpeta.
        ("usada", "termigod/usada-2"),
    ] {
        assert_eq!(sandbox.create(&repo, name).branch, expected);
    }
    let vieja = sandbox.run(&repo, &["rev-parse", "termigod/vieja"]);
    assert_eq!(vieja, old);
}

/// A un clon parcial le faltan archivos, y git lo dice cuando la carpeta ya está hecha.
#[test]
fn si_git_falla_a_medias_solo_queda_la_rama() {
    let sandbox = Sandbox::new();
    let origin = sandbox.repo();
    sandbox.run(&origin, &["config", "uploadpack.allowFilter", "true"]);
    let url = format!("file://{}", origin.to_str().unwrap().replace('\\', "/"));
    let args = [
        "clone",
        "-q",
        "--no-checkout",
        "--filter=blob:none",
        &url,
        "clon",
    ];
    sandbox.run(sandbox.path(), &args);
    let repo = sandbox.path().join("clon");
    let error = sandbox.try_create(&repo, "x").unwrap_err();
    assert!(error.to_string().contains("es un clon parcial"), "{error}");
    let worktrees = sandbox.worktrees();
    assert_eq!(worktrees.list(&repo).unwrap(), []);
    // Con los archivos ya sale, y con la misma rama.
    sandbox.run(&repo, &["checkout", "-q", "main"]);
    let created = sandbox.create(&repo, "x");
    assert_eq!(created.branch, "termigod/x");
    assert_eq!(read(&created.id.path, "a.txt"), "uno\n");
}

/// Con un nombre que es de una rama y de una etiqueta, git suele preferir la etiqueta.
#[test]
fn una_etiqueta_que_se_llama_igual_no_engana() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    sandbox.run(&repo, &["tag", "termigod/x"]);
    let commit = sandbox.commit(&repo, "b.txt", "dos\n");
    sandbox.run(&repo, &["branch", "termigod/x"]);
    let created = sandbox.create(&repo, "x");
    assert_eq!(created.commit, commit);
    assert_eq!(read(&created.id.path, "b.txt"), "dos\n");
}

#[test]
fn una_rama_que_se_llama_termigod_se_dice() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    sandbox.run(&repo, &["branch", "Termigod"]);
    let error = sandbox.try_create(&repo, "x").unwrap_err();
    assert_eq!(error, Error::NameTaken("Termigod".to_owned()));
    assert!(!sandbox.root().exists());
}

/// Quitarla no hace nada: git la olvida solo, y puede que alguien la haya movido.
#[test]
fn una_que_alguien_ha_borrado_a_mano() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let created = sandbox.create(&repo, "x");
    drop(created.in_use);
    fs::remove_dir_all(&created.id.path).unwrap();
    let states = || {
        let listed = sandbox.worktrees().list(&repo).unwrap();
        listed.iter().map(|one| one.state).collect::<Vec<_>>()
    };
    assert_eq!(states(), [State::Missing]);
    let removed = sandbox.worktrees().remove(&created.id, &RemoveMode::Safe);
    assert_eq!(removed, Ok(()));
    assert_eq!(states(), [State::Missing]);
    assert_eq!(sandbox.create(&repo, "x").branch, "termigod/x-2");
}

/// Git no olvida nunca una cerrada, y así se queda una que murió a medias.
#[test]
fn una_a_medias_que_alguien_ha_borrado_a_mano() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let created = sandbox.unused(&repo, "x");
    let path = &created.id.path;
    let lock = |reason: &str| {
        let path = path.to_str().unwrap();
        sandbox.run(&repo, &["worktree", "lock", "--reason", reason, path]);
    };
    let worktrees = sandbox.worktrees();
    let left_after = || {
        worktrees.remove(&created.id, &RemoveMode::Safe).unwrap();
        sandbox.run(&repo, &["worktree", "prune", "--expire=now"]);
        worktrees.list(&repo).unwrap().len()
    };
    // La que ha cerrado el usuario se queda como está.
    lock("es mía");
    fs::remove_dir_all(path).unwrap();
    assert_eq!(left_after(), 1);
    sandbox.run(&repo, &["worktree", "unlock", path.to_str().unwrap()]);
    lock("Termigod lo está preparando");
    // Puede que otra app la esté creando ahora mismo, y que git no haya hecho todavía la carpeta.
    let name = |path: &Path| path.file_name().unwrap().to_str().unwrap().to_owned();
    let used = format!("{}.{}", name(path.parent().unwrap()), name(path));
    let used = fs::File::open(sandbox.root().join(".uso").join(used)).unwrap();
    used.lock().unwrap();
    let error = worktrees.remove(&created.id, &RemoveMode::Safe);
    assert_eq!(error, Err(Error::InUse(path.clone())));
    used.unlock().unwrap();
    assert_eq!(left_after(), 0);
    // Y sin el repositorio tampoco hay nada que hacer.
    fs::rename(&repo, sandbox.path().join("movido")).unwrap();
    worktrees.remove(&created.id, &RemoveMode::Safe).unwrap();
}

/// En la lista están los de Termigod, y no los que haya hecho el usuario.
#[test]
fn los_de_otra_carpeta_no_salen() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let created = sandbox.create(&repo, "x");
    for (branch, path) in [
        ("fuera", sandbox.path().join("a mano")),
        ("dentro", sandbox.root().join("a mano")),
        ("muy-dentro", created.id.path.join("fuera/otra")),
    ] {
        let args = ["worktree", "add", "-q", "-b", branch];
        sandbox.run(&repo, &[&args[..], &[path.to_str().unwrap()]].concat());
    }
    let listed = sandbox.worktrees().list(&repo).unwrap();
    let paths: Vec<_> = listed.iter().map(|one| &one.id.path).collect();
    assert_eq!(paths, [&created.id.path]);
}

/// Sus carpetas están vacías, y quien trabaje ahí tiene que saberlo.
#[test]
fn se_dice_si_hay_submodulos() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    sandbox.add_submodule(&repo);
    let created = sandbox.create(&repo, "x");
    assert_eq!(created.warnings, [Warning::Submodules]);
    let text = created.warnings[0].to_string();
    assert!(text.contains("`git submodule update --init`"), "{text}");
    // Al quitar el último, git deja el archivo en blanco.
    sandbox.run(&repo, &["rm", "-q", "sub"]);
    sandbox.run(&repo, &["commit", "-q", "-m", "sin sub"]);
    assert!(repo.join(".gitmodules").exists());
    assert_eq!(sandbox.create(&repo, "x").warnings, []);
}

/// Como si la app hubiera muerto justo después de que git creara la carpeta.
#[test]
fn una_que_quedo_a_medias_se_ve_y_no_estorba() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let first = sandbox.create(&repo, "x");
    drop(first.in_use);
    let worktrees = sandbox.worktrees();
    let path = first.id.path.to_str().unwrap();
    let reason = "Termigod lo está preparando";
    sandbox.run(&repo, &["worktree", "lock", "--reason", reason, path]);
    fs::remove_file(first.id.path.join("a.txt")).unwrap();
    let states = || worktrees.list(&repo).unwrap()[0].state;
    assert_eq!(states(), State::Unfinished);
    let second = sandbox.create(&repo, "x");
    assert_eq!(second.branch, "termigod/x-2");
    // Quitarla es como cualquier otra: se dice lo que hay.
    let error = worktrees.remove(&first.id, &RemoveMode::Safe);
    let Err(Error::WouldLose(losses)) = error else {
        panic!("{error:?}");
    };
    assert_eq!(states(), State::Unfinished);
    let mode = RemoveMode::Discard(losses);
    worktrees.remove(&first.id, &mode).unwrap();
    assert!(!first.id.path.exists());
    assert_eq!(worktrees.list(&repo).unwrap()[0].id, second.id);
}

#[test]
fn una_carpeta_vacia_se_usa_y_una_con_algo_no() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let first = sandbox.create(&repo, "x");
    let container = first.id.path.parent().unwrap();
    fs::create_dir(container.join("vacia")).unwrap();
    write(container, "llena/mío.txt", "mío");
    assert_eq!(sandbox.create(&repo, "vacía").branch, "termigod/vacia");
    assert_eq!(sandbox.create(&repo, "llena").branch, "termigod/llena-2");
    assert_eq!(read(container, "llena/mío.txt"), "mío");
}

/// Quien quiera ejecutarlo tiene la orden de preparación.
#[test]
fn se_dice_lo_que_no_se_ha_ejecutado() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    write(&repo, ".git/hooks/post-checkout", "#!/bin/sh\nexit 0\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let hook = repo.join(".git/hooks/post-checkout");
        fs::set_permissions(hook, fs::Permissions::from_mode(0o755)).unwrap();
    }
    sandbox.run(&repo, &["config", "filter.secreto.smudge", "cat"]);
    let attributes = "a.txt filter=secreto\n*.bin filter=lfs\n";
    sandbox.commit(&repo, ".gitattributes", attributes);
    sandbox.commit(
        &repo,
        "x.bin",
        "version https://git-lfs.github.com/spec/v1\n",
    );
    let created = sandbox.create(&repo, "x");
    let expected = [
        Warning::SkippedHook,
        Warning::LfsPointers,
        Warning::SkippedFilters(vec!["secreto".to_owned()]),
    ];
    assert_eq!(created.warnings, expected);
    let texts = created.warnings.iter().map(Warning::to_string);
    let texts = texts.collect::<Vec<_>>().join("\n");
    for text in ["`git hook run", "`git lfs pull`", "secreto"] {
        assert!(texts.contains(text), "{texts}");
    }
}

/// Lo que git creara iría a parar al otro lado.
#[test]
fn por_un_enlace_no_se_crea() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let created = sandbox.create(&repo, "x");
    let container = created.id.path.parent().unwrap().to_owned();
    drop(created);
    fs::rename(&container, sandbox.path().join("aparte")).unwrap();
    let outside = sandbox.folder("de otro");
    link_folder(&container, &outside);
    let error = sandbox.try_create(&repo, "y").unwrap_err();
    assert!(error.to_string().contains("es un enlace"), "{error}");
    assert_eq!(tree(&outside), []);
}

/// La raíz sí puede serlo: es del usuario, que la habrá movido a otro disco.
#[test]
fn la_raiz_puede_ser_un_enlace() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let real = sandbox.folder("otro disco");
    link_folder(&sandbox.root(), &real);
    let created = sandbox.create(&repo, "x");
    assert!(created.id.path.starts_with(&real), "{:?}", created.id.path);
    drop(created.in_use);
    let worktrees = sandbox.worktrees();
    assert_eq!(worktrees.list(&repo).unwrap().len(), 1);
    worktrees.remove(&created.id, &RemoveMode::Safe).unwrap();
    assert!(!created.id.path.exists());
}

#[test]
fn una_raiz_que_no_vale_se_dice() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    write(sandbox.path(), "archivo", "");
    let stop = AtomicBool::new(false);
    for root in [
        Path::new("relativa").to_owned(),
        sandbox.path().join("archivo"),
    ] {
        let worktrees = sandbox.worktrees_in(root, &[]);
        let error = worktrees.create(&repo, &task("x"), &stop).unwrap_err();
        assert!(
            matches!(error, Error::Root(..) | Error::Disk(..)),
            "{error:?}"
        );
    }
    assert!(!Path::new("relativa").exists());
}
