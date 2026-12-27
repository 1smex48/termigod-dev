//! Script de build de `tg-vt-ghostty`: enlaza libghostty-vt 1.0.2 y le dice
//! al crate si la enlazó.
//!
//! Hay biblioteca para tres sistemas, y se enlaza de dos formas (nota 0004,
//! «Decisiones (2026-12-17)», punto 7, y «Decisiones (2026-12-20), paquete
//! P9, segunda parte B»):
//!
//! - **Windows x64**: la DLL oficial, que deja `cargo xtask fetch-native`. Se
//!   enlaza con su biblioteca de importación, `lib/ghostty-vt.lib`, y la DLL
//!   se copia junto a los ejecutables (ver más abajo).
//! - **Linux x86_64, con glibc, y macOS arm64**: la biblioteca estática
//!   `lib/libghostty-vt.a`, que compila `cargo xtask build-ghostty` con Zig
//!   0.17.0 (`x86_64-linux-gnu` y `aarch64-macos`). Queda dentro del
//!   ejecutable, así que no hay nada que copiar. No hace falta ninguna
//!   biblioteca del sistema más de las que ya enlaza la de Rust: el archivo
//!   lleva dentro el runtime de Zig (`bundle_compiler_rt` y
//!   `bundle_ubsan_rt`), simdutf y Highway, y las partes en C++ se compilan
//!   sin libc++ (`SIMDUTF_NO_LIBCXX` y `HWY_NO_LIBCXX`), según el `build.zig`
//!   de la etiqueta `vt-1.0.2` (`src/build/GhosttyLibVt.zig` y
//!   `src/build/GhosttyZig.zig`). Paneflow enlaza así esta misma biblioteca en
//!   los dos sistemas, con `system_libraries = []`
//!   (`native/libghostty/manifest.toml`).
//!
//! En esos tres pone `cfg(libghostty_vt)`, que es la condición de todo el
//! código y de todos los tests del crate. En los demás sistemas no enlaza
//! nada, no la pone y el crate se compila vacío. La lista de sistemas está
//! solo aquí, en [`link_kind`]; un test de `src/lib.rs` la repite.
//!
//! La biblioteca está en `target/native/ghostty-vt-1.0.2/`, en la carpeta
//! `target` de la raíz del repositorio, aunque `CARGO_TARGET_DIR` mande la
//! compilación a otro sitio. Por eso se busca con una ruta fija desde la
//! carpeta del crate, que vive en `crates/core/tg-vt-ghostty`. Este script no
//! descarga ni compila nada: si falta la biblioteca, falla y dice qué comando
//! la trae.
//!
//! En Windows, la DLL se copia a la carpeta del perfil (`target/debug`, donde
//! van los binarios) y a su `deps/`, que se sacan de `OUT_DIR`. Windows busca
//! la DLL en la carpeta del ejecutable y después en el `PATH`. Con cargo
//! 1.100 los ejecutables de los tests ya no van en `deps/` sino cada uno en
//! su carpeta dentro de `build/`; `cargo test` y `cargo nextest` ponen la
//! carpeta del perfil en el `PATH` (medido el 2026-12-20), y nextest también
//! `deps/`. Solo se copia si falta o si es distinta: un test en marcha tiene
//! la DLL abierta y Windows no deja sobrescribirla. Cargo vuelve a lanzar el
//! script si una de las dos copias se borra o cambia, y el script la repone.
//! Cada copia lleva la fecha de la DLL original, anterior a la vuelta del
//! script: con la fecha de la escritura, cargo creería que cambió durante la
//! vuelta y lanzaría el script otra vez en la compilación siguiente.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// La carpeta de la biblioteca, contada desde la del crate.
const NATIVE_DIR: [&str; 5] = ["..", "..", "..", "target", "native"];
/// La carpeta de la versión fijada dentro de `target/native`.
const VERSION_DIR: &str = "ghostty-vt-1.0.2";
/// El nombre con el que se enlaza: en Windows, `lib/ghostty-vt.lib`, la
/// biblioteca de importación de `bin/ghostty-vt.dll`; en Linux y macOS,
/// `lib/libghostty-vt.a`.
const LINK_NAME: &str = "ghostty-vt";
const DLL_NAME: &str = "ghostty-vt.dll";

/// Cómo se enlaza la biblioteca en un sistema.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LinkKind {
    /// La DLL oficial de Windows x64.
    Dll,
    /// La biblioteca estática que compila `cargo xtask build-ghostty`.
    Static,
}

/// Cómo se enlaza la biblioteca en el sistema de destino, según
/// `CARGO_CFG_TARGET_OS`, `CARGO_CFG_TARGET_ARCH` y `CARGO_CFG_TARGET_ENV`;
/// `None` si en él no hay biblioteca. La de Linux se compila para glibc
/// (`x86_64-linux-gnu`): con musl no se enlaza.
fn link_kind(os: &str, arch: &str, target_env: &str) -> Option<LinkKind> {
    match (os, arch, target_env) {
        ("windows", "x86_64", _) => Some(LinkKind::Dll),
        ("linux", "x86_64", "gnu") | ("macos", "aarch64", _) => Some(LinkKind::Static),
        _ => None,
    }
}

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rustc-check-cfg=cfg(libghostty_vt)");
    let os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let Some(kind) = link_kind(&os, &arch, &target_env) else {
        return;
    };
    let linked = native_root().and_then(|root| match kind {
        LinkKind::Dll => link_dll(&root),
        LinkKind::Static => link_static(&root),
    });
    match linked {
        Ok(()) => println!("cargo::rustc-cfg=libghostty_vt"),
        Err(message) => println!("cargo::error={message}"),
    }
}

/// `target/native/ghostty-vt-1.0.2/`, contado desde la carpeta del crate.
fn native_root() -> Result<PathBuf, String> {
    let mut root = env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .ok_or("cargo no ha puesto CARGO_MANIFEST_DIR")?;
    for part in NATIVE_DIR {
        root.push(part);
    }
    root.push(VERSION_DIR);
    Ok(root)
}

/// Linux x86_64 y macOS arm64: la biblioteca estática.
fn link_static(root: &Path) -> Result<(), String> {
    let lib_dir = root.join("lib");
    let archive = lib_dir.join(format!("lib{LINK_NAME}.a"));
    println!("cargo::rerun-if-changed={}", archive.display());
    if !archive.is_file() {
        return Err(format!(
            "falta libghostty-vt 1.0.2 compilada en target/native/{VERSION_DIR}/ (se buscó {}). \
             Compílala con `cargo xtask build-ghostty` y vuelve a compilar. Ese comando baja \
             Zig 0.17.0 y el código de Ghostty en la etiqueta vt-1.0.2 y los ejecuta para \
             compilarla",
            archive.display()
        ));
    }
    println!("cargo::rustc-link-search=native={}", lib_dir.display());
    println!("cargo::rustc-link-lib=static={LINK_NAME}");
    Ok(())
}

/// Windows x64: la DLL oficial, que además se copia junto a los ejecutables.
fn link_dll(root: &Path) -> Result<(), String> {
    let lib_dir = root.join("lib");
    let import_lib = lib_dir.join(format!("{LINK_NAME}.lib"));
    let dll = root.join("bin").join(DLL_NAME);
    println!("cargo::rerun-if-changed={}", import_lib.display());
    println!("cargo::rerun-if-changed={}", dll.display());
    if !import_lib.is_file() || !dll.is_file() {
        return Err(format!(
            "falta libghostty-vt 1.0.2 en target/native/{VERSION_DIR}/ (se buscó {} y {}). \
             Bájala con `cargo xtask fetch-native` y vuelve a compilar",
            import_lib.display(),
            dll.display()
        ));
    }
    println!("cargo::rustc-link-search=native={}", lib_dir.display());
    println!("cargo::rustc-link-lib=dylib={LINK_NAME}");

    let out_dir = env::var_os("OUT_DIR")
        .map(PathBuf::from)
        .ok_or("cargo no ha puesto OUT_DIR")?;
    // OUT_DIR es `<perfil>/build/tg-vt-ghostty/<hash>/out` con la
    // organización de carpetas de cargo 1.100, y
    // `<perfil>/build/tg-vt-ghostty-<hash>/out` con la anterior: el perfil es
    // la carpeta que contiene la primera `build` que hay subiendo.
    let profile = out_dir
        .ancestors()
        .find(|folder| folder.file_name().is_some_and(|name| name == "build"))
        .and_then(Path::parent)
        .ok_or_else(|| format!("OUT_DIR no tiene la forma esperada: {}", out_dir.display()))?;
    let bytes =
        fs::read(&dll).map_err(|error| format!("no se pudo leer {}: {error}", dll.display()))?;
    let modified = fs::metadata(&dll)
        .and_then(|metadata| metadata.modified())
        .map_err(|error| format!("no se pudo leer la fecha de {}: {error}", dll.display()))?;
    for folder in [profile.to_path_buf(), profile.join("deps")] {
        let copy = copy_if_different(&bytes, modified, &folder)?;
        println!("cargo::rerun-if-changed={}", copy.display());
    }
    Ok(())
}

/// Deja la DLL en `folder` si no está o si es distinta, con la fecha
/// `modified`, y devuelve la ruta de la copia.
fn copy_if_different(bytes: &[u8], modified: SystemTime, folder: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(folder)
        .map_err(|error| format!("no se pudo crear {}: {error}", folder.display()))?;
    let target = folder.join(DLL_NAME);
    if fs::read(&target).is_ok_and(|current| current == bytes) {
        return Ok(target);
    }
    fs::write(&target, bytes).map_err(|error| {
        format!(
            "no se pudo copiar la DLL a {} ({error}). Si un test o un programa la tiene \
             abierta, ciérralo y vuelve a compilar",
            target.display()
        )
    })?;
    fs::File::options()
        .write(true)
        .open(&target)
        .and_then(|file| file.set_modified(modified))
        .map_err(|error| format!("no se pudo poner la fecha a {}: {error}", target.display()))?;
    Ok(target)
}
