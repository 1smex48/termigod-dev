//! Script de build de `termigod`: su versión, sus letras junto al ejecutable y, en Windows, su
//! icono, la pila del hilo principal, dónde busca sus bibliotecas y el par de ConPTY.
//!
//! **La versión.** La del paquete no cambia entre una compilación y otra, y el instalador
//! necesita que cada una lleve la suya. Se da en `TERMIGOD_VERSION` (`src/version.rs`), y
//! cargo vuelve a compilar si cambia.
//!
//! **Las letras.** Las de `crates/ui/tg-ui/assets/fonts/`, con sus licencias, se copian a la
//! subcarpeta `fonts` de la del ejecutable, que es donde las busca el programa (`src/files.rs`).
//!
//! **El icono.** El de `assets/termigod.ico`, que dibuja `cargo xtask icon`, va dentro del
//! ejecutable: es el del archivo, el de la ventana y el de los avisos del sistema. El enlazador lo
//! coge de un `.res`, que se hace aquí (`src/icon.rs`). Los otros sistemas no lo cogen del
//! ejecutable.
//!
//! **La pila.** GPUI necesita más del megabyte que Windows le da por defecto al hilo
//! principal (nota 0002). La opción va solo para el binario; `.cargo/config.toml` no
//! puede llevarla.
//!
//! **Las bibliotecas enlazadas.** `ghostty-vt.dll` la carga Windows al arrancar, y si no
//! estuviera junto al ejecutable la buscaría en la carpeta actual y en el `PATH`, donde puede
//! haber una de otro. Con `/DEPENDENTLOADFLAG:0xA00` solo mira en la carpeta del ejecutable
//! (0x200) y en la del sistema (0x800).
//!
//! **Lo de Visual C++.** Rust usa `VCRUNTIME140.dll`, que no viene con Windows: en uno recién
//! instalado el programa no arrancaría. Se le pide al enlazador que la meta dentro. El resto de
//! la biblioteca de C, que sí viene con Windows 10 y 11, se queda fuera, y así la corrige
//! Windows Update. Es lo mismo que hace Microsoft con los dos archivos del par.
//!
//! **El par.** `conpty.dll` y `OpenConsole.exe` se copian de `target/native/`, donde los
//! deja `cargo xtask fetch-native`, a la subcarpeta `conpty` de la del ejecutable, que es
//! donde los busca el programa (`src/files.rs`). Este script no descarga nada: si faltan,
//! falla y dice qué comando los trae. La otra biblioteca nativa, la del núcleo de
//! terminal, la copia el script de `tg-vt-ghostty`.
//!
//! Como allí, de las letras y del par solo se copia lo que falta o es distinto, porque
//! Windows no deja escribir encima de un programa en marcha, y cada copia lleva la fecha del
//! original: con la de ahora, cargo creería que ha cambiado durante la vuelta y lanzaría el
//! script otra vez.

use std::env;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

#[path = "src/icon.rs"]
mod icon;
#[path = "src/version.rs"]
mod version;

/// El icono, en la carpeta del crate.
const ICON: &str = "assets/termigod.ico";

/// La carpeta del par, contada desde la del crate.
const PAIR: &str = "../../../target/native/conpty-1.25.261109001";
const FILES: [&str; 2] = ["conpty.dll", "OpenConsole.exe"];

/// La carpeta de las letras, y el archivo de dentro que dice cuáles son: una por línea, detrás de
/// su hash y dos espacios.
const FONTS: &str = "../../ui/tg-ui/assets/fonts";
const FONTS_LIST: &str = "SHA256SUMS";

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=src/icon.rs");
    println!("cargo::rerun-if-changed=src/version.rs");
    println!("cargo::rerun-if-env-changed={}", version::VARIABLE);
    match version::choose(env::var_os(version::VARIABLE), env!("CARGO_PKG_VERSION")) {
        Ok(chosen) => println!("cargo::rustc-env={}={chosen}", version::VARIABLE),
        Err(message) => println!("cargo::error={message}"),
    }
    if let Err(message) = copy_fonts() {
        println!("cargo::error={message}");
    }
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo::rustc-link-arg-bins=/STACK:8000000");
        println!("cargo::rustc-link-arg-bins=/DEPENDENTLOADFLAG:0xA00");
        for library in ["msvcrt.lib", "vcruntime.lib", "libucrt.lib"] {
            println!("cargo::rustc-link-arg-bins=/NODEFAULTLIB:{library}");
        }
        for library in ["libcmt.lib", "libvcruntime.lib", "ucrt.lib"] {
            println!("cargo::rustc-link-arg-bins=/DEFAULTLIB:{library}");
        }
        match icon_resource() {
            Ok(file) => println!("cargo::rustc-link-arg-bins={}", file.display()),
            Err(message) => println!("cargo::error={message}"),
        }
    }
    if let Err(message) = copy_pair() {
        println!("cargo::error={message}");
    }
}

/// Hace el `.res` del icono en la carpeta de este script, y dice dónde está.
fn icon_resource() -> Result<PathBuf, String> {
    let from = variable("CARGO_MANIFEST_DIR")?.join(ICON);
    println!("cargo::rerun-if-changed={}", from.display());
    let ico =
        fs::read(&from).map_err(|error| format!("no se pudo leer {}: {error}", from.display()))?;
    let resource = icon::resource(&ico).map_err(|error| format!("{}: {error}", from.display()))?;
    let to = variable("OUT_DIR")?.join("termigod.res");
    fs::write(&to, resource)
        .map_err(|error| format!("no se pudo escribir {}: {error}", to.display()))?;
    Ok(to)
}

fn copy_fonts() -> Result<(), String> {
    let list = variable("CARGO_MANIFEST_DIR")?.join(FONTS).join(FONTS_LIST);
    println!("cargo::rerun-if-changed={}", list.display());
    let list = fs::read_to_string(&list)
        .map_err(|error| format!("no se pudo leer {}: {error}", list.display()))?;
    let names = list.lines().filter_map(|line| line.split_once("  "));
    copy_all(FONTS, "fonts", names.map(|(_, name)| name), "")
}

fn copy_pair() -> Result<(), String> {
    let missing =
        ". Es el par de ConPTY: bájalo con `cargo xtask fetch-native` y vuelve a compilar";
    copy_all(PAIR, "conpty", FILES, missing)
}

/// Copia los archivos `names` de `from`, contada desde la carpeta del crate, a la subcarpeta `to`
/// de la del ejecutable. Si uno no se puede leer, el error acaba con `advice`.
fn copy_all<'a>(
    from: &str,
    to: &str,
    names: impl IntoIterator<Item = &'a str>,
    advice: &str,
) -> Result<(), String> {
    let from = variable("CARGO_MANIFEST_DIR")?.join(from);
    let to = profile_folder(&variable("OUT_DIR")?)?.join(to);
    for name in names {
        let (original, copy) = (from.join(name), to.join(name));
        println!("cargo::rerun-if-changed={}", original.display());
        println!("cargo::rerun-if-changed={}", copy.display());
        let bytes = fs::read(&original)
            .map_err(|error| format!("no se pudo leer {}: {error}{advice}", original.display()))?;
        copy_if_different(&bytes, &original, &copy)?;
    }
    Ok(())
}

fn variable(name: &str) -> Result<PathBuf, String> {
    env::var_os(name)
        .map(PathBuf::from)
        .ok_or_else(|| format!("cargo no ha puesto {name}"))
}

/// La carpeta en la que cargo deja el ejecutable, como `target/debug`: la que contiene la
/// primera `build` que hay subiendo desde `OUT_DIR`.
fn profile_folder(out_dir: &Path) -> Result<&Path, String> {
    out_dir
        .ancestors()
        .find(|folder| folder.file_name().is_some_and(|name| name == "build"))
        .and_then(Path::parent)
        .ok_or_else(|| format!("OUT_DIR no tiene la forma esperada: {}", out_dir.display()))
}

/// Deja en `copy` lo que hay en `original`, que son `bytes`, y su fecha.
fn copy_if_different(bytes: &[u8], original: &Path, copy: &Path) -> Result<(), String> {
    if fs::read(copy).is_ok_and(|current| current == bytes) {
        return Ok(());
    }
    let folder = copy.parent().unwrap_or(copy);
    let written = fs::create_dir_all(folder).and_then(|()| {
        fs::write(copy, bytes)?;
        let modified = fs::metadata(original)?.modified()?;
        File::options()
            .write(true)
            .open(copy)?
            .set_modified(modified)
    });
    written.map_err(|error| {
        format!(
            "no se pudo copiar {} ({error}). Si Termigod está abierto, ciérralo y vuelve a \
             compilar",
            copy.display()
        )
    })
}
