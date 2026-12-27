//! Encontrar el binario `fake-agent` desde un test de cualquier crate.
//!
//! Cargo solo da la ruta de un binario a los tests de su mismo paquete, y
//! `cargo nextest run -p tg-pty` no compila los de `tg-testkit`. Así que
//! [`path`] lo compila, con el mismo `cargo`, y estas reglas:
//!
//! - **Carpeta de compilación propia**, `target/fake-agent/`. En `target/`,
//!   esta compilación y la de los tests se quitarían el binario una a otra
//!   cada vez que cambiaran las features. Va siempre en la raíz del
//!   repositorio, como `target/native/`, aunque `CARGO_TARGET_DIR` diga otra
//!   cosa: si dos copias del repositorio comparten esa carpeta, cada una
//!   sigue teniendo su binario, y una ruta relativa no acaba dentro del crate
//!   del test.
//! - **Se ejecuta una copia**, en `bin/<hash del contenido>/`. Windows no deja
//!   reemplazar un ejecutable en marcha, y cargo reemplaza el suyo cuando
//!   cambia el código. La copia no se reemplaza nunca: otra compilación es
//!   otra carpeta. Las viejas se quedan hasta que alguien borre `target/`.
//! - **Un candado propio** (`lock`), porque cargo-nextest lanza cada test en su
//!   proceso y varios a la vez. El sistema lo suelta si matan al que lo tiene.
//! - **Una compilación por ejecución de cargo-nextest**: el primer test apunta
//!   en `nextest-run` el identificador de la ejecución, y los demás no lanzan
//!   cargo. Con `cargo test` se comprueba una vez por proceso.
//! - **Sin red y sin tocar `Cargo.lock`** (`--offline --locked`): lo que hace
//!   falta ya se bajó para compilar el test que llama.
//!
//! Lo que cuesta, medido el 2026-12-22 en Windows con 24 hilos: 7,6 segundos la
//! primera vez, con la carpeta vacía (12,6 con dos trabajos de cargo); unas
//! 70 a 115 milésimas el primer test de cada ejecución, si nada cambió; y nada
//! que se note los demás. Un test que llame a [`path`] puede pasar así de los
//! 5 segundos, sin que sea suyo, y queda lejos de los 120 en los que
//! cargo-nextest lo mata.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs::{self, File};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// El nombre del archivo ejecutable.
const FILE_NAME: &str = if cfg!(windows) {
    "fake-agent.exe"
} else {
    "fake-agent"
};

/// Por qué no hay binario. Se escribe igual con `{}` y con `{:?}`, para que un
/// `unwrap()` en un test enseñe entero, y legible, lo que dijo el compilador.
#[derive(Clone)]
pub struct BuildError(String);

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "no hay binario `fake-agent`: {}", self.0)
    }
}

impl fmt::Debug for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl std::error::Error for BuildError {}

/// La ruta del binario `fake-agent`, que se compila si hace falta.
///
/// Se puede llamar desde cualquier test, y desde varios a la vez. La primera
/// vez compila también las dependencias de `tg-testkit`, y los demás tests que
/// lo pidan mientras tanto esperan.
///
/// El archivo se llama siempre `fake-agent` (con `.exe` en Windows): con su
/// carpeta en el `PATH`, un shell lo encuentra sin escribir la ruta.
pub fn path() -> Result<PathBuf, BuildError> {
    static PATH: OnceLock<Result<PathBuf, BuildError>> = OnceLock::new();
    PATH.get_or_init(|| {
        let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        // `crates/core/tg-testkit`.
        let root = crate_dir.ancestors().nth(3).unwrap_or(crate_dir);
        Build {
            cargo: std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()),
            root,
            run: std::env::var("NEXTEST_RUN_ID").ok(),
        }
        .path()
        .map_err(BuildError)
    })
    .clone()
}

/// Una compilación de `fake-agent`.
struct Build<'a> {
    cargo: OsString,
    /// La raíz del workspace.
    root: &'a Path,
    /// La ejecución de cargo-nextest, si es una.
    run: Option<String>,
}

impl Build<'_> {
    fn path(&self) -> Result<PathBuf, String> {
        let dir = self.root.join("target").join("fake-agent");
        let failed = |what: &str, path: &Path, error: io::Error| {
            format!("no se pudo {what} {}: {error}", path.display())
        };
        fs::create_dir_all(&dir).map_err(|error| failed("crear", &dir, error))?;
        let lock_path = dir.join("lock");
        let lock = File::create(&lock_path).map_err(|error| failed("crear", &lock_path, error))?;
        // Se suelta al cerrar el archivo, cuando esta función vuelve.
        lock.lock()
            .map_err(|error| failed("bloquear", &lock_path, error))?;

        // «<ejecución> <carpeta de la copia>».
        let stamp = dir.join("nextest-run");
        if let Some(run) = &self.run
            && let Ok(text) = fs::read_to_string(&stamp)
            && let Some(name) = text.strip_prefix(run.as_str())
            && let installed = dir.join("bin").join(name.trim()).join(FILE_NAME)
            && installed.is_file()
        {
            return Ok(installed);
        }

        let built = self.compile(&dir)?;
        let bytes = fs::read(&built).map_err(|error| failed("leer", &built, error))?;
        let mut hasher = DefaultHasher::new();
        bytes.hash(&mut hasher);
        let name = format!("{:016x}", hasher.finish());
        let installed = dir.join("bin").join(&name).join(FILE_NAME);
        if fs::read(&installed).ok().as_ref() != Some(&bytes) {
            install(&built, &installed).map_err(|error| failed("copiar a", &installed, error))?;
        }
        if let Some(run) = &self.run {
            fs::write(&stamp, format!("{run} {name}"))
                .map_err(|error| failed("escribir", &stamp, error))?;
        }
        Ok(installed)
    }

    /// Lo compila en `dir` y devuelve la ruta que da cargo, que cambia si la
    /// configuración de quien lo ejecuta elige otra plataforma.
    fn compile(&self, dir: &Path) -> Result<PathBuf, String> {
        // `--release`: 100 MiB de `flood` se escriben más deprisa, y ocupa
        // la mitad que sin optimizar.
        let args = [
            "build",
            "--release",
            "--locked",
            "--offline",
            "--package",
            "tg-testkit",
            "--bin",
            "fake-agent",
            "--color",
            "never",
            "--message-format",
            "json-render-diagnostics",
        ];
        let line = format!("{} {}", self.cargo.display(), args.join(" "));
        let output = Command::new(&self.cargo)
            .args(args)
            .args([OsStr::new("--target-dir"), dir.as_os_str()])
            .current_dir(self.root)
            .output()
            .map_err(|error| format!("no se pudo ejecutar `{line}`: {error}"))?;
        let errors = String::from_utf8_lossy(&output.stderr);
        if !output.status.success() {
            return Err(format!("`{line}` falló ({}):\n{errors}", output.status));
        }
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter(|message| message["target"]["name"] == "fake-agent")
            .find_map(|message| message["executable"].as_str().map(PathBuf::from))
            .ok_or_else(|| format!("`{line}` no dice dónde lo dejó:\n{errors}"))
    }
}

/// Copia `built` a `installed` de forma que ahí nunca se vea una copia a
/// medias.
fn install(built: &Path, installed: &Path) -> io::Result<()> {
    let partial = installed.with_extension("partial");
    if let Some(parent) = installed.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(built, &partial)?;
    fs::rename(&partial, installed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::process::{Child, Stdio};
    use std::sync::atomic::{AtomicU32, Ordering};

    const MANIFEST: &str =
        "[package]\nname = \"tg-testkit\"\nversion = \"0.0.0\"\nedition = \"2024\"\n[workspace]\n";

    /// Un workspace temporal con un `tg-testkit` de mentira, sin dependencias.
    struct Project(PathBuf);

    impl Project {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let root = std::env::temp_dir().join(format!(
                "tg-locate-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let project = Self(root);
            project.write("Cargo.toml", MANIFEST);
            project.write(
                "Cargo.lock",
                "version = 4\n\n[[package]]\nname = \"tg-testkit\"\nversion = \"0.0.0\"\n",
            );
            project
        }

        fn write(&self, name: &str, text: &str) {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        /// Un programa que escribe `word` y espera al fin de la entrada.
        fn program(&self, word: &str) {
            self.write(
                "src/bin/fake-agent.rs",
                &format!(
                    "fn main() {{ println!(\"{word}\"); let _ = std::io::stdin().lines().count(); }}"
                ),
            );
        }

        fn build(&self, run: Option<&str>) -> Result<PathBuf, String> {
            Build {
                cargo: std::env::var_os("CARGO").unwrap(),
                root: &self.0,
                run: run.map(str::to_owned),
            }
            .path()
        }
    }

    impl Drop for Project {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Un programa en marcha. Al soltarlo se le cierra la entrada y se espera
    /// a que acabe, también si el test falla.
    struct Running(Child);

    impl Running {
        /// Lo lanza y devuelve la palabra que escribe.
        fn start(program: &Path) -> (Self, String) {
            let mut child = Command::new(program)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let mut word = String::new();
            let stdout = child.stdout.take().unwrap();
            let running = Self(child);
            BufReader::new(stdout).read_line(&mut word).unwrap();
            (running, word.trim().to_owned())
        }
    }

    impl Drop for Running {
        fn drop(&mut self) {
            drop(self.0.stdin.take());
            let _ = self.0.wait();
        }
    }

    #[test]
    fn otro_codigo_es_otro_archivo_aunque_el_de_antes_este_en_marcha() {
        let project = Project::new();
        project.program("uno");
        let first = project.build(None).unwrap();
        let (_running, word) = Running::start(&first);
        assert_eq!(word, "uno");
        // Sin cambios, el mismo.
        assert_eq!(project.build(None).unwrap(), first);

        project.program("otro más largo");
        let second = project.build(None).unwrap();
        assert_ne!(second, first);
        assert_eq!(second.file_name(), first.file_name());
        assert_eq!(Running::start(&second).1, "otro más largo");
        assert_eq!(Running::start(&first).1, "uno");
    }

    #[test]
    fn en_una_misma_ejecucion_de_nextest_se_compila_una_vez() {
        let project = Project::new();
        project.program("uno");
        let first = project.build(Some("a")).unwrap();
        // Con código que no compila se ve si se lanzó cargo.
        project.write("src/bin/fake-agent.rs", "fn main() { nada }");
        assert_eq!(project.build(Some("a")).unwrap(), first);
        assert!(project.build(Some("b")).is_err());
        assert!(project.build(None).is_err());
        // Si la copia no está, se compila aunque la ejecución sea la misma.
        fs::remove_file(&first).unwrap();
        assert!(project.build(Some("a")).is_err());
        project.program("uno");
        assert!(project.build(Some("a")).unwrap().is_file());
    }

    #[test]
    fn varios_a_la_vez_dan_el_mismo() {
        let project = Project::new();
        project.program("uno");
        let paths: Vec<PathBuf> = std::thread::scope(|scope| {
            let threads: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| project.build(None).unwrap()))
                .collect();
            threads.into_iter().map(|t| t.join().unwrap()).collect()
        });
        assert!(paths.iter().all(|path| *path == paths[0]), "{paths:?}");
        assert_eq!(Running::start(&paths[0]).1, "uno");
    }

    #[test]
    fn se_espera_a_quien_tenga_el_candado() {
        let project = Project::new();
        project.program("uno");
        let first = project.build(Some("a")).unwrap();
        let lock = File::open(project.0.join("target/fake-agent/lock")).unwrap();
        lock.lock().unwrap();
        std::thread::scope(|scope| {
            let waiting = scope.spawn(|| project.build(Some("a")).unwrap());
            // Sin candado, lo que ya está compilado se encuentra al momento.
            std::thread::sleep(std::time::Duration::from_millis(200));
            assert!(!waiting.is_finished());
            drop(lock);
            assert_eq!(waiting.join().unwrap(), first);
        });
    }

    #[test]
    fn no_cambia_el_lock_ni_usa_la_red() {
        let project = Project::new();
        project.program("uno");
        // De otra versión: sin `--locked`, cargo lo cambiaría y seguiría.
        let old = "version = 4\n\n[[package]]\nname = \"tg-testkit\"\nversion = \"0.0.1\"\n";
        project.write("Cargo.lock", old);
        let error = project.build(None).unwrap_err();
        assert!(error.contains("lock file"), "{error}");
        let lock = fs::read_to_string(project.0.join("Cargo.lock")).unwrap();
        assert_eq!(lock, old);

        // Con una dependencia que no está bajada. Si `--offline` se perdiera,
        // esta dirección no sale de la máquina.
        let url = "http://127.0.0.1:9/falta";
        project.write(
            "Cargo.toml",
            &format!("{MANIFEST}[dependencies]\nfalta = {{ git = \"{url}\" }}\n"),
        );
        let commit = "0".repeat(40);
        project.write(
            "Cargo.lock",
            &format!(
                "version = 4\n\n[[package]]\nname = \"falta\"\nversion = \"0.0.0\"\nsource = \"git+{url}#{commit}\"\n\n[[package]]\nname = \"tg-testkit\"\nversion = \"0.0.0\"\ndependencies = [\n \"falta\",\n]\n"
            ),
        );
        let error = project.build(None).unwrap_err();
        assert!(error.contains("offline mode"), "{error}");
    }

    #[test]
    fn un_fallo_al_compilar_se_lee_entero_en_el_unwrap() {
        let project = Project::new();
        project.write(
            "src/bin/fake-agent.rs",
            "fn main() {\n    let x: u32 = \"no es un número\";\n}\n",
        );
        let error = format!("{:?}", BuildError(project.build(None).unwrap_err()));
        for part in [
            "error[E0308]",
            "\n2 |     let x: u32",
            "--package tg-testkit",
        ] {
            assert!(error.contains(part), "falta {part:?} en:\n{error}");
        }

        let error = Build {
            cargo: "no-existe-este-cargo".into(),
            root: &project.0,
            run: None,
        }
        .path()
        .unwrap_err();
        assert!(error.contains("`no-existe-este-cargo build"), "{error}");
    }

    /// `path` compila `fake-agent` sin ninguna feature de `tg-testkit`: si por
    /// ahí llegara un backend de terminal, cada crate que lo use compilaría y
    /// enlazaría libghostty, o fallaría donde no está. Tampoco llega lo demás que
    /// solo usa `vt-suite`.
    #[test]
    fn compilar_el_programa_no_trae_nada_de_vt_suite() {
        let tree = |features: &[&str]| {
            let output = Command::new(std::env::var_os("CARGO").unwrap())
                .args(["tree", "--locked", "--offline", "--package", "tg-testkit"])
                .args(["--edges", "normal,build", "--format", "{lib}"])
                .args(features)
                .current_dir(env!("CARGO_MANIFEST_DIR"))
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            String::from_utf8(output.stdout).unwrap()
        };
        let without = tree(&[]);
        assert!(without.contains("tg_vt\n"), "{without}");
        // Con la feature sí: el árbol lo enseñaría.
        let with = tree(&["--features", "vt-suite"]);
        for only_with in ["tg_vt_ghostty", "tg_term", "tg_pty", "tg_settings", "tokio"] {
            assert!(!without.contains(only_with), "{without}");
            assert!(with.contains(only_with), "{with}");
        }
    }
}
