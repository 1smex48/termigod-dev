//! `cargo xtask build-ghostty`: deja en `target/native/` libghostty-vt
//! compilada como biblioteca estática, en Linux x86_64 y en macOS aarch64.
//! En Windows x64 la DLL oficial la deja `fetch-native` (ver `native.rs`); en
//! Windows y en cualquier otro sistema este comando no hace nada y lo dice.
//!
//! Qué deja, siempre en la carpeta `target` de la raíz del repositorio (ver
//! `native::directory`):
//!
//! - `target/native/ghostty-vt-1.0.2/`: `lib/libghostty-vt.a`, las 36
//!   cabeceras bajo `include/ghostty/`, `LICENSE` y un `VERSION.txt` con la
//!   versión, el origen, la etiqueta y el commit, Zig con su dirección y su
//!   SHA-256, las opciones de `zig build` y el SHA-256 de cada archivo. Es la
//!   misma carpeta que en Windows, con la biblioteca estática en lugar de la
//!   DLL: los dos comandos no corren nunca en el mismo sistema.
//! - `target/native/zig-cache/`: la caché global de Zig, con lo que baja de
//!   las dependencias de `build.zig.zon`. La local va en la carpeta de
//!   trabajo y se borra con ella. Ninguna va a la carpeta personal.
//!
//! Qué se fija aquí, una sola vez: la versión de Zig y, para cada sistema, la
//! dirección, el tamaño y el SHA-256 de su archivo (ver `systems`); la
//! dirección del repositorio de Ghostty, la etiqueta y su commit; y las
//! opciones de `zig build` (ver `build_arguments`). La versión de
//! libghostty-vt, su carpeta y los SHA-256 de las cabeceras y de la licencia
//! salen de `native::libghostty_vt`: es la misma versión que la DLL de
//! Windows, y tienen que salir idénticas. La biblioteca compilada no sale
//! igual byte a byte en otra máquina sin la normalización que hace Paneflow,
//! así que su SHA-256 se apunta en `VERSION.txt` y no se fija.
//!
//! Cómo se compila (ver `install`):
//!
//! 1. Se descarga Zig con `curl` a la memoria de este proceso, con su tamaño
//!    como máximo. Si el tamaño o el SHA-256 no son los fijados, se descarta:
//!    no llega a escribirse en el disco.
//! 2. Se escribe en una carpeta de trabajo nueva y vacía,
//!    `target/native/<carpeta>.tmp`, y se lista con `tar`. Una sola entrada
//!    absoluta, que suba con `..`, que no esté dentro de la carpeta de Zig,
//!    que sea un enlace que salga de ella o un archivo especial hace
//!    rechazar el archivo entero (ver `check_tar`). Solo entonces se saca, y
//!    lo sacado se vuelve a mirar (ver `check_extracted`).
//! 3. `zig version` tiene que decir la versión fijada.
//! 4. Se trae con `git` solo el commit fijado de Ghostty, y `HEAD` tiene que
//!    ser ese commit. Su `LICENSE` tiene que ser la fijada.
//! 5. Se bajan con `curl` las cinco dependencias que usa (ver
//!    `dependencies`), con su tamaño y su SHA-256 fijados, y se le dan a Zig
//!    ya en el disco (ver `store_dependencies`); el hash que les calcula él
//!    tiene que ser también el fijado. Podría bajarlas él, pero una la pide
//!    con git a Codeberg, y si Codeberg no contesta Zig se cae sin decir por
//!    qué (nota 0004, «Decisiones (2026-12-27), las dependencias de
//!    Ghostty»). Después se compila con `zig build` (ver `build_arguments`).
//! 6. Lo compilado se comprueba: cada cabecera con su SHA-256 fijado y
//!    ninguna de más, y la biblioteca, que tiene que empezar como un archivo
//!    `ar`.
//! 7. Se prepara la carpeta, se mira como la mirará la siguiente ejecución y
//!    solo entonces se renombra a su sitio. Si algo falla antes, en el sitio
//!    final no cambia nada. La carpeta de trabajo, con Zig, el código y lo
//!    compilado, se borra siempre.
//!
//! A diferencia de `fetch-native`, este comando ejecuta lo que baja: Zig, el
//! `build.zig` de Ghostty y sus dependencias, que Zig comprueba además con los
//! hashes que fija su `build.zig.zon`. Si a esa lista le faltara una, la
//! bajaría él. Por eso solo se lanza en los runners de CI de Linux y de macOS:
//! en la máquina del usuario, que es Windows, no hace nada (nota 0004, punto 7
//! de «Decisiones (2026-12-17)»).
//!
//! Una segunda ejecución mira lo instalado (ver `state`): si está como debe,
//! no baja ni lanza nada. `build-ghostty --check` hace solo esa comprobación,
//! sin red, y falla si falta algo, diciendo qué ejecutar.
//!
//! Todo lo de fuera de este proceso pasa por el trait `BuildTools`, para que
//! los tests prueben el comando entero sin red, sin Zig y sin compilar nada.
//! Las herramientas de verdad están en `build_ghostty_tools.rs`.

use std::collections::BTreeSet;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::build_ghostty_tools::SystemBuildTools;
use crate::cargo_config::visible;
use crate::hashes::{Pinned, sha256_hex};
use crate::native::{self, State};
use crate::native_tools::allowed_url_in;

/// Cómo se llama el comando, para los mensajes.
pub const COMMAND: &str = "cargo xtask build-ghostty";

/// Lo que se contesta a unos argumentos que no se entienden.
const USAGE: &str = "uso: cargo xtask build-ghostty [--check]";

/// La versión de Zig con la que se compila. Es la mínima que pide el
/// `build.zig.zon` de la etiqueta (`minimum_zig_version`), y la misma con la
/// que compila Paneflow la 1.0.1 (`reference/paneflow/native/libghostty/
/// manifest.toml`).
pub const ZIG_VERSION: &str = "0.17.0";

/// El único host del que se descarga Zig.
pub const ZIG_HOSTS: [&str; 1] = ["ziglang.org"];

/// El único host del que se trae el código de Ghostty.
pub const SOURCE_HOSTS: [&str; 1] = ["github.com"];

/// El repositorio de Ghostty, la etiqueta de libghostty-vt 1.0.2 y el commit
/// al que apunta. La etiqueta es anotada: su objeto es
/// `4e09d42384dfb538e2700ac31d9ba8568dfc7bc5`, de 2026-11-24, y apunta a este
/// commit (leído con `gh api` el 2026-12-20). Se trae y se comprueba el
/// commit, no la etiqueta, que se puede mover.
pub const SOURCE_URL: &str = "https://github.com/ghostty-org/ghostty.git";
pub const SOURCE_TAG: &str = "vt-1.0.2";
pub const SOURCE_COMMIT: &str = "573c4a21e02311ae87844af26b6a7a179f82858e";

/// El único host del que se bajan las dependencias de Ghostty.
pub const DEPENDENCY_HOSTS: [&str; 1] = ["deps.files.ghostty.org"];

/// Una dependencia de Ghostty.
#[derive(Debug, Clone)]
pub struct Dependency {
    /// De dónde se baja. Tiene que pasar `allowed_url_in` con
    /// `DEPENDENCY_HOSTS`.
    pub url: &'static str,
    /// Cuántos bytes tiene. Es también el máximo que se descarga.
    pub size: u64,
    /// Su SHA-256, que se comprueba antes de escribirla y de dársela a Zig.
    pub sha256: &'static str,
    /// Cómo la nombra Zig, por lo que lleva dentro: es el `hash` del
    /// `build.zig.zon` que la pide.
    pub hash: &'static str,
}

impl Dependency {
    /// El nombre de su archivo: el de la dirección.
    fn file_name(&self) -> &'static str {
        self.url.rsplit('/').next().unwrap_or(self.url)
    }
}

/// Las que usa libghostty-vt en `SOURCE_COMMIT`, que son las de su
/// `deps/libghostty-vt.txt`: `uucode`, de su `build.zig.zon`, y las de
/// `pkg/translate-c`, `pkg/highway` y `pkg/wuffs`.
/// `aro` es de `translate_c`, que la pide con git a Codeberg; aquí va la copia
/// que guarda Ghostty, con el mismo `hash`, y **va antes que ella**, para que
/// Zig ya la tenga cuando la busque. Las direcciones y los `hash` son los de
/// esos archivos; los tamaños y los SHA-256, de lo que contestó cada dirección
/// el 2026-12-27. Las demás que nombran son para la app de Ghostty, y Zig no
/// las pide.
pub fn dependencies() -> Vec<Dependency> {
    vec![
        Dependency {
            url: "https://deps.files.ghostty.org/aro-d0c8c4d9c55daa7ef6e40cf0f630a5b5e900989b.tar.gz",
            size: 459_925,
            sha256: "cbe70387fdec7ba9bdaea4c28f1ea4a09a771eec03fd8165bff1f9ae9f604daa",
            hash: "aro-0.0.0-JSD1QtuBNwCASyBtNF3pqTl_W3oAJQGEVyFAtrBSE_Pa",
        },
        Dependency {
            url: "https://deps.files.ghostty.org/translate_c-02ff0c523fb92a38939b04d0145c4a9602a74d56.tar.gz",
            size: 155_199,
            sha256: "e344433bcce14759529e58ea600e67d7c39846b1775b122f88db7cb4dad58591",
            hash: "translate_c-2.0.0-Q_BUWltOBwBYABF84EUL208pIFeUIwbBs29FmVBaafN5",
        },
        Dependency {
            url: "https://deps.files.ghostty.org/uucode-1fb73433bba5d93366c57f23ff2e9d7939746500.tar.gz",
            size: 2_237_452,
            sha256: "9e574f5b72c07f426eb31e2604860f22ba0fc5f9ccb44ef44e3212a5e9001828",
            hash: "uucode-0.2.0-ZZjBPm6FVgBcY-79AHV8ckQj86z0JwOyVyj89VeZrEiv",
        },
        Dependency {
            url: "https://deps.files.ghostty.org/highway-66486a10623fa0d72fe91260f96c892e41aceb06.tar.gz",
            size: 3_563_730,
            sha256: "87d4f8893ef4e08f224973608ffebf94268a81380ba79c12e8841968c80aa212",
            hash: "N-V-__8AAGmZhABbsPJLfbqrh6JTHsXhY6qCaLAQyx25e0XE",
        },
        Dependency {
            url: "https://deps.files.ghostty.org/wuffs-7411f488fe2e2c205c3d3b3d28638b7356522930.tar.gz",
            size: 771_698,
            sha256: "17877d346f7988651d6c62e45b2e3b05c86809a6442c5e34612374b2a9719a1c",
            hash: "N-V-__8AAP5JWgCGP_AD0teWpa4krRvE9VPZzvviGdbmN4jI",
        },
    ]
}

/// El modo de compilación: el de Paneflow, y el que da la DLL oficial más
/// rápida (nota 0004, punto 6 de «Decisiones (2026-12-17)»).
pub const OPTIMIZE: &str = "ReleaseFast";

/// La biblioteca estática: dónde la deja `zig build` dentro del prefijo y
/// dónde queda instalada. Su nombre es el que le pone el `build.zig` de la
/// etiqueta fuera de Windows.
pub const LIBRARY: &str = "lib/libghostty-vt.a";

/// La carpeta de las cabeceras, dentro del prefijo y de lo instalado.
const HEADERS: &str = "include/ghostty";

/// Dónde va la caché global de Zig dentro de `target/native/`.
pub const ZIG_CACHE: &str = "zig-cache";

/// Lo primero que lleva un archivo `ar`, que es lo que es una biblioteca
/// estática en Linux y en macOS.
const AR_MAGIC: &[u8] = b"!<arch>\n";

/// El archivo que apunta qué hay en la carpeta instalada.
const VERSION_FILE: &str = "VERSION.txt";

/// Lo que se añade al nombre de la carpeta para dar el de la de trabajo, y
/// lo que hay dentro de esta.
const WORK_SUFFIX: &str = ".tmp";
const ZIG_FOLDER: &str = "zig";
const SOURCE_FOLDER: &str = "fuente";
const DEPENDENCIES_FOLDER: &str = "dependencias";
const DEPENDENCIES_PROJECT: &str = "proyecto";
const PREFIX_FOLDER: &str = "instalado";
const LOCAL_CACHE: &str = "zig-cache-local";
const STAGING: &str = "contenido";
const PREVIOUS: &str = "anterior";

/// El archivo de Zig de un sistema.
#[derive(Debug, Clone)]
pub struct ZigArchive {
    /// Con qué nombre se guarda en la carpeta de trabajo: el de la dirección.
    pub file_name: &'static str,
    /// De dónde se descarga. Tiene que pasar `allowed_url_in` con
    /// `ZIG_HOSTS`.
    pub url: &'static str,
    /// Cuántos bytes tiene. Es también el máximo que se descarga.
    pub size: u64,
    /// Su SHA-256, que se comprueba antes de escribirlo y de abrirlo.
    pub sha256: &'static str,
    /// La carpeta que lleva dentro, con todo lo demás debajo: `zig` está en
    /// ella.
    pub folder: &'static str,
}

/// Un sistema en el que se compila: cómo lo escribe `std::env::consts`, su
/// Zig y el destino que se le pide a `zig build`.
#[derive(Debug, Clone)]
pub struct System {
    pub os: &'static str,
    pub arch: &'static str,
    pub zig: ZigArchive,
    /// El destino explícito, sin `-Dcpu`: con él Zig compila para la CPU
    /// base del sistema y no para la del runner, que cambia de una ejecución
    /// a otra mientras la caché guarda la biblioteca. Son los de Paneflow.
    pub target: &'static str,
}

/// Los dos sistemas en los que se compila, con su Zig 0.17.0.
///
/// Las direcciones, los tamaños y los SHA-256 son los de
/// `https://ziglang.org/download/index.json`, leído el 2026-12-20. Paneflow
/// no los fija para Linux ni para macOS (comprueba la firma minisign); sí
/// fija, de ese mismo índice, el del zip de Windows y el de los fuentes, y
/// los dos coinciden con el índice. Las dos direcciones contestaron sin
/// redirigir, con esos tamaños.
pub fn systems() -> [System; 2] {
    [
        System {
            os: "linux",
            arch: "x86_64",
            target: "x86_64-linux-gnu",
            zig: ZigArchive {
                file_name: "zig-x86_64-linux-0.17.0.tar.xz",
                url: "https://ziglang.org/download/0.17.0/zig-x86_64-linux-0.17.0.tar.xz",
                size: 57_332_648,
                sha256: "1cbe9df9f27e6b78d14ccbca43b6703a404ef79ef1c463de901d7f088d4e2026",
                folder: "zig-x86_64-linux-0.17.0",
            },
        },
        System {
            os: "macos",
            arch: "aarch64",
            target: "aarch64-macos",
            zig: ZigArchive {
                file_name: "zig-aarch64-macos-0.17.0.tar.xz",
                url: "https://ziglang.org/download/0.17.0/zig-aarch64-macos-0.17.0.tar.xz",
                size: 53_985_220,
                sha256: "b607e9b9234790a008116ae5bdb71c6243b84b9fb42a53a9e70fde41c06c536a",
                folder: "zig-aarch64-macos-0.17.0",
            },
        },
    ]
}

/// El sistema de `systems` que es `os` con procesador `arch`, escritos como
/// en `std::env::consts`, o `None` si no se compila en él.
pub fn system_for(os: &str, arch: &str) -> Option<System> {
    systems()
        .into_iter()
        .find(|system| system.os == os && system.arch == arch)
}

/// De dónde sale un archivo fijado: del código traído o de lo compilado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Source,
    Build,
}

/// Un archivo con su SHA-256 fijado.
#[derive(Debug, Clone)]
pub struct PinnedFile {
    /// Dónde está en su origen y dónde queda instalado, con `/`.
    pub to: &'static str,
    pub sha256: &'static str,
    pub origin: Origin,
}

/// Todo lo que decide qué se compila en un sistema y qué queda instalado.
#[derive(Debug, Clone)]
pub struct Recipe {
    /// Nombre y versión, para los mensajes y la primera línea de
    /// `VERSION.txt`.
    pub name: &'static str,
    pub version: &'static str,
    /// Su carpeta dentro de `target/native/`.
    pub folder: &'static str,
    pub zig_version: &'static str,
    pub zig: ZigArchive,
    pub source_url: &'static str,
    pub tag: &'static str,
    pub commit: &'static str,
    /// Lo que hay que tener bajado para compilar ese commit.
    pub dependencies: Vec<Dependency>,
    pub target: &'static str,
    /// La carpeta de las cabeceras: en lo compilado no puede haber más que
    /// las fijadas.
    pub headers: &'static str,
    /// La licencia y las cabeceras, en el orden en que se apuntan.
    pub pinned: Vec<PinnedFile>,
}

/// La receta de `system`: la versión, la carpeta, la licencia y las
/// cabeceras, de la DLL de Windows (`native::libghostty_vt`); Zig, el código
/// y las opciones, de aquí.
pub fn recipe(system: &System) -> Recipe {
    let windows = native::libghostty_vt();
    let pinned = windows
        .files
        .iter()
        .filter_map(|file| {
            let origin = if file.to == "LICENSE" {
                Origin::Source
            } else if file.to.starts_with(&format!("{HEADERS}/")) {
                Origin::Build
            } else {
                return None;
            };
            Some(PinnedFile {
                to: file.to,
                sha256: file.sha256,
                origin,
            })
        })
        .collect();
    Recipe {
        name: windows.name,
        version: windows.version,
        folder: windows.folder,
        zig_version: ZIG_VERSION,
        zig: system.zig.clone(),
        source_url: SOURCE_URL,
        tag: SOURCE_TAG,
        commit: SOURCE_COMMIT,
        dependencies: dependencies(),
        target: system.target,
        headers: HEADERS,
        pinned,
    }
}

/// Las opciones de `zig build`, sin el prefijo, que es una ruta de la
/// máquina. Son las de Paneflow (`scripts/build-libghostty-linux.sh` y
/// `-macos.sh`) salvo las que buscan una biblioteca igual byte a byte
/// (`--seed`, `-j1`):
///
/// - `-Demit-lib-vt=true`: solo libghostty-vt. Instala la biblioteca
///   estática, la compartida, las cabeceras y los archivos de pkg-config y
///   de CMake; de ellos se toman la estática y las cabeceras.
/// - `-Dtarget`: el destino del sistema, con su CPU base (ver `System`).
/// - `-Doptimize`: `OPTIMIZE`.
/// - `-Dlib-version-string`: la versión. Sin ella, el `build.zig` la saca de
///   un archivo `LIB_VERSION`, que el repositorio no tiene, o de git, y con
///   un solo commit traído no hay etiqueta que leer.
///
/// Sin `-Dstrip`: con `ReleaseFast`, el `build.zig` deja en libghostty-vt
/// la información de depuración (`src/build/Config.zig`, «so packagers can
/// split out debug info»), y así se compilan también la DLL oficial de
/// Windows y las estáticas de macOS (`.github/workflows/release-lib-vt.yml`
/// del mismo commit). Son las mismas opciones que la DLL que se usa en
/// Windows. Paneflow la quita después porque reparte la biblioteca; aquí
/// solo se enlaza, y lo que lleve el ejecutable lo decide el perfil de cargo.
pub fn build_arguments(recipe: &Recipe) -> Vec<String> {
    vec![
        "-Demit-lib-vt=true".to_owned(),
        format!("-Dtarget={}", recipe.target),
        format!("-Doptimize={OPTIMIZE}"),
        format!("-Dlib-version-string={}", recipe.version),
    ]
}

/// Lo que dice `tar` de un archivo: los nombres de sus entradas (`tar -tf`)
/// y, en el mismo orden, la línea de cada una con su tipo (`tar -tvf`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TarListing {
    pub names: Vec<String>,
    pub verbose: Vec<String>,
}

/// Una compilación de `zig build`.
#[derive(Debug, Clone, Copy)]
pub struct ZigBuild<'a> {
    /// El ejecutable de Zig.
    pub zig: &'a Path,
    /// La carpeta del código, desde la que se lanza.
    pub source: &'a Path,
    /// Las opciones de `build_arguments`.
    pub arguments: &'a [String],
    /// Dónde instala lo compilado (`--prefix`).
    pub prefix: &'a Path,
    /// Las dos cachés de Zig (`ZIG_GLOBAL_CACHE_DIR` y
    /// `ZIG_LOCAL_CACHE_DIR`).
    pub global_cache: &'a Path,
    pub local_cache: &'a Path,
}

/// Las herramientas de fuera que necesita `build-ghostty`.
pub trait BuildTools {
    /// Pide `url` y devuelve lo que llega, que no puede pasar de `limit`
    /// bytes.
    fn download(&mut self, url: &str, limit: u64) -> Result<Vec<u8>, String>;

    /// Lo que dice `tar` de las entradas de `archive`.
    fn tar_list(&mut self, archive: &Path) -> Result<TarListing, String>;

    /// Saca `archive` entero en la carpeta `into`, que ya existe.
    fn tar_extract(&mut self, archive: &Path, into: &Path) -> Result<(), String>;

    /// Lo que escribe `<zig> version`.
    fn zig_version(&mut self, zig: &Path) -> Result<String, String>;

    /// Crea en `into`, que no existe, un repositorio con solo el commit
    /// `commit` de `url`, y lo deja sacado.
    fn git_fetch(&mut self, url: &str, commit: &str, into: &Path) -> Result<(), String>;

    /// El commit de `HEAD` del repositorio de `repository`.
    fn git_head(&mut self, repository: &Path) -> Result<String, String>;

    /// Como `download`, para una dependencia de Ghostty.
    fn download_dependency(&mut self, url: &str, limit: u64) -> Result<Vec<u8>, String>;

    /// Crea en `project`, una carpeta vacía, un proyecto de Zig sin nada
    /// (`zig init`).
    fn zig_init(&mut self, zig: &Path, project: &Path, global_cache: &Path) -> Result<(), String>;

    /// Añade a `project` la dependencia de `archive`, con el nombre `name`.
    /// Con eso Zig la guarda en su caché global, `global_cache`.
    fn zig_fetch(
        &mut self,
        zig: &Path,
        project: &Path,
        name: &str,
        archive: &Path,
        global_cache: &Path,
    ) -> Result<(), String>;

    /// Lanza `zig build` y espera a que acabe.
    fn zig_build(&mut self, build: &ZigBuild) -> Result<(), String>;
}

/// `true` si `args` piden solo comprobar (`--check`), `false` si no hay
/// ninguno, y un error con el uso si son otros.
fn check_only(args: &[OsString]) -> Result<bool, String> {
    match args {
        [] => Ok(false),
        [flag] if flag == "--check" => Ok(true),
        _ => Err(USAGE.to_owned()),
    }
}

/// El comando: compila e instala lo que falte o, con `--check`, solo mira lo
/// que hay.
///
/// Es el único sitio que usa las herramientas de verdad, y ningún test de
/// este archivo lo llama: los tests llaman a `run_with` y a `run_on` con
/// herramientas que no salen del proceso. El único que pasa por aquí está en
/// `main.rs`, con argumentos que se rechazan antes de mirar nada.
pub fn run(args: &[OsString], workspace_root: &Path) -> Result<(), String> {
    run_with(args, workspace_root, &mut SystemBuildTools)
}

/// Lo mismo que `run`, con las herramientas `tools`, en el sistema en el que
/// corre.
fn run_with(
    args: &[OsString],
    workspace_root: &Path,
    tools: &mut dyn BuildTools,
) -> Result<(), String> {
    run_on(
        env::consts::OS,
        env::consts::ARCH,
        args,
        workspace_root,
        tools,
    )
}

/// Lo que hace el comando con `args` en un sistema `os` con procesador
/// `arch`, escritos como en `std::env::consts`, y con las herramientas
/// `tools`.
///
/// Los argumentos se miran lo primero: unos que no se entienden son un error
/// en cualquier sistema. Donde no se compila (ver `system_for`) no se mira,
/// no se baja y no se ejecuta nada, y eso no es un error. Con `--check` no se
/// llama a `tools` ni se crea nada.
fn run_on(
    os: &str,
    arch: &str,
    args: &[OsString],
    workspace_root: &Path,
    tools: &mut dyn BuildTools,
) -> Result<(), String> {
    let check_only = check_only(args)?;
    let Some(system) = system_for(os, arch) else {
        println!(
            "build-ghostty: libghostty-vt se compila con Zig solo en Linux x86_64 y en macOS \
             aarch64; en {os} {arch} no se baja, no se ejecuta ni se comprueba nada (en Windows \
             x64, la DLL oficial la deja `cargo xtask fetch-native`)"
        );
        return Ok(());
    };
    let recipe = recipe(&system);
    let root = native::directory(workspace_root);
    if check_only {
        check(&root, &recipe)
    } else {
        build(&root, &recipe, tools)
    }
}

/// Cómo se nombra la biblioteca en los mensajes.
fn label(recipe: &Recipe) -> String {
    format!("{} {}", recipe.name, recipe.version)
}

/// Deja en `root` la biblioteca de `recipe`. Si ya está completa y con sus
/// hashes, no se toca y no se llama a `tools`.
pub fn build(root: &Path, recipe: &Recipe, tools: &mut dyn BuildTools) -> Result<(), String> {
    let folder = root.join(recipe.folder);
    let label = label(recipe);
    match state(&folder, recipe) {
        State::Ready => {
            // Queda una si la ejecución anterior se cortó justo después de
            // instalar. Nadie lee de ella.
            if let Err(error) = native::remove(&work_folder(root, recipe)) {
                println!("aviso: {error}. No estorba: {label} está bien instalada");
            }
            println!(
                "build-ghostty: {label} ya está compilada en {}, con sus {} archivos y sus \
                 hashes; no se baja ni se compila nada",
                folder.display(),
                recipe.pinned.len() + 1
            );
            return Ok(());
        }
        State::Missing => println!("build-ghostty: {label} no está en {}", folder.display()),
        State::Broken(problems) => {
            println!(
                "build-ghostty: {} no está como debe y se vuelve a compilar:",
                folder.display()
            );
            for problem in problems {
                println!("  - {problem}");
            }
        }
    }
    install(root, recipe, tools).map_err(|error| format!("{label}: {error}"))?;
    println!(
        "build-ghostty: {label} compilada desde el commit {} con Zig {} e instalada en {}",
        recipe.commit,
        recipe.zig_version,
        folder.display()
    );
    Ok(())
}

/// Comprueba que la biblioteca de `recipe` está en `root`, completa y con
/// sus hashes. No descarga nada ni lanza ninguna herramienta.
pub fn check(root: &Path, recipe: &Recipe) -> Result<(), String> {
    let folder = root.join(recipe.folder);
    let label = label(recipe);
    let problem = match state(&folder, recipe) {
        State::Ready => {
            println!(
                "build-ghostty --check: {label} está en {}, compilada desde el commit {} con Zig \
                 {}, con sus {} archivos y sus hashes",
                folder.display(),
                recipe.commit,
                recipe.zig_version,
                recipe.pinned.len() + 1
            );
            return Ok(());
        }
        State::Missing => format!("falta {label} compilada: no existe {}", folder.display()),
        State::Broken(found) => format!(
            "{label} compilada no está como debe en {}: {}",
            folder.display(),
            found.join("; ")
        ),
    };
    Err(format!(
        "{problem}\nEjecuta `{COMMAND}`: baja Zig {} y el código de Ghostty y la compila. \
         Necesita red, `curl`, `tar` y `git`",
        recipe.zig_version
    ))
}

/// Mira si `folder` es la carpeta de `recipe` recién instalada. Solo lee: no
/// descarga nada ni lanza ninguna herramienta.
///
/// Está como debe si `VERSION.txt` dice exactamente lo que escribe este
/// comando con `recipe` (ver `version_text`), la licencia y las cabeceras
/// dan sus SHA-256 fijados, la biblioteca empieza como un archivo `ar` y da
/// el SHA-256 que apunta `VERSION.txt`, y no sobra nada.
pub fn state(folder: &Path, recipe: &Recipe) -> State {
    match fs::symlink_metadata(folder) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => return State::Broken(vec!["no es una carpeta normal".to_owned()]),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return State::Missing,
        Err(error) => return State::Broken(vec![format!("no se puede mirar: {error}")]),
    }
    let mut problems = Vec::new();
    let recorded = match native::read_regular(&folder.join(VERSION_FILE)) {
        Ok(bytes) => match recorded_library_hash(&String::from_utf8_lossy(&bytes), recipe) {
            Ok(hash) => Some(hash),
            Err(problem) => {
                problems.push(problem);
                None
            }
        },
        Err(problem) => {
            problems.push(format!("`{VERSION_FILE}`: {problem}"));
            None
        }
    };
    match native::read_regular(&native::join(folder, LIBRARY)) {
        Ok(bytes) if !bytes.starts_with(AR_MAGIC) => problems.push(format!(
            "`{LIBRARY}`: no empieza como una biblioteca estática (`!<arch>`)"
        )),
        Ok(bytes) => {
            let actual = sha256_hex(&bytes);
            if let Some(expected) = recorded.filter(|expected| *expected != actual) {
                problems.push(format!(
                    "`{LIBRARY}`: su SHA-256 es `{actual}` y `{VERSION_FILE}` apunta `{expected}`"
                ));
            }
        }
        Err(problem) => problems.push(format!("`{LIBRARY}`: {problem}")),
    }
    problems.extend(file_problems(folder, &recipe.pinned));
    problems.extend(native::unexpected_files(folder, &installed_files(recipe)));
    if problems.is_empty() {
        State::Ready
    } else {
        State::Broken(problems)
    }
}

/// Lo que tiene que haber en la carpeta instalada.
fn installed_files(recipe: &Recipe) -> BTreeSet<&'static str> {
    let mut files: BTreeSet<&str> = recipe.pinned.iter().map(|file| file.to).collect();
    files.insert(LIBRARY);
    files.insert(VERSION_FILE);
    files
}

/// Qué les pasa a los archivos fijados `files` en `folder`: los que faltan,
/// no son archivos normales o no dan su SHA-256.
fn file_problems<'a>(
    folder: &Path,
    files: impl IntoIterator<Item = &'a PinnedFile>,
) -> Vec<String> {
    files
        .into_iter()
        .filter_map(|file| {
            let problem = match native::read_regular(&native::join(folder, file.to)) {
                Ok(bytes) => {
                    let actual = sha256_hex(&bytes);
                    (actual != file.sha256).then(|| {
                        format!("su SHA-256 es `{actual}` y se esperaba `{}`", file.sha256)
                    })
                }
                Err(problem) => Some(problem),
            }?;
            Some(format!("`{}`: {problem}", file.to))
        })
        .collect()
}

/// Lo que escribe este comando en `VERSION.txt` antes de los hashes: nombre
/// y versión, de dónde sale el código, Zig y las opciones. Lleva solo lo que
/// se fija en el código: ninguna ruta de la máquina.
fn version_header(recipe: &Recipe) -> String {
    let mut text = format!("{} {}\n", recipe.name, recipe.version);
    text.push_str(&format!("compilada desde: {}\n", recipe.source_url));
    text.push_str(&format!("etiqueta: {}\n", recipe.tag));
    text.push_str(&format!("commit: {}\n", recipe.commit));
    text.push_str(&format!("zig: {}\n", recipe.zig_version));
    text.push_str(&format!("zig origen: {}\n", recipe.zig.url));
    text.push_str(&format!("zig sha256: {}\n", recipe.zig.sha256));
    text.push_str(&format!(
        "zig build: {}\n",
        build_arguments(recipe).join(" ")
    ));
    text.push_str("sha256 de cada archivo:\n");
    text
}

/// Las líneas de los archivos fijados, en el formato de `sha256sum`.
fn pinned_lines(recipe: &Recipe) -> String {
    recipe
        .pinned
        .iter()
        .map(|file| format!("{}  {}\n", file.sha256, file.to))
        .collect()
}

/// El `VERSION.txt` de `recipe` con la biblioteca de SHA-256
/// `library_sha256`: la cabecera, la biblioteca y los archivos fijados.
fn version_text(recipe: &Recipe, library_sha256: &str) -> String {
    format!(
        "{}{library_sha256}  {LIBRARY}\n{}",
        version_header(recipe),
        pinned_lines(recipe)
    )
}

/// El SHA-256 de la biblioteca que apunta `text`, un `VERSION.txt`, si todo
/// lo demás es lo que escribiría este comando con `recipe`. Si no, qué le
/// pasa.
fn recorded_library_hash(text: &str, recipe: &Recipe) -> Result<String, String> {
    let header = version_header(recipe);
    let Some(rest) = text.strip_prefix(header.as_str()) else {
        return Err(header_problem(text, &header));
    };
    let (first, pinned) = rest.split_once('\n').unwrap_or((rest, ""));
    let suffix = format!("  {LIBRARY}");
    let Some(hash) = first
        .strip_suffix(suffix.as_str())
        .filter(|hash| is_sha256(hash))
    else {
        return Err(format!(
            "`{VERSION_FILE}` no apunta como debe el SHA-256 de `{LIBRARY}`: `{}`",
            visible(first)
        ));
    };
    if pinned != pinned_lines(recipe) {
        return Err(format!(
            "`{VERSION_FILE}` no apunta los SHA-256 fijados de la licencia y de las cabeceras"
        ));
    }
    Ok(hash.to_owned())
}

/// La primera línea en la que `text` no dice lo que dice `header`.
fn header_problem(text: &str, header: &str) -> String {
    for (found, expected) in text.split('\n').zip(header.split('\n')) {
        if found != expected {
            return format!(
                "`{VERSION_FILE}` dice `{}` donde se esperaba `{}`",
                visible(found),
                visible(expected)
            );
        }
    }
    format!("`{VERSION_FILE}` se acaba antes de lo que escribe `{COMMAND}`")
}

/// `true` si `text` es un SHA-256 en hexadecimal con minúsculas.
fn is_sha256(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// `true` si `text` es el SHA-1 completo de un commit, en hexadecimal con
/// minúsculas.
fn is_commit(text: &str) -> bool {
    text.len() == 40
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// Dónde va la carpeta de trabajo de `recipe` dentro de `root`.
fn work_folder(root: &Path, recipe: &Recipe) -> PathBuf {
    root.join(format!("{}{WORK_SUFFIX}", recipe.folder))
}

/// La carpeta de trabajo de una compilación: nueva y vacía al crearla, y
/// borrada al acabar, haya ido bien o mal.
struct Work {
    path: PathBuf,
}

impl Work {
    /// Crea la carpeta de trabajo de `recipe` dentro de `root`. Si quedaba
    /// una de una ejecución cortada, la borra antes.
    fn create(root: &Path, recipe: &Recipe) -> Result<Self, String> {
        fs::create_dir_all(root)
            .map_err(|error| format!("no se pudo crear {}: {error}", root.display()))?;
        let path = work_folder(root, recipe);
        native::remove(&path)?;
        fs::create_dir(&path)
            .map_err(|error| format!("no se pudo crear {}: {error}", path.display()))?;
        Ok(Self { path })
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        if let Err(error) = native::remove(&self.path) {
            println!("aviso: {error}. La siguiente ejecución de `{COMMAND}` lo borra");
        }
    }
}

/// Escribe `bytes` en `to`, una ruta con `/` vista desde `folder`, creando
/// las carpetas que falten.
fn write_file(folder: &Path, to: &str, bytes: &[u8]) -> Result<(), String> {
    let path = native::join(folder, to);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("no se pudo crear {}: {error}", parent.display()))?;
    }
    fs::write(&path, bytes)
        .map_err(|error| format!("no se pudo escribir {}: {error}", path.display()))
}

/// Baja Zig, trae el código, compila la biblioteca de `recipe`, la comprueba
/// y la deja en su carpeta dentro de `root`, sustituyendo lo que hubiera. Si
/// algo falla antes del último paso, en el sitio final no cambia nada. La
/// carpeta de trabajo se borra siempre.
fn install(root: &Path, recipe: &Recipe, tools: &mut dyn BuildTools) -> Result<(), String> {
    let zig = &recipe.zig;
    allowed_url_in(zig.url, &ZIG_HOSTS)?;
    allowed_url_in(recipe.source_url, &SOURCE_HOSTS)?;
    for dependency in &recipe.dependencies {
        allowed_url_in(dependency.url, &DEPENDENCY_HOSTS)?;
    }
    if !is_commit(recipe.commit) {
        return Err(format!(
            "`{}` no es el SHA-1 completo de un commit",
            visible(recipe.commit)
        ));
    }

    println!("  se pide {} ({} bytes)", zig.url, zig.size);
    let bytes = tools.download(zig.url, zig.size)?;
    // Antes de escribirlo en el disco y de abrirlo.
    check_archive("el Zig fijado", zig.url, zig.size, zig.sha256, &bytes)?;
    println!(
        "  el tamaño y el SHA-256 de Zig {} son los fijados",
        recipe.zig_version
    );

    let work = Work::create(root, recipe)?;
    let archive = work.path.join(zig.file_name);
    fs::write(&archive, &bytes)
        .map_err(|error| format!("no se pudo escribir {}: {error}", archive.display()))?;
    drop(bytes);

    let listing = tools.tar_list(&archive)?;
    check_tar(&listing, zig.file_name, zig.folder)?;
    let unpacked = work.path.join(ZIG_FOLDER);
    fs::create_dir(&unpacked)
        .map_err(|error| format!("no se pudo crear {}: {error}", unpacked.display()))?;
    tools.tar_extract(&archive, &unpacked)?;
    check_extracted(&unpacked, zig.folder)?;
    let program = unpacked.join(zig.folder).join("zig");
    if !fs::symlink_metadata(&program).is_ok_and(|metadata| metadata.is_file()) {
        return Err(format!(
            "`{}` no trae `{}/zig` como un archivo normal",
            zig.file_name, zig.folder
        ));
    }
    let found = tools.zig_version(&program)?;
    if found.trim() != recipe.zig_version {
        return Err(format!(
            "`zig version` dice `{}` y se esperaba `{}`",
            visible(found.trim()),
            recipe.zig_version
        ));
    }
    println!("  Zig {} sacado y comprobado", recipe.zig_version);

    let source = work.path.join(SOURCE_FOLDER);
    println!(
        "  se trae {} en el commit {} (etiqueta {})",
        recipe.source_url, recipe.commit, recipe.tag
    );
    tools.git_fetch(recipe.source_url, recipe.commit, &source)?;
    let head = tools.git_head(&source)?;
    if head.trim() != recipe.commit {
        return Err(format!(
            "el código traído está en el commit `{}` y se esperaba `{}`",
            visible(head.trim()),
            recipe.commit
        ));
    }
    let license = recipe
        .pinned
        .iter()
        .filter(|file| file.origin == Origin::Source);
    let problems = file_problems(&source, license);
    if !problems.is_empty() {
        return Err(format!(
            "el código traído no lleva lo fijado y no se compila: {}",
            problems.join("; ")
        ));
    }

    let prefix = work.path.join(PREFIX_FOLDER);
    let global_cache = root.join(ZIG_CACHE);
    store_dependencies(&work, recipe, &program, &global_cache, tools)?;
    let local_cache = work.path.join(LOCAL_CACHE);
    let arguments = build_arguments(recipe);
    println!("  zig build {} --prefix …", arguments.join(" "));
    tools.zig_build(&ZigBuild {
        zig: &program,
        source: &source,
        arguments: &arguments,
        prefix: &prefix,
        global_cache: &global_cache,
        local_cache: &local_cache,
    })?;
    let library = check_built(&prefix, recipe)?;
    println!(
        "  lo compilado lleva la biblioteca estática ({} bytes) y las {} cabeceras fijadas",
        library.len(),
        recipe
            .pinned
            .iter()
            .filter(|file| file.origin == Origin::Build)
            .count()
    );

    let staging = work.path.join(STAGING);
    write_file(&staging, LIBRARY, &library)?;
    for file in &recipe.pinned {
        let from = match file.origin {
            Origin::Source => &source,
            Origin::Build => &prefix,
        };
        let bytes = native::read_regular(&native::join(from, file.to))
            .map_err(|problem| format!("`{}`: {problem}", file.to))?;
        write_file(&staging, file.to, &bytes)?;
    }
    write_file(
        &staging,
        VERSION_FILE,
        version_text(recipe, &sha256_hex(&library)).as_bytes(),
    )?;
    // Lo mismo que mirará la siguiente ejecución.
    match state(&staging, recipe) {
        State::Ready => {}
        State::Missing => return Err("no se preparó nada para instalar".to_owned()),
        State::Broken(problems) => {
            return Err(format!(
                "lo preparado no es lo fijado y no se instala: {}",
                problems.join("; ")
            ));
        }
    }

    let target = root.join(recipe.folder);
    if fs::symlink_metadata(&target).is_ok() {
        native::rename(&target, &work.path.join(PREVIOUS)).map_err(|error| {
            format!("{error}. Puede que un programa esté usando lo que había instalado")
        })?;
    }
    native::rename(&staging, &target)
}

/// `Ok` si `bytes` son el Zig fijado: su tamaño y su SHA-256.
fn check_archive(
    what: &str,
    url: &str,
    size: u64,
    sha256: &'static str,
    bytes: &[u8],
) -> Result<(), String> {
    let refuse = |reason: String| {
        Err(format!(
            "lo descargado de {url} no es {what} y se descarta: {reason}"
        ))
    };
    if u64::try_from(bytes.len()).ok() != Some(size) {
        return refuse(format!("tiene {} bytes y se esperaban {size}", bytes.len()));
    }
    Pinned::Sha256Hex(sha256).check(bytes).or_else(refuse)
}

/// Baja las dependencias de `recipe` y se las da a Zig, que las guarda en
/// `global_cache` y no las tiene que pedir al compilar.
///
/// Se añaden a un proyecto vacío, que se borra con la carpeta de trabajo,
/// porque sin proyecto `zig fetch` las guarda mal: Zig 0.17.0 las mete una
/// carpeta más adentro, y al compilar no las da por buenas (incidencia 37053
/// de Zig).
fn store_dependencies(
    work: &Work,
    recipe: &Recipe,
    zig: &Path,
    global_cache: &Path,
    tools: &mut dyn BuildTools,
) -> Result<(), String> {
    let project = work.path.join(DEPENDENCIES_PROJECT);
    fs::create_dir(&project)
        .map_err(|error| format!("no se pudo crear {}: {error}", project.display()))?;
    tools.zig_init(zig, &project, global_cache)?;
    for (index, dependency) in recipe.dependencies.iter().enumerate() {
        let Dependency {
            url,
            size,
            sha256,
            hash,
        } = dependency;
        println!("  se pide {url} ({size} bytes)");
        let bytes = tools.download_dependency(url, *size)?;
        check_archive("la dependencia fijada", url, *size, sha256, &bytes)?;
        let to = format!("{DEPENDENCIES_FOLDER}/{}", dependency.file_name());
        write_file(&work.path, &to, &bytes)?;
        // Con el nombre que le pone Zig. Si no está, le ha dado otro.
        let stored = global_cache.join("p").join(format!("{hash}.tar.gz"));
        // Uno de antes puede ser de los que se guardaban mal.
        native::remove(&stored)?;
        let archive = native::join(&work.path, &to);
        tools.zig_fetch(zig, &project, &format!("d{index}"), &archive, global_cache)?;
        if !fs::symlink_metadata(&stored).is_ok_and(|data| data.is_file()) {
            return Err(format!(
                "Zig no le da a lo descargado de {url} el hash que se esperaba, `{hash}`"
            ));
        }
    }
    println!(
        "  las {} dependencias son las fijadas y Zig las tiene ya",
        recipe.dependencies.len()
    );
    Ok(())
}

/// `Ok` si lo que compiló Zig en `prefix` es lo esperado, con la biblioteca.
/// Si no, todo lo que le pasa: las cabeceras de `recipe.headers` tienen que
/// ser las fijadas, ni una más, y la biblioteca tiene que empezar como un
/// archivo `ar`.
fn check_built(prefix: &Path, recipe: &Recipe) -> Result<Vec<u8>, String> {
    let built: Vec<&PinnedFile> = recipe
        .pinned
        .iter()
        .filter(|file| file.origin == Origin::Build)
        .collect();
    let mut problems = file_problems(prefix, built.iter().copied());
    let headers_prefix = format!("{}/", recipe.headers);
    let headers: BTreeSet<&str> = built
        .iter()
        .filter_map(|file| file.to.strip_prefix(headers_prefix.as_str()))
        .collect();
    problems.extend(
        native::unexpected_files(&native::join(prefix, recipe.headers), &headers)
            .into_iter()
            .map(|problem| format!("en `{}`: {problem}", recipe.headers)),
    );
    let library = match native::read_regular(&native::join(prefix, LIBRARY)) {
        Ok(bytes) if bytes.starts_with(AR_MAGIC) => Some(bytes),
        Ok(_) => {
            problems.push(format!(
                "`{LIBRARY}`: no empieza como una biblioteca estática (`!<arch>`)"
            ));
            None
        }
        Err(problem) => {
            problems.push(format!("`{LIBRARY}`: {problem}"));
            None
        }
    };
    match library {
        Some(library) if problems.is_empty() => Ok(library),
        _ => Err(format!(
            "lo que compiló Zig no es lo esperado y no se instala ({} problema(s)): {}. Las \
             cabeceras tienen que ser las que fija `native.rs` para la DLL de Windows, que es la \
             misma versión",
            problems.len(),
            problems.join("; ")
        )),
    }
}

/// Lo que dice `tar -tvf` de una entrada.
#[derive(Debug, PartialEq, Eq)]
enum TarEntry<'a> {
    Directory,
    Regular,
    /// Un enlace simbólico, con su destino.
    Symlink(&'a str),
    /// Un enlace duro, con la entrada a la que apunta.
    Hardlink(&'a str),
}

/// Lee la línea de `tar -tvf` de la entrada `name`. Las dos formas de `tar`
/// que hay en los runners, la de GNU y la de libarchive (`bsdtar`, la de
/// macOS y la de Windows), empiezan la línea por el tipo, como `ls -l`, y la
/// acaban por el nombre; detrás, ` -> destino` en un enlace simbólico y
/// ` link to destino` en uno duro. libarchive puede dar el enlace duro con
/// `-` en lugar de `h`.
fn tar_entry<'a>(name: &str, line: &'a str) -> Result<TarEntry<'a>, String> {
    let tail = format!(" {name}");
    let after = |marker: &str| {
        let marker = format!("{tail}{marker}");
        line.find(marker.as_str())
            .map(|start| &line[start + marker.len()..])
    };
    let kind = line.chars().next().unwrap_or(' ');
    let entry = match kind {
        'd' if line.ends_with(tail.as_str()) => Some(TarEntry::Directory),
        '-' if line.ends_with(tail.as_str()) => Some(TarEntry::Regular),
        'l' => after(" -> ").map(TarEntry::Symlink),
        'h' | '-' => after(" link to ").map(TarEntry::Hardlink),
        'd' => None,
        other => {
            return Err(format!(
                "es de un tipo que no se admite (`{}` en lo que dice `tar`): solo se admiten \
                 carpetas, archivos y enlaces",
                visible(&other.to_string())
            ));
        }
    };
    entry.ok_or_else(|| {
        format!(
            "no se entiende lo que dice `tar` de ella: `{}`",
            visible(line)
        )
    })
}

/// Por qué no se admite `name`, el nombre de una entrada del archivo de Zig
/// cuya carpeta es `top`, o `None` si se admite: no puede estar vacío, llevar
/// caracteres de control, ser absoluto, subir con `..` ni estar fuera de
/// `top`. Un `./` delante no cuenta.
fn name_problem(name: &str, top: &str) -> Option<String> {
    let name = name.strip_prefix("./").unwrap_or(name);
    if name.is_empty() {
        return Some("no tiene nombre".to_owned());
    }
    if name.chars().any(char::is_control) {
        return Some("lleva un carácter de control".to_owned());
    }
    if name.starts_with('/') {
        return Some("es una ruta absoluta".to_owned());
    }
    if name.split('/').any(|part| part == "..") {
        return Some("sube con `..`".to_owned());
    }
    if name.split('/').next() != Some(top) {
        return Some(format!("no está dentro de `{top}/`"));
    }
    None
}

/// `true` si un enlace simbólico llamado `name` que lleva a `target` se
/// queda dentro de la carpeta `top`, contando desde la carpeta del enlace.
/// Un destino absoluto, vacío, con caracteres de control, con `\` o con `:`
/// no se queda nunca.
fn link_stays_inside(name: &str, target: &str, top: &str) -> bool {
    if target.is_empty()
        || target.starts_with('/')
        || target.contains(['\\', ':'])
        || target.chars().any(char::is_control)
    {
        return false;
    }
    let name = name.strip_prefix("./").unwrap_or(name);
    let mut parts: Vec<&str> = name
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    // El propio enlace.
    parts.pop();
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return false;
                }
            }
            other => parts.push(other),
        }
    }
    parts.first() == Some(&top)
}

/// `Ok` si de un archivo de Zig, `archive`, cuyas entradas son `listing` y
/// cuya carpeta es `top`, se puede sacar todo: cada entrada tiene un nombre
/// que se admite (ver `name_problem`), es una carpeta, un archivo o un
/// enlace, y los enlaces no salen de `top`. Si una no cumple, no se saca
/// nada.
pub fn check_tar(listing: &TarListing, archive: &str, top: &str) -> Result<(), String> {
    if listing.names.is_empty() {
        return Err(format!("`{archive}` no trae nada"));
    }
    if listing.names.len() != listing.verbose.len() {
        return Err(format!(
            "`tar` dio {} nombres y {} líneas al listar `{archive}`: no cuadran, y no se saca \
             nada de él",
            listing.names.len(),
            listing.verbose.len()
        ));
    }
    for (name, line) in listing.names.iter().zip(&listing.verbose) {
        let refuse = |problem: String| {
            Err(format!(
                "`{archive}` trae una entrada que no se admite, `{}`, que {problem}. No se saca \
                 nada de él",
                visible(name)
            ))
        };
        let entry = match tar_entry(name, line) {
            Ok(entry) => entry,
            Err(problem) => return refuse(problem),
        };
        // La carpeta de arriba del todo, si el archivo la nombra.
        if matches!(name.as_str(), "./" | ".") && entry == TarEntry::Directory {
            continue;
        }
        if let Some(problem) = name_problem(name, top) {
            return refuse(problem);
        }
        match entry {
            TarEntry::Directory | TarEntry::Regular => {}
            TarEntry::Symlink(target) => {
                if !link_stays_inside(name, target, top) {
                    return refuse(format!(
                        "es un enlace a `{}`, que sale de `{top}/`",
                        visible(target)
                    ));
                }
            }
            TarEntry::Hardlink(target) => {
                if let Some(problem) = name_problem(target, top) {
                    return refuse(format!(
                        "es un enlace duro a `{}`, que {problem}",
                        visible(target)
                    ));
                }
            }
        }
    }
    Ok(())
}

/// `Ok` si en `folder`, donde se acaba de sacar el archivo de Zig, solo está
/// su carpeta `top` y ningún enlace de dentro sale de ella. Repite, con lo
/// que hay de verdad en el disco, lo que `check_tar` miró en la lista.
pub fn check_extracted(folder: &Path, top: &str) -> Result<(), String> {
    for (name, _) in read_folder(folder)? {
        if name != top {
            return Err(format!(
                "al sacarlo quedó `{}` junto a `{top}`, y solo tenía que quedar esa carpeta",
                visible(&name)
            ));
        }
    }
    check_links(&folder.join(top), top, top)
}

/// Las entradas de `folder`, cada una con su nombre, que tiene que ser
/// UTF-8, y su ruta. Falla en la primera que no se pueda leer.
fn read_folder(folder: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let entries = fs::read_dir(folder)
        .map_err(|error| format!("no se puede listar {}: {error}", folder.display()))?;
    entries
        .map(|entry| {
            let entry = entry
                .map_err(|error| format!("no se puede listar {}: {error}", folder.display()))?;
            let name = entry.file_name().into_string().map_err(|name| {
                format!(
                    "lo sacado lleva un nombre que no es UTF-8: `{}`",
                    name.to_string_lossy()
                )
            })?;
            Ok((name, entry.path()))
        })
        .collect()
}

/// Recorre `folder`, que visto desde donde se sacó Zig es `relative`, sin
/// entrar en los enlaces, y falla en el primer enlace que salga de `top`.
fn check_links(folder: &Path, relative: &str, top: &str) -> Result<(), String> {
    for (name, path) in read_folder(folder)? {
        let relative = format!("{relative}/{name}");
        let kind = fs::symlink_metadata(&path)
            .map_err(|error| format!("no se puede mirar {}: {error}", path.display()))?
            .file_type();
        if kind.is_symlink() {
            let target = fs::read_link(&path).map_err(|error| {
                format!("no se puede leer el enlace {}: {error}", path.display())
            })?;
            let target = target.to_string_lossy();
            if !link_stays_inside(&relative, &target, top) {
                return Err(format!(
                    "lo sacado lleva un enlace, `{}`, a `{}`, que sale de `{top}/`",
                    visible(&relative),
                    visible(&target)
                ));
            }
        } else if kind.is_dir() {
            check_links(&path, &relative, top)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::collections::HashMap;

    use super::*;
    use crate::testing::{TempFolder, link_folder};

    // ---------------------------------------------------------------
    // Una receta de prueba y herramientas de mentira: ni red, ni Zig,
    // ni git, ni tar
    // ---------------------------------------------------------------

    const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
    const ZIG_BYTES: &[u8] = b"un zig de mentira, comprimido";
    const ZIG_URL: &str = "https://ziglang.org/download/9.9.9/zig-prueba-9.9.9.tar.xz";
    const DEPENDENCY_BYTES: &[u8] = b"una dependencia de mentira, comprimida";
    const DEPENDENCY_URL: &str = "https://deps.files.ghostty.org/pieza-0123.tar.gz";
    const DEPENDENCY_HASH: &str = "pieza-0.1.0-abc";
    const TOP: &str = "zig-prueba-9.9.9";
    const LICENSE: &[u8] = b"la licencia";
    const HEADER: &[u8] = b"la cabecera";
    const OTHER_HEADER: &[u8] = b"otra cabecera";
    const LIBRARY_BYTES: &[u8] = b"!<arch>\nla biblioteca";

    fn leak(text: String) -> &'static str {
        text.leak()
    }

    /// Una receta con sus valores fijados calculados de lo que dan las
    /// herramientas de mentira.
    fn sample() -> Recipe {
        Recipe {
            name: "prueba",
            version: "1.2.3",
            folder: "prueba-1.2.3",
            zig_version: "9.9.9",
            zig: ZigArchive {
                file_name: "zig-prueba-9.9.9.tar.xz",
                url: ZIG_URL,
                size: ZIG_BYTES.len() as u64,
                sha256: leak(sha256_hex(ZIG_BYTES)),
                folder: TOP,
            },
            source_url: "https://github.com/prueba/prueba.git",
            tag: "prueba-1.2.3",
            commit: COMMIT,
            dependencies: vec![Dependency {
                url: DEPENDENCY_URL,
                size: DEPENDENCY_BYTES.len() as u64,
                sha256: leak(sha256_hex(DEPENDENCY_BYTES)),
                hash: DEPENDENCY_HASH,
            }],
            target: "x86_64-linux-gnu",
            headers: "include/prueba",
            pinned: vec![
                PinnedFile {
                    to: "LICENSE",
                    sha256: leak(sha256_hex(LICENSE)),
                    origin: Origin::Source,
                },
                PinnedFile {
                    to: "include/prueba/vt.h",
                    sha256: leak(sha256_hex(HEADER)),
                    origin: Origin::Build,
                },
                PinnedFile {
                    to: "include/prueba/vt/otra.h",
                    sha256: leak(sha256_hex(OTHER_HEADER)),
                    origin: Origin::Build,
                },
            ],
        }
    }

    /// La línea de `tar -tvf` de GNU para la entrada `name`: carpeta si
    /// acaba en `/`, archivo si no.
    fn gnu_line(name: &str) -> String {
        let kind = if name.ends_with('/') { 'd' } else { '-' };
        format!("{kind}rwxr-xr-x usuario/grupo 0 2026-10-01 00:00 {name}")
    }

    /// Lo que diría `tar` de un archivo con las entradas `names`, carpetas y
    /// archivos.
    fn listing(names: &[&str]) -> TarListing {
        TarListing {
            names: names.iter().map(|name| (*name).to_owned()).collect(),
            verbose: names.iter().map(|name| gnu_line(name)).collect(),
        }
    }

    /// El listado de un Zig bueno.
    fn good_listing() -> TarListing {
        listing(&[
            "zig-prueba-9.9.9/",
            "zig-prueba-9.9.9/zig",
            "zig-prueba-9.9.9/lib/",
            "zig-prueba-9.9.9/lib/std.zig",
        ])
    }

    fn files(entries: &[(&str, &[u8])]) -> Vec<(String, Vec<u8>)> {
        entries
            .iter()
            .map(|(name, bytes)| ((*name).to_owned(), bytes.to_vec()))
            .collect()
    }

    /// Escribe `entries` bajo `folder`, creando sus carpetas.
    fn write_all(folder: &Path, entries: &[(String, Vec<u8>)]) {
        for (name, bytes) in entries {
            write_file(folder, name, bytes).unwrap();
        }
    }

    /// Una compilación de `zig build`, con sus rutas y opciones.
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Built {
        zig: PathBuf,
        source: PathBuf,
        arguments: Vec<String>,
        prefix: PathBuf,
        global_cache: PathBuf,
        local_cache: PathBuf,
    }

    /// Herramientas que no salen de este proceso, hacen lo que se les dice y
    /// apuntan lo que se les pide.
    struct FakeTools {
        served: HashMap<String, Vec<u8>>,
        listing: TarListing,
        /// Lo que deja sacar el archivo, visto desde la carpeta de destino.
        unpacked: Vec<(String, Vec<u8>)>,
        /// Un enlace a una carpeta que deja también sacar el archivo, aunque
        /// su lista no lo diga: su nombre, visto desde la carpeta de
        /// destino, y la carpeta a la que lleva.
        unpacked_link: Option<(String, PathBuf)>,
        zig_version: String,
        /// Lo que dice git de `HEAD`. Si no se dice, el commit pedido.
        head: Option<String>,
        /// Lo que trae git.
        source: Vec<(String, Vec<u8>)>,
        /// El hash que le da `zig fetch` a la dependencia, y con qué se le llama.
        dependency_hash: String,
        dependencies: Vec<(PathBuf, String, PathBuf, PathBuf)>,
        /// Lo que deja `zig build` en el prefijo.
        built: Vec<(String, Vec<u8>)>,
        /// La herramienta que falla, si alguna.
        failing: Option<&'static str>,
        calls: Vec<&'static str>,
        fetched: Vec<(String, String)>,
        builds: Vec<Built>,
        fetched_commit: Cell<Option<String>>,
    }

    impl FakeTools {
        /// Unas que sirven el Zig de `sample` y compilan bien.
        fn good() -> Self {
            let mut served = HashMap::new();
            served.insert(ZIG_URL.to_owned(), ZIG_BYTES.to_vec());
            served.insert(DEPENDENCY_URL.to_owned(), DEPENDENCY_BYTES.to_vec());
            Self {
                dependency_hash: DEPENDENCY_HASH.to_owned(),
                dependencies: Vec::new(),
                served,
                listing: good_listing(),
                unpacked: files(&[
                    ("zig-prueba-9.9.9/zig", b"el ejecutable de zig"),
                    ("zig-prueba-9.9.9/lib/std.zig", b"std"),
                ]),
                unpacked_link: None,
                zig_version: "9.9.9\n".to_owned(),
                head: None,
                source: files(&[("LICENSE", LICENSE), ("build.zig", b"la receta")]),
                built: files(&[
                    ("lib/libghostty-vt.a", LIBRARY_BYTES),
                    ("lib/libghostty-vt.so", b"la compartida"),
                    ("lib/pkgconfig/ghostty-vt.pc", b"pkg-config"),
                    ("include/prueba/vt.h", HEADER),
                    ("include/prueba/vt/otra.h", OTHER_HEADER),
                ]),
                failing: None,
                calls: Vec::new(),
                fetched: Vec::new(),
                builds: Vec::new(),
                fetched_commit: Cell::new(None),
            }
        }

        /// Apunta la llamada `name` y falla si es la que tiene que fallar.
        fn call(&mut self, name: &'static str) -> Result<(), String> {
            self.calls.push(name);
            if self.failing == Some(name) {
                Err(format!("{name} falla, de mentira"))
            } else {
                Ok(())
            }
        }

        /// Cambia, en lo que deja `zig build`, el contenido de `name`, o lo
        /// quita si `bytes` es `None`.
        fn set_built(&mut self, name: &str, bytes: Option<&[u8]>) {
            self.built.retain(|(found, _)| found != name);
            if let Some(bytes) = bytes {
                self.built.push((name.to_owned(), bytes.to_vec()));
            }
        }
    }

    impl BuildTools for FakeTools {
        fn download(&mut self, url: &str, _: u64) -> Result<Vec<u8>, String> {
            self.call("download")?;
            self.served
                .get(url)
                .cloned()
                .ok_or_else(|| "sin red, de mentira".to_owned())
        }

        fn tar_list(&mut self, archive: &Path) -> Result<TarListing, String> {
            self.call("tar_list")?;
            assert!(archive.is_file(), "{}", archive.display());
            Ok(self.listing.clone())
        }

        fn tar_extract(&mut self, archive: &Path, into: &Path) -> Result<(), String> {
            self.call("tar_extract")?;
            assert!(archive.is_file(), "{}", archive.display());
            assert!(into.is_dir(), "{}", into.display());
            write_all(into, &self.unpacked);
            if let Some((name, target)) = &self.unpacked_link {
                let link = native::join(into, name);
                if let Some(parent) = link.parent() {
                    fs::create_dir_all(parent).unwrap();
                }
                link_folder(target, &link);
            }
            Ok(())
        }

        fn zig_version(&mut self, zig: &Path) -> Result<String, String> {
            self.call("zig_version")?;
            assert!(zig.is_file(), "{}", zig.display());
            Ok(self.zig_version.clone())
        }

        fn git_fetch(&mut self, url: &str, commit: &str, into: &Path) -> Result<(), String> {
            self.call("git_fetch")?;
            assert!(!into.exists(), "{}", into.display());
            self.fetched.push((url.to_owned(), commit.to_owned()));
            self.fetched_commit.set(Some(commit.to_owned()));
            write_all(into, &self.source);
            Ok(())
        }

        fn git_head(&mut self, repository: &Path) -> Result<String, String> {
            self.call("git_head")?;
            assert!(repository.is_dir(), "{}", repository.display());
            Ok(self
                .head
                .clone()
                .or_else(|| self.fetched_commit.take())
                .map(|commit| format!("{commit}\n"))
                .unwrap_or_default())
        }

        fn download_dependency(&mut self, url: &str, _: u64) -> Result<Vec<u8>, String> {
            self.call("download_dependency")?;
            Ok(self.served.get(url).cloned().unwrap_or_default())
        }

        fn zig_init(&mut self, zig: &Path, project: &Path, _: &Path) -> Result<(), String> {
            self.call("zig_init")?;
            assert!(zig.is_file(), "{}", zig.display());
            assert_eq!(fs::read_dir(project).unwrap().count(), 0);
            Ok(())
        }

        fn zig_fetch(
            &mut self,
            zig: &Path,
            project: &Path,
            name: &str,
            archive: &Path,
            cache: &Path,
        ) -> Result<(), String> {
            self.call("zig_fetch")?;
            assert!(zig.is_file(), "{}", zig.display());
            assert_eq!(fs::read(archive).unwrap(), DEPENDENCY_BYTES);
            let stored = format!("p/{}.tar.gz", self.dependency_hash);
            assert!(!native::join(cache, &stored).exists());
            write_file(cache, &stored, b"guardada").unwrap();
            self.dependencies.push((
                project.to_path_buf(),
                name.to_owned(),
                archive.to_path_buf(),
                cache.to_path_buf(),
            ));
            Ok(())
        }

        fn zig_build(&mut self, build: &ZigBuild) -> Result<(), String> {
            self.call("zig_build")?;
            self.builds.push(Built {
                zig: build.zig.to_path_buf(),
                source: build.source.to_path_buf(),
                arguments: build.arguments.to_vec(),
                prefix: build.prefix.to_path_buf(),
                global_cache: build.global_cache.to_path_buf(),
                local_cache: build.local_cache.to_path_buf(),
            });
            write_all(build.prefix, &self.built);
            Ok(())
        }
    }

    /// Herramientas a las que no se debe llamar: apuntan la llamada y
    /// fallan.
    #[derive(Default)]
    struct Forbidden {
        calls: Vec<&'static str>,
    }

    impl Forbidden {
        fn refuse<T>(&mut self, name: &'static str) -> Result<T, String> {
            self.calls.push(name);
            Err(format!("no se debía llamar a {name}"))
        }
    }

    impl BuildTools for Forbidden {
        fn download(&mut self, _: &str, _: u64) -> Result<Vec<u8>, String> {
            self.refuse("download")
        }
        fn download_dependency(&mut self, _: &str, _: u64) -> Result<Vec<u8>, String> {
            self.refuse("download_dependency")
        }
        fn zig_init(&mut self, _: &Path, _: &Path, _: &Path) -> Result<(), String> {
            self.refuse("zig_init")
        }
        fn zig_fetch(
            &mut self,
            _: &Path,
            _: &Path,
            _: &str,
            _: &Path,
            _: &Path,
        ) -> Result<(), String> {
            self.refuse("zig_fetch")
        }
        fn tar_list(&mut self, _: &Path) -> Result<TarListing, String> {
            self.refuse("tar_list")
        }
        fn tar_extract(&mut self, _: &Path, _: &Path) -> Result<(), String> {
            self.refuse("tar_extract")
        }
        fn zig_version(&mut self, _: &Path) -> Result<String, String> {
            self.refuse("zig_version")
        }
        fn git_fetch(&mut self, _: &str, _: &str, _: &Path) -> Result<(), String> {
            self.refuse("git_fetch")
        }
        fn git_head(&mut self, _: &Path) -> Result<String, String> {
            self.refuse("git_head")
        }
        fn zig_build(&mut self, _: &ZigBuild) -> Result<(), String> {
            self.refuse("zig_build")
        }
    }

    /// Todo lo que hay bajo `folder`, con `/`, ordenado; las carpetas, con
    /// una barra al final. Vacío si `folder` no existe. Sin la caché de Zig,
    /// que se queda vaya bien o mal: lo que guarda va por su hash.
    fn tree(folder: &Path) -> Vec<String> {
        fn walk(folder: &Path, prefix: &str, found: &mut Vec<String>) {
            let Ok(entries) = fs::read_dir(folder) else {
                return;
            };
            for entry in entries {
                let entry = entry.unwrap();
                let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
                if entry.file_type().unwrap().is_dir() {
                    found.push(format!("{name}/"));
                    walk(&entry.path(), &format!("{name}/"), found);
                } else {
                    found.push(name);
                }
            }
        }
        let mut found = Vec::new();
        walk(folder, "", &mut found);
        found.retain(|name| !name.starts_with(ZIG_CACHE));
        found.sort();
        found
    }

    /// Lo que queda en `target/native/` con la receta de prueba instalada.
    const INSTALLED: [&str; 10] = [
        "prueba-1.2.3/",
        "prueba-1.2.3/LICENSE",
        "prueba-1.2.3/VERSION.txt",
        "prueba-1.2.3/include/",
        "prueba-1.2.3/include/prueba/",
        "prueba-1.2.3/include/prueba/vt.h",
        "prueba-1.2.3/include/prueba/vt/",
        "prueba-1.2.3/include/prueba/vt/otra.h",
        "prueba-1.2.3/lib/",
        "prueba-1.2.3/lib/libghostty-vt.a",
    ];

    /// Las llamadas de una compilación entera, en orden.
    const ALL_CALLS: [&str; 10] = [
        "download",
        "tar_list",
        "tar_extract",
        "zig_version",
        "git_fetch",
        "git_head",
        "zig_init",
        "download_dependency",
        "zig_fetch",
        "zig_build",
    ];

    /// Una carpeta temporal y, dentro, el `target/native` de un repositorio
    /// que todavía no ha compilado nada: no existe.
    fn empty_root(label: &str) -> (TempFolder, PathBuf) {
        let folder = TempFolder::new(&format!("build-ghostty-{label}"));
        let root = native::directory(folder.path());
        (folder, root)
    }

    /// Lo mismo, con la receta de prueba ya instalada.
    fn installed_root(label: &str) -> (TempFolder, PathBuf, Recipe) {
        let (folder, root) = empty_root(label);
        let recipe = sample();
        build(&root, &recipe, &mut FakeTools::good()).unwrap();
        assert_eq!(tree(&root), INSTALLED);
        (folder, root, recipe)
    }

    // ---------------------------------------------------------------
    // La compilación
    // ---------------------------------------------------------------

    #[test]
    fn la_primera_ejecucion_baja_zig_trae_el_codigo_compila_e_instala() {
        let (_folder, root) = empty_root("primera");
        let recipe = sample();
        let mut tools = FakeTools::good();

        assert_eq!(state(&root.join("prueba-1.2.3"), &recipe), State::Missing);
        build(&root, &recipe, &mut tools).unwrap();

        // Solo lo que se nombra, cada cosa en su sitio: ni la compartida, ni
        // pkg-config, ni el código, ni Zig, ni la carpeta de trabajo.
        assert_eq!(tree(&root), INSTALLED);
        let folder = root.join("prueba-1.2.3");
        assert_eq!(
            fs::read(folder.join("lib/libghostty-vt.a")).unwrap(),
            LIBRARY_BYTES
        );
        assert_eq!(fs::read(folder.join("LICENSE")).unwrap(), LICENSE);
        assert_eq!(
            fs::read(folder.join("include/prueba/vt/otra.h")).unwrap(),
            OTHER_HEADER
        );
        assert_eq!(state(&folder, &recipe), State::Ready);

        // Cada herramienta una vez y en orden.
        assert_eq!(tools.calls, ALL_CALLS);
        // El código, de la dirección y el commit fijados.
        assert_eq!(
            tools.fetched,
            [(
                "https://github.com/prueba/prueba.git".to_owned(),
                COMMIT.to_owned()
            )]
        );
        // Zig, el sacado en la carpeta de trabajo; las opciones, las de la
        // receta; y las dos cachés, dentro de `target/native/`: la global en
        // su sitio y la local en la carpeta de trabajo, que se borra.
        let work = root.join("prueba-1.2.3.tmp");
        assert_eq!(
            tools.builds,
            [Built {
                zig: work.join("zig").join(TOP).join("zig"),
                source: work.join("fuente"),
                arguments: build_arguments(&recipe),
                prefix: work.join("instalado"),
                global_cache: root.join("zig-cache"),
                local_cache: work.join("zig-cache-local"),
            }]
        );
        // Y la dependencia, a la misma caché global, que es donde la busca.
        assert_eq!(
            tools.dependencies,
            [(
                work.join("proyecto"),
                "d0".to_owned(),
                work.join("dependencias").join("pieza-0123.tar.gz"),
                root.join("zig-cache")
            )]
        );
        assert!(!work.exists());
    }

    #[test]
    fn una_dependencia_que_no_cuadra_no_se_usa() {
        let mut tampered = DEPENDENCY_BYTES.to_vec();
        tampered[3] ^= 1;
        for (label, served, expected) in [
            ("hash", tampered.clone(), sha256_hex(&tampered)),
            ("vacia", Vec::new(), "tiene 0 bytes".to_owned()),
        ] {
            let (_folder, root) = empty_root(&format!("pieza-{label}"));
            let mut tools = FakeTools::good();
            tools.served.insert(DEPENDENCY_URL.to_owned(), served);

            let error = build(&root, &sample(), &mut tools).unwrap_err();

            assert!(
                error.contains("no es la dependencia fijada y se descarta"),
                "{error}"
            );
            assert!(error.contains(&expected), "{label}: {error}");
            // Zig no llega a verla.
            assert_eq!(tools.calls, ALL_CALLS[..8], "{label}");
            assert!(tree(&root).is_empty(), "{label}: {:?}", tree(&root));
        }

        // Aunque sea la fijada, si Zig le da otro nombre no es la que pide el
        // código, y al compilar la bajaría él.
        let (_folder, root) = empty_root("pieza-otra");
        let mut tools = FakeTools::good();
        tools.dependency_hash = "pieza-0.2.0-def".to_owned();

        let error = build(&root, &sample(), &mut tools).unwrap_err();

        assert!(error.contains(DEPENDENCY_HASH), "{error}");
        assert_eq!(tools.calls, ALL_CALLS[..9]);
    }

    #[test]
    fn version_txt_apunta_el_commit_zig_las_opciones_y_los_hashes() {
        let (_folder, root, _) = installed_root("version");

        let text = fs::read_to_string(root.join("prueba-1.2.3/VERSION.txt")).unwrap();

        let expected = format!(
            "prueba 1.2.3\n\
             compilada desde: https://github.com/prueba/prueba.git\n\
             etiqueta: prueba-1.2.3\n\
             commit: {COMMIT}\n\
             zig: 9.9.9\n\
             zig origen: {ZIG_URL}\n\
             zig sha256: {}\n\
             zig build: -Demit-lib-vt=true -Dtarget=x86_64-linux-gnu -Doptimize=ReleaseFast \
             -Dlib-version-string=1.2.3\n\
             sha256 de cada archivo:\n\
             {}  lib/libghostty-vt.a\n\
             {}  LICENSE\n\
             {}  include/prueba/vt.h\n\
             {}  include/prueba/vt/otra.h\n",
            sha256_hex(ZIG_BYTES),
            sha256_hex(LIBRARY_BYTES),
            sha256_hex(LICENSE),
            sha256_hex(HEADER),
            sha256_hex(OTHER_HEADER),
        );
        assert_eq!(text, expected);
        assert_eq!(native::declared_version(&text), Some(("prueba", "1.2.3")));
        // Sin rutas de la máquina.
        assert!(!text.contains('\\'), "{text}");
        assert!(!text.contains("target/native"), "{text}");
        assert!(!text.contains("--prefix"), "{text}");
    }

    #[test]
    fn la_segunda_ejecucion_no_baja_ni_lanza_nada() {
        let (_folder, root, recipe) = installed_root("segunda");
        let library = root.join("prueba-1.2.3/lib/libghostty-vt.a");
        let before = fs::metadata(&library).unwrap().modified().unwrap();
        let mut tools = Forbidden::default();

        assert_eq!(build(&root, &recipe, &mut tools), Ok(()));

        assert!(tools.calls.is_empty(), "{:?}", tools.calls);
        assert_eq!(tree(&root), INSTALLED);
        assert_eq!(fs::metadata(&library).unwrap().modified().unwrap(), before);
        // Y `--check` tampoco.
        assert_eq!(check(&root, &recipe), Ok(()));
    }

    #[test]
    fn un_zig_que_no_cuadra_se_descarta_sin_escribirlo() {
        let recipe = sample();
        let mut tampered = ZIG_BYTES.to_vec();
        tampered[3] ^= 1;
        for (label, served, expected) in [
            // Del mismo tamaño, con un byte cambiado: el hash.
            ("hash", tampered.clone(), sha256_hex(&tampered)),
            // De otro tamaño, aunque empiece igual.
            (
                "largo",
                [ZIG_BYTES, b" "].concat(),
                format!("tiene {} bytes", ZIG_BYTES.len() + 1),
            ),
            ("vacio", Vec::new(), "tiene 0 bytes".to_owned()),
        ] {
            let (_folder, root) = empty_root(&format!("zig-{label}"));
            let mut tools = FakeTools::good();
            tools.served.insert(ZIG_URL.to_owned(), served);

            let error = build(&root, &recipe, &mut tools).unwrap_err();

            assert!(
                error.contains("no es el Zig fijado y se descarta"),
                "{error}"
            );
            assert!(error.contains(&expected), "{label}: {error}");
            // Ni se escribió ni se abrió: no queda nada, ni la carpeta.
            assert!(!root.exists(), "{label}");
            assert_eq!(tools.calls, ["download"], "{label}");
        }
    }

    #[test]
    fn si_la_descarga_falla_no_queda_nada() {
        let (_folder, root) = empty_root("sin-red");
        let mut tools = FakeTools::good();
        tools.served.clear();

        let error = build(&root, &sample(), &mut tools).unwrap_err();

        assert_eq!(error, "prueba 1.2.3: sin red, de mentira");
        assert!(!root.exists());
    }

    #[test]
    fn una_direccion_o_un_commit_no_admitidos_no_se_piden() {
        type Change = fn(&mut Recipe);
        let cases: [(&str, Change, &str); 7] = [
            (
                "pieza-otro-host",
                |recipe| recipe.dependencies[0].url = "https://github.com/a/pieza.tar.gz",
                "solo se descarga de `deps.files.ghostty.org`",
            ),
            (
                "zig-http",
                |recipe| recipe.zig.url = "http://ziglang.org/download/9.9.9/zig.tar.xz",
                "solo se descarga por HTTPS",
            ),
            (
                "zig-otro-host",
                |recipe| recipe.zig.url = "https://github.com/ziglang/zig.tar.xz",
                "solo se descarga de `ziglang.org`",
            ),
            (
                "codigo-otro-host",
                |recipe| recipe.source_url = "https://ziglang.org/ghostty.git",
                "solo se descarga de `github.com`",
            ),
            (
                "codigo-ssh",
                |recipe| recipe.source_url = "git@github.com:ghostty-org/ghostty.git",
                "solo se descarga por HTTPS",
            ),
            (
                "commit-corto",
                |recipe| recipe.commit = "0123456789abcdef",
                "no es el SHA-1 completo de un commit",
            ),
            (
                "commit-mayusculas",
                |recipe| recipe.commit = "0123456789ABCDEF0123456789ABCDEF01234567",
                "no es el SHA-1 completo de un commit",
            ),
        ];
        for (label, change, expected) in cases {
            let (_folder, root) = empty_root(&format!("direccion-{label}"));
            let mut recipe = sample();
            change(&mut recipe);
            let mut tools = FakeTools::good();

            let error = build(&root, &recipe, &mut tools).unwrap_err();

            assert!(error.contains(expected), "{label}: {error}");
            assert!(tools.calls.is_empty(), "{label}: {:?}", tools.calls);
            assert!(!root.exists(), "{label}");
        }
    }

    /// Las entradas que hacen rechazar el archivo de Zig entero, cada una con
    /// su línea de `tar -tvf` y lo que tiene que decir el error.
    fn dangerous_entries() -> Vec<(String, String, &'static str)> {
        let entry = |name: &str, line: String, expected| (name.to_owned(), line, expected);
        let link = |name: &str, target: &str, expected| {
            entry(
                name,
                format!("lrwxrwxrwx u/g 0 2026-10-01 00:00 {name} -> {target}"),
                expected,
            )
        };
        let hard = |name: &str, target: &str, expected| {
            entry(
                name,
                format!("hrw-r--r-- u/g 0 2026-10-01 00:00 {name} link to {target}"),
                expected,
            )
        };
        vec![
            entry("../fuera", gnu_line("../fuera"), "sube con `..`"),
            entry(
                "zig-prueba-9.9.9/../../fuera",
                gnu_line("zig-prueba-9.9.9/../../fuera"),
                "sube con `..`",
            ),
            entry(
                "/etc/passwd",
                gnu_line("/etc/passwd"),
                "es una ruta absoluta",
            ),
            entry(
                "otra-carpeta/zig",
                gnu_line("otra-carpeta/zig"),
                "no está dentro",
            ),
            entry(
                "zig-prueba-9.9.9x/zig",
                gnu_line("zig-prueba-9.9.9x/zig"),
                "no está dentro",
            ),
            entry("", gnu_line(""), "no tiene nombre"),
            entry(
                "zig-prueba-9.9.9/a\nb",
                gnu_line("zig-prueba-9.9.9/a\nb"),
                "carácter de control",
            ),
            link("zig-prueba-9.9.9/fuera", "../../fuera", "sale de"),
            link("zig-prueba-9.9.9/fuera", "..", "sale de"),
            link("zig-prueba-9.9.9/a/b", "../../../etc", "sale de"),
            link("zig-prueba-9.9.9/etc", "/etc", "sale de"),
            link("zig-prueba-9.9.9/vacio", "", "sale de"),
            link("zig-prueba-9.9.9/unidad", "C:/Windows", "sale de"),
            link("zig-prueba-9.9.9/barra", "..\\..\\fuera", "sale de"),
            hard("zig-prueba-9.9.9/duro", "/etc/passwd", "enlace duro"),
            hard("zig-prueba-9.9.9/duro", "../fuera", "enlace duro"),
            hard(
                "zig-prueba-9.9.9/duro",
                "zig-prueba-9.9.9/../x",
                "enlace duro",
            ),
            // Archivos especiales: dispositivos, tuberías y sockets.
            entry(
                "zig-prueba-9.9.9/disco",
                "brw-r--r-- u/g 8,0 2026-10-01 00:00 zig-prueba-9.9.9/disco".to_owned(),
                "tipo que no se admite",
            ),
            entry(
                "zig-prueba-9.9.9/tty",
                "crw-r--r-- u/g 4,0 2026-10-01 00:00 zig-prueba-9.9.9/tty".to_owned(),
                "tipo que no se admite",
            ),
            entry(
                "zig-prueba-9.9.9/fifo",
                "prw-r--r-- u/g 0 2026-10-01 00:00 zig-prueba-9.9.9/fifo".to_owned(),
                "tipo que no se admite",
            ),
            // Una línea que no se entiende: no acaba por el nombre.
            entry(
                "zig-prueba-9.9.9/zig",
                "-rwxr-xr-x u/g 0 2026-10-01 00:00 zig-prueba-9.9.9/otro".to_owned(),
                "no se entiende",
            ),
            entry(
                "zig-prueba-9.9.9/enlace",
                "lrwxrwxrwx u/g 0 2026-10-01 00:00 zig-prueba-9.9.9/enlace".to_owned(),
                "no se entiende",
            ),
            entry(
                "zig-prueba-9.9.9/zig",
                String::new(),
                "tipo que no se admite",
            ),
        ]
    }

    #[test]
    fn una_entrada_peligrosa_del_archivo_de_zig_lo_rechaza_entero() {
        for (name, line, expected) in dangerous_entries() {
            let (_folder, root) = empty_root("entrada-mala");
            let mut tools = FakeTools::good();
            // Todo lo bueno y, en medio, la entrada mala.
            let mut listing = good_listing();
            listing.names.insert(2, name.clone());
            listing.verbose.insert(2, line);
            tools.listing = listing;

            let error = build(&root, &sample(), &mut tools).unwrap_err();

            assert!(
                error.contains("una entrada que no se admite"),
                "{name:?}: {error}"
            );
            assert!(error.contains(expected), "{name:?}: {error}");
            assert!(error.contains("No se saca nada"), "{error}");
            // No se sacó nada, no se ejecutó nada y no queda nada.
            assert_eq!(tools.calls, ["download", "tar_list"], "{name:?}");
            assert!(tree(&root).is_empty(), "{name:?}: {:?}", tree(&root));
        }
    }

    #[test]
    fn una_lista_de_tar_que_no_cuadra_rechaza_el_archivo() {
        for (label, listing, expected) in [
            (
                "falta-una-linea",
                TarListing {
                    names: good_listing().names,
                    verbose: good_listing().verbose[1..].to_vec(),
                },
                "no cuadran",
            ),
            ("vacia", TarListing::default(), "no trae nada"),
        ] {
            let (_folder, root) = empty_root(&format!("lista-{label}"));
            let mut tools = FakeTools::good();
            tools.listing = listing;

            let error = build(&root, &sample(), &mut tools).unwrap_err();

            assert!(error.contains(expected), "{label}: {error}");
            assert_eq!(tools.calls, ["download", "tar_list"], "{label}");
            assert!(tree(&root).is_empty(), "{label}");
        }
    }

    #[test]
    fn los_enlaces_que_se_quedan_dentro_y_un_punto_delante_se_admiten() {
        let names_and_lines = [
            ("./", "drwxr-xr-x u/g 0 2026-10-01 00:00 ./".to_owned()),
            ("./zig-prueba-9.9.9/", gnu_line("./zig-prueba-9.9.9/")),
            ("./zig-prueba-9.9.9/zig", gnu_line("./zig-prueba-9.9.9/zig")),
            (
                "zig-prueba-9.9.9/lib/actual",
                "lrwxrwxrwx u/g 0 2026-10-01 00:00 zig-prueba-9.9.9/lib/actual -> ../lib"
                    .to_owned(),
            ),
            (
                "zig-prueba-9.9.9/bin/zig",
                "lrwxrwxrwx u/g 0 2026-10-01 00:00 zig-prueba-9.9.9/bin/zig -> ../zig".to_owned(),
            ),
            (
                "zig-prueba-9.9.9/aqui",
                "lrwxrwxrwx u/g 0 2026-10-01 00:00 zig-prueba-9.9.9/aqui -> .".to_owned(),
            ),
            // Con el nombre de la carpeta otra vez, sin salir de ella.
            (
                "zig-prueba-9.9.9/vuelta",
                "lrwxrwxrwx u/g 0 2026-10-01 00:00 zig-prueba-9.9.9/vuelta -> ../zig-prueba-9.9.9/zig"
                    .to_owned(),
            ),
            (
                "zig-prueba-9.9.9/duro",
                "hrw-r--r-- u/g 0 2026-10-01 00:00 zig-prueba-9.9.9/duro link to zig-prueba-9.9.9/zig"
                    .to_owned(),
            ),
            // El enlace duro como lo da libarchive, con `-`.
            (
                "zig-prueba-9.9.9/duro2",
                "-rw-r--r--  0 u g 0 Oct  1 00:00 zig-prueba-9.9.9/duro2 link to zig-prueba-9.9.9/zig"
                    .to_owned(),
            ),
            // Un nombre con espacios y con ` -> ` dentro.
            (
                "zig-prueba-9.9.9/con espacio -> raro",
                gnu_line("zig-prueba-9.9.9/con espacio -> raro"),
            ),
        ];
        let listing = TarListing {
            names: names_and_lines
                .iter()
                .map(|(name, _)| (*name).to_owned())
                .collect(),
            verbose: names_and_lines
                .iter()
                .map(|(_, line)| line.clone())
                .collect(),
        };

        assert_eq!(check_tar(&listing, "zig.tar.xz", TOP), Ok(()));
        assert_eq!(check_tar(&good_listing(), "zig.tar.xz", TOP), Ok(()));
    }

    #[test]
    fn las_lineas_de_tar_de_gnu_y_de_libarchive_se_leen_igual() {
        // Lo que escriben GNU tar 1.35 y bsdtar 3.7 de las mismas entradas.
        for (name, line, expected) in [
            (
                "zig/",
                "drwxr-xr-x andy/users 0 2026-10-01 12:00 zig/",
                TarEntry::Directory,
            ),
            (
                "zig/",
                "drwxr-xr-x  0 andy   users       0 Oct  1 12:00 zig/",
                TarEntry::Directory,
            ),
            (
                "zig/zig",
                "-rwxr-xr-x andy/users 1234 2026-10-01 12:00 zig/zig",
                TarEntry::Regular,
            ),
            (
                "zig/zig",
                "-rwxr-xr-x  0 andy   users    1234 Oct  1 12:00 zig/zig",
                TarEntry::Regular,
            ),
            (
                "zig/a",
                "lrwxrwxrwx andy/users 0 2026-10-01 12:00 zig/a -> b",
                TarEntry::Symlink("b"),
            ),
            (
                "zig/a",
                "lrwxr-xr-x  0 andy   users       0 Oct  1 12:00 zig/a -> b c",
                TarEntry::Symlink("b c"),
            ),
            (
                "zig/h",
                "hrw-r--r-- andy/users 0 2026-10-01 12:00 zig/h link to zig/zig",
                TarEntry::Hardlink("zig/zig"),
            ),
            (
                "zig/h",
                "hrw-r--r--  0 andy   users       0 Oct  1 12:00 zig/h link to zig/zig",
                TarEntry::Hardlink("zig/zig"),
            ),
        ] {
            assert_eq!(tar_entry(name, line), Ok(expected), "{line}");
        }
        // Lo que no cuadra con el nombre no se adivina.
        for (name, line) in [
            ("zig/a", "drwxr-xr-x u/g 0 2026-10-01 12:00 zig/b"),
            ("zig/a", "-rwxr-xr-x u/g 0 2026-10-01 12:00 zig/ab"),
            ("zig/a", "lrwxrwxrwx u/g 0 2026-10-01 12:00 zig/b -> zig/a"),
            ("zig/a", "hrw-r--r-- u/g 0 2026-10-01 12:00 zig/a"),
        ] {
            let error = tar_entry(name, line).unwrap_err();
            assert!(error.contains("no se entiende"), "{line}: {error}");
        }
    }

    #[test]
    fn un_enlace_se_mira_desde_su_carpeta() {
        for (name, target, inside) in [
            ("top/a", "b", true),
            ("top/a", "./b", true),
            ("top/a/b", "../c", true),
            ("top/a/b", "../../top/c", true),
            ("top/a", ".", true),
            ("top/a/b/", "../c", true),
            ("./top/a", "b", true),
            ("top/a", "..", false),
            ("top/a", "../b", false),
            ("top/a", "../top/../b", false),
            ("top/a/b", "../../../top/c", false),
            ("top/a", "/top/b", false),
            ("top/a", "", false),
            ("top", "a", false),
            ("top/a", "C:/b", false),
            ("top/a", "b\\..\\..\\c", false),
            ("top/a", "b\nc", false),
        ] {
            assert_eq!(
                link_stays_inside(name, target, "top"),
                inside,
                "{name} -> {target}"
            );
        }
    }

    #[test]
    fn lo_sacado_se_vuelve_a_mirar() {
        let folder = TempFolder::new("build-ghostty-sacado");
        let unpacked = folder.path().join("zig");
        fs::create_dir_all(unpacked.join("top/lib")).unwrap();
        fs::write(unpacked.join("top/zig"), b"zig").unwrap();
        assert_eq!(check_extracted(&unpacked, "top"), Ok(()));

        // Algo junto a la carpeta de Zig.
        fs::write(unpacked.join("colado"), b"colado").unwrap();
        let error = check_extracted(&unpacked, "top").unwrap_err();
        assert!(error.contains("`colado` junto a `top`"), "{error}");
        fs::remove_file(unpacked.join("colado")).unwrap();

        // Un enlace a una carpeta de fuera: en Windows una unión, con su ruta
        // absoluta; en los demás, un enlace simbólico que sube.
        let outside = folder.path().join("fuera");
        fs::create_dir(&outside).unwrap();
        link_folder(&outside, &unpacked.join("top/lib/fuera"));
        let error = check_extracted(&unpacked, "top").unwrap_err();
        assert!(error.contains("`top/lib/fuera`"), "{error}");
        assert!(error.contains("sale de `top/`"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn lo_sacado_con_enlaces_de_dentro_pasa_y_con_uno_que_sube_no() {
        use std::os::unix::fs::symlink;

        let folder = TempFolder::new("build-ghostty-enlaces");
        let unpacked = folder.path().join("zig");
        fs::create_dir_all(unpacked.join("top/lib")).unwrap();
        fs::write(unpacked.join("top/zig"), b"zig").unwrap();
        symlink("../zig", unpacked.join("top/lib/zig")).unwrap();
        symlink(".", unpacked.join("top/lib/aqui")).unwrap();
        assert_eq!(check_extracted(&unpacked, "top"), Ok(()));

        symlink("../../../fuera", unpacked.join("top/lib/fuera")).unwrap();
        let error = check_extracted(&unpacked, "top").unwrap_err();
        assert!(error.contains("`../../../fuera`"), "{error}");
    }

    #[test]
    fn lo_sacado_que_la_lista_no_decia_no_se_ejecuta_ni_se_instala() {
        // La lista de `tar` es la buena, pero en el disco queda algo más: la
        // instalación lo vuelve a mirar antes de lanzar Zig.
        for label in ["archivo-de-mas", "enlace-que-sale"] {
            let (temp, root) = empty_root(&format!("sacado-{label}"));
            let outside = temp.path().join("fuera");
            fs::create_dir(&outside).unwrap();
            fs::write(outside.join("testigo"), b"testigo").unwrap();
            let mut tools = FakeTools::good();
            let expected = if label == "archivo-de-mas" {
                tools
                    .unpacked
                    .push(("colado".to_owned(), b"colado".to_vec()));
                "al sacarlo quedó `colado` junto a `zig-prueba-9.9.9`".to_owned()
            } else {
                tools.unpacked_link =
                    Some(("zig-prueba-9.9.9/lib/fuera".to_owned(), outside.clone()));
                "lo sacado lleva un enlace, `zig-prueba-9.9.9/lib/fuera`".to_owned()
            };

            let error = build(&root, &sample(), &mut tools).unwrap_err();

            assert!(error.contains(&expected), "{label}: {error}");
            // Ni se preguntó a Zig ni se trajo el código, y no queda nada:
            // ni la carpeta de trabajo ni nada instalado.
            assert_eq!(tools.calls, ALL_CALLS[..3], "{label}");
            assert!(tree(&root).is_empty(), "{label}: {:?}", tree(&root));
            // Al borrar la carpeta de trabajo no se entró en el enlace.
            assert_eq!(
                fs::read(outside.join("testigo")).unwrap(),
                b"testigo",
                "{label}"
            );
        }
    }

    #[test]
    fn un_zig_que_dice_otra_version_no_se_usa() {
        for found in ["9.9.8\n", "", "9.9.9-dev\n", "zig 9.9.9\n"] {
            let (_folder, root) = empty_root("otra-version");
            let mut tools = FakeTools::good();
            tools.zig_version = found.to_owned();

            let error = build(&root, &sample(), &mut tools).unwrap_err();

            assert!(error.contains("`zig version` dice"), "{error}");
            assert!(error.contains("se esperaba `9.9.9`"), "{error}");
            assert_eq!(tools.calls, ALL_CALLS[..4], "{found:?}");
            assert!(tree(&root).is_empty(), "{found:?}");
        }
    }

    #[test]
    fn un_zig_que_no_es_un_archivo_no_se_usa() {
        let (_folder, root) = empty_root("sin-zig");
        let mut tools = FakeTools::good();
        tools.unpacked.retain(|(name, _)| !name.ends_with("/zig"));

        let error = build(&root, &sample(), &mut tools).unwrap_err();

        assert!(error.contains("no trae `zig-prueba-9.9.9/zig`"), "{error}");
        assert_eq!(tools.calls, ALL_CALLS[..3]);
        assert!(tree(&root).is_empty());
    }

    #[test]
    fn un_commit_que_no_es_el_fijado_no_se_compila() {
        let other = "fedcba9876543210fedcba9876543210fedcba98";
        for head in [other, "", &COMMIT[..39], "HEAD"] {
            let (_folder, root) = empty_root("otro-commit");
            let mut tools = FakeTools::good();
            tools.head = Some(head.to_owned());

            let error = build(&root, &sample(), &mut tools).unwrap_err();

            let expected = format!("está en el commit `{head}` y se esperaba `{COMMIT}`");
            assert!(error.contains(&expected), "{error}");
            assert_eq!(tools.calls, ALL_CALLS[..6], "{head}");
            assert!(tree(&root).is_empty(), "{head}");
        }
    }

    #[test]
    fn una_licencia_que_no_es_la_fijada_no_se_compila() {
        for (label, license) in [("cambiada", Some(&b"otra licencia"[..])), ("falta", None)] {
            let (_folder, root) = empty_root(&format!("licencia-{label}"));
            let mut tools = FakeTools::good();
            tools.source.retain(|(name, _)| name != "LICENSE");
            if let Some(license) = license {
                tools.source.push(("LICENSE".to_owned(), license.to_vec()));
            }

            let error = build(&root, &sample(), &mut tools).unwrap_err();

            assert!(
                error.contains("no lleva lo fijado y no se compila"),
                "{error}"
            );
            assert!(error.contains("`LICENSE`"), "{error}");
            assert_eq!(tools.calls, ALL_CALLS[..6], "{label}");
            assert!(tree(&root).is_empty(), "{label}");
        }
    }

    #[test]
    fn si_falla_una_herramienta_no_queda_nada() {
        for failing in ALL_CALLS {
            let (_folder, root) = empty_root(&format!("falla-{failing}"));
            let mut tools = FakeTools::good();
            tools.failing = Some(failing);

            let error = build(&root, &sample(), &mut tools).unwrap_err();

            assert!(error.contains(&format!("{failing} falla")), "{error}");
            // Lo de después no se llama, y no queda nada: ni la carpeta de
            // trabajo ni nada instalado.
            let position = ALL_CALLS.iter().position(|call| *call == failing).unwrap();
            assert_eq!(tools.calls, ALL_CALLS[..=position], "{failing}");
            assert!(tree(&root).is_empty(), "{failing}: {:?}", tree(&root));
        }
    }

    #[test]
    fn unas_cabeceras_distintas_de_las_fijadas_hacen_fallar() {
        type Change = fn(&mut FakeTools);
        let cases: [(&str, Change, &str); 7] = [
            (
                "cambiada",
                |tools| tools.set_built("include/prueba/vt.h", Some(b"otra version")),
                "`include/prueba/vt.h`: su SHA-256 es",
            ),
            (
                "falta",
                |tools| tools.set_built("include/prueba/vt/otra.h", None),
                "`include/prueba/vt/otra.h`: falta",
            ),
            (
                "sobra",
                |tools| tools.set_built("include/prueba/vt/nueva.h", Some(b"nueva")),
                "en `include/prueba`: sobra `vt/nueva.h`",
            ),
            (
                "sobra-carpeta",
                |tools| tools.set_built("include/prueba/mas/nueva.h", Some(b"nueva")),
                "en `include/prueba`: sobra la carpeta `mas`",
            ),
            (
                "sin-cabeceras",
                |tools| {
                    tools.set_built("include/prueba/vt.h", None);
                    tools.set_built("include/prueba/vt/otra.h", None);
                },
                "`include/prueba/vt.h`: falta",
            ),
            (
                "sin-biblioteca",
                |tools| tools.set_built("lib/libghostty-vt.a", None),
                "`lib/libghostty-vt.a`: falta",
            ),
            (
                "biblioteca-que-no-es-ar",
                |tools| tools.set_built("lib/libghostty-vt.a", Some(b"\x7fELF compartida")),
                "no empieza como una biblioteca estática",
            ),
        ];
        for (label, change, expected) in cases {
            let (_folder, root) = empty_root(&format!("cabeceras-{label}"));
            let mut tools = FakeTools::good();
            change(&mut tools);

            let error = build(&root, &sample(), &mut tools).unwrap_err();

            assert!(
                error.contains("no es lo esperado y no se instala"),
                "{label}: {error}"
            );
            assert!(error.contains(expected), "{label}: {error}");
            assert_eq!(tools.calls, ALL_CALLS, "{label}");
            assert!(tree(&root).is_empty(), "{label}: {:?}", tree(&root));
        }
    }

    #[test]
    fn si_volver_a_compilar_falla_lo_que_habia_no_pasa_por_bueno() {
        let (_folder, root, recipe) = installed_root("recompilar-falla");
        let folder = root.join("prueba-1.2.3");
        fs::write(folder.join("include/prueba/vt.h"), b"tocada").unwrap();
        let mut tools = FakeTools::good();
        tools.failing = Some("zig_build");

        let error = build(&root, &recipe, &mut tools).unwrap_err();

        assert!(error.contains("zig_build falla"), "{error}");
        // Sigue estropeado y a la vista: ni se dio por bueno ni se cambió.
        assert!(matches!(state(&folder, &recipe), State::Broken(_)));
        assert_eq!(
            fs::read(folder.join("include/prueba/vt.h")).unwrap(),
            b"tocada"
        );
        assert_eq!(tree(&root), INSTALLED);
    }

    #[test]
    fn una_carpeta_de_trabajo_de_una_ejecucion_cortada_no_estorba() {
        // Con la biblioteca instalada no se llama a nada y se borra; sin ella,
        // se sustituye por una nueva.
        for installed in [true, false] {
            let (_folder, root, recipe) = installed_root("cortada");
            if !installed {
                fs::remove_dir_all(root.join("prueba-1.2.3")).unwrap();
            }
            let work = root.join("prueba-1.2.3.tmp");
            fs::create_dir_all(work.join("contenido/lib")).unwrap();
            fs::write(work.join("contenido/lib/libghostty-vt.a"), b"a medias").unwrap();
            fs::write(work.join("zig-prueba-9.9.9.tar.xz"), b"a medias").unwrap();

            // `--check` no la cuenta.
            assert_eq!(check(&root, &recipe).is_ok(), installed);

            let mut tools = FakeTools::good();
            build(&root, &recipe, &mut tools).unwrap();

            assert_eq!(tree(&root), INSTALLED, "{installed}");
            assert_eq!(tools.calls.is_empty(), installed, "{:?}", tools.calls);
        }
    }

    // ---------------------------------------------------------------
    // Lo instalado que no cuadra, y `--check`
    // ---------------------------------------------------------------

    /// Estropea de una forma la carpeta instalada `folder` y devuelve lo que
    /// tiene que decir de ella la comprobación.
    type Damage = fn(&Path) -> String;

    /// Cambia `from` por `to` en el `VERSION.txt` de `folder`.
    fn edit_version(folder: &Path, from: &str, to: &str) {
        let path = folder.join("VERSION.txt");
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(from), "{from}");
        fs::write(&path, text.replacen(from, to, 1)).unwrap();
    }

    const DAMAGES: [(&str, Damage); 15] = [
        ("biblioteca-cambiada", |folder| {
            fs::write(folder.join("lib/libghostty-vt.a"), b"!<arch>\notra").unwrap();
            format!(
                "`lib/libghostty-vt.a`: su SHA-256 es `{}` y `VERSION.txt` apunta `{}`",
                sha256_hex(b"!<arch>\notra"),
                sha256_hex(LIBRARY_BYTES)
            )
        }),
        ("biblioteca-que-no-es-ar", |folder| {
            fs::write(folder.join("lib/libghostty-vt.a"), b"").unwrap();
            "no empieza como una biblioteca estática".to_owned()
        }),
        ("biblioteca-borrada", |folder| {
            fs::remove_file(folder.join("lib/libghostty-vt.a")).unwrap();
            "`lib/libghostty-vt.a`: falta".to_owned()
        }),
        ("cabecera-cambiada", |folder| {
            fs::write(folder.join("include/prueba/vt.h"), b"otra").unwrap();
            format!(
                "`include/prueba/vt.h`: su SHA-256 es `{}` y se esperaba `{}`",
                sha256_hex(b"otra"),
                sha256_hex(HEADER)
            )
        }),
        ("licencia-borrada", |folder| {
            fs::remove_file(folder.join("LICENSE")).unwrap();
            "`LICENSE`: falta".to_owned()
        }),
        ("sobra-archivo", |folder| {
            fs::write(folder.join("lib/libghostty-vt.so"), b"colada").unwrap();
            "sobra `lib/libghostty-vt.so`".to_owned()
        }),
        ("sin-version", |folder| {
            fs::remove_file(folder.join("VERSION.txt")).unwrap();
            "`VERSION.txt`: falta".to_owned()
        }),
        ("otro-commit", |folder| {
            let other = "fedcba9876543210fedcba9876543210fedcba98";
            edit_version(folder, COMMIT, other);
            format!("`VERSION.txt` dice `commit: {other}` donde se esperaba `commit: {COMMIT}`")
        }),
        ("otro-zig", |folder| {
            edit_version(folder, "zig: 9.9.9", "zig: 9.9.8");
            "dice `zig: 9.9.8` donde se esperaba `zig: 9.9.9`".to_owned()
        }),
        ("otras-opciones", |folder| {
            edit_version(folder, "ReleaseFast", "ReleaseSafe");
            "donde se esperaba `zig build: -Demit-lib-vt=true".to_owned()
        }),
        ("otra-version", |folder| {
            edit_version(folder, "prueba 1.2.3", "prueba 1.2.4");
            "dice `prueba 1.2.4` donde se esperaba `prueba 1.2.3`".to_owned()
        }),
        ("version-de-windows", |folder| {
            let text = fs::read_to_string(folder.join("VERSION.txt")).unwrap();
            fs::write(folder.join("VERSION.txt"), text.replace('\n', "\r\n")).unwrap();
            "dice `prueba 1.2.3\\r`".to_owned()
        }),
        ("hash-de-la-biblioteca-roto", |folder| {
            edit_version(folder, "  lib/libghostty-vt.a", "x  lib/libghostty-vt.a");
            "no apunta como debe el SHA-256 de `lib/libghostty-vt.a`".to_owned()
        }),
        ("hash-fijado-cambiado", |folder| {
            let header = sha256_hex(HEADER);
            edit_version(folder, &header, &sha256_hex(b"otra"));
            "no apunta los SHA-256 fijados de la licencia y de las cabeceras".to_owned()
        }),
        ("archivo-por-carpeta", |folder| {
            fs::remove_dir_all(folder).unwrap();
            fs::write(folder, b"no soy una carpeta").unwrap();
            "no es una carpeta normal".to_owned()
        }),
    ];

    #[test]
    fn lo_instalado_que_no_cuadra_se_dice_y_se_vuelve_a_compilar() {
        for (label, damage) in DAMAGES {
            let (_folder, root, recipe) = installed_root(&format!("roto-{label}"));
            let folder = root.join("prueba-1.2.3");

            let expected = damage(&folder);

            // La comprobación lo dice...
            let State::Broken(problems) = state(&folder, &recipe) else {
                panic!("{label}: no se notó");
            };
            assert!(
                problems.iter().any(|problem| problem.contains(&expected)),
                "{label}: {problems:?}"
            );
            // ... `--check` falla con ello y dice qué ejecutar...
            let error = check(&root, &recipe).unwrap_err();
            assert!(error.contains(&expected), "{label}: {error}");
            assert!(
                error.contains("Ejecuta `cargo xtask build-ghostty`"),
                "{error}"
            );
            // ... y el comando la vuelve a compilar y la deja bien.
            let mut tools = FakeTools::good();
            build(&root, &recipe, &mut tools).unwrap();
            assert_eq!(tools.calls, ALL_CALLS, "{label}");
            assert_eq!(tree(&root), INSTALLED, "{label}");
            assert_eq!(state(&folder, &recipe), State::Ready, "{label}");
        }
    }

    #[test]
    fn un_enlace_en_lo_instalado_no_pasa_por_bueno() {
        let (temp, root, recipe) = installed_root("enlace");
        let folder = root.join("prueba-1.2.3");
        let aside = temp.path().join("aparte");
        fs::rename(folder.join("include"), &aside).unwrap();
        link_folder(&aside, &folder.join("include"));
        // Por el enlace se lee lo mismo de antes.
        assert_eq!(
            fs::read(folder.join("include/prueba/vt.h")).unwrap(),
            HEADER
        );

        let State::Broken(problems) = state(&folder, &recipe) else {
            panic!("no se notó");
        };
        assert!(
            problems.contains(&"sobra `include`, que es un enlace".to_owned()),
            "{problems:?}"
        );

        // Y se sustituye sin tocar lo enlazado.
        let kept = tree(&aside);
        build(&root, &recipe, &mut FakeTools::good()).unwrap();
        assert_eq!(tree(&root), INSTALLED);
        assert_eq!(tree(&aside), kept);
    }

    #[test]
    fn check_falla_si_falta_y_dice_que_ejecutar() {
        let (_folder, root) = empty_root("check-falta");

        let error = check(&root, &sample()).unwrap_err();

        assert!(error.contains("falta prueba 1.2.3 compilada"), "{error}");
        assert!(
            error.contains("Ejecuta `cargo xtask build-ghostty`"),
            "{error}"
        );
        assert!(error.contains("red"), "{error}");
        assert!(!root.exists());
    }

    #[test]
    fn check_pasa_con_todo_en_su_sitio_y_no_toca_nada() {
        let (_folder, root, recipe) = installed_root("check-bien");

        assert_eq!(check(&root, &recipe), Ok(()));

        assert_eq!(tree(&root), INSTALLED);
    }

    // ---------------------------------------------------------------
    // El comando
    // ---------------------------------------------------------------

    fn arguments(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn el_comando_solo_admite_check() {
        assert_eq!(check_only(&[]), Ok(false));
        assert_eq!(check_only(&arguments(&["--check"])), Ok(true));
        for args in [
            &["--otra-cosa"][..],
            &["check"],
            &["--Check"],
            &["--check", "--check"],
            &[""],
        ] {
            assert_eq!(check_only(&arguments(args)), Err(USAGE.to_owned()));
            // En cualquier sistema, sin mirar ni bajar nada.
            for (os, arch) in [("linux", "x86_64"), ("windows", "x86_64")] {
                let mut tools = Forbidden::default();
                assert_eq!(
                    run_on(
                        os,
                        arch,
                        &arguments(args),
                        Path::new("no-existe"),
                        &mut tools
                    ),
                    Err(USAGE.to_owned())
                );
                assert!(tools.calls.is_empty());
            }
        }
    }

    #[test]
    fn solo_se_compila_en_linux_x86_64_y_en_macos_aarch64() {
        assert!(system_for("linux", "x86_64").is_some());
        assert!(system_for("macos", "aarch64").is_some());
        for (os, arch) in [
            ("windows", "x86_64"),
            ("windows", "aarch64"),
            ("linux", "aarch64"),
            ("macos", "x86_64"),
            ("freebsd", "x86_64"),
            ("Linux", "x86_64"),
            ("", ""),
        ] {
            assert!(system_for(os, arch).is_none(), "{os} {arch}");
        }
    }

    #[test]
    fn fuera_de_linux_x86_64_y_macos_aarch64_el_comando_no_mira_ni_baja_ni_ejecuta_nada() {
        for (os, arch) in [
            ("windows", "x86_64"),
            ("windows", "aarch64"),
            ("linux", "aarch64"),
            ("macos", "x86_64"),
            ("freebsd", "x86_64"),
        ] {
            for args in [&[][..], &["--check"]] {
                let folder = TempFolder::new(&format!("build-ghostty-comando-{os}-{arch}"));
                let mut tools = Forbidden::default();

                let result = run_on(os, arch, &arguments(args), folder.path(), &mut tools);

                // Acaba bien, sin llamar a nada y sin crear ni `target`.
                assert_eq!(result, Ok(()), "{os} {arch} {args:?}");
                assert!(tools.calls.is_empty(), "{os} {arch}: {:?}", tools.calls);
                assert!(tree(folder.path()).is_empty(), "{os} {arch} {args:?}");
            }
        }
    }

    #[test]
    fn en_linux_y_macos_el_comando_con_check_solo_mira_y_dice_que_ejecutar() {
        for (os, arch) in [("linux", "x86_64"), ("macos", "aarch64")] {
            let folder = TempFolder::new(&format!("build-ghostty-comando-check-{os}"));
            let mut tools = FakeTools::good();

            let error = run_on(
                os,
                arch,
                &arguments(&["--check"]),
                folder.path(),
                &mut tools,
            )
            .unwrap_err();

            // La busca en `target/native` de la raíz, con la receta de verdad.
            let expected = native::directory(folder.path()).join("ghostty-vt-1.0.2");
            assert!(
                error.contains(&format!(
                    "falta libghostty-vt 1.0.2 compilada: no existe {}",
                    expected.display()
                )),
                "{error}"
            );
            assert!(
                error.contains("Ejecuta `cargo xtask build-ghostty`"),
                "{error}"
            );
            assert!(tools.calls.is_empty());
            assert!(tree(folder.path()).is_empty());
        }
    }

    #[test]
    fn el_comando_mira_la_receta_de_verdad_en_el_sistema_en_el_que_corre() {
        // Lo que hace `run`, con herramientas a las que no se debe llamar.
        let folder = TempFolder::new("build-ghostty-comando-de-verdad");
        let mut tools = Forbidden::default();

        let result = run_with(&arguments(&["--check"]), folder.path(), &mut tools);

        assert!(tools.calls.is_empty(), "{:?}", tools.calls);
        if system_for(env::consts::OS, env::consts::ARCH).is_some() {
            let error = result.unwrap_err();
            assert!(
                error.contains("falta libghostty-vt 1.0.2 compilada"),
                "{error}"
            );
        } else {
            assert_eq!(result, Ok(()));
        }
        assert!(tree(folder.path()).is_empty());
    }

    // ---------------------------------------------------------------
    // Lo que se fija
    // ---------------------------------------------------------------

    fn is_hex(text: &str, length: usize) -> bool {
        text.len() == length
            && text
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    }

    #[test]
    fn se_fija_zig_0_17_0_para_linux_x86_64_y_macos_aarch64() {
        let found: Vec<(&str, &str, &str, &str)> = systems()
            .iter()
            .map(|system| (system.os, system.arch, system.target, system.zig.folder))
            .collect();
        assert_eq!(
            found,
            [
                (
                    "linux",
                    "x86_64",
                    "x86_64-linux-gnu",
                    "zig-x86_64-linux-0.17.0"
                ),
                (
                    "macos",
                    "aarch64",
                    "aarch64-macos",
                    "zig-aarch64-macos-0.17.0"
                ),
            ]
        );
        assert_eq!(ZIG_VERSION, "0.17.0");
        for system in systems() {
            let zig = &system.zig;
            // De ziglang.org, por HTTPS, de la carpeta de la versión, y es el
            // archivo que dice el nombre.
            assert_eq!(allowed_url_in(zig.url, &ZIG_HOSTS), Ok(()), "{}", zig.url);
            assert_eq!(
                zig.url,
                format!(
                    "https://ziglang.org/download/{ZIG_VERSION}/{}",
                    zig.file_name
                )
            );
            // El nombre lleva el sistema y la versión, y la carpeta de
            // dentro se llama como el archivo sin `.tar.xz`.
            assert_eq!(
                zig.file_name,
                format!("zig-{}-{}-{ZIG_VERSION}.tar.xz", system.arch, system.os)
            );
            assert_eq!(Some(zig.folder), zig.file_name.strip_suffix(".tar.xz"));
            // SHA-256 de 64 cifras hexadecimales, y un tamaño de decenas de
            // MB.
            assert!(is_hex(zig.sha256, 64), "{}", zig.sha256);
            assert!((40_000_000..80_000_000).contains(&zig.size), "{}", zig.size);
        }
        // Cada uno con lo suyo.
        let [linux, macos] = systems();
        assert_ne!(linux.zig.sha256, macos.zig.sha256);
        assert_ne!(linux.zig.size, macos.zig.size);
    }

    #[test]
    fn se_fijan_las_cinco_dependencias_de_ese_commit() {
        let names: Vec<_> = dependencies().iter().map(Dependency::file_name).collect();
        let packages: Vec<_> = names.iter().map(|name| name.split('-').next()).collect();
        // `aro`, antes que quien la pide.
        let expected = ["aro", "translate_c", "uucode", "highway", "wuffs"];
        assert_eq!(packages, expected.map(Some));
        for dependency in dependencies() {
            let url = dependency.url;
            assert_eq!(allowed_url_in(url, &DEPENDENCY_HOSTS), Ok(()), "{url}");
            // El nombre lleva el commit de cada una.
            let name = dependency.file_name().strip_suffix(".tar.gz").unwrap();
            assert!(is_hex(name.rsplit('-').next().unwrap(), 40), "{name}");
            assert!(is_hex(dependency.sha256, 64), "{url}");
            assert!((100_000..5_000_000).contains(&dependency.size), "{url}");
            assert!(!dependency.hash.contains(char::is_whitespace), "{url}");
        }
    }

    #[test]
    fn el_codigo_se_trae_de_github_en_el_commit_de_la_etiqueta() {
        assert_eq!(allowed_url_in(SOURCE_URL, &SOURCE_HOSTS), Ok(()));
        assert_eq!(SOURCE_URL, "https://github.com/ghostty-org/ghostty.git");
        assert!(is_hex(SOURCE_COMMIT, 40), "{SOURCE_COMMIT}");
        assert!(is_commit(SOURCE_COMMIT));
        // La etiqueta es la de la versión que fija `native.rs`.
        let windows = native::libghostty_vt();
        assert_eq!(SOURCE_TAG, format!("vt-{}", windows.version));
        // Los tres hosts son distintos de los de `fetch-native`.
        for host in ZIG_HOSTS
            .iter()
            .chain(&SOURCE_HOSTS)
            .chain(&DEPENDENCY_HOSTS)
        {
            assert!(!crate::native_tools::HOSTS.contains(host), "{host}");
        }
    }

    #[test]
    fn la_receta_toma_de_native_la_version_la_carpeta_la_licencia_y_las_cabeceras() {
        let windows = native::libghostty_vt();
        for system in systems() {
            let recipe = recipe(&system);
            assert_eq!(recipe.name, "libghostty-vt");
            assert_eq!(recipe.version, "1.0.2");
            assert_eq!(
                (recipe.version, recipe.folder),
                (windows.version, windows.folder)
            );
            assert_eq!(recipe.target, system.target);
            assert_eq!(recipe.headers, "include/ghostty");
            // La licencia, del código, y las 36 cabeceras, de lo compilado,
            // con los SHA-256 de la DLL de Windows.
            assert_eq!(recipe.pinned.len(), 37);
            assert_eq!(recipe.pinned[0].to, "LICENSE");
            assert_eq!(recipe.pinned[0].origin, Origin::Source);
            for file in &recipe.pinned[1..] {
                assert_eq!(file.origin, Origin::Build, "{}", file.to);
                assert!(file.to.starts_with("include/ghostty/"), "{}", file.to);
                assert!(file.to.ends_with(".h"), "{}", file.to);
            }
            for file in &recipe.pinned {
                let pinned = windows
                    .files
                    .iter()
                    .find(|found| found.to == file.to)
                    .unwrap();
                assert_eq!(file.sha256, pinned.sha256, "{}", file.to);
            }
            // De la DLL no se toman ni la DLL ni su biblioteca de
            // importación.
            assert!(
                recipe
                    .pinned
                    .iter()
                    .all(|file| !file.to.starts_with("bin/"))
            );
            assert!(
                recipe
                    .pinned
                    .iter()
                    .all(|file| file.to != "lib/ghostty-vt.lib")
            );
        }
    }

    #[test]
    fn las_opciones_de_zig_build_son_las_de_la_receta() {
        let [linux, macos] = systems();
        assert_eq!(
            build_arguments(&recipe(&linux)),
            [
                "-Demit-lib-vt=true",
                "-Dtarget=x86_64-linux-gnu",
                "-Doptimize=ReleaseFast",
                "-Dlib-version-string=1.0.2",
            ]
        );
        assert_eq!(
            build_arguments(&recipe(&macos))[1],
            "-Dtarget=aarch64-macos"
        );
        // Nada que compile para la CPU del runner ni que cambie dónde
        // instala: el prefijo lo pone quien compila.
        for argument in build_arguments(&recipe(&linux)) {
            assert!(!argument.contains("native"), "{argument}");
            assert!(!argument.starts_with("-Dcpu"), "{argument}");
            assert!(!argument.starts_with("--prefix"), "{argument}");
        }
    }

    #[test]
    fn version_txt_de_la_receta_de_verdad_no_lleva_rutas() {
        let recipe = recipe(&systems()[0]);
        let text = version_text(&recipe, &"0".repeat(64));
        let lines: Vec<&str> = text.lines().collect();

        assert_eq!(lines[0], "libghostty-vt 1.0.2");
        assert_eq!(lines[3], format!("commit: {SOURCE_COMMIT}"));
        assert_eq!(lines[4], "zig: 0.17.0");
        assert_eq!(lines[8], "sha256 de cada archivo:", "{text}");
        assert_eq!(lines[9], format!("{}  lib/libghostty-vt.a", "0".repeat(64)));
        assert_eq!(lines.len(), 9 + 1 + 37);
        assert!(!text.contains('\\'));
        assert!(!text.contains("target/native"));
        assert!(!text.contains("--prefix"));
        assert_eq!(recorded_library_hash(&text, &recipe), Ok("0".repeat(64)));
    }
}
