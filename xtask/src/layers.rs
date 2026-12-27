//! Comprobación de capas sobre la salida de `cargo metadata`.
//!
//! Reglas (de `docs/plan.md`, "Reglas de dependencia"):
//!
//! 1. Todo miembro del workspace vive exactamente en `crates/core/<nombre>`,
//!    `crates/ui/<nombre>`, `crates/bins/<nombre>` o `xtask`. La capa de un
//!    crate la decide esa carpeta, no su nombre, así que un crate en
//!    cualquier otro sitio no tendría reglas.
//! 2. Todo el código local del árbol de dependencias es miembro del
//!    workspace. Una dependencia por ruta a una carpeta que no lo es (una de
//!    `exclude`, o de fuera del repositorio) se compila con quien la usa,
//!    pero ni clippy ni la comprobación de lints la revisan.
//! 3. Ningún crate bajo `crates/core/` puede tener GPUI en su árbol de
//!    dependencias, ni directa ni indirectamente.
//! 4. Ningún crate bajo `crates/core/` puede depender de un crate bajo
//!    `crates/ui/`. Al revés sí: `ui` depende de `core`.
//!
//! Cuenta como GPUI un paquete llamado `gpui`, `gpui-*` o `gpui_*`, y también
//! un paquete con cualquier otro nombre cuya biblioteca se llame así: cargo
//! deja renombrarla con `[lib] name`, y es el nombre que usa el código. Esos
//! nombres se comparan sin distinguir mayúsculas y con `-` y `_` como
//! iguales. Dos listas ajustan la regla: `GPUI_FAMILY_ALLOWED_IN_CORE`,
//! paquetes de la familia que el núcleo sí puede usar, y
//! `GPUI_PLATFORM_PACKAGES`, paquetes de plataforma de GPUI que cuentan
//! aunque no se llamen `gpui`.
//!
//! Una excepción de `GPUI_FAMILY_ALLOWED_IN_CORE` no vale solo por el nombre
//! del paquete. El nombre tiene que ser exacto, la biblioteca tiene que
//! llamarse como la del paquete real y cargo tiene que decir que el paquete
//! viene de crates.io. Un paquete con nombre de excepción al que le falle
//! algo de eso cuenta como GPUI.
//!
//! Se mira el árbol completo: dependencias normales, de build y de test, de
//! todas las plataformas y con todas las features activadas. Así una
//! dependencia prohibida no puede esconderse tras una feature opcional ni
//! tras un `cfg` de otro sistema operativo.
//!
//! Lo que esto no ve: un GPUI copiado con otro nombre de paquete y otro
//! nombre de biblioteca, ni un crates.io sustituido por una carpeta o por
//! otro registro en la configuración de cargo (ver `CRATES_IO_SOURCE`; en la
//! raíz del repositorio lo rechaza otro paso de `check`). La regla va por
//! nombres y por la procedencia que declara cargo, no por contenido.

use std::collections::{HashMap, VecDeque};
use std::ffi::OsStr;
use std::fmt;
use std::path::Path;

use crate::metadata::{self, Metadata, Package, Target};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Layer {
    Core,
    Ui,
    /// Binarios: solo cableado. Sin reglas de capa propias.
    Bins,
    /// El propio `xtask`. Sin reglas de capa propias.
    Xtask,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rule {
    GpuiInCore,
    CoreDependsOnUi,
}

/// Una regla rota, con lo que hace falta para encontrarla.
#[derive(Debug, PartialEq, Eq)]
enum Violation {
    /// Un crate de `crates/core/` llega a una dependencia que tiene prohibida.
    ForbiddenDependency {
        /// Nombre del crate de `crates/core/` que rompe la regla.
        krate: String,
        rule: Rule,
        /// Paquetes desde `krate` hasta la dependencia prohibida.
        chain: Vec<String>,
    },
    /// Un miembro del workspace vive fuera de las carpetas que tienen reglas.
    OutsideLayout {
        krate: String,
        /// Carpeta del crate vista desde la raíz del workspace.
        folder: String,
    },
    /// Un crate del workspace depende de código local que no es miembro.
    LocalOutsideWorkspace {
        /// Nombre del paquete local.
        krate: String,
        folder: String,
        /// Paquetes desde el primer miembro que llega a él hasta `krate`.
        chain: Vec<String>,
    },
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ForbiddenDependency { krate, rule, chain } => {
                let reason = match rule {
                    Rule::GpuiInCore => "no puede tener GPUI en su árbol de dependencias",
                    Rule::CoreDependsOnUi => "no puede depender de un crate de crates/ui",
                };
                write!(
                    f,
                    "`{krate}` está en crates/core y {reason}. Camino: {}",
                    chain.join(" -> ")
                )
            }
            Self::OutsideLayout { krate, folder } => {
                let place = if folder.is_empty() {
                    "la raíz del workspace"
                } else {
                    folder
                };
                write!(
                    f,
                    "`{krate}` está en {place}, donde ninguna regla de capas lo alcanza. \
                     Un crate del workspace tiene que estar en crates/core/<nombre>, \
                     crates/ui/<nombre>, crates/bins/<nombre> o xtask"
                )
            }
            Self::LocalOutsideWorkspace {
                krate,
                folder,
                chain,
            } => write!(
                f,
                "`{krate}` es código local ({folder}) y no es miembro del workspace, así que \
                 ni clippy ni la comprobación de lints lo revisan. Camino: {}. \
                 Hazlo miembro del workspace o quita la dependencia",
                chain.join(" -> ")
            ),
        }
    }
}

/// Resultado de analizar un workspace.
#[derive(Debug, PartialEq, Eq)]
struct Report {
    core_crates: usize,
    ui_crates: usize,
    violations: Vec<Violation>,
}

/// Comprueba las capas del workspace de `manifest_path` e imprime el resultado.
/// Devuelve `Err` con la lista de infracciones si hay alguna.
pub fn run(cargo: &OsStr, manifest_path: &Path) -> Result<(), String> {
    let report = check_manifest(cargo, manifest_path)?;
    if report.violations.is_empty() {
        println!(
            "capas: {} en crates/core, {} en crates/ui, sin infracciones",
            report.core_crates, report.ui_crates
        );
        return Ok(());
    }
    let mut message = format!(
        "la comprobación de capas encontró {} infracción(es):",
        report.violations.len()
    );
    for violation in &report.violations {
        message.push_str("\n  - ");
        message.push_str(&violation.to_string());
    }
    Err(message)
}

fn check_manifest(cargo: &OsStr, manifest_path: &Path) -> Result<Report, String> {
    analyze(&metadata::load(cargo, manifest_path)?)
}

fn analyze(metadata: &Metadata) -> Result<Report, String> {
    let resolve = metadata
        .resolve
        .as_ref()
        .ok_or("`cargo metadata` no devolvió el grafo de dependencias (`resolve`)")?;

    let packages: HashMap<&str, &Package> = metadata
        .packages
        .iter()
        .map(|package| (package.id.as_str(), package))
        .collect();
    let edges: HashMap<&str, &[String]> = resolve
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node.dependencies.as_slice()))
        .collect();

    let describe = |id: &str| match packages.get(id) {
        Some(package) => describe_package(package),
        None => id.to_owned(),
    };
    let folder_of = |package: &Package| {
        let folder = package.manifest_path.parent().unwrap_or(Path::new(""));
        metadata.relative(folder)
    };

    // `members` viene ordenado por nombre, y los demás recorridos también se
    // ordenan, así que el informe sale igual en cada ejecución.
    let members = metadata.members()?;
    let mut violations = Vec::new();

    // Regla 1: cada miembro, en una carpeta que tenga capa. Los que no la
    // tienen se denuncian aquí; sin capa no entran en las reglas 3 y 4.
    let mut layers: HashMap<&str, Layer> = HashMap::new();
    let mut core_crates: Vec<&Package> = Vec::new();
    for package in &members {
        match layer_of(&metadata.workspace_root, &package.manifest_path) {
            Some(layer) => {
                layers.insert(package.id.as_str(), layer);
                if layer == Layer::Core {
                    core_crates.push(package);
                }
            }
            None => violations.push(Violation::OutsideLayout {
                krate: package.name.clone(),
                folder: folder_of(package),
            }),
        }
    }
    let ui_crates = layers.values().filter(|layer| **layer == Layer::Ui).count();

    // Regla 2: todo el código local es miembro del workspace. Una denuncia
    // por paquete, con el camino desde el primer miembro que llega a él.
    let mut strays: Vec<&Package> = metadata
        .packages
        .iter()
        .filter(|package| package.source.is_none())
        .filter(|package| !metadata.workspace_members.contains(&package.id))
        .collect();
    strays.sort_by(|a, b| (&a.name, &a.manifest_path).cmp(&(&b.name, &b.manifest_path)));
    for stray in strays {
        let chain = members
            .iter()
            .find_map(|member| shortest_chain(&member.id, &edges, |id| id == stray.id));
        violations.push(Violation::LocalOutsideWorkspace {
            krate: stray.name.clone(),
            folder: folder_of(stray),
            chain: match chain {
                Some(chain) => chain.into_iter().map(describe).collect(),
                // `cargo metadata` solo lista paquetes que algún miembro usa;
                // si aun así no hay camino, se denuncia igual.
                None => vec![stray.name.clone()],
            },
        });
    }

    let leads_to_gpui = |id: &str| packages.get(id).is_some_and(|p| is_gpui_package(p));
    let leads_to_ui = |id: &str| layers.get(id) == Some(&Layer::Ui);

    // Reglas 3 y 4.
    for krate in &core_crates {
        let mut check = |rule: Rule, is_forbidden: &dyn Fn(&str) -> bool| {
            if let Some(chain) = shortest_chain(&krate.id, &edges, is_forbidden) {
                violations.push(Violation::ForbiddenDependency {
                    krate: krate.name.clone(),
                    rule,
                    chain: chain.into_iter().map(describe).collect(),
                });
            }
        };
        check(Rule::GpuiInCore, &leads_to_gpui);
        check(Rule::CoreDependsOnUi, &leads_to_ui);
    }

    Ok(Report {
        core_crates: core_crates.len(),
        ui_crates,
        violations,
    })
}

/// Capa de un crate según dónde está su `Cargo.toml` dentro del workspace, o
/// `None` si no está en ninguno de los sitios admitidos.
///
/// La ubicación tiene que ser exacta: `crates/core/<nombre>/Cargo.toml`, ni un
/// nivel más ni uno menos. Así la carpeta dice sin ambigüedad qué crate es y
/// en qué capa está.
fn layer_of(workspace_root: &Path, manifest_path: &Path) -> Option<Layer> {
    let relative = manifest_path.strip_prefix(workspace_root).ok()?;
    let parts: Vec<&OsStr> = relative.components().map(|part| part.as_os_str()).collect();
    // Sin distinguir mayúsculas: en Windows y macOS `Crates/Core` es la misma carpeta.
    let is = |part: &OsStr, name: &str| part.eq_ignore_ascii_case(name);
    match parts.as_slice() {
        [crates, layer, _krate, _manifest] if is(crates, "crates") => {
            if is(layer, "core") {
                Some(Layer::Core)
            } else if is(layer, "ui") {
                Some(Layer::Ui)
            } else if is(layer, "bins") {
                Some(Layer::Bins)
            } else {
                None
            }
        }
        [xtask, _manifest] if is(xtask, "xtask") => Some(Layer::Xtask),
        _ => None,
    }
}

/// Paquetes de la familia GPUI que sí pueden estar en el árbol de un crate de
/// `crates/core`: las utilidades de Zed sin interfaz y con licencia
/// Apache-2.0 que `docs/plan.md` da por reutilizables, y lo que ellas usan.
///
/// Cada excepción es una pareja exacta: el nombre del paquete y el de su
/// biblioteca, como están publicados en crates.io en la versión 0.3.14. Y
/// solo vale si el paquete viene de crates.io (ver `CRATES_IO_SOURCE`). Un
/// paquete que lleve uno de estos nombres y no cumpla lo demás cuenta como
/// GPUI: ver `exception_flaws`.
///
/// Una excepción no tapa lo que el paquete traiga debajo: sus dependencias
/// se siguen revisando.
const GPUI_FAMILY_ALLOWED_IN_CORE: [(&str, &str); 5] = [
    ("gpui-pre-sum-tree", "sum_tree"),
    ("gpui-pre-collections", "collections"),
    ("gpui-pre-util", "gpui_util"),
    // Estos dos los necesita `gpui-pre-sum-tree`.
    ("gpui-pre-ztracing", "ztracing"),
    ("gpui-pre-ztracing-macro", "ztracing_macro"),
];

/// Lo que `cargo metadata` pone en `source` a un paquete de crates.io. Es lo
/// que dan cargo 1.98 y 1.100 con su configuración por defecto. La comparación es
/// exacta: otro registro, un repositorio de git o código local no valen.
///
/// Lo que esto no ve: un crates.io sustituido. Si la configuración de cargo
/// lo cambia por una carpeta o por otro registro (`[source.crates-io]` con
/// `replace-with`, que es lo que hace `cargo vendor`), cargo sigue poniendo
/// aquí crates.io. En `cargo metadata` solo cambia la carpeta de la que se
/// lee el paquete (`manifest_path`), y esta comprobación no la mira. Los
/// tests de este archivo usan justo ese mecanismo para no necesitar red.
///
/// En la raíz del repositorio, el paso "configuración de cargo" de
/// `cargo xtask check` rechaza ese cambio (ver `cargo_config.rs`). Siguen
/// sin verse la configuración de fuera del repositorio y las variables de
/// entorno.
const CRATES_IO_SOURCE: &str = "registry+https://github.com/rust-lang/crates.io-index";

/// Paquetes que GPUI usa para hablar con el sistema (fuentes, captura de
/// pantalla, entrada de texto en X11) y que no llevan `gpui` en el nombre.
/// En `crates/core` cuentan como GPUI.
const GPUI_PLATFORM_PACKAGES: [&str; 3] = ["zed-font-kit", "zed-scap", "zed-xim"];

/// Por qué un paquete cuenta como GPUI.
#[derive(Debug, PartialEq, Eq)]
enum GpuiKind<'a> {
    /// Por el nombre del paquete.
    Name,
    /// Por el nombre de su biblioteca; el paquete se llama de otra forma.
    Library(&'a str),
    /// Es una dependencia de plataforma de GPUI.
    Platform,
    /// Lleva el nombre de una excepción, pero no vale como excepción.
    BrokenException(Vec<ExceptionFlaw<'a>>),
}

/// Lo que le falla a un paquete con nombre de excepción para valer como tal.
#[derive(Debug, PartialEq, Eq)]
enum ExceptionFlaw<'a> {
    /// No viene de crates.io. Lleva de dónde viene; `None` es código local.
    NotFromCratesIo(Option<&'a str>),
    /// Sus bibliotecas (`found`) no son la única que tiene el paquete real
    /// (`expected`).
    WrongLibrary {
        expected: &'static str,
        found: Vec<&'a str>,
    },
}

impl fmt::Display for ExceptionFlaw<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFromCratesIo(Some(source)) => {
                write!(f, "no viene de crates.io, sino de `{source}`")
            }
            Self::NotFromCratesIo(None) => write!(f, "no viene de crates.io, es código local"),
            Self::WrongLibrary { expected, found } => match found.as_slice() {
                [] => write!(
                    f,
                    "no tiene biblioteca y la del paquete real es `{expected}`"
                ),
                [library] => write!(
                    f,
                    "su biblioteca es `{library}` y la del paquete real es `{expected}`"
                ),
                several => write!(
                    f,
                    "tiene varias bibliotecas (`{}`) y el paquete real solo tiene `{expected}`",
                    several.join("`, `")
                ),
            },
        }
    }
}

/// Un nombre en la forma en que se compara: en minúsculas y con `_` donde
/// haya `-`.
///
/// Para cargo `GPUI` y `gpui` son paquetes distintos, y `zed_scap` y
/// `zed-scap` también. Aquí se igualan: ante una variante de un nombre
/// prohibido, mejor prohibir de más.
pub(crate) fn normalized(name: &str) -> String {
    name.to_lowercase().replace('-', "_")
}

/// GPUI y su familia, por nombre: `gpui`, `gpui-component`, `gpui_macros`,
/// `GPUI`... Vale para nombres de paquete y de biblioteca.
fn is_gpui(name: &str) -> bool {
    let name = normalized(name);
    name == "gpui" || name.starts_with("gpui_")
}

/// Por qué `package` cuenta como GPUI, o `None` si no cuenta.
fn gpui_kind(package: &Package) -> Option<GpuiKind<'_>> {
    let name = package.name.as_str();
    // El nombre de una excepción se compara tal cual: ante una variante,
    // mejor permitir de menos.
    let exception = GPUI_FAMILY_ALLOWED_IN_CORE
        .into_iter()
        .find(|(allowed, _)| *allowed == name);
    if let Some((_, library)) = exception {
        let flaws = exception_flaws(package, library);
        return (!flaws.is_empty()).then_some(GpuiKind::BrokenException(flaws));
    }
    let is_platform = GPUI_PLATFORM_PACKAGES
        .iter()
        .any(|platform| normalized(platform) == normalized(name));
    if is_platform {
        Some(GpuiKind::Platform)
    } else if is_gpui(name) {
        Some(GpuiKind::Name)
    } else {
        gpui_library(package).map(GpuiKind::Library)
    }
}

/// Lo que le falla a `package`, que lleva el nombre de una excepción, para
/// valer como tal; vacío si vale. `library` es la biblioteca del paquete
/// real.
///
/// El nombre solo no basta: cargo deja llamar `gpui` a la biblioteca de un
/// paquete que se llame de cualquier forma, y deja traer un paquete con el
/// mismo nombre de otro registro, de git o de una carpeta.
fn exception_flaws<'a>(package: &'a Package, library: &'static str) -> Vec<ExceptionFlaw<'a>> {
    let mut flaws = Vec::new();
    let source = package.source.as_deref();
    if source != Some(CRATES_IO_SOURCE) {
        flaws.push(ExceptionFlaw::NotFromCratesIo(source));
    }
    let found = libraries(package);
    if found != [library] {
        flaws.push(ExceptionFlaw::WrongLibrary {
            expected: library,
            found,
        });
    }
    flaws
}

fn is_gpui_package(package: &Package) -> bool {
    gpui_kind(package).is_some()
}

/// Nombres de las bibliotecas del paquete. Cargo admite una como mucho.
pub(crate) fn libraries(package: &Package) -> Vec<&str> {
    package
        .targets
        .iter()
        .filter(|target| is_library(target))
        .map(|target| target.name.as_str())
        .collect()
}

/// Nombre de la biblioteca del paquete, si es de la familia GPUI.
fn gpui_library(package: &Package) -> Option<&str> {
    libraries(package).into_iter().find(|name| is_gpui(name))
}

/// Un target del que otro crate puede depender: biblioteca o macros.
///
/// Se define por lo que no es. `kind` puede valer `lib`, `rlib`, `dylib`,
/// `cdylib`, `staticlib` o `proc-macro`, y ante un valor nuevo es mejor
/// tratarlo como biblioteca que dejarlo pasar.
fn is_library(target: &Target) -> bool {
    const NOT_LIBRARIES: [&str; 5] = ["bin", "example", "test", "bench", "custom-build"];
    target
        .kind
        .iter()
        .any(|kind| !NOT_LIBRARIES.contains(&kind.as_str()))
}

/// Nombre de un paquete para el camino de una infracción. Si cuenta como
/// GPUI por algo que su nombre no deja ver, lo dice: sin eso el camino no se
/// entiende.
fn describe_package(package: &Package) -> String {
    let name = &package.name;
    match gpui_kind(package) {
        Some(GpuiKind::Library(library)) => format!("{name} (biblioteca `{library}`)"),
        Some(GpuiKind::Platform) => format!("{name} (dependencia de plataforma de GPUI)"),
        Some(GpuiKind::BrokenException(flaws)) => {
            let flaws: Vec<String> = flaws.iter().map(ToString::to_string).collect();
            format!("{name} (no vale como excepción: {})", flaws.join("; "))
        }
        Some(GpuiKind::Name) | None => name.clone(),
    }
}

/// Busca la dependencia prohibida más cercana a `start` y devuelve el camino
/// de identificadores desde `start` hasta ella, o `None` si no hay ninguna.
///
/// Recorre el grafo por niveles (primero las dependencias directas, luego las
/// de estas...), así que el camino devuelto es el más corto.
fn shortest_chain<'a>(
    start: &'a str,
    edges: &HashMap<&'a str, &'a [String]>,
    is_forbidden: impl Fn(&str) -> bool,
) -> Option<Vec<&'a str>> {
    // Para cada paquete ya visto, desde cuál se llegó a él.
    let mut reached_from: HashMap<&str, &str> = HashMap::new();
    let mut pending = VecDeque::from([start]);

    while let Some(current) = pending.pop_front() {
        let dependencies = edges.get(current).copied().unwrap_or_default();
        for next in dependencies.iter().map(String::as_str) {
            if next == start || reached_from.contains_key(next) {
                continue;
            }
            reached_from.insert(next, current);
            if is_forbidden(next) {
                let mut chain = vec![next];
                let mut cursor = next;
                while let Some(&previous) = reached_from.get(cursor) {
                    chain.push(previous);
                    cursor = previous;
                }
                chain.reverse();
                return Some(chain);
            }
            pending.push_back(next);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::{Node, Resolve};
    use crate::testing::{GIT_URL, TempWorkspace, cargo};
    use std::path::PathBuf;

    // ---------------------------------------------------------------
    // Tests con un grafo escrito a mano: rápidos, sin tocar el disco.
    // ---------------------------------------------------------------

    /// Un miembro del workspace: (nombre, carpeta, dependencias directas).
    type Member<'a> = (&'a str, &'a str, &'a [&'a str]);
    /// Un paquete externo: (nombre, dependencias directas).
    type External<'a> = (&'a str, &'a [&'a str]);

    /// Lo que `cargo metadata` pone en `source` a un paquete de crates.io.
    /// Está escrito aquí aparte, sin tomarlo de la comprobación, para que un
    /// error en uno de los dos sitios no pase desapercibido.
    const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";

    /// Las cinco utilidades permitidas como están publicadas en crates.io,
    /// versión 0.3.14: (paquete, biblioteca).
    const REAL_UTILITIES: [(&str, &str); 5] = [
        ("gpui-pre-sum-tree", "sum_tree"),
        ("gpui-pre-collections", "collections"),
        ("gpui-pre-util", "gpui_util"),
        ("gpui-pre-ztracing", "ztracing"),
        ("gpui-pre-ztracing-macro", "ztracing_macro"),
    ];

    fn target(name: &str, kind: &str) -> Target {
        Target {
            name: name.to_owned(),
            kind: vec![kind.to_owned()],
            // La comprobación de capas no lo mira.
            src_path: PathBuf::from("src/lib.rs"),
        }
    }

    /// Construye el `Metadata` de un workspace inventado. Cada paquete usa su
    /// nombre como identificador y tiene una biblioteca que se llama como él.
    fn workspace(members: &[Member], externals: &[External]) -> Metadata {
        let root = PathBuf::from("/ws");
        let mut packages = Vec::new();
        let mut nodes = Vec::new();
        let mut add = |name: &str, folder: PathBuf, dependencies: &[&str]| {
            // Lo que cuelga de la raíz del workspace es código local; el
            // resto viene de crates.io.
            let source = (!folder.starts_with(&root)).then(|| CRATES_IO.to_owned());
            packages.push(Package {
                id: name.to_owned(),
                name: name.to_owned(),
                source,
                manifest_path: folder.join("Cargo.toml"),
                targets: vec![target(&name.replace('-', "_"), "lib")],
            });
            nodes.push(Node {
                id: name.to_owned(),
                dependencies: dependencies.iter().map(|d| (*d).to_owned()).collect(),
            });
        };
        for (name, folder, dependencies) in members {
            add(name, root.join(folder), dependencies);
        }
        for (name, dependencies) in externals {
            add(name, PathBuf::from("/registry").join(name), dependencies);
        }
        Metadata {
            packages,
            workspace_members: members.iter().map(|m| m.0.to_owned()).collect(),
            workspace_root: root,
            resolve: Some(Resolve { nodes }),
        }
    }

    fn violation(krate: &str, rule: Rule, chain: &[&str]) -> Violation {
        Violation::ForbiddenDependency {
            krate: krate.to_owned(),
            rule,
            chain: chain.iter().map(|name| (*name).to_owned()).collect(),
        }
    }

    #[test]
    fn ui_puede_depender_de_core_y_de_gpui() {
        let metadata = workspace(
            &[
                ("tg-types", "crates/core/tg-types", &[]),
                ("tg-core", "crates/core/tg-core", &["tg-types", "serde"]),
                ("tg-ui", "crates/ui/tg-ui", &["tg-core", "gpui"]),
                ("tg-app", "crates/bins/tg-app", &["tg-ui", "tg-core"]),
                ("xtask", "xtask", &["serde"]),
            ],
            &[
                ("gpui", &["gpui-macros"]),
                ("gpui-macros", &[]),
                ("serde", &[]),
            ],
        );

        let report = analyze(&metadata).unwrap();

        assert_eq!(report.violations, vec![]);
        assert_eq!((report.core_crates, report.ui_crates), (2, 1));
    }

    #[test]
    fn core_con_gpui_directo_falla() {
        let metadata = workspace(
            &[("tg-core", "crates/core/tg-core", &["gpui"])],
            &[("gpui", &[])],
        );

        let report = analyze(&metadata).unwrap();

        assert_eq!(
            report.violations,
            vec![violation("tg-core", Rule::GpuiInCore, &["tg-core", "gpui"])]
        );
    }

    #[test]
    fn core_con_gpui_indirecto_falla_y_muestra_el_camino_mas_corto() {
        let metadata = workspace(
            &[
                ("tg-term", "crates/core/tg-term", &["tg-vt", "largo"]),
                ("tg-vt", "crates/core/tg-vt", &["widgets"]),
            ],
            &[
                ("widgets", &["gpui"]),
                ("largo", &["mas-largo"]),
                ("mas-largo", &["widgets"]),
                ("gpui", &[]),
            ],
        );

        let report = analyze(&metadata).unwrap();

        assert_eq!(
            report.violations,
            vec![
                violation(
                    "tg-term",
                    Rule::GpuiInCore,
                    &["tg-term", "tg-vt", "widgets", "gpui"]
                ),
                violation("tg-vt", Rule::GpuiInCore, &["tg-vt", "widgets", "gpui"]),
            ]
        );
    }

    #[test]
    fn core_que_depende_de_ui_falla_aunque_no_haya_gpui() {
        let metadata = workspace(
            &[
                ("tg-core", "crates/core/tg-core", &["tg-ui"]),
                ("tg-ui", "crates/ui/tg-ui", &[]),
            ],
            &[],
        );

        let report = analyze(&metadata).unwrap();

        assert_eq!(
            report.violations,
            vec![violation(
                "tg-core",
                Rule::CoreDependsOnUi,
                &["tg-core", "tg-ui"]
            )]
        );
    }

    #[test]
    fn un_ciclo_en_el_grafo_no_cuelga_la_busqueda() {
        // Las dependencias de test pueden cerrar ciclos entre crates.
        let metadata = workspace(
            &[
                ("tg-a", "crates/core/tg-a", &["tg-b"]),
                ("tg-b", "crates/core/tg-b", &["tg-a"]),
            ],
            &[],
        );

        assert_eq!(analyze(&metadata).unwrap().violations, vec![]);
    }

    #[test]
    fn la_familia_gpui_se_reconoce_por_el_nombre_del_paquete() {
        for name in ["gpui", "gpui-component", "gpui-pre", "gpui_macros"] {
            assert!(is_gpui(name), "{name} debería contar como GPUI");
        }
        for name in ["gpuish", "mygpui", "wgpu", "tg-ui"] {
            assert!(!is_gpui(name), "{name} no debería contar como GPUI");
        }
    }

    #[test]
    fn una_biblioteca_de_la_familia_gpui_cuenta_aunque_el_paquete_se_llame_de_otra_forma() {
        let mut metadata = workspace(
            &[("tg-core", "crates/core/tg-core", &["motor-grafico"])],
            &[("motor-grafico", &[])],
        );
        // El paquete se llama `motor-grafico`; el código lo importa como `gpui`.
        metadata.packages[1].targets = vec![target("gpui", "lib")];

        let report = analyze(&metadata).unwrap();

        assert_eq!(
            report.violations,
            vec![violation(
                "tg-core",
                Rule::GpuiInCore,
                &["tg-core", "motor-grafico (biblioteca `gpui`)"]
            )]
        );
    }

    #[test]
    fn cuenta_cualquier_clase_de_biblioteca_pero_no_un_binario_ni_un_test() {
        let package = |kind: &str| Package {
            id: "motor".to_owned(),
            name: "motor".to_owned(),
            source: None,
            manifest_path: PathBuf::from("/registry/motor/Cargo.toml"),
            targets: vec![target("gpui", kind)],
        };

        for kind in ["lib", "rlib", "dylib", "cdylib", "staticlib", "proc-macro"] {
            assert!(is_gpui_package(&package(kind)), "{kind} debería contar");
        }
        // Un valor que cargo no usa hoy: ante la duda, cuenta.
        assert!(is_gpui_package(&package("clase-nueva")));
        // De estos no se puede depender: que se llamen `gpui` da igual.
        for kind in ["bin", "example", "test", "bench", "custom-build"] {
            assert!(!is_gpui_package(&package(kind)), "{kind} no debería contar");
        }
    }

    #[test]
    fn la_capa_sale_de_la_carpeta_del_crate() {
        let root = Path::new("/ws");
        let layer = |folder: &str| layer_of(root, &root.join(folder).join("Cargo.toml"));

        assert_eq!(layer("crates/core/tg-types"), Some(Layer::Core));
        assert_eq!(layer("crates/ui/tg-shell"), Some(Layer::Ui));
        assert_eq!(layer("crates/bins/tg-app"), Some(Layer::Bins));
        assert_eq!(layer("xtask"), Some(Layer::Xtask));
        // Windows y macOS no distinguen mayúsculas en las carpetas.
        assert_eq!(layer("Crates/Core/tg-types"), Some(Layer::Core));

        assert_eq!(layer("libs/tg-session"), None);
        assert_eq!(layer("crates/views/tg-view"), None);
        assert_eq!(layer("crates/core/grupo/tg-types"), None);
        assert_eq!(layer_of(root, Path::new("/otro/sitio/Cargo.toml")), None);
    }

    #[test]
    fn sin_grafo_de_dependencias_es_un_error_y_no_un_aprobado() {
        let mut metadata = workspace(&[("tg-core", "crates/core/tg-core", &[])], &[]);
        metadata.resolve = None;

        assert!(analyze(&metadata).is_err());
    }

    // ---------------------------------------------------------------
    // Tests con `cargo metadata` de verdad sobre un workspace temporal.
    // Demuestran que la comprobación falla al añadir a propósito una
    // dependencia prohibida, con el formato real que produce cargo.
    // No necesitan red: las dependencias externas salen de una carpeta que
    // hace de crates.io (ver `TempWorkspace::external`).
    // ---------------------------------------------------------------

    /// `Cargo.toml` raíz de los workspaces de prueba. `extra` son las líneas
    /// que siguen a `members`, y `extra_members`, los patrones que se añaden
    /// a los dos de siempre.
    fn root_manifest(extra_members: &[&str], extra: &str) -> String {
        let mut members = vec!["crates/core/*", "crates/ui/*"];
        members.extend_from_slice(extra_members);
        let members: Vec<String> = members.iter().map(|m| format!("\"{m}\"")).collect();
        format!(
            "[workspace]\nresolver = \"3\"\nmembers = [{}]\n{extra}",
            members.join(", ")
        )
    }

    /// Crea un workspace con lo permitido: `tg-view` (ui) usa `tg-a` (core)
    /// y un `gpui` falso y externo, del que solo importa el nombre.
    fn layered_workspace(label: &str) -> TempWorkspace {
        layered_workspace_with(label, &[], "")
    }

    fn layered_workspace_with_members(label: &str, extra_members: &[&str]) -> TempWorkspace {
        layered_workspace_with(label, extra_members, "")
    }

    fn layered_workspace_with(label: &str, extra_members: &[&str], extra: &str) -> TempWorkspace {
        let workspace = TempWorkspace::new(label, &root_manifest(extra_members, extra));
        workspace.external("gpui", "");
        workspace.external("widgets", "[dependencies]\ngpui = \"0.0.0\"\n");
        workspace.krate("crates/core/tg-a", "tg-a", "");
        workspace.krate(
            "crates/ui/tg-view",
            "tg-view",
            "[dependencies]\ntg-a = { path = \"../../core/tg-a\" }\ngpui = \"0.0.0\"\n",
        );
        workspace
    }

    fn report(workspace: &TempWorkspace) -> Report {
        check_manifest(&cargo(), &workspace.manifest()).unwrap()
    }

    #[test]
    fn cargo_real_anadir_gpui_a_un_crate_de_core_hace_fallar_la_comprobacion() {
        let workspace = layered_workspace("gpui");

        // Antes del cambio: pasa.
        assert_eq!(
            report(&workspace),
            Report {
                core_crates: 1,
                ui_crates: 1,
                violations: vec![]
            }
        );
        assert_eq!(run(&cargo(), &workspace.manifest()), Ok(()));

        // Se añade a propósito la dependencia prohibida, y además escondida
        // detrás de otro paquete: tg-a -> widgets -> gpui.
        workspace.krate(
            "crates/core/tg-a",
            "tg-a",
            "[dependencies]\nwidgets = \"0.0.0\"\n",
        );

        // Después del cambio: falla y señala el camino.
        assert_eq!(
            report(&workspace).violations,
            vec![violation(
                "tg-a",
                Rule::GpuiInCore,
                &["tg-a", "widgets", "gpui"]
            )]
        );
        let error = run(&cargo(), &workspace.manifest()).unwrap_err();
        assert!(error.contains("tg-a -> widgets -> gpui"), "{error}");
    }

    #[test]
    fn cargo_real_gpui_solo_para_tests_tambien_falla() {
        let workspace = layered_workspace("dev");
        workspace.krate(
            "crates/core/tg-a",
            "tg-a",
            "[dev-dependencies]\ngpui = \"0.0.0\"\n",
        );

        assert_eq!(
            report(&workspace).violations,
            vec![violation("tg-a", Rule::GpuiInCore, &["tg-a", "gpui"])]
        );
    }

    #[test]
    fn cargo_real_gpui_tras_una_feature_opcional_tambien_falla() {
        let workspace = layered_workspace("feature");
        workspace.krate(
            "crates/core/tg-a",
            "tg-a",
            "[dependencies]\ngpui = { version = \"0.0.0\", optional = true }\n\n[features]\nventanas = [\"dep:gpui\"]\n",
        );

        assert_eq!(
            report(&workspace).violations,
            vec![violation("tg-a", Rule::GpuiInCore, &["tg-a", "gpui"])]
        );
    }

    #[test]
    fn cargo_real_gpui_solo_en_otra_plataforma_tambien_falla() {
        let workspace = layered_workspace("plataforma");
        // Un `cfg` que no se cumple en ningún sistema donde corre este test.
        workspace.krate(
            "crates/core/tg-a",
            "tg-a",
            "[target.'cfg(target_os = \"haiku\")'.dependencies]\ngpui = \"0.0.0\"\n",
        );

        assert_eq!(
            report(&workspace).violations,
            vec![violation("tg-a", Rule::GpuiInCore, &["tg-a", "gpui"])]
        );
    }

    #[test]
    fn cargo_real_un_crate_de_core_que_depende_de_ui_falla() {
        let workspace = layered_workspace("ui");
        workspace.krate(
            "crates/core/tg-b",
            "tg-b",
            "[dependencies]\ntg-view = { path = \"../../ui/tg-view\" }\n",
        );

        assert_eq!(
            report(&workspace).violations,
            vec![
                violation("tg-b", Rule::GpuiInCore, &["tg-b", "tg-view", "gpui"]),
                violation("tg-b", Rule::CoreDependsOnUi, &["tg-b", "tg-view"]),
            ]
        );
    }

    // ---------------------------------------------------------------
    // Agujero 1: GPUI con otro nombre de paquete.
    // Cargo deja que un paquete llame a su biblioteca como quiera con
    // `[lib] name`. Mirar solo el nombre del paquete no basta.
    // ---------------------------------------------------------------

    #[test]
    fn cargo_real_un_paquete_con_otro_nombre_y_biblioteca_gpui_tambien_falla() {
        let workspace = layered_workspace("biblioteca");
        workspace.external("motor-grafico", "[lib]\nname = \"gpui\"\n");
        workspace.krate(
            "crates/core/tg-a",
            "tg-a",
            "[dependencies]\ngpui = { version = \"0.0.0\", package = \"motor-grafico\" }\n",
        );

        let error = run(&cargo(), &workspace.manifest()).unwrap_err();

        assert!(
            error.contains("tg-a -> motor-grafico (biblioteca `gpui`)"),
            "{error}"
        );
    }

    #[test]
    fn cargo_real_una_biblioteca_gpui_renombrada_e_indirecta_tambien_falla() {
        let workspace = layered_workspace("biblioteca-indirecta");
        workspace.external("motor-grafico", "[lib]\nname = \"gpui\"\n");
        workspace.external("botones", "[dependencies]\nmotor-grafico = \"0.0.0\"\n");
        workspace.krate(
            "crates/core/tg-a",
            "tg-a",
            "[dependencies]\nbotones = \"0.0.0\"\n",
        );

        let error = run(&cargo(), &workspace.manifest()).unwrap_err();

        assert!(
            error.contains("tg-a -> botones -> motor-grafico (biblioteca `gpui`)"),
            "{error}"
        );
    }

    #[test]
    fn cargo_real_una_biblioteca_de_macros_de_la_familia_gpui_tambien_falla() {
        let workspace = layered_workspace("macros");
        workspace.external(
            "macros-del-motor",
            "[lib]\nname = \"gpui_macros\"\nproc-macro = true\n",
        );
        workspace.krate(
            "crates/core/tg-a",
            "tg-a",
            "[dependencies]\nmacros-del-motor = \"0.0.0\"\n",
        );

        let error = run(&cargo(), &workspace.manifest()).unwrap_err();

        assert!(
            error.contains("tg-a -> macros-del-motor (biblioteca `gpui_macros`)"),
            "{error}"
        );
    }

    #[test]
    fn cargo_real_una_biblioteca_con_nombre_parecido_no_cuenta_como_gpui() {
        let workspace = layered_workspace("parecido");
        workspace.external("wgpu", "[lib]\nname = \"gpuish\"\n");
        workspace.krate(
            "crates/core/tg-a",
            "tg-a",
            "[dependencies]\nwgpu = \"0.0.0\"\n",
        );

        assert_eq!(run(&cargo(), &workspace.manifest()), Ok(()));
    }

    // ---------------------------------------------------------------
    // Agujero 2: miembros del workspace fuera de las carpetas con capa.
    // Un crate en una carpeta sin reglas escapaba a todas las reglas.
    // ---------------------------------------------------------------

    #[test]
    fn cargo_real_un_miembro_en_una_carpeta_sin_capa_falla() {
        let workspace = layered_workspace_with_members("libs", &["libs/*"]);
        // Lógica con GPUI dentro, puesta donde ninguna regla miraba.
        workspace.krate(
            "libs/tg-session",
            "tg-session",
            "[dependencies]\ngpui = \"0.0.0\"\n",
        );

        let error = run(&cargo(), &workspace.manifest()).unwrap_err();

        assert!(error.contains("`tg-session`"), "{error}");
        assert!(error.contains("libs/tg-session"), "{error}");
    }

    #[test]
    fn cargo_real_un_crate_de_vistas_en_otra_carpeta_de_crates_falla() {
        let workspace = layered_workspace_with_members("views", &["crates/views/*"]);
        // Un crate de vistas fuera de crates/ui, y un crate de core que lo usa.
        workspace.krate("crates/views/tg-vista", "tg-vista", "");
        workspace.krate(
            "crates/core/tg-a",
            "tg-a",
            "[dependencies]\ntg-vista = { path = \"../../views/tg-vista\" }\n",
        );

        let error = run(&cargo(), &workspace.manifest()).unwrap_err();

        assert!(error.contains("`tg-vista`"), "{error}");
        assert!(error.contains("crates/views/tg-vista"), "{error}");
    }

    #[test]
    fn cargo_real_bins_y_xtask_son_sitios_validos() {
        let workspace = layered_workspace_with_members("validos", &["crates/bins/*", "xtask"]);
        workspace.krate(
            "crates/bins/tg-app",
            "tg-app",
            "[dependencies]\ntg-view = { path = \"../../ui/tg-view\" }\n",
        );
        workspace.krate("xtask", "xtask", "");

        assert_eq!(run(&cargo(), &workspace.manifest()), Ok(()));
    }

    /// Mensajes de las infracciones de un workspace escrito a mano.
    fn messages(members: &[Member]) -> Vec<String> {
        messages_of(&workspace(members, &[]))
    }

    fn messages_of(metadata: &Metadata) -> Vec<String> {
        let report = analyze(metadata).unwrap();
        report.violations.iter().map(ToString::to_string).collect()
    }

    // ---------------------------------------------------------------
    // Código local que no es miembro del workspace.
    // Una dependencia por ruta a una carpeta de `exclude`, o de fuera del
    // repositorio, se compila con el crate que la usa, pero ni clippy ni
    // la comprobación de lints la revisan.
    // ---------------------------------------------------------------

    #[test]
    fn cargo_real_depender_de_codigo_local_que_no_es_miembro_falla() {
        let workspace = layered_workspace_with("local", &[], "exclude = [\"spikes\"]\n");
        workspace.krate("spikes/sucio", "sucio", "");

        // Antes del cambio: pasa. Que la carpeta exista no molesta a nadie.
        assert_eq!(run(&cargo(), &workspace.manifest()), Ok(()));

        workspace.krate(
            "crates/core/tg-a",
            "tg-a",
            "[dependencies]\nsucio = { path = \"../../../spikes/sucio\" }\n",
        );

        // Después del cambio: falla y dice qué paquete, dónde está y quién lo usa.
        let error = run(&cargo(), &workspace.manifest()).unwrap_err();
        assert!(error.contains("`sucio`"), "{error}");
        assert!(error.contains("spikes/sucio"), "{error}");
        assert!(error.contains("tg-a -> sucio"), "{error}");
    }

    #[test]
    fn cargo_real_el_codigo_local_indirecto_tambien_falla() {
        let workspace = layered_workspace_with("local-indirecto", &[], "exclude = [\"spikes\"]\n");
        workspace.krate("spikes/b", "suelto-b", "");
        workspace.krate(
            "spikes/a",
            "suelto-a",
            "[dependencies]\nsuelto-b = { path = \"../b\" }\n",
        );
        // La regla vale para cualquier capa, no solo para core.
        workspace.krate(
            "crates/ui/tg-view",
            "tg-view",
            "[dependencies]\nsuelto-a = { path = \"../../../spikes/a\" }\n",
        );

        let error = run(&cargo(), &workspace.manifest()).unwrap_err();

        assert!(error.contains("Camino: tg-view -> suelto-a."), "{error}");
        assert!(
            error.contains("Camino: tg-view -> suelto-a -> suelto-b."),
            "{error}"
        );
    }

    #[test]
    fn cargo_real_el_codigo_local_de_fuera_del_repositorio_tambien_falla() {
        let outside = TempWorkspace::new(
            "local-fuera-origen",
            "[package]\nname = \"forastero\"\nversion = \"0.0.0\"\nedition = \"2024\"\n",
        );
        outside.write("src/lib.rs", "");
        let folder = outside.manifest().parent().unwrap().display().to_string();
        let workspace = layered_workspace("local-fuera");
        workspace.krate(
            "crates/core/tg-a",
            "tg-a",
            &format!(
                "[dependencies]\nforastero = {{ path = \"{}\" }}\n",
                folder.replace('\\', "/")
            ),
        );

        let error = run(&cargo(), &workspace.manifest()).unwrap_err();

        assert!(error.contains("`forastero`"), "{error}");
        assert!(error.contains("tg-a -> forastero"), "{error}");
    }

    #[test]
    fn un_paquete_local_que_no_es_miembro_es_una_infraccion() {
        let mut metadata = workspace(
            &[
                ("tg-core", "crates/core/tg-core", &["serde", "suelto"]),
                ("tg-shell", "crates/ui/tg-shell", &["tg-core", "suelto"]),
            ],
            &[("serde", &[]), ("suelto", &[])],
        );
        // `suelto` no viene de un registro: está en una carpeta del repositorio.
        metadata.packages[3].source = None;
        metadata.packages[3].manifest_path = PathBuf::from("/ws/spikes/suelto/Cargo.toml");

        let found = messages_of(&metadata);

        // Una sola denuncia por paquete, con el primer crate que llega a él.
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("`suelto`"), "{found:?}");
        assert!(found[0].contains("spikes/suelto"), "{found:?}");
        assert!(found[0].contains("tg-core -> suelto"), "{found:?}");
    }

    #[test]
    fn un_paquete_de_un_registro_o_de_git_no_es_codigo_local() {
        let mut metadata = workspace(
            &[("tg-core", "crates/core/tg-core", &["serde", "bifurcado"])],
            &[("serde", &[]), ("bifurcado", &[])],
        );
        metadata.packages[2].source = Some("git+https://example.invalid/repo#abc".to_owned());

        assert_eq!(messages_of(&metadata), Vec::<String>::new());
    }

    #[test]
    fn un_miembro_fuera_de_las_cuatro_ubicaciones_es_una_infraccion() {
        for folder in [
            "libs/tg-x",
            "crates/views/tg-x",
            "crates/tg-x",
            "tg-x",
            // Un nivel de más o de menos tampoco vale: tiene que ser exacto.
            "crates/core/grupo/tg-x",
            "crates/core",
            "crates/ui",
            "xtask/tg-x",
            // La raíz del workspace: un `[package]` junto al `[workspace]`.
            "",
        ] {
            let found = messages(&[("tg-x", folder, &[])]);

            assert_eq!(found.len(), 1, "carpeta `{folder}`: {found:?}");
            assert!(found[0].contains("`tg-x`"), "carpeta `{folder}`: {found:?}");
        }
    }

    #[test]
    fn las_cuatro_ubicaciones_validas_no_son_infraccion() {
        let found = messages(&[
            ("tg-types", "crates/core/tg-types", &[]),
            ("tg-shell", "crates/ui/tg-shell", &[]),
            ("tg-app", "crates/bins/tg-app", &[]),
            ("xtask", "xtask", &[]),
        ]);

        assert_eq!(found, Vec::<String>::new());
    }

    #[test]
    fn un_miembro_mal_ubicado_se_denuncia_aunque_no_dependa_de_nada_prohibido() {
        let found = messages(&[
            ("tg-core", "crates/core/tg-core", &["tg-suelto"]),
            ("tg-suelto", "libs/tg-suelto", &[]),
        ]);

        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("libs/tg-suelto"), "{found:?}");
    }

    // ---------------------------------------------------------------
    // La familia GPUI, con excepciones y añadidos por nombre.
    // Excepciones: utilidades de Zed sin interfaz que el núcleo puede usar.
    // Añadidos: paquetes de plataforma de GPUI que no se llaman `gpui`.
    // ---------------------------------------------------------------

    #[test]
    fn cargo_real_las_utilidades_de_zed_permitidas_pueden_estar_en_core() {
        let workspace = layered_workspace("utilidades");
        // Como en GPUI 0.3.14: sum-tree usa ztracing, que usa su macro, y
        // collections usa util. Las bibliotecas conservan su nombre de Zed,
        // y cada paquete pide a los otros con ese nombre, renombrándolos.
        workspace.external(
            "gpui-pre-ztracing-macro",
            "[lib]\nname = \"ztracing_macro\"\nproc-macro = true\n",
        );
        workspace.external(
            "gpui-pre-ztracing",
            "[lib]\nname = \"ztracing\"\n\n[dependencies]\nztracing_macro = { version = \"0.0.0\", package = \"gpui-pre-ztracing-macro\" }\n",
        );
        workspace.external(
            "gpui-pre-sum-tree",
            "[lib]\nname = \"sum_tree\"\n\n[dependencies]\nztracing = { version = \"0.0.0\", package = \"gpui-pre-ztracing\" }\n",
        );
        workspace.external("gpui-pre-util", "[lib]\nname = \"gpui_util\"\n");
        workspace.external(
            "gpui-pre-collections",
            "[lib]\nname = \"collections\"\n\n[dependencies]\ngpui_util = { version = \"0.0.0\", package = \"gpui-pre-util\" }\n",
        );
        workspace.krate(
            "crates/core/tg-a",
            "tg-a",
            "[dependencies]\ngpui-pre-sum-tree = \"0.0.0\"\ngpui-pre-collections = \"0.0.0\"\ngpui-pre-util = \"0.0.0\"\n",
        );

        assert_eq!(run(&cargo(), &workspace.manifest()), Ok(()));
    }

    #[test]
    fn cargo_real_una_utilidad_permitida_no_tapa_el_gpui_que_traiga_debajo() {
        let workspace = layered_workspace("utilidad-con-gpui");
        workspace.external(
            "gpui-pre-util",
            "[lib]\nname = \"gpui_util\"\n\n[dependencies]\ngpui = \"0.0.0\"\n",
        );
        workspace.krate(
            "crates/core/tg-a",
            "tg-a",
            "[dependencies]\ngpui-pre-util = \"0.0.0\"\n",
        );

        let error = run(&cargo(), &workspace.manifest()).unwrap_err();

        assert!(error.contains("tg-a -> gpui-pre-util -> gpui"), "{error}");
    }

    #[test]
    fn cargo_real_las_dependencias_de_plataforma_de_gpui_fallan_en_core() {
        let workspace = layered_workspace("plataforma-gpui");
        for (krate, package) in [
            ("tg-a", "zed-font-kit"),
            ("tg-b", "zed-scap"),
            ("tg-c", "zed-xim"),
        ] {
            workspace.external(package, "");
            workspace.krate(
                &format!("crates/core/{krate}"),
                krate,
                &format!("[dependencies]\n{package} = \"0.0.0\"\n"),
            );
        }
        // Las vistas sí pueden usarlas: son parte de GPUI.
        workspace.krate(
            "crates/ui/tg-view",
            "tg-view",
            "[dependencies]\ngpui = \"0.0.0\"\nzed-font-kit = \"0.0.0\"\n",
        );

        let error = run(&cargo(), &workspace.manifest()).unwrap_err();

        assert!(error.contains("encontró 3 infracción(es)"), "{error}");
        for chain in [
            "tg-a -> zed-font-kit (dependencia de plataforma de GPUI)",
            "tg-b -> zed-scap (dependencia de plataforma de GPUI)",
            "tg-c -> zed-xim (dependencia de plataforma de GPUI)",
        ] {
            assert!(error.contains(chain), "falta `{chain}` en: {error}");
        }
    }

    /// Mensajes de un workspace con un crate de core que depende de `package`.
    fn messages_with_dependency(package: &str) -> Vec<String> {
        messages_of(&workspace(
            &[("tg-core", "crates/core/tg-core", &[package])],
            &[(package, &[])],
        ))
    }

    /// Mensajes de un workspace con un crate de core que depende del paquete
    /// externo `name`, con la biblioteca `library` y venido de `source`.
    fn messages_with(name: &str, library: &str, source: Option<&str>) -> Vec<String> {
        let mut metadata = workspace(
            &[("tg-core", "crates/core/tg-core", &[name])],
            &[(name, &[])],
        );
        metadata.packages[1].targets = vec![target(library, "lib")];
        metadata.packages[1].source = source.map(str::to_owned);
        messages_of(&metadata)
    }

    #[test]
    fn las_excepciones_de_la_familia_gpui_son_nombres_exactos() {
        for (allowed, library) in REAL_UTILITIES {
            let found = messages_with(allowed, library, Some(CRATES_IO));
            assert_eq!(found, Vec::<String>::new(), "{allowed}");
        }
        // El propio GPUI, el resto de la familia y los nombres parecidos a
        // una excepción siguen prohibidos.
        for forbidden in [
            "gpui-pre",
            "gpui-pre-macros",
            "gpui-pre-platform",
            "gpui-pre-windows",
            "gpui-pre-util-extra",
            "gpui-pre-utilidades",
            "gpui_pre_util",
        ] {
            let found = messages_with_dependency(forbidden);
            assert_eq!(found.len(), 1, "{forbidden}: {found:?}");
        }
    }

    #[test]
    fn los_paquetes_de_plataforma_de_gpui_se_reconocen_por_su_nombre() {
        for platform in ["zed-font-kit", "zed-scap", "zed-xim", "zed_font_kit"] {
            let found = messages_with_dependency(platform);
            let chain = format!("tg-core -> {platform} (dependencia de plataforma de GPUI)");
            assert_eq!(found.len(), 1, "{platform}: {found:?}");
            assert!(found[0].contains(&chain), "{platform}: {found:?}");
        }
        // Otros paquetes de Zed y los originales de los que salen no cuentan.
        for other in ["zed-font-kit-extra", "font-kit", "xim", "zed-reqwest"] {
            let found = messages_with_dependency(other);
            assert_eq!(found, Vec::<String>::new(), "{other}");
        }
    }

    // ---------------------------------------------------------------
    // Una excepción no vale solo por el nombre del paquete.
    // Antes bastaba el nombre: un paquete llamado como una excepción podía
    // traer una biblioteca `gpui`, o venir de un sitio que no es crates.io.
    // La excepción exige además la biblioteca del paquete real y que cargo
    // diga que el paquete viene de crates.io.
    // ---------------------------------------------------------------

    /// `Cargo.toml` raíz de un workspace que solo tiene crates de core.
    const CORE_ONLY: &str = "[workspace]\nresolver = \"3\"\nmembers = [\"crates/core/*\"]\n";

    #[test]
    fn cargo_real_un_paquete_con_nombre_de_excepcion_y_biblioteca_gpui_falla() {
        let workspace = layered_workspace("exc-biblioteca");
        workspace.external("gpui-pre-util", "[lib]\nname = \"gpui\"\n");
        workspace.krate(
            "crates/core/tg-a",
            "tg-a",
            "[dependencies]\ngpui-pre-util = \"0.0.0\"\n",
        );

        let error = run(&cargo(), &workspace.manifest()).unwrap_err();

        assert!(
            error.contains(
                "tg-a -> gpui-pre-util (no vale como excepción: su biblioteca es `gpui` \
                 y la del paquete real es `gpui_util`)"
            ),
            "{error}"
        );
    }

    #[test]
    fn cargo_real_una_excepcion_de_macros_con_la_biblioteca_de_las_macros_de_gpui_falla() {
        let workspace = layered_workspace("exc-macros");
        workspace.external(
            "gpui-pre-ztracing-macro",
            "[lib]\nname = \"gpui_macros\"\nproc-macro = true\n",
        );
        // El crate de core lo pide, además, con el nombre `gpui`.
        workspace.krate(
            "crates/core/tg-a",
            "tg-a",
            "[dependencies]\ngpui = { version = \"0.0.0\", package = \"gpui-pre-ztracing-macro\" }\n",
        );

        let error = run(&cargo(), &workspace.manifest()).unwrap_err();

        assert!(
            error.contains(
                "tg-a -> gpui-pre-ztracing-macro (no vale como excepción: su biblioteca es \
                 `gpui_macros` y la del paquete real es `ztracing_macro`)"
            ),
            "{error}"
        );
    }

    #[test]
    fn cargo_real_una_excepcion_traida_de_git_falla() {
        let workspace = TempWorkspace::new("exc-git", CORE_ONLY);
        // `gpui-pre-util` trae, además, la biblioteca de GPUI. A
        // `gpui-pre-collections` solo le falla de dónde viene: su biblioteca
        // es la del paquete real.
        workspace.external("gpui-pre-util", "[lib]\nname = \"gpui\"\n");
        workspace.external("gpui-pre-collections", "[lib]\nname = \"collections\"\n");
        for (krate, package) in [("tg-a", "gpui-pre-util"), ("tg-b", "gpui-pre-collections")] {
            workspace.krate(
                &format!("crates/core/{krate}"),
                krate,
                &format!("[dependencies]\n{package} = {{ git = \"{GIT_URL}\" }}\n"),
            );
        }
        // Sin red cargo no puede averiguar el commit: se le da ya resuelto.
        let source = format!("git+{GIT_URL}#{}", "0".repeat(40));
        workspace.write(
            "Cargo.lock",
            &format!(
                "version = 4\n\n\
                 [[package]]\nname = \"gpui-pre-collections\"\nversion = \"0.0.0\"\n\
                 source = \"{source}\"\n\n\
                 [[package]]\nname = \"gpui-pre-util\"\nversion = \"0.0.0\"\n\
                 source = \"{source}\"\n\n\
                 [[package]]\nname = \"tg-a\"\nversion = \"0.0.0\"\n\
                 dependencies = [\n \"gpui-pre-util\",\n]\n\n\
                 [[package]]\nname = \"tg-b\"\nversion = \"0.0.0\"\n\
                 dependencies = [\n \"gpui-pre-collections\",\n]\n"
            ),
        );

        let error = run(&cargo(), &workspace.manifest()).unwrap_err();

        assert!(error.contains("encontró 2 infracción(es)"), "{error}");
        for chain in [
            format!(
                "tg-a -> gpui-pre-util (no vale como excepción: no viene de crates.io, sino \
                 de `{source}`; su biblioteca es `gpui` y la del paquete real es `gpui_util`)"
            ),
            format!(
                "tg-b -> gpui-pre-collections (no vale como excepción: no viene de \
                 crates.io, sino de `{source}`)"
            ),
        ] {
            assert!(error.contains(&chain), "falta `{chain}` en: {error}");
        }
    }

    #[test]
    fn una_excepcion_exige_la_biblioteca_del_paquete_real() {
        for (name, library) in REAL_UTILITIES {
            // La biblioteca de GPUI, la de sus macros, la que cargo pondría
            // si el paquete no dijera nada, la de otra excepción y la suya
            // con otras mayúsculas.
            let default = name.replace('-', "_");
            let other = if library == "collections" {
                "sum_tree"
            } else {
                "collections"
            };
            let uppercase = library.to_uppercase();
            for wrong in ["gpui", "gpui_macros", &default, other, &uppercase] {
                let found = messages_with(name, wrong, Some(CRATES_IO));
                let chain = format!(
                    "tg-core -> {name} (no vale como excepción: su biblioteca es `{wrong}` \
                     y la del paquete real es `{library}`)"
                );
                assert_eq!(found.len(), 1, "{name} con `{wrong}`: {found:?}");
                assert!(found[0].contains(&chain), "{name} con `{wrong}`: {found:?}");
            }
        }
    }

    #[test]
    fn una_excepcion_sin_biblioteca_o_con_mas_de_una_no_vale() {
        let messages_with_targets = |targets: Vec<Target>| {
            let mut metadata = workspace(
                &[("tg-core", "crates/core/tg-core", &["gpui-pre-util"])],
                &[("gpui-pre-util", &[])],
            );
            metadata.packages[1].targets = targets;
            messages_of(&metadata)
        };

        // Solo un binario, aunque se llame como la biblioteca del paquete real.
        let found = messages_with_targets(vec![target("gpui_util", "bin")]);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].contains(
                "tg-core -> gpui-pre-util (no vale como excepción: no tiene biblioteca \
                 y la del paquete real es `gpui_util`)"
            ),
            "{found:?}"
        );

        // La biblioteca del paquete real y otra más.
        let found = messages_with_targets(vec![
            target("gpui_util", "lib"),
            target("gpui", "proc-macro"),
        ]);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].contains(
                "tg-core -> gpui-pre-util (no vale como excepción: tiene varias bibliotecas \
                 (`gpui_util`, `gpui`) y el paquete real solo tiene `gpui_util`)"
            ),
            "{found:?}"
        );

        // Los targets que no son bibliotecas no estorban.
        let found = messages_with_targets(vec![
            target("gpui_util", "lib"),
            target("gpui", "test"),
            target("build-script-build", "custom-build"),
        ]);
        assert_eq!(found, Vec::<String>::new());
    }

    #[test]
    fn una_excepcion_exige_que_el_paquete_venga_de_crates_io() {
        for source in [
            "git+https://example.invalid/zed#abc",
            // El repositorio de Zed tampoco: la excepción es para lo publicado.
            "git+https://github.com/zed-industries/zed#abc",
            "registry+https://example.invalid/index",
            "sparse+https://example.invalid/index/",
            // Parecidos al de crates.io: la comparación es exacta.
            "sparse+https://index.crates.io/",
            "registry+https://github.com/rust-lang/crates.io-index.git",
            "registry+https://github.com/rust-lang/crates.io-index/",
            "registry+http://github.com/rust-lang/crates.io-index",
            "REGISTRY+HTTPS://GITHUB.COM/RUST-LANG/CRATES.IO-INDEX",
        ] {
            for (name, library) in REAL_UTILITIES {
                let found = messages_with(name, library, Some(source));
                let chain = format!(
                    "tg-core -> {name} (no vale como excepción: no viene de crates.io, sino \
                     de `{source}`)"
                );
                assert_eq!(found.len(), 1, "{name} de {source}: {found:?}");
                assert!(found[0].contains(&chain), "{name} de {source}: {found:?}");
            }
        }
    }

    #[test]
    fn una_excepcion_que_es_codigo_local_no_vale() {
        let chain = "tg-core -> gpui-pre-util (no vale como excepción: no viene de crates.io, \
                     es código local)";

        // Una carpeta que no es del workspace. Son dos denuncias: la del
        // código local que no es miembro y la de GPUI.
        let found = messages_with("gpui-pre-util", "gpui_util", None);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found[1].contains(chain), "{found:?}");

        // Un miembro del workspace que se llama como la excepción.
        let mut metadata = workspace(
            &[
                ("gpui-pre-util", "crates/core/gpui-pre-util", &[]),
                ("tg-core", "crates/core/tg-core", &["gpui-pre-util"]),
            ],
            &[],
        );
        metadata.packages[0].targets = vec![target("gpui_util", "lib")];
        let found = messages_of(&metadata);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains(chain), "{found:?}");
    }

    #[test]
    fn una_excepcion_con_dos_fallos_dice_los_dos() {
        let found = messages_with(
            "gpui-pre-util",
            "gpui",
            Some("git+https://example.invalid/zed#abc"),
        );

        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].contains(
                "tg-core -> gpui-pre-util (no vale como excepción: no viene de crates.io, \
                 sino de `git+https://example.invalid/zed#abc`; su biblioteca es `gpui` \
                 y la del paquete real es `gpui_util`)"
            ),
            "{found:?}"
        );
    }

    #[test]
    fn solo_la_pareja_exacta_es_una_excepcion() {
        // La biblioteca de una excepción en un paquete con otro nombre no es
        // una excepción: `gpui_util` es de la familia GPUI y cuenta.
        let found = messages_with("utilidades", "gpui_util", Some(CRATES_IO));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].contains("tg-core -> utilidades (biblioteca `gpui_util`)"),
            "{found:?}"
        );

        // Una variante del nombre de una excepción tampoco, aunque traiga la
        // biblioteca del paquete real y venga de crates.io.
        for (name, library) in [
            ("GPUI-PRE-SUM-TREE", "sum_tree"),
            ("Gpui-Pre-Collections", "collections"),
            ("gpui_pre_ztracing", "ztracing"),
            ("gpui-pre_ztracing-macro", "ztracing_macro"),
        ] {
            let found = messages_with(name, library, Some(CRATES_IO));
            assert_eq!(found.len(), 1, "{name}: {found:?}");
            assert!(
                found[0].ends_with(&format!("Camino: tg-core -> {name}")),
                "{name}: {found:?}"
            );
        }
    }

    // ---------------------------------------------------------------
    // Mayúsculas y guiones en los nombres.
    // `GPUI`, `Gpui_Macros` o `Zed-Font-Kit` no se reconocían: los nombres
    // se comparaban tal cual. Ahora se comparan en minúsculas y con `-` y
    // `_` como iguales, salvo los de las excepciones, que son exactos.
    // ---------------------------------------------------------------

    #[test]
    fn cargo_real_gpui_con_mayusculas_en_el_nombre_tambien_falla() {
        // Sin el `gpui` en minúsculas de `layered_workspace`: en Windows y
        // macOS su carpeta en el registro sería la misma que la de `GPUI`.
        let workspace = TempWorkspace::new("mayusculas", CORE_ONLY);
        for (krate, package) in [
            ("tg-a", "GPUI"),
            ("tg-b", "GPUI-pre"),
            ("tg-c", "Gpui_Macros"),
            ("tg-d", "Gpui-Pre-Util"),
            ("tg-e", "Zed-Font-Kit"),
            ("tg-f", "ZED_SCAP"),
        ] {
            workspace.external(package, "");
            workspace.krate(
                &format!("crates/core/{krate}"),
                krate,
                &format!("[dependencies]\n{package} = \"0.0.0\"\n"),
            );
        }
        // Y una biblioteca con mayúsculas en un paquete con otro nombre.
        workspace.external("motor-grafico", "[lib]\nname = \"GPUI\"\n");
        workspace.krate(
            "crates/core/tg-g",
            "tg-g",
            "[dependencies]\nmotor-grafico = \"0.0.0\"\n",
        );

        let error = run(&cargo(), &workspace.manifest()).unwrap_err();

        assert!(error.contains("encontró 7 infracción(es)"), "{error}");
        for chain in [
            "tg-a -> GPUI",
            "tg-b -> GPUI-pre",
            "tg-c -> Gpui_Macros",
            "tg-d -> Gpui-Pre-Util",
            "tg-e -> Zed-Font-Kit (dependencia de plataforma de GPUI)",
            "tg-f -> ZED_SCAP (dependencia de plataforma de GPUI)",
            "tg-g -> motor-grafico (biblioteca `GPUI`)",
        ] {
            assert!(
                error.lines().any(|line| line.ends_with(chain)),
                "falta `{chain}` en: {error}"
            );
        }
    }

    #[test]
    fn la_familia_gpui_se_reconoce_sin_distinguir_mayusculas_ni_guiones() {
        for name in [
            "GPUI",
            "Gpui",
            "GPUI-pre",
            "Gpui_Macros",
            "gpui-Component",
            "GPUI_PRE_UTIL",
        ] {
            assert!(is_gpui(name), "{name} debería contar como GPUI");
        }
        for name in ["GPUISH", "MyGpui", "WGPU", "TG-UI", "G-PUI", "Gp_ui"] {
            assert!(!is_gpui(name), "{name} no debería contar como GPUI");
        }
    }

    #[test]
    fn una_biblioteca_gpui_con_mayusculas_tambien_cuenta() {
        for library in ["GPUI", "Gpui", "GPUI_Macros", "Gpui_Component"] {
            let found = messages_with("motor-grafico", library, Some(CRATES_IO));
            let chain = format!("tg-core -> motor-grafico (biblioteca `{library}`)");
            assert_eq!(found.len(), 1, "{library}: {found:?}");
            assert!(found[0].contains(&chain), "{library}: {found:?}");
        }
    }

    #[test]
    fn los_paquetes_de_plataforma_de_gpui_se_reconocen_sin_distinguir_mayusculas() {
        for platform in ["Zed-Font-Kit", "ZED_SCAP", "Zed_Xim", "ZED-FONT_KIT"] {
            let found = messages_with_dependency(platform);
            let chain = format!("tg-core -> {platform} (dependencia de plataforma de GPUI)");
            assert_eq!(found.len(), 1, "{platform}: {found:?}");
            assert!(found[0].contains(&chain), "{platform}: {found:?}");
        }
        for other in ["ZED-FONT-KIT-EXTRA", "Font-Kit", "XIM", "Zed-Reqwest"] {
            let found = messages_with_dependency(other);
            assert_eq!(found, Vec::<String>::new(), "{other}");
        }
    }
}
