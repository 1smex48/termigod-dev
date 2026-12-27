//! Comprobación de que cada dependencia externa volátil tiene un único crate
//! dueño.
//!
//! La tabla es `OWNERS`, la misma que la de `AGENTS.md`, sección "Capas": un
//! test falla si dejan de decir lo mismo. El dueño de una fila es el miembro
//! del workspace que se llama exactamente como dice la fila y vive en
//! `crates/core/<nombre>`. Un crate con ese nombre en otra carpeta, o con el
//! nombre escrito de otra forma, no es el dueño.
//!
//! Reglas:
//!
//! 1. Paquetes de cargo. Solo el dueño puede depender directamente de un
//!    paquete de su fila, con cualquier tipo de dependencia: normal, de
//!    build, de test, opcional o solo de una plataforma. Se mira el grafo
//!    resuelto de `cargo metadata`, con todas las features, así que da igual
//!    con qué nombre la pida el `Cargo.toml` (`package = "..."`) y de dónde
//!    venga el paquete: de un registro, de git o de una carpeta. Cuenta el
//!    nombre del paquete y también el de su biblioteca (`[lib] name`), los
//!    dos comparados sin distinguir mayúsculas y con `-` y `_` como iguales.
//!    Lo que llega de forma indirecta, a través del dueño o de un paquete de
//!    fuera, no cuenta.
//!
//!    Las dos bibliotecas nativas de la tabla no son paquetes, pero hay
//!    paquetes publicados que las envuelven y llevan su nombre: más de diez
//!    en crates.io el 2026-12-19. Para ellas cuenta cualquier paquete que
//!    lleve el nombre de la biblioteca nativa (`Native::stem`) dentro del
//!    suyo o del de su biblioteca, comparados igual. El propio dueño también
//!    lo lleva y no cuenta: los demás crates tienen que poder pedirlo.
//! 2. Bibliotecas nativas, que no son paquetes. Se leen como texto los `.rs`
//!    de cada miembro que no es el dueño, igual que en `lints.rs`: sin
//!    distinguir código de comentarios ni de cadenas. Ninguno puede:
//!    - nombrar su API: llevar una palabra que cumpla lo que dice su fila
//!      (ver `Native`). Una palabra pegada a una barra invertida se mira
//!      también sin la letra del escape (ver `readings`);
//!    - enlazarla: llevar su nombre detrás de una instrucción de enlazado de
//!      cargo (`LINK_INSTRUCTIONS`), en la misma línea; en el valor de `name`
//!      de un atributo de enlazado; o en lo primero que recibe la macro que
//!      se llama como ese atributo (ver `link_lines`);
//!    - cargarla: nombrar una función que carga bibliotecas (`LOADERS`) en un
//!      archivo que también nombra uno de los archivos de la biblioteca.
//!
//! Nombrar el archivo de una biblioteca no es usarla. Descargarlo, comprobar
//! su hash o copiarlo junto al ejecutable se puede hacer desde cualquier
//! crate, mientras el `.rs` que lo hace no nombre también una función de
//! carga. Tampoco es usarla llamar a una función propia que se llame como el
//! atributo de enlazado: sin un `name = ...` entre sus paréntesis no cuenta.
//! La palabra «ConPTY» sola tampoco cuenta, ni el identificador del crate
//! dueño: `tg_vt_ghostty` no empieza por el prefijo de los símbolos.
//!
//! Este archivo también pasa por la regla 2, porque `xtask` no es dueño de
//! nada. Por eso los nombres que busca están escritos por trozos, con
//! `concat!`, y los ejemplos de los tests llevan un punto medio que se quita
//! antes de usarlos (ver `tests::real`).
//!
//! Lo que esto no ve:
//!
//! - Un paquete de fuera que envuelva una de estas dependencias sin llevar
//!   su nombre, ni en el del paquete ni en el de la biblioteca, como
//!   `portable-pty` con ConPTY o `terminal-engine-vt-sys` con libghostty-vt.
//! - Lo que el dueño saque en su API pública: si reexporta la dependencia,
//!   otro crate la usa a través de él sin pedirla.
//! - Un nombre o una instrucción de enlazado montados por trozos, con
//!   escapes o con una macro, como los de este archivo; una función de la
//!   biblioteca buscada por su número de orden; ni el valor numérico de una
//!   constante.
//! - El nombre de la biblioteca escrito en otra línea que la instrucción de
//!   enlazado, o guardado en una variable.
//! - Un script de build que enlace con un crate que escribe la instrucción
//!   por él, como `pkg-config` o `cc`.
//! - El archivo de la biblioteca nombrado en un `.rs` y cargado desde otro, o
//!   cargado con una función que no esté en `LOADERS`.
//! - Los archivos que no son `.rs`, aunque un `.rs` los traiga con
//!   `include!`; un `.rs` del dueño traído así desde otro crate; el código
//!   que genera una macro; y el código local que no es miembro del
//!   workspace. Este último lo prohíbe la comprobación de capas.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fmt;
use std::path::Path;

use crate::layers::{libraries, normalized};
use crate::lints::{line_at, macro_body, parenthesized, read, rust_files, skip_trivia, words};
use crate::metadata::{self, Metadata, Package};

/// Una fila de la tabla de dueños.
#[derive(Debug, PartialEq, Eq)]
struct Owner {
    /// El crate dueño: el miembro del workspace que se llama exactamente así
    /// y vive en `crates/core/<krate>`.
    krate: &'static str,
    /// Los paquetes de cargo que solo él puede pedir directamente, cada uno
    /// por su nombre. Los que envuelven una biblioteca nativa no van aquí: se
    /// reconocen por `Native::stem`.
    packages: &'static [&'static str],
    /// La biblioteca nativa que solo él puede usar, si la fila es de una.
    native: Option<&'static Native>,
}

/// Una biblioteca nativa de la tabla de dueños. No es un paquete de cargo,
/// así que se vigila leyendo el texto de los `.rs` y, por si llega envuelta
/// en un paquete, mirando el nombre de los que pide cada crate.
#[derive(Debug, PartialEq, Eq)]
struct Native {
    /// Cómo se llama en la tabla de `AGENTS.md` y en los mensajes.
    label: &'static str,
    /// Una palabra nombra su API si lleva dentro uno de estos trozos, sin
    /// distinguir mayúsculas.
    api_stems: &'static [&'static str],
    /// También si es exactamente una de estas palabras.
    api_words: &'static [&'static str],
    /// Y también si, sin los guiones bajos que lleve delante, empieza por uno
    /// de estos prefijos, escritos tal cual.
    api_prefixes: &'static [&'static str],
    /// La palabra de su nombre que la distingue, en minúsculas y sin guiones.
    /// Se busca sin distinguir mayúsculas en dos sitios: en lo que se enlaza
    /// (detrás de una instrucción de enlazado, en un atributo de enlazado y
    /// en la macro que se llama igual) y dentro del nombre de los paquetes de
    /// cargo y de sus bibliotecas, que solo el dueño puede pedir.
    stem: &'static str,
    /// Sus archivos, en minúsculas. Se buscan sin distinguir mayúsculas en
    /// los `.rs` que nombran una función de carga.
    files: &'static [&'static str],
}

/// El pseudoterminal de Windows: el del sistema y el par empaquetado, la DLL
/// y `OpenConsole.exe` (nota 0003).
///
/// Su API son las funciones que prueba una a una el prototipo
/// (`spikes/s4-conpty/src/pty_own.rs:58-73`). Cuatro son del sistema: crear,
/// redimensionar, cerrar y soltar. Nueve son del par y llevan `Conpty`
/// delante: crear, crear como otro usuario, redimensionar, limpiar, mostrar u
/// ocultar, cambiar de ventana madre, soltar, cerrar y cerrar con plazo.
/// Todas acaban en la misma pareja de palabras, o la llevan dentro, y eso es
/// lo que se busca. Así entran también las que traiga otra versión del par y
/// la constante del atributo con el que se le da el pseudoterminal a un
/// proceso hijo, que la lleva en mayúsculas. El tipo de su manejador no la
/// lleva: va como palabra exacta.
static CONPTY: Native = Native {
    label: "ConPTY",
    api_stems: &[concat!("Pseudo", "Console")],
    api_words: &[concat!("HP", "CON")],
    api_prefixes: &[],
    stem: "conpty",
    files: &[concat!("conpty", ".dll")],
};

/// libghostty-vt, que se usa por su ABI de C con un FFI propio (nota 0004).
///
/// Las 44 funciones que declara el prototipo
/// (`spikes/s3-vt/src/ghostty/ffi.rs`) empiezan por el mismo prefijo en
/// minúsculas, y es lo que se busca. Los tipos y las constantes de sus
/// cabeceras empiezan por la misma palabra con mayúsculas y no cuentan: no
/// son símbolos de la biblioteca, y `GhosttyBackend` puede ser un tipo que el
/// dueño ofrezca a los demás.
static GHOSTTY: Native = Native {
    label: "libghostty-vt",
    api_stems: &[],
    api_words: &[],
    api_prefixes: &[concat!("ghostty", "_")],
    stem: "ghostty",
    files: &[
        concat!("ghostty-vt", ".dll"),
        concat!("ghostty-vt", ".so"),
        concat!("ghostty-vt", ".dylib"),
    ],
};

/// La tabla de dueños, en el orden de la de `AGENTS.md`. Ampliarla o
/// recortarla cambia la regla: no se hace para que pase un cambio.
///
/// Las dos filas de las bibliotecas nativas no llevan paquetes con nombre
/// exacto. Los paquetes que las envuelven se reconocen por llevar su nombre
/// dentro (`Native::stem`): `conpty`, `ghostty-vt` o `ghostty-vt-sys`, y
/// también `libghostty-vt`, el nombre de la fila.
static OWNERS: [Owner; 6] = [
    Owner {
        krate: "tg-vt-alacritty",
        packages: &["alacritty_terminal"],
        native: None,
    },
    Owner {
        krate: "tg-vt-ghostty",
        packages: &[],
        native: Some(&GHOSTTY),
    },
    Owner {
        krate: "tg-agent-acp",
        packages: &["agent-client-protocol"],
        native: None,
    },
    Owner {
        krate: "tg-lsp",
        packages: &["lsp-types"],
        native: None,
    },
    Owner {
        krate: "tg-pty",
        packages: &[],
        native: Some(&CONPTY),
    },
    Owner {
        krate: "tg-ide-mcp",
        packages: &["rmcp", "tokio-tungstenite", "tungstenite"],
        native: None,
    },
];

/// Las instrucciones con las que un script de build le dice a cargo qué
/// enlazar, qué pasarle al enlazador o dónde buscar. La primera es un
/// prefijo: vale para la que enlaza una biblioteca, para las que le pasan un
/// argumento al enlazador y para la que añade una carpeta de búsqueda. Se
/// buscan sin el `cargo:` o el `cargo::` de delante, así que valen las dos
/// formas.
const LINK_INSTRUCTIONS: [&str; 3] = [
    concat!("rustc-", "link-"),
    concat!("rustc-cdylib-", "link-arg"),
    concat!("rustc-", "flags"),
];

/// Cómo empiezan los nombres de las funciones que cargan una biblioteca o
/// buscan algo en una ya cargada: las de Windows, las de POSIX y el crate que
/// las envuelve.
const LOADERS: [&str; 8] = [
    concat!("Load", "Library"),
    concat!("Load", "PackagedLibrary"),
    concat!("Get", "ModuleHandle"),
    concat!("Get", "ProcAddress"),
    concat!("Ldr", "LoadDll"),
    concat!("dl", "open"),
    concat!("dl", "sym"),
    concat!("lib", "loading"),
];

/// Las formas de usar una biblioteca nativa que se buscan en un `.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Usage {
    /// Nombrar su API.
    Api,
    /// Enlazarla al compilar.
    Link,
    /// Cargarla al ejecutarse.
    Load,
}

const USAGES: [Usage; 3] = [Usage::Api, Usage::Link, Usage::Load];

impl Usage {
    /// Las líneas de `source` (la primera es la 1) que usan `native` de esta
    /// forma.
    fn lines(self, native: &Native, source: &str) -> Vec<usize> {
        match self {
            Self::Api => api_lines(native, source),
            Self::Link => link_lines(native, source),
            Self::Load => load_lines(native, source),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Problem {
    /// Un crate que no es el dueño depende directamente de un paquete de la
    /// tabla.
    Dependency {
        krate: String,
        /// La carpeta del crate, vista desde la raíz del workspace.
        folder: String,
        /// El paquete del que depende, con el nombre que le da cargo.
        package: String,
        /// Su biblioteca, si cuenta por ella y no por su nombre.
        library: Option<String>,
        /// El paquete de la tabla con el que coincide.
        wanted: &'static str,
        owner: &'static Owner,
    },
    /// Un crate que no es el dueño depende directamente de un paquete que
    /// lleva el nombre de una biblioteca nativa de la tabla.
    NativePackage {
        krate: String,
        folder: String,
        /// El paquete del que depende, con el nombre que le da cargo.
        package: String,
        /// Su biblioteca, si cuenta por ella y no por su nombre.
        library: Option<String>,
        owner: &'static Owner,
        native: &'static Native,
    },
    /// Un `.rs` de un crate que no es el dueño usa una biblioteca nativa.
    Source {
        krate: String,
        folder: String,
        owner: &'static Owner,
        native: &'static Native,
        usage: Usage,
        /// El archivo, visto desde la raíz del workspace.
        file: String,
        line: usize,
    },
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Dependency {
                krate,
                folder,
                package,
                library,
                wanted,
                owner,
            } => {
                let matched = library.as_deref().unwrap_or(package);
                let library = library
                    .as_ref()
                    .map(|library| format!(" (biblioteca `{library}`)"))
                    .unwrap_or_default();
                let counts_as = if matched == *wanted {
                    String::new()
                } else {
                    format!(", que cuenta como `{wanted}`")
                };
                write!(
                    f,
                    "`{krate}` ({folder}) depende directamente de `{package}`{library}{counts_as}, \
                     y solo puede hacerlo su dueño, {}. Usa lo que ofrece `{}` o lleva ese código \
                     a él{}",
                    described(owner),
                    owner.krate,
                    namesake_note(krate, owner)
                )
            }
            Self::NativePackage {
                krate,
                folder,
                package,
                library,
                owner,
                native,
            } => {
                let library = library
                    .as_ref()
                    .map(|library| format!(" (biblioteca `{library}`)"))
                    .unwrap_or_default();
                // Si el paquete se llama como el dueño, es un crate con su
                // nombre en otra carpeta: hay que decirlo.
                let note = match namesake_note(package, owner) {
                    note if note.is_empty() => namesake_note(krate, owner),
                    note => note,
                };
                write!(
                    f,
                    "`{krate}` ({folder}) depende directamente de `{package}`{library}, que por \
                     ese nombre cuenta como {}, y solo puede hacerlo su dueño, {}. Cuenta \
                     cualquier paquete que lleve `{}` en su nombre o en el de su biblioteca, en \
                     mayúsculas o en minúsculas, salvo el propio dueño. Usa lo que ofrece `{}` o \
                     lleva ese código a él{note}",
                    native.label,
                    described(owner),
                    native.stem,
                    owner.krate
                )
            }
            Self::Source {
                krate,
                folder,
                owner,
                native,
                usage: Usage::Api,
                file,
                line,
            } => write!(
                f,
                "`{krate}` ({folder}) nombra la API de {} en {file}:{line}, y solo puede hacerlo \
                 su dueño, {}. Cuenta {}, también en un comentario o en una cadena. Usa lo que \
                 ofrece `{}`; si es un nombre tuyo o un texto, escríbelo de otra forma{}",
                native.label,
                described(owner),
                api_description(native),
                owner.krate,
                namesake_note(krate, owner)
            ),
            Self::Source {
                krate,
                folder,
                owner,
                native,
                usage: Usage::Link,
                file,
                line,
            } => write!(
                f,
                "`{krate}` ({folder}) enlaza {} en {file}:{line}, y solo puede hacerlo su dueño, \
                 {}. Cuenta `{}`, en mayúsculas o en minúsculas, detrás de una instrucción de \
                 enlazado de cargo (las que empiezan por {}) en la misma línea, en el valor de \
                 `name` de un atributo `link` o en lo primero que recibe una macro `link!`, \
                 también en un comentario o en una cadena{}",
                native.label,
                described(owner),
                native.stem,
                quoted_list(&LINK_INSTRUCTIONS, "o"),
                namesake_note(krate, owner)
            ),
            Self::Source {
                krate,
                folder,
                owner,
                native,
                usage: Usage::Load,
                file,
                line,
            } => write!(
                f,
                "`{krate}` ({folder}) nombra una función que carga bibliotecas en {file}:{line}, \
                 en un archivo que también nombra {}, y {} solo puede cargarla su dueño, {}. \
                 Cuenta cualquier palabra que empiece por {}. Descargar ese archivo, comprobarlo \
                 o copiarlo no es cargarlo: hazlo en un `.rs` que no nombre ninguna de esas \
                 funciones{}",
                quoted_list(native.files, "o"),
                native.label,
                described(owner),
                quoted_list(&LOADERS, "o"),
                namesake_note(krate, owner)
            ),
        }
    }
}

/// El dueño y su carpeta, para los mensajes.
fn described(owner: &Owner) -> String {
    format!("`{0}` (crates/core/{0})", owner.krate)
}

/// Lo que se añade al mensaje cuando el crate denunciado se llama como el
/// dueño: sin esto no se entiende por qué no lo es.
fn namesake_note(krate: &str, owner: &Owner) -> String {
    if normalized(krate) == normalized(owner.krate) {
        format!(
            ". `{krate}` lleva el nombre del dueño, pero el dueño es solo el crate que se llama \
             exactamente `{}` y vive en esa carpeta",
            owner.krate
        )
    } else {
        String::new()
    }
}

/// Qué palabras nombran la API de `native`, para los mensajes.
fn api_description(native: &Native) -> String {
    let mut parts = Vec::new();
    for stem in native.api_stems {
        parts.push(format!(
            "cualquier palabra que lleve dentro `{stem}`, en mayúsculas o en minúsculas"
        ));
    }
    for word in native.api_words {
        parts.push(format!("la palabra `{word}`"));
    }
    for prefix in native.api_prefixes {
        parts.push(format!(
            "cualquier palabra que empiece por `{prefix}`, con o sin guiones bajos delante"
        ));
    }
    parts.join(", y ")
}

/// Los elementos entre comillas invertidas y separados por comas, con `last`
/// delante del último: «`a`, `b` o `c`».
fn quoted_list(items: &[&str], last: &str) -> String {
    let quoted: Vec<String> = items.iter().map(|item| format!("`{item}`")).collect();
    match quoted.split_last() {
        Some((tail, head)) if !head.is_empty() => format!("{} {last} {tail}", head.join(", ")),
        _ => quoted.concat(),
    }
}

/// Comprueba los dueños en el workspace de `manifest_path` e imprime el
/// resultado. Devuelve `Err` con la lista de problemas si hay alguno.
pub fn run(cargo: &OsStr, manifest_path: &Path) -> Result<(), String> {
    let metadata = metadata::load(cargo, manifest_path)?;
    let (crates, problems) = check(&metadata)?;
    if problems.is_empty() {
        let packages: usize = OWNERS.iter().map(|owner| owner.packages.len()).sum();
        let natives: Vec<&str> = OWNERS
            .iter()
            .filter_map(|owner| owner.native.map(|native| native.label))
            .collect();
        println!(
            "dueños: {crates} crate(s); solo su dueño pide cada uno de los {packages} paquetes \
             con dueño y los que llevan el nombre de {}, y ningún otro nombra, enlaza ni carga \
             esas bibliotecas",
            natives.join(" o de ")
        );
        return Ok(());
    }
    let mut message = format!(
        "la comprobación de dueños encontró {} problema(s):",
        problems.len()
    );
    for problem in &problems {
        message.push_str("\n  - ");
        message.push_str(&problem.to_string());
    }
    Err(message)
}

/// Revisa cada miembro del workspace. Devuelve cuántos son y qué problemas
/// hay: primero los de las dependencias y después los de los `.rs`, los dos
/// grupos ordenados por crate.
fn check(metadata: &Metadata) -> Result<(usize, Vec<Problem>), String> {
    let mut problems = dependency_problems(metadata)?;
    problems.extend(source_problems(metadata)?);
    Ok((metadata.members()?.len(), problems))
}

/// `true` si `package` es el dueño de la fila `owner`: se llama exactamente
/// como dice la fila y su `Cargo.toml` es `crates/core/<nombre>/Cargo.toml`.
///
/// `crates` y `core` se comparan sin distinguir mayúsculas, como en la
/// comprobación de capas, porque en Windows y macOS `Crates/Core` es la misma
/// carpeta. El nombre de la carpeta del crate, no: ante una variante, mejor
/// permitir de menos.
fn is_owner(metadata: &Metadata, package: &Package, owner: &Owner) -> bool {
    if package.name != owner.krate {
        return false;
    }
    let Ok(relative) = package.manifest_path.strip_prefix(&metadata.workspace_root) else {
        return false;
    };
    let parts: Vec<&OsStr> = relative.components().map(|part| part.as_os_str()).collect();
    match parts.as_slice() {
        [crates, core, folder, _manifest] => {
            crates.eq_ignore_ascii_case("crates")
                && core.eq_ignore_ascii_case("core")
                && *folder == OsStr::new(owner.krate)
        }
        _ => false,
    }
}

/// La carpeta de un miembro, vista desde la raíz del workspace.
fn folder_of(metadata: &Metadata, package: &Package) -> String {
    let folder = package.manifest_path.parent().unwrap_or(Path::new(""));
    let folder = metadata.relative(folder);
    if folder.is_empty() {
        "la raíz del workspace".to_owned()
    } else {
        folder
    }
}

/// Regla 1: los miembros que piden directamente, sin ser su dueño, un paquete
/// de la tabla o uno que lleva el nombre de una biblioteca nativa de la
/// tabla.
fn dependency_problems(metadata: &Metadata) -> Result<Vec<Problem>, String> {
    let resolve = metadata
        .resolve
        .as_ref()
        .ok_or("`cargo metadata` no devolvió el grafo de dependencias (`resolve`)")?;
    let packages: HashMap<&str, &Package> = metadata
        .packages
        .iter()
        .map(|package| (package.id.as_str(), package))
        .collect();

    let mut problems = Vec::new();
    // `members` viene ordenado por nombre, y las dependencias se ordenan
    // aquí, así que el informe sale igual en cada ejecución.
    for member in metadata.members()? {
        let node = resolve
            .nodes
            .iter()
            .find(|node| node.id == member.id)
            .ok_or_else(|| {
                format!(
                    "`cargo metadata` no da las dependencias de `{}`",
                    member.name
                )
            })?;
        let mut dependencies = Vec::new();
        for id in &node.dependencies {
            let package = packages
                .get(id.as_str())
                .ok_or_else(|| format!("`cargo metadata` no describe el paquete {id}"))?;
            dependencies.push(*package);
        }
        dependencies.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));

        for dependency in dependencies {
            for owner in &OWNERS {
                if is_owner(metadata, member, owner) {
                    continue;
                }
                for wanted in owner.packages {
                    let Some(library) = matched_by(dependency, wanted) else {
                        continue;
                    };
                    problems.push(Problem::Dependency {
                        krate: member.name.clone(),
                        folder: folder_of(metadata, member),
                        package: dependency.name.clone(),
                        library: library.map(str::to_owned),
                        wanted,
                        owner,
                    });
                }
                // El dueño lleva en su nombre el de su biblioteca, y pedirlo
                // a él es lo que la regla quiere.
                if let Some(native) = owner.native
                    && !is_owner(metadata, dependency, owner)
                    && let Some(library) = carried_by(dependency, native.stem)
                {
                    problems.push(Problem::NativePackage {
                        krate: member.name.clone(),
                        folder: folder_of(metadata, member),
                        package: dependency.name.clone(),
                        library: library.map(str::to_owned),
                        owner,
                        native,
                    });
                }
            }
        }
    }
    Ok(problems)
}

/// Si `package` es el paquete `wanted` de la tabla, por qué lo es:
/// `Some(None)` por su nombre y `Some(Some(biblioteca))` por el de su
/// biblioteca, que cargo deja cambiar con `[lib] name` y es el que usa el
/// código. `None` si no lo es.
///
/// Los nombres se comparan como en la comprobación de capas: en minúsculas y
/// con `_` donde haya `-`. Ante una variante de un nombre con dueño, mejor
/// prohibir de más.
fn matched_by<'a>(package: &'a Package, wanted: &str) -> Option<Option<&'a str>> {
    let wanted = normalized(wanted);
    if normalized(&package.name) == wanted {
        return Some(None);
    }
    libraries(package)
        .into_iter()
        .find(|library| normalized(library) == wanted)
        .map(Some)
}

/// Si `package` lleva `stem`, el nombre de una biblioteca nativa, dentro del
/// suyo o del de su biblioteca, por cuál de los dos: `Some(None)` por el
/// suyo y `Some(Some(biblioteca))` por el de su biblioteca. `None` si no lo
/// lleva.
///
/// Se compara como en `matched_by`, pero basta con que lo lleve dentro: los
/// paquetes que envuelven una biblioteca nativa se llaman de muchas formas
/// (`conpty`, `ghostty-vt`, `ghostty-vt-sys`) y aparecen nuevos. `stem` va
/// en minúsculas y sin guiones, así que no le afecta que `-` y `_` cuenten
/// como iguales.
fn carried_by<'a>(package: &'a Package, stem: &str) -> Option<Option<&'a str>> {
    if normalized(&package.name).contains(stem) {
        return Some(None);
    }
    libraries(package)
        .into_iter()
        .find(|library| normalized(library).contains(stem))
        .map(Some)
}

/// Regla 2: los `.rs` de cada miembro que usan una biblioteca nativa de la
/// que el miembro no es dueño.
fn source_problems(metadata: &Metadata) -> Result<Vec<Problem>, String> {
    let mut problems = Vec::new();
    for member in metadata.members()? {
        let guarded: Vec<(&'static Owner, &'static Native)> = OWNERS
            .iter()
            .filter_map(|owner| owner.native.map(|native| (owner, native)))
            .filter(|(owner, _)| !is_owner(metadata, member, owner))
            .collect();
        let folder = member
            .manifest_path
            .parent()
            .ok_or_else(|| format!("{} no está en una carpeta", member.manifest_path.display()))?;
        for file in &rust_files(folder)?.files {
            let source = read(file)?;
            for (owner, native) in &guarded {
                for usage in USAGES {
                    for line in usage.lines(native, &source) {
                        problems.push(Problem::Source {
                            krate: member.name.clone(),
                            folder: folder_of(metadata, member),
                            owner,
                            native,
                            usage,
                            file: metadata.relative(file),
                            line,
                        });
                    }
                }
            }
        }
    }
    Ok(problems)
}

/// Líneas con una palabra que nombra la API de `native` (ver `names_api`).
fn api_lines(native: &Native, source: &str) -> Vec<usize> {
    let mut lines: Vec<usize> = words(source)
        .filter(|(start, word)| {
            readings(source, *start, word)
                .into_iter()
                .any(|reading| names_api(native, reading))
        })
        .map(|(start, _)| line_at(source, start))
        .collect();
    lines.dedup();
    lines
}

/// Las formas de leer `word`, la palabra de `source` que empieza en `start`:
/// ella misma y, si va pegada a una barra invertida, también lo que queda al
/// quitarle la letra de un escape de cadena (`\n`, `\t`, `\0`) o la `x` y las
/// dos cifras de uno como `\x7f`.
///
/// En `"uno\ndos"` la segunda palabra que se lee es `ndos`, y la cadena
/// nombra `dos`. Solo importa para lo que se compara con el principio de la
/// palabra o con la palabra entera.
fn readings<'a>(source: &str, start: usize, word: &'a str) -> Vec<&'a str> {
    let mut readings = vec![word];
    if source[..start].ends_with('\\') {
        readings.extend(word.get(1..));
        if word.starts_with('x') {
            readings.extend(word.get(3..));
        }
    }
    readings
}

/// `true` si `word`, una racha de letras ASCII, dígitos y `_`, nombra la API
/// de `native`: lleva dentro uno de sus trozos, es una de sus palabras o
/// empieza por uno de sus prefijos. Los guiones bajos de delante no cuentan
/// para el prefijo: en algunos sistemas el símbolo de C los lleva.
fn names_api(native: &Native, word: &str) -> bool {
    let lowercase = word.to_ascii_lowercase();
    native
        .api_stems
        .iter()
        .any(|stem| lowercase.contains(&stem.to_ascii_lowercase()))
        || native.api_words.contains(&word)
        || native
            .api_prefixes
            .iter()
            .any(|prefix| word.trim_start_matches('_').starts_with(prefix))
}

/// Líneas que enlazan `native`. Su nombre (`Native::stem`), sin distinguir
/// mayúsculas, tiene que estar en uno de estos tres sitios:
///
/// - detrás de una de `LINK_INSTRUCTIONS` y antes del final de la línea. El
///   nombre de otra línea no cuenta, como en la regla de `lints.rs` sobre las
///   instrucciones de build;
/// - en el valor de `name` de un atributo de enlazado (ver
///   `attribute_names`);
/// - en lo primero que recibe la macro que se llama como ese atributo (ver
///   `macro_library`).
fn link_lines(native: &Native, source: &str) -> Vec<usize> {
    let names_library = |text: &str| text.to_ascii_lowercase().contains(native.stem);
    let mut lines = Vec::new();
    for instruction in LINK_INSTRUCTIONS {
        for (start, _) in source.match_indices(instruction) {
            let rest = &source[start + instruction.len()..];
            let rest = &rest[..rest.find('\n').unwrap_or(rest.len())];
            if names_library(rest) {
                lines.push(line_at(source, start));
            }
        }
    }
    for (start, word) in words(source) {
        if word != "link" {
            continue;
        }
        let after = &source[start + word.len()..];
        if attribute_names(after).into_iter().any(names_library)
            || macro_library(after).is_some_and(names_library)
        {
            lines.push(line_at(source, start));
        }
    }
    lines.sort_unstable();
    lines.dedup();
    lines
}

/// Los valores de `name` de la lista entre paréntesis con la que empieza
/// `after`, lo que sigue a la palabra del atributo de enlazado, tal como
/// están escritos: en `#[link(name = "user32", kind = "dylib")]`, uno, con
/// sus comillas.
///
/// No se exige que la palabra vaya detrás de `#[`, porque el atributo también
/// puede ir dentro de un `cfg_attr` o de una macro. Se exige `name` seguido
/// de `=` entre los paréntesis, con espacios o comentarios en medio, que es
/// lo que distingue al atributo de una función que se llame igual: una
/// llamada como `link(&origen, &destino)` no lleva ninguno. El valor es lo
/// que sigue al `=` hasta la primera coma, el primer paréntesis de cierre o
/// el final de la línea, sea una cadena o no.
///
/// Si el paréntesis no se cierra, solo se mira lo que queda de su línea. Pasa
/// con un texto que no es código, como una dirección entre paréntesis en un
/// comentario, cuyas dos barras se toman por otro comentario: sin ese límite
/// se leería como lista todo el resto del archivo.
fn attribute_names(after: &str) -> Vec<&str> {
    let Some(inner) = skip_trivia(after).strip_prefix('(') else {
        return Vec::new();
    };
    let list = match parenthesized(after) {
        Some(list) if list.len() < inner.len() => list,
        _ => &inner[..inner.find('\n').unwrap_or(inner.len())],
    };
    words(list)
        .filter(|(_, word)| *word == "name")
        .filter_map(|(start, word)| {
            let value = skip_trivia(&list[start + word.len()..]).strip_prefix('=')?;
            // `==` compara y `=>` abre una rama de `match`.
            if value.starts_with(['=', '>']) {
                return None;
            }
            let value = skip_trivia(value);
            Some(&value[..value.find([',', ')', '\n']).unwrap_or(value.len())])
        })
        .collect()
}

/// Si `after`, lo que sigue a la palabra del atributo de enlazado, es la
/// llamada a una macro (`!` y un delimitador, con espacios o comentarios en
/// medio), lo primero que recibe, hasta el primer espacio o la primera coma.
///
/// Es la macro con la que `windows-link` y `windows-targets` importan una
/// función de una DLL, como en `link!("user32.dll" "system" fn ...)`: la
/// biblioteca es siempre lo primero.
fn macro_library(after: &str) -> Option<&str> {
    let body = skip_trivia(macro_body(after)?);
    let end = body
        .find(|character: char| character.is_whitespace() || character == ',')
        .unwrap_or(body.len());
    Some(&body[..end])
}

/// Líneas que nombran una función de carga (una palabra que empieza por una
/// de `LOADERS`), si `source` nombra además uno de los archivos de `native`,
/// sin distinguir mayúsculas, en cualquier sitio.
///
/// Va por archivo y no por línea: lo normal es montar la ruta en una línea y
/// cargarla en otra. Un `.rs` que solo nombra el archivo, para descargarlo o
/// copiarlo, no se denuncia.
fn load_lines(native: &Native, source: &str) -> Vec<usize> {
    let lowercase = source.to_ascii_lowercase();
    if !native.files.iter().any(|file| lowercase.contains(file)) {
        return Vec::new();
    }
    let mut lines: Vec<usize> = words(source)
        .filter(|(start, word)| {
            readings(source, *start, word)
                .into_iter()
                .any(|reading| LOADERS.iter().any(|loader| reading.starts_with(loader)))
        })
        .map(|(start, _)| line_at(source, start))
        .collect();
    lines.dedup();
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::{Node, Resolve, Target};
    use crate::testing::{GIT_URL, TempWorkspace, cargo};
    use std::path::PathBuf;

    /// Quita los puntos medios de un ejemplo.
    ///
    /// Este archivo también pasa por la comprobación, y `xtask` no es dueño
    /// de nada: un ejemplo con el nombre de una función del pseudoterminal
    /// escrito tal cual lo denunciaría a él. Por eso cada nombre vigilado
    /// lleva aquí un punto medio que lo parte, y los tests lo quitan justo
    /// antes de usar el ejemplo.
    fn real(text: &str) -> String {
        text.replace('·', "")
    }

    /// La raíz del repositorio: la carpeta que contiene a `xtask/`.
    fn repository_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf()
    }

    // ---------------------------------------------------------------
    // La tabla.
    // ---------------------------------------------------------------

    /// Los paquetes con dueño, escritos aquí aparte, sin tomarlos de la
    /// tabla, para que un error en uno de los dos sitios no pase
    /// desapercibido: (paquete, dueño).
    const PACKAGES: [(&str, &str); 6] = [
        ("alacritty_terminal", "tg-vt-alacritty"),
        ("agent-client-protocol", "tg-agent-acp"),
        ("lsp-types", "tg-lsp"),
        ("rmcp", "tg-ide-mcp"),
        ("tokio-tungstenite", "tg-ide-mcp"),
        ("tungstenite", "tg-ide-mcp"),
    ];

    #[test]
    fn la_tabla_tiene_los_paquetes_y_los_duenos_esperados() {
        let table: Vec<(&str, &str)> = OWNERS
            .iter()
            .flat_map(|owner| owner.packages.iter().map(|package| (*package, owner.krate)))
            .collect();
        assert_eq!(table, PACKAGES);

        let natives: Vec<(&str, &str)> = OWNERS
            .iter()
            .filter_map(|owner| owner.native.map(|native| (native.label, owner.krate)))
            .collect();
        assert_eq!(
            natives,
            [("libghostty-vt", "tg-vt-ghostty"), ("ConPTY", "tg-pty")]
        );
    }

    #[test]
    fn cada_dependencia_tiene_un_unico_dueno() {
        let mut owners: Vec<&str> = OWNERS.iter().map(|owner| owner.krate).collect();
        owners.sort_unstable();
        owners.dedup();
        assert_eq!(owners.len(), OWNERS.len());

        let mut packages: Vec<String> = OWNERS
            .iter()
            .flat_map(|owner| owner.packages.iter().map(|package| normalized(package)))
            .collect();
        packages.sort_unstable();
        let total = packages.len();
        packages.dedup();
        assert_eq!(packages.len(), total);
    }

    #[test]
    fn lo_que_se_busca_sin_distinguir_mayusculas_esta_en_minusculas() {
        for native in [&CONPTY, &GHOSTTY] {
            assert_eq!(native.stem, native.stem.to_ascii_lowercase());
            // Sin guiones: se busca dentro de nombres de paquete en los que
            // `-` y `_` cuentan como iguales.
            assert!(!native.stem.is_empty());
            assert!(
                native.stem.chars().all(|c| c.is_ascii_lowercase()),
                "{}",
                native.stem
            );
            // La biblioteca lleva esa palabra en su nombre.
            assert!(native.label.to_ascii_lowercase().contains(native.stem));
            for file in native.files {
                assert_eq!(*file, file.to_ascii_lowercase());
                // El archivo lleva el nombre con el que se enlaza.
                assert!(file.contains(native.stem), "{file}");
            }
        }
    }

    #[test]
    fn el_nombre_del_dueno_no_lleva_el_de_la_biblioteca_de_otro() {
        // Si lo llevara, pedir a ese dueño contaría como pedir un paquete de
        // la biblioteca del otro.
        for owner in &OWNERS {
            for other in &OWNERS {
                let Some(native) = other.native else {
                    continue;
                };
                if owner.krate != other.krate {
                    assert!(
                        !normalized(owner.krate).contains(native.stem),
                        "{} lleva `{}`",
                        owner.krate,
                        native.stem
                    );
                }
            }
        }
    }

    /// Lo que va entre comillas invertidas en `text`.
    fn backticked(text: &str) -> Vec<String> {
        text.split('`')
            .skip(1)
            .step_by(2)
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn la_tabla_es_la_de_agents_md() {
        let agents = std::fs::read_to_string(repository_root().join("AGENTS.md")).unwrap();
        // Cada fila: las dependencias de la primera columna y el crate de la
        // segunda. Una dependencia sin comillas invertidas, como ConPTY, es
        // el texto de la celda.
        let rows: Vec<(Vec<String>, String)> = agents
            .lines()
            .skip_while(|line| line.trim() != "| Dependencia | Crate dueño |")
            .skip(2)
            .map_while(|line| line.trim().strip_prefix('|'))
            .map(|row| {
                let (dependencies, owner) = row.split_once('|').unwrap();
                let mut names = backticked(dependencies);
                if names.is_empty() {
                    names.push(dependencies.trim().to_owned());
                }
                (names, backticked(owner).remove(0))
            })
            .collect();

        let table: Vec<(Vec<String>, String)> = OWNERS
            .iter()
            .map(|owner| {
                let names = match (owner.packages, owner.native) {
                    ([], Some(native)) => vec![native.label.to_owned()],
                    (packages, _) => packages.iter().map(|name| (*name).to_owned()).collect(),
                };
                (names, owner.krate.to_owned())
            })
            .collect();

        assert_eq!(rows, table);
    }

    // ---------------------------------------------------------------
    // Regla 1, con un grafo escrito a mano: rápido, sin tocar el disco.
    // ---------------------------------------------------------------

    /// Un miembro del workspace: (nombre, carpeta, dependencias directas).
    type Member<'a> = (&'a str, &'a str, &'a [&'a str]);
    /// Un paquete de fuera: (nombre, biblioteca, dependencias directas).
    type External<'a> = (&'a str, &'a str, &'a [&'a str]);

    /// Lo que `cargo metadata` pone en `source` a un paquete de crates.io.
    const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";

    fn package(name: &str, library: &str, folder: PathBuf, source: Option<&str>) -> Package {
        Package {
            id: name.to_owned(),
            name: name.to_owned(),
            source: source.map(str::to_owned),
            manifest_path: folder.join("Cargo.toml"),
            targets: vec![Target {
                name: library.to_owned(),
                kind: vec!["lib".to_owned()],
                src_path: folder.join("src/lib.rs"),
            }],
        }
    }

    fn node(name: &str, dependencies: &[&str]) -> Node {
        Node {
            id: name.to_owned(),
            dependencies: dependencies.iter().map(|d| (*d).to_owned()).collect(),
        }
    }

    /// Construye el `Metadata` de un workspace inventado. Cada paquete usa su
    /// nombre como identificador. La biblioteca de un miembro se llama como
    /// él, con `_` donde haya `-`.
    fn workspace(members: &[Member], externals: &[External]) -> Metadata {
        let root = PathBuf::from("/ws");
        let mut packages = Vec::new();
        let mut nodes = Vec::new();
        for (name, folder, dependencies) in members {
            let library = name.replace('-', "_");
            packages.push(package(name, &library, root.join(folder), None));
            nodes.push(node(name, dependencies));
        }
        for (name, library, dependencies) in externals {
            let folder = PathBuf::from("/registry").join(name);
            packages.push(package(name, library, folder, Some(CRATES_IO)));
            nodes.push(node(name, dependencies));
        }
        Metadata {
            packages,
            workspace_members: members.iter().map(|m| m.0.to_owned()).collect(),
            workspace_root: root,
            resolve: Some(Resolve { nodes }),
        }
    }

    fn dependency_messages(metadata: &Metadata) -> Vec<String> {
        dependency_problems(metadata)
            .unwrap()
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    #[test]
    fn solo_el_dueno_puede_pedir_cada_paquete_de_su_fila() {
        for (package, owner) in PACKAGES {
            let library = package.replace('-', "_");
            let owner_folder = format!("crates/core/{owner}");

            // El dueño, solo: pasa.
            let metadata = workspace(
                &[(owner, owner_folder.as_str(), &[package])],
                &[(package, library.as_str(), &[])],
            );
            assert_eq!(
                dependency_messages(&metadata),
                Vec::<String>::new(),
                "{package}"
            );

            // Otro crate, aunque el dueño también la pida: falla el otro.
            let metadata = workspace(
                &[
                    (owner, owner_folder.as_str(), &[package]),
                    ("tg-otro", "crates/core/tg-otro", &[package]),
                ],
                &[(package, library.as_str(), &[])],
            );
            let found = dependency_messages(&metadata);
            assert_eq!(found.len(), 1, "{package}: {found:?}");
            let start = format!(
                "`tg-otro` (crates/core/tg-otro) depende directamente de `{package}`, y solo \
                 puede hacerlo su dueño, `{owner}` (crates/core/{owner})."
            );
            assert!(found[0].starts_with(&start), "{package}: {found:?}");
            assert!(!found[0].contains("lleva el nombre"), "{found:?}");
        }
    }

    #[test]
    fn un_crate_de_cualquier_capa_que_no_sea_el_dueno_falla() {
        let metadata = workspace(
            &[
                ("tg-app", "crates/bins/tg-app", &["rmcp"]),
                ("tg-shell", "crates/ui/tg-shell", &["lsp-types"]),
                ("xtask", "xtask", &["tungstenite"]),
            ],
            &[
                ("lsp-types", "lsp_types", &[]),
                ("rmcp", "rmcp", &[]),
                ("tungstenite", "tungstenite", &[]),
            ],
        );

        let found = dependency_messages(&metadata);

        assert_eq!(found.len(), 3, "{found:?}");
        for (message, start) in found.iter().zip([
            "`tg-app` (crates/bins/tg-app) depende directamente de `rmcp`",
            "`tg-shell` (crates/ui/tg-shell) depende directamente de `lsp-types`",
            "`xtask` (xtask) depende directamente de `tungstenite`",
        ]) {
            assert!(message.starts_with(start), "{message}");
        }
    }

    #[test]
    fn lo_que_llega_a_traves_del_dueno_o_de_un_paquete_de_fuera_no_cuenta() {
        let metadata = workspace(
            &[
                (
                    "tg-vt-alacritty",
                    "crates/core/tg-vt-alacritty",
                    &["alacritty_terminal"],
                ),
                ("tg-term", "crates/core/tg-term", &["tg-vt-alacritty"]),
                ("tg-app", "crates/bins/tg-app", &["tg-term", "envoltorio"]),
            ],
            &[
                ("alacritty_terminal", "alacritty_terminal", &[]),
                ("envoltorio", "envoltorio", &["rmcp", "tokio-tungstenite"]),
                ("rmcp", "rmcp", &[]),
                ("tokio-tungstenite", "tokio_tungstenite", &["tungstenite"]),
                ("tungstenite", "tungstenite", &[]),
            ],
        );

        assert_eq!(dependency_messages(&metadata), Vec::<String>::new());
    }

    #[test]
    fn el_dueno_de_una_fila_no_lo_es_de_las_demas() {
        let metadata = workspace(
            &[("tg-lsp", "crates/core/tg-lsp", &["lsp-types", "rmcp"])],
            &[("lsp-types", "lsp_types", &[]), ("rmcp", "rmcp", &[])],
        );

        let found = dependency_messages(&metadata);

        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("depende directamente de `rmcp`"));
        assert!(found[0].contains("`tg-ide-mcp` (crates/core/tg-ide-mcp)"));
    }

    #[test]
    fn los_nombres_se_comparan_sin_distinguir_mayusculas_ni_guiones() {
        for (name, wanted) in [
            ("Alacritty_Terminal", "alacritty_terminal"),
            ("alacritty-terminal", "alacritty_terminal"),
            ("ALACRITTY-TERMINAL", "alacritty_terminal"),
            ("lsp_types", "lsp-types"),
            ("LSP-Types", "lsp-types"),
            ("Agent_Client-Protocol", "agent-client-protocol"),
            ("RMCP", "rmcp"),
            ("tokio_tungstenite", "tokio-tungstenite"),
            ("Tungstenite", "tungstenite"),
        ] {
            let metadata = workspace(
                &[("tg-otro", "crates/core/tg-otro", &[name])],
                &[(name, "otra_cosa", &[])],
            );
            let found = dependency_messages(&metadata);
            assert_eq!(found.len(), 1, "{name}: {found:?}");
            let named =
                format!("depende directamente de `{name}`, que cuenta como `{wanted}`, y solo");
            assert!(found[0].contains(&named), "{name}: {found:?}");
        }
    }

    #[test]
    fn un_nombre_parecido_no_cuenta() {
        for name in [
            "alacritty",
            "alacritty_terminal_extra",
            "my-rmcp",
            "rmcp-macros",
            "lsp-types-macros",
            "lsp-server",
            "tungstenite-rustls",
            "tokio",
            "agent-client",
            "tg-vt-alacritty",
            // Envuelven una biblioteca nativa sin llevar su nombre, o se le
            // parecen.
            "pty",
            "portable-pty",
            "winpty-rs",
            "con-pty",
            "ghost",
            "ghost-tty",
            "libghost-vt",
        ] {
            let library = name.replace('-', "_");
            let metadata = workspace(
                &[("tg-otro", "crates/core/tg-otro", &[name])],
                &[(name, library.as_str(), &[])],
            );
            assert_eq!(
                dependency_messages(&metadata),
                Vec::<String>::new(),
                "{name}"
            );
        }
    }

    #[test]
    fn la_biblioteca_de_un_paquete_con_otro_nombre_tambien_cuenta() {
        for (library, counts_as) in [
            ("alacritty_terminal", ""),
            ("lsp_types", ", que cuenta como `lsp-types`"),
            ("RMCP", ", que cuenta como `rmcp`"),
            ("Tokio_Tungstenite", ", que cuenta como `tokio-tungstenite`"),
        ] {
            let metadata = workspace(
                &[("tg-otro", "crates/core/tg-otro", &["motor"])],
                &[("motor", library, &[])],
            );
            let found = dependency_messages(&metadata);
            assert_eq!(found.len(), 1, "{library}: {found:?}");
            let named = format!(
                "depende directamente de `motor` (biblioteca `{library}`){counts_as}, y solo"
            );
            assert!(found[0].contains(&named), "{library}: {found:?}");
        }
    }

    #[test]
    fn un_binario_o_un_test_con_ese_nombre_no_cuenta() {
        let mut metadata = workspace(
            &[("tg-otro", "crates/core/tg-otro", &["herramienta"])],
            &[("herramienta", "herramienta", &[])],
        );
        for kind in ["bin", "example", "test", "bench", "custom-build"] {
            metadata.packages[1].targets.push(Target {
                name: "rmcp".to_owned(),
                kind: vec![kind.to_owned()],
                src_path: PathBuf::from("src/main.rs"),
            });
        }

        assert_eq!(dependency_messages(&metadata), Vec::<String>::new());
    }

    /// Paquetes que llevan el nombre de una biblioteca nativa: (paquete, cómo
    /// se llama la biblioteca en la tabla, su dueño). Los ocho primeros
    /// salían en `cargo search` el 2026-12-19; los demás son inventados: con
    /// mayúsculas, con el otro guion, en medio del nombre y recortado.
    const NATIVE_PACKAGES: [(&str, &str, &str); 12] = [
        ("conpty", "ConPTY", "tg-pty"),
        ("conpty-oxide", "ConPTY", "tg-pty"),
        ("conpty-bin-vendored", "ConPTY", "tg-pty"),
        ("conpty-assets", "ConPTY", "tg-pty"),
        ("libghostty-vt", "libghostty-vt", "tg-vt-ghostty"),
        ("ghostty-vt", "libghostty-vt", "tg-vt-ghostty"),
        ("ghostty-vt-sys", "libghostty-vt", "tg-vt-ghostty"),
        ("ratatui-ghostty", "libghostty-vt", "tg-vt-ghostty"),
        ("ConPTY", "ConPTY", "tg-pty"),
        ("win_conpty_sys", "ConPTY", "tg-pty"),
        ("LibGhostty_VT", "libghostty-vt", "tg-vt-ghostty"),
        ("libghostty", "libghostty-vt", "tg-vt-ghostty"),
    ];

    #[test]
    fn un_paquete_con_el_nombre_de_una_biblioteca_nativa_solo_lo_pide_su_dueno() {
        for (package, label, owner) in NATIVE_PACKAGES {
            let owner_folder = format!("crates/core/{owner}");

            // El dueño, solo: pasa.
            let metadata = workspace(
                &[(owner, owner_folder.as_str(), &[package])],
                &[(package, "otra_cosa", &[])],
            );
            assert_eq!(
                dependency_messages(&metadata),
                Vec::<String>::new(),
                "{package}"
            );

            // Otro crate, aunque el dueño también lo pida: falla el otro, y
            // solo por el paquete, no por depender del dueño.
            let metadata = workspace(
                &[
                    (owner, owner_folder.as_str(), &[package]),
                    ("tg-otro", "crates/core/tg-otro", &[package, owner]),
                ],
                &[(package, "otra_cosa", &[])],
            );
            let found = dependency_messages(&metadata);
            assert_eq!(found.len(), 1, "{package}: {found:?}");
            let start = format!(
                "`tg-otro` (crates/core/tg-otro) depende directamente de `{package}`, que por \
                 ese nombre cuenta como {label}, y solo puede hacerlo su dueño, `{owner}` \
                 (crates/core/{owner})."
            );
            assert!(found[0].starts_with(&start), "{package}: {found:?}");
            let stem = if owner == "tg-pty" {
                "conpty"
            } else {
                "ghostty"
            };
            let end = format!(
                " Cuenta cualquier paquete que lleve `{stem}` en su nombre o en el de su \
                 biblioteca, en mayúsculas o en minúsculas, salvo el propio dueño. Usa lo que \
                 ofrece `{owner}` o lleva ese código a él"
            );
            assert!(found[0].ends_with(&end), "{package}: {found:?}");
        }
    }

    #[test]
    fn la_biblioteca_con_el_nombre_de_una_biblioteca_nativa_tambien_cuenta() {
        for (library, label) in [
            ("conpty", "ConPTY"),
            ("ConPTY_sys", "ConPTY"),
            ("vt_ghostty", "libghostty-vt"),
            ("Ghostty_VT", "libghostty-vt"),
            ("LibGhostty", "libghostty-vt"),
        ] {
            let metadata = workspace(
                &[("tg-otro", "crates/core/tg-otro", &["motor"])],
                &[("motor", library, &[])],
            );
            let found = dependency_messages(&metadata);
            assert_eq!(found.len(), 1, "{library}: {found:?}");
            let named = format!(
                "depende directamente de `motor` (biblioteca `{library}`), que por ese nombre \
                 cuenta como {label}, y solo"
            );
            assert!(found[0].contains(&named), "{library}: {found:?}");
        }
    }

    #[test]
    fn depender_del_dueno_de_una_biblioteca_nativa_no_cuenta() {
        // `tg-vt-ghostty` lleva en su nombre el de su biblioteca, y lo piden
        // los crates que usan lo que ofrece.
        let metadata = workspace(
            &[
                ("tg-pty", "crates/core/tg-pty", &["conpty"]),
                (
                    "tg-vt-ghostty",
                    "crates/core/tg-vt-ghostty",
                    &["ghostty-vt-sys"],
                ),
                (
                    "tg-term",
                    "crates/core/tg-term",
                    &["tg-pty", "tg-vt-ghostty"],
                ),
                (
                    "tg-app",
                    "crates/bins/tg-app",
                    &["tg-term", "tg-vt-ghostty", "portable-pty"],
                ),
            ],
            &[
                ("conpty", "conpty", &[]),
                ("ghostty-vt-sys", "vt_sys", &[]),
                // Lo indirecto, a través de un paquete de fuera, tampoco.
                ("portable-pty", "portable_pty", &["conpty"]),
            ],
        );

        assert_eq!(dependency_messages(&metadata), Vec::<String>::new());
    }

    #[test]
    fn un_crate_con_el_nombre_del_dueno_en_otra_carpeta_cuenta_como_un_paquete_mas() {
        let metadata = workspace(
            &[
                ("tg-term", "crates/core/tg-term", &["tg-vt-ghostty"]),
                ("tg-vt-ghostty", "crates/ui/tg-vt-ghostty", &[]),
            ],
            &[],
        );

        let found = dependency_messages(&metadata);

        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].starts_with(
                "`tg-term` (crates/core/tg-term) depende directamente de `tg-vt-ghostty`, que \
                 por ese nombre cuenta como libghostty-vt, y solo puede hacerlo su dueño, \
                 `tg-vt-ghostty` (crates/core/tg-vt-ghostty)."
            ),
            "{found:?}"
        );
        assert!(
            found[0].ends_with(
                "`tg-vt-ghostty` lleva el nombre del dueño, pero el dueño es solo el crate que \
                 se llama exactamente `tg-vt-ghostty` y vive en esa carpeta"
            ),
            "{found:?}"
        );
    }

    #[test]
    fn el_dueno_de_una_biblioteca_nativa_no_puede_pedir_los_paquetes_de_la_otra() {
        let metadata = workspace(
            &[
                ("tg-pty", "crates/core/tg-pty", &["conpty", "ghostty-vt"]),
                (
                    "tg-vt-ghostty",
                    "crates/core/tg-vt-ghostty",
                    &["conpty", "ghostty-vt", "tg-pty"],
                ),
            ],
            &[("conpty", "conpty", &[]), ("ghostty-vt", "vt", &[])],
        );

        let found = dependency_messages(&metadata);

        assert_eq!(found.len(), 2, "{found:?}");
        assert!(
            found[0].starts_with(
                "`tg-pty` (crates/core/tg-pty) depende directamente de `ghostty-vt`, que por ese \
                 nombre cuenta como libghostty-vt, y solo puede hacerlo su dueño, `tg-vt-ghostty`"
            ),
            "{found:?}"
        );
        assert!(
            found[1].starts_with(
                "`tg-vt-ghostty` (crates/core/tg-vt-ghostty) depende directamente de `conpty`, \
                 que por ese nombre cuenta como ConPTY, y solo puede hacerlo su dueño, `tg-pty`"
            ),
            "{found:?}"
        );
    }

    #[test]
    fn la_procedencia_del_paquete_no_cambia_nada() {
        // De otro registro, de git (un fork) y de una carpeta que no es
        // miembro del workspace.
        let fork = format!("git+https://example.invalid/fork#{}", "0".repeat(40));
        for source in [
            Some("registry+https://example.invalid/otro-indice"),
            Some(fork.as_str()),
            None,
        ] {
            let mut metadata = workspace(
                &[("tg-otro", "crates/core/tg-otro", &["rmcp"])],
                &[("rmcp", "rmcp", &[])],
            );
            metadata.packages[1].source = source.map(str::to_owned);
            let found = dependency_messages(&metadata);
            assert_eq!(found.len(), 1, "{source:?}: {found:?}");
        }

        // Un fork que es miembro del workspace y se llama igual.
        let metadata = workspace(
            &[
                ("rmcp", "crates/core/rmcp", &[]),
                ("tg-otro", "crates/core/tg-otro", &["rmcp"]),
                ("tg-ide-mcp", "crates/core/tg-ide-mcp", &["rmcp"]),
            ],
            &[],
        );
        let found = dependency_messages(&metadata);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].starts_with("`tg-otro` (crates/core/tg-otro) depende"));
    }

    #[test]
    fn un_crate_con_el_nombre_del_dueno_fuera_de_su_carpeta_no_es_el_dueno() {
        for (name, folder) in [
            ("tg-vt-alacritty", "crates/ui/tg-vt-alacritty"),
            ("tg-vt-alacritty", "crates/bins/tg-vt-alacritty"),
            ("tg-vt-alacritty", "crates/core/vt"),
            ("tg-vt-alacritty", "crates/core/tg-vt-alacritty/interno"),
            ("tg-vt-alacritty", "crates/tg-vt-alacritty"),
            ("tg-vt-alacritty", "otra/core/tg-vt-alacritty"),
            ("tg-vt-alacritty", "tg-vt-alacritty"),
            ("tg-vt-alacritty", "xtask"),
            ("tg-vt-alacritty", ""),
            // El nombre tiene que ser exacto, y el de la carpeta también.
            ("TG-VT-ALACRITTY", "crates/core/tg-vt-alacritty"),
            ("tg_vt_alacritty", "crates/core/tg-vt-alacritty"),
            ("tg-vt-alacritty", "crates/core/TG-VT-ALACRITTY"),
            ("tg-vt-alacritty", "crates/core/tg_vt_alacritty"),
        ] {
            let metadata = workspace(
                &[(name, folder, &["alacritty_terminal"])],
                &[("alacritty_terminal", "alacritty_terminal", &[])],
            );
            let found = dependency_messages(&metadata);
            assert_eq!(found.len(), 1, "{name} en {folder}: {found:?}");
            let place = if folder.is_empty() {
                "la raíz del workspace"
            } else {
                folder
            };
            assert!(
                found[0].starts_with(&format!("`{name}` ({place}) depende directamente")),
                "{found:?}"
            );
            assert!(
                found[0].ends_with(&format!(
                    "`{name}` lleva el nombre del dueño, pero el dueño es solo el crate que se \
                     llama exactamente `tg-vt-alacritty` y vive en esa carpeta"
                )),
                "{found:?}"
            );
        }
    }

    #[test]
    fn la_carpeta_del_dueno_se_reconoce_como_en_la_comprobacion_de_capas() {
        // En Windows y macOS, `Crates/Core` es la misma carpeta.
        let metadata = workspace(
            &[("tg-lsp", "Crates/CORE/tg-lsp", &["lsp-types"])],
            &[("lsp-types", "lsp_types", &[])],
        );

        assert_eq!(dependency_messages(&metadata), Vec::<String>::new());
    }

    #[test]
    fn sin_grafo_de_dependencias_es_un_error_y_no_un_aprobado() {
        let mut metadata = workspace(&[("tg-a", "crates/core/tg-a", &[])], &[]);
        metadata.resolve = None;

        assert!(dependency_problems(&metadata).is_err());
    }

    #[test]
    fn un_miembro_o_un_paquete_que_falta_en_el_grafo_es_un_error() {
        let mut metadata = workspace(&[("tg-a", "crates/core/tg-a", &[])], &[]);
        metadata.resolve = Some(Resolve { nodes: Vec::new() });
        let error = dependency_problems(&metadata).unwrap_err();
        assert!(error.contains("`tg-a`"), "{error}");

        let metadata = workspace(&[("tg-a", "crates/core/tg-a", &["fantasma"])], &[]);
        let error = dependency_problems(&metadata).unwrap_err();
        assert!(error.contains("fantasma"), "{error}");
    }

    // ---------------------------------------------------------------
    // Regla 2: la API de las bibliotecas nativas en el texto de un `.rs`.
    // ---------------------------------------------------------------

    fn lines(usage: Usage, native: &Native, source: &str) -> Vec<usize> {
        usage.lines(native, &real(source))
    }

    /// Las trece funciones que prueba el prototipo
    /// (`spikes/s4-conpty/src/pty_own.rs:58-73`): cuatro del sistema y nueve
    /// del par empaquetado.
    const PTY_FUNCTIONS: [&str; 13] = [
        "CreatePseudo·Console",
        "ResizePseudo·Console",
        "ClosePseudo·Console",
        "ReleasePseudo·Console",
        "ConptyCreatePseudo·Console",
        "ConptyCreatePseudo·ConsoleAsUser",
        "ConptyResizePseudo·Console",
        "ConptyClearPseudo·Console",
        "ConptyShowHidePseudo·Console",
        "ConptyReparentPseudo·Console",
        "ConptyReleasePseudo·Console",
        "ConptyClosePseudo·Console",
        "ConptyClosePseudo·ConsoleTimeout",
    ];

    #[test]
    fn detecta_cada_funcion_del_pseudoterminal_escrita_de_cualquier_forma() {
        // Además de las trece: una que el prototipo no prueba, la constante
        // del atributo de proceso y el tipo del manejador.
        let others = [
            "ConptyPackPseudo·Console",
            "PROC_THREAD_ATTRIBUTE_PSEUDO·CONSOLE",
            "H·PCON",
        ];
        for name in PTY_FUNCTIONS.iter().chain(&others) {
            for source in [
                // Una llamada.
                format!("fn a() {{}}\nlet result = {name}(size, input, output, 0, &mut handle);\n"),
                // Con el módulo de `windows-sys` delante.
                format!("fn a() {{}}\nuse windows_sys::Win32::System::Console::{name};\n"),
                // El nombre con el que se busca en una biblioteca cargada.
                format!("fn a() {{}}\nlet export = find(module, \"{name}\\0\");\n"),
                format!("fn a() {{}}\nlet export = find(module, c\"{name}\");\n"),
                format!("fn a() {{}}\n#[link_name = \"{name}\"]\n"),
                // En un comentario también: se lee texto.
                format!("fn a() {{}}\n// Antes de llamar a `{name}` hay que soltar el anterior.\n"),
                format!("fn a() {{}}\nlet f = r#{name};\n"),
            ] {
                assert_eq!(lines(Usage::Api, &CONPTY, &source), vec![2], "{source}");
                assert_eq!(
                    lines(Usage::Api, &GHOSTTY, &source),
                    Vec::<usize>::new(),
                    "{source}"
                );
            }
        }
    }

    #[test]
    fn detecta_la_api_del_pseudoterminal_en_mayusculas_o_en_minusculas() {
        for source in [
            "fn a() {}\nfn open_pseudo·console() {}\n",
            "fn a() {}\nstruct Pseudo·Console;\n",
            "fn a() {}\nconst __IMP_CREATEPSEUDO·CONSOLE: usize = 0;\n",
        ] {
            assert_eq!(lines(Usage::Api, &CONPTY, source), vec![2], "{source}");
        }
    }

    #[test]
    fn la_palabra_conpty_y_el_nombre_de_sus_archivos_no_son_su_api() {
        for source in [
            "// ConPTY repinta la pantalla entera al redimensionar.\n",
            "//! El par de ConPTY: conpty.dll y OpenConsole.exe, versión 1.25.\n",
            "let dll = carpeta.join(\"conpty.dll\");\n",
            "const PAR: [&str; 2] = [\"conpty.dll\", \"OpenConsole.exe\"];\n",
            "#[cfg(windows)]\n#[path = \"sys/conpty.rs\"]\nmod conpty;\n",
            "use tg_pty::{Pty, PtySystem, SpawnSpec};\n",
            "/// El pseudoterminal de Windows y su consola.\n",
            "struct Pseudo;\nstruct Console;\nlet pseudo_console = 1;\n",
            "let pseudo = \"Pseudo\"; let console = \"Console\";\n",
            // El tipo del manejador es una palabra exacta.
            "struct Hpcon;\nconst HPCONFIG: u8 = 0;\nlet hpcon = 1;\n",
            "",
        ] {
            assert_eq!(
                lines(Usage::Api, &CONPTY, source),
                Vec::<usize>::new(),
                "{source}"
            );
        }
    }

    #[test]
    fn detecta_los_simbolos_de_libghostty() {
        for source in [
            "fn a() {}\nlet result = ffi::ghostty·_terminal_new(null(), &mut terminal, 80, 24);\n",
            "fn a() {}\n    pub fn ghostty·_build_info(data: i32, out: *mut c_void) -> i32;\n",
            "fn a() {}\n#[link_name = \"ghostty·_terminal_free\"]\n",
            "fn a() {}\nlet symbol = c\"ghostty·_type_json\";\n",
            "fn a() {}\nlet symbol = b\"ghostty·_terminal_vt_write\\0\";\n",
            // Con el guion bajo que llevan los símbolos de C en macOS.
            "fn a() {}\nlet symbol = \"_ghostty·_terminal_vt_write\";\n",
            "fn a() {}\nlet symbol = \"__ghostty·_x\";\n",
            // Aunque llegue reexportado por el dueño.
            "fn a() {}\nuse tg_vt_ghostty::ffi::ghostty·_terminal_resize;\n",
            "fn a() {}\nlet r#ghostty·_x = 1;\n",
            "fn a() {}\n// `ghostty·_render_state_new` devuelve un código de resultado.\n",
            // Un nombre propio que empieza igual también se denuncia: el
            // mensaje dice que se escriba de otra forma.
            "fn a() {}\nlet ghostty·_options = Options::default();\n",
        ] {
            assert_eq!(lines(Usage::Api, &GHOSTTY, source), vec![2], "{source}");
            assert_eq!(
                lines(Usage::Api, &CONPTY, source),
                Vec::<usize>::new(),
                "{source}"
            );
        }
    }

    #[test]
    fn el_identificador_del_crate_dueno_y_otros_nombres_no_son_simbolos_de_libghostty() {
        for source in [
            "use tg_vt_ghostty::GhosttyBackend;\n",
            "let backend = tg_vt_ghostty::Backend::new(options)?;\n",
            "extern crate tg_vt_ghostty;\n",
            "use tg_vt_ghostty as vt;\n",
            "fn usa_tg_vt_ghostty_como_nucleo() {}\n",
            "tg-vt-ghostty = { path = \"../tg-vt-ghostty\" }\n",
            "#[cfg(feature = \"ghostty\")]\nmod ghostty;\n",
            "println!(\"cargo::rustc-check-cfg=cfg(ghostty)\");\n",
            // Los tipos y las constantes empiezan con mayúscula.
            "struct GhosttyTerminal;\nconst GHOSTTY_VERSION: &str = \"1.0.2\";\n",
            "const GHOSTTY_SHA256: &str = \"f16ec4c1\";\n",
            "let vt_ghostty_options = 1;\nlet libghostty_vt = \"libghostty-vt\";\n",
            "// tg-vt-ghostty enlaza ghostty-vt.dll, la DLL oficial de libghostty-vt.\n",
            "let dll = carpeta.join(\"ghostty-vt.dll\");\n",
            "let ghostty = 1;\nlet _ghostty = 2;\n",
            "",
        ] {
            assert_eq!(
                lines(Usage::Api, &GHOSTTY, source),
                Vec::<usize>::new(),
                "{source}"
            );
        }
    }

    #[test]
    fn detecta_un_nombre_pegado_a_un_escape_de_cadena() {
        // Detrás de un escape, la palabra que se lee empieza por la letra
        // del escape: también se mira sin ella.
        for escape in ["\\n", "\\t", "\\r", "\\0", "\\x00", "\\x7f", "\\\\"] {
            let source = format!(
                "fn a() {{}}\nconst SYMBOLS: &str = \"terminal:{escape}ghostty·_terminal_new\";\n"
            );
            assert_eq!(lines(Usage::Api, &GHOSTTY, &source), vec![2], "{source}");

            let source = format!("fn a() {{}}\nconst TYPES: &str = \"{escape}H·PCON\";\n");
            assert_eq!(lines(Usage::Api, &CONPTY, &source), vec![2], "{source}");

            let source = format!(
                "let dll = \"conpty.dll\";\nlet names = \"kernel32{escape}Load·LibraryW\";\n"
            );
            assert_eq!(lines(Usage::Load, &CONPTY, &source), vec![2], "{source}");
        }
        // Sin la barra invertida delante es otra palabra.
        for source in [
            "let nghostty·_x = 1;\nlet x00ghostty·_x = 2;\n",
            "let nH·PCON = 1;\nlet x00H·PCON = 2;\n",
        ] {
            for native in [&CONPTY, &GHOSTTY] {
                assert_eq!(
                    lines(Usage::Api, native, source),
                    Vec::<usize>::new(),
                    "{source}"
                );
            }
        }
        let source = "let dll = \"conpty.dll\";\nfn nLoad·LibraryW() {}\n";
        assert_eq!(lines(Usage::Load, &CONPTY, source), Vec::<usize>::new());
    }

    // ---------------------------------------------------------------
    // Regla 2: enlazar una biblioteca nativa.
    // ---------------------------------------------------------------

    #[test]
    fn detecta_las_instrucciones_de_build_que_enlazan_libghostty() {
        for instruction in [
            // Las dos formas de escribir una instrucción de cargo.
            "cargo:rustc-link·-lib=ghostty-vt",
            "cargo::rustc-link·-lib=ghostty-vt",
            "cargo::rustc-link·-lib=dylib=ghostty-vt",
            "cargo::rustc-link·-lib=static:+whole-archive=ghostty-vt-static",
            "cargo::rustc-link·-lib=dylib=GHOSTTY-VT",
            "cargo::rustc-link·-lib=ghostty·_vt:otro_nombre",
            "cargo::rustc-link·-lib=framework=Ghostty",
            // Las que le pasan la biblioteca al enlazador por otra vía.
            "cargo::rustc-link·-arg=vendor/ghostty-vt/lib/ghostty-vt.lib",
            "cargo::rustc-link·-arg-bins=/DEFAULTLIB:ghostty-vt.lib",
            "cargo::rustc-link·-arg-tests=-lghostty-vt",
            "cargo::rustc-cdylib-link·-arg=ghostty-vt.lib",
            "cargo::rustc-fl·ags=-l ghostty-vt -L vendor",
            "cargo::rustc-link·-search=native=vendor/ghostty-vt/lib",
        ] {
            let source = format!("fn main() {{\n    println!(\"{instruction}\");\n}}\n");
            assert_eq!(lines(Usage::Link, &GHOSTTY, &source), vec![2], "{source}");
            assert_eq!(
                lines(Usage::Link, &CONPTY, &source),
                Vec::<usize>::new(),
                "{source}"
            );
        }
        // Con el nombre fuera de la cadena, en la misma línea.
        let source =
            "fn main() {\n    println!(\"cargo::rustc-link·-lib=dylib={}\", GHOSTTY_LIBRARY);\n}\n";
        assert_eq!(lines(Usage::Link, &GHOSTTY, source), vec![2]);
    }

    #[test]
    fn detecta_el_atributo_que_enlaza_una_biblioteca_nativa() {
        for (native, source) in [
            (&GHOSTTY, "fn a() {}\n#[li·nk(name = \"ghostty-vt\")]\n"),
            (
                &GHOSTTY,
                "fn a() {}\n#[li·nk(name = \"ghostty-vt\", kind = \"dylib\")]\n",
            ),
            (
                &GHOSTTY,
                "fn a() {}\n#[cfg_attr(windows, li·nk(name = \"ghostty-vt\", kind = \"raw-dylib\"))]\n",
            ),
            (
                &GHOSTTY,
                "fn a() {}\n#[cfg_attr(unix, li·nk(name = \"ghostty-vt-static\", kind = \"static\"))]\n",
            ),
            // Con un comentario y saltos de línea entre las piezas.
            (
                &GHOSTTY,
                "fn a() {}\n#[li·nk /* la DLL oficial */ (\n    name = \"libghostty-vt\",\n)]\n",
            ),
            (&GHOSTTY, "fn a() {}\n#[r#li·nk(name = \"Ghostty-VT\")]\n"),
            // `name` no tiene por qué ir el primero, ni en la misma línea, y
            // un comentario entre las piezas no lo esconde.
            (
                &GHOSTTY,
                "fn a() {}\n#[li·nk(kind = \"dylib\", name = \"ghostty-vt\")]\n",
            ),
            (
                &GHOSTTY,
                "fn a() {}\n#[li·nk\n(\nname\n=\n\"ghostty-vt\"\n)]\n",
            ),
            (
                &GHOSTTY,
                "fn a() {}\n#[li·nk(name /* la DLL */ = /* oficial */ \"ghostty-vt\")]\n",
            ),
            (&GHOSTTY, "fn a() {}\n#[li·nk(r#name = r\"ghostty-vt\")]\n"),
            // En un comentario también, y en una cadena, con las comillas
            // escapadas: se lee texto.
            (&CONPTY, "fn a() {}\n// #[li·nk(name = \"conpty\")]\n"),
            (
                &CONPTY,
                "fn a() {}\nconst EXAMPLE: &str = \"#[li·nk(name = \\\"conpty\\\")]\";\n",
            ),
            (
                &CONPTY,
                "fn a() {}\n#[li·nk(name = \"conpty\", kind = \"raw-dylib\")]\n",
            ),
            (
                &CONPTY,
                "fn a() {}\n#[li·nk(name = \"conpty.dll\", kind = \"raw-dylib\", modifiers = \"+verbatim\")]\n",
            ),
            (
                &CONPTY,
                "fn main() {\n    println!(\"cargo::rustc-link·-lib=dylib=conpty\");\n}\n",
            ),
        ] {
            assert_eq!(lines(Usage::Link, native, source), vec![2], "{source}");
        }
    }

    #[test]
    fn no_confunde_otras_bibliotecas_ni_otros_usos_del_nombre() {
        for source in [
            "fn main() {\n    println!(\"cargo::rustc-link·-lib=dylib=user32\");\n}\n",
            "#[li·nk(name = \"kernel32\")]\nunsafe· extern \"system\" {}\n",
            "#[li·nk(name = \"ntdll.dll\", kind = \"raw-dylib\", modifiers = \"+verbatim\")]\n",
            // Instrucciones que no enlazan nada.
            "println!(\"cargo::rustc-check-cfg=cfg(ghostty)\");\n",
            "println!(\"cargo::rerun-if-changed=vendor/ghostty-vt/VERSION.txt\");\n",
            "println!(\"cargo::rustc-env=VERSION_DEL_PAR=conpty 1.25\");\n",
            "println!(\"cargo::warning=libghostty-vt no está en vendor/ghostty-vt\");\n",
            // Copiar los archivos junto al ejecutable.
            "fs::copy(&dll, profile_dir.join(\"ghostty-vt.dll\"))?;\n",
            "fs::hard_link(&conpty, &ghostty)?;\n",
            "std::os::windows::fs::symlink_file(conpty, ghostty)?;\n",
            // Otros usos de la palabra del atributo.
            "let li·nk = hyperlink(conpty, ghostty);\n",
            "/// Enlaza (con `li·nk`) lo que haga falta: ni conpty ni ghostty.\n",
            // Una función propia que se llama como el atributo y copia los
            // archivos, o recibe algo del dueño.
            "fn install(native: &Path, target: &Path) -> io::Result<()> {\n    li·nk(&native.join(\"conpty.dll\"), &target.join(\"conpty.dll\"))?;\n    li·nk(&native.join(\"ghostty-vt.dll\"), &target.join(\"ghostty-vt.dll\"))\n}\nfn li·nk(from: &Path, to: &Path) -> io::Result<()> {\n    fs::hard_link(from, to).or_else(|_| fs::copy(from, to).map(drop))\n}\n",
            "li·nk(tg_vt_ghostty::VERSION, conpty);\n",
            // Un paréntesis que no se cierra, por la dirección que lleva
            // dentro: no se mira más allá de su línea.
            "/// Crea un enlace duro. Ver el li·nk (https://doc.rust-lang.org/std/fs/fn.hard_link.html).\nfn place() {}\n\n// ConPTY repinta la pantalla al redimensionar.\nuse tg_vt_ghostty::GhosttyBackend;\nlet name = \"conpty.dll\";\nlet name = \"ghostty-vt.dll\";\n",
            // El nombre, fuera del valor de `name`.
            "#[li·nk(name = \"kernel32\")] // Ni conpty ni ghostty.\n",
            "#[li·nk(name = \"kernel32\", kind = \"dylib\" /* como ghostty y conpty */)]\n",
            // Comparar o elegir por el nombre no es dárselo al atributo.
            "li·nk(|name| name == \"conpty\" || name == \"ghostty\");\n",
            "li·nk(match kind { name => \"conpty-ghostty\" });\n",
            "",
        ] {
            for native in [&CONPTY, &GHOSTTY] {
                assert_eq!(
                    lines(Usage::Link, native, source),
                    Vec::<usize>::new(),
                    "{source}"
                );
            }
        }
    }

    #[test]
    fn detecta_la_macro_que_importa_de_una_biblioteca_nativa() {
        // La de `windows-link` y `windows-targets`: lo primero que recibe es
        // la biblioteca.
        for (native, source) in [
            (
                &CONPTY,
                "fn a() {}\nwindows_link::li·nk!(\"conpty.dll\" \"system\" fn Foo(a: isize) -> i32);\n",
            ),
            (
                &GHOSTTY,
                "fn a() {}\nwindows_targets::li·nk!(\"ghostty-vt.dll\" \"C\" fn bar());\n",
            ),
            (
                &GHOSTTY,
                "fn a() {}\nli·nk ! /* la DLL */ (\n    \"Ghostty-VT.dll\" \"C\" fn bar()\n);\n",
            ),
            (
                &CONPTY,
                "fn a() {}\nli·nk! { \"conpty\" \"system\" fn Foo() }\n",
            ),
        ] {
            assert_eq!(lines(Usage::Link, native, source), vec![2], "{source}");
        }
        // Otra biblioteca, aunque la función o un argumento lleven el nombre.
        for source in [
            "windows_link::li·nk!(\"kernel32.dll\" \"system\" fn conpty_ghostty(conpty: isize) -> i32);\n",
            "li·nk!();\n",
            "li·nk!(\n",
        ] {
            for native in [&CONPTY, &GHOSTTY] {
                assert_eq!(
                    lines(Usage::Link, native, source),
                    Vec::<usize>::new(),
                    "{source}"
                );
            }
        }
    }

    #[test]
    fn no_lee_el_nombre_de_la_biblioteca_en_otra_linea() {
        // Queda sin detectar, y lo dicen la cabecera de este archivo y
        // `AGENTS.md`: el nombre en otra línea o en una constante.
        for source in [
            "fn main() {\n    println!(\n        \"cargo::rustc-link·-lib=dylib={}\",\n        LIBRARY\n    );\n}\nconst LIBRARY: &str = \"ghostty-vt\";\n",
            "println!(\"cargo::rustc-link·-search=native={}\",\n    carpeta.display());\n// La carpeta es la de ghostty.\n",
        ] {
            assert_eq!(
                lines(Usage::Link, &GHOSTTY, source),
                Vec::<usize>::new(),
                "{source}"
            );
        }
    }

    // ---------------------------------------------------------------
    // Regla 2: cargar una biblioteca nativa.
    // ---------------------------------------------------------------

    #[test]
    fn detecta_una_funcion_de_carga_en_un_archivo_que_nombra_la_biblioteca() {
        for (native, source) in [
            // Como el prototipo: la ruta en una línea y la carga en otra.
            (
                &CONPTY,
                "fn load(dir: &Path) {\n    let dll = dir.join(\"conpty.dll\");\n    let module = Load·LibraryExW(wide(&dll).as_ptr(), null_mut(), FLAGS);\n}\n",
            ),
            (
                &CONPTY,
                "const DLL: &str = \"Conpty.DLL\";\n\nlet module = Load·LibraryW(wide(DLL).as_ptr());\n",
            ),
            (
                &CONPTY,
                "// Comprueba que conpty.dll ya está cargada.\n\nlet module = Get·ModuleHandleW(name.as_ptr());\n",
            ),
            (
                &CONPTY,
                "let dll = \"conpty.dll\";\n\nlet first = Get·ProcAddress(module, 1 as *const u8);\n",
            ),
            (
                &CONPTY,
                "let dll = \"conpty.dll\";\n\nlet library = lib·loading::Library::new(dll)?;\n",
            ),
            (
                &CONPTY,
                "let dll = \"conpty.dll\";\n\nLdr·LoadDll(null(), null(), &name, &mut module);\n",
            ),
            (
                &GHOSTTY,
                "let dll = \"ghostty-vt.dll\";\n\nlet module = Load·PackagedLibrary(wide(dll).as_ptr(), 0);\n",
            ),
            (
                &GHOSTTY,
                "let library = c\"libghostty-vt.so\";\n\nlet handle = dl·open(library.as_ptr(), RTLD_NOW);\n",
            ),
            (
                &GHOSTTY,
                "let library = \"libghostty-vt.dylib\";\n\nlet symbol = dl·sym(handle, name.as_ptr());\n",
            ),
            (
                &GHOSTTY,
                "let library = \"libghostty-vt.so.1\";\n\nuse dl·open2::wrapper::Container;\n",
            ),
        ] {
            assert_eq!(lines(Usage::Load, native, source), vec![3], "{source}");
        }
    }

    #[test]
    fn nombrar_el_archivo_de_una_biblioteca_no_es_cargarla() {
        for source in [
            // Descargarlo, comprobarlo y copiarlo.
            "const PAR: [&str; 2] = [\"conpty.dll\", \"OpenConsole.exe\"];\nfs::copy(origen.join(\"conpty.dll\"), destino.join(\"conpty.dll\"))?;\n",
            "let dll = vendor.join(\"bin\").join(\"ghostty-vt.dll\");\nlet hash = sha256(&fs::read(&dll)?);\n",
            "//! Baja conpty.dll y ghostty-vt.dll a target/native.\nfn download(url: &str) {}\nfn loaded() {}\nfn library() {}\n",
            // Cargar otra cosa en un archivo que no las nombra.
            "let module = Load·LibraryW(wide(\"user32.dll\").as_ptr());\nlet address = Get·ProcAddress(module, name);\n",
            "",
        ] {
            for native in [&CONPTY, &GHOSTTY] {
                assert_eq!(
                    lines(Usage::Load, native, source),
                    Vec::<usize>::new(),
                    "{source}"
                );
            }
        }
        // El archivo de una biblioteca no cuenta para la otra.
        let source = "let dll = \"conpty.dll\";\nlet module = Load·LibraryW(wide(dll).as_ptr());\n";
        assert_eq!(lines(Usage::Load, &CONPTY, source), vec![2]);
        assert_eq!(lines(Usage::Load, &GHOSTTY, source), Vec::<usize>::new());
    }

    #[test]
    fn los_mensajes_dicen_que_cuenta_con_los_nombres_de_verdad() {
        let problem = |native: &'static Native, owner: &'static Owner, usage: Usage| {
            Problem::Source {
                krate: "tg-term".to_owned(),
                folder: "crates/core/tg-term".to_owned(),
                owner,
                native,
                usage,
                file: "crates/core/tg-term/src/lib.rs".to_owned(),
                line: 7,
            }
            .to_string()
        };
        let pty = &OWNERS[4];
        let vt = &OWNERS[1];
        assert_eq!((pty.krate, vt.krate), ("tg-pty", "tg-vt-ghostty"));

        let message = problem(&CONPTY, pty, Usage::Api);
        for part in [
            "`tg-term` (crates/core/tg-term) nombra la API de ConPTY en \
             crates/core/tg-term/src/lib.rs:7",
            "`tg-pty` (crates/core/tg-pty)",
            "cualquier palabra que lleve dentro `Pseudo·Console`, en mayúsculas o en minúsculas, \
             y la palabra `H·PCON`",
        ] {
            assert!(message.contains(&real(part)), "{part}: {message}");
        }

        let message = problem(&GHOSTTY, vt, Usage::Api);
        for part in [
            "nombra la API de libghostty-vt en",
            "`tg-vt-ghostty` (crates/core/tg-vt-ghostty)",
            "cualquier palabra que empiece por `ghostty·_`, con o sin guiones bajos delante",
        ] {
            assert!(message.contains(&real(part)), "{part}: {message}");
        }

        let message = problem(&GHOSTTY, vt, Usage::Link);
        for part in [
            "enlaza libghostty-vt en crates/core/tg-term/src/lib.rs:7",
            "Cuenta `ghostty`, en mayúsculas o en minúsculas",
            "`rustc-link·-`, `rustc-cdylib-link·-arg` o `rustc-fl·ags`",
            "en el valor de `name` de un atributo `link` o en lo primero que recibe una macro \
             `link!`, también en un comentario o en una cadena",
        ] {
            assert!(message.contains(&real(part)), "{part}: {message}");
        }

        let message = problem(&CONPTY, pty, Usage::Load);
        for part in [
            "nombra una función que carga bibliotecas en crates/core/tg-term/src/lib.rs:7",
            "en un archivo que también nombra `conpty.dll`, y ConPTY solo puede cargarla su \
             dueño, `tg-pty` (crates/core/tg-pty)",
            "`Load·Library`, `Load·PackagedLibrary`, `Get·ModuleHandle`, `Get·ProcAddress`, \
             `Ldr·LoadDll`, `dl·open`, `dl·sym` o `lib·loading`",
            "no es cargarlo",
        ] {
            assert!(message.contains(&real(part)), "{part}: {message}");
        }
        let message = problem(&GHOSTTY, vt, Usage::Load);
        let files = "`ghostty-vt.dll`, `ghostty-vt.so` o `ghostty-vt.dylib`";
        assert!(message.contains(files), "{message}");

        // Un paquete con el nombre de una biblioteca nativa, pedido por un
        // crate que se llama como el dueño y no lo es.
        let message = Problem::NativePackage {
            krate: "tg-pty".to_owned(),
            folder: "crates/ui/tg-pty".to_owned(),
            package: "conpty".to_owned(),
            library: None,
            owner: pty,
            native: &CONPTY,
        }
        .to_string();
        assert_eq!(
            message,
            "`tg-pty` (crates/ui/tg-pty) depende directamente de `conpty`, que por ese nombre \
             cuenta como ConPTY, y solo puede hacerlo su dueño, `tg-pty` (crates/core/tg-pty). \
             Cuenta cualquier paquete que lleve `conpty` en su nombre o en el de su biblioteca, \
             en mayúsculas o en minúsculas, salvo el propio dueño. Usa lo que ofrece `tg-pty` o \
             lleva ese código a él. `tg-pty` lleva el nombre del dueño, pero el dueño es solo el \
             crate que se llama exactamente `tg-pty` y vive en esa carpeta"
        );
    }

    // ---------------------------------------------------------------
    // Con `cargo metadata` de verdad sobre un workspace temporal. No
    // necesitan red: los paquetes de fuera salen de una carpeta que hace de
    // crates.io (ver `TempWorkspace::external`).
    // ---------------------------------------------------------------

    const ROOT: &str = "[workspace]\nresolver = \"3\"\nmembers = [\"crates/core/*\"]\n";
    const ROOT_WITH_UI: &str =
        "[workspace]\nresolver = \"3\"\nmembers = [\"crates/core/*\", \"crates/ui/*\"]\n";
    const ROOT_WITH_XTASK: &str =
        "[workspace]\nresolver = \"3\"\nmembers = [\"crates/core/*\", \"xtask\"]\n";

    fn check_workspace(workspace: &TempWorkspace) -> Result<(), String> {
        run(&cargo(), &workspace.manifest())
    }

    /// Crea (o reescribe) en `crates/core` un crate vacío. `rest` es el TOML
    /// que sigue a su sección `[package]`.
    fn core_crate(workspace: &TempWorkspace, name: &str, rest: &str) {
        workspace.krate(&format!("crates/core/{name}"), name, rest);
    }

    #[test]
    fn cargo_real_pedir_un_paquete_con_dueno_desde_otro_crate_hace_fallar_la_comprobacion() {
        let workspace = TempWorkspace::new("owners-paquete", ROOT);
        workspace.external("alacritty_terminal", "");
        core_crate(
            &workspace,
            "tg-vt-alacritty",
            "[dependencies]\nalacritty_terminal = \"0.0.0\"\n",
        );
        let through_owner = "[dependencies]\ntg-vt-alacritty = { path = \"../tg-vt-alacritty\" }\n";
        core_crate(&workspace, "tg-term", through_owner);

        // Antes del cambio: el dueño la pide y `tg-term` la recibe a través
        // de él. Pasa.
        assert_eq!(check_workspace(&workspace), Ok(()));

        // Se añade a propósito la dependencia directa.
        core_crate(
            &workspace,
            "tg-term",
            &format!("{through_owner}alacritty_terminal = \"0.0.0\"\n"),
        );

        let error = check_workspace(&workspace).unwrap_err();
        assert!(error.contains("encontró 1 problema(s)"), "{error}");
        assert!(
            error.contains(
                "`tg-term` (crates/core/tg-term) depende directamente de `alacritty_terminal`, \
                 y solo puede hacerlo su dueño, `tg-vt-alacritty` (crates/core/tg-vt-alacritty)"
            ),
            "{error}"
        );
    }

    #[test]
    fn cargo_real_cualquier_tipo_de_dependencia_cuenta() {
        let workspace = TempWorkspace::new("owners-tipos", ROOT);
        for package in [
            "rmcp",
            "lsp-types",
            "tungstenite",
            "agent-client-protocol",
            "tokio-tungstenite",
            "libghostty-vt",
        ] {
            workspace.external(package, "");
        }
        // Solo para tests.
        core_crate(&workspace, "tg-a", "[dev-dependencies]\nrmcp = \"0.0.0\"\n");
        // Solo para el script de build.
        core_crate(
            &workspace,
            "tg-b",
            "[build-dependencies]\nlsp-types = \"0.0.0\"\n",
        );
        // Opcional, tras una feature.
        core_crate(
            &workspace,
            "tg-c",
            "[dependencies]\ntungstenite = { version = \"0.0.0\", optional = true }\n\n[features]\nws = [\"dep:tungstenite\"]\n",
        );
        // Solo en una plataforma en la que no corre este test.
        core_crate(
            &workspace,
            "tg-d",
            "[target.'cfg(target_os = \"haiku\")'.dependencies]\nagent-client-protocol = \"0.0.0\"\n",
        );
        // Varias cosas a la vez.
        core_crate(
            &workspace,
            "tg-e",
            "[target.'cfg(windows)'.dev-dependencies]\ntokio-tungstenite = \"0.0.0\"\n\n[target.'cfg(unix)'.build-dependencies]\nlibghostty-vt = \"0.0.0\"\n",
        );

        let error = check_workspace(&workspace).unwrap_err();

        assert!(error.contains("encontró 6 problema(s)"), "{error}");
        for part in [
            "`tg-a` (crates/core/tg-a) depende directamente de `rmcp`",
            "`tg-b` (crates/core/tg-b) depende directamente de `lsp-types`",
            "`tg-c` (crates/core/tg-c) depende directamente de `tungstenite`",
            "`tg-d` (crates/core/tg-d) depende directamente de `agent-client-protocol`",
            "`tg-e` (crates/core/tg-e) depende directamente de `libghostty-vt`",
            "`tg-e` (crates/core/tg-e) depende directamente de `tokio-tungstenite`",
        ] {
            assert!(error.contains(part), "falta `{part}` en: {error}");
        }
    }

    #[test]
    fn cargo_real_una_dependencia_renombrada_tambien_falla() {
        let workspace = TempWorkspace::new("owners-renombrada", ROOT);
        workspace.external("alacritty_terminal", "");
        core_crate(
            &workspace,
            "tg-a",
            "[dependencies]\notro = { package = \"alacritty_terminal\", version = \"0.0.0\" }\n",
        );

        let error = check_workspace(&workspace).unwrap_err();

        assert!(
            error.contains(
                "`tg-a` (crates/core/tg-a) depende directamente de `alacritty_terminal`, y"
            ),
            "{error}"
        );
    }

    #[test]
    fn cargo_real_un_paquete_con_otro_nombre_y_la_misma_biblioteca_tambien_falla() {
        let workspace = TempWorkspace::new("owners-biblioteca", ROOT);
        workspace.external("motor-vt", "[lib]\nname = \"alacritty_terminal\"\n");
        workspace.external(
            "macros-de-mcp",
            "[lib]\nname = \"RMCP\"\nproc-macro = true\n",
        );
        core_crate(
            &workspace,
            "tg-a",
            "[dependencies]\nmotor-vt = \"0.0.0\"\nmacros-de-mcp = \"0.0.0\"\n",
        );

        let error = check_workspace(&workspace).unwrap_err();

        assert!(error.contains("encontró 2 problema(s)"), "{error}");
        for part in [
            "depende directamente de `motor-vt` (biblioteca `alacritty_terminal`), y",
            "depende directamente de `macros-de-mcp` (biblioteca `RMCP`), que cuenta como \
             `rmcp`, y",
        ] {
            assert!(error.contains(part), "falta `{part}` en: {error}");
        }
    }

    #[test]
    fn cargo_real_un_paquete_con_el_nombre_de_una_biblioteca_nativa_tambien_falla() {
        let workspace = TempWorkspace::new("owners-familia", ROOT);
        for package in ["conpty", "ghostty-vt", "libghostty-vt-sys", "portable-pty"] {
            workspace.external(package, "");
        }
        workspace.external("motor-vt", "[lib]\nname = \"Ghostty_VT\"\n");
        // Los dueños piden los paquetes de su biblioteca, y `tg-term` usa a
        // los dueños y un envoltorio que no lleva el nombre: pasa.
        core_crate(&workspace, "tg-pty", "[dependencies]\nconpty = \"0.0.0\"\n");
        core_crate(
            &workspace,
            "tg-vt-ghostty",
            "[dependencies]\nghostty-vt = \"0.0.0\"\nlibghostty-vt-sys = \"0.0.0\"\nmotor-vt = \"0.0.0\"\n",
        );
        let through_owners = "[dependencies]\ntg-pty = { path = \"../tg-pty\" }\ntg-vt-ghostty = { path = \"../tg-vt-ghostty\" }\nportable-pty = \"0.0.0\"\n";
        core_crate(&workspace, "tg-term", through_owners);
        assert_eq!(check_workspace(&workspace), Ok(()));

        // Se añaden a propósito: uno tal cual, uno con otro nombre, uno solo
        // para el script de build y uno que cuenta por su biblioteca.
        core_crate(
            &workspace,
            "tg-term",
            &format!(
                "{through_owners}conpty = \"0.0.0\"\nvt = {{ package = \"ghostty-vt\", version = \"0.0.0\" }}\n\n[build-dependencies]\nlibghostty-vt-sys = \"0.0.0\"\n\n[dev-dependencies]\nmotor-vt = \"0.0.0\"\n"
            ),
        );

        let error = check_workspace(&workspace).unwrap_err();

        assert!(error.contains("encontró 4 problema(s)"), "{error}");
        for part in [
            "`tg-term` (crates/core/tg-term) depende directamente de `conpty`, que por ese \
             nombre cuenta como ConPTY, y solo puede hacerlo su dueño, `tg-pty` \
             (crates/core/tg-pty)",
            "depende directamente de `ghostty-vt`, que por ese nombre cuenta como \
             libghostty-vt, y solo puede hacerlo su dueño, `tg-vt-ghostty` \
             (crates/core/tg-vt-ghostty)",
            "depende directamente de `libghostty-vt-sys`, que por ese nombre cuenta como \
             libghostty-vt",
            "depende directamente de `motor-vt` (biblioteca `Ghostty_VT`), que por ese nombre \
             cuenta como libghostty-vt",
        ] {
            assert!(error.contains(part), "falta `{part}` en: {error}");
        }
        // A los dueños no se les denuncia.
        assert!(
            !error.contains("`tg-pty` (crates/core/tg-pty) depende"),
            "{error}"
        );
        assert!(
            !error.contains("`tg-vt-ghostty` (crates/core/tg-vt-ghostty) depende"),
            "{error}"
        );
    }

    #[test]
    fn cargo_real_un_fork_traido_de_git_tambien_falla() {
        let workspace = TempWorkspace::new("owners-git", ROOT);
        workspace.external("lsp-types", "");
        core_crate(
            &workspace,
            "tg-a",
            &format!("[dependencies]\nlsp-types = {{ git = \"{GIT_URL}\" }}\n"),
        );
        // Sin red cargo no puede averiguar el commit: se le da ya resuelto.
        let source = format!("git+{GIT_URL}#{}", "0".repeat(40));
        workspace.write(
            "Cargo.lock",
            &format!(
                "version = 4\n\n\
                 [[package]]\nname = \"lsp-types\"\nversion = \"0.0.0\"\n\
                 source = \"{source}\"\n\n\
                 [[package]]\nname = \"tg-a\"\nversion = \"0.0.0\"\n\
                 dependencies = [\n \"lsp-types\",\n]\n"
            ),
        );

        let error = check_workspace(&workspace).unwrap_err();

        assert!(
            error.contains("`tg-a` (crates/core/tg-a) depende directamente de `lsp-types`, y"),
            "{error}"
        );
    }

    #[test]
    fn cargo_real_un_fork_dentro_del_workspace_tambien_falla() {
        let workspace = TempWorkspace::new("owners-ruta", ROOT);
        // Una copia local con el mismo nombre, hecha miembro del workspace.
        core_crate(&workspace, "rmcp", "");
        core_crate(
            &workspace,
            "tg-ide-mcp",
            "[dependencies]\nrmcp = { path = \"../rmcp\" }\n",
        );
        assert_eq!(check_workspace(&workspace), Ok(()));

        core_crate(
            &workspace,
            "tg-a",
            "[dependencies]\nrmcp = { path = \"../rmcp\" }\n",
        );

        let error = check_workspace(&workspace).unwrap_err();
        assert!(error.contains("encontró 1 problema(s)"), "{error}");
        assert!(
            error.contains("`tg-a` (crates/core/tg-a) depende directamente de `rmcp`, y"),
            "{error}"
        );
    }

    #[test]
    fn cargo_real_un_nombre_con_mayusculas_o_con_otro_guion_tambien_falla() {
        let workspace = TempWorkspace::new("owners-mayusculas", ROOT);
        for (krate, package) in [
            ("tg-a", "Alacritty-Terminal"),
            ("tg-b", "LSP_Types"),
            ("tg-c", "Tokio_Tungstenite"),
        ] {
            workspace.external(package, "");
            core_crate(
                &workspace,
                krate,
                &format!("[dependencies]\n{package} = \"0.0.0\"\n"),
            );
        }

        let error = check_workspace(&workspace).unwrap_err();

        assert!(error.contains("encontró 3 problema(s)"), "{error}");
        for part in [
            "`tg-a` (crates/core/tg-a) depende directamente de `Alacritty-Terminal`, que cuenta \
             como `alacritty_terminal`",
            "`tg-b` (crates/core/tg-b) depende directamente de `LSP_Types`, que cuenta como \
             `lsp-types`",
            "`tg-c` (crates/core/tg-c) depende directamente de `Tokio_Tungstenite`, que cuenta \
             como `tokio-tungstenite`",
        ] {
            assert!(error.contains(part), "falta `{part}` en: {error}");
        }
    }

    #[test]
    fn cargo_real_un_crate_con_el_nombre_del_dueno_en_otra_carpeta_falla() {
        let workspace = TempWorkspace::new("owners-carpeta", ROOT_WITH_UI);
        workspace.external("alacritty_terminal", "");
        workspace.external("lsp-types", "");
        // El nombre del dueño, en la capa de las vistas.
        workspace.krate(
            "crates/ui/tg-vt-alacritty",
            "tg-vt-alacritty",
            "[dependencies]\nalacritty_terminal = \"0.0.0\"\n",
        );
        // El nombre del dueño, en una carpeta de `crates/core` que no se
        // llama como él.
        workspace.krate(
            "crates/core/lenguajes",
            "tg-lsp",
            "[dependencies]\nlsp-types = \"0.0.0\"\n",
        );

        let error = check_workspace(&workspace).unwrap_err();

        assert!(error.contains("encontró 2 problema(s)"), "{error}");
        for part in [
            "`tg-lsp` (crates/core/lenguajes) depende directamente de `lsp-types`",
            "`tg-lsp` lleva el nombre del dueño, pero el dueño es solo el crate que se llama \
             exactamente `tg-lsp` y vive en esa carpeta",
            "`tg-vt-alacritty` (crates/ui/tg-vt-alacritty) depende directamente de \
             `alacritty_terminal`",
            "`tg-vt-alacritty` lleva el nombre del dueño",
        ] {
            assert!(error.contains(part), "falta `{part}` en: {error}");
        }

        // En su carpeta, los dos pasan.
        let workspace = TempWorkspace::new("owners-carpeta-buena", ROOT);
        workspace.external("alacritty_terminal", "");
        workspace.external("lsp-types", "");
        core_crate(
            &workspace,
            "tg-vt-alacritty",
            "[dependencies]\nalacritty_terminal = \"0.0.0\"\n",
        );
        core_crate(
            &workspace,
            "tg-lsp",
            "[dependencies]\nlsp-types = \"0.0.0\"\n",
        );
        assert_eq!(check_workspace(&workspace), Ok(()));
    }

    #[test]
    fn cargo_real_lo_indirecto_a_traves_de_un_paquete_de_fuera_no_cuenta() {
        let workspace = TempWorkspace::new("owners-indirecto", ROOT);
        workspace.external("tungstenite", "");
        workspace.external(
            "tokio-tungstenite",
            "[dependencies]\ntungstenite = \"0.0.0\"\n",
        );
        workspace.external(
            "envoltorio",
            "[dependencies]\ntokio-tungstenite = \"0.0.0\"\n",
        );
        core_crate(
            &workspace,
            "tg-ide-mcp",
            "[dependencies]\ntokio-tungstenite = \"0.0.0\"\ntungstenite = \"0.0.0\"\n",
        );
        core_crate(
            &workspace,
            "tg-a",
            "[dependencies]\nenvoltorio = \"0.0.0\"\ntg-ide-mcp = { path = \"../tg-ide-mcp\" }\n",
        );

        assert_eq!(check_workspace(&workspace), Ok(()));
    }

    /// Lo que escribiría el dueño del pseudoterminal: declara las funciones
    /// de carga, nombra las del par y carga la DLL por su ruta.
    const PTY_SOURCE: &str = concat!(
        "//! El cargador propio del par de ConPTY.\n",
        "\n",
        "#[li·nk(name = \"kernel32\")]\n",
        "unsafe· extern \"system\" {\n",
        "    fn Load·LibraryExW(name: *const u16, file: isize, flags: u32) -> isize;\n",
        "    fn Get·ProcAddress(module: isize, name: *const u8) -> isize;\n",
        "}\n",
        "\n",
        "const EXPORTS: [&str; 2] = [\"ConptyCreatePseudo·Console\", \"ConptyReleasePseudo·Console\"];\n",
        "const DLL: &str = \"conpty.dll\";\n",
        "type H·PCON = isize;\n",
    );

    /// Lo que escribiría el dueño de libghostty: su FFI.
    const VT_SOURCE: &str = concat!(
        "//! El FFI de libghostty-vt.\n",
        "\n",
        "#[cfg_attr(windows, li·nk(name = \"ghostty-vt\", kind = \"dylib\"))]\n",
        "unsafe· extern \"C\" {\n",
        "    pub fn ghostty·_terminal_free(terminal: *mut u8);\n",
        "}\n",
    );

    /// Su script de build, con las dos formas de escribir una instrucción.
    const VT_BUILD: &str = concat!(
        "fn main() {\n",
        "    println!(\"cargo::rustc-link·-search=native=vendor/ghostty-vt/lib\");\n",
        "    println!(\"cargo::rustc-link·-lib=dylib=ghostty-vt\");\n",
        "    println!(\"cargo:rustc-link·-lib=static=ghostty-vt-static\");\n",
        "}\n",
    );

    /// Workspace con los dos dueños de bibliotecas nativas, que las usan, y
    /// un crate más, `tg-term`, que no usa ninguna.
    fn native_workspace(label: &str) -> TempWorkspace {
        let workspace = TempWorkspace::new(&format!("owners-{label}"), ROOT);
        core_crate(&workspace, "tg-pty", "");
        workspace.write("crates/core/tg-pty/src/lib.rs", &real(PTY_SOURCE));
        core_crate(&workspace, "tg-vt-ghostty", "");
        workspace.write("crates/core/tg-vt-ghostty/src/ffi.rs", &real(VT_SOURCE));
        workspace.write("crates/core/tg-vt-ghostty/build.rs", &real(VT_BUILD));
        core_crate(
            &workspace,
            "tg-term",
            "[dependencies]\ntg-pty = { path = \"../tg-pty\" }\ntg-vt-ghostty = { path = \"../tg-vt-ghostty\" }\n",
        );
        workspace.write(
            "crates/core/tg-term/src/lib.rs",
            "//! El actor de terminal: une el `Pty` de tg-pty con el núcleo de tg-vt-ghostty.\n\nuse tg_vt_ghostty as vt;\n",
        );
        workspace
    }

    #[test]
    fn cargo_real_los_duenos_pueden_usar_su_biblioteca_nativa() {
        let workspace = native_workspace("nativas");

        assert_eq!(check_workspace(&workspace), Ok(()));
    }

    #[test]
    fn cargo_real_usar_el_pseudoterminal_fuera_de_tg_pty_hace_fallar_la_comprobacion() {
        let workspace = native_workspace("pty");
        // Lo mismo que escribe el dueño, en otro crate y en una subcarpeta.
        workspace.write("crates/core/tg-term/src/sys/windows.rs", &real(PTY_SOURCE));
        // Y en un test de integración, solo el nombre de una función.
        workspace.write(
            "crates/core/tg-term/tests/cierre.rs",
            &real(
                "#[test]\nfn cierra() {\n    // Tras ClosePseudo·Console llega el fin de flujo.\n}\n",
            ),
        );

        let error = check_workspace(&workspace).unwrap_err();

        // Los nombres de las líneas 9 y 11, las dos funciones de carga de las
        // líneas 5 y 6, y el comentario del test.
        assert!(error.contains("encontró 5 problema(s)"), "{error}");
        for part in [
            "`tg-term` (crates/core/tg-term) nombra la API de ConPTY en \
             crates/core/tg-term/src/sys/windows.rs:9,",
            "nombra la API de ConPTY en crates/core/tg-term/src/sys/windows.rs:11,",
            "nombra una función que carga bibliotecas en \
             crates/core/tg-term/src/sys/windows.rs:5,",
            "nombra una función que carga bibliotecas en \
             crates/core/tg-term/src/sys/windows.rs:6,",
            "nombra la API de ConPTY en crates/core/tg-term/tests/cierre.rs:3,",
            "su dueño, `tg-pty` (crates/core/tg-pty)",
        ] {
            assert!(error.contains(part), "falta `{part}` en: {error}");
        }
        // Al dueño no se le denuncia.
        assert!(!error.contains("crates/core/tg-pty/src"), "{error}");
    }

    #[test]
    fn cargo_real_usar_libghostty_fuera_de_tg_vt_ghostty_hace_fallar_la_comprobacion() {
        let workspace = native_workspace("vt");
        workspace.write("crates/core/tg-term/src/ffi.rs", &real(VT_SOURCE));
        workspace.write("crates/core/tg-term/build.rs", &real(VT_BUILD));

        let error = check_workspace(&workspace).unwrap_err();

        // Las tres instrucciones del script de build, el atributo y la
        // función.
        assert!(error.contains("encontró 5 problema(s)"), "{error}");
        for part in [
            "`tg-term` (crates/core/tg-term) enlaza libghostty-vt en \
             crates/core/tg-term/build.rs:2,",
            "enlaza libghostty-vt en crates/core/tg-term/build.rs:3,",
            "enlaza libghostty-vt en crates/core/tg-term/build.rs:4,",
            "enlaza libghostty-vt en crates/core/tg-term/src/ffi.rs:3,",
            "nombra la API de libghostty-vt en crates/core/tg-term/src/ffi.rs:5,",
            "su dueño, `tg-vt-ghostty` (crates/core/tg-vt-ghostty)",
        ] {
            assert!(error.contains(part), "falta `{part}` en: {error}");
        }
        assert!(!error.contains("crates/core/tg-vt-ghostty/"), "{error}");
    }

    #[test]
    fn cargo_real_el_dueno_de_una_biblioteca_nativa_no_puede_usar_la_otra() {
        let workspace = native_workspace("cruzadas");
        workspace.write("crates/core/tg-pty/src/vt.rs", &real(VT_SOURCE));
        workspace.write("crates/core/tg-vt-ghostty/src/pty.rs", &real(PTY_SOURCE));

        let error = check_workspace(&workspace).unwrap_err();

        assert!(error.contains("encontró 6 problema(s)"), "{error}");
        for part in [
            "`tg-pty` (crates/core/tg-pty) enlaza libghostty-vt en crates/core/tg-pty/src/vt.rs:3,",
            "`tg-pty` (crates/core/tg-pty) nombra la API de libghostty-vt en \
             crates/core/tg-pty/src/vt.rs:5,",
            "`tg-vt-ghostty` (crates/core/tg-vt-ghostty) nombra la API de ConPTY en \
             crates/core/tg-vt-ghostty/src/pty.rs:9,",
            "`tg-vt-ghostty` (crates/core/tg-vt-ghostty) nombra una función que carga \
             bibliotecas en crates/core/tg-vt-ghostty/src/pty.rs:5,",
        ] {
            assert!(error.contains(part), "falta `{part}` en: {error}");
        }
    }

    #[test]
    fn cargo_real_un_crate_llamado_tg_pty_fuera_de_su_carpeta_no_puede_usar_el_pseudoterminal() {
        let workspace = TempWorkspace::new("owners-pty-carpeta", ROOT_WITH_UI);
        core_crate(&workspace, "tg-a", "");
        workspace.krate("crates/ui/tg-pty", "tg-pty", "");
        workspace.write(
            "crates/ui/tg-pty/src/lib.rs",
            &real("fn resize() {\n    ResizePseudo·Console(handle, size);\n}\n"),
        );

        let error = check_workspace(&workspace).unwrap_err();

        assert!(error.contains("encontró 1 problema(s)"), "{error}");
        assert!(
            error.contains(
                "`tg-pty` (crates/ui/tg-pty) nombra la API de ConPTY en \
                 crates/ui/tg-pty/src/lib.rs:2,"
            ),
            "{error}"
        );
        assert!(
            error.contains("`tg-pty` lleva el nombre del dueño"),
            "{error}"
        );
    }

    #[test]
    fn cargo_real_xtask_pasa_por_las_dos_reglas_como_los_demas() {
        // `xtask` no vive en `crates/` y va a bajar las dos bibliotecas: no
        // está exento de ninguna de las dos reglas.
        let workspace = TempWorkspace::new("owners-xtask", ROOT_WITH_XTASK);
        workspace.external("conpty-assets", "");
        core_crate(&workspace, "tg-a", "");
        workspace.krate("xtask", "xtask", "");
        workspace.write(
            "xtask/src/native.rs",
            "//! Baja conpty.dll y ghostty-vt.dll a target/native.\n\npub const PAIR: [&str; 2] = [\"conpty.dll\", \"OpenConsole.exe\"];\n",
        );
        assert_eq!(check_workspace(&workspace), Ok(()));

        workspace.krate(
            "xtask",
            "xtask",
            "[dependencies]\nconpty-assets = \"0.0.0\"\n",
        );
        workspace.write(
            "xtask/src/native.rs",
            &real(
                "//! Baja conpty.dll y ghostty-vt.dll a target/native.\n\n// Para probarlas: ConptyCreatePseudo·Console y\n// ghostty·_terminal_new.\n",
            ),
        );

        let error = check_workspace(&workspace).unwrap_err();

        assert!(error.contains("encontró 3 problema(s)"), "{error}");
        for part in [
            "`xtask` (xtask) depende directamente de `conpty-assets`, que por ese nombre cuenta \
             como ConPTY",
            "`xtask` (xtask) nombra la API de ConPTY en xtask/src/native.rs:3,",
            "`xtask` (xtask) nombra la API de libghostty-vt en xtask/src/native.rs:4,",
        ] {
            assert!(error.contains(part), "falta `{part}` en: {error}");
        }
    }

    #[test]
    fn cargo_real_copiar_los_archivos_y_usar_a_los_duenos_pasa() {
        // Lo que escribirán `xtask` al bajar las dos bibliotecas y `tg-app`
        // al ponerlas junto al ejecutable, y lo que escribe quien usa a los
        // dueños. Nada de esto puede dar un falso positivo.
        let workspace = native_workspace("copiar");
        core_crate(&workspace, "tg-tools", "");
        workspace.write(
            "crates/core/tg-tools/src/lib.rs",
            &real(concat!(
                "//! Descarga verificada de las dos bibliotecas nativas: el par de ConPTY\n",
                "//! (conpty.dll y OpenConsole.exe) y la DLL de libghostty-vt.\n",
                "\n",
                "use std::fs;\n",
                "use std::path::Path;\n",
                "\n",
                "/// Los archivos del par, que tienen que ser de la misma versión.\n",
                "pub const CONPTY_PAIR: [&str; 2] = [\"conpty.dll\", \"OpenConsole.exe\"];\n",
                "pub const GHOSTTY_DLL: &str = \"ghostty-vt.dll\";\n",
                "pub const GHOSTTY_VERSION: &str = \"1.0.2\";\n",
                "\n",
                "/// Copia las bibliotecas junto al ejecutable. No carga ninguna.\n",
                "pub fn install(native: &Path, target: &Path) -> std::io::Result<()> {\n",
                "    for file in CONPTY_PAIR.iter().chain([&GHOSTTY_DLL]) {\n",
                "        fs::copy(native.join(file), target.join(file))?;\n",
                "    }\n",
                "    Ok(())\n",
                "}\n",
                "\n",
                "/// `true` si ya están descargadas.\n",
                "pub fn downloaded(native: &Path) -> bool {\n",
                "    native.join(\"conpty.dll\").is_file() && native.join(GHOSTTY_DLL).is_file()\n",
                "}\n",
                "\n",
                "/// Lo mismo que `install`, con un enlace duro o, si no se puede, una\n",
                "/// copia. Ver el li·nk (https://doc.rust-lang.org/std/fs/fn.hard_link.html).\n",
                "pub fn place(native: &Path, target: &Path) -> std::io::Result<()> {\n",
                "    li·nk(&native.join(\"conpty.dll\"), &target.join(\"conpty.dll\"))?;\n",
                "    li·nk(&native.join(GHOSTTY_DLL), &target.join(\"ghostty-vt.dll\"))\n",
                "}\n",
                "\n",
                "fn li·nk(from: &Path, to: &Path) -> std::io::Result<()> {\n",
                "    fs::hard_link(from, to).or_else(|_| fs::copy(from, to).map(drop))\n",
                "}\n",
            )),
        );
        workspace.write(
            "crates/core/tg-tools/build.rs",
            concat!(
                "fn main() {\n",
                "    println!(\"cargo::rerun-if-changed=../../../target/native/ghostty-vt.dll\");\n",
                "    println!(\"cargo::rerun-if-changed=../../../target/native/conpty.dll\");\n",
                "    println!(\"cargo::rustc-check-cfg=cfg(ghostty)\");\n",
                "}\n",
            ),
        );
        workspace.write(
            "crates/core/tg-term/src/lib.rs",
            concat!(
                "//! El actor de terminal. ConPTY repinta al redimensionar, así que el\n",
                "//! núcleo (libghostty-vt, en tg-vt-ghostty) se redimensiona antes.\n",
                "\n",
                "use tg_pty::Pty;\n",
                "use tg_vt_ghostty::GhosttyBackend;\n",
                "\n",
                "#[cfg(windows)]\n",
                "#[path = \"sys/conpty.rs\"]\n",
                "mod conpty;\n",
                "\n",
                "pub fn open(options: tg_vt_ghostty::Options) -> GhosttyBackend {\n",
                "    tg_vt_ghostty::open(options)\n",
                "}\n",
            ),
        );
        workspace.write("crates/core/tg-term/src/sys/conpty.rs", "");

        assert_eq!(check_workspace(&workspace), Ok(()));
    }

    #[test]
    fn cargo_real_el_repositorio_de_hoy_pasa() {
        // Los dueños todavía no existen como crates, y `xtask`, que declara
        // todos los nombres vigilados, no es dueño de nada.
        assert_eq!(run(&cargo(), &repository_root().join("Cargo.toml")), Ok(()));
    }
}
