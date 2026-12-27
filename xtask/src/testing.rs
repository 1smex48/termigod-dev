//! Utilidades compartidas por los tests de este crate: un workspace de usar y
//! tirar sobre el que ejecutar `cargo metadata` de verdad, una carpeta vacía
//! de usar y tirar, y un enlace a una carpeta.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

/// Repositorio de git de mentira del que pueden salir los paquetes externos
/// (ver `TempWorkspace::external`). El dominio `.invalid` no existe, y cargo
/// nunca llega a pedirlo: la carpeta `registro/` lo sustituye.
pub const GIT_URL: &str = "https://example.invalid/zed";

/// El mismo `cargo` que está ejecutando los tests.
pub fn cargo() -> OsString {
    std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into())
}

/// Workspace de usar y tirar en la carpeta temporal del sistema.
/// Se borra al terminar el test.
pub struct TempWorkspace {
    root: PathBuf,
}

impl TempWorkspace {
    /// Crea un workspace que solo tiene el `Cargo.toml` raíz que se le pasa.
    /// `label` tiene que ser distinto en cada test: da nombre a la carpeta.
    pub fn new(label: &str, root_manifest: &str) -> Self {
        let folder = format!("termigod-xtask-{}-{label}", std::process::id());
        let root = std::env::temp_dir().join(folder);
        let _ = fs::remove_dir_all(&root);
        let workspace = Self { root };
        workspace.write("Cargo.toml", root_manifest);
        workspace
    }

    /// Escribe (o reescribe) un archivo del workspace.
    pub fn write(&self, relative: &str, contents: &str) {
        let path = self.root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    /// Crea (o reescribe) un crate vacío. `rest` es el TOML que sigue a la
    /// sección `[package]`.
    pub fn krate(&self, folder: &str, name: &str, rest: &str) {
        let manifest = format!(
            "[package]\nname = \"{name}\"\nversion = \"0.0.0\"\nedition = \"2024\"\n\n{rest}"
        );
        self.write(&format!("{folder}/Cargo.toml"), &manifest);
        self.write(&format!("{folder}/src/lib.rs"), "");
    }

    /// Crea un paquete externo: uno que cargo trata como venido de crates.io.
    /// `rest` es el TOML que sigue a la sección `[package]`. Los crates del
    /// workspace lo piden por versión: `nombre = "0.0.0"`.
    ///
    /// No usa la red. La carpeta `registro/` sustituye a crates.io con el
    /// mismo mecanismo que `cargo vendor`, así que para `cargo metadata`
    /// estos paquetes no son código local: dice que vienen de crates.io.
    ///
    /// La misma carpeta sustituye al repositorio de `GIT_URL`. Un crate que
    /// pida el paquete con `nombre = { git = "..." }` lo recibe como venido
    /// de git. Cargo no puede averiguar el commit sin red, así que el test
    /// tiene que escribir el `Cargo.lock` entero.
    pub fn external(&self, name: &str, rest: &str) {
        self.write(
            ".cargo/config.toml",
            &format!(
                "[source.crates-io]\nreplace-with = \"registro\"\n\n\
                 [source.repositorio]\ngit = \"{GIT_URL}\"\nreplace-with = \"registro\"\n\n\
                 [source.registro]\ndirectory = \"registro\"\n"
            ),
        );
        let folder = format!("registro/{name}");
        self.krate(&folder, name, rest);
        // Cargo exige este archivo en cada paquete de un registro en carpeta.
        self.write(&format!("{folder}/.cargo-checksum.json"), "{\"files\":{}}");
    }

    pub fn manifest(&self) -> PathBuf {
        self.root.join("Cargo.toml")
    }

    /// La carpeta del workspace.
    pub fn root(&self) -> &Path {
        &self.root
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Carpeta de usar y tirar en la carpeta temporal del sistema, vacía al
/// crearla. Se borra al terminar el test.
pub struct TempFolder {
    path: PathBuf,
}

impl TempFolder {
    /// `label` tiene que ser distinto en cada test: da nombre a la carpeta.
    pub fn new(label: &str) -> Self {
        let folder = format!("termigod-xtask-{}-{label}", std::process::id());
        let path = std::env::temp_dir().join(folder);
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Crea en `link` un enlace a la carpeta `target`: simbólico en Unix y una
/// unión (junction) en Windows, que no pide permisos especiales.
pub fn link_folder(target: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    {
        // `cmd` leería como opciones los trozos de la ruta tras una `/`.
        let windows = |path: &Path| path.to_string_lossy().replace('/', "\\");
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(windows(link))
            .arg(windows(target))
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "mklink /J");
    }
}
