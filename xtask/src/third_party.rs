//! `cargo xtask third-party`: escribe el archivo con las licencias de lo que la app lleva
//! dentro, que tiene que ir con cada copia que se reparta.
//!
//! **Qué entra.** Los paquetes de fuera del repositorio que cargo compila para `tg-app` en
//! la plataforma que se pide, según `cargo tree`, por dependencias normales: ni los de los
//! tests ni los de los scripts de build. `cargo metadata` no vale para esto, porque junta
//! lo que activan todos los crates del repositorio (medido el 2026-12-25: 101 paquetes de
//! más en 366). Entran también las macros y lo que solo usan ellas, que no acaban en el
//! programa: sobran, pero no hacen daño. De fuera de cargo, la biblioteca estándar de Rust,
//! libghostty-vt, las dos familias de letra y, en Windows, el par de ConPTY y lo que pone el
//! instalador.
//!
//! **De dónde salen los textos.** De los archivos que trae cada paquete, en la copia que
//! cargo ha compilado: los que se llaman como una licencia o un aviso, también en sus
//! subcarpetas, porque ahí van las de lo que un paquete lleva de otros. Los textos iguales
//! salen una vez, con la lista de quienes los traen. Unos pocos paquetes no traen ninguno en
//! su carpeta: si su licencia es la MIT o la Apache-2.0, o deja elegir una de las dos, se pone
//! el texto de siempre, con los autores que declara el paquete. Con cualquier otra, falla: hay
//! que mirarlo a mano. No se ve un aviso que solo esté dentro de un archivo de código, ni uno
//! con otro nombre.
//!
//! Los de la biblioteca estándar, que va dentro del programa y `cargo tree` no nombra, están en
//! el toolchain: el documento que hace el proyecto Rust con lo que lleva dentro, también para
//! otros sistemas, y las licencias que nombra.
//!
//! **Lo que falta.** libghostty-vt, `OpenConsole.exe` y los programas de Velopack llevan
//! dentro código de otros, y esos avisos no vienen con ellos (para el primero,
//! `crates/core/tg-vt-ghostty/AVISOS-DE-LICENCIA.md`). El comando lo dice cada vez, y `dist`
//! no hace sin ellos un paquete que se pueda repartir.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

use crate::{installer, metadata, native};

const USAGE: &str = "uso: cargo xtask third-party PLATAFORMA ARCHIVO, con la plataforma como la \
                     llama Rust: x86_64-pc-windows-msvc";
/// El crate del programa.
const APP: &str = "tg-app";
/// Por dónde empieza el nombre de un archivo de licencia, en mayúsculas.
const FILES: [&str; 6] = [
    "LICENSE",
    "LICENCE",
    "COPYING",
    "COPYRIGHT",
    "NOTICE",
    "UNLICENSE",
];
/// Las letras que van con la app: cómo se llaman, con su versión, su carpeta dentro de [`FONTS`]
/// y de dónde salen.
const FAMILIES: [(&str, &str, &str); 2] = [
    (
        "IBM Plex Sans 3.006",
        "ibm-plex-sans",
        "https://github.com/IBM/plex",
    ),
    ("Lilex 2.630", "lilex", "https://github.com/mishamyrt/Lilex"),
];
/// Dónde están, cada una con su `OFL.txt`.
const FONTS: &str = "crates/ui/tg-ui/assets/fonts";
/// Las carpetas de un paquete, en su raíz, que cargo no compila para quien lo usa.
const NOT_COMPILED: [&str; 3] = ["tests", "examples", "benches"];
/// Cómo acaban los archivos que se llaman como una licencia y no lo son, como `copying.rs`.
const NOT_TEXTS: [&str; 2] = ["rs", "svg"];
const RULE: &str =
    "--------------------------------------------------------------------------------";
/// El texto de la licencia MIT, sin su línea de derechos.
const MIT: &str = "\
Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the \"Software\"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
";

/// El de la licencia Apache-2.0, que no lleva el nombre de nadie.
const APACHE: &str = include_str!("apache-2.0.txt");

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    version: String,
    /// `None` si es de este repositorio.
    source: Option<String>,
    license: Option<String>,
    license_file: Option<PathBuf>,
    authors: Vec<String>,
    repository: Option<String>,
    manifest_path: PathBuf,
}

/// Algo que va dentro de la app, con sus textos.
struct Component {
    /// Nombre y versión.
    name: String,
    license: String,
    home: String,
    texts: Vec<String>,
    /// Si lleva dentro código de otros y sus avisos no están en `texts`. Quien los añada lo
    /// quita.
    incomplete: bool,
}

/// Lo que hay que repartir con la app.
pub struct Licenses {
    /// El archivo entero.
    pub text: String,
    /// De qué faltan los avisos de lo que lleva dentro. Con algo aquí, no basta.
    pub missing: Vec<String>,
    /// Cuántos paquetes, y cuántas cosas de fuera de cargo.
    counts: [usize; 2],
}

#[cfg(test)]
impl Licenses {
    pub fn for_test(text: &str, missing: &[&str]) -> Self {
        Self {
            text: text.to_owned(),
            missing: missing.iter().map(|name| (*name).to_owned()).collect(),
            counts: [0; 2],
        }
    }
}

pub fn run(cargo: &OsStr, root: &Path, args: &[OsString]) -> Result<(), String> {
    let [target, output] = args else {
        return Err(USAGE.to_owned());
    };
    let target = target.to_str().ok_or(USAGE)?;
    let licenses = collect(cargo, root, target)?;
    let output = PathBuf::from(output);
    fs::write(&output, &licenses.text)
        .map_err(|error| format!("no se pudo escribir {}: {error}", output.display()))?;
    let [crates, others] = licenses.counts;
    println!(
        "{crates} paquetes y {others} cosas más, en {}",
        output.display()
    );
    if !licenses.missing.is_empty() {
        println!(
            "No basta para repartir la app: faltan los avisos de lo que llevan dentro {}. Ver \
             crates/core/tg-vt-ghostty/AVISOS-DE-LICENCIA.md",
            licenses.missing.join(", ")
        );
    }
    Ok(())
}

/// Las licencias de lo que lleva dentro la app compilada para `target`.
pub fn collect(cargo: &OsStr, root: &Path, target: &str) -> Result<Licenses, String> {
    let mut components = components(cargo, &root.join("Cargo.toml"), target)?;
    let crates = components.len();
    components.extend(other_components(root, target)?);
    let incomplete = components.iter().filter(|component| component.incomplete);
    Ok(Licenses {
        text: report(&components),
        missing: incomplete.map(|component| component.name.clone()).collect(),
        counts: [crates, components.len() - crates],
    })
}

/// Los paquetes de fuera que se compilan para el programa, por orden de nombre.
fn components(cargo: &OsStr, manifest: &Path, target: &str) -> Result<Vec<Component>, String> {
    // De todas las plataformas: las macros se compilan para la máquina en la que se lanza
    // esto, y `cargo tree` da los paquetes que usan en ella.
    let metadata: Metadata = metadata::load_as(cargo, manifest, &["--locked"])?;
    let mut components = Vec::new();
    for (name, version) in tree(cargo, manifest, target)? {
        let package = metadata
            .packages
            .iter()
            .find(|package| package.name == name && package.version == version)
            .ok_or_else(|| format!("`cargo metadata` no describe {name} {version}"))?;
        if package.source.is_some() {
            components.push(component(package)?);
        }
    }
    Ok(components)
}

/// El nombre y la versión de cada paquete que cargo compila para el programa.
fn tree(
    cargo: &OsStr,
    manifest: &Path,
    target: &str,
) -> Result<BTreeSet<(String, String)>, String> {
    let output = Command::new(cargo)
        .args(["tree", "--locked", "--package", APP, "--edges", "normal"])
        .args(["--prefix", "none", "--format", "{p}", "--target", target])
        .arg("--manifest-path")
        .arg(manifest)
        .current_dir(manifest.parent().unwrap_or(manifest))
        .output()
        .map_err(|error| format!("no se pudo ejecutar `cargo tree`: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "`cargo tree` falló ({}):\n{}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim_end()
        ));
    }
    let mut packages = BTreeSet::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        // `nombre v1.2.3`, y a veces algo más entre paréntesis.
        let mut words = line.split_whitespace();
        let (Some(name), Some(version)) = (words.next(), words.next()) else {
            continue;
        };
        let version = version
            .strip_prefix('v')
            .ok_or_else(|| format!("no se entiende la salida de `cargo tree`: {line}"))?;
        packages.insert((name.to_owned(), version.to_owned()));
    }
    Ok(packages)
}

fn component(package: &Package) -> Result<Component, String> {
    let name = format!("{} {}", package.name, package.version);
    let license = match (&package.license, &package.license_file) {
        (Some(license), _) => license.clone(),
        (None, Some(_)) => "la de su archivo".to_owned(),
        (None, None) => return Err(format!("`{name}` no dice qué licencia tiene")),
    };
    let folder = package
        .manifest_path
        .parent()
        .ok_or("un paquete sin carpeta")?;
    let files = license_files(folder)?;
    // Los de más adentro son de lo que lleva de otros, y no dicen nada de lo suyo.
    let has_own =
        package.license_file.is_some() || files.iter().any(|file| file.parent() == Some(folder));
    let mut texts = Vec::new();
    let declared = package.license_file.iter().map(|file| folder.join(file));
    for file in files.into_iter().chain(declared) {
        let text = read(&file)?;
        if !texts.contains(&text) {
            texts.push(text);
        }
    }
    let home = package
        .repository
        .clone()
        .unwrap_or_else(|| format!("https://crates.io/crates/{}", package.name));
    if !has_own {
        let (title, text) = if allows(&license, "MIT") {
            ("MIT License\n\n", MIT)
        } else if allows(&license, "Apache-2.0") {
            ("", APACHE)
        } else {
            return Err(format!(
                "`{name}` no trae el texto de su licencia, que es «{license}». Hay que \
                 buscarlo y decidir cómo se pone"
            ));
        };
        let authors = if package.authors.is_empty() {
            format!("los autores de {}", package.name)
        } else {
            package.authors.join(", ")
        };
        texts.push(format!(
            "{title}(El paquete {name} no trae este texto. Sus autores, según él: {authors})\n\n\
             {text}"
        ));
    }
    Ok(Component {
        name,
        license,
        home,
        texts,
        incomplete: false,
    })
}

/// Si basta con cumplir `license`: es la única, o una de las que se pueden elegir.
fn allows(expression: &str, license: &str) -> bool {
    !expression.contains(" AND ")
        && expression
            .replace('/', " OR ")
            .split(" OR ")
            .any(|one| one.trim() == license)
}

/// Los archivos de licencia que hay en la carpeta de un paquete y en las de dentro, por orden.
fn license_files(package: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    let mut folders = vec![package.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let failed = |error| format!("no se pudo leer {}: {error}", folder.display());
        for entry in fs::read_dir(&folder).map_err(failed)? {
            let entry = entry.map_err(failed)?;
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_ascii_uppercase();
            let ends = |ending: &&str| path.extension().is_some_and(|found| found == *ending);
            if entry.file_type().map_err(failed)?.is_dir() {
                let skipped = NOT_COMPILED
                    .iter()
                    .any(|skipped| entry.file_name() == *skipped);
                if folder != package || !skipped {
                    folders.push(path);
                }
            } else if FILES.iter().any(|start| name.starts_with(start))
                && !NOT_TEXTS.iter().any(ends)
            {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

/// Un texto, como lo deja `clean`.
fn read(file: &Path) -> Result<String, String> {
    let bytes =
        fs::read(file).map_err(|error| format!("no se pudo leer {}: {error}", file.display()))?;
    Ok(clean(&String::from_utf8_lossy(&bytes)))
}

/// Con los finales de línea de aquí y sin blancos al final.
fn clean(text: &str) -> String {
    let mut clean = String::new();
    for line in text.trim_start_matches('\u{feff}').trim().lines() {
        clean.push_str(line.trim_end());
        clean.push('\n');
    }
    clean
}

/// La biblioteca estándar del Rust con el que se compila en `root`, que va dentro del programa.
fn standard_library(root: &Path) -> Result<Component, String> {
    let version = rustc(root, &["--version"])?;
    // `rustc 1.2.3 (commit fecha)`.
    let version = version
        .split_whitespace()
        .nth(1)
        .ok_or("`rustc --version` no dice su versión")?;
    let sysroot = rustc(root, &["--print", "sysroot"])?;
    let folder: PathBuf = [sysroot.trim_end(), "share", "doc", "rust"]
        .iter()
        .collect();
    Ok(Component {
        name: format!("Biblioteca estándar de Rust {version}"),
        license: "MIT OR Apache-2.0".to_owned(),
        home: "https://github.com/rust-lang/rust".to_owned(),
        texts: standard_library_texts(&folder)?,
        incomplete: false,
    })
}

fn rustc(root: &Path, args: &[&str]) -> Result<String, String> {
    let line = format!("rustc {}", args.join(" "));
    // En la carpeta del repositorio, que es donde rustup lee qué versión toca.
    let output = Command::new("rustc")
        .args(args)
        .current_dir(root)
        .output()
        .map_err(|error| format!("no se pudo ejecutar `{line}`: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "`{line}` falló ({}):\n{}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim_end()
        ));
    }
    String::from_utf8(output.stdout).map_err(|_| format!("`{line}` contesta algo que no es UTF-8"))
}

/// Los textos que trae el toolchain, en la carpeta `share/doc/rust`: el resumen de lo que lleva
/// la biblioteca estándar, los avisos de cada paquete y las licencias que nombra el resumen.
fn standard_library_texts(folder: &Path) -> Result<Vec<String>, String> {
    let page = folder.join("COPYRIGHT-library.html");
    let (summary, notices) =
        page_texts(&read(&page)?).map_err(|error| format!("{}: {error}", page.display()))?;
    let named = |license: &str| {
        summary
            .split(|letter: char| letter.is_whitespace() || "()/".contains(letter))
            .any(|word| word == license)
    };
    let folder = folder.join("licenses");
    let failed = |error| format!("no se pudo leer {}: {error}", folder.display());
    let mut licenses = Vec::new();
    for entry in fs::read_dir(&folder).map_err(failed)? {
        let path = entry.map_err(failed)?.path();
        if named(&path.file_stem().unwrap_or_default().to_string_lossy()) {
            licenses.push(path);
        }
    }
    licenses.sort();
    let mut texts = vec![summary];
    texts.extend(notices);
    for license in licenses {
        texts.push(read(&license)?);
    }
    Ok(texts)
}

/// El documento de Rust, que es HTML, sin sus marcas: lo que dice fuera de los avisos, y los
/// avisos, que son lo que va entre `<pre>` y `</pre>`.
fn page_texts(page: &str) -> Result<(String, Vec<String>), String> {
    let mut pieces = page.split("<pre>");
    let mut rest = pieces.next().unwrap_or_default().to_owned();
    let mut notices = Vec::new();
    for piece in pieces {
        let (notice, after) = piece
            .split_once("</pre>")
            .ok_or("tiene un aviso sin cerrar")?;
        notices.push(clean(&unescape(notice)?));
        rest.push_str(after);
    }
    if notices.is_empty() {
        return Err("no trae ningún aviso".to_owned());
    }
    let mut summary = String::new();
    for line in unescape(&without_tags(&rest))?.lines().map(str::trim) {
        if !line.is_empty() {
            summary.push_str(line);
            summary.push('\n');
        }
    }
    Ok((summary, notices))
}

fn without_tags(html: &str) -> String {
    let mut pieces = html.split('<');
    let mut text = pieces.next().unwrap_or_default().to_owned();
    for piece in pieces {
        text.push_str(piece.split_once('>').map_or("", |(_, after)| after));
    }
    text
}

/// Pone los caracteres que el documento lleva como números. Uno que no esté aquí es un error, y
/// no un trozo de licencia mal escrito.
fn unescape(html: &str) -> Result<String, String> {
    const CODES: [(&str, char); 5] = [
        ("#34;", '"'),
        ("#38;", '&'),
        ("#39;", '\''),
        ("#60;", '<'),
        ("#62;", '>'),
    ];
    let mut pieces = html.split('&');
    let mut text = pieces.next().unwrap_or_default().to_owned();
    for piece in pieces {
        let found = CODES
            .iter()
            .find_map(|(code, letter)| Some((letter, piece.strip_prefix(code)?)));
        let (letter, after) = found.ok_or_else(|| {
            let start: String = piece.chars().take(10).collect();
            format!("no se entiende «&{}»", start.escape_debug())
        })?;
        text.push(*letter);
        text.push_str(after);
    }
    Ok(text)
}

/// Lo que no son paquetes, y que `cargo tree` no nombra: la biblioteca estándar, las bibliotecas
/// nativas, las letras y lo que añade el instalador.
fn other_components(root: &Path, target: &str) -> Result<Vec<Component>, String> {
    let library = native::libghostty_vt();
    let folder = native::directory(root).join(library.folder);
    let mut components = vec![
        standard_library(root)?,
        Component {
            name: format!("{} {}", library.name, library.version),
            license: "MIT".to_owned(),
            home: "https://github.com/ghostty-org/ghostty".to_owned(),
            texts: vec![read(&folder.join("LICENSE"))?],
            incomplete: true,
        },
    ];
    for (name, folder, home) in FAMILIES {
        components.push(Component {
            name: name.to_owned(),
            license: "OFL-1.1".to_owned(),
            home: home.to_owned(),
            texts: vec![read(&root.join(FONTS).join(folder).join("OFL.txt"))?],
            incomplete: false,
        });
    }
    if target.contains("windows") {
        // Su paquete no trae el texto, solo que es MIT y de quién.
        components.push(Component {
            name: "ConPTY (conpty.dll y OpenConsole.exe)".to_owned(),
            license: "MIT".to_owned(),
            home: "https://github.com/microsoft/terminal".to_owned(),
            texts: vec![format!(
                "MIT License\n\nCopyright (c) Microsoft Corporation.\n\n{MIT}"
            )],
            incomplete: true,
        });
        // Tampoco `vpk` lo deja en lo que hace. Los nombres son los de su LICENSE, en la
        // etiqueta de esa versión.
        components.push(Component {
            name: format!(
                "Velopack {} (Update.exe y el instalador)",
                installer::VPK_VERSION
            ),
            license: "MIT".to_owned(),
            home: "https://github.com/velopack/velopack".to_owned(),
            texts: vec![format!(
                "MIT License\n\nCopyright © 2021 Caelan Sayler\nCopyright © 2024 Velopack Ltd.\n\n\
                 {MIT}"
            )],
            incomplete: true,
        });
    }
    Ok(components)
}

fn report(components: &[Component]) -> String {
    let mut text = String::from(
        "LICENCIAS DE TERCEROS\n\n\
         Termigod se distribuye con la licencia GPL-3.0-or-later. Lleva dentro el trabajo de\n\
         otros, con sus propias licencias: primero la lista, y después los textos.\n\n",
    );
    // Por el texto sin espacios: el mismo, cortado en otras columnas, es el mismo.
    let mut texts: BTreeMap<String, (&str, Vec<&str>)> = BTreeMap::new();
    for component in components {
        _ = writeln!(
            text,
            "{} | {} | {}",
            component.name, component.license, component.home
        );
        for license in &component.texts {
            let key: String = license.split_whitespace().collect();
            let (_, users) = texts.entry(key).or_insert((license, Vec::new()));
            // Un paquete puede traer el mismo texto en dos archivos.
            if users.last() != Some(&component.name.as_str()) {
                users.push(&component.name);
            }
        }
    }
    let mut texts: Vec<_> = texts.into_values().collect();
    // Los que más se repiten, delante.
    texts.sort_by(|(_, a), (_, b)| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    for (license, users) in texts {
        _ = write!(text, "\n{RULE}\n{}\n{RULE}\n\n{license}", users.join(", "));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{TempFolder, TempWorkspace, cargo};

    fn component_of(name: &str, texts: &[&str]) -> Component {
        Component {
            name: name.to_owned(),
            license: "MIT".to_owned(),
            home: format!("https://example.invalid/{name}"),
            texts: texts.iter().map(|text| (*text).to_owned()).collect(),
            incomplete: false,
        }
    }

    #[test]
    fn lo_que_va_en_binario_dice_que_le_faltan_los_avisos_de_dentro() {
        let folder = TempFolder::new("third-party-nativas");
        licenses(folder.path());
        for (target, expected) in [
            (
                "x86_64-pc-windows-msvc",
                &["libghostty-vt ", "ConPTY ", "Velopack "][..],
            ),
            ("x86_64-unknown-linux-gnu", &["libghostty-vt "]),
        ] {
            let found = other_components(folder.path(), target).unwrap();
            assert!(found.iter().all(|component| !component.texts.is_empty()));
            let (missing, complete): (Vec<_>, Vec<_>) =
                found.iter().partition(|component| component.incomplete);
            assert_eq!(missing.len(), expected.len());
            for (component, name) in missing.iter().zip(expected) {
                assert!(component.name.starts_with(name), "{}", component.name);
            }
            // La biblioteca estándar y las letras sí los traen.
            assert_eq!(complete.len(), 1 + FAMILIES.len());
        }
    }

    /// Lo que lee del repositorio `root`: las licencias de libghostty-vt y de las letras.
    fn licenses(root: &Path) {
        let library = native::directory(root).join(native::libghostty_vt().folder);
        fs::create_dir_all(&library).unwrap();
        fs::write(library.join("LICENSE"), "De Ghostty\n").unwrap();
        for (name, folder, _) in FAMILIES {
            let folder = root.join(FONTS).join(folder);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("OFL.txt"), format!("De {name}\n")).unwrap();
        }
    }

    /// Con las del repositorio: van en todos los sistemas, con la versión que llevan dentro.
    #[test]
    fn las_letras_llevan_su_licencia_y_su_version() {
        let folder = TempFolder::new("third-party-letras");
        licenses(folder.path());
        let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(FONTS);
        for (_, name, _) in FAMILIES {
            let license = Path::new(name).join("OFL.txt");
            let to = folder.path().join(FONTS).join(&license);
            fs::copy(repository.join(license), to).unwrap();
        }
        for target in ["x86_64-pc-windows-msvc", "aarch64-apple-darwin"] {
            let found = other_components(folder.path(), target).unwrap();
            let fonts: Vec<_> = found
                .iter()
                .filter(|one| one.license == "OFL-1.1")
                .collect();
            assert_eq!(fonts.len(), 2, "{target}");
            for (font, owner) in fonts.iter().zip(["IBM Corp.", "The Lilex Project Authors"]) {
                let [text] = &font.texts[..] else {
                    panic!("{} no lleva un texto", font.name);
                };
                assert!(text.starts_with("Copyright ") && text.contains(owner));
                assert!(text.contains("SIL OPEN FONT LICENSE Version 1.1"));
            }
        }
        for (name, folder, _) in FAMILIES {
            let (_, version) = name.rsplit_once(' ').unwrap();
            // Así va dentro del archivo: en UTF-16, con el byte alto delante.
            let version = format!("Version {version}");
            let version: Vec<_> = version.encode_utf16().flat_map(u16::to_be_bytes).collect();
            let files = fs::read_dir(repository.join(folder)).unwrap();
            let files = files.map(|file| file.unwrap().path());
            let fonts: Vec<_> = files
                .filter(|file| file.extension().unwrap() == "ttf")
                .collect();
            assert_eq!(fonts.len(), 4, "{folder}");
            for font in fonts {
                let bytes = fs::read(&font).unwrap();
                let mut parts = bytes.windows(version.len());
                assert!(
                    parts.any(|part| part == version),
                    "{} no es {name}",
                    font.display()
                );
            }
        }
    }

    /// Un documento como el del toolchain, con lo que hay en él.
    const PAGE: &str = "\
<!DOCTYPE html>
<html>
<head>
    <title>Copyright notices</title>
</head>
<body>

<h2 id=\"in-tree-files\">In-tree files</h2>

    <p>
    <b>File/Directory:</b> <code>library/std</code>
    </p>


    <p><b>License:</b> (BSD-2-Clause) AND Apache-2.0/MIT</p>

    <h3>uno-1.0.0</h3>
    <p><b>Authors:</b> Alguien &#60;a@example.invalid&#62;</p>
        <p><b>Notices:</b>
            <details>
                <summary><code>LICENSE</code></summary>
                <pre>
De uno, &#34;tal cual&#34;

  y con sangría: it&#39;s &#38;#34;
                </pre>
            </details>
            <details>
                <summary><code>NOTICE</code></summary>
                <pre>Otro</pre>
            </details>
</body>
</html>
";

    #[test]
    fn del_documento_de_rust_salen_el_resumen_y_cada_aviso_sin_marcas() {
        let (summary, notices) = page_texts(PAGE).unwrap();
        assert_eq!(
            summary,
            "Copyright notices\n\
             In-tree files\n\
             File/Directory: library/std\n\
             License: (BSD-2-Clause) AND Apache-2.0/MIT\n\
             uno-1.0.0\n\
             Authors: Alguien <a@example.invalid>\n\
             Notices:\n\
             LICENSE\n\
             NOTICE\n"
        );
        let first = "De uno, \"tal cual\"\n\n  y con sangría: it's &#34;\n";
        assert_eq!(notices, [first, "Otro\n"]);
        for (what, broken) in [
            ("sin cerrar", PAGE.replace("Otro</pre>", "Otro")),
            ("sin avisos", PAGE.replace("<pre>", "<p>")),
            ("con otra marca", PAGE.replace("&#39;", "&eacute;")),
        ] {
            assert!(page_texts(&broken).is_err(), "{what}");
        }
    }

    #[test]
    fn de_las_licencias_de_rust_van_las_que_nombra_el_resumen() {
        let folder = TempFolder::new("third-party-rust");
        for name in ["MIT", "BSD-2-Clause", "Apache-2.0", "BSD", "GPL-2.0-only"] {
            let file = folder.path().join(format!("licenses/{name}.txt"));
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, name).unwrap();
        }
        fs::write(folder.path().join("COPYRIGHT-library.html"), PAGE).unwrap();
        let texts = standard_library_texts(folder.path()).unwrap();
        assert_eq!(texts.len(), 6);
        assert!(texts[0].starts_with("Copyright notices\n"));
        assert_eq!(texts[3..], ["Apache-2.0\n", "BSD-2-Clause\n", "MIT\n"]);
        fs::remove_dir_all(folder.path().join("licenses")).unwrap();
        assert!(standard_library_texts(folder.path()).is_err());
    }

    /// Con el toolchain que compila esto, que es el fijado.
    #[test]
    fn la_biblioteca_estandar_de_rust_trae_sus_avisos() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let found = standard_library(root).unwrap();
        let version = found.name.strip_prefix("Biblioteca estándar de Rust ");
        assert!(
            version
                .is_some_and(|version| version.starts_with(|first: char| first.is_ascii_digit())),
            "{}",
            found.name
        );
        for part in [
            "\nOut-of-tree dependencies\n",
            "The Rust Project Developers",
            " hashbrown-",
        ] {
            assert!(found.texts[0].contains(part), "{part}");
        }
        for part in ["UNICODE LICENSE V3", "LLVM Exceptions", "Apache License"] {
            assert!(found.texts.iter().any(|text| text.contains(part)), "{part}");
        }
        assert!(
            found
                .texts
                .iter()
                .all(|text| !text.trim().is_empty() && !text.contains("&#"))
        );
    }

    #[test]
    fn un_texto_repetido_sale_una_vez_con_todos_los_que_lo_traen() {
        let components = [
            component_of("a 1.0.0", &["Uno, de A\n"]),
            component_of("b 1.0.0", &["El de\ntodos\n", "El de todos\n"]),
            component_of("c 1.0.0", &["El de todos\n"]),
        ];
        let text = report(&components);
        assert!(text.contains("\na 1.0.0 | MIT | https://example.invalid/a 1.0.0\n"));
        assert_eq!(text.matches("El de").count(), 1);
        let shared = format!("{RULE}\nb 1.0.0, c 1.0.0\n{RULE}\n\nEl de\ntodos\n");
        let own = format!("{RULE}\na 1.0.0\n{RULE}\n\nUno, de A\n");
        let (shared, own) = (text.find(&shared), text.find(&own));
        assert!(shared.is_some() && shared < own, "{text}");
        assert!(text.ends_with('\n') && !text.contains("\n\n\n"));
    }

    #[test]
    fn se_leen_los_archivos_que_se_llaman_como_una_licencia_esten_donde_esten() {
        let folder = TempFolder::new("third-party-textos");
        for (name, text) in [
            ("LICENSE-MIT", "\u{feff}mit  \r\nfin\r\n\r\n"),
            ("license.txt", "otra"),
            ("NOTICE", "aviso"),
            ("COPYING", "copia"),
            ("README.md", "no"),
            // Como la de las tablas de Unicode de `regex-syntax`.
            ("src/algo/LICENSE-UNICODE", "la de unas tablas"),
            ("src/tests/LICENSE", "la de un módulo"),
            // Código y dibujos que se llaman igual, como en `objc2-foundation`.
            ("src/copying.rs", "no"),
            ("assets/copyright.svg", "no"),
            // Cargo no compila nada de aquí para quien usa el paquete.
            ("tests/fonts/LICENSE", "no"),
            ("examples/LICENSE", "no"),
            ("benches/LICENSE", "no"),
        ] {
            let file = folder.path().join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        let files = license_files(folder.path()).unwrap();
        let mut texts: Vec<_> = files.iter().map(|file| read(file).unwrap()).collect();
        texts.sort();
        let expected = [
            "aviso\n",
            "copia\n",
            "la de un módulo\n",
            "la de unas tablas\n",
            "mit\nfin\n",
            "otra\n",
        ];
        assert_eq!(texts, expected);
    }

    #[test]
    fn una_licencia_basta_si_es_la_unica_o_se_puede_elegir() {
        for yes in [
            "MIT",
            "MIT OR Apache-2.0",
            "Apache-2.0/MIT",
            "MIT / Apache-2.0",
        ] {
            assert!(allows(yes, "MIT"), "{yes}");
        }
        for no in [
            "MIT-0",
            "Apache-2.0",
            "(MIT OR Apache-2.0) AND Unicode-3.0",
            "",
        ] {
            assert!(!allows(no, "MIT"), "{no}");
        }
        assert!(allows("Apache-2.0", "Apache-2.0"));
        assert!(!allows("Apache-2.0 WITH LLVM-exception", "Apache-2.0"));
    }

    const ROOT: &str = "[workspace]\nresolver = \"3\"\nmembers = [\"app\", \"nuestro\"]\n";

    /// Un workspace con la app, un crate nuestro y cinco paquetes de fuera, de los que
    /// llegan al programa `directo` y, a través de `nuestro`, `lejos`. Todos llevan la
    /// licencia `license`, y solo `directo` trae un texto.
    fn workspace(label: &str, license: &str) -> TempWorkspace {
        let workspace = TempWorkspace::new(label, ROOT);
        workspace.krate(
            "app",
            APP,
            "[dependencies]\nnuestro = { path = \"../nuestro\" }\ndirecto = \"0.0.0\"\n\n\
             [target.'cfg(unix)'.dependencies]\nsolo-unix = \"0.0.0\"\n\n\
             [dev-dependencies]\nsolo-test = \"0.0.0\"\n\n\
             [build-dependencies]\nsolo-build = \"0.0.0\"\n",
        );
        workspace.krate("nuestro", "nuestro", "[dependencies]\nlejos = \"0.0.0\"\n");
        for name in ["directo", "lejos", "solo-unix", "solo-test", "solo-build"] {
            workspace.external(name, "");
            let manifest = format!(
                "[package]\nname = \"{name}\"\nversion = \"0.0.0\"\nedition = \"2024\"\n\
                 license = \"{license}\"\nauthors = [\"Quien sea\"]\n"
            );
            workspace.write(&format!("registro/{name}/Cargo.toml"), &manifest);
        }
        workspace.write("registro/directo/LICENSE", "Texto de directo\n");
        // El comando no lo escribe: exige que esté.
        let lock = Command::new(cargo())
            .args(["generate-lockfile", "--offline", "--manifest-path"])
            .arg(workspace.manifest())
            .current_dir(workspace.root())
            .output()
            .unwrap();
        assert!(lock.status.success(), "{lock:?}");
        workspace
    }

    fn components_of(workspace: &TempWorkspace) -> Result<Vec<Component>, String> {
        components(&cargo(), &workspace.manifest(), "x86_64-pc-windows-msvc")
    }

    #[test]
    fn cargo_real_entra_lo_que_acaba_en_el_programa_y_nada_mas() {
        let workspace = workspace("third-party-arbol", "MIT OR Apache-2.0");
        let components = components_of(&workspace).unwrap();
        let names: Vec<&str> = components.iter().map(|one| one.name.as_str()).collect();
        assert_eq!(names, ["directo 0.0.0", "lejos 0.0.0"]);
        assert_eq!(components[0].texts, ["Texto de directo\n"]);
        assert_eq!(components[0].home, "https://crates.io/crates/directo");
        // Este no trae ninguno.
        assert!(components[1].texts[0].contains("según él: Quien sea)"));
        assert!(components[1].texts[0].ends_with(MIT));
    }

    /// El de una subcarpeta es de otro: no vale como el del paquete.
    #[test]
    fn cargo_real_con_un_texto_mas_adentro_van_los_dos() {
        let workspace = workspace("third-party-dentro", "MIT");
        workspace.write("registro/lejos/src/tabla/LICENSE", "El de la tabla\n");
        let components = components_of(&workspace).unwrap();
        assert_eq!(components[1].name, "lejos 0.0.0");
        assert_eq!(components[1].texts.len(), 2);
        assert_eq!(components[1].texts[0], "El de la tabla\n");
        assert!(components[1].texts[1].ends_with(MIT));
    }

    /// Lo único que impide repartir algo que no se puede: de lo que dice cada componente a que
    /// `dist` no haga el paquete.
    #[test]
    fn cargo_real_mientras_falten_avisos_dist_no_hace_nada_que_se_pueda_repartir() {
        let workspace = workspace("third-party-dist", "MIT OR Apache-2.0");
        licenses(workspace.root());
        let names = ["libghostty-vt ", "ConPTY ", "Velopack "];

        let licenses = collect(&cargo(), workspace.root(), "x86_64-pc-windows-msvc").unwrap();
        assert_eq!(licenses.counts, [2, 6]);
        assert_eq!(licenses.missing.len(), names.len());
        for (missing, name) in licenses.missing.iter().zip(names) {
            assert!(missing.starts_with(name), "{missing}");
        }

        // Lo de antes tampoco vale: decía que se podía.
        let before = crate::dist::app(workspace.root()).join("LICENSE");
        let dist = |args: &[&str]| {
            workspace.write("target/dist/app/LICENSE", "de antes");
            let args: Vec<OsString> = args.iter().map(OsString::from).collect();
            crate::dist::run(&cargo(), workspace.root(), &args)
        };
        if !native::supported(std::env::consts::OS, std::env::consts::ARCH) {
            assert_eq!(dist(&[]), Ok(()));
            assert!(before.exists());
            return;
        }
        let error = dist(&[]).unwrap_err();
        assert!(error.starts_with("esto no se puede repartir"), "{error}");
        for name in names {
            assert!(error.contains(name), "{name}: {error}");
        }
        assert!(!before.exists());
        // Para probar sí, pero aquí no hay ninguna app compilada.
        let error = dist(&["--for-testing"]).unwrap_err();
        assert!(error.contains("Compila antes la app"), "{error}");
        assert!(!before.exists());
        // Y sin poder hacer la lista de licencias, tampoco.
        fs::remove_dir_all(native::directory(workspace.root())).unwrap();
        assert!(dist(&["--for-testing"]).unwrap_err().contains("LICENSE"));
        assert!(!before.exists());
    }

    #[test]
    fn cargo_real_sin_texto_y_con_la_apache_va_el_suyo() {
        let workspace = workspace("third-party-apache", "Apache-2.0");
        let components = components_of(&workspace).unwrap();
        assert!(components[1].texts[0].starts_with("(El paquete lejos 0.0.0 no"));
        assert!(components[1].texts[0].ends_with(APACHE));
    }

    #[test]
    fn cargo_real_sin_texto_y_con_otra_licencia_falla() {
        let workspace = workspace("third-party-falta", "Zlib");
        let error = components_of(&workspace).err().unwrap();
        assert!(error.starts_with("`lejos 0.0.0` no trae"), "{error}");
        assert!(error.contains("«Zlib»"), "{error}");
    }

    #[test]
    fn sin_los_dos_argumentos_dice_como_se_usa() {
        for args in [&[][..], &["x86_64-pc-windows-msvc".into()]] {
            let result = run(&cargo(), Path::new("no-existe"), args);
            assert_eq!(result, Err(USAGE.to_owned()));
        }
    }
}
