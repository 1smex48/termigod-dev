//! Los tres comandos que compilan un binario de `tg-testkit` y lo ejecutan:
//!
//! - `cargo xtask vt-suite`: `vt-suite` pasa por cada backend de terminal de
//!   este sistema el corpus, las tablas de teclas y ratón, las capturas y, si
//!   se piden, las sesiones grabadas (`docs/plan-hito-1.md`, P12).
//! - `cargo xtask vt-fuzz`: `vt-fuzz` da al backend de este sistema guiones al azar
//!   durante un tiempo, o un número de vueltas, y dice cómo se repite un fallo (P27).
//! - `cargo xtask agent-smoke`: `agent-smoke` lanza dentro del terminal un
//!   agente instalado, con la cuenta de quien lo pide (P25 y P38).
//!
//! Los binarios van aparte para que `xtask` no compile el núcleo. Qué hacen,
//! qué argumentos admiten y qué quiere decir cada código lo dicen ellos: aquí
//! se les dan los argumentos tal como llegan y se acaba con su código, y
//! `--help` enseña su ayuda.
//!
//! Los compila `program`, sin `cargo run`, igual que a `tg-bench`.
//!
//! `check` no lanza ninguno de los tres. A `vt-fuzz`, porque dura lo que se le pida: lo
//! lanza un trabajo nocturno, y sus tests ya dan unas vueltas. A `vt-suite`, porque un test de
//! `tg-testkit` ya pasa este mismo binario, sin argumentos, y mira su código y
//! su informe (nota 0004, «Decisiones (2026-12-24), paquete P12»). A
//! `agent-smoke`, porque usa una cuenta: tampoco lo lanza el CI, y ningún test
//! le deja encontrar un agente de verdad (nota 0003, «Decisiones
//! (2026-12-25), paquete P25»). El mismo binario, en un modo que no usa ninguna,
//! lo lanza en el CI `cargo xtask first-screens` (`first_screens.rs`).

use std::env;
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::Path;
use std::process::{Command, ExitStatus};

use crate::{Failure, program};

/// El crate que lleva los binarios.
const PACKAGE: &str = "tg-testkit";

/// Los argumentos con los que se compila el binario `name`, que está detrás de
/// la feature que se llama como él. Sin red si no falta nada, y sin tocar
/// `Cargo.lock`. El perfil es el de `check`, y sus features las incluyen: la
/// mayor parte ya está compilada después de él.
pub fn build_args(name: &str) -> [&str; 8] {
    [
        "build",
        "--locked",
        "--package",
        PACKAGE,
        "--features",
        name,
        "--bin",
        name,
    ]
}

/// `cargo xtask vt-suite`. `cargo` es el programa, sin argumentos, y `root`, la
/// raíz del workspace.
///
/// No se quita ninguna variable de entorno. `vt-suite` solo mira las que dicen
/// dónde graba Termigod de serie, y solo con `--sessions` sin carpeta:
/// `LOCALAPPDATA` en Windows; en Linux, `XDG_STATE_HOME` o, si no está, `HOME`;
/// y en macOS, `HOME`. Sin ellas no sabría cuál es. `TG_TESTKIT_UPDATE`, que en
/// los tests reescribe los archivos esperados, no la mira.
pub fn vt_suite(cargo: Command, root: &Path, args: &[OsString]) -> Result<(), Failure> {
    const NAME: &str = "vt-suite";
    let program = program::build(cargo, root, &build_args(NAME))?;
    execute(NAME, &program, args)
}

/// `cargo xtask vt-fuzz`. Con el perfil de desarrollo, como los tests: así un
/// desbordamiento de los nuestros es un pánico.
pub fn vt_fuzz(cargo: Command, root: &Path, args: &[OsString]) -> Result<(), Failure> {
    const NAME: &str = "vt-fuzz";
    let program = program::build(cargo, root, &build_args(NAME))?;
    execute(NAME, &program, args)
}

/// `cargo xtask agent-smoke`. `ci` es lo que vale la variable de entorno `CI`.
///
/// Con ella puesta se niega, antes de compilar y aunque solo se le pida la
/// ayuda: en un CI no hay ninguna cuenta que usar, y no debería haberla. Quien
/// se niega es `xtask` y no el binario, porque los tests del binario, que no
/// lanzan ningún agente de verdad, sí van en el CI. Allí, sin ninguna cuenta,
/// los lanza `first_screens.rs`.
///
/// De la carpeta del usuario no se enseña nada, tampoco si falla al compilar:
/// lo que dice este comando se copia en las notas.
pub fn agent_smoke(
    cargo: Command,
    root: &Path,
    args: &[OsString],
    ci: Option<&OsStr>,
) -> Result<(), Failure> {
    const NAME: &str = "agent-smoke";
    if ci.is_some_and(|value| !value.is_empty()) {
        return Err(Failure::from(format!(
            "`{NAME}` lanza un agente con la cuenta de quien lo pide, y en un CI no se ejecuta: \
             está puesta la variable de entorno `CI`. Si es tu máquina, quítala y repite"
        )));
    }
    let home = env::home_dir().unwrap_or_default();
    let program =
        program::build_without_home(cargo, root, &build_args(NAME), &home, &mut io::stderr())?;
    execute(NAME, &program, args)
}

/// Ejecuta con `args` el binario `name`, que está en `program`, desde la carpeta
/// de quien lo lanza: una ruta relativa de `args` se cuenta desde ella.
///
/// Ctrl+C les llega a los dos, y `xtask` acaba en el acto, sin esperarlo y sin
/// su código. `agent-smoke` cierra entonces lo que tenga abierto y lo dice, igual
/// que si se lanza solo (medido en Windows el 2026-12-25, con `fake-agent`).
fn execute(name: &str, program: &Path, args: &[OsString]) -> Result<(), Failure> {
    let status = Command::new(program)
        .args(args)
        .status()
        .map_err(|error| format!("no se pudo ejecutar `{name}`, recién compilado: {error}"))?;
    finished(name, status)
}

/// Si acabó bien, y si no, el fallo con su mismo código.
fn finished(name: &str, status: ExitStatus) -> Result<(), Failure> {
    if status.success() {
        return Ok(());
    }
    // Uno que no cabe en un byte, como el de un programa que Windows cerró por
    // un fallo, no se recorta: 256 quedaría en 0.
    let code = status.code().and_then(|code| u8::try_from(code).ok());
    Err(Failure {
        code: code.unwrap_or(1),
        message: format!("`{name}` falló ({status}). Lo que dijo está justo encima"),
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::metadata;
    use crate::testing::{TempWorkspace, cargo};

    /// Los tres binarios, que son también los comandos y las features.
    const PROGRAMS: [&str; 3] = ["vt-suite", "vt-fuzz", "agent-smoke"];

    /// Lo que hacen los binarios de mentira: acabar con el código de su
    /// segundo argumento y dejar en el archivo del primero quién es, con qué
    /// features se compiló, desde qué carpeta se lanzó y los demás argumentos.
    /// Sin argumentos, nada.
    const PROGRAM_SOURCE: &str = "\
fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if let [report, code, rest @ ..] = &args[..] {
        let name = env!(\"CARGO_BIN_NAME\");
        let features = [
            cfg!(feature = \"vt-suite\"),
            cfg!(feature = \"vt-fuzz\"),
            cfg!(feature = \"agent-smoke\"),
        ];
        let here = std::env::current_dir().unwrap();
        let text = format!(\"{name} {features:?} {} {rest:?}\", here.display());
        std::fs::write(report, text).unwrap();
        std::process::exit(code.to_str().unwrap().parse().unwrap());
    }
}
";

    /// Un workspace con un `tg-testkit` de mentira, sin dependencias, que
    /// lleva los programas tras su feature, como el de verdad. **Es lo
    /// único que lanzan estos tests**: el `agent-smoke` de verdad no lo compila
    /// ni lo ejecuta ninguno.
    struct Project(TempWorkspace);

    impl Project {
        fn new(label: &str) -> Self {
            let project = Self(TempWorkspace::new(
                label,
                "[workspace]\nresolver = \"3\"\nmembers = [\"crates/core/tg-testkit\"]\n",
            ));
            let bins = PROGRAMS.map(|name| {
                format!(
                    "[[bin]]\nname = \"{name}\"\npath = \"src/bin/{name}.rs\"\n\
                     required-features = [\"{name}\"]\n\n"
                )
            });
            project.0.krate(
                "crates/core/tg-testkit",
                PACKAGE,
                &format!(
                    "[features]\nvt-suite = []\nvt-fuzz = []\nagent-smoke = []\n\n{}",
                    bins.concat()
                ),
            );
            project.source(PROGRAM_SOURCE);
            project.lock("0.0.0");
            // Con `cargo run`, esto ejecutaría otro programa.
            project.0.write(
                ".cargo/config.toml",
                "[target.'cfg(all())']\nrunner = \"no-existe-este-runner\"\n",
            );
            project
        }

        fn source(&self, text: &str) {
            for name in PROGRAMS {
                let path = format!("crates/core/tg-testkit/src/bin/{name}.rs");
                self.0.write(&path, text);
            }
        }

        fn lock(&self, version: &str) {
            self.0.write(
                "Cargo.lock",
                &format!(
                    "version = 4\n\n[[package]]\nname = \"{PACKAGE}\"\nversion = \"{version}\"\n"
                ),
            );
        }

        /// Ejecuta `cargo xtask <name> <args>` desde donde `xtask` elige el
        /// comando, para ver también que ahí no se pierden los argumentos ni
        /// el fallo. La carpeta de compilación es propia y no se llama
        /// `target`: la de quien lanza los tests, si la cambió con
        /// `CARGO_TARGET_DIR`, tiene el binario de verdad.
        fn run(&self, name: &str, args: &[OsString]) -> Result<(), Failure> {
            let mut command = Command::new(cargo());
            command.env("CARGO_TARGET_DIR", self.0.root().join("compilado"));
            crate::run_in(&line(name, args), command, self.0.root(), None)
        }
    }

    /// La línea de órdenes de `xtask`: el comando y sus argumentos.
    fn line(name: &str, args: &[OsString]) -> Vec<OsString> {
        [name.into()].iter().chain(args).cloned().collect()
    }

    /// Un argumento que no es Unicode.
    fn not_unicode() -> OsString {
        #[cfg(windows)]
        return std::os::windows::ffi::OsStringExt::from_wide(&[0x61, 0xd800]);
        #[cfg(unix)]
        return std::os::unix::ffi::OsStringExt::from_vec(vec![b'a', 0xff]);
    }

    /// Lo ejecuta con cada código, y mira qué se ha ejecutado y qué le ha llegado.
    #[track_caller]
    fn passes_everything(name: &str) {
        let project = Project::new(&format!("{name}-codigo"));
        assert_eq!(project.run(name, &[]), Ok(()));
        let report = project.0.root().join("informe.txt");
        let rest = ["--no-existe".into(), "una carpeta".into(), not_unicode()];
        for code in [0, 1, 2, 101] {
            let mut args = vec![report.clone().into(), code.to_string().into()];
            args.extend(rest.clone());
            match project.run(name, &args) {
                Ok(()) => assert_eq!(code, 0),
                Err(failure) => {
                    assert_eq!(failure.code, code);
                    let expected = format!("`{name}` falló");
                    assert!(failure.message.contains(&expected), "{failure:?}");
                }
            }
            // Una ruta relativa vale desde donde la escribió quien lo lanza.
            let here = env::current_dir().unwrap();
            let features = PROGRAMS.map(|program| program == name);
            assert_eq!(
                fs::read_to_string(&report).unwrap(),
                format!("{name} {features:?} {} {rest:?}", here.display())
            );
            fs::remove_file(&report).unwrap();
        }
    }

    #[test]
    fn vt_suite_recibe_los_argumentos_tal_como_llegan_y_da_su_codigo() {
        passes_everything("vt-suite");
    }

    #[test]
    fn vt_fuzz_recibe_los_argumentos_tal_como_llegan_y_da_su_codigo() {
        passes_everything("vt-fuzz");
    }

    #[test]
    fn agent_smoke_recibe_los_argumentos_tal_como_llegan_y_da_su_codigo() {
        passes_everything("agent-smoke");
    }

    #[test]
    fn si_no_se_compila_no_ejecuta_el_de_antes_ni_toca_el_lock() {
        let project = Project::new("testkit-sin-compilar");
        let report = project.0.root().join("informe.txt");
        let args = [report.clone().into(), "0".into()];
        let failed = |name| {
            let failure = project.run(name, &args).unwrap_err();
            assert_eq!(failure.code, 1);
            assert!(
                failure
                    .message
                    .starts_with("`cargo build --locked --package tg-testkit ")
                    && failure.message.contains("` falló ("),
                "{failure:?}"
            );
            assert!(!report.exists());
        };
        for name in PROGRAMS {
            assert_eq!(project.run(name, &[]), Ok(()));
        }

        project.source("fn main() { nada }");
        PROGRAMS.into_iter().for_each(failed);

        project.source(PROGRAM_SOURCE);
        project.lock("0.0.1");
        let lock = project.0.root().join("Cargo.lock");
        let before = fs::read_to_string(&lock).unwrap();
        PROGRAMS.into_iter().for_each(failed);
        assert_eq!(fs::read_to_string(&lock).unwrap(), before);
    }

    /// Lo que pasa con `name` si no hay cargo, con `CI` puesta a eso.
    fn without_cargo(name: &str, ci: Option<&str>) -> Failure {
        let cargo = Command::new("no-existe-este-cargo");
        let root = crate::workspace_root();
        crate::run_in(&line(name, &[]), cargo, &root, ci.map(OsStr::new)).unwrap_err()
    }

    #[test]
    fn sin_cargo_lo_dicen() {
        for name in PROGRAMS {
            let failure = without_cargo(name, None);
            assert_eq!(failure.code, 1);
            let expected = "no se pudo ejecutar `cargo build ";
            assert!(failure.message.starts_with(expected), "{failure:?}");
        }
    }

    #[test]
    fn en_ci_agent_smoke_se_niega_antes_de_compilar_y_vt_suite_no() {
        let refused = |name, ci| {
            let failure = without_cargo(name, ci);
            assert_eq!(failure.code, 1);
            failure.message.contains("la variable de entorno `CI`")
        };
        for ci in ["true", "1", "false"] {
            assert!(refused("agent-smoke", Some(ci)), "{ci}");
            assert!(!refused("vt-suite", Some(ci)), "{ci}");
        }
        assert!(!refused("agent-smoke", Some("")));
    }

    /// Con ella, un test sabe que se ha lanzado a sí mismo. Es la forma de
    /// ponerle otras variables, como uno de `bench`, porque las de este proceso
    /// no se pueden cambiar sin código inseguro.
    const AGAIN: &str = "TERMIGOD_XTASK_TESTKIT";

    /// El test `name`, para lanzarlo otra vez.
    fn again(name: &str, value: impl AsRef<OsStr>) -> Command {
        let mut command = Command::new(env::current_exe().unwrap());
        let name = format!("testkit::tests::{name}");
        command.args(["--exact", &name, "--nocapture"]);
        command.env(AGAIN, value);
        command
    }

    /// Cargo dice dónde ha buscado un miembro que no está, sin llegar a
    /// compilar, y la carpeta del usuario es aquí la del proyecto.
    #[test]
    fn agent_smoke_tapa_la_carpeta_del_usuario_en_lo_que_dice_cargo() {
        if let Some(root) = env::var_os(AGAIN) {
            let cargo = Command::new(cargo());
            let args = line("agent-smoke", &[]);
            crate::run_in(&args, cargo, Path::new(&root), None).unwrap_err();
            return;
        }
        let manifest = "[workspace]\nmembers = [\"no-esta\"]\n";
        let project = TempWorkspace::new("testkit-carpeta", manifest);
        let root = project.root();
        let output = again(
            "agent_smoke_tapa_la_carpeta_del_usuario_en_lo_que_dice_cargo",
            root,
        )
        .envs(["HOME", "USERPROFILE", "CARGO_HOME"].map(|name| (name, root)))
        .output()
        .unwrap();
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{said}");
        assert!(said.replace('\\', "/").contains("~/no-esta"), "{said}");
        let name = root.file_name().unwrap().to_str().unwrap();
        assert!(!said.contains(name), "{said}");
    }

    /// Que `xtask` mira la variable `CI` de verdad. Sin `PATH` y con un cargo
    /// que no existe: aunque no se negara, no podría compilar ni lanzar nada.
    #[test]
    fn agent_smoke_mira_la_variable_del_entorno() {
        if env::var_os(AGAIN).is_some() {
            let failure = crate::run(&line("agent-smoke", &[])).unwrap_err();
            println!("DICE {}", failure.message);
            return;
        }
        for (ci, expected) in [
            ("true", "la variable de entorno `CI`"),
            ("", "no se pudo ejecutar `cargo build "),
        ] {
            let output = again("agent_smoke_mira_la_variable_del_entorno", "1")
                .env("CARGO", "no-existe-este-cargo")
                .env("PATH", "")
                .env("CI", ci)
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success(), "{text}");
            let said = text.split_once("DICE ").unwrap().1;
            assert!(said.contains(expected), "{text}");
        }
    }

    /// Un código que no cabe en un byte no se recorta: 256 quedaría en 0.
    #[test]
    fn un_final_sin_codigo_o_con_uno_que_no_cabe_es_un_fallo() {
        #[cfg(unix)]
        use std::os::unix::process::ExitStatusExt;
        #[cfg(windows)]
        use std::os::windows::process::ExitStatusExt;
        // Violación de acceso, 256 y 300 en Windows; la señal 11 en Unix.
        #[cfg(windows)]
        let statuses = [0xc000_0005_u32, 256, 300];
        #[cfg(unix)]
        let statuses = [11];
        for raw in statuses {
            let status = ExitStatus::from_raw(raw);
            let failure = finished("vt-suite", status).unwrap_err();
            assert_eq!(failure.code, 1);
            assert!(failure.message.contains(&status.to_string()), "{failure:?}");
        }
        assert_eq!(finished("vt-suite", ExitStatus::from_raw(0)), Ok(()));
    }

    /// Los tests de arriba compilan un `tg-testkit` de mentira: aquí se mira
    /// que el de verdad tiene esos binarios, cada uno tras su feature y nada
    /// más que ella.
    #[test]
    fn tg_testkit_tiene_los_binarios_tras_su_feature() {
        let manifest = crate::workspace_root().join("Cargo.toml");
        let metadata = metadata::load(&cargo(), &manifest).unwrap();
        let members = metadata.members().unwrap();
        let package = members.iter().find(|package| package.name == PACKAGE);
        let package = package.unwrap();
        let manifest = fs::read_to_string(&package.manifest_path).unwrap();
        for name in PROGRAMS {
            assert!(
                package
                    .targets
                    .iter()
                    .any(|target| target.name == name && target.kind == ["bin"]),
                "{package:?}"
            );
            let table = manifest
                .split("\n[[bin]]\n")
                .find(|table| table.starts_with(&format!("name = \"{name}\"\n")))
                .and_then(|rest| rest.split("\n[").next())
                .unwrap();
            let feature = format!("\nrequired-features = [\"{name}\"]");
            assert!(table.contains(&feature), "{table}");
        }
    }
}
