//! El entorno: el que da quien arranca el núcleo, y el que ve cada programa.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

/// Las variables que recibe el núcleo. En Windows los nombres no distinguen
/// mayúsculas, y de una repetida vale la última, como en `tg-pty`.
pub(crate) struct Env(Vec<(OsString, OsString)>);

/// Lo que dejó puesto el terminal desde el que se abrió la app, si se abrió desde
/// uno. Hablan de aquel, y hay programas que cambian lo que hacen según cuál sea.
const FROM_OTHER_TERMINALS: [&str; 5] = [
    "TERM_PROGRAM",
    "TERM_PROGRAM_VERSION",
    "VTE_VERSION",
    "WT_PROFILE_ID",
    "WT_SESSION",
];

impl Env {
    pub(crate) fn new(all: Vec<(OsString, OsString)>) -> Self {
        Self(all)
    }

    /// El valor de una variable, si está y no está vacía.
    pub(crate) fn get(&self, name: &str) -> Option<&OsStr> {
        let mut found = self.0.iter().rev();
        let value = found.find_map(|(key, value)| is_same(key, name).then_some(value))?;
        (!value.is_empty()).then_some(value)
    }

    /// Las carpetas del `PATH`. Las que no son una ruta completa no cuentan: la
    /// actual puede ser la de un repositorio ajeno.
    pub(crate) fn path(&self) -> Vec<PathBuf> {
        tg_pty::path_folders(self.get("PATH").unwrap_or_default())
    }

    /// La carpeta del usuario.
    pub(crate) fn home(&self) -> Option<PathBuf> {
        let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        self.get(name).map(PathBuf::from)
    }

    /// El entorno de un programa que corre en uno de nuestros terminales.
    pub(crate) fn for_program(&self) -> Vec<(OsString, OsString)> {
        // Una app abierta desde el Finder o desde un escritorio puede no tener
        // idioma, y entonces los shells no entienden las tildes.
        let locale = if ["LC_ALL", "LC_CTYPE", "LANG"]
            .iter()
            .any(|name| self.get(name).is_some())
        {
            None
        } else if cfg!(target_os = "macos") {
            Some(("LC_CTYPE", "UTF-8"))
        } else if cfg!(unix) {
            Some(("LANG", "C.UTF-8"))
        } else {
            None
        };
        let ours = [("TERM", "xterm-256color"), ("COLORTERM", "truecolor")];
        let ours: Vec<_> = ours.into_iter().chain(locale).collect();
        let is_replaced = |key: &OsStr| {
            let names = ours.iter().map(|(name, _)| *name);
            let mut names = names.chain(FROM_OTHER_TERMINALS);
            names.any(|name| is_same(key, name))
        };
        let kept = self.0.iter().filter(|(key, _)| !is_replaced(key));
        let ours = ours
            .iter()
            .map(|&(name, value)| (name.into(), value.into()));
        kept.cloned().chain(ours).collect()
    }
}

fn is_same(key: &OsStr, name: &str) -> bool {
    if cfg!(windows) {
        key.eq_ignore_ascii_case(name)
    } else {
        key == name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(all: &[(&str, &str)]) -> Env {
        Env::new(all.iter().map(|(k, v)| (k.into(), v.into())).collect())
    }

    #[test]
    fn de_una_repetida_vale_la_ultima_y_vacia_no_vale() {
        let env = env(&[("A", "1"), ("A", "2"), ("B", ""), ("a", "3")]);
        let expected = if cfg!(windows) { "3" } else { "2" };
        assert_eq!(env.get("A"), Some(OsStr::new(expected)));
        assert_eq!(env.get("B"), None);
        assert_eq!(env.get("C"), None);
    }

    #[test]
    fn del_path_solo_valen_las_rutas_completas() {
        let (separator, folder) = if cfg!(windows) {
            (";", r"C:\uno")
        } else {
            (":", "/uno")
        };
        let path = [folder, "", ".", "dos"].join(separator);
        assert_eq!(env(&[("PATH", &path)]).path(), [PathBuf::from(folder)]);
        assert!(env(&[]).path().is_empty());
    }

    #[test]
    fn un_programa_ve_nuestro_terminal_y_no_el_de_fuera() {
        let given = [
            ("TERM", "dumb"),
            ("TERM_PROGRAM", "otro"),
            ("WT_SESSION", "x"),
            ("CLAVE", "valor"),
            ("LANG", "es_ES.UTF-8"),
        ];
        let expected = [
            ("CLAVE", "valor"),
            ("LANG", "es_ES.UTF-8"),
            ("TERM", "xterm-256color"),
            ("COLORTERM", "truecolor"),
        ];
        let pairs = |all: &[(&str, &str)]| env(all).0;
        assert_eq!(env(&given).for_program(), pairs(&expected));
        // Sin idioma, se le pone uno que entienda UTF-8. En Windows no hay.
        let mut expected = vec![("TERM", "xterm-256color"), ("COLORTERM", "truecolor")];
        if cfg!(target_os = "macos") {
            expected.push(("LC_CTYPE", "UTF-8"));
        } else if cfg!(unix) {
            expected.push(("LANG", "C.UTF-8"));
        }
        assert_eq!(env(&[]).for_program(), pairs(&expected));
    }
}
