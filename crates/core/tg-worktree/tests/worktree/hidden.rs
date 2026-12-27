//! Lo que se perdería al quitar uno y git no dice, ni con `git status --ignored`.

use std::fs;
use std::path::Path;

use tg_worktree::{Created, Error, Loss, RemoveMode, WorktreeProvider};

use crate::support::{Sandbox, tree, write};

/// Lo quita, diciendo que sí a lo que hay, y comprueba que no queda nada.
#[track_caller]
fn remove(sandbox: &Sandbox, created: &Created) {
    let mode = sandbox.accept(created);
    sandbox.worktrees().remove(&created.id, &mode).unwrap();
    assert!(!created.id.path.exists());
    let listed = sandbox.worktrees().list(&created.id.repo).unwrap();
    assert!(listed.iter().all(|one| one.id != created.id));
}

/// Termigod los deja sin iniciar, y son una carpeta vacía como otra cualquiera: quien eche algo
/// en falta puede escribirlo ahí.
#[test]
fn lo_escrito_en_un_submodulo_sin_iniciar() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    sandbox.add_submodule(&repo);
    let created = sandbox.unused(&repo, "x");
    let path = &created.id.path;
    write(path, "sub/src/trabajo.txt", "mío");
    assert_eq!(sandbox.losses(&created), [Loss::Submodule("sub".into())]);
    // Aunque git tenga orden de no mirarlo.
    sandbox.run(path, &["update-index", "--skip-worktree", "sub"]);
    assert_eq!(sandbox.losses(&created), [Loss::Submodule("sub".into())]);
    remove(&sandbox, &created);
}

/// Uno con un submódulo iniciado, en `sub`, que tiene un commit que no está en ningún otro sitio.
fn with_submodule(sandbox: &Sandbox) -> Created {
    let repo = sandbox.repo();
    sandbox.add_submodule(&repo);
    let created = sandbox.unused(&repo, "x");
    sandbox.submodule(&created.id.path, &["update", "--init"]);
    sandbox.commit(&created.id.path.join("sub"), "suyo.txt", "");
    created
}

/// Siguen en los datos del worktree cuando ya no hay nada en su carpeta, y con eso ahí git no
/// quita nada si no se le fuerza.
#[test]
fn los_commits_de_un_submodulo_que_ya_no_esta_iniciado() {
    let sandbox = Sandbox::new();
    let created = with_submodule(&sandbox);
    let path = &created.id.path;
    sandbox.submodule(path, &["deinit", "-f", "sub"]);
    assert!(!path.join("sub/.git").exists());
    assert_eq!(sandbox.losses(&created), [Loss::Submodule("sub".into())]);
    write(path, "a.txt", "otra cosa\n");
    let expected = [Loss::Changed("a.txt".into()), Loss::Submodule("sub".into())];
    assert_eq!(sandbox.losses(&created), expected);
    remove(&sandbox, &created);
}

#[test]
fn los_commits_de_un_submodulo_que_ya_no_es_de_la_rama() {
    let sandbox = Sandbox::new();
    let created = with_submodule(&sandbox);
    let path = &created.id.path;
    sandbox.run(path, &["rm", "-q", "-f", "sub"]);
    sandbox.run(path, &["commit", "-q", "-m", "sin sub"]);
    assert_eq!(sandbox.losses(&created), [Loss::Submodule("sub".into())]);
    remove(&sandbox, &created);
}

/// Si alguien los ha borrado no queda nada que perder, pero git se niega igual.
#[test]
fn el_sitio_de_un_submodulo_vacio_no_estorba() {
    let sandbox = Sandbox::new();
    let created = with_submodule(&sandbox);
    let path = &created.id.path;
    sandbox.submodule(path, &["deinit", "-f", "sub"]);
    let modules = sandbox.run(path, &["rev-parse", "--git-path", "modules/sub"]);
    fs::remove_dir_all(modules.trim()).unwrap();
    let worktrees = sandbox.worktrees();
    worktrees.remove(&created.id, &RemoveMode::Safe).unwrap();
    assert!(!path.exists());
}

/// Git no nombra nunca lo que se llame `.git`, y los archivos de alrededor son los suyos.
#[test]
fn un_repositorio_en_una_carpeta_de_git() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    sandbox.commit(&repo, "app/dentro/b.txt", "dos\n");
    let created = sandbox.unused(&repo, "x");
    let app = created.id.path.join("app/dentro");
    sandbox.run(&app, &["init", "-q"]);
    sandbox.commit(&app, "b.txt", "otra versión\n");
    write(&app, "b.txt", "dos\n");
    assert_eq!(sandbox.worktrees().changes(&created.id).unwrap(), []);
    let expected = [Loss::Repository("app/dentro".into())];
    assert_eq!(sandbox.losses(&created), expected);
    remove(&sandbox, &created);
}

/// Con `core.worktree`, git contesta de otra carpeta, y quitar borra esta.
#[test]
fn si_sus_archivos_estan_en_otra_carpeta_no_se_quita() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let created = sandbox.unused(&repo, "x");
    let path = &created.id.path;
    write(path, ".env", "CLAVE=1\n");
    sandbox.run(&repo, &["config", "extensions.worktreeConfig", "true"]);
    let other = repo.to_str().unwrap();
    sandbox.run(path, &["config", "--worktree", "core.worktree", other]);
    let before = tree(path);
    let worktrees = sandbox.worktrees();
    let refused = |changed: &[Loss]| {
        let seen = RemoveMode::Discard(changed.iter().cloned().collect());
        for mode in [RemoveMode::Safe, seen] {
            let error = worktrees.remove(&created.id, &mode).unwrap_err();
            assert!(matches!(error, Error::Git(_)), "{error:?}");
            assert!(error.to_string().contains("core.worktree"), "{error}");
        }
        assert!(worktrees.changes(&created.id).is_err());
        assert_eq!(tree(path), before);
    };
    refused(&[]);
    // Lo que diría que se pierde es de la otra.
    write(&repo, "a.txt", "otra cosa\n");
    refused(&[Loss::Changed("a.txt".into())]);
}

/// Una carpeta que git no conoce sale como una sola, y lo de dentro no se nombra.
#[test]
fn lo_que_cambia_despues_de_verlo_vuelve_a_pararlo() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    sandbox.commit(&repo, "app/b.txt", "dos\n");
    sandbox.add_submodule(&repo);
    let created = sandbox.unused(&repo, "x");
    let path = &created.id.path;
    write(path, "a.txt", "otra cosa\n");
    write(path, "nueva/dentro/uno.txt", "1");
    write(path, "fuera/algo", "1");
    sandbox.run(path, &["update-index", "--assume-unchanged", ".gitignore"]);
    sandbox.run(&path.join("app"), &["init", "-q"]);
    sandbox.submodule(path, &["update", "--init"]);
    let expected = [
        Loss::Changed("a.txt".into()),
        Loss::New("nueva".into()),
        Loss::Ignored("fuera".into()),
        Loss::Unwatched(".gitignore".into()),
        Loss::Submodule("sub".into()),
        Loss::Repository("app".into()),
    ];
    assert_eq!(sandbox.losses(&created), expected);

    let commit = |folder: &Path| {
        sandbox.run(folder, &["commit", "-q", "--allow-empty", "-m", "y"]);
    };
    let changes: [(&str, &dyn Fn()); 7] = [
        ("un archivo", &|| write(path, "a.txt", "y otra más\n")),
        ("uno nuevo", &|| write(path, "nueva/dentro/dos.txt", "")),
        // Del mismo tamaño.
        ("uno ignorado", &|| write(path, "fuera/algo", "2")),
        ("uno sin mirar", &|| {
            write(path, ".gitignore", "*.log\n.env*\nfuera/\n#\n");
        }),
        ("un submódulo", &|| commit(&path.join("sub"))),
        // Que está en otro commit ya se ha dicho.
        ("otro commit suyo", &|| commit(&path.join("sub"))),
        ("un repositorio", &|| commit(&path.join("app"))),
    ];
    let worktrees = sandbox.worktrees();
    let mut seen = sandbox.accept(&created);
    for (what, change) in changes {
        change();
        let before = tree(path);
        let error = worktrees.remove(&created.id, &seen);
        let Err(Error::WouldLose(now)) = error else {
            panic!("{what}: {error:?}");
        };
        assert_eq!(tree(path), before);
        seen = RemoveMode::Discard(now);
    }
    // Lo que ya no está no hace falta volver a verlo.
    fs::remove_dir_all(path.join("nueva")).unwrap();
    worktrees.remove(&created.id, &seen).unwrap();
    assert!(!path.exists());
}

/// Lo que guarda `--autostash` está en los datos del worktree, y solo lo nombra git al acabar.
#[test]
fn lo_que_git_aparta_mientras_hace_algo() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    sandbox.commit(&repo, "otro.txt", "uno\n");
    let all = ["rebase", "merge"].map(|order| (order, sandbox.unused(&repo, order)));
    sandbox.commit(&repo, "a.txt", "de main\n");
    for (order, created) in all {
        let path = &created.id.path;
        sandbox.commit(path, "a.txt", "de la tarea\n");
        write(path, "otro.txt", "sin guardar\n");
        // Se para en un conflicto.
        let mut command = sandbox.command(path, &[order, "--autostash", "main"]);
        assert!(!command.output().unwrap().status.success());
        let losses = sandbox.losses(&created);
        let stashed = losses.iter().find_map(|loss| match loss {
            Loss::Stash(commit) => Some(commit),
            _ => None,
        });
        let file = format!("{}:otro.txt", stashed.unwrap());
        assert_eq!(sandbox.run(&repo, &["show", &file]), "sin guardar\n");
        assert!(losses.contains(&Loss::Changed("a.txt".into())));
        let is_rebase = losses.contains(&Loss::Rebase);
        assert_eq!(is_rebase, order == "rebase", "{losses:?}");
        remove(&sandbox, &created);
    }
}
