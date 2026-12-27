//! Las rutas de 300 caracteres del criterio 3 de `docs/plan-hito-2.md`, con el git que haya y
//! con `LongPathsEnabled` como esté.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use tg_worktree::{RemoveMode, Warning, WorktreeProvider};

use crate::support::{Sandbox, read, task};

/// `folder`, alargada hasta que tenga ese número de caracteres.
fn lengthen(folder: &Path, length: usize) -> PathBuf {
    let count = |path: &Path| path.to_str().unwrap().encode_utf16().count();
    let mut path = folder.to_owned();
    while count(&path) < length {
        let left = length - count(&path) - 1;
        // Que no quede para el final un nombre vacío.
        path.push("a".repeat(if left > 41 { 40 } else { left }));
    }
    assert_eq!(count(&path), length);
    path
}

/// Lo que ocupa `REPOSITORIO/x`, con su barra: `mi-repo-n-` y ocho cifras.
const INSIDE: usize = "/mi-repo-n-12345678/x".len();

/// La raíz de la que sale una carpeta de ese largo.
fn root(sandbox: &Sandbox, length: usize) -> PathBuf {
    lengthen(&sandbox.root(), length - INSIDE)
}

#[test]
fn con_una_carpeta_de_200_caracteres_se_puede_trabajar() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let worktrees = sandbox.worktrees_in(root(&sandbox, 200), &[]);
    let never = AtomicBool::new(false);
    let created = worktrees.create(&repo, &task("x"), &never).unwrap();
    let path = &created.id.path;
    assert_eq!(path.to_str().unwrap().encode_utf16().count(), 200);
    assert_eq!(created.warnings, []);
    // Con un git corriente.
    sandbox.commit(path, "b.txt", "dos\n");
    drop(created.in_use);
    worktrees.remove(&created.id, &RemoveMode::Safe).unwrap();
    assert!(!path.exists());
}

/// En Windows se dice antes de tocar el disco. En los demás funciona.
#[test]
fn con_una_mas_larga_se_dice_o_funciona() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    for length in [201, 300] {
        let worktrees = sandbox.worktrees_in(root(&sandbox, length), &[]);
        let created = worktrees.create(&repo, &task("x"), &AtomicBool::new(false));
        if cfg!(windows) {
            let error = created.unwrap_err().to_string();
            let expected = format!(
                "tendría {length} caracteres, y en Windows no puede pasar de 200; pon en los \
                 ajustes una carpeta de worktrees más corta"
            );
            assert!(error.ends_with(&expected), "{error}");
            assert!(!sandbox.root().exists());
            assert_eq!(sandbox.git().branches(&repo).unwrap().len(), 1);
        } else {
            assert_eq!(read(&created.unwrap().id.path, "a.txt"), "uno\n");
        }
    }
}

#[test]
fn con_un_archivo_de_300_caracteres_se_crea_y_se_avisa() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let count = |path: &Path| path.to_str().unwrap().encode_utf16().count();
    // Lo que ocupa la carpeta del worktree, con su barra.
    let start = count(&sandbox.root()) + INSIDE + 1;
    let file = lengthen(Path::new("largo"), 300 - start);
    let name = file.to_str().unwrap().replace('\\', "/");
    sandbox.commit(&repo, &name, "largo\n");
    let created = sandbox.create(&repo, "x");
    let full = created.id.path.join(&file);
    assert_eq!(full.to_str().unwrap().encode_utf16().count(), 300);
    assert_eq!(read(&created.id.path, &name), "largo\n");
    if cfg!(windows) {
        let longest = PathBuf::from(&name);
        let expected = Warning::LongFiles { count: 1, longest };
        assert_eq!(created.warnings, [expected]);
        let text = created.warnings[0].to_string();
        assert!(text.contains("de más de 259 caracteres"), "{text}");
    } else {
        assert_eq!(created.warnings, []);
    }
    // Y se mira y se quita como cualquiera.
    drop(created.in_use);
    let worktrees = sandbox.worktrees();
    assert_eq!(worktrees.changes(&created.id).unwrap(), []);
    worktrees.remove(&created.id, &RemoveMode::Safe).unwrap();
    assert!(!created.id.path.exists());
}
