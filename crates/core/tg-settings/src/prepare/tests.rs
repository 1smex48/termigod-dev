use super::*;
use crate::testing::TempDir;

/// Unas órdenes para esas carpetas: la de cada una es su número.
fn commands(folders: &[&Path]) -> PrepareCommands {
    let entries = folders.iter().enumerate().map(|(number, folder)| {
        let folder = AbsolutePath::new(folder.to_str().unwrap()).unwrap();
        (folder, PrepareCommand::new(&number.to_string()).unwrap())
    });
    PrepareCommands(entries.collect())
}

/// La de un repositorio no vale para otro que se le parezca.
#[test]
fn una_orden_es_de_una_carpeta_y_de_ninguna_otra() {
    let dir = TempDir::new("preparar-otra");
    let web = dir.path().join("web");
    let others = ["web2", "we", "web.git", "otra/web", "web/web", "web/dentro"];
    for folder in others {
        fs::create_dir_all(dir.path().join(folder)).unwrap();
    }
    let commands = commands(&[&web]);
    assert_eq!(commands.for_repository(&web), Some("0"));
    for folder in others {
        assert_eq!(
            commands.for_repository(&dir.path().join(folder)),
            None,
            "{folder}"
        );
    }
    assert_eq!(commands.for_repository(dir.path()), None);
    // Ni con una ruta a medias, que podría llevar a cualquier sitio.
    assert_eq!(commands.for_repository(Path::new("web")), None);
}

/// Las barras y las mayúsculas son las que diga el disco: git las da de una forma, y el
/// usuario las escribe de otra.
#[test]
fn da_igual_como_se_escriba_la_carpeta() {
    let dir = TempDir::new("preparar-escrita");
    let web = dir.path().join("Mi web");
    fs::create_dir(&web).unwrap();
    let text = web.to_str().unwrap();
    let commands = commands(&[&web]);
    let slash = std::path::MAIN_SEPARATOR;
    for same in [format!("{text}{slash}"), format!("{text}{slash}.")] {
        assert_eq!(
            commands.for_repository(Path::new(&same)),
            Some("0"),
            "{same}"
        );
    }
    if cfg!(windows) {
        let same = text.replace('\\', "/");
        assert_eq!(commands.for_repository(Path::new(&same)), Some("0"));
    }
    // En Linux, `MI WEB` es otra carpeta, y no está; en Windows es la misma.
    let upper = dir.path().join("MI WEB");
    let is_same = upper.is_dir();
    assert_eq!(commands.for_repository(&upper).is_some(), is_same);
    assert!(is_same || !cfg!(windows));
    // Y si están las dos, cada una es la suya.
    if !is_same {
        fs::create_dir(&upper).unwrap();
        assert_eq!(commands.for_repository(&upper), None);
    }
}

/// Un enlace a una carpeta. En Windows es una unión, que no pide permisos.
fn link_folder(to: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, link).unwrap();
    #[cfg(windows)]
    {
        let mut command = std::process::Command::new("cmd");
        command.args(["/C", "mklink", "/J"]).arg(link).arg(to);
        assert!(command.output().unwrap().status.success(), "mklink /J");
    }
}

/// Quita el enlace y deja la carpeta.
fn unlink_folder(link: &Path) {
    if cfg!(windows) {
        fs::remove_dir(link).unwrap();
    } else {
        fs::remove_file(link).unwrap();
    }
}

/// Se compara por dónde lleva y no por cómo se llega.
#[test]
fn por_un_enlace_se_llega_a_la_misma() {
    let dir = TempDir::new("preparar-enlace");
    let [web, other, link] = ["web", "otra", "enlace"].map(|name| dir.path().join(name));
    fs::create_dir(&web).unwrap();
    fs::create_dir(&other).unwrap();
    link_folder(&web, &link);
    let by_link = commands(&[&link]);
    assert_eq!(by_link.for_repository(&web), Some("0"));
    assert_eq!(by_link.for_repository(&other), None);
    assert_eq!(commands(&[&web]).for_repository(&link), Some("0"));
    // Dos formas de llegar a la misma: vale la primera del archivo.
    assert_eq!(commands(&[&link, &web]).for_repository(&web), Some("0"));
    // Cuando el enlace pasa a llevar a otra, su orden también.
    unlink_folder(&link);
    link_folder(&other, &link);
    assert_eq!(by_link.for_repository(&web), None);
    assert_eq!(by_link.for_repository(&other), Some("0"));
}

/// La de una que ya no está se queda, por si es un disco sin conectar: vale para esa ruta, tal
/// como está escrita, y no para otra.
#[test]
fn una_carpeta_que_ya_no_esta_no_estorba() {
    let dir = TempDir::new("preparar-borrada");
    let [gone, web] = ["borrada", "web"].map(|name| dir.path().join(name));
    fs::create_dir(&gone).unwrap();
    fs::create_dir(&web).unwrap();
    let commands = commands(&[&gone, &web]);
    fs::remove_dir(&gone).unwrap();
    assert_eq!(commands.for_repository(&web), Some("1"));
    assert_eq!(commands.for_repository(&gone), Some("0"));
    for other in ["borrada/dentro", "borrada2", "web/../borrada"] {
        let other = dir.path().join(other);
        assert_eq!(commands.for_repository(&other), None, "{other:?}");
    }
    fs::create_dir(&gone).unwrap();
    assert_eq!(commands.for_repository(&gone), Some("0"));
}
