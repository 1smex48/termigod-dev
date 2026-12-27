//! `.worktreeinclude`, que lo escribe el repositorio.

use std::fs;
use std::path::{Path, PathBuf};

use tg_worktree::{Created, Warning};

use crate::support::{Sandbox, link_folder, read, write};

/// Lo que no se ha copiado, y por qué.
fn not_copied(created: &Created) -> Vec<(&Path, &str)> {
    let each = created.warnings.iter().filter_map(|warning| match warning {
        Warning::NotCopied(files) => Some(files),
        _ => None,
    });
    let each = each.flatten();
    each.map(|(file, why)| (file.as_path(), why.as_str()))
        .collect()
}

#[test]
fn se_copia_lo_que_nombra_si_git_lo_ignora() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    for file in [".env", ".env.local", "src/.env", "fuera/a b/c", "nuevo.txt"] {
        write(&repo, file, file);
    }
    // Uno que ya está en git, y con cambios: en la carpeta nueva está el del commit.
    write(&repo, "a.txt", "sin guardar\n");
    let list = "# comentario\n\n.env\nfuera/\nnuevo.txt\na.txt\nno-está\n";
    write(&repo, ".worktreeinclude", list);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file = repo.join("fuera/a b/c");
        fs::set_permissions(file, fs::Permissions::from_mode(0o750)).unwrap();
    }
    let created = sandbox.create(&repo, "x");
    assert_eq!(not_copied(&created), []);
    let path = &created.id.path;
    for file in [".env", "src/.env", "fuera/a b/c"] {
        assert_eq!(read(path, file), file);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let data = fs::metadata(path.join("fuera/a b/c")).unwrap();
        assert_eq!(data.permissions().mode() & 0o777, 0o750);
    }
    for file in [".env.local", "nuevo.txt", ".worktreeinclude"] {
        assert!(!path.join(file).exists(), "{file}");
    }
    assert_eq!(read(path, "a.txt"), "uno\n");
}

#[test]
fn no_sale_del_repositorio() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    write(sandbox.path(), "secreto.log", "secreto");
    let outside = sandbox.path().join("secreto.log");
    let outside = outside.to_str().unwrap();
    let slashes = outside.replace('\\', "/");
    let list = format!("../secreto.log\n..\\secreto.log\n{outside}\n{slashes}\nfuera/\n");
    write(&repo, ".worktreeinclude", &list);
    // Una carpeta de dentro que lleva fuera, y otro repositorio.
    let folder = sandbox.folder("de otro");
    write(&folder, "secreto", "secreto");
    write(&repo, "fuera/bien", "");
    link_folder(&repo.join("fuera/enlace"), &folder);
    let nested = sandbox.empty_repo("Mi repo ñ/fuera/otro");
    write(&nested, "x", "");
    let created = sandbox.create(&repo, "x");
    let files: Vec<_> = not_copied(&created);
    let is_link = |path: &Path| path.starts_with("fuera/enlace");
    let (links, others): (Vec<_>, Vec<_>) = files.into_iter().partition(|(p, _)| is_link(p));
    assert_eq!(others, [(Path::new("fuera/otro"), "es otro repositorio")]);
    assert_eq!(links.len(), 1);
    assert!(links[0].1.ends_with("es un enlace"), "{links:?}");
    let path = &created.id.path;
    let copied: Vec<_> = fs::read_dir(path.join("fuera"))
        .unwrap()
        .map(|entry| PathBuf::from(entry.unwrap().file_name()))
        .collect();
    assert_eq!(copied, [PathBuf::from("bien")]);
    let text = created.warnings.last().unwrap().to_string();
    assert!(text.contains("«fuera"), "{text}");
}

/// La rama puede traer un archivo que en el repositorio se ignora.
#[test]
fn no_pisa_nada() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    write(&repo, ".env", "de la rama\n");
    sandbox.run(&repo, &["add", "-f", ".env"]);
    sandbox.run(&repo, &["commit", "-q", "-m", "env"]);
    sandbox.run(&repo, &["branch", "con-env"]);
    sandbox.run(&repo, &["rm", "-q", ".env"]);
    sandbox.run(&repo, &["commit", "-q", "-m", "sin"]);
    write(&repo, ".env", "mío\n");
    write(&repo, ".worktreeinclude", ".env\n");
    let task = tg_worktree::TaskSpec {
        from: Some("refs/heads/con-env".to_owned()),
        ..crate::support::task("x")
    };
    let stop = std::sync::atomic::AtomicBool::new(false);
    let worktrees = sandbox.worktrees();
    let created = tg_worktree::WorktreeProvider::create(&worktrees, &repo, &task, &stop).unwrap();
    assert_eq!(not_copied(&created), [(Path::new(".env"), "ya hay uno")]);
    assert_eq!(read(&created.id.path, ".env"), "de la rama\n");
}

/// Una rama que trae un enlace donde en el repositorio hay una carpeta. En Windows, git solo los
/// crea si el usuario tiene permiso.
#[cfg(unix)]
#[test]
fn no_escribe_a_traves_de_un_enlace_de_la_rama() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    let outside = sandbox.folder("de otro");
    sandbox.run(&repo, &["checkout", "-q", "-b", "trampa"]);
    link_folder(&repo.join("conf"), &outside);
    sandbox.commit(&repo, "b.txt", "");
    sandbox.run(&repo, &["checkout", "-q", "main"]);
    write(&repo, "conf/dentro/.env", "mío");
    write(&repo, ".worktreeinclude", ".env\n");
    let task = tg_worktree::TaskSpec {
        from: Some("refs/heads/trampa".to_owned()),
        ..crate::support::task("x")
    };
    let stop = std::sync::atomic::AtomicBool::new(false);
    let worktrees = sandbox.worktrees();
    let created = tg_worktree::WorktreeProvider::create(&worktrees, &repo, &task, &stop).unwrap();
    let files = not_copied(&created);
    assert_eq!(files.len(), 1);
    assert!(files[0].1.ends_with("es un enlace"), "{files:?}");
    assert_eq!(crate::support::tree(&outside), []);
}

#[test]
fn si_no_es_un_archivo_se_dice() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    write(&repo, ".env", "");
    fs::create_dir(repo.join(".worktreeinclude")).unwrap();
    let created = sandbox.create(&repo, "x");
    let list = Path::new(".worktreeinclude");
    assert_eq!(not_copied(&created), [(list, "no es un archivo")]);
    fs::remove_dir(repo.join(list)).unwrap();
    link_folder(&repo.join(list), sandbox.path());
    let created = sandbox.create(&repo, "x");
    let files = not_copied(&created);
    assert!(files[0].1.ends_with("es un enlace"), "{files:?}");
}

/// En Windows, git entraría en ellos una y otra vez, y no acabaría a tiempo.
#[test]
fn dos_enlaces_en_circulo_no_dejan_sin_copiar_lo_demas() {
    let sandbox = Sandbox::new();
    let repo = sandbox.repo();
    write(&repo, ".env", "CLAVE=1\n");
    write(&repo, "fuera/dentro/.env", "CLAVE=2\n");
    for link in ["fuera/uno", "fuera/dentro/dos"] {
        link_folder(&repo.join(link), &repo);
    }
    write(&repo, ".worktreeinclude", ".env\n");
    let created = sandbox.create(&repo, "x");
    assert_eq!(not_copied(&created), []);
    assert_eq!(read(&created.id.path, ".env"), "CLAVE=1\n");
    assert_eq!(read(&created.id.path, "fuera/dentro/.env"), "CLAVE=2\n");
}
