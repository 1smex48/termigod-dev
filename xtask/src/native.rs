//! `cargo xtask fetch-native`: deja en `target/native/` las dos bibliotecas
//! nativas que usa Termigod, descargadas y comprobadas. Las dos son para
//! Windows x64; en otro sistema el comando no hace nada y lo dice.
//!
//! Qué deja, siempre en la carpeta `target` de la raíz del repositorio (ver
//! `directory`):
//!
//! - `target/native/conpty-1.25.261109001/`: el par de ConPTY, `conpty.dll`
//!   y `OpenConsole.exe`, con su cabecera `conpty.h` y el `.nuspec` del
//!   paquete, que es donde el paquete declara su licencia: no trae ningún
//!   archivo de licencia ni de avisos.
//! - `target/native/ghostty-vt-1.0.2/`: libghostty-vt, con la forma del zip:
//!   `bin/ghostty-vt.dll`, `lib/ghostty-vt.lib`, las cabeceras bajo
//!   `include/` y su `LICENSE`.
//!
//! Cada carpeta lleva además un `VERSION.txt` con la versión, el origen, el
//! hash del archivo descargado y el SHA-256 de cada archivo.
//!
//! Qué se fija aquí, una sola vez (ver `conpty` y `libghostty_vt`): la
//! dirección de cada archivo, su tamaño, su hash, y el SHA-256 de cada
//! archivo que se saca de él. Los dos hashes de los archivos descargados son
//! los de los guiones de los prototipos, y un test los compara.
//!
//! Cómo se instala una biblioteca (ver `install`):
//!
//! 1. Se descarga a la memoria de este proceso, con el tamaño fijado como
//!    máximo. Si el tamaño o el hash no son los fijados, se descarta: no
//!    llega a escribirse en el disco.
//! 2. Se escribe en una carpeta de trabajo nueva y vacía,
//!    `target/native/<carpeta>.tmp`, y se listan sus entradas. Una sola
//!    entrada con ruta absoluta, con unidad o con `..` hace rechazar el
//!    archivo entero.
//! 3. Se sacan solo los archivos que se nombran aquí, cada uno al sitio que
//!    dice este archivo, dentro de la carpeta de trabajo.
//! 4. Se comprueba el SHA-256 de cada archivo sacado y, en los que la exigen,
//!    la firma Authenticode. Leer la firma no ejecuta el archivo: nada de lo
//!    descargado se ejecuta nunca.
//! 5. Solo entonces la carpeta preparada se renombra a su sitio. Una
//!    ejecución cortada antes deja, como mucho, la carpeta de trabajo, que la
//!    siguiente borra, tenga o no algo que instalar: en el sitio final nunca
//!    hay una instalación a medias.
//!
//! Una segunda ejecución mira lo instalado (ver `state`): si cada archivo
//! está y da su SHA-256, `VERSION.txt` dice lo que tiene que decir y no sobra
//! nada, no descarga nada ni lanza ninguna herramienta. Si algo no cuadra, lo
//! dice y lo vuelve a bajar. `fetch-native --check` hace solo esa
//! comprobación, sin red, y falla si falta algo, diciendo qué ejecutar.
//!
//! Ni `cargo xtask check` ni ningún `build.rs` descargan nada: el crate que
//! necesite una biblioteca y no la encuentre dice que se ejecute este
//! comando.
//!
//! Este archivo nombra los archivos de las dos bibliotecas, y por la regla de
//! dueños (`owners.rs`) no puede nombrar ninguna función que cargue
//! bibliotecas, ni la API de ninguna de las dos.

use std::collections::BTreeSet;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use crate::cargo_config::visible;
use crate::hashes::{Pinned, sha256_hex};
use crate::native_tools::{
    Extraction, SystemTools, Tools, allowed_url, destination_problem, entry_problem,
};

/// Cómo se llama el comando, para los mensajes.
const COMMAND: &str = "cargo xtask fetch-native";

/// Lo que se contesta a unos argumentos que no se entienden.
const USAGE: &str = "uso: cargo xtask fetch-native [--check]";

/// El archivo que apunta, en cada carpeta, qué hay en ella.
const VERSION_FILE: &str = "VERSION.txt";

/// Lo que se añade al nombre de la carpeta de una biblioteca para dar el de
/// su carpeta de trabajo.
const WORK_SUFFIX: &str = ".tmp";

/// Dentro de la carpeta de trabajo: donde se prepara lo que se va a instalar
/// y donde se aparta lo que hubiera antes en el sitio final.
const STAGING: &str = "contenido";
const PREVIOUS: &str = "anterior";

/// La organización que firma el par de ConPTY.
const MICROSOFT: &str = "Microsoft Corporation";

/// Cuántas veces se intenta mover una carpeta, y cuánto se espera entre un
/// intento y el siguiente. En Windows no se puede renombrar una carpeta
/// mientras otro proceso tiene abierto un archivo suyo, y un antivirus abre
/// los ejecutables recién escritos para mirarlos.
const RENAME_ATTEMPTS: u32 = 20;
const RENAME_PAUSE: Duration = Duration::from_millis(250);

/// Una biblioteca nativa: de dónde se descarga y qué se saca de ella.
#[derive(Debug)]
pub struct Library {
    /// Cómo se llama en los mensajes y en la primera línea de `VERSION.txt`.
    pub name: &'static str,
    /// Su versión, que también va en la dirección y en el nombre de la
    /// carpeta.
    pub version: &'static str,
    /// Su carpeta dentro de `target/native/`.
    pub folder: &'static str,
    /// El archivo que se descarga.
    pub archive: Archive,
    /// Lo que se saca de él. En la carpeta no hay nada más, salvo
    /// `VERSION.txt`.
    pub files: Vec<File>,
}

/// El archivo comprimido de una biblioteca.
#[derive(Debug)]
pub struct Archive {
    /// Con qué nombre se guarda en la carpeta de trabajo.
    pub file_name: &'static str,
    /// De dónde se descarga. Tiene que pasar `allowed_url`.
    pub url: &'static str,
    /// Cuántos bytes tiene. Es también el máximo que se descarga.
    pub size: u64,
    /// Su hash, que se comprueba antes de abrirlo.
    pub hash: Pinned,
}

/// Un archivo que se saca del archivo comprimido.
#[derive(Debug)]
pub struct File {
    /// El nombre exacto de su entrada en el archivo comprimido.
    pub entry: String,
    /// Dónde queda, visto desde la carpeta de la biblioteca y con `/`.
    pub to: &'static str,
    /// Su SHA-256, en hexadecimal con minúsculas.
    pub sha256: &'static str,
    /// La organización que tiene que firmarlo con Authenticode, si se exige.
    pub signer: Option<&'static str>,
}

/// El par de ConPTY 1.25.261109001, del paquete oficial de Microsoft en
/// nuget.org (nota 0003, punto 2 de "Decisiones (2026-12-17)").
///
/// La dirección y el SHA-512, que es el del catálogo de NuGet, son los de
/// `spikes/s4-conpty/obtener-conpty.ps1`. Los SHA-256 de lo que se saca se
/// calcularon el 2026-12-19 sobre la descarga que hizo ese guion el
/// 2026-11-30, cuyo paquete da ese SHA-512, y la primera descarga de
/// `fetch-native` dio los mismos.
///
/// El paquete no trae archivo de licencia ni de avisos. Su `.nuspec` declara
/// la licencia (MIT) y el copyright, y por eso se guarda.
fn conpty() -> Library {
    let file = |entry: &str, to, sha256, signer| File {
        entry: entry.to_owned(),
        to,
        sha256,
        signer,
    };
    Library {
        name: "ConPTY",
        version: "1.25.261109001",
        folder: "conpty-1.25.261109001",
        archive: Archive {
            file_name: "microsoft.windows.console.conpty.1.25.261109001.nupkg",
            url: concat!(
                "https://api.nuget.org/v3-flatcontainer/microsoft.windows.console.conpty/",
                "1.25.261109001/microsoft.windows.console.conpty.1.25.261109001.nupkg",
            ),
            size: 1_763_943,
            hash: Pinned::Sha512Base64(concat!(
                "wA6Fbai2mUlsF2J+pmtWEoRTHiAisIGobFxJ9u4r9XFE",
                "ug9JnOn0zucPLIb/ez93Jm4JUXr8pj+XAswWZpzLXg==",
            )),
        },
        files: vec![
            file(
                "runtimes/win-x64/native/conpty.dll",
                "conpty.dll",
                "e971856f89748dc3b458125e9afdd79b5e9574a7c937676116d3cbbd3b71f492",
                Some(MICROSOFT),
            ),
            file(
                "build/native/runtimes/x64/OpenConsole.exe",
                "OpenConsole.exe",
                "b17e48b07ef153b420f0a6e178bacd31fb4c3390e21ae746586213fc0719a775",
                Some(MICROSOFT),
            ),
            file(
                "inc/conpty.h",
                "conpty.h",
                "976ccae27ccd70a4710275d05bbedbc7139a8e04b2537bfca0a827f70414f53d",
                None,
            ),
            file(
                "Microsoft.Windows.Console.ConPTY.nuspec",
                "Microsoft.Windows.Console.ConPTY.nuspec",
                "abdc110798ddaad822e4b074e1956be9cf638ce4556737b73090609a06f7828d",
                None,
            ),
        ],
    }
}

/// La carpeta que llevan delante todas las entradas del zip de libghostty-vt.
const LIBGHOSTTY_VT_PREFIX: &str = "ghostty-vt-1.0.2-x86_64-windows-gnu/";

/// Lo que se saca del zip de libghostty-vt, en el formato de `sha256sum`: el
/// SHA-256, dos espacios y la ruta, que es la misma dentro del zip, detrás de
/// `LIBGHOSTTY_VT_PREFIX`, y dentro de la carpeta de la biblioteca.
///
/// Son la DLL, su biblioteca de importación, la licencia y las 36 cabeceras.
/// Del zip no se sacan la biblioteca estática, el `.pdb`, el `README.md` ni
/// los archivos de pkg-config y de CMake.
const LIBGHOSTTY_VT_FILES: &str = "\
45e329af07f076808694cb82aea44495a7bf72cba94d7217b288a2b7dedf29f3  bin/ghostty-vt.dll
718a83dc52aeb5a4b4638c4fedee6010956783a4c2b28151d39729f0c1c2b227  lib/ghostty-vt.lib
386211873e5b7a02f663ae4d7adf96285999f91608f8f9f31fecfd0f4095e6f1  LICENSE
46d95f98dcd73a883fdd7846a627ab1bbed405507a7867b6028728c6290d910b  include/ghostty/vt.h
af1a215712f4fe4a8144837142b307c584e231bf639a5e1f92b13f47814e74a3  include/ghostty/vt/allocator.h
440539a7e05c53e4749bff00ce6d2a4ae3aa8e736db21bab783e99a176c857ac  include/ghostty/vt/build_info.h
3afe15f5e2b68b37c460e548470a60be2c510d4ef995f855d57ceaebb7aa8b53  include/ghostty/vt/color.h
9f4688a63f7fdbfaa379314b030c1c6b8c1c8e72570b18a3cd7865c7875e5527  include/ghostty/vt/color_scheme.h
5c3e2bd5ae2b54470b6b9c2acc23ac5483c495a1d47906ffc3cb1301a798faa5  include/ghostty/vt/device.h
10a964de585b4267f706b4e1dc33a8097094f739cc9a08961ccda4735f01d9d9  include/ghostty/vt/focus.h
6d78c553fbdaaba7958c4c393de9c262a06ac251a63891f67fadc579e33d6085  include/ghostty/vt/formatter.h
3618e00e9d1637481b0662f327b5363783d6fcc0f1fbd16fc6e0a32247198d31  include/ghostty/vt/grid_ref.h
57cdc4f349de150a944d4dd7b6f17bf604b15d8368563102f577253098482e5a  include/ghostty/vt/grid_ref_tracked.h
276b27886d563ca3f3006eabefd6d2d6b21d3a791f4e5bff3242ac95c9e03dd4  include/ghostty/vt/io.h
abd51ebd2eea8ea053f68dfa26759ded280466da6970189d94855a3fd4c343a0  include/ghostty/vt/key.h
7b0c621e6647c80cd91c11072391e019eef2ad927faa5f8fb1e280f2ff330495  include/ghostty/vt/key/encoder.h
4a615f9864ae11bafa06cce7493aa6537804750ed4a6fda8b3f962ea348a8bc9  include/ghostty/vt/key/event.h
6e2fd91d7b390f65a8aece3ed8104d53e28a07a91f1e254e05f9c1a535da0ae0  include/ghostty/vt/kitty_graphics.h
6b6d7bc3cca252b893bb5e82f5d4b8cc42756a9566f083a45f946f0dd6376f0c  include/ghostty/vt/modes.h
7b9cd231878d3959de9b7d2762b3531c1dcf858dd5ffe95125283ab96342ef3c  include/ghostty/vt/mouse.h
a13880ad9d53912324bfd41c2a46ca3ca6a4914ccc892321d8f233818fe4c0fe  include/ghostty/vt/mouse/encoder.h
8b2006dc2f82701db2998966733b87167f3664dbf8c44b1559722e7e03979216  include/ghostty/vt/mouse/event.h
b5aa3d38426f013b0c0c9935aa4d456956d89461043925d181a2770951b50f84  include/ghostty/vt/osc.h
844127fef490443117b3bebc18bb0405f703c4379fa6c9f029d310807ae74db5  include/ghostty/vt/paste.h
c7e0803840253812a889424997225d47f4fa33c405804f151f38662daca9f332  include/ghostty/vt/point.h
6a8776ab477083230041c41078d6c26e2050c209d14921557b8f96f6ec4c1bed  include/ghostty/vt/render.h
5b1c2f644d5648f5039112a532314be17c4db40b4de5e1af0c4b66d511a07261  include/ghostty/vt/screen.h
c6f77f31e2b3b6a5fef0fef0bd0026a8b69fb7dc438ea6e45930295634ec97d8  include/ghostty/vt/search.h
d8e8b718350a0d2f044dc9bb61479ea669627052c779d64a6cd52e1ed17126e8  include/ghostty/vt/selection.h
9c7f489a07360ec466a9888b487a1bd3527779427a96e0434ab40e42f607662e  include/ghostty/vt/sgr.h
2f2670b38a35c46ec90533716afc8d7da8cf530583ca3d3126b20aba53409117  include/ghostty/vt/size_report.h
06458be017740d0a3637f090b07097179bdf97fc4b12f7fe5e21690712f97790  include/ghostty/vt/snapshot.h
6d7ddf28df06bfa2c8a60689928d02ebb0639b6161df9249cf224a0215a1f5c6  include/ghostty/vt/style.h
075dfb3f05c5a96bec1e37beada45ee5c73d08ee52f88228dceb7798ede6114c  include/ghostty/vt/sys.h
13dbd0b137a5503d9c842a67b4850e4a1d64d88ba28d77e1f31dc1e62679eae7  include/ghostty/vt/terminal.h
0839958c8d4c967d6d8a0f89b963e4623b89e9c2206dae8ed0bbd9b3bc1c5415  include/ghostty/vt/types.h
2bbffab612cc2deedd67d49dfce1661670aed3a8627bcf671b5cf38e33db850a  include/ghostty/vt/unicode.h
3d287a1e38f7912fb1c71e9e7eabd3a3deea1dc73ee80a29d0472edb9adb6bc7  include/ghostty/vt/version.h
af256558795c9675dbec5b76af924c2b2e78c5aacede2fc0affdfedad1980096  include/ghostty/vt/wasm.h
";

/// libghostty-vt 1.0.2 para Windows x64, del zip que publica Ghostty (nota
/// 0004).
///
/// La dirección y el SHA-256, que es el de su `SHA256SUMS`, son los de
/// `spikes/s3-vt/obtener-ghostty.ps1`. La firma minisign que comprueba ese
/// guion no se mira aquí: basta el hash fijado. Los SHA-256 de lo que se saca
/// se calcularon el 2026-12-19 sobre la descarga que hizo ese guion el
/// 2026-12-01, cuyo zip da ese SHA-256, y la primera descarga de
/// `fetch-native` dio los mismos.
///
/// La DLL viene sin firma Authenticode, así que no se le exige ninguna.
///
/// `build_ghostty.rs` toma de aquí la versión, la carpeta y los SHA-256 de
/// las cabeceras y de la licencia: es la misma versión, compilada con Zig en
/// Linux y en macOS, y tienen que salir iguales.
pub fn libghostty_vt() -> Library {
    let files = LIBGHOSTTY_VT_FILES
        .lines()
        .filter_map(|line| line.split_once("  "))
        .map(|(sha256, to)| File {
            entry: format!("{LIBGHOSTTY_VT_PREFIX}{to}"),
            to,
            sha256,
            signer: None,
        })
        .collect();
    Library {
        name: "libghostty-vt",
        version: "1.0.2",
        folder: "ghostty-vt-1.0.2",
        archive: Archive {
            file_name: "ghostty-vt-1.0.2-x86_64-windows-gnu.zip",
            url: concat!(
                "https://release.files.ghostty.org/libghostty-vt/1.0.2/",
                "ghostty-vt-1.0.2-x86_64-windows-gnu.zip",
            ),
            size: 6_811_598,
            hash: Pinned::Sha256Hex(
                "f16ec4c167631e7feb24b9793d1f4b8e9b922e959c900dee984b111bb94a8fa8",
            ),
        },
        files,
    }
}

/// Las bibliotecas que deja `fetch-native`, en el orden en que las instala.
pub fn libraries() -> Vec<Library> {
    vec![conpty(), libghostty_vt()]
}

/// La carpeta donde quedan las bibliotecas: `target/native/` en la raíz del
/// repositorio.
///
/// Es siempre la carpeta `target` de la raíz, aunque `CARGO_TARGET_DIR` o la
/// configuración de cargo manden la salida de la compilación a otro sitio.
/// Así un crate las encuentra con una ruta fija desde su propia carpeta
/// (`CARGO_MANIFEST_DIR`), sin preguntarle a cargo dónde compila: el script
/// de build de un crate no recibe esa carpeta.
pub fn directory(workspace_root: &Path) -> PathBuf {
    workspace_root.join("target").join("native")
}

/// `true` si las bibliotecas sirven en un sistema `os` con procesador `arch`,
/// escritos como en `std::env::consts`: hoy, solo Windows x64.
pub fn supported(os: &str, arch: &str) -> bool {
    os == "windows" && arch == "x86_64"
}

/// `true` si los argumentos piden solo comprobar (`--check`), `false` si no
/// hay ninguno, y un error con el uso si son otros.
fn check_only(args: &[OsString]) -> Result<bool, String> {
    match args {
        [] => Ok(false),
        [flag] if flag == "--check" => Ok(true),
        _ => Err(USAGE.to_owned()),
    }
}

/// El comando: instala lo que falte o, con `--check`, solo mira lo que hay.
///
/// Es el único sitio que usa las herramientas de verdad, y ningún test de
/// este archivo lo llama: con el código de debajo roto, un test que pasara
/// por aquí descargaría de la red y escribiría donde no debe. Los tests
/// llaman a `run_with` y a `run_on`, con unas herramientas que no salen del
/// proceso. El único que pasa por aquí está en `main.rs`, con la raíz de
/// verdad y con argumentos que se rechazan antes de mirar nada.
pub fn run(args: &[OsString], workspace_root: &Path) -> Result<(), String> {
    run_with(args, workspace_root, &mut SystemTools)
}

/// Lo mismo que `run`, con las herramientas `tools`: en el sistema en el que
/// corre y para las dos bibliotecas de `libraries`.
fn run_with(args: &[OsString], workspace_root: &Path, tools: &mut dyn Tools) -> Result<(), String> {
    run_on(
        env::consts::OS,
        env::consts::ARCH,
        args,
        workspace_root,
        &libraries(),
        tools,
    )
}

/// Lo que hace el comando con los argumentos `args` en un sistema `os` con
/// procesador `arch`, escritos como en `std::env::consts`, para las
/// bibliotecas `libraries` y con las herramientas `tools`.
///
/// Los argumentos se miran lo primero: unos que no se entienden son un error
/// en cualquier sistema. Donde las bibliotecas no sirven (ver `supported`) no
/// se mira ni se baja nada, y eso no es un error. Con `--check` no se llama a
/// `tools` ni se crea nada.
fn run_on(
    os: &str,
    arch: &str,
    args: &[OsString],
    workspace_root: &Path,
    libraries: &[Library],
    tools: &mut dyn Tools,
) -> Result<(), String> {
    let check_only = check_only(args)?;
    if !supported(os, arch) {
        println!(
            "fetch-native: las bibliotecas nativas de hoy son para Windows x64; en {os} {arch} \
             no hay nada que bajar ni que comprobar"
        );
        return Ok(());
    }
    let root = directory(workspace_root);
    if check_only {
        check(&root, libraries)
    } else {
        fetch(&root, libraries, tools)
    }
}

/// Deja en `root` cada biblioteca de `libraries`. La que ya está completa y
/// con sus hashes no se toca, y para ella no se llama a `tools`.
///
/// La carpeta de trabajo que dejara una ejecución anterior se borra siempre:
/// si la biblioteca falta o no cuadra, al crear la nueva (ver `Work::create`);
/// si está bien, aquí.
pub fn fetch(root: &Path, libraries: &[Library], tools: &mut dyn Tools) -> Result<(), String> {
    for library in libraries {
        let folder = root.join(library.folder);
        let label = format!("{} {}", library.name, library.version);
        match state(&folder, library) {
            State::Ready => {
                // Queda una si la ejecución anterior se cortó justo después
                // de instalar, o si no pudo borrarla. Nadie lee de ella, así
                // que no poder borrarla tampoco ahora no es un error.
                if let Err(error) = remove(&work_folder(root, library)) {
                    println!("aviso: {error}. No estorba: {label} está bien instalado");
                }
                println!(
                    "fetch-native: {label} ya está en {}, con sus {} archivos y sus hashes; no \
                     se descarga nada",
                    folder.display(),
                    library.files.len()
                );
                continue;
            }
            State::Missing => println!("fetch-native: {label} no está en {}", folder.display()),
            State::Broken(problems) => {
                println!(
                    "fetch-native: {} no está como debe y se vuelve a bajar:",
                    folder.display()
                );
                for problem in problems {
                    println!("  - {problem}");
                }
            }
        }
        install(root, library, tools).map_err(|error| format!("{label}: {error}"))?;
        println!("fetch-native: {label} instalado en {}", folder.display());
    }
    Ok(())
}

/// Comprueba que cada biblioteca de `libraries` está en `root`, completa y
/// con sus hashes. No descarga nada ni lanza ninguna herramienta.
pub fn check(root: &Path, libraries: &[Library]) -> Result<(), String> {
    let mut problems = Vec::new();
    for library in libraries {
        let folder = root.join(library.folder);
        let label = format!("{} {}", library.name, library.version);
        match state(&folder, library) {
            State::Ready => println!(
                "fetch-native --check: {label} está en {}, con sus {} archivos y sus hashes",
                folder.display(),
                library.files.len()
            ),
            State::Missing => {
                problems.push(format!("falta {label}: no existe {}", folder.display()))
            }
            State::Broken(found) => problems.push(format!(
                "{label} no está como debe en {}: {}",
                folder.display(),
                found.join("; ")
            )),
        }
    }
    if problems.is_empty() {
        return Ok(());
    }
    let mut message = format!(
        "las bibliotecas nativas no están como deben ({} problema(s)):",
        problems.len()
    );
    for problem in &problems {
        message.push_str("\n  - ");
        message.push_str(problem);
    }
    message.push_str(&format!(
        "\nEjecuta `{COMMAND}`: las descarga y las comprueba. Necesita red, `curl` y PowerShell 7"
    ));
    Err(message)
}

/// Cómo está la carpeta de una biblioteca.
#[derive(Debug, PartialEq, Eq)]
pub enum State {
    /// Están todos sus archivos, cada uno con su SHA-256, `VERSION.txt` dice
    /// lo que tiene que decir y no sobra nada.
    Ready,
    /// No existe.
    Missing,
    /// Existe y no está como debe; con lo que le pasa.
    Broken(Vec<String>),
}

/// Mira si `folder` es la carpeta de `library` recién instalada. Solo lee:
/// no descarga nada ni lanza ninguna herramienta.
pub fn state(folder: &Path, library: &Library) -> State {
    match fs::symlink_metadata(folder) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => return State::Broken(vec!["no es una carpeta normal".to_owned()]),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return State::Missing,
        Err(error) => return State::Broken(vec![format!("no se puede mirar: {error}")]),
    }
    let mut problems = Vec::new();
    match read_regular(&folder.join(VERSION_FILE)) {
        Ok(bytes) if bytes == version_text(library).as_bytes() => {}
        Ok(bytes) => problems.push(version_problem(&String::from_utf8_lossy(&bytes), library)),
        Err(problem) => problems.push(format!("`{VERSION_FILE}`: {problem}")),
    }
    for file in &library.files {
        let problem = match read_regular(&join(folder, file.to)) {
            Ok(bytes) => {
                let actual = sha256_hex(&bytes);
                (actual != file.sha256)
                    .then(|| format!("su SHA-256 es `{actual}` y se esperaba `{}`", file.sha256))
            }
            Err(problem) => Some(problem),
        };
        if let Some(problem) = problem {
            problems.push(format!("`{}`: {problem}", file.to));
        }
    }
    problems.extend(unexpected(folder, library));
    if problems.is_empty() {
        State::Ready
    } else {
        State::Broken(problems)
    }
}

/// Lo que hay en `path`, si es un archivo normal. Si no, qué le pasa: falta,
/// es una carpeta o un enlace, o no se puede leer.
pub fn read_regular(path: &Path) -> Result<Vec<u8>, String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => return Err("no es un archivo normal".to_owned()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Err("falta".to_owned()),
        Err(error) => return Err(format!("no se puede mirar: {error}")),
    }
    fs::read(path).map_err(|error| format!("no se puede leer: {error}"))
}

/// `to`, una ruta escrita con `/`, vista desde `folder`.
pub fn join(folder: &Path, to: &str) -> PathBuf {
    to.split('/')
        .fold(folder.to_path_buf(), |path, part| path.join(part))
}

/// Lo que sobra en `folder`: archivos y carpetas que no son de `library`, y
/// enlaces, que nunca lo son.
fn unexpected(folder: &Path, library: &Library) -> Vec<String> {
    let mut files: BTreeSet<&str> = library.files.iter().map(|file| file.to).collect();
    files.insert(VERSION_FILE);
    unexpected_files(folder, &files)
}

/// Lo que sobra en `folder` si en él solo tiene que haber `files`, rutas
/// escritas con `/`, y las carpetas que los llevan: cualquier otro archivo o
/// carpeta, y los enlaces, que nunca valen.
pub fn unexpected_files(folder: &Path, files: &BTreeSet<&str>) -> Vec<String> {
    // Las carpetas que hacen falta: las que llevan dentro algún archivo.
    let mut folders = BTreeSet::new();
    for file in files {
        let mut rest = *file;
        while let Some((parent, _)) = rest.rsplit_once('/') {
            folders.insert(parent);
            rest = parent;
        }
    }
    let mut problems = Vec::new();
    walk(folder, "", files, &folders, &mut problems);
    problems.sort();
    problems
}

/// Recorre `folder`, que visto desde la carpeta de la biblioteca es `prefix`,
/// y apunta en `problems` lo que no está en `files` ni en `folders`. En una
/// carpeta que sobra no entra: basta con nombrarla.
fn walk(
    folder: &Path,
    prefix: &str,
    files: &BTreeSet<&str>,
    folders: &BTreeSet<&str>,
    problems: &mut Vec<String>,
) {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) => {
            problems.push(format!("no se puede listar `{prefix}`: {error}"));
            return;
        }
    };
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                problems.push(format!("no se puede listar `{prefix}`: {error}"));
                continue;
            }
        };
        let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
        let shown = visible(&name);
        match entry.file_type() {
            Ok(kind) if kind.is_dir() && folders.contains(name.as_str()) => {
                walk(&entry.path(), &format!("{name}/"), files, folders, problems);
            }
            Ok(kind) if kind.is_dir() => problems.push(format!("sobra la carpeta `{shown}`")),
            Ok(kind) if kind.is_file() && files.contains(name.as_str()) => {}
            Ok(kind) if kind.is_file() => problems.push(format!("sobra `{shown}`")),
            Ok(_) => problems.push(format!("sobra `{shown}`, que es un enlace")),
            Err(error) => problems.push(format!("no se puede mirar `{shown}`: {error}")),
        }
    }
}

/// Lo que `fetch-native` escribe en el `VERSION.txt` de `library`: nombre y
/// versión, origen, el hash del archivo descargado y, en el formato de
/// `sha256sum`, el SHA-256 de cada archivo. Las tres primeras líneas son las
/// que escribía el guion del prototipo de libghostty.
fn version_text(library: &Library) -> String {
    let archive = &library.archive;
    let algorithm = match archive.hash {
        Pinned::Sha256Hex(_) => "sha256",
        Pinned::Sha512Base64(_) => "sha512",
    };
    let mut text = format!("{} {}\n", library.name, library.version);
    text.push_str(&format!("origen: {}\n", archive.url));
    text.push_str(&format!("{algorithm}: {}\n", archive.hash.expected()));
    text.push_str("sha256 de cada archivo:\n");
    for file in &library.files {
        text.push_str(&format!("{}  {}\n", file.sha256, file.to));
    }
    text
}

/// El nombre y la versión que apunta un `VERSION.txt` en su primera línea,
/// `<nombre> <versión>`, o `None` si no tiene esa forma. La versión es la
/// última palabra de la línea, y empieza por una cifra.
pub fn declared_version(text: &str) -> Option<(&str, &str)> {
    let (name, version) = text.lines().next()?.trim_end().rsplit_once(' ')?;
    let name = name.trim_end();
    (!name.is_empty() && version.starts_with(|first: char| first.is_ascii_digit()))
        .then_some((name, version))
}

/// Qué le pasa a un `VERSION.txt` que dice `text` y no lo que tiene que
/// decir el de `library`.
fn version_problem(text: &str, library: &Library) -> String {
    match declared_version(text) {
        Some((name, version)) if name != library.name || version != library.version => format!(
            "`{VERSION_FILE}` dice `{} {}` y se esperaba `{} {}`",
            visible(name),
            visible(version),
            library.name,
            library.version
        ),
        Some(_) => format!(
            "`{VERSION_FILE}` nombra la versión esperada, pero no lleva el origen y los hashes \
             que escribe `{COMMAND}`"
        ),
        None => format!("`{VERSION_FILE}` no empieza por el nombre y la versión"),
    }
}

/// Descarga `library`, la comprueba y la deja en su carpeta dentro de `root`,
/// sustituyendo lo que hubiera. Si algo falla antes del último paso, en el
/// sitio final no cambia nada; si falla el último, mover lo nuevo a su sitio,
/// lo que había, que ya no valía, tampoco queda. La carpeta de trabajo se
/// borra siempre.
fn install(root: &Path, library: &Library, tools: &mut dyn Tools) -> Result<(), String> {
    let archive = &library.archive;
    allowed_url(archive.url)?;
    for file in &library.files {
        if let Some(problem) = destination_problem(file.to) {
            return Err(format!(
                "no se puede dejar un archivo en `{}`: {problem}",
                visible(file.to)
            ));
        }
    }

    println!("  se pide {} ({} bytes)", archive.url, archive.size);
    let bytes = tools.download(archive.url, archive.size)?;
    // Antes de escribirlo en el disco y de abrirlo.
    check_archive(archive, &bytes)?;
    println!(
        "  el tamaño y el {} de lo descargado son los fijados",
        archive.hash.algorithm()
    );

    let work = Work::create(root, library)?;
    let archive_path = work.path.join(archive.file_name);
    fs::write(&archive_path, &bytes)
        .map_err(|error| format!("no se pudo escribir {}: {error}", archive_path.display()))?;
    drop(bytes);

    let names = tools.entries(&archive_path)?;
    check_entries(&names, library)?;

    let staging = work.path.join(STAGING);
    fs::create_dir(&staging)
        .map_err(|error| format!("no se pudo crear {}: {error}", staging.display()))?;
    let mut plan = Vec::new();
    for file in &library.files {
        let destination = join(&staging, file.to);
        let parent = destination.parent().unwrap_or(&staging);
        fs::create_dir_all(parent)
            .map_err(|error| format!("no se pudo crear {}: {error}", parent.display()))?;
        plan.push(Extraction {
            entry: file.entry.clone(),
            to: file.to.to_owned(),
        });
    }
    tools.extract(&archive_path, &staging, &plan)?;
    let version_path = staging.join(VERSION_FILE);
    fs::write(&version_path, version_text(library))
        .map_err(|error| format!("no se pudo escribir {}: {error}", version_path.display()))?;

    // Lo mismo que mirará la siguiente ejecución: cada archivo con su
    // SHA-256 y nada de más.
    match state(&staging, library) {
        State::Ready => {}
        State::Missing => return Err("no se sacó nada del archivo descargado".to_owned()),
        State::Broken(problems) => {
            return Err(format!(
                "lo que se sacó de `{}` no es lo fijado y no se instala: {}",
                archive.file_name,
                problems.join("; ")
            ));
        }
    }
    println!(
        "  el SHA-256 de los {} archivos que se sacan es el fijado",
        library.files.len()
    );

    for file in &library.files {
        let Some(signer) = file.signer else {
            continue;
        };
        tools
            .signature(&join(&staging, file.to))?
            .signed_by(signer)
            .map_err(|error| format!("`{}` no se instala: {error}", file.to))?;
        println!("  la firma de `{}` es válida y de {signer}", file.to);
    }

    let target = root.join(library.folder);
    if fs::symlink_metadata(&target).is_ok() {
        rename(&target, &work.path.join(PREVIOUS)).map_err(|error| {
            format!("{error}. Puede que un programa esté usando lo que había instalado")
        })?;
    }
    rename(&staging, &target)
}

/// `Ok` si `bytes` son el archivo fijado: su tamaño y su hash.
pub fn check_archive(archive: &Archive, bytes: &[u8]) -> Result<(), String> {
    let refuse = |reason: String| {
        Err(format!(
            "lo descargado de {} no es el archivo fijado y se descarta: {reason}",
            archive.url
        ))
    };
    if u64::try_from(bytes.len()).ok() != Some(archive.size) {
        return refuse(format!(
            "tiene {} bytes y se esperaban {}",
            bytes.len(),
            archive.size
        ));
    }
    archive.hash.check(bytes).or_else(refuse)
}

/// `Ok` si de un archivo comprimido con las entradas `names` se puede sacar
/// lo que pide `library`: ninguna entrada, se pida o no, tiene un nombre de
/// los que rechaza `entry_problem`, y cada una de las pedidas está una vez.
fn check_entries(names: &[String], library: &Library) -> Result<(), String> {
    let archive = library.archive.file_name;
    for name in names {
        if let Some(problem) = entry_problem(name) {
            return Err(format!(
                "`{archive}` trae una entrada que no se admite, `{}`, que {problem}. No se saca \
                 nada de él",
                visible(name)
            ));
        }
    }
    for file in &library.files {
        let count = names.iter().filter(|name| **name == file.entry).count();
        if count != 1 {
            return Err(format!(
                "`{archive}` trae {count} entradas llamadas `{}` y tiene que traer una",
                visible(&file.entry)
            ));
        }
    }
    Ok(())
}

/// Dónde va la carpeta de trabajo de `library` dentro de `root`: junto a su
/// carpeta, con `WORK_SUFFIX` detrás del nombre.
fn work_folder(root: &Path, library: &Library) -> PathBuf {
    root.join(format!("{}{WORK_SUFFIX}", library.folder))
}

/// La carpeta de trabajo de una instalación: nueva y vacía al crearla, y
/// borrada al acabar, haya ido bien o mal.
struct Work {
    path: PathBuf,
}

impl Work {
    /// Crea la carpeta de trabajo de `library` dentro de `root`. Si quedaba
    /// una de una ejecución cortada, la borra antes.
    fn create(root: &Path, library: &Library) -> Result<Self, String> {
        fs::create_dir_all(root)
            .map_err(|error| format!("no se pudo crear {}: {error}", root.display()))?;
        let path = work_folder(root, library);
        remove(&path)?;
        // `create_dir` falla si ya existe: la carpeta es nueva.
        fs::create_dir(&path)
            .map_err(|error| format!("no se pudo crear {}: {error}", path.display()))?;
        Ok(Self { path })
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        if let Err(error) = remove(&self.path) {
            println!("aviso: {error}. La siguiente ejecución de `{COMMAND}` lo borra");
        }
    }
}

/// Borra `path`, sea una carpeta con lo que tenga dentro, un archivo o un
/// enlace. Que no exista no es un error.
pub fn remove(path: &Path) -> Result<(), String> {
    let result = match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => fs::remove_dir_all(path),
        // Un enlace a una carpeta se borra en Windows como una carpeta vacía.
        Ok(_) => fs::remove_file(path).or_else(|_| fs::remove_dir(path)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    };
    result.map_err(|error| format!("no se pudo borrar {}: {error}", path.display()))
}

/// Mueve `from` a `to`, que no puede existir, con unos cuantos intentos (ver
/// `RENAME_ATTEMPTS`). Dentro de un mismo disco es un cambio de nombre: o se
/// hace entero o no se hace.
pub fn rename(from: &Path, to: &Path) -> Result<(), String> {
    retry(RENAME_ATTEMPTS, RENAME_PAUSE, || fs::rename(from, to)).map_err(|error| {
        format!(
            "no se pudo mover {} a {}: {error}",
            from.display(),
            to.display()
        )
    })
}

/// Ejecuta `action` hasta que acabe bien, como mucho `attempts` veces y
/// esperando `pause` entre una y la siguiente. Devuelve el último error.
fn retry<T, E>(
    attempts: u32,
    pause: Duration,
    mut action: impl FnMut() -> Result<T, E>,
) -> Result<T, E> {
    let mut attempt = 1;
    loop {
        match action() {
            Ok(value) => return Ok(value),
            Err(error) if attempt >= attempts => return Err(error),
            Err(_) => {
                attempt += 1;
                thread::sleep(pause);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::native_tools::Signature;
    use crate::testing::{TempFolder, link_folder};

    // ---------------------------------------------------------------
    // Herramientas de mentira: ni red ni PowerShell
    // ---------------------------------------------------------------

    /// La dirección del archivo de la biblioteca de prueba.
    const URL: &str = "https://api.nuget.org/prueba/1.2.3/prueba.zip";

    /// Un archivo comprimido de mentira: la lista de sus entradas, cada una
    /// con su nombre y su contenido, escrita como JSON.
    fn archive(entries: &[(&str, &str)]) -> Vec<u8> {
        serde_json::to_vec(entries).unwrap()
    }

    /// Las entradas de un archivo comprimido de mentira.
    fn unpack(path: &Path) -> Result<Vec<(String, String)>, String> {
        let bytes = fs::read(path).map_err(|error| error.to_string())?;
        serde_json::from_slice(&bytes).map_err(|error| error.to_string())
    }

    fn valid_signature(organization: &str) -> Signature {
        Signature {
            status: "Valid".to_owned(),
            subject: Some(format!("CN={organization}, O={organization}, C=US")),
        }
    }

    /// Herramientas que no salen de este proceso y apuntan lo que se les
    /// pide.
    #[derive(Default)]
    struct FakeTools {
        /// Lo que contesta cada dirección. La que no está, falla.
        served: HashMap<String, Vec<u8>>,
        /// La firma de cada archivo, por su nombre. El que no está, sin
        /// firma.
        signatures: HashMap<String, Signature>,
        /// Lo pedido, en orden.
        downloads: Vec<(String, u64)>,
        listed: Vec<PathBuf>,
        extracted: Vec<Vec<Extraction>>,
        signature_checks: Vec<String>,
    }

    impl FakeTools {
        /// Unas que sirven `bytes` en `URL` y dan por firmados por Microsoft
        /// los dos binarios de la biblioteca de prueba.
        fn serving(bytes: &[u8]) -> Self {
            let mut tools = Self::default();
            tools.served.insert(URL.to_owned(), bytes.to_vec());
            for name in ["prueba.dll", "prueba.exe"] {
                tools
                    .signatures
                    .insert(name.to_owned(), valid_signature(MICROSOFT));
            }
            tools
        }

        /// Cuántas veces se llamó a cualquiera de las cuatro.
        fn calls(&self) -> usize {
            self.downloads.len()
                + self.listed.len()
                + self.extracted.len()
                + self.signature_checks.len()
        }
    }

    impl Tools for FakeTools {
        fn download(&mut self, url: &str, limit: u64) -> Result<Vec<u8>, String> {
            self.downloads.push((url.to_owned(), limit));
            self.served
                .get(url)
                .cloned()
                .ok_or_else(|| "sin red, de mentira".to_owned())
        }

        fn entries(&mut self, archive: &Path) -> Result<Vec<String>, String> {
            self.listed.push(archive.to_path_buf());
            Ok(unpack(archive)?.into_iter().map(|(name, _)| name).collect())
        }

        fn extract(
            &mut self,
            archive: &Path,
            root: &Path,
            plan: &[Extraction],
        ) -> Result<(), String> {
            self.extracted.push(plan.to_vec());
            let entries = unpack(archive)?;
            for item in plan {
                // Ni con el código que se prueba roto escriben fuera de su
                // carpeta: un destino con unidad iría a parar a la carpeta
                // desde la que se ejecutan los tests.
                let escapes =
                    |part: &str| part.is_empty() || part == ".." || part.contains([':', '\\']);
                if item.to.split('/').any(escapes) {
                    return Err(format!(
                        "las herramientas de mentira no escriben en `{}`",
                        item.to
                    ));
                }
                let (_, contents) = entries
                    .iter()
                    .find(|(name, _)| *name == item.entry)
                    .ok_or("falta la entrada")?;
                // Como la de verdad: no crea carpetas ni sobrescribe.
                let mut file = fs::File::create_new(join(root, &item.to))
                    .map_err(|error| format!("{}: {error}", item.to))?;
                io::Write::write_all(&mut file, contents.as_bytes())
                    .map_err(|error| error.to_string())?;
            }
            Ok(())
        }

        fn signature(&mut self, file: &Path) -> Result<Signature, String> {
            let name = file.file_name().unwrap().to_string_lossy().into_owned();
            let found = self.signatures.get(&name).cloned();
            self.signature_checks.push(name);
            Ok(found.unwrap_or(Signature {
                status: "NotSigned".to_owned(),
                subject: None,
            }))
        }
    }

    /// Las entradas del archivo de la biblioteca de prueba: lo que se saca,
    /// una carpeta y dos archivos que no se piden.
    const ENTRIES: [(&str, &str); 6] = [
        ("paquete/", ""),
        ("paquete/bin/prueba.dll", "la dll"),
        ("paquete/prueba.exe", "el ejecutable"),
        ("paquete/LICENSE", "la licencia"),
        ("paquete/bin/prueba.pdb", "no se pide"),
        ("paquete/README.md", "tampoco"),
    ];

    /// Una biblioteca de prueba que saca tres archivos del archivo de
    /// entradas `entries`, con los hashes de lo que hay en él, y ese archivo.
    fn library_from(entries: &[(&str, &str)]) -> (Library, Vec<u8>) {
        let bytes = archive(entries);
        let file = |entry: &str, to, signer| {
            let contents = entries
                .iter()
                .find(|(name, _)| *name == entry)
                .map_or("", |(_, contents)| *contents);
            File {
                entry: entry.to_owned(),
                to,
                sha256: sha256_hex(contents.as_bytes()).leak(),
                signer,
            }
        };
        let library = Library {
            name: "prueba",
            version: "1.2.3",
            folder: "prueba-1.2.3",
            archive: Archive {
                file_name: "prueba.zip",
                url: URL,
                size: bytes.len() as u64,
                hash: Pinned::Sha256Hex(sha256_hex(&bytes).leak()),
            },
            files: vec![
                file("paquete/bin/prueba.dll", "bin/prueba.dll", Some(MICROSOFT)),
                file("paquete/prueba.exe", "prueba.exe", Some(MICROSOFT)),
                file("paquete/LICENSE", "LICENSE", None),
            ],
        };
        (library, bytes)
    }

    /// La biblioteca de prueba y su archivo.
    fn sample() -> (Library, Vec<u8>) {
        library_from(&ENTRIES)
    }

    /// Todo lo que hay bajo `folder`, con `/`, ordenado; las carpetas, con
    /// una barra al final. Vacío si `folder` no existe.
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
        found.sort();
        found
    }

    /// Lo que queda en `target/native/` con la biblioteca de prueba
    /// instalada, y nada más.
    const INSTALLED: [&str; 6] = [
        "prueba-1.2.3/",
        "prueba-1.2.3/LICENSE",
        "prueba-1.2.3/VERSION.txt",
        "prueba-1.2.3/bin/",
        "prueba-1.2.3/bin/prueba.dll",
        "prueba-1.2.3/prueba.exe",
    ];

    /// Una carpeta temporal y, dentro, el `target/native` de un repositorio
    /// que todavía no ha compilado nada: no existe.
    fn empty_root(label: &str) -> (TempFolder, PathBuf) {
        let folder = TempFolder::new(&format!("native-{label}"));
        let root = directory(folder.path());
        (folder, root)
    }

    /// Lo mismo, con la biblioteca de prueba ya instalada.
    fn installed_root(label: &str) -> (TempFolder, PathBuf, Library, Vec<u8>) {
        let (folder, root) = empty_root(label);
        let (library, bytes) = sample();
        fetch(
            &root,
            std::slice::from_ref(&library),
            &mut FakeTools::serving(&bytes),
        )
        .unwrap();
        assert_eq!(tree(&root), INSTALLED);
        (folder, root, library, bytes)
    }

    // ---------------------------------------------------------------
    // La instalación
    // ---------------------------------------------------------------

    #[test]
    fn la_primera_ejecucion_descarga_comprueba_e_instala() {
        let (_folder, root) = empty_root("primera");
        let (library, bytes) = sample();
        let mut tools = FakeTools::serving(&bytes);

        assert_eq!(state(&root.join("prueba-1.2.3"), &library), State::Missing);
        fetch(&root, std::slice::from_ref(&library), &mut tools).unwrap();

        // Solo lo que se nombra, cada cosa en su sitio; ni el archivo
        // descargado ni la carpeta de trabajo.
        assert_eq!(tree(&root), INSTALLED);
        let folder = root.join("prueba-1.2.3");
        assert_eq!(fs::read(folder.join("bin/prueba.dll")).unwrap(), b"la dll");
        assert_eq!(
            fs::read(folder.join("prueba.exe")).unwrap(),
            b"el ejecutable"
        );
        assert_eq!(fs::read(folder.join("LICENSE")).unwrap(), b"la licencia");
        assert_eq!(state(&folder, &library), State::Ready);

        // Una descarga, de la dirección fijada y con su tamaño como máximo.
        assert_eq!(tools.downloads, [(URL.to_owned(), bytes.len() as u64)]);
        // Lo descargado se abrió en la carpeta de trabajo, no en el sitio
        // final.
        assert_eq!(tools.listed, [root.join("prueba-1.2.3.tmp/prueba.zip")]);
        // Se sacó lo que nombra la biblioteca y nada más.
        let wanted: Vec<(&str, &str)> = tools.extracted[0]
            .iter()
            .map(|item| (item.entry.as_str(), item.to.as_str()))
            .collect();
        assert_eq!(
            wanted,
            [
                ("paquete/bin/prueba.dll", "bin/prueba.dll"),
                ("paquete/prueba.exe", "prueba.exe"),
                ("paquete/LICENSE", "LICENSE"),
            ]
        );
        assert_eq!(tools.extracted.len(), 1);
        // La firma, solo de los archivos que la exigen.
        assert_eq!(tools.signature_checks, ["prueba.dll", "prueba.exe"]);
    }

    #[test]
    fn version_txt_apunta_la_version_el_origen_y_los_hashes() {
        let (_folder, root, library, bytes) = installed_root("version");

        let text = fs::read_to_string(root.join("prueba-1.2.3/VERSION.txt")).unwrap();

        let expected = format!(
            "prueba 1.2.3\norigen: {URL}\nsha256: {}\nsha256 de cada archivo:\n{}  \
             bin/prueba.dll\n{}  prueba.exe\n{}  LICENSE\n",
            sha256_hex(&bytes),
            sha256_hex(b"la dll"),
            sha256_hex(b"el ejecutable"),
            sha256_hex(b"la licencia"),
        );
        assert_eq!(text, expected);
        assert_eq!(declared_version(&text), Some(("prueba", "1.2.3")));
        assert_eq!(text, version_text(&library));
    }

    /// Herramientas a las que no se debe llamar: apuntan la llamada y fallan.
    #[derive(Default)]
    struct Forbidden {
        calls: Vec<&'static str>,
    }

    impl Tools for Forbidden {
        fn download(&mut self, _: &str, _: u64) -> Result<Vec<u8>, String> {
            self.calls.push("download");
            Err("no se debía descargar".to_owned())
        }

        fn entries(&mut self, _: &Path) -> Result<Vec<String>, String> {
            self.calls.push("entries");
            Err("no se debía listar".to_owned())
        }

        fn extract(&mut self, _: &Path, _: &Path, _: &[Extraction]) -> Result<(), String> {
            self.calls.push("extract");
            Err("no se debía sacar nada".to_owned())
        }

        fn signature(&mut self, _: &Path) -> Result<Signature, String> {
            self.calls.push("signature");
            Err("no se debía mirar la firma".to_owned())
        }
    }

    #[test]
    fn la_segunda_ejecucion_no_descarga_ni_llama_a_ninguna_herramienta() {
        let (_folder, root, library, _) = installed_root("segunda");
        let before = fs::metadata(root.join("prueba-1.2.3/prueba.exe"))
            .unwrap()
            .modified()
            .unwrap();
        let mut tools = Forbidden::default();

        assert_eq!(
            fetch(&root, std::slice::from_ref(&library), &mut tools),
            Ok(())
        );

        assert!(tools.calls.is_empty(), "{:?}", tools.calls);
        // Y lo instalado no se tocó.
        assert_eq!(tree(&root), INSTALLED);
        let after = fs::metadata(root.join("prueba-1.2.3/prueba.exe"))
            .unwrap()
            .modified()
            .unwrap();
        assert_eq!(before, after);
    }

    #[test]
    fn cada_biblioteca_se_mira_por_separado() {
        let (_folder, root, library, bytes) = installed_root("separado");
        // Otra biblioteca, que no está, junto a la que sí.
        let (mut other, _) = sample();
        other.name = "otra";
        other.folder = "otra-1.2.3";
        let mut tools = FakeTools::serving(&bytes);

        fetch(&root, &[library, other], &mut tools).unwrap();

        // Solo se descargó la que faltaba.
        assert_eq!(tools.downloads.len(), 1);
        assert!(tree(&root).contains(&"otra-1.2.3/prueba.exe".to_owned()));
        assert!(tree(&root).contains(&"prueba-1.2.3/prueba.exe".to_owned()));
    }

    #[test]
    fn un_hash_que_no_cuadra_descarta_lo_bajado_y_no_deja_nada() {
        let (_folder, root) = empty_root("hash-malo");
        let (library, bytes) = sample();
        // Del mismo tamaño, con un byte cambiado.
        let mut tampered = bytes.clone();
        let last = tampered.len() - 3;
        tampered[last] ^= 1;
        let mut tools = FakeTools::serving(&tampered);

        let error = fetch(&root, std::slice::from_ref(&library), &mut tools).unwrap_err();

        assert!(error.contains("no es el archivo fijado"), "{error}");
        assert!(error.contains("SHA-256"), "{error}");
        assert!(error.contains(&sha256_hex(&bytes)), "{error}");
        assert!(error.contains(&sha256_hex(&tampered)), "{error}");
        // Ni se escribió ni se abrió: no queda nada, ni la carpeta.
        assert!(!root.exists());
        assert_eq!(tools.calls(), 1);
    }

    #[test]
    fn un_tamano_que_no_cuadra_descarta_lo_bajado() {
        let (library, bytes) = sample();
        for (label, served) in [
            ("corto", bytes[..bytes.len() - 1].to_vec()),
            ("largo", [&bytes[..], b" "].concat()),
            ("vacio", Vec::new()),
            // Lo que contestaría un servidor que redirige o un portal.
            ("otro", b"<html>Moved</html>".to_vec()),
        ] {
            let (_folder, root) = empty_root(&format!("tamano-{label}"));
            let mut tools = FakeTools::serving(&served);

            let error = fetch(&root, std::slice::from_ref(&library), &mut tools).unwrap_err();

            assert!(error.contains("no es el archivo fijado"), "{error}");
            let sizes = format!(
                "tiene {} bytes y se esperaban {}",
                served.len(),
                bytes.len()
            );
            assert!(error.contains(&sizes), "{error}");
            assert!(!root.exists());
            assert_eq!(tools.calls(), 1);
        }
    }

    #[test]
    fn si_la_descarga_falla_no_queda_nada() {
        let (_folder, root) = empty_root("sin-red");
        let (library, _) = sample();
        let mut tools = FakeTools::default();

        let error = fetch(&root, std::slice::from_ref(&library), &mut tools).unwrap_err();

        assert_eq!(error, "prueba 1.2.3: sin red, de mentira");
        assert!(!root.exists());
    }

    #[test]
    fn una_direccion_no_admitida_no_se_pide() {
        for url in [
            "http://api.nuget.org/prueba/1.2.3/prueba.zip",
            "https://example.com/prueba/1.2.3/prueba.zip",
            "https://api.nuget.org/prueba/../prueba.zip",
        ] {
            let (_folder, root) = empty_root("direccion");
            let (mut library, bytes) = sample();
            library.archive.url = url;
            let mut tools = FakeTools::serving(&bytes);
            tools.served.insert(url.to_owned(), bytes);

            let error = fetch(&root, std::slice::from_ref(&library), &mut tools).unwrap_err();

            assert!(error.contains("no se pide"), "{error}");
            assert_eq!(tools.calls(), 0);
            assert!(!root.exists());
        }
    }

    #[test]
    fn una_entrada_con_mala_ruta_hace_rechazar_el_archivo_entero() {
        for bad in [
            "../fuera.dll",
            "paquete/../../fuera.dll",
            "/fuera.dll",
            "\\fuera.dll",
            "C:/fuera.dll",
            "C:\\fuera.dll",
            "paquete\\..\\..\\fuera.dll",
        ] {
            let (_folder, root) = empty_root("entrada-mala");
            // El archivo trae todo lo que se pide y, además, la entrada
            // mala, que no se pide. Su hash es el fijado.
            let mut entries = ENTRIES.to_vec();
            entries.push((bad, "fuera"));
            let (library, bytes) = library_from(&entries);
            let mut tools = FakeTools::serving(&bytes);

            let error = fetch(&root, std::slice::from_ref(&library), &mut tools).unwrap_err();

            assert!(error.contains("una entrada que no se admite"), "{error}");
            assert!(error.contains("No se saca nada"), "{error}");
            // No se sacó nada, y no queda nada.
            assert!(tools.extracted.is_empty());
            assert!(tools.signature_checks.is_empty());
            assert!(tree(&root).is_empty(), "{:?}", tree(&root));
        }
    }

    #[test]
    fn una_entrada_pedida_que_falta_o_se_repite_no_se_instala() {
        let without: Vec<(&str, &str)> = ENTRIES
            .into_iter()
            .filter(|(name, _)| *name != "paquete/prueba.exe")
            .collect();
        let mut repeated = ENTRIES.to_vec();
        repeated.push(("paquete/prueba.exe", "otro ejecutable"));
        // Con otras mayúsculas no es la misma entrada.
        let mut renamed = without.clone();
        renamed.push(("paquete/PRUEBA.EXE", "el ejecutable"));

        for (label, entries, count) in [
            ("falta", without, 0),
            ("repetida", repeated, 2),
            ("mayusculas", renamed, 0),
        ] {
            let (_folder, root) = empty_root(&format!("entrada-{label}"));
            let (library, bytes) = library_from(&entries);
            let mut tools = FakeTools::serving(&bytes);

            let error = fetch(&root, std::slice::from_ref(&library), &mut tools).unwrap_err();

            let expected = format!("trae {count} entradas llamadas `paquete/prueba.exe`");
            assert!(error.contains(&expected), "{error}");
            assert!(tools.extracted.is_empty());
            assert!(tree(&root).is_empty(), "{:?}", tree(&root));
        }
    }

    #[test]
    fn un_archivo_sacado_que_no_es_el_fijado_no_se_instala() {
        let (_folder, root) = empty_root("sacado-malo");
        let (mut library, bytes) = sample();
        // El hash del archivo descargado cuadra, pero el fijado para uno de
        // los que se sacan es otro.
        library.files[1].sha256 = sha256_hex(b"otro ejecutable").leak();
        let mut tools = FakeTools::serving(&bytes);

        let error = fetch(&root, std::slice::from_ref(&library), &mut tools).unwrap_err();

        assert!(error.contains("no es lo fijado y no se instala"), "{error}");
        // Dice qué archivo, qué hash da y cuál se esperaba.
        let detail = format!(
            "`prueba.exe`: su SHA-256 es `{}` y se esperaba `{}`",
            sha256_hex(b"el ejecutable"),
            sha256_hex(b"otro ejecutable")
        );
        assert!(error.contains(&detail), "{error}");
        // Ni se llegó a mirar la firma, ni queda nada.
        assert!(tools.signature_checks.is_empty());
        assert!(tree(&root).is_empty(), "{:?}", tree(&root));
    }

    #[test]
    fn una_firma_que_no_vale_no_se_instala() {
        let other = valid_signature("Otra Empresa");
        let mismatch = Signature {
            status: "HashMismatch".to_owned(),
            ..valid_signature(MICROSOFT)
        };
        for (label, signature, expected) in [
            ("sin-firma", None, "la firma no es válida"),
            ("de-otro", Some(other), "no es de `Microsoft Corporation`"),
            ("alterado", Some(mismatch), "`HashMismatch`"),
        ] {
            let (_folder, root) = empty_root(&format!("firma-{label}"));
            let (library, bytes) = sample();
            let mut tools = FakeTools::serving(&bytes);
            // La DLL sigue bien firmada: basta un archivo para no instalar.
            match signature {
                Some(signature) => tools.signatures.insert("prueba.exe".to_owned(), signature),
                None => tools.signatures.remove("prueba.exe"),
            };

            let error = fetch(&root, std::slice::from_ref(&library), &mut tools).unwrap_err();

            assert!(error.contains("`prueba.exe` no se instala"), "{error}");
            assert!(error.contains(expected), "{error}");
            assert!(tree(&root).is_empty(), "{:?}", tree(&root));
        }
    }

    #[test]
    fn un_destino_que_sale_de_la_carpeta_no_se_instala() {
        for to in [
            "../fuera.dll",
            "/fuera.dll",
            "C:/fuera.dll",
            "bin\\fuera.dll",
        ] {
            let (_folder, root) = empty_root("destino");
            let (mut library, bytes) = sample();
            library.files[0].to = to;
            let mut tools = FakeTools::serving(&bytes);

            let error = fetch(&root, std::slice::from_ref(&library), &mut tools).unwrap_err();

            assert!(error.contains("no se puede dejar un archivo en"), "{error}");
            // Antes de pedir nada.
            assert_eq!(tools.calls(), 0);
            assert!(!root.exists());
        }
    }

    #[test]
    fn una_carpeta_de_trabajo_de_una_ejecucion_cortada_se_sustituye() {
        let (_folder, root) = empty_root("cortada");
        let (library, bytes) = sample();
        // Lo que dejaría una ejecución cortada a medias: la carpeta de
        // trabajo con el archivo y parte de lo sacado. El sitio final, vacío.
        let work = root.join("prueba-1.2.3.tmp");
        fs::create_dir_all(work.join("contenido/bin")).unwrap();
        fs::write(work.join("prueba.zip"), b"a medias").unwrap();
        fs::write(work.join("contenido/bin/prueba.dll"), b"a medias").unwrap();
        fs::write(work.join("contenido/prueba.exe"), b"otra cosa").unwrap();

        // Para la comprobación, eso es no tener nada: la carpeta de trabajo
        // no cuenta.
        assert_eq!(state(&root.join("prueba-1.2.3"), &library), State::Missing);
        assert!(check(&root, std::slice::from_ref(&library)).is_err());

        fetch(
            &root,
            std::slice::from_ref(&library),
            &mut FakeTools::serving(&bytes),
        )
        .unwrap();

        assert_eq!(tree(&root), INSTALLED);
        assert_eq!(state(&root.join("prueba-1.2.3"), &library), State::Ready);
    }

    #[test]
    fn una_carpeta_de_trabajo_huerfana_se_borra_aunque_la_biblioteca_este_bien() {
        // Lo que queda si una ejecución se corta justo después de instalar, o
        // si no pudo borrar su carpeta de trabajo: la biblioteca, bien, y al
        // lado la carpeta de trabajo, con el archivo descargado y lo que
        // había antes. O un archivo suelto con ese nombre.
        type Leftover = fn(&Path);
        let cases: [(&str, Leftover); 2] = [
            ("carpeta", |work| {
                fs::create_dir_all(work.join("anterior/bin")).unwrap();
                fs::write(work.join("prueba.zip"), b"el archivo descargado").unwrap();
                fs::write(work.join("anterior/bin/prueba.dll"), b"la de antes").unwrap();
            }),
            ("archivo", |work| {
                fs::write(work, b"no soy una carpeta").unwrap()
            }),
        ];
        for (label, leave) in cases {
            let (_folder, root, library, _) = installed_root(&format!("huerfana-{label}"));
            let work = root.join("prueba-1.2.3.tmp");
            leave(&work);

            // `--check` solo mira: ni la cuenta como un problema ni la borra.
            assert_eq!(check(&root, std::slice::from_ref(&library)), Ok(()));
            assert!(fs::symlink_metadata(&work).is_ok(), "{label}");

            let mut tools = Forbidden::default();
            assert_eq!(
                fetch(&root, std::slice::from_ref(&library), &mut tools),
                Ok(())
            );

            // No queda más que lo instalado, y no hizo falta ninguna
            // herramienta.
            assert_eq!(tree(&root), INSTALLED, "{label}");
            assert!(tools.calls.is_empty(), "{label}: {:?}", tools.calls);
            assert_eq!(state(&root.join("prueba-1.2.3"), &library), State::Ready);
        }
    }

    /// Solo en Windows, que es donde un archivo abierto sin compartir no se
    /// puede borrar: es lo que le pasa a la carpeta de trabajo mientras un
    /// antivirus mira lo que hay en ella.
    #[cfg(windows)]
    #[test]
    fn una_carpeta_de_trabajo_que_no_se_puede_borrar_es_un_aviso_si_la_biblioteca_esta_bien() {
        use std::os::windows::fs::OpenOptionsExt;

        let (_folder, root, library, _) = installed_root("huerfana-ocupada");
        let work = root.join("prueba-1.2.3.tmp");
        fs::create_dir(&work).unwrap();
        let held = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(work.join("ocupado.zip"))
            .unwrap();

        // No es un error: la biblioteca está bien y de esa carpeta no lee
        // nadie.
        let mut tools = Forbidden::default();
        assert_eq!(
            fetch(&root, std::slice::from_ref(&library), &mut tools),
            Ok(())
        );
        assert!(tools.calls.is_empty(), "{:?}", tools.calls);
        assert!(work.join("ocupado.zip").exists());
        assert_eq!(state(&root.join("prueba-1.2.3"), &library), State::Ready);

        // Con el archivo ya cerrado, la siguiente ejecución la borra.
        drop(held);
        assert_eq!(
            fetch(&root, std::slice::from_ref(&library), &mut tools),
            Ok(())
        );
        assert_eq!(tree(&root), INSTALLED);
        assert!(tools.calls.is_empty(), "{:?}", tools.calls);
    }

    // ---------------------------------------------------------------
    // Lo instalado que no cuadra
    // ---------------------------------------------------------------

    /// Estropea de una forma la carpeta instalada `folder` y devuelve lo que
    /// tiene que decir de ella la comprobación.
    type Damage = fn(&Path) -> String;

    const DAMAGES: [(&str, Damage); 12] = [
        ("cambiado", |folder| {
            fs::write(folder.join("bin/prueba.dll"), b"otra dll").unwrap();
            format!(
                "`bin/prueba.dll`: su SHA-256 es `{}` y se esperaba `{}`",
                sha256_hex(b"otra dll"),
                sha256_hex(b"la dll")
            )
        }),
        ("recortado", |folder| {
            fs::write(folder.join("prueba.exe"), b"").unwrap();
            format!("`prueba.exe`: su SHA-256 es `{}`", sha256_hex(b""))
        }),
        ("borrado", |folder| {
            fs::remove_file(folder.join("LICENSE")).unwrap();
            "`LICENSE`: falta".to_owned()
        }),
        ("carpeta-por-archivo", |folder| {
            fs::remove_file(folder.join("prueba.exe")).unwrap();
            fs::create_dir(folder.join("prueba.exe")).unwrap();
            "`prueba.exe`: no es un archivo normal".to_owned()
        }),
        ("sobra-archivo", |folder| {
            fs::write(folder.join("bin/otra.dll"), b"colada").unwrap();
            "sobra `bin/otra.dll`".to_owned()
        }),
        ("sobra-carpeta", |folder| {
            fs::create_dir_all(folder.join("mas/cosas")).unwrap();
            fs::write(folder.join("mas/cosas/otra.dll"), b"colada").unwrap();
            "sobra la carpeta `mas`".to_owned()
        }),
        ("sin-version", |folder| {
            fs::remove_file(folder.join("VERSION.txt")).unwrap();
            "`VERSION.txt`: falta".to_owned()
        }),
        ("otra-version", |folder| {
            let text = fs::read_to_string(folder.join("VERSION.txt")).unwrap();
            fs::write(folder.join("VERSION.txt"), text.replace("1.2.3", "1.2.4")).unwrap();
            "`VERSION.txt` dice `prueba 1.2.4` y se esperaba `prueba 1.2.3`".to_owned()
        }),
        ("version-de-windows", |folder| {
            // Con los finales de línea de Windows ya no es lo que se escribió.
            let text = fs::read_to_string(folder.join("VERSION.txt")).unwrap();
            fs::write(folder.join("VERSION.txt"), text.replace('\n', "\r\n")).unwrap();
            "`VERSION.txt` nombra la versión esperada, pero no lleva".to_owned()
        }),
        ("version-vacia", |folder| {
            fs::write(folder.join("VERSION.txt"), b"").unwrap();
            "`VERSION.txt` no empieza por el nombre y la versión".to_owned()
        }),
        ("vaciada", |folder| {
            // Lo que deja la caché del CI: las carpetas, sin sus archivos.
            fs::remove_file(folder.join("bin/prueba.dll")).unwrap();
            fs::remove_file(folder.join("prueba.exe")).unwrap();
            fs::remove_file(folder.join("LICENSE")).unwrap();
            fs::remove_file(folder.join("VERSION.txt")).unwrap();
            "`bin/prueba.dll`: falta".to_owned()
        }),
        ("archivo-por-carpeta", |folder| {
            fs::remove_dir_all(folder).unwrap();
            fs::write(folder, b"no soy una carpeta").unwrap();
            "no es una carpeta normal".to_owned()
        }),
    ];

    #[test]
    fn lo_instalado_que_no_cuadra_se_dice_y_se_vuelve_a_bajar() {
        for (label, damage) in DAMAGES {
            let (_folder, root, library, bytes) = installed_root(&format!("roto-{label}"));
            let folder = root.join("prueba-1.2.3");

            let expected = damage(&folder);

            // La comprobación lo dice...
            let State::Broken(problems) = state(&folder, &library) else {
                panic!("{label}: no se notó");
            };
            assert!(
                problems.iter().any(|problem| problem.contains(&expected)),
                "{label}: {problems:?}"
            );
            // ... `--check` falla con ello y dice qué ejecutar...
            let error = check(&root, std::slice::from_ref(&library)).unwrap_err();
            assert!(error.contains(&expected), "{label}: {error}");
            assert!(error.contains("`cargo xtask fetch-native`"), "{error}");
            // ... y `fetch-native` la vuelve a bajar y la deja bien.
            let mut tools = FakeTools::serving(&bytes);
            fetch(&root, std::slice::from_ref(&library), &mut tools).unwrap();
            assert_eq!(tools.downloads.len(), 1, "{label}");
            assert_eq!(tree(&root), INSTALLED, "{label}");
            assert_eq!(state(&folder, &library), State::Ready, "{label}");
        }
    }

    #[test]
    fn todos_los_problemas_de_lo_instalado_salen_a_la_vez() {
        let (_folder, root, library, _) = installed_root("varios");
        let folder = root.join("prueba-1.2.3");
        fs::write(folder.join("bin/prueba.dll"), b"otra dll").unwrap();
        fs::remove_file(folder.join("LICENSE")).unwrap();
        fs::write(folder.join("colado.txt"), b"colado").unwrap();

        let State::Broken(problems) = state(&folder, &library) else {
            panic!("no se notó");
        };

        assert_eq!(problems.len(), 3, "{problems:?}");
    }

    #[test]
    fn si_volver_a_bajar_falla_lo_que_habia_no_pasa_por_bueno() {
        let (_folder, root, library, bytes) = installed_root("rebajar-falla");
        let folder = root.join("prueba-1.2.3");
        fs::write(folder.join("prueba.exe"), b"otro ejecutable").unwrap();
        // Esta vez lo que llega no es lo fijado.
        let mut tampered = bytes.clone();
        tampered[5] ^= 1;

        let error = fetch(
            &root,
            std::slice::from_ref(&library),
            &mut FakeTools::serving(&tampered),
        )
        .unwrap_err();

        assert!(error.contains("no es el archivo fijado"), "{error}");
        // Sigue estropeado y a la vista: ni se dio por bueno ni se cambió.
        assert!(matches!(state(&folder, &library), State::Broken(_)));
        assert_eq!(
            fs::read(folder.join("prueba.exe")).unwrap(),
            b"otro ejecutable"
        );
        assert_eq!(tree(&root), INSTALLED);
    }

    // ---------------------------------------------------------------
    // Los enlaces. Son siempre a una carpeta, que es el que se crea sin
    // permisos especiales en todos los sistemas: una unión en Windows y un
    // enlace simbólico en los demás (ver `link_folder`).
    // ---------------------------------------------------------------

    #[test]
    fn un_enlace_en_lo_instalado_no_pasa_por_bueno_y_lo_enlazado_no_se_toca() {
        // Qué se cambia por un enlace a sí mismo, y lo que dice de ello la
        // comprobación: la carpeta de la biblioteca o una de las de dentro.
        for (label, replaced, expected) in [
            ("carpeta", None, "no es una carpeta normal"),
            ("subcarpeta", Some("bin"), "sobra `bin`, que es un enlace"),
        ] {
            let (temp, root, library, bytes) = installed_root(&format!("enlace-{label}"));
            let folder = root.join("prueba-1.2.3");
            // Lo de verdad se aparta, fuera de `target/native`, y en su sitio
            // queda un enlace que lleva a ello: por el enlace se lee lo mismo
            // que antes, byte a byte.
            let place = replaced.map_or(folder.clone(), |name| folder.join(name));
            let aside = temp.path().join("aparte");
            fs::rename(&place, &aside).unwrap();
            link_folder(&aside, &place);
            let kept = tree(&aside);
            assert!(!kept.is_empty(), "{label}");
            assert_eq!(
                fs::read(folder.join("bin/prueba.dll")).unwrap(),
                b"la dll",
                "{label}"
            );

            // La comprobación lo dice...
            let State::Broken(problems) = state(&folder, &library) else {
                panic!("{label}: no se notó");
            };
            assert!(
                problems.iter().any(|problem| problem.contains(expected)),
                "{label}: {problems:?}"
            );
            let error = check(&root, std::slice::from_ref(&library)).unwrap_err();
            assert!(error.contains(expected), "{label}: {error}");

            // ... y `fetch-native` la vuelve a bajar: quedan carpetas de
            // verdad...
            let mut tools = FakeTools::serving(&bytes);
            fetch(&root, std::slice::from_ref(&library), &mut tools).unwrap();
            assert_eq!(tools.downloads.len(), 1, "{label}");
            assert_eq!(tree(&root), INSTALLED, "{label}");
            assert_eq!(state(&folder, &library), State::Ready, "{label}");
            assert!(fs::symlink_metadata(&place).unwrap().is_dir(), "{label}");
            // ... y lo enlazado sigue entero: se quitó el enlace, no lo que
            // había detrás.
            assert_eq!(tree(&aside), kept, "{label}");
        }
    }

    #[test]
    fn un_enlace_roto_donde_iba_un_archivo_no_es_un_archivo_que_falta() {
        let (temp, root, library, bytes) = installed_root("enlace-roto");
        let folder = root.join("prueba-1.2.3");
        // Donde iba un archivo queda un enlace a una carpeta que ya no
        // existe.
        let place = folder.join("prueba.exe");
        let aside = temp.path().join("aparte");
        fs::create_dir(&aside).unwrap();
        fs::remove_file(&place).unwrap();
        link_folder(&aside, &place);
        fs::remove_dir(&aside).unwrap();

        // El enlace sigue ahí aunque no lleve a ningún sitio: se mira lo que
        // hay en la carpeta, no adónde lleva.
        let State::Broken(problems) = state(&folder, &library) else {
            panic!("no se notó");
        };
        assert_eq!(
            problems,
            [
                "`prueba.exe`: no es un archivo normal",
                "sobra `prueba.exe`, que es un enlace"
            ]
        );

        // Y se sustituye como todo lo demás.
        let mut tools = FakeTools::serving(&bytes);
        fetch(&root, std::slice::from_ref(&library), &mut tools).unwrap();
        assert_eq!(tree(&root), INSTALLED);
        assert_eq!(state(&folder, &library), State::Ready);
    }

    #[test]
    fn una_carpeta_de_trabajo_que_es_un_enlace_se_quita_sin_tocar_lo_enlazado() {
        // Con la biblioteca en su sitio, que es cuando no se instala nada, y
        // sin ella, que es cuando hace falta una carpeta de trabajo nueva.
        for installed in [true, false] {
            let (temp, root, library, bytes) = installed_root("enlace-trabajo");
            if !installed {
                fs::remove_dir_all(root.join("prueba-1.2.3")).unwrap();
            }
            let aside = temp.path().join("aparte");
            fs::create_dir_all(aside.join("dentro")).unwrap();
            fs::write(aside.join("dentro/ajeno.txt"), b"no es de fetch-native").unwrap();
            link_folder(&aside, &root.join("prueba-1.2.3.tmp"));
            let kept = tree(&aside);

            let mut tools = FakeTools::serving(&bytes);
            fetch(&root, std::slice::from_ref(&library), &mut tools).unwrap();

            assert_eq!(tools.downloads.len(), usize::from(!installed));
            // El enlace ya no está, y por él no se escribió ni se borró nada.
            assert_eq!(tree(&root), INSTALLED, "{installed}");
            assert_eq!(tree(&aside), kept, "{installed}");
        }
    }

    #[test]
    fn borrar_un_enlace_no_borra_lo_enlazado() {
        let folder = TempFolder::new("native-borrar-enlace");
        let full = folder.path().join("llena");
        fs::create_dir_all(full.join("a")).unwrap();
        fs::write(full.join("a/b.txt"), b"b").unwrap();
        let link = folder.path().join("enlace");

        // Un enlace a una carpeta con cosas: se va el enlace y nada más.
        link_folder(&full, &link);
        assert_eq!(fs::read(link.join("a/b.txt")).unwrap(), b"b");
        assert_eq!(remove(&link), Ok(()));
        assert_eq!(tree(folder.path()), ["llena/", "llena/a/", "llena/a/b.txt"]);

        // Uno que ya no lleva a ningún sitio también se borra: si se quedara,
        // la carpeta de trabajo no se podría crear.
        link_folder(&full, &link);
        fs::remove_dir_all(&full).unwrap();
        assert!(fs::symlink_metadata(&link).is_ok());
        assert_eq!(remove(&link), Ok(()));
        assert!(tree(folder.path()).is_empty(), "{:?}", tree(folder.path()));
    }

    // ---------------------------------------------------------------
    // El modo que solo comprueba
    // ---------------------------------------------------------------

    #[test]
    fn check_falla_si_falta_una_biblioteca_y_dice_que_ejecutar() {
        let (_folder, root) = empty_root("check-falta");
        let (library, _) = sample();

        let error = check(&root, std::slice::from_ref(&library)).unwrap_err();

        assert!(error.contains("falta prueba 1.2.3"), "{error}");
        assert!(
            error.contains("Ejecuta `cargo xtask fetch-native`"),
            "{error}"
        );
        assert!(error.contains("red"), "{error}");
        // Comprobar no crea nada.
        assert!(!root.exists());
    }

    #[test]
    fn check_pasa_con_todo_en_su_sitio_y_no_toca_nada() {
        let (_folder, root, library, _) = installed_root("check-bien");

        assert_eq!(check(&root, std::slice::from_ref(&library)), Ok(()));

        assert_eq!(tree(&root), INSTALLED);
    }

    #[test]
    fn check_cuenta_cada_biblioteca_que_falta() {
        let (_folder, root, library, _) = installed_root("check-varias");
        let (mut second, _) = sample();
        second.name = "segunda";
        second.folder = "segunda-1.2.3";
        let (mut third, _) = sample();
        third.name = "tercera";
        third.folder = "tercera-1.2.3";

        let error = check(&root, &[library, second, third]).unwrap_err();

        assert!(error.contains("(2 problema(s))"), "{error}");
        assert!(error.contains("falta segunda 1.2.3"), "{error}");
        assert!(error.contains("falta tercera 1.2.3"), "{error}");
        assert!(!error.contains("falta prueba"), "{error}");
    }

    // ---------------------------------------------------------------
    // El archivo con la versión
    // ---------------------------------------------------------------

    #[test]
    fn la_version_se_lee_de_la_primera_linea() {
        // Lo que escribe `fetch-native`.
        let text = version_text(&libghostty_vt());
        assert_eq!(declared_version(&text), Some(("libghostty-vt", "1.0.2")));
        let text = version_text(&conpty());
        assert_eq!(declared_version(&text), Some(("ConPTY", "1.25.261109001")));
        // Lo que escribía el guion del prototipo, con finales de Windows.
        let text = "libghostty-vt 1.0.2\r\norigen: https://release.files.ghostty.org/libghostty-vt/1.0.2/ghostty-vt-1.0.2-x86_64-windows-gnu.zip\r\nsha256: f16ec4c167631e7feb24b9793d1f4b8e9b922e959c900dee984b111bb94a8fa8\r\n";
        assert_eq!(declared_version(text), Some(("libghostty-vt", "1.0.2")));
        // Una sola línea, sin salto, con espacios de más o con un nombre de
        // varias palabras.
        assert_eq!(declared_version("a 1"), Some(("a", "1")));
        assert_eq!(declared_version("a 1.0  \n"), Some(("a", "1.0")));
        assert_eq!(declared_version("a   1.0\n"), Some(("a", "1.0")));
        assert_eq!(
            declared_version("la biblioteca 2.0.0-rc.1\nmás\n"),
            Some(("la biblioteca", "2.0.0-rc.1"))
        );
    }

    #[test]
    fn un_archivo_de_version_raro_no_da_version() {
        for text in [
            "",
            "\n",
            "   \n",
            // Solo el nombre, solo la versión, o la versión en otra línea.
            "libghostty-vt\n",
            "1.0.2\n",
            "libghostty-vt\n1.0.2\n",
            " 1.0.2\n",
            // Lo último de la línea no es una versión.
            "libghostty-vt v1.0.2\n",
            "libghostty-vt versión\n",
            "libghostty-vt 1.0.2 final\n",
            "origen: https://release.files.ghostty.org/a.zip\n",
            // La primera línea es otra cosa.
            "\nlibghostty-vt 1.0.2\n",
        ] {
            assert_eq!(declared_version(text), None, "{text:?}");
        }
    }

    #[test]
    fn version_txt_de_libghostty_lleva_lo_que_pedia_la_nota_0004() {
        let text = version_text(&libghostty_vt());
        let lines: Vec<&str> = text.lines().collect();

        // Las tres líneas del guion del prototipo...
        assert_eq!(lines[0], "libghostty-vt 1.0.2");
        assert_eq!(
            lines[1],
            "origen: https://release.files.ghostty.org/libghostty-vt/1.0.2/ghostty-vt-1.0.2-x86_64-windows-gnu.zip"
        );
        assert_eq!(
            lines[2],
            "sha256: f16ec4c167631e7feb24b9793d1f4b8e9b922e959c900dee984b111bb94a8fa8"
        );
        // ... y el SHA-256 de la DLL, que es lo que faltaba (0004:501), con
        // el de los demás archivos.
        assert_eq!(lines[3], "sha256 de cada archivo:");
        assert_eq!(
            lines[4],
            "45e329af07f076808694cb82aea44495a7bf72cba94d7217b288a2b7dedf29f3  bin/ghostty-vt.dll"
        );
        assert_eq!(lines.len(), 4 + 39);
        assert!(text.ends_with(".h\n"));
        // Sin rutas de la máquina: solo lo que se fija en el código.
        assert!(!text.contains('\\'));
        assert!(!text.contains("target"));

        let text = version_text(&conpty());
        assert!(text.starts_with("ConPTY 1.25.261109001\norigen: https://api.nuget.org/"));
        assert!(text.contains("\nsha512: wA6Fbai2mUlsF2J+"), "{text}");
        assert!(
            text.contains(
                "\ne971856f89748dc3b458125e9afdd79b5e9574a7c937676116d3cbbd3b71f492  conpty.dll\n"
            ),
            "{text}"
        );
    }

    // ---------------------------------------------------------------
    // Lo que se fija de las dos bibliotecas de verdad
    // ---------------------------------------------------------------

    fn is_sha256(text: &str) -> bool {
        text.len() == 64
            && text
                .chars()
                .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
    }

    #[test]
    fn se_fijan_el_par_de_conpty_y_libghostty_en_sus_versiones() {
        let libraries = libraries();
        let found: Vec<(&str, &str, &str)> = libraries
            .iter()
            .map(|library| (library.name, library.version, library.folder))
            .collect();

        assert_eq!(
            found,
            [
                ("ConPTY", "1.25.261109001", "conpty-1.25.261109001"),
                ("libghostty-vt", "1.0.2", "ghostty-vt-1.0.2"),
            ]
        );
        for library in &libraries {
            let archive = &library.archive;
            // La versión se repite en la dirección, en el nombre del archivo
            // y en el de la carpeta: en todos es la misma.
            assert!(archive.url.contains(&format!("/{}/", library.version)));
            assert!(archive.file_name.contains(library.version));
            assert!(library.folder.ends_with(&format!("-{}", library.version)));
            // Se pide por HTTPS a uno de los dos hosts, y es el archivo que
            // dice el nombre.
            assert_eq!(allowed_url(archive.url), Ok(()));
            assert!(archive.url.ends_with(&format!("/{}", archive.file_name)));
            // El nombre de la carpeta y el del archivo no llevan separadores.
            for name in [library.folder, archive.file_name] {
                assert_eq!(destination_problem(name), None, "{name}");
                assert!(!name.contains('/'), "{name}");
            }
        }
        // Cada una en su carpeta y de su host.
        assert_ne!(libraries[0].folder, libraries[1].folder);
        assert!(
            libraries[0]
                .archive
                .url
                .starts_with("https://api.nuget.org/")
        );
        assert!(
            libraries[1]
                .archive
                .url
                .starts_with("https://release.files.ghostty.org/")
        );
    }

    #[test]
    fn los_tamanos_y_los_hashes_tienen_la_forma_esperada() {
        let conpty = conpty();
        assert_eq!(conpty.archive.size, 1_763_943);
        let Pinned::Sha512Base64(sha512) = conpty.archive.hash else {
            panic!("{:?}", conpty.archive.hash);
        };
        // 64 bytes en base64: 86 caracteres y dos de relleno.
        assert_eq!(sha512.len(), 88);
        assert!(sha512.ends_with("=="));
        assert!(
            sha512[..86]
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '/')
        );

        let libghostty = libghostty_vt();
        assert_eq!(libghostty.archive.size, 6_811_598);
        let Pinned::Sha256Hex(sha256) = libghostty.archive.hash else {
            panic!("{:?}", libghostty.archive.hash);
        };
        assert!(is_sha256(sha256), "{sha256}");

        for library in [&conpty, &libghostty] {
            for file in &library.files {
                assert!(is_sha256(file.sha256), "{}: {}", file.to, file.sha256);
            }
        }
    }

    #[test]
    fn los_hashes_de_lo_descargado_son_los_de_los_guiones_de_los_prototipos() {
        let root = crate::workspace_root();
        let read = |path: &str| fs::read_to_string(root.join(path)).unwrap();

        // `spikes/s4-conpty/obtener-conpty.ps1` fija el SHA-512 de cada
        // versión del paquete y monta la dirección con su nombre.
        let script = read("spikes/s4-conpty/obtener-conpty.ps1");
        let conpty = conpty();
        let pinned = format!(
            "'{}' = '{}'",
            conpty.version,
            conpty.archive.hash.expected()
        );
        assert!(script.contains(&pinned), "{pinned}");
        assert!(matches!(conpty.archive.hash, Pinned::Sha512Base64(_)));
        assert!(script.contains("$id = 'microsoft.windows.console.conpty'"));
        assert!(script.contains(
            "$url = \"https://api.nuget.org/v3-flatcontainer/$id/$Version/$id.$Version.nupkg\""
        ));
        let id = "microsoft.windows.console.conpty";
        let version = conpty.version;
        assert_eq!(
            conpty.archive.url,
            format!("https://api.nuget.org/v3-flatcontainer/{id}/{version}/{id}.{version}.nupkg")
        );
        // Y de dónde saca los dos binarios.
        for (entry, to) in [
            ("runtimes\\win-x64\\native\\conpty.dll", "conpty.dll"),
            (
                "build\\native\\runtimes\\x64\\OpenConsole.exe",
                "OpenConsole.exe",
            ),
        ] {
            assert!(script.contains(&format!("'{entry}'")), "{entry}");
            let file = conpty.files.iter().find(|file| file.to == to).unwrap();
            assert_eq!(file.entry, entry.replace('\\', "/"));
        }

        // `spikes/s3-vt/obtener-ghostty.ps1` fija el SHA-256 del zip.
        let script = read("spikes/s3-vt/obtener-ghostty.ps1");
        let libghostty = libghostty_vt();
        let pinned = format!(
            "'{}' = '{}'",
            libghostty.version,
            libghostty.archive.hash.expected()
        );
        assert!(script.contains(&pinned), "{pinned}");
        assert!(matches!(libghostty.archive.hash, Pinned::Sha256Hex(_)));
        assert!(script.contains("$nombre = \"ghostty-vt-$Version-x86_64-windows-gnu\""));
        assert!(
            script.contains("$base = \"https://release.files.ghostty.org/libghostty-vt/$Version\"")
        );
        let version = libghostty.version;
        assert_eq!(
            libghostty.archive.url,
            format!(
                "https://release.files.ghostty.org/libghostty-vt/{version}/ghostty-vt-{version}-x86_64-windows-gnu.zip"
            )
        );
        assert_eq!(
            LIBGHOSTTY_VT_PREFIX,
            format!("ghostty-vt-{version}-x86_64-windows-gnu/")
        );
    }

    #[test]
    fn del_paquete_de_conpty_se_sacan_el_par_su_cabecera_y_su_nuspec() {
        let conpty = conpty();
        let found: Vec<(&str, &str, Option<&str>)> = conpty
            .files
            .iter()
            .map(|file| (file.entry.as_str(), file.to, file.signer))
            .collect();

        assert_eq!(
            found,
            [
                (
                    "runtimes/win-x64/native/conpty.dll",
                    "conpty.dll",
                    Some("Microsoft Corporation")
                ),
                (
                    "build/native/runtimes/x64/OpenConsole.exe",
                    "OpenConsole.exe",
                    Some("Microsoft Corporation")
                ),
                ("inc/conpty.h", "conpty.h", None),
                (
                    "Microsoft.Windows.Console.ConPTY.nuspec",
                    "Microsoft.Windows.Console.ConPTY.nuspec",
                    None
                ),
            ]
        );
    }

    #[test]
    fn del_zip_de_libghostty_se_sacan_la_dll_su_biblioteca_la_licencia_y_las_cabeceras() {
        let libghostty = libghostty_vt();
        let files: Vec<&str> = libghostty.files.iter().map(|file| file.to).collect();

        // Ninguna línea de la lista se quedó sin leer.
        assert_eq!(files.len(), LIBGHOSTTY_VT_FILES.lines().count());
        assert_eq!(files.len(), 39);
        assert_eq!(
            files[..4],
            [
                "bin/ghostty-vt.dll",
                "lib/ghostty-vt.lib",
                "LICENSE",
                "include/ghostty/vt.h"
            ]
        );
        let headers: Vec<&&str> = files.iter().filter(|to| to.ends_with(".h")).collect();
        assert_eq!(headers.len(), 36);
        assert!(
            headers
                .iter()
                .all(|to| to.starts_with("include/ghostty/vt"))
        );
        for file in &libghostty.files {
            // Dentro del zip, lo mismo detrás de la carpeta de la versión.
            assert_eq!(file.entry, format!("{LIBGHOSTTY_VT_PREFIX}{}", file.to));
            // La DLL viene sin firma: no se le exige a nadie.
            assert_eq!(file.signer, None);
        }
        // Lo que no se saca.
        for skipped in [".pdb", "-static.lib", ".pc", ".cmake", "README"] {
            assert!(!files.iter().any(|to| to.contains(skipped)), "{skipped}");
        }
    }

    #[test]
    fn los_destinos_no_salen_de_la_carpeta_ni_se_repiten() {
        for library in libraries() {
            let mut destinations = BTreeSet::new();
            let mut entries = BTreeSet::new();
            for file in &library.files {
                assert_eq!(destination_problem(file.to), None, "{}", file.to);
                assert_eq!(entry_problem(&file.entry), None, "{}", file.entry);
                // Sin distinguir mayúsculas, como el disco de Windows.
                assert!(
                    destinations.insert(file.to.to_ascii_lowercase()),
                    "{}",
                    file.to
                );
                assert!(entries.insert(file.entry.as_str()), "{}", file.entry);
                // `VERSION.txt` lo escribe `fetch-native`.
                assert!(!file.to.eq_ignore_ascii_case(VERSION_FILE));
            }
            // Lo que hay que sacar cabe de sobra en una variable de entorno,
            // que es por donde llega a PowerShell (32 767 caracteres).
            let plan: Vec<Extraction> = library
                .files
                .iter()
                .map(|file| Extraction {
                    entry: file.entry.clone(),
                    to: file.to.to_owned(),
                })
                .collect();
            let json = serde_json::to_string(&plan).unwrap();
            assert!(json.len() < 16_000, "{}", json.len());
        }
    }

    // ---------------------------------------------------------------
    // El comando
    // ---------------------------------------------------------------

    #[test]
    fn las_bibliotecas_son_solo_para_windows_x64() {
        assert!(supported("windows", "x86_64"));
        for (os, arch) in [
            ("windows", "aarch64"),
            ("windows", "x86"),
            ("linux", "x86_64"),
            ("macos", "aarch64"),
            ("macos", "x86_64"),
            ("Windows", "x86_64"),
            ("", ""),
        ] {
            assert!(!supported(os, arch), "{os} {arch}");
        }
    }

    #[test]
    fn el_comando_solo_admite_check() {
        assert_eq!(check_only(&[]), Ok(false));
        assert_eq!(check_only(&[OsString::from("--check")]), Ok(true));
        for args in [
            &["--otra-cosa"][..],
            &["check"],
            &["--Check"],
            &["--check", "--check"],
            &["--check", "mas"],
            &["--force"],
            &[""],
        ] {
            let args: Vec<OsString> = args.iter().map(OsString::from).collect();
            assert_eq!(
                check_only(&args),
                Err("uso: cargo xtask fetch-native [--check]".to_owned())
            );
            // Y el comando entero falla igual, sin mirar ni bajar nada.
            let mut tools = Forbidden::default();
            assert_eq!(
                run_with(&args, Path::new("no-existe"), &mut tools),
                Err("uso: cargo xtask fetch-native [--check]".to_owned())
            );
            assert!(tools.calls.is_empty(), "{:?}", tools.calls);
        }
    }

    /// Los argumentos del comando, como llegan de la línea de órdenes.
    fn arguments(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn fuera_de_windows_x64_el_comando_no_mira_ni_baja_nada() {
        for (os, arch) in [
            ("linux", "x86_64"),
            ("macos", "aarch64"),
            ("windows", "aarch64"),
        ] {
            for args in [&[][..], &["--check"]] {
                let folder = TempFolder::new(&format!("native-comando-{os}-{arch}"));
                let (library, _) = sample();
                let mut tools = Forbidden::default();

                let result = run_on(
                    os,
                    arch,
                    &arguments(args),
                    folder.path(),
                    std::slice::from_ref(&library),
                    &mut tools,
                );

                // Acaba bien, sin llamar a ninguna herramienta y sin crear ni
                // la carpeta `target`.
                assert_eq!(result, Ok(()), "{os} {arch} {args:?}");
                assert!(tools.calls.is_empty(), "{os} {arch}: {:?}", tools.calls);
                assert!(tree(folder.path()).is_empty(), "{os} {arch} {args:?}");
            }
            // Unos argumentos que no se entienden son un error en cualquier
            // sistema.
            let (library, _) = sample();
            assert_eq!(
                run_on(
                    os,
                    arch,
                    &arguments(&["--otra-cosa"]),
                    Path::new("no-existe"),
                    std::slice::from_ref(&library),
                    &mut Forbidden::default(),
                ),
                Err("uso: cargo xtask fetch-native [--check]".to_owned())
            );
        }
    }

    #[test]
    fn en_windows_x64_el_comando_con_check_solo_mira_y_dice_que_ejecutar() {
        let folder = TempFolder::new("native-comando-check");
        let (library, bytes) = sample();
        // Unas herramientas que sí podrían instalarla: si `--check` las
        // llamara, acabaría bien.
        let mut tools = FakeTools::serving(&bytes);

        let error = run_on(
            "windows",
            "x86_64",
            &arguments(&["--check"]),
            folder.path(),
            std::slice::from_ref(&library),
            &mut tools,
        )
        .unwrap_err();

        assert!(error.contains("falta prueba 1.2.3"), "{error}");
        assert!(
            error.contains("Ejecuta `cargo xtask fetch-native`"),
            "{error}"
        );
        // La busca en `target/native` de la raíz que se le pasa...
        let expected = directory(folder.path()).join("prueba-1.2.3");
        assert!(error.contains(&expected.display().to_string()), "{error}");
        // ... y ni llama a nada ni crea nada.
        assert_eq!(tools.calls(), 0);
        assert!(tree(folder.path()).is_empty());
    }

    #[test]
    fn en_windows_x64_el_comando_instala_en_target_native_de_la_raiz() {
        let folder = TempFolder::new("native-comando-instala");
        let (library, bytes) = sample();
        let mut tools = FakeTools::serving(&bytes);
        let command = |args: &[&str], tools: &mut dyn Tools| {
            run_on(
                "windows",
                "x86_64",
                &arguments(args),
                folder.path(),
                std::slice::from_ref(&library),
                tools,
            )
        };

        assert_eq!(command(&[], &mut tools), Ok(()));

        assert_eq!(tools.downloads.len(), 1);
        // En `target/native` de la raíz, y en ningún otro sitio de ella.
        let mut expected = vec!["target/".to_owned(), "target/native/".to_owned()];
        expected.extend(INSTALLED.iter().map(|path| format!("target/native/{path}")));
        assert_eq!(tree(folder.path()), expected);

        // Con eso en su sitio, ni `--check` ni otra ejecución llaman a nada.
        let mut forbidden = Forbidden::default();
        assert_eq!(command(&["--check"], &mut forbidden), Ok(()));
        assert_eq!(command(&[], &mut forbidden), Ok(()));
        assert!(forbidden.calls.is_empty(), "{:?}", forbidden.calls);
        assert_eq!(tree(folder.path()), expected);
    }

    #[test]
    fn el_comando_mira_las_dos_bibliotecas_de_verdad_en_el_sistema_en_el_que_corre() {
        // Lo que hace `run`, con unas herramientas a las que no se debe
        // llamar: el sistema es el de quien ejecuta los tests y las
        // bibliotecas son las dos de verdad.
        let folder = TempFolder::new("native-comando-de-verdad");
        let mut tools = Forbidden::default();

        let result = run_with(&arguments(&["--check"]), folder.path(), &mut tools);

        assert!(tools.calls.is_empty(), "{:?}", tools.calls);
        if supported(env::consts::OS, env::consts::ARCH) {
            let error = result.unwrap_err();
            let root = directory(folder.path());
            for (label, name) in [
                ("ConPTY 1.25.261109001", "conpty-1.25.261109001"),
                ("libghostty-vt 1.0.2", "ghostty-vt-1.0.2"),
            ] {
                let missing = format!("falta {label}: no existe {}", root.join(name).display());
                assert!(error.contains(&missing), "{error}");
            }
            assert!(
                error.contains("Ejecuta `cargo xtask fetch-native`"),
                "{error}"
            );
        } else {
            assert_eq!(result, Ok(()));
        }
        assert!(tree(folder.path()).is_empty());
    }

    #[test]
    fn las_bibliotecas_van_a_la_carpeta_target_de_la_raiz() {
        assert_eq!(
            directory(Path::new("raiz")),
            Path::new("raiz").join("target").join("native")
        );
        // La raíz que se le pasa es la del repositorio, y `target` está
        // fuera de git.
        let ignored = fs::read_to_string(crate::workspace_root().join(".gitignore")).unwrap();
        assert!(ignored.lines().any(|line| line == "target/"), "{ignored}");
    }

    #[test]
    fn mover_una_carpeta_se_reintenta_y_se_rinde() {
        // A la tercera va la vencida.
        let mut calls = 0;
        let result: Result<u32, &str> = retry(5, Duration::ZERO, || {
            calls += 1;
            if calls < 3 { Err("ocupado") } else { Ok(calls) }
        });
        assert_eq!(result, Ok(3));

        // Si no deja de fallar, se rinde con el último error.
        let mut calls = 0;
        let result: Result<(), String> = retry(4, Duration::ZERO, || {
            calls += 1;
            Err(format!("intento {calls}"))
        });
        assert_eq!(result, Err("intento 4".to_owned()));

        // Si va bien a la primera, no repite.
        let mut calls = 0;
        let result: Result<(), ()> = retry(4, Duration::ZERO, || {
            calls += 1;
            Ok(())
        });
        assert_eq!(result, Ok(()));
        assert_eq!(calls, 1);
    }

    #[test]
    fn borrar_vale_para_carpetas_archivos_y_lo_que_no_existe() {
        let folder = TempFolder::new("native-borrar");
        let full = folder.path().join("llena");
        fs::create_dir_all(full.join("a/b")).unwrap();
        fs::write(full.join("a/b/c.txt"), b"c").unwrap();
        let file = folder.path().join("archivo");
        fs::write(&file, b"x").unwrap();

        assert_eq!(remove(&full), Ok(()));
        assert_eq!(remove(&file), Ok(()));
        assert_eq!(remove(&folder.path().join("no-existe")), Ok(()));

        assert!(tree(folder.path()).is_empty());
    }
}
