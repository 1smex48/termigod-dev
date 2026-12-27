//! Lectura de `cargo metadata`, compartida por las comprobaciones.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;
use serde::de::DeserializeOwned;

/// La parte del JSON de `cargo metadata --format-version 1` que usamos.
/// Los campos que no aparecen aquí se ignoran al leerlo.
#[derive(Debug, Deserialize)]
pub struct Metadata {
    pub packages: Vec<Package>,
    /// Identificadores de los paquetes que son miembros del workspace.
    pub workspace_members: Vec<String>,
    pub workspace_root: PathBuf,
    /// Grafo de dependencias ya resuelto. Falta si se pide `--no-deps`.
    pub resolve: Option<Resolve>,
}

#[derive(Debug, Deserialize)]
pub struct Package {
    /// Identificador opaco que cargo usa para enlazar paquetes entre sí.
    pub id: String,
    pub name: String,
    /// De dónde viene: un registro (`registry+...`) o un repositorio
    /// (`git+...`). `None` si es código local, leído de una carpeta: los
    /// miembros del workspace y las dependencias por ruta.
    pub source: Option<String>,
    pub manifest_path: PathBuf,
    /// Lo que el paquete compila: su biblioteca, sus binarios, sus tests...
    pub targets: Vec<Target>,
}

#[derive(Debug, Deserialize)]
pub struct Target {
    /// Nombre con el que el código lo importa. En una biblioteca lo fija
    /// `[lib] name` y no tiene por qué parecerse al nombre del paquete.
    pub name: String,
    /// Qué clase de target es: `lib`, `proc-macro`, `bin`, `test`...
    pub kind: Vec<String>,
    /// El archivo por el que empieza a compilarse, tal como lo da cargo:
    /// la carpeta del paquete unida a la ruta del `Cargo.toml` (`[lib] path`,
    /// `build`...), sin normalizar. Puede llevar `..` y estar fuera del
    /// paquete.
    pub src_path: PathBuf,
}

#[derive(Debug, Deserialize)]
pub struct Resolve {
    pub nodes: Vec<Node>,
}

#[derive(Debug, Deserialize)]
pub struct Node {
    pub id: String,
    /// Identificadores de las dependencias directas, de cualquier tipo.
    pub dependencies: Vec<String>,
}

impl Metadata {
    /// Los miembros del workspace, ordenados por nombre para que los informes
    /// salgan igual en cada ejecución.
    pub fn members(&self) -> Result<Vec<&Package>, String> {
        let mut members = Vec::new();
        for id in &self.workspace_members {
            let package = self
                .packages
                .iter()
                .find(|package| &package.id == id)
                .ok_or_else(|| format!("`cargo metadata` no describe el miembro {id}"))?;
            members.push(package);
        }
        members.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(members)
    }

    /// `path` vista desde la raíz del workspace y con `/` en todos los
    /// sistemas, para los mensajes. Si queda fuera del workspace, entera.
    pub fn relative(&self, path: &Path) -> String {
        match path.strip_prefix(&self.workspace_root) {
            Ok(relative) => relative
                .components()
                .map(|part| part.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/"),
            Err(_) => path.display().to_string(),
        }
    }
}

/// Ejecuta `cargo metadata` sobre el workspace de `manifest_path`.
///
/// Pide el árbol completo: dependencias normales, de build y de test, de
/// todas las plataformas y con todas las features activadas.
pub fn load(cargo: &OsStr, manifest_path: &Path) -> Result<Metadata, String> {
    load_as(cargo, manifest_path, &[])
}

/// Como [`load`], con más argumentos para cargo y leyendo del JSON lo que diga
/// `T`.
pub fn load_as<T: DeserializeOwned>(
    cargo: &OsStr,
    manifest_path: &Path,
    more: &[&str],
) -> Result<T, String> {
    // Ruta absoluta: el proceso hijo se lanza desde la carpeta del workspace
    // analizado, así que una ruta relativa dejaría de valer.
    let manifest_path = std::path::absolute(manifest_path)
        .map_err(|error| format!("ruta no válida {}: {error}", manifest_path.display()))?;
    let directory = manifest_path
        .parent()
        .ok_or_else(|| format!("{} no está en una carpeta", manifest_path.display()))?;

    let output = Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--all-features"])
        .args(more)
        .arg("--manifest-path")
        .arg(&manifest_path)
        .current_dir(directory)
        .output()
        .map_err(|error| format!("no se pudo ejecutar `cargo metadata`: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "`cargo metadata` falló ({}):\n{}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim_end()
        ));
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("no se pudo leer la salida de `cargo metadata`: {error}"))
}
