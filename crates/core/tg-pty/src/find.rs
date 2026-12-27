//! Buscar un programa en el `PATH`.
//!
//! Aquí nada se busca solo: [`CommandSpec`](crate::CommandSpec) y
//! [`Program`](crate::Program) piden la ruta completa. Esto es lo que usan para dar con
//! ella los que lanzan algo del usuario: sus shells (`tg-core`), su git (`tg-git`) y sus
//! agentes (`tg-agent-pty`). Está aquí porque los tres dependen ya de este crate
//! (nota 0018, «Decisiones (2026-12-26), paquete P35»).

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

/// Las carpetas de un `PATH`, en orden. Las que no son una ruta completa no cuentan: la
/// actual puede ser la de un repositorio ajeno.
pub fn path_folders(path: &OsStr) -> Vec<PathBuf> {
    std::env::split_paths(path)
        .filter(|folder| folder.is_absolute())
        .collect()
}

/// Si es un archivo que se puede ejecutar. Los alias de la tienda de Windows
/// (`WindowsApps`) están vacíos, y no cuentan: no son el programa, y puede que solo abran
/// la tienda.
pub fn is_program(file: &Path) -> bool {
    fs::metadata(file).is_ok_and(|data| data.is_file() && data.len() > 0 && can_execute(&data))
}

#[cfg(unix)]
fn can_execute(data: &fs::Metadata) -> bool {
    std::os::unix::fs::PermissionsExt::mode(&data.permissions()) & 0o111 != 0
}

#[cfg(windows)]
fn can_execute(_: &fs::Metadata) -> bool {
    true
}

/// Los sitios por los que se pasa para llegar a `path`: dónde está cada enlace que hay que
/// seguir, uno a uno, y al final adonde llevan. Cada uno, como lo da [`fs::canonicalize`].
///
/// Es para saber si un programa es de una carpeta de la que no hay que fiarse. No basta con
/// mirar la ruta escrita y la del final: un enlace que esté en esa carpeta y lleve a otra no
/// sale en ninguna de las dos si se llega a él por otro de fuera, y lo que se ejecuta lo elige
/// él.
///
/// Si `path` no existe, falta el final.
pub fn stops(path: &Path) -> Vec<PathBuf> {
    /// Los que sigue Linux antes de decir que dan vueltas.
    const MAX_LINKS: usize = 40;
    let end = fs::canonicalize(path).ok();
    // Lo corriente, y así no se mira carpeta a carpeta.
    if let Some(end) = &end
        && is_written_so(path, end)
    {
        return vec![end.clone()];
    }
    let is_link = |part: &Path| fs::symlink_metadata(part).is_ok_and(|data| data.is_symlink());
    let mut stops = Vec::new();
    let mut path = as_opened(path);
    for _ in 0..MAX_LINKS {
        // El primero desde la raíz: por delante de él no hay ninguno.
        let link = path.ancestors().filter(|part| is_link(part)).last();
        let Some((link, folder)) = link.and_then(|link| Some((link, link.parent()?))) else {
            break;
        };
        let (Some(name), Ok(target)) = (link.file_name(), fs::read_link(link)) else {
            break;
        };
        stops.extend(fs::canonicalize(folder).map(|folder| folder.join(name)));
        let rest = path.strip_prefix(link).unwrap_or(Path::new(""));
        path = as_opened(&folder.join(target).join(rest));
    }
    stops.extend(end);
    stops
}

/// La ruta que abre el sistema cuando se le da `path`. Windows le quita los `..` antes de
/// mirar qué hay en ella, y se salta el enlace que lleven delante; en los demás se quedan,
/// porque se sube desde donde lleve el enlace. Va sin la barra del final, con la que el último
/// se da por seguido.
fn as_opened(path: &Path) -> PathBuf {
    let whole = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    whole.components().collect()
}

/// Si `path` está escrita igual que `real`, que en Windows lleva un prefijo.
fn is_written_so(path: &Path, real: &Path) -> bool {
    let plain = real.to_str().and_then(|real| real.strip_prefix(r"\\?\"));
    path.as_os_str() == real
        || (cfg!(windows) && plain.is_some_and(|real| path.as_os_str() == real))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn del_path_solo_valen_las_rutas_completas_y_en_su_orden() {
        let (separator, first, second, other) = if cfg!(windows) {
            (";", r"C:\uno", r"D:\dos", r"C:sin-barra")
        } else {
            (":", "/uno", "/dos", "~/dos")
        };
        let path = [first, "", ".", "dos", other, second].join(separator);
        let folders = path_folders(OsStr::new(&path));
        assert_eq!(folders, [PathBuf::from(first), PathBuf::from(second)]);
        assert!(path_folders(OsStr::new("")).is_empty());
    }

    #[test]
    fn un_programa_es_un_archivo_con_algo_dentro_que_se_puede_ejecutar() {
        // El de este test lo es.
        assert!(is_program(&std::env::current_exe().unwrap()));
        let folder = std::env::temp_dir().join(format!("tg-pty-buscar-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let (empty, text) = (folder.join("vacío.exe"), folder.join("texto.exe"));
        fs::write(&empty, "").unwrap();
        fs::write(&text, "algo").unwrap();
        let found = [&empty, &text, &folder, &folder.join("falta")].map(|file| is_program(file));
        fs::remove_dir_all(&folder).unwrap();
        // En Windows no hay permiso de ejecutar que mirar.
        assert_eq!(found, [false, cfg!(windows), false, false]);
    }

    /// Una carpeta temporal que se borra al soltarla.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            // Sin enlaces por el camino: en macOS, la temporal está detrás de uno.
            let temp = fs::canonicalize(std::env::temp_dir()).unwrap();
            let folder = temp.join(format!("tg-pty-{name}-{}", std::process::id()));
            fs::create_dir(&folder).unwrap();
            Self(folder)
        }

        /// La ruta como la escribiría alguien, sin el prefijo que le pone Windows.
        fn written(&self) -> PathBuf {
            let text = self.0.to_str().unwrap();
            text.strip_prefix(r"\\?\").unwrap_or(text).into()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Una carpeta que lleva a otra. En Windows es una unión, que no pide permisos.
    fn link_folder(link: &Path, to: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(to, link).unwrap();
        #[cfg(windows)]
        {
            let mut command = std::process::Command::new("cmd");
            // Con las barras de Windows: con las otras, `mklink` ve opciones.
            let [link, to] = [link, to].map(|path| path.components().collect::<PathBuf>());
            command.args(["/C", "mklink", "/J"]).arg(link).arg(to);
            assert!(command.output().unwrap().status.success(), "mklink /J");
        }
    }

    /// Un enlace que lleva a otro: el del medio no está ni en lo que se escribe ni al final.
    #[test]
    fn de_una_ruta_salen_todos_los_enlaces_por_los_que_pasa() {
        let folder = Folder::new("enlaces");
        let (real, root) = (&folder.0, folder.written());
        for name in ["repo", "fuera/bin"] {
            fs::create_dir_all(root.join(name)).unwrap();
        }
        fs::write(root.join("fuera/bin/programa"), "algo").unwrap();
        link_folder(&root.join("repo/atajo"), &root.join("fuera"));
        link_folder(&root.join("enlace"), &root.join("repo"));

        let end = real.join("fuera").join("bin").join("programa");
        let path = root.join("enlace").join("atajo").join("bin");
        let expected = [
            real.join("enlace"),
            real.join("repo").join("atajo"),
            end.clone(),
        ];
        assert_eq!(stops(&path.join("programa")), expected);
        // Con una barra al final, el sistema ya da por seguido el último.
        let link = root.join("enlace").join("atajo").join("");
        let expected = [
            real.join("enlace"),
            real.join("repo").join("atajo"),
            real.join("fuera"),
        ];
        assert_eq!(stops(&link), expected);
        // Sin ninguno, solo ella.
        let direct = root.join("fuera").join("bin").join("programa");
        assert_eq!(stops(&direct), [end]);
        assert_eq!(stops(&root.join("falta")), [""; 0].map(PathBuf::from));
    }

    /// Windows quita los `..` antes de abrir la ruta, y ni mira el enlace que haya delante. Linux
    /// y macOS lo siguen, y suben desde donde lleva. Aquí cada uno acaba en un sitio.
    #[test]
    fn con_un_enlace_antes_de_subir_se_va_por_donde_va_el_sistema() {
        let folder = Folder::new("subir");
        let (real, root) = (&folder.0, folder.written());
        for name in ["repo", "fuera", "lejos/hondo", "lejos/enlace/bin"] {
            fs::create_dir_all(root.join(name)).unwrap();
        }
        for name in ["fuera/programa", "lejos/enlace/bin/programa"] {
            fs::write(root.join(name), "algo").unwrap();
        }
        link_folder(&root.join("repo/bin"), &root.join("fuera"));
        link_folder(&root.join("enlace"), &root.join("repo"));
        link_folder(&root.join("atajo"), &root.join("lejos/hondo"));

        let path: PathBuf = ["atajo", "..", "enlace", "bin", "programa"]
            .iter()
            .collect();
        let expected: &[&[&str]] = if cfg!(windows) {
            &[&["enlace"], &["repo", "bin"], &["fuera", "programa"]]
        } else {
            &[&["atajo"], &["lejos", "enlace", "bin", "programa"]]
        };
        let expected = expected.iter().map(|names| {
            let inside: PathBuf = names.iter().collect();
            real.join(inside)
        });
        assert_eq!(stops(&root.join(path)), expected.collect::<Vec<_>>());
    }

    /// El último también cuenta cuando es un archivo, y con una ruta que sube.
    #[cfg(unix)]
    #[test]
    fn un_archivo_que_es_un_enlace_esta_donde_esta_el_enlace() {
        use std::os::unix::fs::symlink;

        let folder = Folder::new("enlace-de-archivo");
        let root = &folder.0;
        fs::create_dir_all(root.join("repo/bin")).unwrap();
        fs::write(root.join("programa"), "algo").unwrap();
        symlink("../../programa", root.join("repo/bin/git")).unwrap();
        link_folder(&root.join("enlace"), &root.join("repo/bin"));
        let expected = ["enlace", "repo/bin/git", "programa"].map(|name| root.join(name));
        assert_eq!(stops(&root.join("enlace/git")), expected);

        // Uno que lleva a sí mismo no lleva a ninguna parte, y se acaba.
        symlink("vuelta", root.join("vuelta")).unwrap();
        let round = stops(&root.join("vuelta"));
        assert!(round.iter().all(|stop| *stop == root.join("vuelta")));
        assert!(round.len() < 100, "{}", round.len());
    }
}
