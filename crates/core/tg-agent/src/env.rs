//! Las variables de entorno, que pueden llevar claves de API.

use std::ffi::{OsStr, OsString};
use std::fmt;

/// Variables de entorno, con sus valores.
///
/// **Los valores no se enseñan**: su `Debug` da solo los nombres, y no se puede
/// serializar. En Windows los nombres no distinguen mayúsculas, y de una repetida
/// vale la última, como en `tg-pty`.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct EnvVars(Vec<(OsString, OsString)>);

impl EnvVars {
    /// Las variables que se le den, tal cual.
    pub fn new(vars: Vec<(OsString, OsString)>) -> Self {
        Self(vars)
    }

    /// El valor de una variable. Si está vacía da el valor vacío.
    pub fn get(&self, name: impl AsRef<OsStr>) -> Option<&OsStr> {
        let mut found = self.0.iter().rev();
        found.find_map(|(key, value)| is_same(key, name.as_ref()).then_some(value.as_os_str()))
    }

    /// Todas, para dárselas a quien lanza el programa.
    pub fn into_vec(self) -> Vec<(OsString, OsString)> {
        self.0
    }
}

impl fmt::Debug for EnvVars {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(self.0.iter().map(|(name, _)| name))
            .finish()
    }
}

/// Lo que cambia un agente en el entorno con el que se lanza.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EnvChanges {
    /// Las que se ponen. Sustituyen a las que haya con el mismo nombre.
    pub set: EnvVars,
    /// Las que se quitan, por su nombre entero. Son las que un agente deja a lo que
    /// lanza, y con las que otro creería que está dentro de él.
    pub unset: Vec<OsString>,
}

impl EnvChanges {
    /// Ese entorno, con los cambios hechos. Una que se quita y se pone queda puesta.
    pub fn apply(&self, env: &EnvVars) -> EnvVars {
        let is_changed = |name: &OsStr| {
            let mut unset = self.unset.iter();
            unset.any(|gone| is_same(gone, name)) || self.set.get(name).is_some()
        };
        let kept = env.0.iter().filter(|(name, _)| !is_changed(name));
        EnvVars(kept.chain(&self.set.0).cloned().collect())
    }
}

fn is_same(one: &OsStr, other: &OsStr) -> bool {
    if cfg!(windows) {
        one.eq_ignore_ascii_case(other)
    } else {
        one == other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(all: &[(&str, &str)]) -> EnvVars {
        EnvVars::new(all.iter().map(|(k, v)| (k.into(), v.into())).collect())
    }

    #[test]
    fn al_mostrarlas_salen_los_nombres_y_no_los_valores() {
        let secret = vars(&[("CLAVE_DE_API", "secreto"), ("PATH", "C:/uno")]);
        let changes = EnvChanges {
            set: secret.clone(),
            unset: vec!["OTRA".into()],
        };
        let text = format!("{secret:?} {secret:#?} {changes:?} {changes:#?}");
        for name in ["CLAVE_DE_API", "PATH", "OTRA"] {
            assert!(text.contains(name), "{text}");
        }
        for value in ["secreto", "C:/uno"] {
            assert!(!text.contains(value), "{text}");
        }
    }

    #[test]
    fn de_una_repetida_vale_la_ultima() {
        let env = vars(&[("A", "1"), ("A", "2"), ("a", "3"), ("B", "")]);
        let expected = if cfg!(windows) { "3" } else { "2" };
        assert_eq!(env.get("A"), Some(OsStr::new(expected)));
        assert_eq!(env.get("B"), Some(OsStr::new("")));
        assert_eq!(env.get("C"), None);
    }

    #[test]
    fn se_quitan_y_se_ponen_todas_las_que_se_llaman_igual() {
        let env = vars(&[
            ("PATH", "uno"),
            ("AGENTE", "1"),
            ("AGENTE_DEL_USUARIO", "suya"),
            ("MODO", "viejo"),
            ("MODO", "más viejo"),
            ("AGENTE", "2"),
            ("LAS_DOS", "vieja"),
        ]);
        let changes = EnvChanges {
            set: vars(&[("MODO", "nuevo"), ("LAS_DOS", "nueva")]),
            unset: vec!["AGENTE".into(), "LAS_DOS".into(), "NO_ESTÁ".into()],
        };
        let expected = vars(&[
            ("PATH", "uno"),
            ("AGENTE_DEL_USUARIO", "suya"),
            ("MODO", "nuevo"),
            ("LAS_DOS", "nueva"),
        ]);
        assert_eq!(changes.apply(&env).into_vec(), expected.into_vec());
        // Sin cambios, sale el mismo.
        assert_eq!(EnvChanges::default().apply(&env).into_vec(), env.into_vec());
    }

    #[test]
    fn las_mayusculas_cuentan_como_en_cada_sistema() {
        let env = vars(&[("Agente", "1"), ("Modo", "viejo")]);
        let changes = EnvChanges {
            set: vars(&[("MODO", "nuevo")]),
            unset: vec!["AGENTE".into()],
        };
        let expected = if cfg!(windows) {
            vars(&[("MODO", "nuevo")])
        } else {
            vars(&[("Agente", "1"), ("Modo", "viejo"), ("MODO", "nuevo")])
        };
        assert_eq!(changes.apply(&env).into_vec(), expected.into_vec());
    }
}
