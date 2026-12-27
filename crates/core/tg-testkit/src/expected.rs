//! Los archivos esperados: lo que se observó en un núcleo, guardado para
//! compararlo con lo que da cada ejecución.
//!
//! # Dónde están
//!
//! En `tg-testkit`, en `corpus/esperado/`, uno por caso
//! (`<nombre del caso>.json`), comunes a todos los backends: el corpus se
//! ejecuta en cada backend para que un núcleo sirva de oráculo del otro
//! (`docs/plan.md`, «Sistema de ingeniería»). La ruta sale de
//! `CARGO_MANIFEST_DIR` al compilar este crate ([`default_dir`]), así que no
//! depende de la carpeta desde la que se lanzan los tests. Los escribe P9,
//! con libghostty, el núcleo del hito 1.
//!
//! # Cuándo se escriben
//!
//! Nunca, salvo que se pida con la variable de entorno
//! [`TG_TESTKIT_UPDATE`](UPDATE_VAR) a `1`:
//!
//! - **Sin la variable** (o vacía), un archivo que falta o que no coincide
//!   hace fallar el test, y no se escribe nada.
//! - **Con `TG_TESTKIT_UPDATE=1`**, el que falta o no coincide se reescribe,
//!   **y el test falla igual**, diciendo qué escribió. Así una ejecución con
//!   la variable puesta por error, en local o en CI, no pasa en silencio:
//!   hay que volver a ejecutar sin ella para que pase. Uno que coincide no
//!   se toca.
//! - Cualquier otro valor es un error que dice los valores válidos.
//!
//! En PowerShell: `$env:TG_TESTKIT_UPDATE = '1'` antes del comando, y
//! `Remove-Item Env:TG_TESTKIT_UPDATE` al acabar. Ni `cargo xtask check` ni
//! CI miran esa variable: si estuviera puesta en CI, el paso fallaría y
//! además el último paso de CI («Sin archivos modificados») vería los
//! archivos cambiados.
//!
//! # Formato
//!
//! JSON con LF y salto final, en UTF-8. La comparación lee el archivo y
//! compara valores, no texto, así que no depende del final de línea (un
//! archivo con CRLF, como el que deja git con `core.autocrlf`, se lee igual)
//! ni del sistema.

use std::ffi::OsStr;
use std::fmt;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::case::{Case, check_name};
use crate::outcome::Outcome;
use crate::record::{self, CaseRecord};

/// La variable de entorno que pide reescribir los archivos esperados.
pub const UPDATE_VAR: &str = "TG_TESTKIT_UPDATE";

/// La carpeta de los archivos esperados comunes: `corpus/esperado/` dentro
/// de `tg-testkit`.
pub fn default_dir() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/corpus/esperado"))
}

/// Qué se hace con un archivo esperado que falta o no coincide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateMode {
    /// Se dice, y el test falla. No se escribe nada.
    Compare,
    /// Se reescribe, y el test falla igual diciendo qué escribió.
    Write,
}

impl UpdateMode {
    /// El modo que pide la variable [`UPDATE_VAR`].
    pub fn from_env() -> Result<Self, String> {
        Self::parse(std::env::var_os(UPDATE_VAR).as_deref())
    }

    /// El modo que pide `value`, el valor de la variable: sin valor o vacío,
    /// [`Compare`](Self::Compare); `1`, [`Write`](Self::Write); cualquier
    /// otro, un error.
    pub fn parse(value: Option<&OsStr>) -> Result<Self, String> {
        match value {
            None => Ok(Self::Compare),
            Some(value) if value.is_empty() => Ok(Self::Compare),
            Some(value) if value == "1" => Ok(Self::Write),
            Some(value) => Err(format!(
                "{UPDATE_VAR} vale «{}»: tiene que valer 1, para reescribir los archivos esperados, o no estar puesta",
                value.to_string_lossy()
            )),
        }
    }
}

/// Dónde están los archivos esperados y qué hacer cuando no coinciden.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expectations {
    dir: PathBuf,
    mode: UpdateMode,
}

impl Expectations {
    /// Los archivos de `dir`, con el modo `mode`.
    pub fn new(dir: impl Into<PathBuf>, mode: UpdateMode) -> Self {
        Self {
            dir: dir.into(),
            mode,
        }
    }

    /// Los archivos comunes ([`default_dir`]), con el modo que pida
    /// [`UPDATE_VAR`]. Es lo que usan los tests de cada backend.
    pub fn shared() -> Result<Self, String> {
        Ok(Self::new(default_dir(), UpdateMode::from_env()?))
    }

    /// La carpeta.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// El modo.
    pub fn mode(&self) -> UpdateMode {
        self.mode
    }

    /// El archivo del caso que se llama `case`. Un error si el nombre no
    /// vale para un caso ([`Case::validate`]), que es lo que impide que un
    /// archivo quede fuera de la carpeta.
    pub fn path_of(&self, case: &str) -> Result<PathBuf, String> {
        check_name(case)?;
        Ok(self.dir.join(format!("{case}.json")))
    }

    /// Compara lo que dejó `outcome` con el archivo de `case`. En modo
    /// [`UpdateMode::Write`] reescribe el archivo si falta o no coincide, y
    /// devuelve [`Mismatch::Written`]. Con un nombre de caso que no vale no
    /// lee ni escribe nada.
    pub fn check(&self, case: &Case, outcome: &Outcome) -> Result<(), Mismatch> {
        let found = CaseRecord::new(case, outcome);
        let problem = match self.compare_record(&found) {
            Ok(()) => return Ok(()),
            Err(problem @ Mismatch::BadName { .. }) => return Err(problem),
            Err(problem) => problem,
        };
        match self.mode {
            UpdateMode::Compare => Err(problem),
            UpdateMode::Write => Err(self.write(&found, problem)),
        }
    }

    /// Compara lo que dejó `outcome` con el archivo de `case`, sin escribir
    /// nada, sea cual sea el modo.
    pub fn compare(&self, case: &Case, outcome: &Outcome) -> Result<(), Mismatch> {
        self.compare_record(&CaseRecord::new(case, outcome))
    }

    /// Los archivos de la carpeta que no son el archivo esperado de ninguno
    /// de `cases`, en orden: los de un caso que se quitó o al que se le
    /// cambió el nombre, y cualquier otro. Una carpeta que no existe no tiene
    /// ninguno.
    pub fn orphans(&self, cases: &[Case]) -> Result<Vec<PathBuf>, String> {
        let entries = match fs::read_dir(&self.dir) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(format!("no se puede leer {}: {error}", self.dir.display())),
            Ok(entries) => entries,
        };
        let mut orphans = Vec::new();
        for entry in entries {
            let entry = entry
                .map_err(|error| format!("no se puede leer {}: {error}", self.dir.display()))?;
            let name = entry.file_name();
            let known = name.to_str().is_some_and(|name| {
                cases
                    .iter()
                    .any(|case| name.strip_suffix(".json") == Some(case.name))
            });
            if !known {
                orphans.push(entry.path());
            }
        }
        orphans.sort();
        Ok(orphans)
    }

    /// Compara `found` con su archivo.
    fn compare_record(&self, found: &CaseRecord) -> Result<(), Mismatch> {
        let name = found.case.clone();
        let path = match self.path_of(&found.case) {
            Ok(path) => path,
            Err(detail) => {
                return Err(Mismatch::BadName {
                    case: name,
                    path: self.dir.clone(),
                    detail,
                });
            }
        };
        let problem = match fs::read(&path) {
            Err(error) if error.kind() == ErrorKind::NotFound => {
                Mismatch::Missing { case: name, path }
            }
            Err(error) => Mismatch::Unreadable {
                case: name,
                path,
                detail: error.to_string(),
            },
            Ok(bytes) => match serde_json::from_slice::<CaseRecord>(&bytes) {
                Err(error) => Mismatch::Unreadable {
                    case: name,
                    path,
                    detail: error.to_string(),
                },
                Ok(expected) => match record::case_difference(&expected, found) {
                    None => return Ok(()),
                    Some(detail) => Mismatch::Different {
                        case: name,
                        path,
                        detail,
                    },
                },
            },
        };
        Err(problem)
    }

    /// Escribe `record` en su archivo, porque pasaba `why`.
    fn write(&self, record: &CaseRecord, why: Mismatch) -> Mismatch {
        let case = record.case.clone();
        let path = match self.path_of(&record.case) {
            Ok(path) => path,
            Err(detail) => {
                return Mismatch::BadName {
                    case,
                    path: self.dir.clone(),
                    detail,
                };
            }
        };
        let text = match serde_json::to_string_pretty(record) {
            Ok(text) => text + "\n",
            Err(error) => {
                return Mismatch::WriteFailed {
                    case,
                    path,
                    detail: error.to_string(),
                };
            }
        };
        let written = fs::create_dir_all(&self.dir).and_then(|()| fs::write(&path, text));
        match written {
            Ok(()) => Mismatch::Written {
                case,
                path,
                reason: why.reason(),
            },
            Err(error) => Mismatch::WriteFailed {
                case,
                path,
                detail: error.to_string(),
            },
        }
    }
}

/// Por qué un caso no pasa la comparación con su archivo esperado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mismatch {
    /// El nombre del caso no vale para un archivo: no se lee ni se escribe
    /// nada.
    BadName {
        /// El caso.
        case: String,
        /// La carpeta de los archivos.
        path: PathBuf,
        /// Lo que le pasa al nombre.
        detail: String,
    },
    /// El archivo no existe.
    Missing {
        /// El caso.
        case: String,
        /// El archivo.
        path: PathBuf,
    },
    /// El archivo no se puede leer, o no es un registro válido.
    Unreadable {
        /// El caso.
        case: String,
        /// El archivo.
        path: PathBuf,
        /// Lo que falló.
        detail: String,
    },
    /// El archivo no coincide con lo observado.
    Different {
        /// El caso.
        case: String,
        /// El archivo.
        path: PathBuf,
        /// La primera diferencia: el paso y, en un fotograma, la fila y la
        /// columna, con lo que se esperaba y lo que salió.
        detail: String,
    },
    /// Se reescribió, porque se pidió con [`UPDATE_VAR`].
    Written {
        /// El caso.
        case: String,
        /// El archivo.
        path: PathBuf,
        /// Por qué hubo que escribirlo.
        reason: String,
    },
    /// Se intentó reescribir y falló.
    WriteFailed {
        /// El caso.
        case: String,
        /// El archivo.
        path: PathBuf,
        /// Lo que falló.
        detail: String,
    },
}

impl Mismatch {
    /// El caso.
    pub fn case(&self) -> &str {
        match self {
            Self::BadName { case, .. }
            | Self::Missing { case, .. }
            | Self::Unreadable { case, .. }
            | Self::Different { case, .. }
            | Self::Written { case, .. }
            | Self::WriteFailed { case, .. } => case,
        }
    }

    /// El archivo o, con [`BadName`](Self::BadName), la carpeta.
    pub fn path(&self) -> &Path {
        match self {
            Self::BadName { path, .. }
            | Self::Missing { path, .. }
            | Self::Unreadable { path, .. }
            | Self::Different { path, .. }
            | Self::Written { path, .. }
            | Self::WriteFailed { path, .. } => path,
        }
    }

    /// Lo que pasa, sin el caso ni el archivo.
    fn reason(&self) -> String {
        match self {
            Self::Missing { .. } => "faltaba".to_owned(),
            Self::Unreadable { detail, .. } => format!("no se podía leer: {detail}"),
            Self::Different { detail, .. } => format!("no coincidía: {detail}"),
            Self::Written { reason, .. } => reason.clone(),
            Self::BadName { detail, .. } | Self::WriteFailed { detail, .. } => detail.clone(),
        }
    }
}

impl fmt::Display for Mismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let case = self.case();
        let path = self.path().display();
        match self {
            Self::BadName { detail, .. } => write!(
                f,
                "caso «{case}»: {detail}; no se lee ni se escribe nada en {path}"
            ),
            Self::Missing { .. } => write!(
                f,
                "caso «{case}»: falta su archivo esperado, {path}. Para escribirlo, ejecuta el test con {UPDATE_VAR}=1 (en PowerShell, $env:{UPDATE_VAR} = '1') y revisa lo escrito antes de guardarlo en git"
            ),
            Self::Unreadable { detail, .. } => {
                write!(f, "caso «{case}»: no se puede leer {path}: {detail}")
            }
            Self::Different { detail, .. } => {
                write!(f, "caso «{case}», comparado con {path}: {detail}")
            }
            Self::Written { reason, .. } => write!(
                f,
                "caso «{case}»: se escribió {path} ({reason}). El test falla igual: vuelve a ejecutarlo sin {UPDATE_VAR} para comprobarlo"
            ),
            Self::WriteFailed { detail, .. } => {
                write!(f, "caso «{case}»: no se pudo escribir {path}: {detail}")
            }
        }
    }
}

impl std::error::Error for Mismatch {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_variable_solo_admite_nada_o_un_1() {
        assert_eq!(UpdateMode::parse(None), Ok(UpdateMode::Compare));
        assert_eq!(
            UpdateMode::parse(Some(OsStr::new(""))),
            Ok(UpdateMode::Compare)
        );
        assert_eq!(
            UpdateMode::parse(Some(OsStr::new("1"))),
            Ok(UpdateMode::Write)
        );
        for value in ["0", "true", "si", " 1"] {
            let error = UpdateMode::parse(Some(OsStr::new(value))).unwrap_err();
            assert!(
                error.contains(UPDATE_VAR) && error.contains(value),
                "{error}"
            );
        }
    }

    #[test]
    fn la_carpeta_comun_es_la_de_este_crate() {
        let dir = default_dir();
        assert!(dir.ends_with("corpus/esperado"), "{}", dir.display());
        assert!(dir.starts_with(env!("CARGO_MANIFEST_DIR")));
        let expectations = Expectations::new(&dir, UpdateMode::Compare);
        assert_eq!(expectations.path_of("sgr"), Ok(dir.join("sgr.json")));
        for name in ["../sgr", "a/b", "a\\b", "..", "", "sgr.json", "C:x"] {
            let error = expectations.path_of(name).unwrap_err();
            assert!(error.contains("no vale"), "«{name}»: {error}");
        }
    }
}
