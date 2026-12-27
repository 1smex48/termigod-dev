//! Quitar uno a medias: la app muere, o git no acaba a tiempo.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use tg_git::{ErrorKind, Limits};
use tg_worktree::{Created, Error, Loss, RemoveMode, State, WorktreeProvider, Worktrees};

use crate::support::{Sandbox, read, tree, write};

fn states(sandbox: &Sandbox, created: &Created) -> Vec<State> {
    let listed = sandbox.worktrees().list(&created.id.repo).unwrap();
    listed.iter().map(|one| one.state).collect()
}

/// Uno que git no llega a borrar del todo, porque se le acaba el plazo nada más empezar. Si está
/// cerrado, tampoco llega a abrirlo.
#[track_caller]
fn cut_short(sandbox: &Sandbox, created: &Created, mode: &RemoveMode) {
    let limits = Limits {
        writing: Duration::ZERO,
        ..Limits::default()
    };
    let git = sandbox.git_stuck_removing().with_limits(limits);
    let hasty = Worktrees::new(git, sandbox.root(), Vec::new());
    let error = hasty.remove(&created.id, mode).unwrap_err();
    let Error::Git(error) = error else {
        panic!("{error:?}");
    };
    assert_eq!(error.kind(), ErrorKind::TimedOut);
}

/// Lo que queda en `.uso` que no está vacío.
fn notes(sandbox: &Sandbox) -> Vec<PathBuf> {
    let all = tree(&sandbox.root().join(".uso")).into_iter();
    let all = all.filter(|(_, text)| !text.is_empty());
    all.map(|(path, _)| path).collect()
}

#[test]
fn uno_a_medio_quitar_se_ve_y_se_acaba_de_quitar() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    sandbox.commit(&repo, "b.txt", "dos\n");
    let created = sandbox.unused(&repo, "x");
    let path = &created.id.path;
    write(path, "x.log", "mío");
    cut_short(&sandbox, &created, &sandbox.accept(&created));
    // Lo que git hubiera borrado, que en Windows empieza por su `.git`, si es que no ha podido.
    for file in [".git", "a.txt"] {
        let _ = fs::remove_file(path.join(file));
    }
    assert_eq!(states(&sandbox, &created), [State::Broken]);
    let error = sandbox.worktrees().take(&created.id).unwrap_err();
    assert_eq!(error, Error::Broken(path.clone()));

    // De lo que borró él ya no se pregunta, y de lo que haya aparecido después, sí.
    write(path, "b.txt", "otra cosa\n");
    write(path, "nuevo.txt", "");
    let worktrees = sandbox.worktrees();
    let error = worktrees.remove(&created.id, &RemoveMode::Safe);
    assert!(matches!(error, Err(Error::WouldLose(_))), "{error:?}");
    // Con su `.git` otra vez, git ya sabe decirlo.
    assert!(path.join(".git").exists());
    let expected = [
        Loss::Changed("b.txt".into()),
        Loss::New("nuevo.txt".into()),
        Loss::Ignored("x.log".into()),
    ];
    assert_eq!(sandbox.losses(&created), expected);
    assert_eq!(states(&sandbox, &created), [State::Broken]);
    for file in ["b.txt", "nuevo.txt", "x.log"] {
        fs::remove_file(path.join(file)).unwrap();
    }
    worktrees.remove(&created.id, &RemoveMode::Safe).unwrap();
    assert!(!path.exists());
    assert_eq!(states(&sandbox, &created), []);
    assert!(notes(&sandbox).is_empty(), "{:?}", notes(&sandbox));
}

/// En Linux y en macOS, git puede empezar por otro archivo.
#[test]
fn tambien_si_su_git_sigue_ahi() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let created = sandbox.unused(&repo, "x");
    let path = &created.id.path;
    cut_short(&sandbox, &created, &RemoveMode::Safe);
    let _ = fs::remove_file(path.join("a.txt"));
    assert_eq!(states(&sandbox, &created), [State::Broken]);
    // El usuario acaba de borrarla a mano, y crea otra que se llama igual.
    fs::remove_dir_all(path).unwrap();
    sandbox.run(&repo, &["worktree", "prune", "--expire=now"]);
    let again = sandbox.unused(&repo, "x");
    assert_eq!(&again.id.path, path);
    assert_eq!(states(&sandbox, &again), [State::Ready]);
}

/// Si git se niega antes de borrar nada, la carpeta sigue como estaba.
#[test]
fn si_git_no_ha_empezado_se_puede_seguir_trabajando() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let created = sandbox.unused(&repo, "x");
    // Con el `.git` de otra, git lo mira todo y al final se niega.
    let data = repo.join(".git/worktrees/x");
    let gitdir = read(&data, "gitdir");
    let other = sandbox.unused(&repo, "y");
    let git = created.id.path.join(".git");
    let own = fs::read(&git).unwrap();
    fs::remove_file(&git).unwrap();
    fs::write(&git, fs::read(other.id.path.join(".git")).unwrap()).unwrap();
    let error = sandbox.worktrees().remove(&created.id, &RemoveMode::Safe);
    assert!(matches!(error, Err(Error::Git(_))), "{error:?}");
    fs::write(&git, own).unwrap();
    assert_eq!(read(&data, "gitdir"), gitdir);
    assert_eq!(states(&sandbox, &created), [State::Ready, State::Ready]);
    assert_eq!(read(&created.id.path, "a.txt"), "uno\n");
}

/// Aquí no se sabe qué había, así que no se quita: se dice cómo se arregla.
#[test]
fn si_alguien_ha_borrado_su_git_se_dice() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let created = sandbox.unused(&repo, "x");
    fs::remove_file(created.id.path.join(".git")).unwrap();
    assert_eq!(states(&sandbox, &created), [State::Broken]);
    let before = tree(&created.id.path);
    let worktrees = sandbox.worktrees();
    let error = worktrees.remove(&created.id, &RemoveMode::Safe);
    let error = error.unwrap_err().to_string();
    assert_eq!(tree(&created.id.path), before);
    let order = error.split('`').find(|part| part.starts_with("git "));
    let args: Vec<_> = order.unwrap().split(' ').skip(1).collect();
    sandbox.run(&repo, &args);
    assert_eq!(states(&sandbox, &created), [State::Ready]);
    worktrees.remove(&created.id, &RemoveMode::Safe).unwrap();
}

/// Para quitarla hay que abrirla antes para git. Si la app muere ahí, ya está apuntado que se
/// quita: abierta y sin eso parecería una entera.
#[test]
fn uno_que_no_se_acabo_de_crear_ni_de_quitar() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let created = sandbox.unused(&repo, "x");
    let path = created.id.path.to_str().unwrap();
    let reason = "Termigod lo está preparando";
    sandbox.run(&repo, &["worktree", "lock", "--reason", reason, path]);
    fs::remove_file(created.id.path.join("a.txt")).unwrap();
    let mode = sandbox.accept(&created);
    cut_short(&sandbox, &created, &mode);
    assert_eq!(states(&sandbox, &created), [State::Broken]);
    let worktrees = sandbox.worktrees();
    worktrees.remove(&created.id, &RemoveMode::Safe).unwrap();
    assert_eq!(states(&sandbox, &created), []);
}

/// Y si muere después, con la carpeta ya abierta y git empezando a quitarla.
///
/// Git comprueba antes de borrar que no haya cambios, y para eso pasa `a.txt`, que tiene otra
/// fecha, por un filtro del usuario. El de aquí cumple mientras la carpeta está cerrada; después
/// escribe más de lo que se le deja a git y se queda parado. Así se corta siempre en el mismo
/// sitio, en los tres sistemas y sin contar con lo que tarde nada.
#[test]
fn uno_que_no_se_acabo_de_crear_y_se_corta_al_quitarlo() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    sandbox.commit(&repo, ".gitattributes", "a.txt filter=parado\n");
    let created = sandbox.unused(&repo, "x");
    let path = created.id.path.to_str().unwrap();
    let reason = "Termigod lo está preparando";
    sandbox.run(&repo, &["worktree", "lock", "--reason", reason, path]);
    let file = fs::File::options()
        .write(true)
        .open(created.id.path.join("a.txt"));
    let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    file.unwrap().set_modified(old).unwrap();

    let lock = repo.join(".git/worktrees/x/locked");
    assert!(lock.exists());
    let limits = Limits {
        output: 64 * 1024,
        ..Limits::default()
    };
    let lock = lock.to_str().unwrap().replace('\\', "/");
    let git = sandbox.git_with_config(&format!(
        "[filter \"parado\"]\n\tclean = \"test -e '{lock}' && exec cat; \
         head -c 100000 /dev/zero >&2; exec sleep 60\"\n"
    ));
    let hasty = Worktrees::new(git.with_limits(limits), sandbox.root(), Vec::new());
    let error = hasty.remove(&created.id, &RemoveMode::Safe).unwrap_err();
    let Error::Git(error) = error else {
        panic!("{error:?}");
    };
    assert_eq!(error.kind(), ErrorKind::TooMuchOutput, "{error}");
    let listed = sandbox.git().worktrees(&repo).unwrap();
    assert_eq!(listed[1].locked, None);
    assert_eq!(states(&sandbox, &created), [State::Broken]);
    let worktrees = sandbox.worktrees();
    worktrees.remove(&created.id, &RemoveMode::Safe).unwrap();
    assert_eq!(states(&sandbox, &created), []);
}
