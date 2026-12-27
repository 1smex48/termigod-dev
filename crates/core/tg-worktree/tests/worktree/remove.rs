//! Quitar uno, que es donde se puede perder trabajo.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::{Duration, Instant};

use tg_worktree::{Error, Loss, Losses, RemoveMode, WorktreeId, WorktreeProvider};

use crate::support::{LIMIT, Sandbox, link_folder, read, task, tree, write};

#[test]
fn uno_sin_nada_que_perder_se_quita_y_su_rama_se_queda() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let created = sandbox.create(&repo, "x");
    let path = &created.id.path;
    let commit = sandbox.commit(path, "b.txt", "dos\n");
    drop(created.in_use);
    let worktrees = sandbox.worktrees();
    worktrees.remove(&created.id, &RemoveMode::Safe).unwrap();
    // Ni la carpeta del repositorio, que se ha quedado vacía.
    assert!(!path.parent().unwrap().exists());
    assert_eq!(worktrees.list(&repo).unwrap(), []);
    let kept = sandbox.run(&repo, &["rev-parse", &created.branch]);
    assert_eq!(kept.trim(), commit);
    // Otra vez no es un error.
    worktrees.remove(&created.id, &RemoveMode::Safe).unwrap();
}

/// De una en una, y con todas a la vez.
#[test]
fn si_se_pierde_algo_se_dice_y_no_se_quita() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let created = sandbox.create(&repo, "x");
    let path = created.id.path.clone();
    let git = |args: &[&str]| sandbox.run(&path, args);
    let mut created = created;
    // Mientras se usa no se llega ni a mirar.
    let in_use = Error::InUse(path.clone());
    let worktrees = sandbox.worktrees();
    assert_eq!(
        worktrees.remove(&created.id, &RemoveMode::Safe),
        Err(in_use)
    );
    created.in_use = tg_worktree::InUse::nothing();

    let mut expected = Vec::new();
    write(&path, "a.txt", "otra cosa\n");
    expected.push(Loss::Changed("a.txt".into()));
    assert_eq!(sandbox.losses(&created), expected);
    write(&path, "nueva/b.txt", "");
    expected.push(Loss::New("nueva".into()));
    assert_eq!(sandbox.losses(&created), expected);
    // Esto lo borraría `git worktree remove` sin decir nada.
    write(&path, "x.log", "");
    expected.push(Loss::Ignored("x.log".into()));
    assert_eq!(sandbox.losses(&created), expected);
    git(&["update-index", "--assume-unchanged", ".gitignore"]);
    write(&path, ".gitignore", "*.log\n.env*\nfuera/\n# mío\n");
    expected.push(Loss::Unwatched(".gitignore".into()));
    assert_eq!(sandbox.losses(&created), expected);
    // Un commit que no es de ninguna rama.
    git(&["checkout", "-q", "--detach"]);
    git(&["commit", "-q", "--allow-empty", "-m", "suelto"]);
    let commit = git(&["rev-parse", "HEAD"]).trim().to_owned();
    expected.push(Loss::Commit(commit.clone()));
    assert_eq!(sandbox.losses(&created), expected);
    let text = Error::WouldLose(sandbox.refused(&created)).to_string();
    assert!(text.contains("«a.txt», con cambios sin guardar"), "{text}");

    // Algo que aparece después de que el usuario lo haya visto vuelve a pararlo.
    let accepted = sandbox.accept(&created);
    write(&path, "otra.txt", "");
    expected.insert(2, Loss::New("otra.txt".into()));
    let error = worktrees.remove(&created.id, &accepted).unwrap_err();
    assert_eq!(error, Error::WouldLose(sandbox.refused(&created)));
    assert_eq!(sandbox.losses(&created), expected);
    assert_eq!(read(&path, "a.txt"), "otra cosa\n");

    let accepted = sandbox.accept(&created);
    worktrees.remove(&created.id, &accepted).unwrap();
    assert!(!path.exists());
    // Y el del repositorio sigue como estaba.
    assert_eq!(read(&repo, "a.txt"), "uno\n");
}

/// Los commits hechos dentro de un submódulo se guardan con el worktree, y git los borra con él.
#[test]
fn un_submodulo_iniciado_no_se_borra_sin_decirlo() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let module = sandbox.add_submodule(&repo);

    // Sin iniciar no hay nada dentro.
    let mut created = sandbox.create(&repo, "x");
    created.in_use = tg_worktree::InUse::nothing();
    let worktrees = sandbox.worktrees();
    worktrees.remove(&created.id, &RemoveMode::Safe).unwrap();

    let mut created = sandbox.create(&repo, "y");
    created.in_use = tg_worktree::InUse::nothing();
    let path = &created.id.path;
    sandbox.submodule(path, &["update", "--init"]);
    assert_eq!(sandbox.worktrees().changes(&created.id).unwrap(), []);
    let losses = sandbox.losses(&created);
    assert_eq!(losses, [Loss::Submodule("sub".into())]);
    let mode = sandbox.accept(&created);
    worktrees.remove(&created.id, &mode).unwrap();
    assert!(!path.exists());
    assert!(module.join("m.txt").exists());
}

/// Con la carpeta a medio mirar no se quita ni diciendo que sí a todo.
#[test]
fn si_git_no_puede_mirarlo_no_se_quita() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let mut created = sandbox.create(&repo, "x");
    created.in_use = tg_worktree::InUse::nothing();
    let path = &created.id.path;
    let index = sandbox.run(path, &["rev-parse", "--git-path", "index"]);
    let index = path.join(index.trim());
    fs::write(index, "esto no es un índice, y es bastante largo").unwrap();
    let before = tree(path);
    for mode in [RemoveMode::Safe, RemoveMode::Discard(Losses::default())] {
        let error = sandbox.worktrees().remove(&created.id, &mode);
        assert!(matches!(error, Err(Error::Git(_))), "{error:?}");
        assert_eq!(tree(path), before);
    }
}

#[test]
fn lo_que_sigue_igual_en_el_repositorio_no_se_pierde() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    write(&repo, ".worktreeinclude", ".env\nfuera/\n");
    write(&repo, ".env", "CLAVE=1\n");
    write(&repo, "fuera/dentro/a", "a");
    write(&repo, "fuera/b", "");
    let mut created = sandbox.create(&repo, "x");
    created.in_use = tg_worktree::InUse::nothing();
    let path = &created.id.path;
    assert_eq!(read(path, "fuera/dentro/a"), "a");

    write(path, ".env", "CLAVE=2\n");
    assert_eq!(sandbox.losses(&created), [Loss::Ignored(".env".into())]);
    write(path, ".env", "CLAVE=1\n");
    write(path, "fuera/dentro/nuevo", "");
    assert_eq!(sandbox.losses(&created), [Loss::Ignored("fuera".into())]);
    fs::remove_file(path.join("fuera/dentro/nuevo")).unwrap();
    // El del repositorio es un enlace al de aquí: si se borra este no queda ninguno.
    fs::remove_dir_all(repo.join("fuera")).unwrap();
    link_folder(&repo.join("fuera"), &path.join("fuera"));
    assert_eq!(sandbox.losses(&created), [Loss::Ignored("fuera".into())]);
    let unlink = |link: PathBuf| fs::remove_dir(&link).or_else(|_| fs::remove_file(&link));
    unlink(repo.join("fuera")).unwrap();
    write(&repo, "fuera/dentro/a", "a");
    write(&repo, "fuera/b", "");
    write(&repo, "fuera/más", "");

    // Lo mismo con un archivo suelto.
    write(path, "src/x.log", "");
    link_folder(&repo.join("src"), &path.join("src"));
    let expected = [Loss::Ignored("src/x.log".into())];
    assert_eq!(sandbox.losses(&created), expected);
    unlink(repo.join("src")).unwrap();
    write(&repo, "src/x.log", "");

    let worktrees = sandbox.worktrees();
    worktrees.remove(&created.id, &RemoveMode::Safe).unwrap();
    assert!(!path.exists());
    assert_eq!(read(&repo, ".env"), "CLAVE=1\n");
}

/// Cada `Worktrees` es como otra app.
#[test]
fn mientras_alguien_lo_use_no_se_quita() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let created = sandbox.create(&repo, "x");
    let id = &created.id;
    let remove = || sandbox.worktrees().remove(id, &RemoveMode::Safe);
    let in_use = Err(Error::InUse(id.path.clone()));
    assert_eq!(remove(), in_use);
    // Dos sesiones en la misma carpeta.
    let other = sandbox.worktrees().take(id).unwrap();
    drop(created.in_use);
    assert_eq!(remove(), in_use);
    drop(other);
    assert_eq!(remove(), Ok(()));
    // Y en una que no está no se puede empezar ninguna.
    let error = sandbox.worktrees().take(id).unwrap_err();
    assert!(matches!(error, Error::NotOurs(..)), "{error:?}");
}

/// Si otra app está creando o quitando otra, se espera, y lo que haya se mira después.
#[test]
fn se_espera_a_la_otra_app_antes_de_mirar() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let created = sandbox.create(&repo, "x");
    drop(created.in_use);
    let path = &created.id.path;
    let container = path.parent().unwrap().file_name().unwrap();
    let turn = fs::File::open(sandbox.root().join(".uso").join(container)).unwrap();
    turn.lock().unwrap();
    let removed = thread::scope(|scope| {
        let worktrees = sandbox.worktrees();
        let id = &created.id;
        let removing = scope.spawn(move || worktrees.remove(id, &RemoveMode::Safe));
        thread::sleep(Duration::from_millis(500));
        assert!(!removing.is_finished());
        write(path, "nuevo.txt", "");
        turn.unlock().unwrap();
        removing.join().unwrap()
    });
    let Err(Error::WouldLose(losses)) = removed else {
        panic!("{removed:?}");
    };
    let losses: Vec<_> = losses.iter().collect();
    assert_eq!(losses, [&Loss::New("nuevo.txt".into())]);
}

/// Y mientras se mira y se quita, las demás apps esperan.
#[test]
fn el_turno_dura_hasta_que_se_ha_quitado() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let created = sandbox.unused(&repo, "x");
    let path = &created.id.path;
    // Un filtro del usuario, que git ejecuta al mirar los cambios, y que espera a que se le diga.
    let folder = sandbox.path().to_str().unwrap().replace('\\', "/");
    let filter = format!(
        "touch '{folder}/mirando'; until [ -e '{folder}/sigue' ]; do sleep 0.05; done; cat"
    );
    let config = sandbox.path().join("vacío");
    let config = config.to_str().unwrap();
    let args = ["config", "--file", config, "filter.lento.clean", &filter];
    sandbox.run(&repo, &args);
    write(&repo, ".git/info/attributes", "a.txt filter=lento\n");
    // Con el mismo tamaño y otra fecha, tiene que abrirlo.
    write(path, "a.txt", "uno\n");
    let container = path.parent().unwrap().file_name().unwrap();
    let turn = fs::File::open(sandbox.root().join(".uso").join(container)).unwrap();
    let removed = thread::scope(|scope| {
        let removing = scope.spawn(|| sandbox.worktrees().remove(&created.id, &RemoveMode::Safe));
        let start = Instant::now();
        while !sandbox.path().join("mirando").exists() {
            assert!(start.elapsed() < LIMIT && !removing.is_finished());
            thread::sleep(Duration::from_millis(20));
        }
        let is_free = turn.try_lock().is_ok();
        let taken = sandbox.worktrees().take(&created.id);
        write(sandbox.path(), "sigue", "");
        assert!(!is_free);
        assert_eq!(taken.unwrap_err(), Error::InUse(path.clone()));
        removing.join().unwrap()
    });
    assert_eq!(removed, Ok(()));
}

/// No poder saberlo no es que esté en alguna rama.
#[test]
fn si_no_se_sabe_de_quien_es_un_commit_no_se_quita() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let created = sandbox.unused(&repo, "x");
    let path = &created.id.path;
    sandbox.run(path, &["checkout", "-q", "--detach"]);
    // Una rama de un commit que no está.
    write(
        &repo,
        ".git/refs/heads/rota",
        &format!("{}\n", "1".repeat(40)),
    );
    let error = sandbox.worktrees().remove(&created.id, &RemoveMode::Safe);
    assert!(matches!(error, Err(Error::Git(_))), "{error:?}");
    assert!(path.join("a.txt").exists());
    fs::remove_file(repo.join(".git/refs/heads/rota")).unwrap();
    let worktrees = sandbox.worktrees();
    worktrees.remove(&created.id, &RemoveMode::Safe).unwrap();
}

#[test]
fn una_que_ha_cerrado_el_usuario_no_se_quita() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let created = sandbox.create(&repo, "x");
    drop(created.in_use);
    let path = created.id.path.to_str().unwrap();
    sandbox.run(&repo, &["worktree", "lock", "--reason", "es mía", path]);
    for mode in [RemoveMode::Safe, RemoveMode::Discard(Losses::default())] {
        let error = sandbox.worktrees().remove(&created.id, &mode).unwrap_err();
        assert!(error.to_string().ends_with(": es mía"), "{error}");
    }
    assert!(created.id.path.join("a.txt").exists());
}

#[test]
fn nada_de_fuera_de_la_raiz_se_quita() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let created = sandbox.create(&repo, "x");
    drop(created.in_use);
    let ours = &created.id.path;
    let container = ours.parent().unwrap();
    let outside = sandbox.path().join("a mano");
    let args = [
        "worktree",
        "add",
        "-q",
        "-b",
        "mía",
        outside.to_str().unwrap(),
    ];
    sandbox.run(&repo, &args);
    write(container, "suelta/algo.txt", "mío");
    // Uno que está en la raíz, pero no donde los pone Termigod.
    let above = sandbox.root().join("a mano");
    let args = [
        "worktree",
        "add",
        "-q",
        "-b",
        "otra",
        above.to_str().unwrap(),
    ];
    sandbox.run(&repo, &args);
    let up = container.join("..").join("..").join("a mano");
    let deep = ours.join("dentro");
    fs::create_dir(&deep).unwrap();
    let before = tree(sandbox.path());
    let other = container.join("suelta");
    let all = [
        &repo,
        &outside,
        &above,
        &up,
        &deep,
        &other,
        &sandbox.root(),
        sandbox.path(),
    ];
    let more = [container, Path::new("x"), Path::new("")];
    for path in all.into_iter().chain(more) {
        let id = WorktreeId {
            repo: repo.clone(),
            path: path.to_owned(),
        };
        for mode in [RemoveMode::Safe, RemoveMode::Discard(Losses::default())] {
            let error = sandbox.worktrees().remove(&id, &mode);
            assert!(
                matches!(error, Err(Error::NotOurs(..))),
                "{path:?}: {error:?}"
            );
        }
    }
    // Lo único nuevo es de quién es cada una.
    let after = tree(sandbox.path());
    let after = after.into_iter().filter(|one| !before.contains(one));
    for (path, _) in after {
        assert!(path.starts_with(sandbox.root().join(".uso")), "{path:?}");
    }
}

/// Si el usuario pone de raíz la carpeta en la que tiene los proyectos, el repositorio tiene la
/// forma de un worktree.
#[test]
fn el_repositorio_no_se_quita_aunque_este_en_la_raiz() {
    let sandbox = Sandbox::new();
    let repo = sandbox.empty_repo("grupo/proyecto");
    sandbox.commit(&repo, "a.txt", "uno\n");
    let worktrees = sandbox.worktrees_in(sandbox.path().to_owned(), &[]);
    let never = AtomicBool::new(false);
    let created = worktrees.create(&repo, &task("x"), &never).unwrap();
    let listed = worktrees.list(&repo).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, created.id);
    let main = WorktreeId {
        repo: created.id.path.clone(),
        path: repo.clone(),
    };
    let error = worktrees.remove(&main, &RemoveMode::Discard(Losses::default()));
    assert!(matches!(error, Err(Error::NotOurs(..))), "{error:?}");
    assert_eq!(read(&repo, "a.txt"), "uno\n");
}

/// Alguien cambia la carpeta por un enlace a otra después de crearla.
#[test]
fn por_un_enlace_puesto_despues_no_se_quita_nada() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let created = sandbox.create(&repo, "x");
    drop(created.in_use);
    let path = &created.id.path;
    let container = path.parent().unwrap();
    let moved = sandbox.path().join("movida");
    let remove = |mode: &RemoveMode| sandbox.worktrees().remove(&created.id, mode);
    for (link, to) in [
        (path.as_path(), repo.as_path()),
        (path, &moved),
        (container, &moved),
    ] {
        // La de verdad, con su `.git`, está al otro lado del enlace.
        fs::rename(link, &moved).unwrap();
        link_folder(link, to);
        let before = tree(to);
        for mode in [RemoveMode::Safe, RemoveMode::Discard(Losses::default())] {
            let error = remove(&mode).unwrap_err();
            assert!(error.to_string().contains("es un enlace"), "{error}");
        }
        assert_eq!(tree(to), before);
        fs::remove_dir(link)
            .or_else(|_| fs::remove_file(link))
            .unwrap();
        fs::rename(&moved, link).unwrap();
    }
    remove(&RemoveMode::Safe).unwrap();
}

/// En Windows git no quita una unión, y una versión antigua podría pasar por ella.
#[test]
fn lo_que_hay_al_otro_lado_de_un_enlace_de_dentro_no_se_borra() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let outside = sandbox.folder("de otro");
    write(&outside, "dentro/valioso.txt", "valioso");
    let before = tree(&outside);
    let mut created = sandbox.create(&repo, "x");
    created.in_use = tg_worktree::InUse::nothing();
    let path = &created.id.path;
    link_folder(&path.join("suelto"), &outside);
    fs::create_dir_all(path.join("fuera/a")).unwrap();
    link_folder(&path.join("fuera/a/enlace"), &outside);
    let losses = sandbox.losses(&created);
    let expected = [Loss::New("suelto".into()), Loss::Ignored("fuera".into())];
    assert_eq!(losses, expected);
    let mode = sandbox.accept(&created);
    sandbox.worktrees().remove(&created.id, &mode).unwrap();
    assert!(!path.exists());
    assert_eq!(tree(&outside), before);
}

/// Una carpeta de git cambiada por un enlace a otra igual. En Windows, git dice que no hay
/// cambios. Lo que haya de más al otro lado, sus enlaces incluidos, tampoco es suyo.
#[test]
fn una_carpeta_cambiada_por_un_enlace_a_otra_igual() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    sandbox.commit(&repo, "src/b.txt", "dos\n");
    let mut created = sandbox.create(&repo, "x");
    created.in_use = tg_worktree::InUse::nothing();
    let path = &created.id.path;
    let outside = sandbox.path().join("de otro");
    fs::rename(path.join("src"), &outside).unwrap();
    link_folder(&path.join("src"), &outside);
    let losses = sandbox.losses(&created);
    assert!(losses.contains(&Loss::New("src".into())), "{losses:?}");
    fs::create_dir(outside.join("más")).unwrap();
    link_folder(&outside.join("más/enlace"), &repo);
    let before = tree(&outside);
    let mode = sandbox.accept(&created);
    sandbox.worktrees().remove(&created.id, &mode).unwrap();
    assert!(!path.exists());
    assert_eq!(tree(&outside), before);
}

/// Un enlace que trae la rama. Quien no tiene permiso para crearlos en Windows recibe un archivo
/// con la ruta, y lo normal es cambiarlo por una unión.
#[cfg(windows)]
#[test]
fn una_union_donde_git_tiene_un_enlace() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let outside = sandbox.folder("de otro");
    write(&outside, "valioso.txt", "valioso");
    write(&repo, "ruta.log", "../de otro");
    let id = sandbox.run(&repo, &["hash-object", "-w", "ruta.log"]);
    let entry = format!("120000,{},enlace", id.trim());
    sandbox.run(&repo, &["update-index", "--add", "--cacheinfo", &entry]);
    sandbox.run(&repo, &["commit", "-q", "-m", "enlace"]);
    // Tal como lo ha dejado git no hay nada que quitar antes.
    let untouched = sandbox.unused(&repo, "y");
    let worktrees = sandbox.worktrees();
    worktrees.remove(&untouched.id, &RemoveMode::Safe).unwrap();
    assert_eq!(read(&outside, "valioso.txt"), "valioso");
    let created = sandbox.unused(&repo, "x");
    let path = &created.id.path;
    let link = path.join("enlace");
    fs::remove_file(&link)
        .or_else(|_| fs::remove_dir(&link))
        .unwrap();
    link_folder(&link, &outside);
    let before = tree(&outside);
    assert_eq!(sandbox.losses(&created), [Loss::Changed("enlace".into())]);
    let mode = sandbox.accept(&created);
    worktrees.remove(&created.id, &mode).unwrap();
    assert!(!path.exists());
    assert_eq!(tree(&outside), before);
}

/// En Windows git borraría lo demás, dejaría eso y se olvidaría de la carpeta. En los otros dos
/// un archivo abierto se puede borrar.
#[cfg(windows)]
#[test]
fn con_un_archivo_abierto_no_se_toca_nada() {
    use std::process::{Command, Stdio};
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    sandbox.commit(&repo, "src/b.txt", "dos\n");
    let created = sandbox.create(&repo, "x");
    drop(created.in_use);
    let path = &created.id.path;
    let before = tree(path);
    let remove = || sandbox.worktrees().remove(&created.id, &RemoveMode::Safe);
    let file = fs::File::open(path.join("src/b.txt")).unwrap();
    assert_eq!(remove(), Err(Error::Open(path.clone())));
    drop(file);
    // Tampoco si es la carpeta actual de un programa.
    let mut shell = Command::new("cmd")
        .args(["/d", "/c", "pause"])
        .current_dir(path.join("src"))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    assert_eq!(remove(), Err(Error::Open(path.clone())));
    shell.kill().unwrap();
    shell.wait().unwrap();
    assert_eq!(tree(path), before);
    remove().unwrap();
}

/// Hace que no se pueda borrar `file`, que está en `folder`, o que se pueda otra vez.
#[cfg(unix)]
fn protect(folder: &Path, _: &str, is_protected: bool) {
    use std::os::unix::fs::PermissionsExt;
    let mode = if is_protected { 0o555 } else { 0o755 };
    fs::set_permissions(folder, fs::Permissions::from_mode(mode)).unwrap();
}

/// Hace que no se pueda borrar `file`, que está en `folder`, o que se pueda otra vez.
#[cfg(windows)]
fn protect(folder: &Path, file: &str, is_protected: bool) {
    // A cualquiera, por su número: el nombre cambia con el idioma.
    for (path, right) in [(folder.to_owned(), "(DC)"), (folder.join(file), "(DE)")] {
        let mut command = std::process::Command::new("icacls");
        command.arg(path);
        if is_protected {
            command.args(["/deny", &format!("*S-1-1-0:{right}")]);
        } else {
            command.arg("/reset");
        }
        assert!(command.output().unwrap().status.success(), "icacls");
    }
}

#[test]
fn si_git_no_puede_borrarla_entera_se_dice() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let mut created = sandbox.create(&repo, "x");
    created.in_use = tg_worktree::InUse::nothing();
    let path = &created.id.path;
    write(path, "fuera/algo", "");
    let folder = path.join("fuera");
    let mode = sandbox.accept(&created);
    protect(&folder, "algo", true);
    let removed = sandbox.worktrees().remove(&created.id, &mode);
    let is_left = folder.join("algo").exists();
    protect(&folder, "algo", false);
    assert_eq!(removed, Err(Error::LeftBehind(path.clone())));
    assert!(is_left);
}

/// Puede ser un disco sin conectar, con todo dentro.
#[test]
fn si_falta_la_raiz_entera_no_se_da_por_quitado() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let created = sandbox.create(&repo, "x");
    drop(created.in_use);
    let away = sandbox.path().join("desconectado");
    fs::rename(sandbox.root(), &away).unwrap();
    let remove = || sandbox.worktrees().remove(&created.id, &RemoveMode::Safe);
    assert!(matches!(remove(), Err(Error::Root(..))), "{:?}", remove());
    fs::rename(&away, sandbox.root()).unwrap();
    remove().unwrap();
}

/// Git no sabría de qué repositorio es.
#[test]
fn sin_el_repositorio_no_se_quita() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let created = sandbox.create(&repo, "x");
    drop(created.in_use);
    let moved = sandbox.path().join("movido");
    fs::rename(&repo, &moved).unwrap();
    let error = sandbox.worktrees().remove(&created.id, &RemoveMode::Safe);
    assert!(matches!(error, Err(Error::Git(_))), "{error:?}");
    // Ni diciendo que es él mismo, que tiene todo igual que él mismo.
    write(&created.id.path, ".env", "");
    let itself = WorktreeId {
        repo: created.id.path.clone(),
        path: created.id.path.clone(),
    };
    let error = sandbox.worktrees().remove(&itself, &RemoveMode::Safe);
    assert!(matches!(error, Err(Error::NotOurs(..))), "{error:?}");
    // Ni que es de otro.
    let other = WorktreeId {
        repo: sandbox.empty_repo("otro"),
        path: created.id.path.clone(),
    };
    let error = sandbox.worktrees().remove(&other, &RemoveMode::Safe);
    assert!(matches!(error, Err(Error::NotOurs(..))), "{error:?}");
    assert!(created.id.path.join("a.txt").exists());
}
