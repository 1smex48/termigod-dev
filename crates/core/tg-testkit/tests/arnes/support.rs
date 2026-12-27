//! Lo que comparten los tests: qué casos sabe hacer el juguete y una
//! carpeta temporal que se borra sola.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use tg_testkit::{Case, Source, Step, cases};

/// Los casos del corpus que el juguete no sabe hacer, con lo que le falta.
/// Se quedan para P9, que los ejecuta en libghostty.
pub const TOY_SKIPS: &[(&str, &str)] = &[
    (
        "kitty-flags-5",
        "no codifica teclas con el protocolo de kitty",
    ),
    ("modify-other-keys-2", "no tiene modifyOtherKeys"),
    ("osc99", "no entiende OSC 99"),
    ("osc7501", "no entiende OSC 7501"),
    ("osc7501-consulta", "no entiende OSC 7501"),
    ("estrechar", "no reajusta las líneas al cambiar de ancho"),
    ("ensanchar", "no reajusta las líneas al cambiar de ancho"),
    (
        "estrechar-y-volver",
        "no reajusta las líneas al cambiar de ancho",
    ),
    (
        "con-historial",
        "no reajusta las líneas al cambiar de ancho",
    ),
    ("region-de-scroll", "no tiene regiones de desplazamiento"),
    (
        "teclas-sin-protocolo",
        "manda lo de xterm, no lo de libghostty",
    ),
    ("modify-other-keys-2-distingue", "no tiene modifyOtherKeys"),
];

/// Comprueba que hay un solo problema y que lleva cada una de `parts`.
pub fn assert_one_problem(problems: &[String], parts: &[&str]) {
    assert_eq!(problems.len(), 1, "{problems:#?}");
    for part in parts {
        assert!(
            problems[0].contains(part),
            "falta «{part}» en: {}",
            problems[0]
        );
    }
}

/// Un caso de prueba del arnés, que no es del corpus.
pub fn harness_case(name: &'static str, size: (u16, u16), steps: Vec<Step>) -> Case {
    Case {
        name,
        group: "arnés",
        source: Source::P8,
        size,
        steps,
        checks: Vec::new(),
    }
}

/// El caso del corpus que se llama `name`.
pub fn case_named(name: &str) -> Case {
    cases()
        .into_iter()
        .find(|case| case.name == name)
        .unwrap_or_else(|| panic!("el corpus no tiene el caso «{name}»"))
}

/// Los casos que el juguete sabe hacer.
pub fn toy_cases() -> Vec<Case> {
    cases()
        .into_iter()
        .filter(|case| !TOY_SKIPS.iter().any(|(name, _)| *name == case.name))
        .collect()
}

/// Una carpeta nueva dentro de la carpeta temporal del sistema, que se borra
/// al soltarla.
pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("tg-testkit-{}-{label}-{count}", std::process::id()));
        if path.exists() {
            std::fs::remove_dir_all(&path).unwrap();
        }
        std::fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Los archivos que hay dentro, por nombre.
    pub fn files(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.path)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}
