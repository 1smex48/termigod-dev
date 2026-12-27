//! Comprobación de que los lints del workspace se aplican a todos los crates.
//!
//! Los lints de `[workspace.lints]` del `Cargo.toml` raíz solo valen para los
//! crates que los heredan. Un crate que no lo declara compila sin ellos y
//! clippy no dice nada. Reglas:
//!
//! 1. El `Cargo.toml` raíz prohíbe cada lint de `PROTECTED_LINTS` con su
//!    línea `nombre = "deny"` en su tabla de `[workspace.lints]`, y ninguna
//!    otra línea, fuera de los comentarios, nombra una de las palabras del
//!    lint: un grupo o un nombre antiguo con otro nivel y más prioridad
//!    anularía el `deny`. Tampoco admite escapes ni cadenas de varias líneas,
//!    que pueden escribir un nombre sin que se lea.
//! 2. Todo miembro del workspace hereda los lints: su `Cargo.toml` tiene una
//!    sección `[lints]` cuya única línea es `workspace = true`.
//! 3. Ningún archivo `.rs` de un miembro rebaja uno de los lints de
//!    `PROTECTED_LINTS` con un atributo `allow`, `expect` o `warn`, ni por su
//!    nombre, ni por un nombre antiguo, ni por un grupo que lo contenga. Cada
//!    lint dice qué crates son la excepción.
//! 4. Ningún archivo `.rs` de un miembro esconde código a clippy. No puede:
//!    - nombrar `clippy` en la condición de un `cfg` o de un `cfg_attr`, ni
//!      en la de una rama de `cfg_select!`;
//!    - llevar la instrucción `rustc-cfg` de cargo con el valor `test` detrás,
//!      en la misma línea, que mete en la biblioteca el código de los tests,
//!      donde clippy permite `unwrap` y `expect`; ni con una barra invertida
//!      entre la instrucción y el final de su cadena, en la misma línea,
//!      porque un escape escribe ese valor sin que se lea. Solo se admiten el
//!      `\n` justo antes de las comillas que cierran la cadena y las comillas
//!      escapadas, que solo escriben unas comillas;
//!    - nombrar una de `CLIPPY_VARIABLES`: las variables de entorno que
//!      delatan a clippy o que cambian sus opciones o la carpeta de su
//!      configuración.
//! 5. Ningún archivo `.rs` de un miembro trae un módulo con un atributo
//!    `path` que no lleve a un `.rs` de la carpeta del miembro: el módulo
//!    vendría de un archivo que esta comprobación no lee. El valor tiene que
//!    acabar en `.rs`, con algo delante en el nombre del archivo, y no puede
//!    llevar una barra invertida, `:` ni `~`, ni empezar por `/`, ni tener,
//!    salvo `.` y `..`, un nombre con `..` dentro o hecho solo de puntos y
//!    espacios. Puede llevar `..` si, contado desde la carpeta del archivo
//!    que lo declara, no sale de la del miembro en ningún paso, y si en la
//!    carpeta del miembro no hay enlaces simbólicos ni uniones que lleven a
//!    una carpeta (ver `is_reviewed_path`). Un `path` es un atributo justo
//!    detrás de `#[` o de `#![`, o dentro de un `cfg_attr`, detrás de su
//!    condición.
//! 6. Todo target de un miembro (su biblioteca, sus binarios, sus tests, su
//!    script de build...) empieza en un `.rs` de la carpeta del miembro, sin
//!    `..` en la ruta. Lo dice `cargo metadata`, también cuando el
//!    `Cargo.toml` cambia la ruta con `[lib] path`, `build` o `[[bin]] path`.
//!    Si no, el código vendría de un archivo que las reglas 3 a 5 no leen.
//! 7. En los crates sin permiso para `unsafe`, ningún archivo `.rs` usa esa
//!    palabra como palabra clave (ver `unsafe_code_lines`). El lint
//!    `unsafe_code` ya avisa del código escrito en el propio crate, pero no
//!    del que sale de una macro de otro crate.
//! 8. La configuración de clippy no rebaja los lints: ver `clippy_config.rs`.
//!
//! Las reglas leen texto, no compilan nada, y ante la duda rechazan:
//!
//! - Los `Cargo.toml` se leen línea a línea y solo se admite una forma de
//!   escribir lo que se pide. Otras formas que cargo entiende igual
//!   (`lints.workspace = true`, `lints = { workspace = true }`) se rechazan
//!   con un mensaje que dice cuál se espera.
//! - Los `.rs` se leen sin distinguir código de comentarios ni de cadenas: un
//!   comentario que contenga el atributo entero también se denuncia. Lo único
//!   que se salta son los comentarios en los huecos de un atributo, que rustc
//!   trata como espacios, y los comentarios, las cadenas y los caracteres
//!   dentro de su lista, para que un paréntesis o una coma escritos ahí no la
//!   corten. En `cfg_select!` tampoco cuentan el código de las ramas ni los
//!   comentarios: solo las condiciones.
//!
//! Lo que estas reglas no ven:
//!
//! - Un atributo, o una condición de `cfg_select!`, fabricados por una macro,
//!   ni un `cfg_select!` usado con otro nombre (`use core::cfg_select as otro`).
//! - Adónde lleva un atributo `path` escrito dentro de una macro (un
//!   `macro_rules!` o el código que devuelve una proc-macro). La regla 5 lo
//!   cuenta desde la carpeta del archivo en el que está escrito, y rustc,
//!   desde la del módulo en el que se usa la macro, que puede estar más
//!   arriba: con `..`, puede salir de la carpeta del crate.
//! - Un enlace simbólico que aparezca después de esta comprobación, como uno
//!   que cree un script de build antes de que se compile su crate. En Linux y
//!   macOS, un `..` de un atributo `path` sube a través de él a la carpeta que
//!   contiene su destino, que puede estar fuera del crate. En Windows no:
//!   allí `..` se resuelve sobre la ruta escrita, sin seguir el enlace.
//! - Código traído con `include!` desde un archivo que no acabe en `.rs` o
//!   desde fuera de la carpeta del crate.
//! - El código que genera una macro. Clippy no lo mira, así que un
//!   `.unwrap()` o un `.expect()` escrito dentro de un `macro_rules!` pasa sin
//!   rebajar ningún lint. Si la macro es de otro crate (un `macro_rules!`
//!   exportado o una proc-macro, también las de tg-pty), tampoco lo mira
//!   `unsafe_code` en el crate que la usa. La regla 7 para la palabra
//!   `unsafe` escrita en un crate sin permiso, pero no la que llega de tg-pty
//!   ni la que una proc-macro monte desde una cadena. Todo eso sigue
//!   prohibido.
//! - La condición de los tests activada desde fuera del código, como con
//!   `--cfg test` en `RUSTFLAGS`.
//! - Un script de build, o el propio código, que se porte distinto bajo
//!   clippy por otras vías: otra variable de entorno, una de
//!   `CLIPPY_VARIABLES` o una instrucción `rustc-cfg` con un nombre o un
//!   valor que la regla 4 no lee (el de una variable, uno montado con
//!   `concat!` o con `format!`, o uno escrito en otra línea), o un archivo que
//!   deje otro programa.
//! - Código que clippy no compila por otras condiciones: pasa con el perfil
//!   de desarrollo y con todas las features, así que no ve lo que solo existe
//!   sin `debug_assertions` o sin una feature.
//! - El código local que no es miembro del workspace. No pasa por aquí, pero
//!   la comprobación de capas lo prohíbe.

use std::ffi::OsStr;
use std::fmt;
use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::clippy_config;
use crate::metadata::{self, Metadata};

/// Un lint de `[workspace.lints]` que el código no puede rebajar por su cuenta.
#[derive(Debug, PartialEq, Eq)]
struct ProtectedLint {
    /// Su nombre completo, para los mensajes.
    name: &'static str,
    /// Las palabras que lo rebajan dentro de un atributo: su nombre sin el
    /// prefijo de la herramienta, sus nombres antiguos y los de los grupos
    /// que lo contienen. Son también las que el `Cargo.toml` raíz solo puede
    /// nombrar en la línea que lo prohíbe.
    words: &'static [&'static str],
    /// Crates que sí pueden rebajarlo.
    allowed_in: &'static [&'static str],
    /// Quién puede y qué hacer en su lugar. Cierra el mensaje de error.
    instead: &'static str,
}

/// Los lints protegidos. Son las reglas de `AGENTS.md`, sección "Reglas de
/// Rust".
const PROTECTED_LINTS: [ProtectedLint; 3] = [
    ProtectedLint {
        name: "unsafe_code",
        // No pertenece a ningún grupo: ni siquiera el de todos los avisos
        // de rustc lo rebaja.
        words: &["unsafe_code"],
        allowed_in: UNSAFE_ALLOWED_IN,
        instead: "Solo pueden hacerlo tg-pty y tg-vt-ghostty",
    },
    ProtectedLint {
        name: "clippy::unwrap_used",
        // Clippy todavía acepta los dos nombres antiguos y los aplica a este
        // lint. `restriction` es su grupo: permitir el grupo entero también
        // lo silencia, y `clippy_restriction` es el nombre antiguo del grupo,
        // que clippy acepta con un aviso. Los demás grupos no lo contienen.
        words: &[
            "unwrap_used",
            "option_unwrap_used",
            "result_unwrap_used",
            "restriction",
            "clippy_restriction",
        ],
        allowed_in: &[],
        instead: "Ningún crate puede hacerlo: devuelve un `Result` y propaga el error con `?`. \
                  En los tests no hace falta, porque `clippy.toml` ya permite `unwrap` dentro \
                  de `#[test]` y de módulos `#[cfg(test)]`; en un test de integración, mete \
                  las funciones auxiliares en un módulo `#[cfg(test)]`",
    },
    ProtectedLint {
        name: "clippy::expect_used",
        // Lo mismo que con `unwrap`: dos nombres antiguos y el mismo grupo.
        words: &[
            "expect_used",
            "option_expect_used",
            "result_expect_used",
            "restriction",
            "clippy_restriction",
        ],
        allowed_in: &[],
        instead: "Ningún crate puede hacerlo: `expect` provoca el mismo pánico que `unwrap`, así \
                  que devuelve un `Result` y propaga el error con `?`. En los tests no hace \
                  falta, porque `clippy.toml` ya permite `expect` dentro de `#[test]` y de \
                  módulos `#[cfg(test)]`; en un test de integración, mete las funciones \
                  auxiliares en un módulo `#[cfg(test)]`",
    },
];

/// Niveles de lint que dejan pasar lo que el workspace prohíbe. `deny` y
/// `forbid` no están: no rebajan nada.
const LOWERING_LEVELS: [&str; 3] = ["allow", "expect", "warn"];

/// Lo que se le pide al `Cargo.toml` de cada crate, para los mensajes.
const EXPECTED: &str = "se espera una sección `[lints]` cuya única línea sea `workspace = true`";

/// Las reglas de texto sobre los `.rs` que no dependen de un lint protegido.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SourceRule {
    /// Una condición de `cfg`, de `cfg_attr` o de `cfg_select!` que nombra
    /// `clippy`.
    ClippyCondition,
    /// La instrucción de cargo que activa la condición de los tests.
    TestCondition,
    /// La instrucción de cargo que añade una condición, escrita con una
    /// barra invertida.
    EscapedBuildCfg,
    /// Una variable de entorno de clippy (ver `CLIPPY_VARIABLES`).
    ClippyVariable,
    /// Un atributo `path` hacia un archivo que esta comprobación no lee.
    UnreviewedPath,
    /// La palabra clave `unsafe` en un crate sin permiso para usarla.
    UnsafeCode,
}

impl SourceRule {
    /// Las líneas de `source` que rompen la regla. `parents` es cuántas
    /// carpetas puede subir un atributo `path` del archivo sin salir del
    /// miembro, o `None` si ninguna (ver `is_reviewed_path`).
    fn lines(self, source: &str, parents: Option<usize>) -> Vec<usize> {
        match self {
            Self::ClippyCondition => clippy_condition_lines(source),
            Self::TestCondition => test_cfg_lines(source),
            Self::EscapedBuildCfg => escaped_build_cfg_lines(source),
            Self::ClippyVariable => clippy_variable_lines(source),
            Self::UnreviewedPath => bad_path_lines(source, parents),
            Self::UnsafeCode => unsafe_code_lines(source),
        }
    }

    /// `true` si la regla vale para el crate `krate`. Todas valen para todos,
    /// menos la de `unsafe`, que no vale para los crates que tienen permiso.
    fn applies_to(self, krate: &str) -> bool {
        match self {
            Self::UnsafeCode => !UNSAFE_ALLOWED_IN.contains(&krate),
            _ => true,
        }
    }
}

const SOURCE_RULES: [SourceRule; 6] = [
    SourceRule::ClippyCondition,
    SourceRule::TestCondition,
    SourceRule::EscapedBuildCfg,
    SourceRule::ClippyVariable,
    SourceRule::UnreviewedPath,
    SourceRule::UnsafeCode,
];

/// Los crates que pueden usar `unsafe`.
const UNSAFE_ALLOWED_IN: &[&str] = &["tg-pty", "tg-vt-ghostty"];

/// Variables de entorno de clippy que ningún `.rs` puede nombrar.
///
/// Las dos primeras delatan a clippy: cargo las pone cuando compila clippy,
/// también para los scripts de build, y no cuando compila de verdad. Un
/// programa o un script de build que las mire puede hacer una cosa bajo
/// clippy y otra en la compilación real. La primera, además, lleva las
/// opciones de clippy, y la tercera, la carpeta en la que busca su
/// configuración: un script de build puede cambiar las dos al compilar su
/// crate con la instrucción `rustc-env` de cargo, y con eso rebajar un lint o
/// usar un `clippy.toml` que `clippy_config.rs` no revisa.
///
/// Se escriben partidas para que este archivo no las nombre: la regla que
/// las busca también lo lee.
const CLIPPY_VARIABLES: [&str; 3] = [
    concat!("CLIPPY", "_ARGS"),
    concat!("RUSTC_WORKSPACE", "_WRAPPER"),
    concat!("CLIPPY", "_CONF_DIR"),
];

/// Las palabras que, detrás de `unsafe`, hacen de ella la palabra clave que
/// abre código inseguro.
const UNSAFE_FOLLOWERS: [&str; 4] = ["fn", "impl", "trait", "extern"];

#[derive(Debug, PartialEq, Eq)]
enum Problem {
    /// El `Cargo.toml` raíz no prohíbe los lints protegidos como se espera.
    RootManifest {
        /// Su ruta, vista desde la raíz del workspace.
        manifest: String,
        reason: String,
    },
    /// El crate no hereda los lints del workspace.
    NotInherited {
        krate: String,
        /// Su `Cargo.toml`, visto desde la raíz del workspace.
        manifest: String,
        reason: String,
    },
    /// Un archivo del crate rebaja un lint protegido.
    LintLowered {
        krate: String,
        lint: &'static ProtectedLint,
        file: String,
        line: usize,
    },
    /// Un archivo del crate rompe una de las demás reglas de texto.
    Source {
        krate: String,
        rule: SourceRule,
        file: String,
        line: usize,
        /// Solo con `SourceRule::UnreviewedPath`: el enlace a una carpeta que
        /// hay dentro de la del crate (ver `RustFiles`), visto desde la raíz
        /// del workspace, o `None` si no hay ninguno. Con las demás reglas,
        /// siempre `None`.
        link: Option<String>,
    },
    /// La configuración de clippy permite lo que el workspace prohíbe (ver
    /// `clippy_config.rs`).
    ClippyConfig { reason: String },
    /// Un target del crate se compila desde un archivo que esta comprobación
    /// no lee.
    UnreviewedTarget {
        krate: String,
        /// El nombre del target y su clase (`lib`, `custom-build`...).
        target: String,
        kind: String,
        /// El archivo, visto desde la raíz del workspace.
        path: String,
    },
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RootManifest { manifest, reason } => write!(f, "{manifest}, {reason}"),
            Self::NotInherited {
                krate,
                manifest,
                reason,
            } => write!(
                f,
                "`{krate}` no hereda los lints del workspace: {manifest} {reason}"
            ),
            Self::LintLowered {
                krate,
                lint,
                file,
                line,
            } => write!(
                f,
                "`{krate}` rebaja el lint `{}` en {file}:{line}. {}",
                lint.name, lint.instead
            ),
            Self::Source {
                krate,
                rule: SourceRule::ClippyCondition,
                file,
                line,
                ..
            } => write!(
                f,
                "`{krate}` esconde código a clippy en {file}:{line}: una condición de `cfg`, \
                 de `cfg_attr` o de `cfg_select!` que nombra `clippy` hace que clippy revise \
                 un código y se compile otro. Escribe el mismo código para los dos casos"
            ),
            Self::Source {
                krate,
                rule: SourceRule::TestCondition,
                file,
                line,
                ..
            } => write!(
                f,
                "`{krate}` activa la condición de los tests fuera de ellos en {file}:{line}: con \
                 la instrucción `{BUILD_CFG}` de cargo y el valor `test`, el código de los \
                 tests entra en la biblioteca, y ahí clippy permite `unwrap` y `expect`. \
                 Quítala"
            ),
            Self::Source {
                krate,
                rule: SourceRule::EscapedBuildCfg,
                file,
                line,
                ..
            } => write!(
                f,
                "`{krate}` escribe la instrucción `{BUILD_CFG}` de cargo con una barra invertida \
                 en {file}:{line}: un escape puede escribir el valor `test` sin que esta \
                 comprobación lo lea. Escribe el valor sin escapes; solo se admiten las comillas \
                 escapadas, y si el valor lleva comillas también puedes usar una cadena en \
                 bruto, r#\"...\"#. Si es texto de un comentario, como una ruta de Windows, \
                 lleva la barra invertida a otra línea o escribe la ruta con `/`"
            ),
            Self::Source {
                krate,
                rule: SourceRule::ClippyVariable,
                file,
                line,
                ..
            } => {
                let names: Vec<String> = CLIPPY_VARIABLES
                    .iter()
                    .map(|name| format!("`{name}`"))
                    .collect();
                write!(
                    f,
                    "`{krate}` nombra en {file}:{line} una variable de entorno de clippy ({}): con \
                     ella, un programa o un script de build puede hacer una cosa bajo clippy y \
                     otra al compilar de verdad, o cambiar las opciones de clippy o la carpeta de \
                     su configuración. Quítala",
                    names.join(", ")
                )
            }
            Self::Source {
                krate,
                rule: SourceRule::UnsafeCode,
                file,
                line,
                ..
            } => write!(
                f,
                "`{krate}` usa `unsafe` en {file}:{line}, y solo pueden hacerlo tg-pty y \
                 tg-vt-ghostty. Si está dentro de una macro, el lint `unsafe_code` no lo ve en \
                 el crate que la usa, pero sigue prohibido: llévalo a uno de esos dos crates. \
                 Si es texto de un comentario o de una cadena, escribe la palabra entre comillas \
                 invertidas: esta regla solo la denuncia seguida de `{{`, `(`, `$`, `fn`, \
                 `impl`, `trait` o `extern`"
            ),
            Self::Source {
                krate,
                rule: SourceRule::UnreviewedPath,
                file,
                line,
                link,
            } => {
                let climbing = match link {
                    Some(link) => format!(
                        "No puede subir con `..`, porque en `{link}` hay un enlace simbólico o \
                         una unión a una carpeta (o roto): a través de él, `..` puede salir de la \
                         carpeta del crate"
                    ),
                    None => "Puede subir con `..` mientras no salga de la carpeta del crate, \
                             salvo si dentro de esa carpeta hay un enlace simbólico o una unión \
                             a una carpeta (o roto): con él no se admite ningún `..`"
                        .to_owned(),
                };
                write!(
                    f,
                    "`{krate}` trae un módulo de un archivo que esta comprobación no lee en \
                     {file}:{line}: el valor de un atributo `path` tiene que llevar a un `.rs` de \
                     la carpeta del crate, escrito como ruta relativa a la carpeta del archivo \
                     que lo declara, con `/`, sin barras invertidas, `:` ni `~` y sin empezar por \
                     `/`. Ningún nombre de la ruta, salvo `.` y `..`, puede llevar `..` dentro ni \
                     estar hecho solo de puntos y espacios, que Windows puede leer como `..`. \
                     {climbing}. Dentro de un módulo en línea (`mod x {{ ... }}`), rustc cuenta \
                     la ruta desde una carpeta más abajo, o más, y esta comprobación no: declara \
                     ese `mod` con `path` fuera del módulo en línea, o no subas con `..`. Si el \
                     archivo está fuera de la carpeta del crate, muévelo dentro"
                )
            }
            Self::ClippyConfig { reason } => write!(f, "{reason}"),
            Self::UnreviewedTarget {
                krate,
                target,
                kind,
                path,
            } => write!(
                f,
                "`{krate}` compila su target `{target}` ({kind}) desde {path}, un archivo que \
                 esta comprobación no lee. En el `Cargo.toml` del crate, la ruta de cada target \
                 (`[lib] path`, `build`, `[[bin]] path`...) tiene que llevar a un `.rs` de la \
                 carpeta del crate, sin `..`"
            ),
        }
    }
}

/// Comprueba los lints del workspace de `manifest_path` e imprime el
/// resultado. Devuelve `Err` con la lista de problemas si hay alguno.
pub fn run(cargo: &OsStr, manifest_path: &Path) -> Result<(), String> {
    let metadata = metadata::load(cargo, manifest_path)?;
    let (crates, problems) = check(&metadata)?;
    if problems.is_empty() {
        let names: Vec<String> = PROTECTED_LINTS
            .iter()
            .map(|lint| format!("`{}`", lint.name))
            .collect();
        println!(
            "lints: el Cargo.toml raíz prohíbe {}, y la configuración de clippy no los rebaja; \
             {crates} crate(s) heredan los lints del workspace, y ninguno los rebaja donde no \
             puede ni esconde código a clippy",
            names.join(", ")
        );
        return Ok(());
    }
    let mut message = format!(
        "la comprobación de lints encontró {} problema(s):",
        problems.len()
    );
    for problem in &problems {
        message.push_str("\n  - ");
        message.push_str(&problem.to_string());
    }
    Err(message)
}

/// Revisa el `Cargo.toml` raíz, la configuración de clippy y cada miembro del
/// workspace. Devuelve cuántos miembros son y qué problemas hay: primero los
/// del `Cargo.toml` raíz, después los de la configuración de clippy y por
/// último los de los miembros, ordenados por crate y por archivo.
fn check(metadata: &Metadata) -> Result<(usize, Vec<Problem>), String> {
    let mut problems = Vec::new();
    let root_manifest = metadata.workspace_root.join("Cargo.toml");
    for reason in root_manifest_problems(&read(&root_manifest)?) {
        problems.push(Problem::RootManifest {
            manifest: metadata.relative(&root_manifest),
            reason,
        });
    }

    for reason in clippy_config::problems(metadata)? {
        problems.push(Problem::ClippyConfig { reason });
    }

    let members = metadata.members()?;
    for package in &members {
        if let Some(reason) = lints_table_problem(&read(&package.manifest_path)?) {
            problems.push(Problem::NotInherited {
                krate: package.name.clone(),
                manifest: metadata.relative(&package.manifest_path),
                reason,
            });
        }

        let guarded: Vec<&'static ProtectedLint> = PROTECTED_LINTS
            .iter()
            .filter(|lint| !lint.allowed_in.contains(&package.name.as_str()))
            .collect();
        let folder = package
            .manifest_path
            .parent()
            .ok_or_else(|| format!("{} no está en una carpeta", package.manifest_path.display()))?;
        for target in &package.targets {
            if !is_reviewed_target(folder, &target.src_path) {
                problems.push(Problem::UnreviewedTarget {
                    krate: package.name.clone(),
                    target: target.name.clone(),
                    kind: target.kind.join(", "),
                    path: metadata.relative(&target.src_path),
                });
            }
        }
        let sources = rust_files(folder)?;
        let link = sources
            .folder_link
            .as_deref()
            .map(|link| metadata.relative(link));
        for file in &sources.files {
            let source = read(file)?;
            for lint in &guarded {
                for line in lines_lowering(&source, lint.words) {
                    problems.push(Problem::LintLowered {
                        krate: package.name.clone(),
                        lint,
                        file: metadata.relative(file),
                        line,
                    });
                }
            }
            // Con un enlace a una carpeta dentro de la del miembro, un `path`
            // no puede subir con `..` (ver `is_reviewed_path`).
            let parents = if link.is_some() {
                None
            } else {
                levels_below(folder, file)
            };
            for rule in SOURCE_RULES {
                if !rule.applies_to(&package.name) {
                    continue;
                }
                for line in rule.lines(&source, parents) {
                    problems.push(Problem::Source {
                        krate: package.name.clone(),
                        rule,
                        file: metadata.relative(file),
                        line,
                        link: if rule == SourceRule::UnreviewedPath {
                            link.clone()
                        } else {
                            None
                        },
                    });
                }
            }
        }
    }
    Ok((members.len(), problems))
}

/// Lee un archivo de texto. Los bytes que no sean UTF-8 se sustituyen en vez
/// de dar error: lo que se busca es ASCII y no se pierde.
pub(crate) fn read(path: &Path) -> Result<String, String> {
    let bytes =
        fs::read(path).map_err(|error| format!("no se pudo leer {}: {error}", path.display()))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Los archivos `.rs` de la carpeta de un miembro.
pub(crate) struct RustFiles {
    /// Todos los `.rs` bajo la carpeta, en cualquier subcarpeta y en orden
    /// alfabético: `src/`, `tests/`, `benches/`, `examples/` y `build.rs`.
    pub(crate) files: Vec<PathBuf>,
    /// El primer enlace simbólico o unión de Windows a una carpeta que hay
    /// dentro de la carpeta, en orden alfabético, o `None` si no hay ninguno
    /// (ver `is_reviewed_path`). Un enlace a un archivo no cuenta: a través
    /// de él no se puede subir con `..`. Uno roto sí, porque su destino puede
    /// ser una carpeta que aparezca antes de que se compile el crate.
    folder_link: Option<PathBuf>,
}

/// Los archivos `.rs` bajo `folder`, y el primer enlace a una carpeta que
/// hay entre ellos.
pub(crate) fn rust_files(folder: &Path) -> Result<RustFiles, String> {
    let mut files = Vec::new();
    let mut folder_link: Option<PathBuf> = None;
    let mut pending = vec![folder.to_path_buf()];
    while let Some(current) = pending.pop() {
        let unreadable =
            |error| format!("no se pudo leer la carpeta {}: {error}", current.display());
        for entry in fs::read_dir(&current).map_err(unreadable)? {
            let entry = entry.map_err(unreadable)?;
            let path = entry.path();
            // `file_type` no sigue los enlaces: dice si la entrada es uno.
            // `is_file` sí los sigue: dice si lleva a un archivo, y es
            // `false` si el enlace está roto.
            if entry.file_type().map_err(unreadable)?.is_symlink()
                && !path.is_file()
                && folder_link.as_ref().is_none_or(|first| path < *first)
            {
                folder_link = Some(path.clone());
            }
            // `is_dir` también los sigue: una carpeta enlazada también se
            // revisa.
            if path.is_dir() {
                pending.push(path);
            } else if path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("rs"))
            {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(RustFiles { files, folder_link })
}

/// Cuántas carpetas hay entre `folder`, la de un miembro, y la del archivo
/// `file`, que está dentro: cuántas puede subir con `..` un atributo `path`
/// de ese archivo sin salir del miembro. `None` si no se puede saber.
fn levels_below(folder: &Path, file: &Path) -> Option<usize> {
    let relative = file.parent()?.strip_prefix(folder).ok()?;
    relative
        .components()
        .map(|component| matches!(component, Component::Normal(_)).then_some(1))
        .sum()
}

/// Por qué el texto de un `Cargo.toml` no hereda los lints del workspace, o
/// `None` si los hereda.
///
/// No es un lector de TOML completo. Lee línea a línea, y eso solo es fiable
/// porque antes descarta lo único que puede hacer que una línea no sea lo que
/// parece: las cadenas de varias líneas. Sin ellas, y sabiendo que cargo ya
/// aceptó el archivo, una línea `[lints]` siempre abre la sección de lints.
fn lints_table_problem(manifest: &str) -> Option<String> {
    if manifest.contains("\"\"\"") || manifest.contains("'''") {
        return Some(format!(
            "usa cadenas de varias líneas (comillas triples), que esta comprobación \
             no sabe leer; escríbelas en una línea. Además, {EXPECTED}"
        ));
    }

    let mut in_lints = false;
    let mut sections = 0;
    let mut inherits = 0;
    for line in manifest.lines() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            in_lints = line == "[lints]";
            if in_lints {
                sections += 1;
            } else if opens_own_lints(line) {
                return Some(format!(
                    "define lints propios en `{line}`, que sustituyen o contradicen \
                     a los del workspace; {EXPECTED}"
                ));
            }
        } else if in_lints {
            if is_workspace_true(line) {
                inherits += 1;
            } else {
                return Some(format!(
                    "tiene `{line}` dentro de la sección `[lints]`; {EXPECTED}"
                ));
            }
        }
    }

    match (sections, inherits) {
        (1, 1) => None,
        (0, _) => Some(format!("no tiene sección `[lints]`; {EXPECTED}")),
        (1, 0) => Some(format!("tiene la sección `[lints]` vacía; {EXPECTED}")),
        _ => Some(format!(
            "repite la sección `[lints]` o su línea; {EXPECTED}"
        )),
    }
}

/// `true` si la cabecera abre una tabla dentro de `lints`, como
/// `[lints.rust]`, se escriba con los espacios y comillas que se escriba.
fn opens_own_lints(header: &str) -> bool {
    let compact: String = header
        .chars()
        .filter(|character| !character.is_whitespace() && !matches!(character, '"' | '\''))
        .collect();
    compact.starts_with("[lints.") || compact.starts_with("[[lints")
}

fn is_workspace_true(line: &str) -> bool {
    line.split_once('=')
        .is_some_and(|(key, value)| key.trim() == "workspace" && value.trim() == "true")
}

/// Líneas (la primera es la 1) con un atributo que rebaja un lint: una
/// palabra de `LOWERING_LEVELS` seguida de un paréntesis que contiene alguna
/// de `protected`, las palabras que nombran al lint.
fn lines_lowering(source: &str, protected: &[&str]) -> Vec<usize> {
    let mut lines = Vec::new();
    for (start, word) in words(source) {
        if !LOWERING_LEVELS.contains(&word) {
            continue;
        }
        let Some(list) = parenthesized(&source[start + word.len()..]) else {
            continue;
        };
        if words(list).any(|(_, inner)| protected.contains(&inner)) {
            lines.push(line_at(source, start));
        }
    }
    lines.dedup();
    lines
}

/// Líneas con una condición de `cfg`, de `cfg_attr` o de `cfg_select!` que
/// nombra `clippy`. En `cfg_attr`, la condición es lo que va antes de la
/// primera coma de su lista; lo demás son los atributos que aplica. En
/// `cfg_select!`, las condiciones son lo que va delante de cada `=>` (ver
/// `select_names_clippy`).
fn clippy_condition_lines(source: &str) -> Vec<usize> {
    let names_clippy = |condition: &str| words(condition).any(|(_, inner)| inner == "clippy");
    let mut lines = Vec::new();
    for (start, word) in words(source) {
        let after = &source[start + word.len()..];
        let found = match word {
            "cfg" => parenthesized(after).is_some_and(names_clippy),
            "cfg_attr" => parenthesized(after)
                .map(|list| &list[..list_end(list, true).unwrap_or(list.len())])
                .is_some_and(names_clippy),
            "cfg_select" => macro_body(after).is_some_and(select_names_clippy),
            _ => false,
        };
        if found {
            lines.push(line_at(source, start));
        }
    }
    lines.dedup();
    lines
}

/// Si `text` empieza por `!` y un delimitador, con espacios o comentarios en
/// medio, como detrás del nombre de una macro, lo que hay dentro, hasta el
/// delimitador que lo cierra. Si no se cierra, todo el resto.
pub(crate) fn macro_body(text: &str) -> Option<&str> {
    let body = skip_trivia(skip_trivia(text).strip_prefix('!')?);
    let (open, close) = match body.chars().next()? {
        '(' => ('(', ')'),
        '[' => ('[', ']'),
        '{' => ('{', '}'),
        _ => return None,
    };
    let body = &body[open.len_utf8()..];
    Some(&body[..group_end(body, open, close, false).unwrap_or(body.len())])
}

/// `true` si alguna de las condiciones del cuerpo de un `cfg_select!` nombra
/// `clippy`.
///
/// Cada rama es una condición, `=>` y su código: entre llaves, o una
/// expresión seguida de una coma. Se leen las palabras de todo lo que queda
/// fuera de las llaves del primer nivel, que es el código de las ramas, y
/// fuera de los comentarios, las cadenas y los caracteres, que rustc no lee
/// como condición. Así, un `#[allow(clippy::...)]` o un comentario que hable
/// de clippy dentro de una rama no cuentan. `clippy` seguido de `::` tampoco:
/// es la ruta de un lint, no una condición.
fn select_names_clippy(body: &str) -> bool {
    let mut braces = 0_usize;
    let mut position = 0;
    while let Some(character) = body[position..].chars().next() {
        if let Some(after) = skip_non_code(body, position) {
            position = body.len() - after.len();
            continue;
        }
        if is_word_character(character) {
            let length = body[position..]
                .find(|next| !is_word_character(next))
                .unwrap_or(body.len() - position);
            let after = &body[position + length..];
            if braces == 0
                && &body[position..position + length] == "clippy"
                && !skip_trivia(after).starts_with("::")
            {
                return true;
            }
            position += length;
            continue;
        }
        match character {
            '{' => braces += 1,
            '}' => braces = braces.saturating_sub(1),
            _ => {}
        }
        position += character.len_utf8();
    }
    false
}

/// La instrucción de cargo que, desde un script de build, añade una
/// condición al compilar el crate.
const BUILD_CFG: &str = "rustc-cfg";

/// Líneas en las que la instrucción `BUILD_CFG` va seguida de la palabra
/// `test` en la misma línea: con ella, la biblioteca se compila con la
/// condición de los tests. La forma `r#` del nombre cuenta: rustc la entiende
/// igual. La palabra de otra línea no cuenta, como la de un `#[test]` que va
/// detrás de una cadena que acaba en la instrucción.
fn test_cfg_lines(source: &str) -> Vec<usize> {
    let mut lines = Vec::new();
    for (start, _) in source.match_indices(BUILD_CFG) {
        let value = source[start + BUILD_CFG.len()..].trim_start_matches(|character: char| {
            character != '\n' && !is_word_character(character)
        });
        let value = value.strip_prefix("r#").unwrap_or(value);
        if words(value)
            .next()
            .is_some_and(|(position, word)| position == 0 && word == "test")
        {
            lines.push(line_at(source, start));
        }
    }
    lines.dedup();
    lines
}

/// Líneas en las que la instrucción `BUILD_CFG` lleva una barra invertida
/// entre su nombre y el final de su cadena, en la misma línea. Un escape
/// escribe el valor `test` sin que `test_cfg_lines` lo lea (`t\x65st`), y una
/// barra al final de la línea parte la cadena. Solo se admiten el `\n` con el
/// que un `print!` cierra la línea, justo antes de las comillas, y las
/// comillas escapadas, que solo escriben unas comillas: con ellas se escribe
/// la forma `CLAVE="VALOR"` de la instrucción. Por eso la cadena acaba en las
/// primeras comillas que no van detrás de una barra invertida.
fn escaped_build_cfg_lines(source: &str) -> Vec<usize> {
    let mut lines = Vec::new();
    for (start, _) in source.match_indices(BUILD_CFG) {
        let rest = &source[start + BUILD_CFG.len()..];
        let end = rest
            .char_indices()
            .find(|&(position, character)| {
                character == '\n' || (character == '"' && !rest[..position].ends_with('\\'))
            })
            .map_or(rest.len(), |(position, _)| position);
        let value = &rest[..end];
        let value = if rest[end..].starts_with('"') {
            value.strip_suffix("\\n").unwrap_or(value)
        } else {
            value
        };
        if value.replace("\\\"", "").contains('\\') {
            lines.push(line_at(source, start));
        }
    }
    lines.dedup();
    lines
}

/// Líneas que nombran una de `CLIPPY_VARIABLES`, como palabra entera.
fn clippy_variable_lines(source: &str) -> Vec<usize> {
    let mut lines: Vec<usize> = words(source)
        .filter(|(_, word)| CLIPPY_VARIABLES.contains(word))
        .map(|(start, _)| line_at(source, start))
        .collect();
    lines.dedup();
    lines
}

/// Líneas con la palabra `unsafe` usada como palabra clave: seguida, tras
/// espacios o comentarios, de una llave, de un paréntesis (un atributo
/// inseguro, como `no_mangle` desde la edición 2024), de `$` (un fragmento de
/// una macro) o de una de `UNSAFE_FOLLOWERS`. Con cualquier otra cosa detrás
/// es texto, como en un comentario que diga que el crate no la usa.
/// `r#unsafe` es un identificador, no la palabra clave.
///
/// El lint `unsafe_code` ya avisa del código inseguro escrito en un crate.
/// Esta regla es para el que sale de una macro (`macro_rules!` exportado o
/// proc-macro): el lint no avisa ni en el crate que la define, porque allí no
/// se expande, ni en el que la usa, porque rustc lo calla en las macros de
/// otro crate.
fn unsafe_code_lines(source: &str) -> Vec<usize> {
    let mut lines = Vec::new();
    for (start, word) in words(source) {
        if word != "unsafe" || source[..start].ends_with("r#") {
            continue;
        }
        let next = skip_trivia(&source[start + word.len()..]);
        let keyword = next.starts_with(['{', '(', '$'])
            || words(next).next().is_some_and(|(position, following)| {
                position == 0 && UNSAFE_FOLLOWERS.contains(&following)
            });
        if keyword {
            lines.push(line_at(source, start));
        }
    }
    lines.dedup();
    lines
}

/// `true` si el target que empieza en `source` se compila desde un archivo
/// que esta comprobación lee: un `.rs` dentro de `folder`, la carpeta del
/// crate, sin `..` en la ruta. Cargo da `source` sin normalizar, así que un
/// `..` podría salir de la carpeta aunque la ruta empiece por ella.
fn is_reviewed_target(folder: &Path, source: &Path) -> bool {
    source
        .extension()
        .is_some_and(|extension| extension == "rs")
        && source.starts_with(folder)
        && !source
            .components()
            .any(|component| component == Component::ParentDir)
}

/// Líneas con un atributo `path` cuyo valor no lleva a un archivo que esta
/// comprobación lea (ver `is_reviewed_path`, que explica `parents`).
///
/// Un `path` cuenta como atributo en dos sitios: justo detrás de `#[` o de
/// `#![`, y como elemento de primer nivel de la lista de un `cfg_attr`,
/// detrás de su primera coma, que separa la condición de los atributos. Un
/// `cfg_attr` dentro de otro también cuenta, porque se busca cada uno. Entre
/// las piezas puede haber espacios o comentarios. Fuera de esos dos sitios,
/// `path = "..."` es otra cosa: un argumento con nombre de `format!`, un
/// campo de `tracing` o una tabla de TOML dentro de una cadena.
fn bad_path_lines(source: &str, parents: Option<usize>) -> Vec<usize> {
    let mut found = Vec::new();
    // Justo detrás de `#[` o de `#![`.
    for (position, _) in source.match_indices('#') {
        let rest = skip_trivia(&source[position + 1..]);
        let rest = rest.strip_prefix('!').map_or(rest, skip_trivia);
        if let Some(inside) = rest.strip_prefix('[') {
            found.extend(
                path_value(inside).map(|(start, path)| (source.len() - inside.len() + start, path)),
            );
        }
    }
    // Detrás de la condición de un `cfg_attr`, en cada elemento de su lista.
    for (start, word) in words(source) {
        if word != "cfg_attr" {
            continue;
        }
        let Some(list) = skip_trivia(&source[start + word.len()..]).strip_prefix('(') else {
            continue;
        };
        let offset = source.len() - list.len();
        let mut element = 0;
        // Cada vuelta salta la coma que cierra un elemento: la primera, la
        // de la condición.
        while let Some(end) =
            list_end(&list[element..], true).filter(|end| list[element + end..].starts_with(','))
        {
            element += end + 1;
            found.extend(
                path_value(&list[element..]).map(|(start, path)| (offset + element + start, path)),
            );
        }
    }

    let mut lines: Vec<usize> = found
        .into_iter()
        .filter(|(_, path)| !is_reviewed_path(path, parents))
        .map(|(start, _)| line_at(source, start))
        .collect();
    lines.sort_unstable();
    lines.dedup();
    lines
}

/// Si `text` empieza, tras espacios o comentarios, por `path = "..."`, la
/// posición de `path` en `text` y el valor de la cadena tal como está
/// escrito. Rustc no admite otro valor: ni una macro, ni una cadena de bytes.
/// La forma `r#path` cuenta: rustc la entiende igual.
fn path_value(text: &str) -> Option<(usize, &str)> {
    let name = skip_trivia(text);
    let start = text.len() - name.len();
    let name = name.strip_prefix("r#").unwrap_or(name);
    let after = name.strip_prefix("path")?;
    if after.starts_with(is_word_character) {
        return None;
    }
    let value = skip_trivia(after).strip_prefix('=')?;
    // `==` compara y `=>` abre una rama de `match`.
    if value.starts_with(['=', '>']) {
        return None;
    }
    string_literal(skip_trivia(value)).map(|(path, _)| (start, path))
}

/// `true` si el valor de un atributo `path`, tal como está escrito, lleva a
/// un `.rs` de la carpeta del crate. `parents` es cuántas carpetas hay entre
/// la del crate y la del archivo que declara el módulo, o `None` si dentro de
/// la del crate hay un enlace a una carpeta (ver `RustFiles`).
///
/// El valor tiene que acabar en `.rs`, con algo delante en el nombre del
/// archivo: `rust_files` no lee uno que se llame solo `.rs`, porque para
/// `Path` no tiene extensión. No puede llevar barras invertidas, que pueden
/// ser un escape que esconda `..`, ni `:`, que puede ser una unidad de
/// Windows, ni `~`, con el que Windows puede abrir un archivo por su nombre
/// corto (8.3), que puede venir de un nombre con otra extensión. Tampoco
/// puede empezar por `/`. Se recorre desde la carpeta del archivo, que es
/// desde donde rustc lo cuenta: cada `..` sube una carpeta, y ninguno puede
/// salir de la del crate, aunque la ruta vuelva a entrar después. Un nombre
/// hecho solo de puntos y espacios, salvo `.` y `..`, se rechaza, porque
/// Windows quita los puntos y los espacios del final de cada nombre y puede
/// leerlo como `..`; y, ante la duda, también uno con `..` dentro.
///
/// Dentro de un módulo en línea, rustc cuenta la ruta desde más abajo: la
/// carpeta del archivo más una por cada módulo en línea y, si el archivo no
/// es la raíz de un crate (como `lib.rs` o `build.rs`) ni un `mod.rs`, otra
/// con el nombre de su módulo. Lo
/// que no sale contado desde la del archivo tampoco sale contado desde ahí,
/// pero al revés no: esta comprobación rechaza un `..` que, contado desde
/// ahí, no saldría. El mensaje del error lo explica.
///
/// Con un enlace simbólico (o una unión de Windows) a una carpeta dentro de
/// la del crate, no se admite ningún `..`: a través del enlace, `..` sube a
/// la carpeta que contiene su destino, no a la que contiene el enlace, y
/// puede salir del crate aunque la ruta escrita no salga. Un enlace a un
/// archivo no cambia nada: no se puede subir a través de él.
fn is_reviewed_path(path: &str, parents: Option<usize>) -> bool {
    if !path.ends_with(".rs")
        || Path::new(path).extension() != Some(OsStr::new("rs"))
        || path.contains(['\\', ':', '~'])
        || path.starts_with('/')
    {
        return false;
    }
    let mut depth = parents;
    for name in path.split('/') {
        match name {
            "" | "." => {}
            ".." => match depth.and_then(|depth| depth.checked_sub(1)) {
                Some(up) => depth = Some(up),
                None => return false,
            },
            _ if name.contains("..")
                || name
                    .chars()
                    .all(|character| character == '.' || character.is_whitespace()) =>
            {
                return false;
            }
            _ => depth = depth.map(|depth| depth + 1),
        }
    }
    true
}

/// La línea (la primera es la 1) en la que está la posición `position`.
pub(crate) fn line_at(text: &str, position: usize) -> usize {
    text[..position].matches('\n').count() + 1
}

/// Las palabras de `text`, cada una con la posición en la que empieza. Una
/// palabra es una racha de letras ASCII, dígitos y `_`.
pub(crate) fn words(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut rest = 0;
    std::iter::from_fn(move || {
        let start = rest + text[rest..].find(is_word_character)?;
        let length = text[start..]
            .find(|character| !is_word_character(character))
            .unwrap_or(text.len() - start);
        rest = start + length;
        Some((start, &text[start..rest]))
    })
}

fn is_word_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '_'
}

/// Si `text` empieza por un paréntesis (tras espacios, saltos de línea o
/// comentarios), devuelve lo que hay dentro, hasta el paréntesis que lo
/// cierra. Si no se cierra, devuelve todo el resto: es preferible mirar de
/// más.
pub(crate) fn parenthesized(text: &str) -> Option<&str> {
    let list = skip_trivia(text).strip_prefix('(')?;
    Some(&list[..list_end(list, false).unwrap_or(list.len())])
}

/// Recorre la lista que empieza en `list`, justo después de su `(`, y
/// devuelve la posición del `)` que la cierra o, con `stop_at_comma`, la de
/// la primera coma de su nivel si llega antes. `None` si la lista no se
/// cierra.
fn list_end(list: &str, stop_at_comma: bool) -> Option<usize> {
    group_end(list, '(', ')', stop_at_comma)
}

/// Como `list_end`, para un grupo abierto con `open` y cerrado con `close`.
/// Solo cuenta esos dos delimitadores: en un código que compila, los demás
/// van emparejados dentro. Se salta los comentarios, las cadenas y los
/// caracteres (ver `skip_non_code`), para que un delimitador o una coma
/// escritos dentro no cuenten.
pub(crate) fn group_end(text: &str, open: char, close: char, stop_at_comma: bool) -> Option<usize> {
    let mut depth = 0_usize;
    let mut position = 0;
    while let Some(character) = text[position..].chars().next() {
        if let Some(after) = skip_non_code(text, position) {
            position = text.len() - after.len();
            continue;
        }
        if character == open {
            depth += 1;
        } else if character == close {
            if depth == 0 {
                return Some(position);
            }
            depth -= 1;
        } else if character == ',' && stop_at_comma && depth == 0 {
            return Some(position);
        }
        position += character.len_utf8();
    }
    None
}

/// Si en la posición `position` de `text` empieza un comentario, una cadena
/// o un literal de carácter, lo que lo sigue. Unas comillas o un apóstrofo
/// detrás de una barra invertida no abren nada: son un escape dentro de otra
/// cadena, como en los ejemplos de los tests escritos dentro de una.
pub(crate) fn skip_non_code(text: &str, position: usize) -> Option<&str> {
    let rest = &text[position..];
    if rest.starts_with("//") || rest.starts_with("/*") {
        Some(skip_trivia(rest))
    } else if text[..position].ends_with('\\') {
        None
    } else {
        char_literal(rest).or_else(|| string_literal(rest).map(|(_, after)| after))
    }
}

/// Si `text` empieza por un literal de carácter (`'a'`, `'"'`, `'\''`,
/// `'\x7f'`, `'\u{1F600}'`), lo que lo sigue. Un apóstrofo que no se cierra
/// así es el de un lifetime (`'a`) o el de una etiqueta, y no se salta nada.
fn char_literal(text: &str) -> Option<&str> {
    let body = text.strip_prefix('\'')?;
    let mut characters = body.char_indices();
    let (_, first) = characters.next()?;
    let end = if first == '\\' {
        let (position, escape) = characters.next()?;
        match escape {
            // `\u{...}`: hasta la llave que lo cierra, a pocos caracteres.
            'u' => {
                body[position..]
                    .char_indices()
                    .take(10)
                    .find(|(_, character)| *character == '}')?
                    .0
                    + position
                    + 1
            }
            // `\x7f`: la `x` y dos cifras.
            'x' => position + 3,
            _ => position + escape.len_utf8(),
        }
    } else {
        first.len_utf8()
    };
    body.get(end..)?.strip_prefix('\'')
}

/// `text` sin los espacios ni los comentarios del principio. Rustc trata un
/// comentario como un espacio, también entre las piezas de un atributo. Un
/// comentario de bloque sin cerrar se lleva todo el resto.
pub(crate) fn skip_trivia(text: &str) -> &str {
    let mut rest = text;
    loop {
        rest = rest.trim_start_matches(is_rust_whitespace);
        if let Some(comment) = rest.strip_prefix("//") {
            rest = comment.find('\n').map_or("", |end| &comment[end..]);
        } else if rest.starts_with("/*") {
            rest = after_block_comment(rest);
        } else {
            return rest;
        }
    }
}

/// Los espacios de Unicode y las dos marcas de dirección de escritura
/// (U+200E y U+200F), que rustc también trata como espacios.
fn is_rust_whitespace(character: char) -> bool {
    character.is_whitespace() || matches!(character, '\u{200E}' | '\u{200F}')
}

/// Lo que sigue al comentario de bloque con el que empieza `text`, contando
/// los anidados. Vacío si no se cierra.
fn after_block_comment(text: &str) -> &str {
    let mut depth = 0_usize;
    let mut rest = text;
    loop {
        let Some(close) = rest.find("*/") else {
            return "";
        };
        match rest.find("/*") {
            Some(open) if open < close => {
                depth += 1;
                rest = &rest[open + 2..];
            }
            _ => {
                depth = depth.saturating_sub(1);
                rest = &rest[close + 2..];
                if depth == 0 {
                    return rest;
                }
            }
        }
    }
}

/// Si `text` empieza por una cadena de Rust, normal (`"..."`) o en bruto
/// (`r"..."`, `r#"..."#`), devuelve su contenido tal como está escrito, sin
/// interpretar los escapes, y lo que la sigue. Una cadena sin cerrar llega
/// hasta el final.
fn string_literal(text: &str) -> Option<(&str, &str)> {
    if let Some(body) = text.strip_prefix('"') {
        let mut escaped = false;
        for (position, character) in body.char_indices() {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                return Some((&body[..position], &body[position + 1..]));
            }
        }
        return Some((body, ""));
    }
    let raw = text.strip_prefix('r')?;
    let after_hashes = raw.trim_start_matches('#');
    let body = after_hashes.strip_prefix('"')?;
    let closing = format!("\"{}", "#".repeat(raw.len() - after_hashes.len()));
    Some(match body.find(&closing) {
        Some(end) => (&body[..end], &body[end + closing.len()..]),
        None => (body, ""),
    })
}

/// Los problemas del texto del `Cargo.toml` raíz con los lints protegidos,
/// en el orden del archivo.
///
/// Como con los manifiestos de los crates, se lee línea a línea y por eso se
/// rechazan las cadenas de varias líneas. También las barras invertidas: en
/// una cadena con comillas dobles, un escape como `\u0069` escribe una `i`, y
/// un nombre escrito con escapes no se leería.
fn root_manifest_problems(manifest: &str) -> Vec<String> {
    if manifest.contains("\"\"\"") || manifest.contains("'''") {
        return vec![
            "usa cadenas de varias líneas (comillas triples), que esta comprobación no sabe \
             leer; escríbelas en una línea"
                .to_owned(),
        ];
    }

    let expected: Vec<(String, String)> = PROTECTED_LINTS.iter().map(denying_line).collect();
    let mut found = vec![false; expected.len()];
    let mut problems = Vec::new();
    let mut table = "";
    for (index, raw) in manifest.lines().enumerate() {
        let line = without_comment(raw).trim();
        let number = index + 1;
        if line.is_empty() {
            continue;
        }
        if line.contains('\\') {
            problems.push(format!(
                "línea {number}: `{line}` tiene una barra invertida fuera de un comentario. \
                 El `Cargo.toml` raíz no admite escapes: con ellos se puede escribir el nombre \
                 de un lint sin que se lea"
            ));
            continue;
        }
        if line.starts_with('[') {
            table = line;
        } else if let Some(position) = expected
            .iter()
            .position(|(lint_table, lint_line)| lint_table == table && lint_line == line)
        {
            found[position] = true;
            continue;
        }
        // Rustc cambia los guiones de un nombre de lint por guiones bajos.
        let normalized = line.replace('-', "_");
        let named = words(&normalized)
            .find(|(_, word)| PROTECTED_LINTS.iter().any(|lint| lint.words.contains(word)));
        if let Some((_, word)) = named {
            problems.push(format!(
                "línea {number}: `{line}` nombra `{word}`, que alcanza a un lint protegido. \
                 Fuera de los comentarios, el `Cargo.toml` raíz solo puede nombrarlo en la \
                 línea `nombre = \"deny\"` de su tabla: un grupo, un nombre antiguo o el mismo \
                 lint con otro nivel o más prioridad anularían ese `deny`"
            ));
        }
    }

    for (((table, line), found), lint) in expected.iter().zip(found).zip(&PROTECTED_LINTS) {
        if !found {
            problems.push(format!(
                "falta la línea `{line}` en la tabla `{table}`: sin ella, el lint `{}` no se \
                 aplica",
                lint.name
            ));
        }
    }
    problems
}

/// La tabla del `Cargo.toml` raíz y la línea que prohíben `lint`.
fn denying_line(lint: &ProtectedLint) -> (String, String) {
    let (tool, name) = lint.name.split_once("::").unwrap_or(("rust", lint.name));
    (
        format!("[workspace.lints.{tool}]"),
        format!("{name} = \"deny\""),
    )
}

/// La línea de TOML sin su comentario, que empieza en el primer `#` que no
/// esté dentro de una cadena.
fn without_comment(line: &str) -> &str {
    let mut quote = None;
    for (position, character) in line.char_indices() {
        match quote {
            None if character == '#' => return &line[..position],
            None if matches!(character, '"' | '\'') => quote = Some(character),
            Some(open) if character == open => quote = None,
            _ => {}
        }
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{TempWorkspace, cargo, link_folder};

    /// Sustituye `LINT` por el nombre del lint protegido, y las demás
    /// marcas en mayúsculas por lo que representan.
    ///
    /// Los ejemplos de estos tests no llevan el atributo escrito tal cual
    /// porque este archivo también pasa por la comprobación: se denunciaría
    /// a sí mismo. Lo mismo vale para las otras reglas de texto.
    ///
    /// `GHOSTTY` está por la comprobación de dueños (`owners.rs`), que también
    /// lee este archivo: fuera de tg-vt-ghostty denuncia las palabras que
    /// empiezan por ese nombre en minúsculas seguido de un guion bajo.
    fn with_lint(text: &str) -> String {
        text.replace("LINT", "unsafe_code")
            .replace("GHOSTTY", "ghostty")
            .replace("UNWRAP", "unwrap_used")
            .replace("EXPECT", "expect_used")
            .replace("GRUPO", "restriction")
            .replace("CLIPPY", "clippy")
            .replace("RUSTC_CFG", "rustc-cfg")
            .replace("UNSAFE", "unsafe")
            // Al final: los nombres de estas variables llevan `CLIPPY` y
            // `RUSTC_` en mayúsculas. Se montan aquí, y no se toman de
            // `CLIPPY_VARIABLES`, para que los tests comprueben esa lista.
            .replace("ENV_ARGS", concat!("CLIPPY", "_ARGS"))
            .replace("ENV_WRAPPER", concat!("RUSTC_WORKSPACE", "_WRAPPER"))
            .replace("ENV_CONF_DIR", concat!("CLIPPY", "_CONF_DIR"))
    }

    // ---------------------------------------------------------------
    // La sección `[lints]` de un `Cargo.toml`.
    // ---------------------------------------------------------------

    fn inherits(manifest: &str) -> bool {
        lints_table_problem(manifest).is_none()
    }

    #[test]
    fn acepta_la_forma_de_la_plantilla() {
        let manifest = "[package]\nname = \"tg-types\"\nversion.workspace = true\n\n[lints]\nworkspace = true\n";

        assert_eq!(lints_table_problem(manifest), None);
    }

    #[test]
    fn acepta_espacios_comentarios_y_finales_de_linea_de_windows() {
        for manifest in [
            "[package]\nname = \"a\"\n\n[lints]   # heredados\n\n  workspace=true # sí\n",
            "[lints]\r\nworkspace = true\r\n\r\n[package]\r\nname = \"a\"\r\n",
            "[package]\nname = \"a\"\n[lints]\n# Los del workspace.\nworkspace = true\n[dependencies]\n",
            // Sin salto de línea al final del archivo.
            "[package]\nname = \"a\"\n[lints]\nworkspace = true",
        ] {
            assert_eq!(lints_table_problem(manifest), None, "{manifest}");
        }
    }

    #[test]
    fn rechaza_un_manifiesto_sin_seccion_lints() {
        assert!(!inherits("[package]\nname = \"a\"\n"));
        assert!(!inherits(""));
    }

    #[test]
    fn rechaza_una_seccion_lints_que_no_hereda() {
        for manifest in [
            "[lints]\n",
            "[lints]\nworkspace = false\n",
            "[lints]\n# workspace = true\n",
            "# [lints]\n# workspace = true\n",
            "[lints]\n[dependencies]\nworkspace = true\n",
            "[lints.rust]\nmissing_docs = \"warn\"\n",
            "[package.lints]\nworkspace = true\n",
            "[workspace.lints]\nworkspace = true\n",
        ] {
            assert!(!inherits(manifest), "{manifest}");
        }
    }

    #[test]
    fn rechaza_cualquier_cosa_mas_junto_a_workspace_true() {
        for manifest in [
            "[lints]\nworkspace = true\nrust = { LINT = \"allow\" }\n",
            "[lints]\nrust.LINT = \"allow\"\nworkspace = true\n",
            "[lints]\nworkspace = true\nworkspace = true\n",
            "[lints]\nworkspace = true\n\n[lints.rust]\nLINT = \"allow\"\n",
            "[lints]\nworkspace = true\n\n[lints.clippy]\nunwrap_used = \"allow\"\n",
            "[lints.rust]\nLINT = \"allow\"\n\n[lints]\nworkspace = true\n",
            "[lints]\nworkspace = true\n\n[ lints . rust ]\nLINT = \"allow\"\n",
            "[lints]\nworkspace = true\n\n[\"lints\".rust]\nLINT = \"allow\"\n",
            "[lints]\nworkspace = true\n\n['lints'.'rust']\nLINT = \"allow\"\n",
        ] {
            let manifest = with_lint(manifest);
            assert!(!inherits(&manifest), "{manifest}");
        }
    }

    #[test]
    fn rechaza_la_seccion_escondida_en_una_cadena_de_varias_lineas() {
        // Dentro de una cadena, `[lints]` es texto y no una sección.
        for manifest in [
            "[package]\nname = \"a\"\ndescription = \"\"\"\n[lints]\nworkspace = true\n\"\"\"\n",
            "[package]\nname = \"a\"\ndescription = '''\n[lints]\nworkspace = true\n'''\n",
        ] {
            assert!(!inherits(manifest), "{manifest}");
        }
    }

    #[test]
    fn rechaza_otras_grafias_validas_y_dice_cual_espera() {
        // Son TOML válido y cargo las entiende igual, pero esta comprobación
        // lee el archivo línea a línea y solo admite una forma de escribirlo.
        for manifest in [
            "lints.workspace = true\n\n[package]\nname = \"a\"\n",
            "lints = { workspace = true }\n\n[package]\nname = \"a\"\n",
            "[\"lints\"]\nworkspace = true\n",
            "[lints]\n\"workspace\" = true\n",
        ] {
            let problem = lints_table_problem(manifest).unwrap_or_default();
            assert!(problem.contains("[lints]"), "{manifest}: {problem}");
            assert!(
                problem.contains("workspace = true"),
                "{manifest}: {problem}"
            );
        }
    }

    // ---------------------------------------------------------------
    // Atributos que rebajan el lint protegido en un archivo de Rust.
    // ---------------------------------------------------------------

    fn protected(name: &str) -> &'static ProtectedLint {
        PROTECTED_LINTS
            .iter()
            .find(|lint| lint.name == name)
            .unwrap()
    }

    /// Líneas que rebajan el lint de `unsafe`.
    fn lowering(source: &str) -> Vec<usize> {
        lines_lowering(&with_lint(source), protected("unsafe_code").words)
    }

    /// Líneas que rebajan el lint de `unwrap`.
    fn lowering_unwrap(source: &str) -> Vec<usize> {
        lines_lowering(&with_lint(source), protected("clippy::unwrap_used").words)
    }

    /// Líneas que rebajan el lint de `expect`.
    fn lowering_expect(source: &str) -> Vec<usize> {
        lines_lowering(&with_lint(source), protected("clippy::expect_used").words)
    }

    #[test]
    fn detecta_el_atributo_sobre_unwrap_por_su_nombre_y_por_su_grupo() {
        assert_eq!(lowering_unwrap("#![allow(clippy::UNWRAP)]\n"), vec![1]);
        assert_eq!(
            lowering_unwrap("fn a() {}\n#[expect(clippy::UNWRAP, reason = \"x\")]\nfn b() {}\n"),
            vec![2]
        );
        assert_eq!(
            lowering_unwrap("#![cfg_attr(windows, allow(clippy::UNWRAP))]\n"),
            vec![1]
        );
        assert_eq!(lowering_unwrap("#![allow(clippy::GRUPO)]\n"), vec![1]);
    }

    #[test]
    fn cada_lint_protegido_solo_mira_sus_propias_palabras() {
        let nothing = Vec::<usize>::new();

        assert_eq!(lowering_unwrap("#![allow(LINT)]\n"), nothing);
        assert_eq!(lowering("#![allow(clippy::UNWRAP)]\n"), nothing);
        assert_eq!(lowering("#![allow(clippy::GRUPO)]\n"), nothing);
        // Estos grupos de clippy no contienen el lint de `unwrap`, y subirlo
        // de nivel no es rebajarlo.
        assert_eq!(
            lowering_unwrap("#![allow(clippy::all, clippy::pedantic)]\n"),
            nothing
        );
        assert_eq!(lowering_unwrap("#![forbid(clippy::UNWRAP)]\n"), nothing);
    }

    #[test]
    fn detecta_el_atributo_sobre_expect_por_su_nombre_y_por_su_grupo() {
        assert_eq!(lowering_expect("#![allow(clippy::EXPECT)]\n"), vec![1]);
        assert_eq!(
            lowering_expect("fn a() {}\n#[expect(clippy::EXPECT, reason = \"x\")]\nfn b() {}\n"),
            vec![2]
        );
        assert_eq!(
            lowering_expect("#![cfg_attr(windows, warn(clippy::EXPECT))]\n"),
            vec![1]
        );
        assert_eq!(lowering_expect("#![allow(clippy::GRUPO)]\n"), vec![1]);
    }

    #[test]
    fn los_lints_de_unwrap_y_de_expect_no_se_confunden() {
        let nothing = Vec::<usize>::new();

        assert_eq!(lowering_expect("#![allow(clippy::UNWRAP)]\n"), nothing);
        assert_eq!(lowering_unwrap("#![allow(clippy::EXPECT)]\n"), nothing);
        assert_eq!(lowering("#![allow(clippy::EXPECT)]\n"), nothing);
        assert_eq!(
            lowering_expect("#![allow(clippy::all, clippy::pedantic)]\n"),
            nothing
        );
        assert_eq!(lowering_expect("#![forbid(clippy::EXPECT)]\n"), nothing);
    }

    #[test]
    fn solo_el_lint_de_unsafe_tiene_crates_con_permiso() {
        assert_eq!(
            protected("unsafe_code").allowed_in,
            ["tg-pty", "tg-vt-ghostty"]
        );
        assert!(protected("clippy::unwrap_used").allowed_in.is_empty());
        assert!(protected("clippy::expect_used").allowed_in.is_empty());
    }

    #[test]
    fn detecta_los_nombres_antiguos_de_unwrap_y_de_expect() {
        // Clippy todavía acepta los nombres renombrados y los aplica al lint
        // nuevo. Con el aviso de renombrado permitido, nada avisa.
        let nothing = Vec::<usize>::new();
        for old in ["option_EXPECT", "result_EXPECT"] {
            let source = format!("#![allow(clippy::{old})]\n");
            assert_eq!(lowering_expect(&source), vec![1], "{source}");
            assert_eq!(lowering_unwrap(&source), nothing, "{source}");
        }
        for old in ["option_UNWRAP", "result_UNWRAP"] {
            let source = format!("#![allow(clippy::{old})]\n");
            assert_eq!(lowering_unwrap(&source), vec![1], "{source}");
            assert_eq!(lowering_expect(&source), nothing, "{source}");
        }
        let both = "#![expect(clippy::result_EXPECT, clippy::option_UNWRAP)]\n";
        assert_eq!(lowering_expect(both), vec![1]);
        assert_eq!(lowering_unwrap(both), vec![1]);
    }

    #[test]
    fn detecta_el_nombre_antiguo_del_grupo() {
        // Sin `clippy::` delante y con guion bajo, clippy sigue aceptando el
        // nombre del grupo: solo avisa de que está obsoleto.
        assert_eq!(lowering_unwrap("#![allow(clippy_GRUPO)]\n"), vec![1]);
        assert_eq!(lowering_expect("#![allow(clippy_GRUPO)]\n"), vec![1]);
        assert_eq!(lowering("#![allow(clippy_GRUPO)]\n"), Vec::<usize>::new());
    }

    // ---------------------------------------------------------------
    // Proteger un lint solo sirve si el workspace lo prohíbe: sin la
    // línea en el `Cargo.toml` raíz, clippy no lo aplica.
    // ---------------------------------------------------------------

    /// `true` si `text` tiene la línea `line` dentro de la tabla `table`.
    fn has_line_in_table(text: &str, table: &str, line: &str) -> bool {
        let mut current = "";
        for raw in text.lines() {
            let content = raw.split('#').next().unwrap_or_default().trim();
            if content.starts_with('[') {
                current = content;
            } else if current == table && content == line {
                return true;
            }
        }
        false
    }

    #[test]
    fn el_cargo_toml_del_repositorio_prohibe_cada_lint_protegido() {
        let manifest = fs::read_to_string(crate::workspace_root().join("Cargo.toml")).unwrap();

        for lint in &PROTECTED_LINTS {
            let (table, name) = match lint.name.split_once("::") {
                Some((tool, name)) => (format!("[workspace.lints.{tool}]"), name),
                None => ("[workspace.lints.rust]".to_owned(), lint.name),
            };
            let line = format!("{name} = \"deny\"");
            assert!(
                has_line_in_table(&manifest, &table, &line),
                "falta `{line}` en {table}"
            );
        }
        // Y la regla que lo comprueba en cada `check` lo da por bueno.
        assert_eq!(root_manifest_problems(&manifest), Vec::<String>::new());
    }

    /// Los problemas del `Cargo.toml` raíz de los tests, tras añadirle
    /// `extra` al final, dentro de `[workspace.lints.clippy]`.
    fn root_problems_with(extra: &str) -> Vec<String> {
        root_manifest_problems(&with_lint(&format!("{ROOT}{extra}")))
    }

    #[test]
    fn acepta_el_cargo_toml_raiz_de_los_tests() {
        assert_eq!(root_problems_with(""), Vec::<String>::new());
        // Los comentarios pueden nombrar los lints.
        assert_eq!(
            root_problems_with("# GRUPO, EXPECT y LINT, solo en un comentario.\n"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn rechaza_un_grupo_con_prioridad_en_el_cargo_toml_raiz() {
        // Cargo ordena por prioridad: el grupo se aplica después del `deny`
        // y lo anula.
        let problems = root_problems_with("GRUPO = { level = \"allow\", priority = 1 }\n");

        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("línea 11"), "{problems:?}");
        assert!(problems[0].contains("`restriction`"), "{problems:?}");
    }

    #[test]
    fn rechaza_cualquier_otra_linea_que_nombre_un_lint_protegido() {
        for extra in [
            "\"GRUPO\" = { level = \"allow\", priority = 1 }\n",
            "option_EXPECT = { level = \"allow\", priority = 1 }\n",
            "result_UNWRAP = { level = \"allow\", priority = 1 }\n",
            // Cargo pasa el nombre a rustc, que cambia los guiones por guiones bajos.
            "expect-used = { level = \"allow\", priority = 1 }\n",
            "option-unwrap-used = { level = \"allow\", priority = 1 }\n",
            "\n[workspace.lints.clippy.GRUPO]\nlevel = \"allow\"\npriority = 1\n",
            "\n[workspace.metadata]\nlints = { rust = { clippy_GRUPO = \"allow\" } }\n",
            "\n[workspace.metadata]\nnota = \"LINT\"\n",
            // El `#` está dentro de una cadena: no empieza un comentario.
            "\n[workspace.metadata]\nfalso = { a = \"#\", b = \"GRUPO\" }\n",
        ] {
            let problems = root_problems_with(extra);
            assert_eq!(problems.len(), 1, "{extra}\n{problems:?}");
        }
    }

    #[test]
    fn rechaza_escapes_y_cadenas_de_varias_lineas_en_el_cargo_toml_raiz() {
        // Un escape escribe el nombre del grupo sin que la palabra se lea.
        let problems =
            root_problems_with("\"restr\\u0069ction\" = { level = \"allow\", priority = 1 }\n");
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("línea 11"), "{problems:?}");

        let problems = root_problems_with("\n[workspace.metadata]\nnota = '''\nalgo\n'''\n");
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("comillas triples"), "{problems:?}");
    }

    #[test]
    fn exige_la_linea_que_prohibe_cada_lint_protegido() {
        for (from, to) in [
            ("expect_used = \"deny\"\n", ""),
            ("expect_used = \"deny\"\n", "# expect_used = \"deny\"\n"),
            ("LINT = \"deny\"\n", ""),
        ] {
            let manifest = with_lint(&ROOT.replace(from, to));
            let problems = root_manifest_problems(&manifest);
            assert_eq!(problems.len(), 1, "{manifest}\n{problems:?}");
            assert!(problems[0].contains(" = \"deny\"`"), "{problems:?}");
        }

        // Con otro nivel, la línea que falta y la que sobra.
        let manifest = with_lint(&ROOT.replace("expect_used = \"deny\"", "expect_used = \"warn\""));
        let problems = root_manifest_problems(&manifest);
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(
            problems
                .iter()
                .any(|problem| problem.contains("`[workspace.lints.clippy]`")),
            "{problems:?}"
        );

        // En otra tabla no cuenta.
        let manifest =
            with_lint(&ROOT.replace("[workspace.lints.clippy]", "[workspace.lints.rust]"));
        assert!(!root_manifest_problems(&manifest).is_empty());
    }

    #[test]
    fn clippy_toml_permite_unwrap_y_expect_solo_en_los_tests() {
        let config = fs::read_to_string(crate::workspace_root().join("clippy.toml")).unwrap();

        for line in [
            "allow-unwrap-in-tests = true",
            "allow-expect-in-tests = true",
        ] {
            assert!(has_line_in_table(&config, "", line), "falta `{line}`");
        }
    }

    #[test]
    fn detecta_el_atributo_de_crate() {
        assert_eq!(lowering("#![allow(LINT)]\n"), vec![1]);
        assert_eq!(
            lowering("//! Documentación.\n\n#![allow(LINT)]\n\nfn f() {}\n"),
            vec![3]
        );
    }

    #[test]
    fn detecta_el_atributo_sobre_un_elemento_suelto() {
        assert_eq!(lowering("fn a() {}\n#[allow(LINT)]\nfn b() {}\n"), vec![2]);
    }

    #[test]
    fn detecta_el_lint_entre_otros_y_en_varias_lineas() {
        assert_eq!(lowering("#![allow(dead_code, LINT)]\n"), vec![1]);
        assert_eq!(
            lowering("#![allow(LINT, reason = \"lo pide el FFI\")]\n"),
            vec![1]
        );
        assert_eq!(
            lowering("\n#![allow(\n    dead_code,\n    LINT,\n)]\n"),
            vec![2]
        );
        assert_eq!(lowering("# ! [ allow ( LINT ) ]\n"), vec![1]);
    }

    #[test]
    fn detecta_las_demas_formas_de_rebajar_un_lint() {
        assert_eq!(lowering("#![expect(LINT)]\n"), vec![1]);
        assert_eq!(lowering("#![warn(LINT)]\n"), vec![1]);
        assert_eq!(lowering("#![cfg_attr(windows, allow(LINT))]\n"), vec![1]);
    }

    #[test]
    fn detecta_cada_aparicion() {
        assert_eq!(
            lowering("#[allow(LINT)]\nfn a() {}\n\n#[allow(LINT)]\nfn b() {}\n"),
            vec![1, 4]
        );
    }

    #[test]
    fn no_confunde_otros_atributos_ni_otros_nombres() {
        for source in [
            "#![deny(LINT)]\n",
            "#![forbid(LINT)]\n",
            "#![allow(dead_code)]\n",
            "#![allow(LINT_extra)]\n",
            "#![allow(not_LINT)]\n",
            "// El lint LINT está prohibido en este crate.\n",
            "fn allow() {}\nfn expect() {}\n",
            "disallow(LINT);\n",
            "",
        ] {
            assert_eq!(lowering(source), Vec::<usize>::new(), "{source}");
        }
    }

    #[test]
    fn detecta_comentarios_entre_el_nivel_y_el_parentesis() {
        // Rustc trata un comentario como un espacio, y también la marca de
        // escritura de izquierda a derecha (U+200E).
        for source in [
            "#[allow/**/(LINT)]\n",
            "#[allow // por qué no\n(LINT)]\n",
            "#[allow /* uno /* anidado */ y ( otro */ (LINT)]\n",
            "#[allow\u{200E}(LINT)]\n",
        ] {
            assert_eq!(lowering(source), vec![1], "{source:?}");
            let unwrap = source.replace("LINT", "clippy::UNWRAP");
            assert_eq!(lowering_unwrap(&unwrap), vec![1], "{unwrap:?}");
            let expect = source.replace("LINT", "clippy::EXPECT");
            assert_eq!(lowering_expect(&expect), vec![1], "{expect:?}");
        }
    }

    #[test]
    fn detecta_comentarios_en_los_demas_huecos_del_atributo() {
        assert_eq!(
            lowering("#/**/!/**/[/**/allow/**/(/**/LINT/**/)/**/]\n"),
            vec![1]
        );
        assert_eq!(
            lowering("# // a\n! // b\n[ // c\nallow // d\n( // e\nLINT )]\n"),
            vec![4]
        );
    }

    #[test]
    fn un_parentesis_dentro_de_un_comentario_no_cierra_la_lista() {
        assert_eq!(lowering("#[allow(dead_code /* ) */, LINT)]\n"), vec![1]);
        // El comentario de línea se monta aparte: escrito aquí tal cual, la
        // comprobación leería el resto de este archivo como parte de la lista.
        let line_comment = format!("#[allow(dead_code {} )\n, LINT)]\n", "//");
        assert_eq!(lowering(&line_comment), vec![1]);
    }

    #[test]
    fn un_parentesis_dentro_de_una_cadena_no_cierra_la_lista() {
        assert_eq!(parenthesized("(a, \")\", b) c"), Some("a, \")\", b"));
        assert_eq!(parenthesized("(a, r#\")\"#, b) c"), Some("a, r#\")\"#, b"));
        assert_eq!(
            parenthesized("(a, \"\\\")\", b) c"),
            Some("a, \"\\\")\", b")
        );
    }

    #[test]
    fn un_caracter_entre_apostrofos_no_abre_una_cadena_ni_cambia_la_profundidad() {
        assert_eq!(parenthesized("(a, '\"', b) c"), Some("a, '\"', b"));
        assert_eq!(parenthesized("('(') c"), Some("'('"));
        assert_eq!(parenthesized("(')') c"), Some("')'"));
        assert_eq!(parenthesized("('\\'', b) c"), Some("'\\'', b"));
        assert_eq!(parenthesized("('\\\\') c"), Some("'\\\\'"));
        assert_eq!(parenthesized("('\\u{29}', ')') c"), Some("'\\u{29}', ')'"));
        assert_eq!(parenthesized("(b'(') c"), Some("b'('"));
        // Un apóstrofo que no cierra así es el de un lifetime o una etiqueta.
        assert_eq!(parenthesized("(x: &'a str) c"), Some("x: &'a str"));
        assert_eq!(
            parenthesized("(x: &'static str, y: &'a ()) c"),
            Some("x: &'static str, y: &'a ()")
        );
    }

    #[test]
    fn un_analizador_con_su_propio_expect_no_rebaja_ningun_lint() {
        // Con los caracteres leídos como cadenas o como paréntesis, la lista
        // de esos `expect` llegaba hasta el comentario del final.
        let source = "impl Parser {\n    fn expect(&mut self, _c: char) -> Result<(), String> {\n        Ok(())\n    }\n    fn string(&mut self) -> Result<(), String> {\n        self.expect('\"')?;\n        self.expect('(')?;\n        Ok(())\n    }\n}\n// Los lints GRUPO de clippy no se rebajan aquí.\n";

        assert_eq!(lowering_unwrap(source), Vec::<usize>::new());
        assert_eq!(lowering_expect(source), Vec::<usize>::new());
    }

    #[test]
    fn detecta_los_niveles_escritos_como_identificadores_en_bruto() {
        // Rustc acepta `r#allow`, `r#expect` y `r#warn` como atributos.
        for level in LOWERING_LEVELS {
            let source = format!("#[r#{level}(LINT)]\n");
            assert_eq!(lowering(&source), vec![1], "{source}");
            let source = format!("#[r#{level}(clippy::EXPECT)]\n");
            assert_eq!(lowering_expect(&source), vec![1], "{source}");
        }
    }

    // ---------------------------------------------------------------
    // Código que clippy no ve: una condición que nombra a clippy o la
    // condición de los tests activada por un script de build.
    // ---------------------------------------------------------------

    fn clippy_conditions(source: &str) -> Vec<usize> {
        clippy_condition_lines(&with_lint(source))
    }

    #[test]
    fn detecta_clippy_en_la_condicion_de_un_cfg_o_de_un_cfg_attr() {
        for source in [
            "#[cfg(not(CLIPPY))]\npub fn f() {}\n",
            "#[cfg(CLIPPY)]\n",
            "#[cfg(any(unix, CLIPPY))]\n",
            "#![cfg_attr(CLIPPY, allow(dead_code))]\n",
            "#[cfg_attr(not(CLIPPY), path = \"a.rs\")]\n",
            "#[cfg_attr(all(), cfg(not(CLIPPY)))]\n",
            "#[cfg /* x */ (not(CLIPPY))]\n",
            "#[cfg_attr /* x */ (CLIPPY, allow(dead_code))]\n",
            "#[r#cfg(not(r#CLIPPY))]\n",
            // Un paréntesis o una coma dentro de una cadena no cierran la condición.
            "#[cfg(any(feature = \"))\", not(CLIPPY)))]\n",
            "#[cfg(any(feature = r#\"))\"#, not(CLIPPY)))]\n",
            "#[cfg_attr(any(feature = \"),\", CLIPPY), allow(dead_code))]\n",
        ] {
            assert_eq!(clippy_conditions(source), vec![1], "{source}");
        }
        assert_eq!(
            clippy_conditions("fn a() {}\n#[cfg(\n    not(CLIPPY),\n)]\nfn b() {}\n"),
            vec![2]
        );
    }

    #[test]
    fn no_confunde_clippy_fuera_de_la_condicion() {
        for source in [
            "#![cfg_attr(windows, allow(clippy::UNWRAP))]\n",
            "#[cfg_attr(test, allow(clippy::too_many_lines))]\n",
            "#[cfg(test)]\nmod tests {}\n",
            "// Pasa clippy.\n",
            "fn clippy() {}\n",
            "",
        ] {
            assert_eq!(clippy_conditions(source), Vec::<usize>::new(), "{source}");
        }
    }

    #[test]
    fn detecta_clippy_en_una_condicion_de_cfg_select() {
        // `cfg_select!` es estable desde la 1.95 y sus condiciones van sin
        // `cfg` delante: esconde código a clippy igual que un `cfg` con
        // `not(clippy)`.
        for source in [
            "cfg_select! { CLIPPY => {} _ => {} }\n",
            "cfg_select! { not(CLIPPY) => {} _ => {} }\n",
            "core::cfg_select! {\n    any(windows, CLIPPY) => { fn f() {} }\n    _ => { fn f() {} }\n}\n",
            "std::cfg_select!( CLIPPY => { fn f() {} } _ => {} );\n",
            "cfg_select![ CLIPPY => {} _ => {} ];\n",
            "cfg_select /* x */ ! /* y */ { CLIPPY => {} _ => {} }\n",
            // En posición de expresión, las ramas pueden no llevar llaves.
            "let x = cfg_select! { unix => 1, CLIPPY => 2, _ => 3 };\n",
            // Una llave dentro de una cadena o de un carácter no cierra la rama.
            "cfg_select! { windows => { let s = \"}\"; let c = '}'; } CLIPPY => {} _ => {} }\n",
            "cfg_select! { r#CLIPPY => {} _ => {} }\n",
        ] {
            assert_eq!(clippy_conditions(source), vec![1], "{source}");
        }
        assert_eq!(
            clippy_conditions("fn a() {}\ncfg_select! {\n    not(CLIPPY) => {}\n}\n"),
            vec![2]
        );
    }

    #[test]
    fn no_confunde_clippy_dentro_del_codigo_de_una_rama_de_cfg_select() {
        for source in [
            "cfg_select! { windows => { #[allow(clippy::x)] fn f() {} } _ => {} }\n",
            "cfg_select! {\n    windows => {\n        // CLIPPY se queja de esto en Linux.\n        fn f() {}\n    }\n    _ => {}\n}\n",
            // Los comentarios y las cadenas no son condiciones.
            "cfg_select! {\n    // Con CLIPPY no cambia nada.\n    unix => {}\n    _ => {}\n}\n",
            "cfg_select! { feature = \"CLIPPY\" => {} _ => {} }\n",
            "let x = cfg_select! { unix => \"CLIPPY\", _ => { CLIPPY } };\n",
            // Sin `!` y un delimitador no es la macro.
            "use core::cfg_select;\n// cfg_select: CLIPPY\n",
        ] {
            assert_eq!(clippy_conditions(source), Vec::<usize>::new(), "{source}");
        }
    }

    fn test_cfgs(source: &str) -> Vec<usize> {
        test_cfg_lines(&with_lint(source))
    }

    #[test]
    fn detecta_la_instruccion_de_build_que_activa_la_condicion_de_los_tests() {
        for source in [
            "fn main() {\n    println!(\"cargo::RUSTC_CFG=test\");\n}\n",
            "fn main() {\n    println!(\"cargo:RUSTC_CFG=test\");\n}\n",
            "fn main() {\n    println!(\"cargo::RUSTC_CFG={}\", \"test\");\n}\n",
            // Rustc entiende el identificador en bruto como el mismo nombre.
            "fn main() {\n    println!(\"cargo::RUSTC_CFG=r#test\");\n}\n",
        ] {
            assert_eq!(test_cfgs(source), vec![2], "{source}");
        }
    }

    #[test]
    fn no_confunde_otras_instrucciones_de_build() {
        for source in [
            "println!(\"cargo::RUSTC_CFG=tokio_unstable\");\n",
            "println!(\"cargo::RUSTC_CFG=testing\");\n",
            "println!(\"cargo::rustc-check-cfg=cfg(test)\");\n",
            "#[cfg(test)]\nmod tests {}\n",
            "",
        ] {
            assert_eq!(test_cfgs(source), Vec::<usize>::new(), "{source}");
        }
    }

    #[test]
    fn no_lee_el_valor_de_la_instruccion_de_build_en_otra_linea() {
        // Un test que comprueba lo que escribe el script de build, justo
        // antes de otro test: la palabra `test` de las líneas siguientes no
        // es el valor de la instrucción.
        for source in [
            "#[cfg(test)]\nmod tests {\n    #[test]\n    fn escribe_la_condicion() {\n        assert!(lines.iter().any(|line| line.starts_with(\"cargo::RUSTC_CFG=\")));\n    }\n\n    #[test]\n    fn sin_la_dll_no_enlaza_nada() {}\n}\n",
            "const PREFIX: &str = \"cargo::RUSTC_CFG\";\n#[test]\nfn f() {}\n",
            "// La instrucción RUSTC_CFG,\n// test incluido.\n",
        ] {
            assert_eq!(test_cfgs(source), Vec::<usize>::new(), "{source}");
        }
    }

    #[test]
    fn sigue_leyendo_el_valor_tras_comillas_escapadas() {
        assert_eq!(
            test_cfgs("fn main() {\n    println!(\"cargo::RUSTC_CFG=\\\"test\\\"\");\n}\n"),
            vec![2]
        );
    }

    fn escaped_build_cfgs(source: &str) -> Vec<usize> {
        escaped_build_cfg_lines(&with_lint(source))
    }

    #[test]
    fn detecta_la_instruccion_de_build_escrita_con_un_escape() {
        // `\x65` es una `e`: el valor es `test`, pero la palabra no se lee.
        for source in [
            "fn main() {\n    println!(\"cargo::RUSTC_CFG=t\\x65st\");\n}\n",
            "fn main() {\n    println!(\"cargo:RUSTC_CFG=\\u{74}est\");\n}\n",
            "fn main() {\n    println!(\"cargo::RUSTC_CFG=\\\n        test\");\n}\n",
        ] {
            assert_eq!(escaped_build_cfgs(source), vec![2], "{source}");
        }
    }

    #[test]
    fn no_confunde_las_instrucciones_de_build_sin_escapes() {
        for source in [
            "println!(\"cargo::RUSTC_CFG=tokio_unstable\");\n",
            "println!(\"cargo::RUSTC_CFG=test_fixtures\");\n",
            "println!(\"cargo::RUSTC_CFG={name}\");\n",
            // El salto de línea de un `print!`, justo antes de cerrar la cadena.
            "print!(\"cargo:RUSTC_CFG=has_conpty\\n\");\n",
            "println!(\"cargo::rustc-check-cfg=cfg(has_conpty)\");\n",
            // Una barra invertida en otra línea, aunque no haya comillas en medio.
            "// Lee la instrucción RUSTC_CFG de la salida.\nlet salto = '\\n';\n",
            "let vt = \"\\x1b[0m\\x1b(B\";\n",
            "",
        ] {
            assert_eq!(escaped_build_cfgs(source), Vec::<usize>::new(), "{source}");
        }
    }

    #[test]
    fn acepta_la_forma_clave_valor_de_la_instruccion_de_build() {
        // La forma que documenta cargo, `CLAVE="VALOR"`, en una cadena
        // normal: `\"` solo escribe unas comillas.
        for source in [
            "fn main() {\n    println!(\"cargo::rustc-check-cfg=cfg(GHOSTTY_vt_link, values(\\\"dll\\\", \\\"none\\\"))\");\n    println!(\"cargo::RUSTC_CFG=GHOSTTY_vt_link=\\\"dll\\\"\");\n}\n",
            "fn main() {\n    println!(r#\"cargo::RUSTC_CFG=GHOSTTY_vt_link=\"dll\"\"#);\n}\n",
            "fn main() {\n    print!(\"cargo:RUSTC_CFG=feature=\\\"vt\\\"\\n\");\n}\n",
        ] {
            assert_eq!(escaped_build_cfgs(source), Vec::<usize>::new(), "{source}");
            assert_eq!(test_cfgs(source), Vec::<usize>::new(), "{source}");
        }
    }

    #[test]
    fn sigue_detectando_otros_escapes_junto_a_comillas_escapadas() {
        for source in [
            // `\x65` es una `e`, también entre comillas escapadas.
            "fn main() {\n    println!(\"cargo::RUSTC_CFG=\\\"t\\x65st\\\"\");\n}\n",
            "fn main() {\n    println!(\"cargo::RUSTC_CFG=clave=\\\"\\u{74}\\\"\");\n}\n",
            // Una barra escapada justo antes de las comillas que cierran.
            "fn main() {\n    println!(\"cargo::RUSTC_CFG=a\\\\\");\n}\n",
            // Una ruta de Windows en un comentario, en la misma línea.
            "fn main() {}\n// RUSTC_CFG=dll solo si existe vendor\\windows-x64\\ghostty-vt.lib.\n",
        ] {
            assert_eq!(escaped_build_cfgs(source), vec![2], "{source}");
        }
    }

    #[test]
    fn el_mensaje_de_la_instruccion_con_escapes_dice_como_poner_comillas() {
        let problem = Problem::Source {
            krate: "tg-a".to_owned(),
            rule: SourceRule::EscapedBuildCfg,
            file: "crates/core/tg-a/build.rs".to_owned(),
            line: 2,
            link: None,
        }
        .to_string();

        assert!(problem.contains("r#\"...\"#"), "{problem}");
        assert!(problem.contains("comentario"), "{problem}");
    }

    fn clippy_variables(source: &str) -> Vec<usize> {
        clippy_variable_lines(&with_lint(source))
    }

    #[test]
    fn detecta_las_variables_de_entorno_que_solo_existen_con_clippy() {
        for source in [
            "fn main() {\n    if std::env::var_os(\"ENV_ARGS\").is_none() {}\n}\n",
            "fn main() {\n    let wrapper = env::var(\"ENV_WRAPPER\");\n}\n",
            "fn main() {}\nconst BAJO_CLIPPY: bool = option_env!(\"ENV_ARGS\").is_some();\n",
            // Un script de build puede cambiar las opciones de clippy o la carpeta
            // de su configuración al compilar su crate.
            "fn main() {\n    println!(\"cargo::rustc-env=ENV_ARGS=-Aclippy::EXPECT\");\n}\n",
            "fn main() {\n    println!(\"cargo::rustc-env=ENV_CONF_DIR=conf\");\n}\n",
        ] {
            assert_eq!(clippy_variables(source), vec![2], "{source}");
        }
    }

    #[test]
    fn no_confunde_otras_variables_de_entorno() {
        for source in [
            "let home = std::env::var_os(\"CARGO_HOME\");\n",
            "let wrapper = std::env::var_os(\"RUSTC_WRAPPER\");\n",
            "let x = \"ENV_ARGS_X\";\n",
            "// Pasa CLIPPY sin avisos.\n",
            "",
        ] {
            assert_eq!(clippy_variables(source), Vec::<usize>::new(), "{source}");
        }
    }

    // ---------------------------------------------------------------
    // Un atributo `path` puede traer un módulo de un archivo que esta
    // comprobación no lee.
    // ---------------------------------------------------------------

    /// Los `path` de un archivo como `src/lib.rs`, un nivel por debajo de la
    /// carpeta del crate, en un crate sin enlaces simbólicos.
    fn bad_paths(source: &str) -> Vec<usize> {
        bad_path_lines(&with_lint(source), Some(1))
    }

    #[test]
    fn detecta_un_atributo_path_hacia_un_archivo_que_no_se_revisa() {
        for source in [
            "#[path = \"imp.inc\"]\nmod imp;\n",
            "#[path = \"imp.RS\"]\nmod imp;\n",
            "#[path = \"../../../../fuera/evil.rs\"]\nmod imp;\n",
            "#[path = \"interno/../../../otro/x.rs\"]\nmod imp;\n",
            "#[path = \"/fuera/evil.rs\"]\nmod imp;\n",
            "#[path = \"C:/fuera/evil.rs\"]\nmod imp;\n",
            // `\x2e` es un punto: un escape puede esconder `..`.
            "#[path = \"imp\\x2einc\"]\nmod imp;\n",
            "#[path = \"interno\\\\x.rs\"]\nmod imp;\n",
            "#[r#path = \"imp.inc\"]\nmod imp;\n",
            "#[cfg_attr(unix, path = \"imp.inc\")]\nmod imp;\n",
            "#[path = r\"imp.inc\"]\nmod imp;\n",
            "#[path = r#\"imp.inc\"#]\nmod imp;\n",
            "#[path /* a */ = /* b */ \"imp.inc\"]\nmod imp;\n",
            "#/* a */[path = \"imp.inc\"]\nmod imp;\n",
            "#![path = \"imp.inc\"]\n",
            "# ! [path = \"imp.inc\"]\n",
            // Dentro de un `cfg_attr`: cualquier elemento después de la
            // condición, también en uno anidado.
            "#[cfg_attr(unix, doc = \"x\", path = \"imp.inc\")]\nmod imp;\n",
            "#[cfg_attr(unix, cfg_attr(target_os = \"linux\", path = \"imp.inc\"))]\nmod imp;\n",
            "#[cfg_attr(any(unix, windows), /* a */ r#path = \"imp.inc\")]\nmod imp;\n",
        ] {
            assert_eq!(bad_paths(source), vec![1], "{source}");
        }
        assert_eq!(
            bad_paths("fn a() {}\n#[\n    path = \"imp.inc\"\n]\nmod imp;\n"),
            vec![3]
        );
        assert_eq!(
            bad_paths("fn a() {}\n#[cfg_attr(\n    unix,\n    path = \"imp.inc\",\n)]\nmod imp;\n"),
            vec![4]
        );
        // La línea es la de `path`.
        assert_eq!(
            bad_paths("# /* a */ [ // b\n path = \"imp.inc\"]\nmod imp;\n"),
            vec![2]
        );
    }

    #[test]
    fn acepta_un_path_relativo_a_un_rs_y_no_confunde_otros_usos() {
        for source in [
            "#[path = \"interno/ffi.rs\"]\nmod ffi;\n",
            "#[path = \"ffi.rs\"]\nmod ffi;\n",
            // Los módulos de plataforma.
            "#[cfg_attr(windows, path = \"sys/windows.rs\")]\nmod sys;\n",
            "#[cfg(windows)]\n#[path = \"sys/conpty.rs\"]\nmod imp;\n",
            "let path = \"Cargo.toml\";\n",
            "if path == \"x\" {}\n",
            "assert!(path == \"x\");\n",
            "foo(path, \"x\");\n",
            "println!(\"{path}\", path = file.display());\n",
            // Un argumento con nombre, un campo de `tracing` y una tabla de
            // TOML dentro de una cadena: no son atributos.
            "let ruta = format!(\"{path}/{nombre}\", path = \"/etc/termigod\");\n",
            "tracing::debug!(path = \"settings.toml\", \"leyendo la configuración\");\n",
            "const PERFILES: &str = r#\"\n[shell]\npwsh = { nombre = \"PowerShell\", path = \"C:/Program Files/PowerShell/7/pwsh.exe\" }\n\"#;\n",
            "const TABLA: &str = \"[rutas]\\npath = \\\"../fuera.toml\\\"\\n\";\n",
            // La condición de un `cfg_attr` no es un atributo.
            "#[cfg_attr(path = \"x\", allow(dead_code))]\nfn f() {}\n",
            "",
        ] {
            assert_eq!(bad_paths(source), Vec::<usize>::new(), "{source}");
        }
    }

    #[test]
    fn acepta_un_path_con_puntos_que_no_sale_de_la_carpeta_del_crate() {
        // Desde `src/lib.rs`, el módulo que comparte con el script de build,
        // en la raíz del crate (el caso de Paneflow), y otras rutas que suben
        // sin salir.
        for source in [
            "#[path = \"../build_support.rs\"]\nmod build_support;\n",
            "#[path = \"../src/otro.rs\"]\nmod otro;\n",
            "#[path = \"./interno/../ffi.rs\"]\nmod ffi;\n",
            "#[cfg_attr(windows, path = \"../sys/windows.rs\")]\nmod sys;\n",
        ] {
            assert_eq!(bad_paths(source), Vec::<usize>::new(), "{source}");
        }
        // Desde `src/a/b.rs`, dos niveles por debajo, y desde `build.rs`, en la
        // carpeta del crate, sin subir.
        assert_eq!(
            bad_path_lines("#[path = \"../../build_support.rs\"]\nmod b;\n", Some(2)),
            Vec::<usize>::new()
        );
        assert_eq!(
            bad_path_lines("#[path = \"src/build_support.rs\"]\nmod b;\n", Some(0)),
            Vec::<usize>::new()
        );
    }

    #[test]
    fn rechaza_un_path_con_puntos_que_sale_de_la_carpeta_del_crate() {
        for (source, parents) in [
            // Desde `build.rs`, en la carpeta del crate.
            ("#[path = \"../build_support.rs\"]\nmod b;\n", Some(0)),
            ("#[path = \"../../build_support.rs\"]\nmod b;\n", Some(1)),
            // Sale y vuelve a entrar: también se rechaza.
            ("#[path = \"../../tg-a/src/x.rs\"]\nmod b;\n", Some(1)),
            (
                "#[cfg_attr(unix, path = \"../../x.rs\")]\nmod b;\n",
                Some(1),
            ),
            // Con un enlace a una carpeta dentro de la del crate, `..` puede
            // subir a la carpeta del destino del enlace: ningún `..` vale.
            ("#[path = \"../build_support.rs\"]\nmod b;\n", None),
            ("#[path = \"interno/../x.rs\"]\nmod b;\n", None),
            // Nombres hechos de puntos y espacios, que Windows puede leer
            // como `..`, y `..` dentro de un nombre.
            ("#[path = \".. /x.rs\"]\nmod b;\n", Some(2)),
            ("#[path = \".../x.rs\"]\nmod b;\n", Some(2)),
            ("#[path = \"a/..x/y.rs\"]\nmod b;\n", Some(2)),
            ("#[path = \"x..rs\"]\nmod b;\n", Some(2)),
        ] {
            assert_eq!(
                bad_path_lines(source, parents),
                vec![1],
                "{source} {parents:?}"
            );
        }
    }

    #[test]
    fn rechaza_un_path_a_un_archivo_que_esta_comprobacion_no_lee_aunque_acabe_en_rs() {
        // Un archivo que se llama solo `.rs` no tiene extensión para
        // `rust_files`, que no lo lee. Con `~`, Windows puede abrir por su
        // nombre corto (8.3) un archivo con otra extensión.
        for (source, parents) in [
            ("#[path = \".rs\"]\nmod b;\n", Some(1)),
            ("#[path = \"interno/.rs\"]\nmod b;\n", Some(1)),
            ("#[path = \"EVIL~1.rs\"]\nmod b;\n", Some(1)),
            ("#[path = \"../src/x~1.rs\"]\nmod b;\n", Some(1)),
        ] {
            assert_eq!(
                bad_path_lines(source, parents),
                vec![1],
                "{source} {parents:?}"
            );
        }
    }

    #[test]
    fn el_mensaje_del_atributo_path_dice_que_nombres_rechaza_y_avisa_de_los_modulos_en_linea() {
        let problem = Problem::Source {
            krate: "tg-a".to_owned(),
            rule: SourceRule::UnreviewedPath,
            file: "crates/core/tg-a/src/lib.rs".to_owned(),
            line: 3,
            link: None,
        }
        .to_string();

        // Los nombres que `is_reviewed_path` rechaza aunque no salgan del
        // crate.
        assert!(problem.contains("`..` dentro"), "{problem}");
        assert!(problem.contains("solo de puntos y espacios"), "{problem}");
        // Dentro de un módulo en línea, rustc cuenta la ruta desde una
        // carpeta más abajo, y esta comprobación no.
        assert!(
            problem.contains("módulo en línea (`mod x { ... }`)"),
            "{problem}"
        );
        assert!(problem.contains("fuera del módulo en línea"), "{problem}");
        // Solo cuentan los enlaces a carpetas, también las uniones.
        assert!(problem.contains("unión a una carpeta"), "{problem}");
    }

    #[test]
    fn el_mensaje_del_atributo_path_nombra_el_enlace_a_una_carpeta_si_lo_hay() {
        let problem = Problem::Source {
            krate: "tg-a".to_owned(),
            rule: SourceRule::UnreviewedPath,
            file: "crates/core/tg-a/src/lib.rs".to_owned(),
            line: 3,
            link: Some("crates/core/tg-a/vendor".to_owned()),
        }
        .to_string();

        assert!(
            problem.contains("No puede subir con `..`, porque en `crates/core/tg-a/vendor` hay"),
            "{problem}"
        );
        assert!(
            !problem.contains("Puede subir con `..` mientras"),
            "{problem}"
        );
    }

    // ---------------------------------------------------------------
    // La palabra clave `unsafe` fuera de los crates con permiso. El código
    // que sale de una macro de otro crate no lo ve el lint.
    // ---------------------------------------------------------------

    fn unsafe_code(source: &str) -> Vec<usize> {
        unsafe_code_lines(&with_lint(source))
    }

    #[test]
    fn detecta_la_palabra_clave_unsafe() {
        for source in [
            "fn a() {}\nlet x = UNSAFE { *pointer };\n",
            "fn a() {}\npub UNSAFE fn f() {}\n",
            "fn a() {}\nUNSAFE impl Send for Puntero {}\n",
            "fn a() {}\npub UNSAFE trait Crudo {}\n",
            "fn a() {}\nUNSAFE extern \"C\" { safe fn abs(x: i32) -> i32; }\n",
            "fn a() {}\n#[UNSAFE(no_mangle)]\n",
            "fn a() {}\nUNSAFE /* x */ { }\n",
            "fn a() {}\nUNSAFE // x\n{ }\n",
            "fn a() {}\nconst async UNSAFE fn f() {}\n",
            // El caso de la revisión: una macro exportada que lleva el
            // bloque a otro crate, donde el lint no lo ve.
            "#[macro_export]\nmacro_rules! read_raw { ($pointer:expr) => { UNSAFE { *$pointer } }; }\n",
            "#[macro_export]\nmacro_rules! en_bruto { ($cuerpo:block) => { UNSAFE $cuerpo }; }\n",
        ] {
            assert_eq!(unsafe_code(source), vec![2], "{source}");
        }
    }

    #[test]
    fn no_confunde_unsafe_en_el_texto_ni_en_otros_nombres() {
        for source in [
            "#![deny(LINT)]\n",
            "#![forbid(UNSAFE_op_in_UNSAFE_fn)]\n",
            "fn is_UNSAFE() {}\n",
            "// Este crate no usa UNSAFE.\n",
            "/// Sin `UNSAFE`: el FFI vive en tg-pty.\n",
            "// No hace falta `UNSAFE` (el puntero viene de un Vec).\n",
            "// El código UNSAFE va en tg-pty y en tg-vt-ghostty.\n",
            "let texto = \"UNSAFE\";\n",
            "let r#UNSAFE = 1;\n",
            "",
        ] {
            assert_eq!(unsafe_code(source), Vec::<usize>::new(), "{source}");
        }
    }

    #[test]
    fn la_regla_de_unsafe_no_vale_para_los_crates_con_permiso() {
        for krate in UNSAFE_ALLOWED_IN {
            assert!(!SourceRule::UnsafeCode.applies_to(krate), "{krate}");
        }
        assert!(SourceRule::UnsafeCode.applies_to("tg-types"));
        assert!(SourceRule::UnreviewedPath.applies_to("tg-pty"));
        assert_eq!(protected("unsafe_code").allowed_in, UNSAFE_ALLOWED_IN);
    }

    // ---------------------------------------------------------------
    // Los targets de un crate se compilan desde archivos que esta
    // comprobación lee.
    // ---------------------------------------------------------------

    #[test]
    fn un_target_tiene_que_ser_un_rs_de_la_carpeta_del_crate() {
        let folder = Path::new("/ws/crates/core/tg-a");
        for accepted in [
            "/ws/crates/core/tg-a/src/lib.rs",
            "/ws/crates/core/tg-a/build.rs",
            "/ws/crates/core/tg-a/src/bin/otra.rs",
            "/ws/crates/core/tg-a/./src/lib.rs",
        ] {
            assert!(
                is_reviewed_target(folder, Path::new(accepted)),
                "{accepted}"
            );
        }
        for rejected in [
            "/ws/crates/core/tg-a/src/lib.txt",
            "/ws/crates/core/tg-a/src/lib.RS",
            "/ws/crates/core/tg-a/src/lib",
            "/ws/crates/core/tg-a/../../../fuera/lib.rs",
            "/ws/crates/core/tg-a/src/../../tg-b/src/lib.rs",
            "/ws/fuera/lib.rs",
            "/ws/crates/core/tg-ab/src/lib.rs",
        ] {
            assert!(
                !is_reviewed_target(folder, Path::new(rejected)),
                "{rejected}"
            );
        }
    }

    // ---------------------------------------------------------------
    // Agujero 3, con `cargo metadata` de verdad sobre un workspace
    // temporal: los lints del workspace solo valen para quien los hereda.
    // ---------------------------------------------------------------

    const ROOT: &str = "[workspace]\nresolver = \"3\"\nmembers = [\"crates/core/*\"]\n\n[workspace.lints.rust]\nLINT = \"deny\"\n\n[workspace.lints.clippy]\nunwrap_used = \"deny\"\nexpect_used = \"deny\"\n";
    const INHERIT: &str = "[lints]\nworkspace = true\n";

    /// Workspace con un crate, `tg-a`, que hereda los lints.
    fn linted_workspace(label: &str) -> TempWorkspace {
        let workspace = TempWorkspace::new(&format!("lints-{label}"), &with_lint(ROOT));
        workspace.krate("crates/core/tg-a", "tg-a", INHERIT);
        workspace
    }

    fn check(workspace: &TempWorkspace) -> Result<(), String> {
        run(&cargo(), &workspace.manifest())
    }

    #[test]
    fn cargo_real_un_crate_sin_seccion_lints_hace_fallar_la_comprobacion() {
        let workspace = linted_workspace("sin-seccion");

        // Antes del cambio: pasa.
        assert_eq!(check(&workspace), Ok(()));

        // Un crate nuevo que no hereda los lints, con lo que esos lints
        // prohíben: un bloque `unsafe` y un `unwrap`.
        workspace.krate("crates/core/tg-nolints", "tg-nolints", "");
        workspace.write(
            "crates/core/tg-nolints/src/lib.rs",
            &with_lint(
                "pub fn first(values: &[u8]) -> u8 {\n    let pointer: *const u8 = values.first().unwrap();\n    UNSAFE { *pointer }\n}\n",
            ),
        );

        // Después del cambio: falla y dice qué crate y qué archivo.
        let error = check(&workspace).unwrap_err();
        assert!(error.contains("`tg-nolints`"), "{error}");
        assert!(
            error.contains("crates/core/tg-nolints/Cargo.toml"),
            "{error}"
        );
        assert!(!error.contains("`tg-a`"), "{error}");
    }

    #[test]
    fn cargo_real_permitir_unsafe_en_un_crate_cualquiera_hace_fallar_la_comprobacion() {
        let workspace = linted_workspace("permitir");
        workspace.write(
            "crates/core/tg-a/src/lib.rs",
            &with_lint("//! Un crate cualquiera.\n#![allow(LINT)]\n"),
        );

        let error = check(&workspace).unwrap_err();

        assert!(error.contains("`tg-a`"), "{error}");
        assert!(error.contains("crates/core/tg-a/src/lib.rs:2"), "{error}");
    }

    #[test]
    fn cargo_real_el_atributo_se_busca_en_todos_los_archivos_rs_del_crate() {
        let workspace = linted_workspace("archivos");
        let attribute = with_lint("#![allow(LINT)]\n");
        workspace.write("crates/core/tg-a/src/interno/ffi.rs", &attribute);
        workspace.write("crates/core/tg-a/tests/integracion.rs", &attribute);
        workspace.write("crates/core/tg-a/build.rs", &attribute);
        // Un archivo que no es de Rust no cuenta.
        workspace.write("crates/core/tg-a/notas.md", &attribute);

        let error = check(&workspace).unwrap_err();

        for file in [
            "src/interno/ffi.rs:1",
            "tests/integracion.rs:1",
            "build.rs:1",
        ] {
            assert!(
                error.contains(&format!("crates/core/tg-a/{file}")),
                "{error}"
            );
        }
        assert!(!error.contains("notas.md"), "{error}");
    }

    #[test]
    fn cargo_real_tg_pty_y_tg_vt_ghostty_pueden_permitir_unsafe() {
        let workspace = linted_workspace("exentos");
        for name in ["tg-pty", "tg-vt-ghostty"] {
            let folder = format!("crates/core/{name}");
            workspace.krate(&folder, name, INHERIT);
            workspace.write(
                &format!("{folder}/src/lib.rs"),
                &with_lint("#![allow(LINT)]\n"),
            );
        }

        assert_eq!(check(&workspace), Ok(()));
    }

    #[test]
    fn cargo_real_los_crates_con_unsafe_tambien_tienen_que_heredar_los_lints() {
        let workspace = linted_workspace("exento-sin-seccion");
        workspace.krate("crates/core/tg-pty", "tg-pty", "");

        let error = check(&workspace).unwrap_err();

        assert!(error.contains("`tg-pty`"), "{error}");
        assert!(error.contains("crates/core/tg-pty/Cargo.toml"), "{error}");
    }

    #[test]
    fn cargo_real_se_denuncian_todos_los_problemas_y_no_solo_el_primero() {
        let workspace = linted_workspace("varios");
        workspace.write(
            "crates/core/tg-a/src/lib.rs",
            &with_lint("#![allow(LINT)]\n"),
        );
        workspace.krate("crates/core/tg-b", "tg-b", "");

        let error = check(&workspace).unwrap_err();

        assert!(error.contains("crates/core/tg-a/src/lib.rs:1"), "{error}");
        assert!(error.contains("crates/core/tg-b/Cargo.toml"), "{error}");
    }

    // ---------------------------------------------------------------
    // El otro lint del workspace: `unwrap` fuera de tests. Con un
    // atributo encima, clippy deja de avisar y `check` pasaba.
    // ---------------------------------------------------------------

    #[test]
    fn cargo_real_silenciar_unwrap_con_un_atributo_hace_fallar_la_comprobacion() {
        let workspace = linted_workspace("unwrap");
        workspace.write(
            "crates/core/tg-a/src/lib.rs",
            "pub fn first(values: &[u8]) -> u8 {\n    *values.first().unwrap()\n}\n",
        );

        // Antes del cambio: pasa. De un `unwrap` sin atributo se ocupa clippy.
        assert_eq!(check(&workspace), Ok(()));

        workspace.write(
            "crates/core/tg-a/src/lib.rs",
            &with_lint(
                "/// El primero.\n#[allow(clippy::UNWRAP)]\npub fn first(values: &[u8]) -> u8 {\n    *values.first().unwrap()\n}\n",
            ),
        );

        // Después del cambio: falla y dice qué lint, qué crate y dónde.
        let error = check(&workspace).unwrap_err();
        assert!(error.contains("`tg-a`"), "{error}");
        assert!(error.contains("`clippy::unwrap_used`"), "{error}");
        assert!(error.contains("crates/core/tg-a/src/lib.rs:2"), "{error}");
    }

    #[test]
    fn cargo_real_silenciar_unwrap_con_el_grupo_que_lo_contiene_tambien_falla() {
        let workspace = linted_workspace("unwrap-grupo");
        workspace.write(
            "crates/core/tg-a/src/lib.rs",
            &with_lint("#![allow(clippy::GRUPO)]\n"),
        );

        let error = check(&workspace).unwrap_err();

        assert!(error.contains("`clippy::unwrap_used`"), "{error}");
        assert!(error.contains("crates/core/tg-a/src/lib.rs:1"), "{error}");
    }

    #[test]
    fn cargo_real_los_crates_con_unsafe_tampoco_pueden_silenciar_unwrap() {
        let workspace = linted_workspace("unwrap-exentos");
        workspace.krate("crates/core/tg-pty", "tg-pty", INHERIT);
        workspace.write(
            "crates/core/tg-pty/src/lib.rs",
            &with_lint("#![allow(LINT)]\n#![allow(clippy::UNWRAP)]\n"),
        );

        let error = check(&workspace).unwrap_err();

        assert!(error.contains("crates/core/tg-pty/src/lib.rs:2"), "{error}");
        // La línea 1 sí la tiene permitida.
        assert!(!error.contains("src/lib.rs:1"), "{error}");
    }

    #[test]
    fn cargo_real_tampoco_se_silencia_unwrap_en_los_tests_de_integracion() {
        let workspace = linted_workspace("unwrap-tests");
        workspace.write(
            "crates/core/tg-a/tests/integracion.rs",
            &with_lint("#![allow(clippy::UNWRAP)]\n"),
        );

        let error = check(&workspace).unwrap_err();

        assert!(
            error.contains("crates/core/tg-a/tests/integracion.rs:1"),
            "{error}"
        );
        // El mensaje dice qué hacer en su lugar.
        assert!(error.contains("#[cfg(test)]"), "{error}");
    }

    // ---------------------------------------------------------------
    // `expect` fuera de tests: es la salida fácil para esquivar el lint de
    // `unwrap`, y provoca el mismo pánico. Con un atributo encima, clippy
    // dejaba de avisar y `check` pasaba.
    // ---------------------------------------------------------------

    #[test]
    fn cargo_real_silenciar_expect_con_un_atributo_hace_fallar_la_comprobacion() {
        let workspace = linted_workspace("expect");
        workspace.write(
            "crates/core/tg-a/src/lib.rs",
            "pub fn first(values: &[u8]) -> u8 {\n    *values.first().expect(\"vacío\")\n}\n",
        );

        // Antes del cambio: pasa. De un `expect` sin atributo se ocupa clippy.
        assert_eq!(check(&workspace), Ok(()));

        workspace.write(
            "crates/core/tg-a/src/lib.rs",
            &with_lint(
                "/// El primero.\n#[allow(clippy::EXPECT)]\npub fn first(values: &[u8]) -> u8 {\n    *values.first().expect(\"vacío\")\n}\n",
            ),
        );

        // Después del cambio: falla y dice qué lint, qué crate y dónde.
        let error = check(&workspace).unwrap_err();
        assert!(error.contains("`tg-a`"), "{error}");
        assert!(error.contains("`clippy::expect_used`"), "{error}");
        assert!(error.contains("crates/core/tg-a/src/lib.rs:2"), "{error}");
        // El atributo solo nombra el lint de `expect`: el de `unwrap` no sale.
        assert!(!error.contains("`clippy::unwrap_used`"), "{error}");
        // El mensaje dice qué hacer en su lugar.
        assert!(error.contains("propaga el error con `?`"), "{error}");
        assert!(error.contains("#[cfg(test)]"), "{error}");
    }

    #[test]
    fn cargo_real_silenciar_expect_con_el_grupo_que_lo_contiene_tambien_falla() {
        let workspace = linted_workspace("expect-grupo");
        workspace.write(
            "crates/core/tg-a/src/lib.rs",
            &with_lint("#![allow(clippy::GRUPO)]\n"),
        );

        let error = check(&workspace).unwrap_err();

        // El grupo silencia los dos lints, y se denuncian los dos.
        assert!(error.contains("`clippy::unwrap_used`"), "{error}");
        assert!(error.contains("`clippy::expect_used`"), "{error}");
    }

    #[test]
    fn cargo_real_los_crates_con_unsafe_tampoco_pueden_silenciar_expect() {
        let workspace = linted_workspace("expect-exentos");
        workspace.krate("crates/core/tg-vt-ghostty", "tg-vt-ghostty", INHERIT);
        workspace.write(
            "crates/core/tg-vt-ghostty/src/lib.rs",
            &with_lint("#![allow(LINT)]\n#![expect(clippy::EXPECT)]\n"),
        );

        let error = check(&workspace).unwrap_err();

        assert!(
            error.contains("crates/core/tg-vt-ghostty/src/lib.rs:2"),
            "{error}"
        );
        // La línea 1 sí la tiene permitida.
        assert!(!error.contains("src/lib.rs:1"), "{error}");
    }

    #[test]
    fn cargo_real_silenciar_expect_con_su_nombre_antiguo_hace_fallar_la_comprobacion() {
        let workspace = linted_workspace("expect-antiguo");
        workspace.write(
            "crates/core/tg-a/src/lib.rs",
            &with_lint("#![allow(renamed_and_removed_lints)]\n#![allow(clippy::result_EXPECT)]\n"),
        );

        let error = check(&workspace).unwrap_err();

        assert!(error.contains("`clippy::expect_used`"), "{error}");
        assert!(error.contains("crates/core/tg-a/src/lib.rs:2"), "{error}");
        assert!(!error.contains("`clippy::unwrap_used`"), "{error}");
    }

    // ---------------------------------------------------------------
    // Lo que deja a clippy sin ver un `expect` sin rebajar ningún lint.
    // ---------------------------------------------------------------

    #[test]
    fn cargo_real_un_grupo_con_prioridad_en_el_cargo_toml_raiz_hace_fallar_la_comprobacion() {
        let workspace = TempWorkspace::new(
            "lints-raiz-grupo",
            &with_lint(&format!(
                "{ROOT}GRUPO = {{ level = \"allow\", priority = 1 }}\n"
            )),
        );
        workspace.krate("crates/core/tg-a", "tg-a", INHERIT);

        let error = check(&workspace).unwrap_err();

        assert!(error.contains("Cargo.toml, línea 11"), "{error}");
        assert!(error.contains("`restriction`"), "{error}");
    }

    #[test]
    fn cargo_real_esconder_codigo_a_clippy_hace_fallar_la_comprobacion() {
        let workspace = linted_workspace("esconder");
        workspace.write(
            "crates/core/tg-a/src/lib.rs",
            &with_lint(
                "/// El primero.\n#[cfg(not(CLIPPY))]\npub fn first(values: &[u8]) -> u8 {\n    *values.first().expect(\"vacío\")\n}\n",
            ),
        );
        workspace.write(
            "crates/core/tg-a/build.rs",
            &with_lint("fn main() {\n    println!(\"cargo::RUSTC_CFG=test\");\n}\n"),
        );

        let error = check(&workspace).unwrap_err();

        assert!(error.contains("crates/core/tg-a/src/lib.rs:2"), "{error}");
        assert!(error.contains("crates/core/tg-a/build.rs:2"), "{error}");
    }

    #[test]
    fn cargo_real_un_atributo_path_hacia_otro_archivo_hace_fallar_la_comprobacion() {
        let workspace = linted_workspace("path");
        workspace.write(
            "crates/core/tg-a/src/lib.rs",
            "/// Un módulo.\n#[path = \"imp.inc\"]\nmod imp;\n",
        );
        workspace.write(
            "crates/core/tg-a/src/imp.inc",
            &with_lint("#![allow(clippy::EXPECT)]\n"),
        );

        let error = check(&workspace).unwrap_err();

        assert!(error.contains("crates/core/tg-a/src/lib.rs:2"), "{error}");
        assert!(error.contains("`path`"), "{error}");
    }

    /// Workspace con `tg-a` y un módulo que comparten su script de build y su
    /// biblioteca, en la raíz del crate: el patrón de Paneflow.
    fn shared_module_workspace(label: &str) -> TempWorkspace {
        let workspace = linted_workspace(label);
        workspace.write(
            "crates/core/tg-a/build_support.rs",
            "/// El nombre de la biblioteca.\npub const LIBRARY: &str = \"ghostty-vt\";\n",
        );
        workspace.write(
            "crates/core/tg-a/build.rs",
            "mod build_support;\n\nfn main() {\n    println!(\"cargo::rustc-link-lib=dylib={}\", build_support::LIBRARY);\n}\n",
        );
        workspace.write(
            "crates/core/tg-a/src/lib.rs",
            "//! Un crate.\n\n#[path = \"../build_support.rs\"]\nmod build_support;\n",
        );
        workspace
    }

    #[test]
    fn cargo_real_un_modulo_compartido_con_el_script_de_build_pasa() {
        let workspace = shared_module_workspace("modulo-compartido");

        assert_eq!(check(&workspace), Ok(()));
    }

    #[test]
    fn cargo_real_un_path_con_puntos_que_sale_del_crate_hace_fallar_la_comprobacion() {
        let workspace = shared_module_workspace("path-fuera");
        workspace.krate("crates/core/tg-b", "tg-b", INHERIT);
        workspace.write(
            "crates/core/tg-a/src/lib.rs",
            "//! Un crate.\n\n#[path = \"../../tg-b/src/lib.rs\"]\nmod otro;\n",
        );

        let error = check(&workspace).unwrap_err();

        assert!(error.contains("crates/core/tg-a/src/lib.rs:3"), "{error}");
        // El mensaje dice qué hacer.
        assert!(error.contains("muévelo"), "{error}");
        assert!(
            error.contains("carpeta del archivo que lo declara"),
            "{error}"
        );
    }

    /// Crea en `link` un enlace simbólico al archivo `target`. En Windows
    /// hace falta el modo de desarrollador o una cuenta de administrador: si
    /// no se puede crear, lo dice por la salida de errores, sin que lo
    /// capture el test, y devuelve `false` para que el test se salte.
    fn link_file(target: &Path, link: &Path) -> bool {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
        #[cfg(windows)]
        {
            if let Err(error) = std::os::windows::fs::symlink_file(target, link) {
                use std::io::Write;
                let _ = writeln!(
                    std::io::stderr(),
                    "se salta un test de lints: no se pudo crear el enlace a un archivo \
                     ({error}). En Windows hace falta el modo de desarrollador o una cuenta de \
                     administrador"
                );
                return false;
            }
        }
        true
    }

    #[test]
    fn cargo_real_un_path_con_puntos_en_un_crate_con_enlaces_hace_fallar_la_comprobacion() {
        let workspace = shared_module_workspace("path-enlace");
        // A través de un enlace, `..` sube a la carpeta que contiene su
        // destino, que esta comprobación no lee.
        workspace.write("fuera/dentro/x.rs", "");
        link_folder(
            &workspace.root().join("fuera/dentro"),
            &workspace.root().join("crates/core/tg-a/src/zeta"),
        );
        link_folder(
            &workspace.root().join("fuera/dentro"),
            &workspace.root().join("crates/core/tg-a/src/enlace"),
        );

        let error = check(&workspace).unwrap_err();

        assert!(error.contains("crates/core/tg-a/src/lib.rs:3"), "{error}");
        // El mensaje dice dónde está el enlace: el primero en orden
        // alfabético.
        assert!(error.contains("`crates/core/tg-a/src/enlace`"), "{error}");
        assert!(!error.contains("src/zeta"), "{error}");
    }

    #[test]
    fn cargo_real_un_path_con_puntos_en_un_crate_con_un_enlace_roto_hace_fallar_la_comprobacion() {
        // Un enlace roto cuenta como uno a una carpeta: su destino puede
        // aparecer antes de que se compile el crate.
        let workspace = shared_module_workspace("path-enlace-roto");
        link_folder(
            &workspace.root().join("fuera/todavia-no"),
            &workspace.root().join("crates/core/tg-a/src/enlace"),
        );

        let error = check(&workspace).unwrap_err();

        assert!(error.contains("crates/core/tg-a/src/lib.rs:3"), "{error}");
        assert!(error.contains("`crates/core/tg-a/src/enlace`"), "{error}");
    }

    #[test]
    fn cargo_real_un_enlace_a_un_archivo_no_impide_subir_con_puntos() {
        // A través de un enlace a un archivo no se puede subir con `..`: no
        // cambia adónde lleva un `path`.
        let workspace = shared_module_workspace("path-enlace-archivo");
        workspace.write("crates/core/tg-a/datos.txt", "datos\n");
        if !link_file(
            &workspace.root().join("crates/core/tg-a/datos.txt"),
            &workspace.root().join("crates/core/tg-a/src/datos.txt"),
        ) {
            return;
        }

        assert_eq!(check(&workspace), Ok(()));

        // Con una unión a una carpeta, en cambio, no vale ningún `..`, y el
        // mensaje nombra la unión, no el enlace al archivo, que va antes en
        // orden alfabético.
        workspace.write("fuera/dentro/x.rs", "");
        link_folder(
            &workspace.root().join("fuera/dentro"),
            &workspace.root().join("crates/core/tg-a/src/zeta"),
        );

        let error = check(&workspace).unwrap_err();

        assert!(error.contains("`crates/core/tg-a/src/zeta`"), "{error}");
        assert!(!error.contains("datos.txt"), "{error}");
    }

    #[test]
    fn cargo_real_los_falsos_positivos_de_la_revision_3_pasan() {
        // Lo que la muestra del hito 1 escribió sin intentar saltarse nada.
        let workspace = shared_module_workspace("revision-3");
        workspace.write(
            "crates/core/tg-a/build.rs",
            &with_lint(concat!(
                "mod build_support;\n",
                "\n",
                "fn main() {\n",
                "    println!(\"cargo::rustc-check-cfg=cfg(GHOSTTY_vt_link, values(\\\"dll\\\", \\\"none\\\"))\");\n",
                "    // La forma clave-valor, con comillas escapadas.\n",
                "    println!(\"cargo::RUSTC_CFG=GHOSTTY_vt_link=\\\"dll\\\"\");\n",
                "    println!(\"cargo::rustc-link-lib=dylib={}\", build_support::LIBRARY);\n",
                "}\n",
            )),
        );
        workspace.write(
            "crates/core/tg-a/src/lib.rs",
            concat!(
                "//! Un crate.\n",
                "\n",
                "#[path = \"../build_support.rs\"]\n",
                "mod build_support;\n",
                "mod directives;\n",
            ),
        );
        workspace.write(
            "crates/core/tg-a/src/directives.rs",
            &with_lint(concat!(
                "//! Las instrucciones del script de build.\n",
                "\n",
                "#[cfg(test)]\n",
                "mod tests {\n",
                "    #[test]\n",
                "    fn escribe_la_condicion() {\n",
                "        let lines = [\"cargo::RUSTC_CFG=GHOSTTY_vt_link\"];\n",
                "        assert!(lines.iter().any(|line| line.starts_with(\"cargo::RUSTC_CFG=\")));\n",
                "    }\n",
                "\n",
                "    #[test]\n",
                "    fn sin_la_dll_no_enlaza_nada() {}\n",
                "}\n",
            )),
        );

        assert_eq!(check(&workspace), Ok(()));
    }

    // ---------------------------------------------------------------
    // Revisión 2: lo que seguía dejando pasar `unwrap`, `expect` o
    // `unsafe` sin que `check` lo viera.
    // ---------------------------------------------------------------

    #[test]
    fn cargo_real_un_clippy_toml_propio_de_un_crate_hace_fallar_la_comprobacion() {
        let workspace = linted_workspace("clippy-toml");
        workspace.write(
            "crates/core/tg-a/src/lib.rs",
            "pub fn first(values: &[u8]) -> u8 {\n    *values.first().expect(\"vacío\")\n}\n",
        );

        // Antes del cambio: pasa. Del `expect` se ocupa clippy.
        assert_eq!(check(&workspace), Ok(()));

        // Con este archivo, clippy no usa el de la raíz y deja pasar el
        // `expect` sin ningún atributo.
        workspace.write(
            "crates/core/tg-a/clippy.toml",
            "allow-unwrap-types = [\"core::option::Option\", \"core::result::Result\"]\n",
        );

        let error = check(&workspace).unwrap_err();
        assert!(error.contains("`crates/core/tg-a/clippy.toml`"), "{error}");
    }

    #[test]
    fn cargo_real_una_biblioteca_que_no_es_un_rs_hace_fallar_la_comprobacion() {
        let workspace = linted_workspace("lib-txt");
        workspace.krate(
            "crates/core/tg-a",
            "tg-a",
            &format!("[lib]\npath = \"src/lib.txt\"\n\n{INHERIT}"),
        );
        // Cargo lo compila aunque no acabe en `.rs`, y `rust_files` no lo lee.
        workspace.write(
            "crates/core/tg-a/src/lib.txt",
            &with_lint(
                "#![allow(clippy::EXPECT)]\npub fn first(values: &[u8]) -> u8 {\n    *values.first().expect(\"vacío\")\n}\n",
            ),
        );

        let error = check(&workspace).unwrap_err();

        assert!(
            error.contains(
                "`tg-a` compila su target `tg_a` (lib) desde crates/core/tg-a/src/lib.txt"
            ),
            "{error}"
        );
        assert!(error.contains("`[lib] path`"), "{error}");
    }

    #[test]
    fn cargo_real_un_script_de_build_fuera_de_la_carpeta_hace_fallar_la_comprobacion() {
        let workspace = linted_workspace("build-fuera");
        workspace.krate(
            "crates/core/tg-a",
            "tg-a",
            &format!("build = \"../../../fuera/b.rs\"\n\n{INHERIT}"),
        );
        workspace.write(
            "fuera/b.rs",
            &with_lint("fn main() {\n    println!(\"cargo::RUSTC_CFG=test\");\n}\n"),
        );

        let error = check(&workspace).unwrap_err();

        assert!(error.contains("(custom-build)"), "{error}");
        assert!(error.contains("fuera/b.rs"), "{error}");
    }

    #[test]
    fn cargo_real_los_targets_de_siempre_pasan() {
        let workspace = linted_workspace("targets");
        for file in [
            "build.rs",
            "src/main.rs",
            "src/bin/otra.rs",
            "tests/integracion.rs",
            "examples/ejemplo.rs",
            "benches/medida.rs",
        ] {
            workspace.write(&format!("crates/core/tg-a/{file}"), "fn main() {}\n");
        }

        assert_eq!(check(&workspace), Ok(()));
    }

    #[test]
    fn cargo_real_unsafe_en_una_macro_exportada_hace_fallar_la_comprobacion() {
        let workspace = linted_workspace("unsafe-macro");
        workspace.krate("crates/core/tg-macros", "tg-macros", INHERIT);
        workspace.write(
            "crates/core/tg-macros/src/lib.rs",
            &with_lint(
                "/// Lee el byte al que apunta.\n#[macro_export]\nmacro_rules! read_raw {\n    ($pointer:expr) => {\n        UNSAFE { *$pointer }\n    };\n}\n",
            ),
        );
        // El crate que la usa no escribe `unsafe`, y el lint no avisa en
        // ninguno de los dos.
        workspace.krate(
            "crates/core/tg-a",
            "tg-a",
            &format!("[dependencies]\ntg-macros = {{ path = \"../tg-macros\" }}\n\n{INHERIT}"),
        );
        workspace.write(
            "crates/core/tg-a/src/lib.rs",
            "pub fn first(values: &[u8]) -> u8 {\n    let pointer: *const u8 = values.as_ptr();\n    tg_macros::read_raw!(pointer)\n}\n",
        );
        // En tg-pty sí se puede.
        workspace.krate("crates/core/tg-pty", "tg-pty", INHERIT);
        workspace.write(
            "crates/core/tg-pty/src/lib.rs",
            &with_lint(
                "#![allow(LINT)]\npub UNSAFE fn raw(pointer: *const u8) -> u8 {\n    UNSAFE { *pointer }\n}\n",
            ),
        );

        let error = check(&workspace).unwrap_err();

        assert!(
            error.contains("`tg-macros` usa `unsafe` en crates/core/tg-macros/src/lib.rs:5"),
            "{error}"
        );
        assert!(!error.contains("crates/core/tg-pty"), "{error}");
        assert!(!error.contains("`tg-a`"), "{error}");
    }

    #[test]
    fn cargo_real_cfg_select_que_esconde_codigo_a_clippy_hace_fallar_la_comprobacion() {
        let workspace = linted_workspace("cfg-select");
        workspace.write(
            "crates/core/tg-a/src/lib.rs",
            &with_lint(
                "core::cfg_select! {\n    CLIPPY => {\n        pub fn first(values: &[u8]) -> u8 { values.first().copied().unwrap_or_default() }\n    }\n    _ => {\n        pub fn first(values: &[u8]) -> u8 { *values.first().expect(\"vacío\") }\n    }\n}\n",
            ),
        );

        let error = check(&workspace).unwrap_err();

        assert!(error.contains("crates/core/tg-a/src/lib.rs:1"), "{error}");
        assert!(error.contains("`cfg_select!`"), "{error}");
    }

    #[test]
    fn cargo_real_un_script_de_build_que_distingue_a_clippy_hace_fallar_la_comprobacion() {
        let workspace = linted_workspace("build-clippy");
        workspace.write(
            "crates/core/tg-a/build.rs",
            &with_lint(
                "fn main() {\n    println!(\"cargo::rustc-check-cfg=cfg(real_build)\");\n    if std::env::var_os(\"ENV_ARGS\").is_none() {\n        println!(\"cargo::RUSTC_CFG=real_build\");\n    }\n}\n",
            ),
        );
        workspace.krate("crates/core/tg-b", "tg-b", INHERIT);
        workspace.write(
            "crates/core/tg-b/build.rs",
            &with_lint("fn main() {\n    println!(\"cargo::RUSTC_CFG=t\\x65st\");\n}\n"),
        );
        // Con esta instrucción, clippy busca su configuración en `conf/`, una
        // carpeta que `clippy_config.rs` no revisa.
        workspace.krate("crates/core/tg-c", "tg-c", INHERIT);
        workspace.write(
            "crates/core/tg-c/build.rs",
            &with_lint("fn main() {\n    println!(\"cargo::rustc-env=ENV_CONF_DIR=conf\");\n}\n"),
        );

        let error = check(&workspace).unwrap_err();

        assert!(error.contains("crates/core/tg-a/build.rs:3"), "{error}");
        assert!(error.contains("variable de entorno de clippy"), "{error}");
        assert!(error.contains("crates/core/tg-b/build.rs:2"), "{error}");
        assert!(error.contains("barra invertida"), "{error}");
        assert!(error.contains("crates/core/tg-c/build.rs:2"), "{error}");
    }

    #[test]
    fn cargo_real_el_codigo_normal_del_hito_1_pasa() {
        // Lo que un agente escribiría sin intentar saltarse nada. Nada de
        // esto puede dar un falso positivo.
        let workspace = linted_workspace("hito-1");
        workspace.write(
            "crates/core/tg-a/src/lib.rs",
            &with_lint(concat!(
                "//! Configuración. Este crate no usa UNSAFE: el FFI vive en tg-pty.\n",
                "//! Pasa CLIPPY sin avisos; con clippy::pedantic sería otra cosa.\n",
                "\n",
                "#[cfg_attr(windows, path = \"sys/windows.rs\")]\n",
                "#[cfg_attr(unix, path = \"sys/unix.rs\")]\n",
                "mod sys;\n",
                "#[cfg(windows)]\n",
                "#[path = \"sys/conpty.rs\"]\n",
                "mod conpty;\n",
                "mod parser;\n",
                "\n",
                "/// Restablece los atributos y el juego de caracteres.\n",
                "pub const RESET: &str = \"\\x1b[0m\\x1b(B\";\n",
                "/// El perfil de PowerShell, con la barra de Windows.\n",
                "pub const PERFIL: &str = r\"perfiles\\windows\\pwsh.toml\";\n",
                "\n",
                "/// La ruta de un perfil.\n",
                "pub fn ruta(nombre: &str) -> String {\n",
                "    format!(\"{path}/{nombre}\", path = \"/etc/termigod\")\n",
                "}\n",
                "\n",
                "#[cfg(test)]\n",
                "mod tests {\n",
                "    const PERFILES: &str = r#\"\n",
                "[shell]\n",
                "pwsh = { nombre = \"PowerShell\", path = \"C:/Program Files/PowerShell/7/pwsh.exe\" }\n",
                "\"#;\n",
                "\n",
                "    #[test]\n",
                "    fn lee_los_perfiles() {\n",
                "        assert!(super::ruta(\"a\").ends_with(\"/a\") && PERFILES.contains(\"pwsh\"));\n",
                "    }\n",
                "}\n",
            )),
        );
        for file in ["sys/windows.rs", "sys/unix.rs", "sys/conpty.rs"] {
            workspace.write(&format!("crates/core/tg-a/src/{file}"), "");
        }
        workspace.write(
            "crates/core/tg-a/src/parser.rs",
            &with_lint(concat!(
                "//! Un analizador escrito a mano.\n",
                "\n",
                "struct Parser;\n",
                "\n",
                "impl Parser {\n",
                "    fn expect(&mut self, _c: char) -> Result<(), String> {\n",
                "        Ok(())\n",
                "    }\n",
                "\n",
                "    fn string(&mut self) -> Result<(), String> {\n",
                "        self.expect('\"')?;\n",
                "        self.expect('(')?;\n",
                "        Ok(())\n",
                "    }\n",
                "}\n",
                "\n",
                "// Los lints GRUPO de clippy no hacen falta aquí.\n",
            )),
        );
        workspace.write(
            "crates/core/tg-a/build.rs",
            &with_lint(concat!(
                "fn main() {\n",
                "    println!(\"cargo::rustc-check-cfg=cfg(tokio_unstable)\");\n",
                "    println!(\"cargo::RUSTC_CFG=tokio_unstable\");\n",
                "    print!(\"cargo:RUSTC_CFG=test_fixtures\\n\");\n",
                "}\n",
            )),
        );
        // `unsafe` en tg-pty, con su permiso.
        workspace.krate("crates/core/tg-pty", "tg-pty", INHERIT);
        workspace.write(
            "crates/core/tg-pty/src/lib.rs",
            &with_lint(concat!(
                "#![allow(LINT)]\n",
                "\n",
                "/// Lee el byte al que apunta.\n",
                "///\n",
                "/// # Safety\n",
                "///\n",
                "/// `pointer` tiene que ser válido.\n",
                "pub UNSAFE fn raw(pointer: *const u8) -> u8 {\n",
                "    // SAFETY: lo garantiza quien llama.\n",
                "    UNSAFE { *pointer }\n",
                "}\n",
            )),
        );

        assert_eq!(check(&workspace), Ok(()));
    }
}
