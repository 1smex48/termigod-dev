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
}
