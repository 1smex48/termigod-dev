//! Comandos del proyecto. Se ejecutan con `cargo xtask <comando>` (el alias
//! está en `.cargo/config.toml`).
//!
//! Aviso para Windows: este crate no debe tener tests de integración (carpeta
//! `tests/`). Con ellos, `cargo nextest run` compila también `xtask.exe`, que
//! es justo el programa que está lanzando ese comando; si le toca rehacerlo,
//! falla, porque Windows no deja sobrescribir un ejecutable en marcha. Los
//! tests de este crate van dentro de `src/`, en módulos `#[cfg(test)]`.

mod bench;
mod bench_base;
mod bench_history;
mod build_ghostty;
mod build_ghostty_tools;
mod cargo_config;
mod clippy_config;
mod deny_config;
mod dist;
mod first_screens;
mod gpui_canary;
mod hashes;
mod icon;
mod installer;
mod layers;
mod lints;
mod metadata;
mod mutants;
mod native;
mod native_tools;
mod nextest_config;
mod nextest_run;
#[cfg(test)]
mod nightly;
mod owners;
mod program;
mod strict_toml;
mod test_ratio;
#[cfg(test)]
mod testing;
mod testkit;
mod third_party;
mod tools;

use std::env;
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Instant;

use tools::Tool;

const USAGE: &str = "\
Uso: cargo xtask <comando>

Comandos:
  check                          Configuración de cargo, herramientas, formato, capas, dueños,
                                 lints, dependencias (cargo-deny), clippy, tests
                                 (cargo-nextest) y doctests. El último paso, los avisos de
                                 seguridad, necesita red. CI ejecuta esto y después `vt-suite`
                                 y `bench --quick`.
  layers [--manifest-path RUTA]  Solo la comprobación de capas.
  owners [--manifest-path RUTA]  Solo la comprobación de dueños: cada dependencia volátil,
                                 con un único crate que la usa.
  lints [--manifest-path RUTA]   Solo la comprobación de lints.
  vt-suite [ARGUMENTOS]          Compila y ejecuta `vt-suite`, de tg-testkit: pasa el corpus
                                 del terminal con sus archivos esperados, las tablas de
                                 teclas y ratón y las capturas de S4, si están, por cada
                                 backend de este sistema. Con --sessions [CARPETA], también
                                 las sesiones grabadas con Termigod. Acaba con su mismo
                                 código: 1 si algo falla y 2 si los argumentos no valen. Con
                                 --help dice cuáles admite. Los tests de `check` ya pasan lo
                                 mismo, menos las sesiones.
  vt-fuzz [ARGUMENTOS]           Compila y ejecuta `vt-fuzz`, de tg-testkit: da al terminal de
                                 este sistema guiones al azar durante unos minutos
                                 (--minutes N) o unas vueltas (--rounds N), cada vez con
                                 otras semillas, y para en el primer fallo. Dice la semilla y
                                 la orden que lo repite, también si el proceso muere sin decir
                                 nada. Acaba con su mismo código: 1 si encuentra algo y 2 si
                                 los argumentos no valen. Con --help dice cuáles admite.
                                 `check` no lo ejecuta.
  agent-smoke [ARGUMENTOS]       Compila y ejecuta `agent-smoke`, de tg-testkit: lanza un
                                 agente instalado dentro del terminal de Termigod, sin
                                 ventana, espera su pantalla principal, sale con Ctrl+C y
                                 dice cuánto ha tardado. Usa la cuenta de quien lo lanza, sin
                                 mandar ningún mensaje ni contestar a ningún diálogo. Con
                                 --status manda dos mensajes fijos y gasta de esa cuenta:
                                 solo con permiso expreso de su dueño. Acaba con su mismo
                                 código: 1 si no llega o no sale bien y 2 si los
                                 argumentos no valen. Con --help dice cuáles admite. Solo en
                                 local: con la variable CI puesta se niega, y `check` no lo
                                 ejecuta.
  bench --quick [--write-base]   Compila tg-bench optimizado y ejecuta cada benchmark una vez,
                                 con una entrada pequeña. En Windows y macOS comprueba que
                                 funcionan. En Linux cuenta sus instrucciones con cachegrind
                                 (necesita valgrind) y falla si una sube más de un 2 % sobre
                                 bench/base-quick.json, que está en git; --write-base escribe
                                 ese archivo con lo contado. CI lo ejecuta sin --write-base.
  bench --full                   Mide de verdad, dos o tres minutos y con la máquina quieta, y
                                 añade una línea a bench/history.jsonl. Se ejecuta en local
                                 antes de cada etiqueta.
  fetch-native [--check]         Descarga a target/native/ las dos bibliotecas nativas, el par
                                 de ConPTY y libghostty-vt, que son para Windows x64, y las
                                 comprueba con los hashes fijados. Lo que ya está bien no se
                                 vuelve a bajar. Necesita red, curl y PowerShell 7. Con
                                 --check solo comprueba lo instalado, sin red. `check` no lo
                                 ejecuta.
  build-ghostty [--check]        Solo en Linux x86_64 y macOS aarch64: baja Zig 0.17.0 y el
                                 código de Ghostty en el commit fijado, compila libghostty-vt
                                 como biblioteca estática y la deja en target/native/, con las
                                 cabeceras fijadas. Ejecuta lo que baja (Zig y el build.zig de
                                 Ghostty). Lo que ya está bien no se vuelve a compilar.
                                 Necesita red, curl, tar y git. Con --check solo comprueba lo
                                 instalado, sin red. En Windows y en otros sistemas no hace
                                 nada. `check` no lo ejecuta.
  third-party PLATAFORMA ARCHIVO
                                 Escribe en ARCHIVO las licencias de lo que la app lleva
                                 dentro en esa plataforma, como x86_64-pc-windows-msvc. Las
                                 lee de los paquetes que ha bajado cargo, del toolchain, de
                                 target/native/ y de la carpeta de las fuentes. `check` no lo
                                 ejecuta.
  dist [--for-testing]           Junta en target/dist/app/ lo que se instala en Windows: la app
                                 ya compilada con --release, sus bibliotecas y sus fuentes,
                                 comprobadas con los hashes fijados, y las licencias.
                                 Mientras falte alguna licencia se niega, salvo con
                                 --for-testing, que deja escrito dentro que no se puede
                                 repartir. En otros sistemas no hace nada. `check` no lo
                                 ejecuta.
  icon                           Dibuja el icono de la app y lo guarda en
                                 crates/bins/tg-app/assets/termigod.ico, que está en git. Un
                                 test falla si el guardado no es el que se dibuja.
  installer                      Hace el instalador de Windows con lo que dejó `dist`, sin
                                 firmar, en target/dist/installer/. Baja vpk, de Velopack, a
                                 target/vpk/ (147 MB), lo comprueba y lo ejecuta. Necesita red,
                                 curl y el SDK de .NET. Lo lanza el workflow del instalador, y
                                 no `check`.
  mutants NÚMERO MINUTOS RESUMEN
                                 Solo en un CI de Linux: cambia el código del núcleo de una
                                 forma cada vez, con cargo-mutants 27.1.0, y cuenta los
                                 cambios que ningún test nota. Prueba el trozo que le toca a
                                 la ejecución NÚMERO, y escribe en RESUMEN las cuentas y las
                                 líneas de código y de tests de cada crate. Con cambios sin
                                 notar acaba bien; si no prueba ninguno, mal. `check` no lo
                                 ejecuta.
  gpui-canary INFORME            Solo en un CI: pone en Cargo.toml y en Cargo.lock las
                                 versiones más nuevas de los cuatro crates de GPUI, compila
                                 crates/ui y crates/bins y pasa sus tests. Lo que falla lo
                                 repite con las versiones fijadas: si con ellas acaba bien,
                                 escribe en INFORME qué; si no, no se lo achaca a las nuevas.
                                 Necesita red. `check` no lo ejecuta.
  first-screens RESUMEN          Solo en un CI: baja Claude Code, Codex y opencode, en las
                                 versiones fijadas y comprobados con su resumen, y lanza cada
                                 uno dentro del terminal de Termigod, sin ventana y sin
                                 ninguna cuenta, hasta su primera pantalla. No les contesta.
                                 Escribe en RESUMEN cómo le ha ido a cada uno, y acaba mal si
                                 falla alguno. Necesita red. `check` no lo ejecuta.
  help                           Muestra esta ayuda.
";

fn main() -> ExitCode {
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    exit_code(run(&args))
}

/// Con qué código acaba `xtask`. Si algo falló, antes dice por qué.
fn exit_code(result: Result<(), Failure>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure { code, message }) => {
            eprintln!("error: {message}");
            ExitCode::from(code)
        }
    }
}

/// Por qué acaba mal un comando.
#[derive(Debug, PartialEq, Eq)]
struct Failure {
    /// El código de salida, que no es 0. Es 1, salvo en `vt-suite`, `vt-fuzz` y
    /// `agent-smoke`, que dan el del programa que ejecutan.
    code: u8,
    message: String,
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self { code: 1, message }
    }
}

fn run(args: &[OsString]) -> Result<(), Failure> {
    let ci = env::var_os("CI");
    let cargo = Command::new(cargo_program());
    run_in(args, cargo, &workspace_root(), ci.as_deref())
}

/// Como `run`, con el `cargo` y la raíz del workspace que usan `vt-suite`,
/// `vt-fuzz`, `agent-smoke` y `bench`, y lo que vale la variable `CI`, que miran
/// `agent-smoke`, `mutants`, `gpui-canary` y `first-screens`: un test les da los de un proyecto de
/// mentira. Los demás comandos no los miran.
fn run_in(
    args: &[OsString],
    cargo: Command,
    root: &Path,
    ci: Option<&OsStr>,
) -> Result<(), Failure> {
    let Some((command, rest)) = args.split_first() else {
        print!("{USAGE}");
        return Ok(());
    };
    let result = match command.to_str() {
        Some("check") if rest.is_empty() => check(),
        Some("check") => Err("`check` no admite argumentos".to_owned()),
        Some("layers") => layers::run(&cargo_program(), &manifest_argument("layers", rest)?),
        Some("owners") => owners::run(&cargo_program(), &manifest_argument("owners", rest)?),
        Some("lints") => lints::run(&cargo_program(), &manifest_argument("lints", rest)?),
        Some("vt-suite") => return testkit::vt_suite(cargo, root, rest),
        Some("vt-fuzz") => return testkit::vt_fuzz(cargo, root, rest),
        Some("agent-smoke") => return testkit::agent_smoke(cargo, root, rest, ci),
        Some("bench") => bench::run(cargo, root, rest),
        Some("fetch-native") => native::run(rest, &workspace_root()),
        Some("build-ghostty") => build_ghostty::run(rest, &workspace_root()),
        Some("third-party") => third_party::run(&cargo_program(), root, rest),
        Some("dist") => dist::run(&cargo_program(), root, rest),
        Some("icon") => icon::run(root, rest),
        Some("installer") => installer::run(root, rest),
        Some("mutants") => mutants::run(&cargo_program(), root, rest, ci),
        Some("gpui-canary") => gpui_canary::run(&cargo_program(), root, rest, ci),
        Some("first-screens") => first_screens::run(cargo, root, rest, ci),
        Some("help" | "--help" | "-h") => {
            print!("{USAGE}");
            Ok(())
        }
        _ => Err(format!(
            "comando desconocido: {}\n\n{USAGE}",
            command.to_string_lossy()
        )),
    };
    result.map_err(Failure::from)
}

/// Los argumentos con los que `check` lanza `cargo nextest`. Cierran las
/// vías por las que cargo-nextest cambia lo que hace sin tocar el archivo que
/// vigila `nextest_config.rs`:
///
/// - `--config-file`: la configuración es la del repositorio, la que se acaba
///   de comprobar. Con el archivo dado así, cargo-nextest falla si falta.
/// - `--user-config-file none`: no lee la configuración de la carpeta
///   personal de quien lo ejecuta.
/// - `--profile default`: sin esto, la variable `MIRI_SYSROOT` elige el
///   perfil `default-miri`.
/// - `--no-tests fail`: que no haya ningún test es un error.
///
/// Y `--no-fail-fast`: con uno que falla se pasan también los demás, para que una vuelta
/// del CI diga todo lo que falla en ese sistema, y no lo primero.
///
/// Las variables de entorno de cargo-nextest las quita `Tool::command`.
const NEXTEST_ARGS: [&str; 12] = [
    "run",
    "--workspace",
    "--all-features",
    "--config-file",
    nextest_config::FILE,
    "--user-config-file",
    "none",
    "--profile",
    "default",
    "--no-tests",
    "fail",
    "--no-fail-fast",
];

/// `fake-agent`, el programa de mentira de muchos tests, compilado antes que ellos.
///
/// Si no lo está, lo compila el primer test que lo pide, y en un runner eso son de 30 a 60
/// segundos dentro de un test, de los 120 que le da cargo-nextest, y con los demás núcleos
/// ocupados mientras otros tests miden tiempos (nota 0001, «Decisiones (2026-12-26)»). Con
/// estos argumentos, que son los de `tg-testkit/src/fake_agent/locate.rs`, a ese test ya
/// solo le queda comprobar que está al día.
const FAKE_AGENT_ARGS: [&str; 10] = [
    "build",
    "--release",
    "--locked",
    "--offline",
    "--package",
    "tg-testkit",
    "--bin",
    "fake-agent",
    "--target-dir",
    "target/fake-agent",
];

/// cargo-nextest no ejecuta los doctests (medido el 2026-12-19 con la
/// 0.9.154: un doctest que falla no lo hace fallar), así que los lanza cargo.
/// Con un workspace sin ninguna biblioteca, este comando falla («no library
/// targets found»); con bibliotecas sin doctests, pasa con cero tests.
///
/// El límite de tiempo de `.config/nextest.toml` no vale aquí: `cargo test`
/// no tiene ninguno, y un doctest colgado deja `check` esperando.
const DOCTEST_ARGS: [&str; 4] = ["test", "--doc", "--workspace", "--all-features"];

/// Las revisiones de cargo-deny que no necesitan red: licencias, vetos (de
/// ahí salen los avisos de versiones duplicadas) y fuentes. `--config` le
/// dice qué configuración usar, la que vigila `deny_config.rs`; sin él, la
/// buscaría por su cuenta, también en las carpetas superiores.
const DENY_LOCAL_ARGS: [&str; 6] = [
    "--config",
    deny_config::FILE,
    "check",
    "licenses",
    "bans",
    "sources",
];

/// Descarga con git la base de avisos de RustSec. Necesita red.
const DENY_FETCH_ARGS: [&str; 4] = ["--config", deny_config::FILE, "fetch", "db"];

/// La revisión de avisos de seguridad y de versiones retiradas, con la base
/// recién descargada. `--offline` evita que la descargue otra vez.
///
/// `-D index-failure`: las versiones retiradas las mira en la copia local del
/// índice de crates.io, la que deja cargo en su carpeta. Si no puede leerla,
/// cargo-deny 0.22.3 solo avisa («unable to check for yanked crates») y
/// acaba bien, con lo que esa mitad del paso se saltaría sin que `check`
/// fallara (medido el 2026-12-19 con una carpeta de cargo sin índice). Con
/// esta opción es un error. En una carpeta de cargo nueva, la copia la crea
/// el primer comando de cargo que resuelve las dependencias con red, como
/// `cargo metadata --locked` (medido el mismo día).
const DENY_ADVISORIES_ARGS: [&str; 7] = [
    "--config",
    deny_config::FILE,
    "--offline",
    "check",
    "-D",
    "index-failure",
    "advisories",
];

/// Lo que se añade al error cuando no se pudo descargar la base de avisos.
const NO_NETWORK: &str = "Este paso descarga con git la base de avisos de seguridad de RustSec \
                          (https://github.com/RustSec/advisory-db) y necesita red y `git`. Sin \
                          ella falla: no se salta ni se conforma con la base que ya haya en el \
                          disco. Es el último paso: los demás ya han pasado";

/// Lo que ejecuta CI, que después lanza además `vt-suite` y `bench --quick`. Se
/// detiene en el primer paso que falla.
///
/// CI no pasa por el alias de `.cargo/config.toml` ni por `cargo run`. Compila
/// con `cargo build --locked --package xtask` y después ejecuta el binario:
/// `./target/debug/xtask check`. Con `cargo run`, un `runner` de la
/// configuración de cargo podría ejecutar otro programa en su lugar (ver
/// `cargo_config.rs`).
///
/// Los tests los ejecuta cargo-nextest y las dependencias las revisa
/// cargo-deny (ver `tools.rs`). Solo el último paso necesita red: sin ella,
/// todo lo demás se comprueba igual y `check` falla al final, diciéndolo.
fn check() -> Result<(), String> {
    let root = workspace_root();
    let started = Instant::now();

    // Primero, porque la configuración de cargo afecta a todos los demás.
    step("configuración de cargo", || cargo_config::run(&root))?;
    // Antes de usarlas: las versiones, y la configuración que van a leer.
    step("herramientas", || tools::run(&cargo_program(), &root))?;
    step("configuración de deny", || deny_config::run(&root))?;
    step("configuración de nextest", || nextest_config::run(&root))?;
    step("formato", || cargo(&root, &["fmt", "--all", "--check"]))?;
    step("capas", || {
        layers::run(&cargo_program(), &root.join("Cargo.toml"))
    })?;
    // Junto a las capas: las dos miran quién depende de qué.
    step("dueños", || {
        owners::run(&cargo_program(), &root.join("Cargo.toml"))
    })?;
    step("lints", || {
        lints::run(&cargo_program(), &root.join("Cargo.toml"))
    })?;
    step("deny: licencias, fuentes y duplicados", || {
        tool(&root, &tools::DENY, &DENY_LOCAL_ARGS)
    })?;
    step("clippy", || {
        cargo(
            &root,
            &[
                "clippy",
                "--workspace",
                "--all-targets",
                "--all-features",
                "--",
                "-D",
                "warnings",
            ],
        )
    })?;
    // Detrás de clippy, que ya ha bajado las dependencias: este va sin red.
    step("programa de los tests", || cargo(&root, &FAKE_AGENT_ARGS))?;
    step("tests", || {
        let mut command = tools::NEXTEST.command(&cargo_program(), &root);
        command.args(NEXTEST_ARGS);
        let line = format!("cargo nextest {}", NEXTEST_ARGS.join(" "));
        nextest_run::run(command, &line, io::stderr())
    })?;
    step("doctests", || cargo(&root, &DOCTEST_ARGS))?;
    // Al final, porque es el único que necesita red.
    step("deny: avisos de seguridad", || {
        tool(&root, &tools::DENY, &DENY_FETCH_ARGS)
            .map_err(|error| format!("{error}. {NO_NETWORK}"))?;
        tool(&root, &tools::DENY, &DENY_ADVISORIES_ARGS)
    })?;

    println!(
        "check: todo correcto ({:.1} s)",
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

/// El `Cargo.toml` que revisa un comando: el de este repositorio, o el que se
/// le pase con `--manifest-path`.
fn manifest_argument(command: &str, args: &[OsString]) -> Result<PathBuf, String> {
    match args {
        [] => Ok(workspace_root().join("Cargo.toml")),
        [flag, path] if flag == "--manifest-path" => Ok(PathBuf::from(path)),
        _ => Err(format!("uso: cargo xtask {command} [--manifest-path RUTA]")),
    }
}

/// Ejecuta un paso de `check`, anunciándolo y midiendo cuánto tarda.
fn step(name: &str, run: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    println!("==> {name}");
    let started = Instant::now();
    let result = run();
    let seconds = started.elapsed().as_secs_f64();
    match result {
        Ok(()) => {
            println!("    {name}: correcto ({seconds:.1} s)");
            Ok(())
        }
        Err(error) => Err(format!("paso `{name}` ({seconds:.1} s): {error}")),
    }
}

/// Ejecuta `cargo <args>` en `directory`, mostrando su salida tal cual.
fn cargo(directory: &Path, args: &[&str]) -> Result<(), String> {
    let mut command = Command::new(cargo_program());
    command.args(args).current_dir(directory);
    finish(&mut command, &format!("cargo {}", args.join(" ")))
}

/// Ejecuta `cargo <subcomando de la herramienta> <args>` en `directory`,
/// mostrando su salida tal cual. Se lanza sin las variables de entorno con
/// las que cargo-nextest cambia lo que hace (ver `tools::is_tool_variable`).
fn tool(directory: &Path, tool: &Tool, args: &[&str]) -> Result<(), String> {
    let mut command = tool.command(&cargo_program(), directory);
    command.args(args);
    finish(
        &mut command,
        &format!("cargo {} {}", tool.subcommand, args.join(" ")),
    )
}

/// Ejecuta `command` y convierte en error que no arranque o que acabe mal.
/// `command_line` es como se nombra en los mensajes.
fn finish(command: &mut Command, command_line: &str) -> Result<(), String> {
    let status = command
        .status()
        .map_err(|error| format!("no se pudo ejecutar `{command_line}`: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("`{command_line}` falló ({status})"))
    }
}

/// El mismo `cargo` que lanzó este programa. Cargo lo deja en la variable de
/// entorno `CARGO`; así no se mezclan versiones del toolchain.
fn cargo_program() -> OsString {
    env::var_os("CARGO").unwrap_or_else(|| "cargo".into())
}

/// Raíz del workspace: la carpeta que contiene a `xtask/`.
fn workspace_root() -> PathBuf {
    let xtask_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    xtask_dir.parent().unwrap_or(xtask_dir).to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ci_compila_xtask_y_ejecuta_el_binario_sin_cargo_run() {
        let workflow =
            std::fs::read_to_string(workspace_root().join(".github/workflows/ci.yml")).unwrap();
        let commands: Vec<&str> = workflow
            .lines()
            .filter_map(|line| line.trim().strip_prefix("run: "))
            .collect();

        let build = commands
            .iter()
            .position(|command| *command == "cargo build --locked --package xtask");
        let check = commands
            .iter()
            .position(|command| *command == "./target/debug/xtask check");
        assert!(
            build.is_some() && check.is_some() && build < check,
            "{commands:?}"
        );
        // Con `cargo run`, un `runner` de la configuración de cargo puede
        // ejecutar otro programa en lugar de xtask.
        assert!(
            commands
                .iter()
                .all(|command| !command.contains("cargo run")),
            "{commands:?}"
        );
    }

    #[test]
    fn ci_descarga_las_bibliotecas_nativas_con_el_binario_y_antes_del_check() {
        let workflow =
            std::fs::read_to_string(workspace_root().join(".github/workflows/ci.yml")).unwrap();
        let commands: Vec<&str> = workflow
            .lines()
            .filter_map(|line| line.trim().strip_prefix("run: "))
            .collect();
        let position = |wanted: &str| commands.iter().position(|command| *command == wanted);

        // Con el binario ya compilado, como `check`, y antes que él: los tests
        // que usen las bibliotecas las tienen que encontrar en su sitio.
        let build = position("cargo build --locked --package xtask");
        let fetch = position("./target/debug/xtask fetch-native");
        let check = position("./target/debug/xtask check");
        assert!(
            build.is_some() && build < fetch && fetch < check,
            "{commands:?}"
        );
        // Una sola vez, y sin ninguna opción.
        assert_eq!(
            commands
                .iter()
                .filter(|command| command.contains("fetch-native"))
                .count(),
            1,
            "{commands:?}"
        );
    }

    /// Las líneas del workflow de CI, sin espacios a los lados.
    fn workflow_lines() -> Vec<String> {
        lines_of("ci.yml")
    }

    fn lines_of(workflow: &str) -> Vec<String> {
        std::fs::read_to_string(workspace_root().join(".github/workflows").join(workflow))
            .unwrap()
            .lines()
            .map(|line| line.trim().to_owned())
            .collect()
    }

    #[test]
    fn ci_instala_las_herramientas_en_la_version_que_exige_check() {
        let lines = workflow_lines();
        let position = |wanted: &str| lines.iter().position(|line| line == wanted);

        // Las mismas versiones que `tools.rs`, que es donde se declaran.
        let wanted: Vec<String> = tools::TOOLS
            .iter()
            .map(|tool| format!("{}@{}", tool.package, tool.version))
            .collect();
        let install = position(&format!("tool: {}", wanted.join(",")));
        assert!(install.is_some(), "{wanted:?}\n{lines:#?}");
        // Sin `fallback: none`, la acción va a buscar a otro sitio la versión
        // que no conoce.
        assert!(position("fallback: none").is_some(), "{lines:#?}");
        // Antes de ejecutar `check`, que es quien las usa.
        let check = position("run: ./target/debug/xtask check");
        assert!(check.is_some() && install < check, "{lines:#?}");
        // Y de ninguna otra forma: ni la última versión ni compiladas.
        assert!(
            lines.iter().all(|line| !line.contains("cargo install")
                && !line.contains("cargo-binstall")
                && !line.contains("@latest")),
            "{lines:#?}"
        );
    }

    #[test]
    fn ci_fija_cada_accion_por_su_commit() {
        let ci = actions_of("ci.yml");
        assert_eq!(ci.len(), 5, "{ci:?}");
        // El checkout y las cachés del instalador son las mismas que las del CI, y no trae otra:
        // subir un archivo sería repartir la app (nota 0014, puntos 20 a 30).
        let mut installer = actions_of("installer.yml");
        installer.retain(|action| !ci.contains(action));
        assert!(installer.is_empty(), "{installer:?}");
        // Los trabajos nocturnos añaden una, con la que se guarda la lista de mutantes, y la mitad
        // de otra de las del CI, la que recupera una caché sin guardarla después.
        let mut nightly = actions_of("nightly.yml");
        nightly.retain(|action| !ci.contains(action));
        assert_eq!(nightly.len(), 2, "{nightly:?}");
        assert!(nightly[0].starts_with("actions/upload-artifact@"));
        let whole = nightly[1].replace("actions/cache/restore@", "actions/cache@");
        assert!(ci.contains(&whole) && whole != nightly[1], "{nightly:?}");
    }

    /// Los workflows de un repositorio público los lanza el PR de cualquiera, y lo que dejan lo
    /// ve cualquiera. Mira todos los que haya, también uno que se añada después.
    #[test]
    fn ningun_workflow_da_a_un_pr_de_fuera_mas_que_leer() {
        let mut files = 0;
        for file in std::fs::read_dir(workspace_root().join(".github/workflows")).unwrap() {
            let path = file.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            let written: Vec<&str> = text
                .lines()
                .filter(|line| !line.trim_start().starts_with('#'))
                .collect();
            let has = |part: &str| written.iter().any(|line| line.contains(part));
            let path = path.display();
            // Los que corren con el permiso y los secretos de `main` sobre algo que ha escrito
            // otro.
            for trigger in ["pull_request_target", "workflow_run", "issue_comment"] {
                assert!(!has(trigger), "{path}: {trigger}");
            }
            assert!(written.contains(&"permissions:"), "{path}");
            assert!(written.contains(&"  contents: read"), "{path}");
            for given in [": write", "write-all", "secrets", "github.token"] {
                assert!(!has(given), "{path}: {given}");
            }
            // Ni la app ni el instalador, que todavía no se pueden repartir: lo único que se
            // guarda es la lista de mutantes.
            let kept: Vec<&str> = text
                .split("uses: actions/upload-artifact@")
                .skip(1)
                .map(|step| step.split("\n\n").next().unwrap())
                .collect();
            for step in &kept {
                let paths: Vec<&str> = step
                    .lines()
                    .map(str::trim)
                    .filter(|line| line.contains("target"))
                    .collect();
                assert_eq!(
                    paths,
                    ["target/mutantes.md", "target/mutants/mutants.out"],
                    "{path}"
                );
            }
            files += 1;
        }
        assert_eq!(files, 3);
    }

    /// GitHub da 10 GB de cachés por repositorio y tira las más viejas: si cada PR guardara la
    /// suya, `main` se quedaría sin ninguna.
    #[test]
    fn la_cache_de_compilacion_solo_la_guarda_main() {
        let steps = workflow_steps();
        let (_, lines) = workflow_step(&steps, "Caché de compilación");
        let written: Vec<&String> = lines[2..].iter().filter(|line| !line.is_empty()).collect();
        assert_eq!(
            written,
            ["with:", "save-if: ${{ github.ref == 'refs/heads/main' }}"]
        );
    }

    /// Las acciones que usa un workflow, comprobando que cada una va fijada por su commit.
    fn actions_of(workflow: &str) -> Vec<String> {
        let lines = lines_of(workflow);
        let actions: Vec<&str> = lines
            .iter()
            .filter_map(|line| {
                line.strip_prefix("uses: ")
                    .or(line.strip_prefix("- uses: "))
            })
            .collect();

        for action in &actions {
            // `dueño/acción@<commit de 40 cifras> # v<versión>`.
            let (name, rest) = action.split_once('@').unwrap();
            let (commit, version) = rest.split_once(" # v").unwrap();
            assert!(name.contains('/'), "{action}");
            assert_eq!(commit.len(), 40, "{action}");
            assert!(
                commit
                    .chars()
                    .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)),
                "{action}"
            );
            assert!(
                version.split('.').all(|part| part.parse::<u32>().is_ok()),
                "{action}"
            );
        }
        actions.into_iter().map(str::to_owned).collect()
    }

    /// Los pasos del job, en orden, cada uno con sus líneas sin espacios a
    /// los lados y sin los comentarios. Un paso empieza en la línea que
    /// abre su elemento de la lista (`- name: ` o `- uses: `).
    fn workflow_steps() -> Vec<Vec<String>> {
        let mut steps: Vec<Vec<String>> = Vec::new();
        for line in workflow_lines() {
            if line.starts_with('#') {
                continue;
            }
            if line.starts_with("- name: ") || line.starts_with("- uses: ") {
                steps.push(vec![line]);
            } else if let Some(step) = steps.last_mut() {
                step.push(line);
            }
        }
        steps
    }

    /// La posición del paso que se llama `name` y sus líneas.
    fn workflow_step(steps: &[Vec<String>], name: &str) -> (usize, Vec<String>) {
        let wanted = format!("- name: {name}");
        let found: Vec<usize> = (0..steps.len())
            .filter(|index| steps[*index][0] == wanted)
            .collect();
        assert_eq!(found.len(), 1, "{name}: {steps:#?}");
        (found[0], steps[found[0]].clone())
    }

    #[test]
    fn ci_compila_libghostty_fuera_de_windows_tras_fetch_native_y_antes_del_check() {
        let steps = workflow_steps();
        let (rust_cache, rust_cache_lines) = workflow_step(&steps, "Caché de compilación");
        let (fetch, _) = workflow_step(&steps, "Bibliotecas nativas");
        let (cache, cache_lines) = workflow_step(&steps, "Caché de libghostty-vt compilada");
        let (zig_cache, _) = workflow_step(&steps, "Caché de Zig");
        let (build, build_lines) = workflow_step(&steps, "Compilar libghostty-vt");
        let (verify, verify_lines) = workflow_step(&steps, "Comprobar libghostty-vt");
        let (check, _) = workflow_step(&steps, "xtask check");

        // Las dos cachés propias se restauran después de la de compilación,
        // que restaura `target/` entera, y sus pasos posteriores, los que
        // guardan, corren antes que el de aquella, que al guardar borra los
        // archivos de `target/native/`: los pasos posteriores van en orden
        // inverso.
        assert!(
            rust_cache_lines
                .iter()
                .any(|line| line.starts_with("uses: Swatinem/rust-cache@")),
            "{rust_cache_lines:?}"
        );
        assert!(
            rust_cache < fetch && fetch < cache && cache < zig_cache && zig_cache < build,
            "{steps:#?}"
        );
        // Compila y después comprueba, antes de `check`.
        assert!(build < verify && verify < check, "{steps:#?}");
        assert!(
            build_lines.contains(&"run: ./target/debug/xtask build-ghostty".to_owned()),
            "{build_lines:?}"
        );
        assert!(
            verify_lines.contains(&"run: ./target/debug/xtask build-ghostty --check".to_owned()),
            "{verify_lines:?}"
        );
        // Los tres, solo fuera de Windows: allí se usa la DLL oficial.
        for lines in [&cache_lines, &build_lines, &verify_lines] {
            assert!(
                lines.contains(&"if: runner.os != 'Windows'".to_owned()),
                "{lines:?}"
            );
        }
        // Una sola vez cada orden, y ningún otro paso nombra el comando.
        let commands: Vec<&String> = steps
            .iter()
            .flatten()
            .filter(|line| line.contains("build-ghostty"))
            .collect();
        assert_eq!(commands.len(), 2, "{commands:?}");
    }

    #[test]
    fn ci_ejecuta_vt_suite_en_los_cuatro_runners_tras_el_check() {
        let steps = workflow_steps();
        let (check, _) = workflow_step(&steps, "xtask check");
        let (suite, lines) = workflow_step(&steps, "xtask vt-suite");
        let (unchanged, _) = workflow_step(&steps, "Sin archivos modificados");
        // Después de `check`, que ya ha compilado el binario, y antes de mirar
        // si algo reescribió un archivo del repositorio.
        assert!(check < suite && suite < unchanged, "{steps:#?}");
        // Sin argumentos ni condiciones.
        let lines: Vec<&str> = lines[1..]
            .iter()
            .map(String::as_str)
            .filter(|line| !line.is_empty())
            .collect();
        assert_eq!(lines, ["run: ./target/debug/xtask vt-suite"]);

        // El job va siempre en los cuatro runners, también en las subidas a un
        // PR. La única condición es la que deja fuera los PR de otro
        // repositorio, y un paso que falla lo hace fallar: nada en el workflow
        // lo perdona.
        let workflow = workflow_lines();
        let written = || workflow.iter().filter(|line| !line.starts_with('#'));
        let job: Vec<&str> = written()
            .map(String::as_str)
            .skip_while(|line| *line != "jobs:")
            .take_while(|line| *line != "steps:")
            .collect();
        for line in [
            "runs-on: ${{ matrix.os }}",
            "os: [windows-2025, windows-2022, macos-15, ubuntu-24.04]",
        ] {
            assert!(job.contains(&line), "{line}: {job:#?}");
        }
        let conditions: Vec<&&str> = job
            .iter()
            .filter(|line| line.starts_with("if:") || line.starts_with("exclude:"))
            .collect();
        assert_eq!(
            conditions,
            [&"if: github.event_name != 'pull_request' || \
                  github.event.pull_request.head.repo.full_name == github.repository"],
            "{job:#?}"
        );
        assert!(
            written().all(|line| !line.contains("continue-on-error")),
            "{workflow:#?}"
        );
    }

    #[test]
    fn ci_ejecuta_bench_quick_tras_vt_suite_con_valgrind_en_linux() {
        let steps = workflow_steps();
        let (suite, _) = workflow_step(&steps, "xtask vt-suite");
        let (install, install_lines) = workflow_step(&steps, "Instalar valgrind");
        let (bench, bench_lines) = workflow_step(&steps, "xtask bench --quick");
        let (unchanged, _) = workflow_step(&steps, "Sin archivos modificados");
        assert!(
            suite < install && install < bench && bench < unchanged,
            "{steps:#?}"
        );
        let written = |lines: &[String]| -> Vec<String> {
            let lines = lines[1..].iter().filter(|line| !line.is_empty());
            lines.cloned().collect()
        };
        // En los cuatro runners: sin condiciones, y sin escribir la base.
        assert_eq!(
            written(&bench_lines),
            ["run: ./target/debug/xtask bench --quick"]
        );
        // Solo en Linux y solo si falta.
        assert_eq!(
            written(&install_lines),
            [
                "if: runner.os == 'Linux'",
                "run: command -v valgrind || { sudo apt-get update && sudo apt-get install --yes \
                 --no-install-recommends valgrind; }",
            ]
        );
        // Ningún otro paso lo ejecuta, y del sistema solo se instala eso y lo que enlaza
        // GPUI.
        for (text, expected) in [("xtask bench", 1), ("apt-get", 2)] {
            let runs = steps
                .iter()
                .filter(|step| step[1..].iter().any(|line| line.contains(text)));
            assert_eq!(runs.count(), expected, "{text}");
        }
        // Y el workflow sigue sin más permiso que leer.
        let workflow = workflow_lines();
        let permissions = workflow.iter().position(|line| line == "permissions:");
        let next = permissions.map(|index| (&*workflow[index + 1], &*workflow[index + 2]));
        assert_eq!(next, Some(("contents: read", "")));
        let mentions = workflow.iter().filter(|line| line.contains("permissions"));
        assert_eq!(mentions.count(), 1);
    }

    /// `agent-smoke` usa la cuenta de quien lo lanza: solo se lanza a mano. Sin ninguna, lo lanza
    /// `first-screens`.
    #[test]
    fn ni_check_ni_ningun_workflow_nombran_agent_smoke() {
        let check = include_str!("main.rs")
            .split("\nfn check() ")
            .nth(1)
            .and_then(|rest| rest.split("\n}\n").next())
            .unwrap();
        // Es la función entera: llega hasta el último paso.
        assert!(check.contains("DENY_ADVISORIES_ARGS"), "{check}");
        let mut texts = vec![check.to_owned()];
        for file in std::fs::read_dir(workspace_root().join(".github/workflows")).unwrap() {
            texts.push(std::fs::read_to_string(file.unwrap().path()).unwrap());
        }
        assert!(texts.iter().any(|text| text.contains("xtask vt-suite")));
        for text in texts {
            assert!(!text.contains("agent-smoke"), "{text}");
            // `check` lo llamaría con el nombre de su función.
            assert!(!text.contains("agent_smoke"), "{text}");
        }
    }

    #[test]
    fn ci_instala_lo_que_enlaza_gpui_antes_de_check_y_solo_en_linux() {
        let steps = workflow_steps();
        let (install, lines) = workflow_step(&steps, "Instalar lo que enlaza GPUI");
        let (check, _) = workflow_step(&steps, "xtask check");

        assert!(install < check, "{steps:#?}");
        let written: Vec<&String> = lines[1..].iter().filter(|line| !line.is_empty()).collect();
        assert_eq!(
            written,
            [
                "if: runner.os == 'Linux'",
                "run: |",
                "sudo apt-get update",
                "sudo apt-get install --yes --no-install-recommends \\",
                "libfontconfig-dev libwayland-dev libx11-xcb-dev libxkbcommon-x11-dev",
            ]
        );
    }

    #[test]
    fn xtask_acaba_con_el_codigo_del_fallo() {
        assert_eq!(exit_code(Ok(())), ExitCode::SUCCESS);
        for code in [1, 2, 101] {
            let message = "de mentira".to_owned();
            let result = Err(Failure { code, message });
            assert_eq!(exit_code(result), ExitCode::from(code));
        }
    }

    /// El valor de la línea `field: valor` de un paso, si la lleva.
    fn step_field<'a>(lines: &'a [String], field: &str) -> Option<&'a str> {
        let prefix = format!("{field}: ");
        lines
            .iter()
            .find_map(|line| line.strip_prefix(prefix.as_str()))
    }

    /// Lo que guarda un paso de `actions/cache`: su carpeta y el prefijo con
    /// el que recupera una caché de otra clave. Comprueba de paso que
    /// la acción va fijada por su commit (lo mira también
    /// `ci_fija_cada_accion_por_su_commit`), que guarda una sola carpeta y
    /// que la clave cambia con el sistema y con cualquier valor fijado: los
    /// de Zig y de Ghostty están en `build_ghostty.rs`, y las cabeceras y la
    /// licencia, en `native.rs`.
    fn cache_step(lines: &[String]) -> (String, String) {
        assert!(
            lines
                .iter()
                .any(|line| line.starts_with("uses: actions/cache@") && line.contains(" # v")),
            "{lines:?}"
        );
        let path = step_field(lines, "path").unwrap_or_default();
        let key = step_field(lines, "key").unwrap_or_default();
        for part in [
            "${{ runner.os }}",
            "${{ runner.arch }}",
            "${{ hashFiles('xtask/src/native.rs', 'xtask/src/build_ghostty.rs') }}",
        ] {
            assert!(key.contains(part), "{part}: {key}");
        }
        // Con otra clave se recupera la de antes por el prefijo.
        let prefix = key.split("${{ hashFiles").next().unwrap_or_default();
        assert!(prefix.ends_with('-'), "{key}");
        let restore = lines.iter().position(|line| line == "restore-keys: |");
        assert!(restore.is_some(), "{lines:?}");
        assert_eq!(
            lines.get(restore.map_or(0, |index| index + 1)),
            Some(&prefix.to_owned()),
            "{lines:?}"
        );
        (path.to_owned(), prefix.to_owned())
    }

    #[test]
    fn la_cache_de_libghostty_guarda_la_biblioteca_y_la_de_zig_solo_si_hay_que_compilar() {
        let steps = workflow_steps();
        let (_, library_lines) = workflow_step(&steps, "Caché de libghostty-vt compilada");
        let (_, zig_lines) = workflow_step(&steps, "Caché de Zig");
        let recipe = build_ghostty::recipe(&build_ghostty::systems()[0]);

        // Cada carpeta en su caché, donde las deja el comando: la biblioteca
        // y la caché de Zig, las dos en `target/native/` de la raíz.
        let (library_path, library_prefix) = cache_step(&library_lines);
        let (zig_path, zig_prefix) = cache_step(&zig_lines);
        assert_eq!(library_path, format!("target/native/{}", recipe.folder));
        assert_eq!(
            zig_path,
            format!("target/native/{}", build_ghostty::ZIG_CACHE)
        );
        // Con prefijos distintos: ninguna recupera la otra.
        assert!(
            !library_prefix.starts_with(&zig_prefix) && !zig_prefix.starts_with(&library_prefix),
            "{library_prefix} {zig_prefix}"
        );
        // La de Zig solo sirve para compilar: no se baja ni se guarda si la
        // biblioteca llegó con su clave exacta, que ya es la fijada.
        let id = step_field(&library_lines, "id").unwrap_or_default();
        assert!(!id.is_empty(), "{library_lines:?}");
        assert_eq!(
            step_field(&zig_lines, "if"),
            Some(
                format!("runner.os != 'Windows' && steps.{id}.outputs.cache-hit != 'true'")
                    .as_str()
            ),
            "{zig_lines:?}"
        );
    }

    /// `true` si `args` lleva `flag` seguido de `value`.
    fn has_pair(args: &[&str], flag: &str, value: &str) -> bool {
        args.windows(2).any(|pair| pair == [flag, value])
    }

    /// Con otros argumentos cargo lo compilaría dos veces, y el test que lo pide esperaría
    /// igual que antes.
    #[test]
    fn el_programa_de_los_tests_se_compila_como_lo_compilan_ellos_y_antes() {
        let locate = "crates/core/tg-testkit/src/fake_agent/locate.rs";
        let locate = std::fs::read_to_string(workspace_root().join(locate)).unwrap();
        let args = locate.split_once("let args = [").unwrap().1;
        let args = args.split_once("];").unwrap().0;
        let args: Vec<&str> = args.split('"').skip(1).step_by(2).collect();
        // Los de detrás dicen cómo se enseña lo que pasa, y no cambian lo que se compila.
        let (same, shown) = args.split_at(FAKE_AGENT_ARGS.len() - 2);
        assert_eq!(same, &FAKE_AGENT_ARGS[..same.len()]);
        assert_eq!(
            shown,
            [
                "--color",
                "never",
                "--message-format",
                "json-render-diagnostics"
            ]
        );
        assert!(has_pair(
            &FAKE_AGENT_ARGS,
            "--target-dir",
            "target/fake-agent"
        ));
        assert!(locate.contains(r#"self.root.join("target").join("fake-agent")"#));

        let check = include_str!("main.rs");
        let check = check.split_once("\nfn check() ").unwrap().1;
        let at = |name: &str| check.find(&format!("step(\"{name}\"")).unwrap();
        assert!(at("clippy") < at("programa de los tests"));
        assert!(at("programa de los tests") < at("tests"));
    }

    #[test]
    fn nextest_se_lanza_con_la_configuracion_vigilada_y_sin_otras_vias() {
        assert_eq!(NEXTEST_ARGS[0], "run");
        assert!(NEXTEST_ARGS.contains(&"--workspace"));
        assert!(NEXTEST_ARGS.contains(&"--all-features"));
        assert!(has_pair(
            &NEXTEST_ARGS,
            "--config-file",
            ".config/nextest.toml"
        ));
        assert!(has_pair(&NEXTEST_ARGS, "--user-config-file", "none"));
        assert!(has_pair(&NEXTEST_ARGS, "--profile", "default"));
        assert!(has_pair(&NEXTEST_ARGS, "--no-tests", "fail"));
        assert!(NEXTEST_ARGS.contains(&"--no-fail-fast"));
        // Nada que deje tests fuera o repita los que fallan.
        for forbidden in [
            "--retries",
            "--flaky-result",
            "--ignore-default-filter",
            "-E",
            "--filterset",
            "--no-run",
            "--tool-config-file",
            "--run-ignored",
            "--skip",
            "--package",
            "-p",
            "--exclude",
        ] {
            assert!(!NEXTEST_ARGS.contains(&forbidden), "{forbidden}");
        }
        assert_eq!(
            DOCTEST_ARGS,
            ["test", "--doc", "--workspace", "--all-features"]
        );
    }

    #[test]
    fn deny_se_lanza_siempre_con_la_configuracion_vigilada() {
        for args in [
            &DENY_LOCAL_ARGS[..],
            &DENY_FETCH_ARGS,
            &DENY_ADVISORIES_ARGS,
        ] {
            assert_eq!(&args[..2], ["--config", "deny.toml"], "{args:?}");
            // Nada que rebaje o calle un resultado desde la línea de comandos.
            for forbidden in [
                "--allow",
                "-A",
                "--warn",
                "-W",
                "--exclude",
                "--exclude-dev",
                "--exclude-unpublished",
                "--hide-inclusion-graph",
                "--disable-fetch",
            ] {
                assert!(!args.contains(&forbidden), "{forbidden}");
            }
        }
        // Entre los dos pasos se hacen las cuatro revisiones.
        assert_eq!(
            DENY_LOCAL_ARGS[2..],
            ["check", "licenses", "bans", "sources"]
        );
        // Si cargo-deny no puede leer la copia local del índice de
        // crates.io, no sabe qué versiones están retiradas. Por defecto solo
        // avisa y acaba bien; con `-D index-failure` es un error.
        assert_eq!(
            DENY_ADVISORIES_ARGS[2..],
            ["--offline", "check", "-D", "index-failure", "advisories"]
        );
        // La base se descarga justo antes de usarla sin red.
        assert_eq!(DENY_FETCH_ARGS[2..], ["fetch", "db"]);
    }

    #[test]
    fn la_ayuda_nombra_las_herramientas_y_la_red() {
        for part in ["cargo-deny", "cargo-nextest", "doctests", "necesita red"] {
            assert!(USAGE.contains(part), "{part}");
        }
    }

    #[test]
    fn la_ayuda_nombra_cada_comprobacion_que_tiene_comando_propio() {
        for command in ["layers", "owners", "lints"] {
            let start = format!("  {command} [--manifest-path RUTA] ");
            assert!(
                USAGE
                    .lines()
                    .any(|line| line.starts_with(&start)
                        && line.contains(" Solo la comprobación de ")),
                "{command}"
            );
        }
        assert!(USAGE.contains("formato, capas, dueños,"));
    }

    #[test]
    fn la_ayuda_nombra_vt_suite_y_sus_codigos() {
        let words: Vec<&str> = USAGE
            .lines()
            .skip_while(|line| !line.starts_with("  vt-suite [ARGUMENTOS] "))
            .take_while(|line| !line.starts_with("  agent-smoke "))
            .flat_map(str::split_whitespace)
            .collect();
        let text = words.join(" ");
        for part in [
            "tg-testkit",
            "--sessions",
            "--help",
            "1 si algo falla",
            "2 si",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
    }

    #[test]
    fn la_ayuda_nombra_los_comandos_de_los_trabajos_nocturnos() {
        for (start, next, parts) in [
            (
                "  vt-fuzz [ARGUMENTOS] ",
                "  agent-smoke ",
                ["--minutes N", "--rounds N", "la orden que lo repite"],
            ),
            (
                "  mutants NÚMERO MINUTOS RESUMEN",
                "  gpui-canary ",
                [
                    "Solo en un CI de Linux",
                    "sin notar acaba bien",
                    tools::MUTANTS.version,
                ],
            ),
            (
                "  gpui-canary INFORME ",
                "  first-screens ",
                ["Solo en un CI", "Cargo.lock", "crates/bins"],
            ),
            (
                "  first-screens RESUMEN ",
                "  help ",
                ["Solo en un CI", "sin ninguna cuenta", "No les contesta"],
            ),
        ] {
            let lines = USAGE.lines().skip_while(|line| !line.starts_with(start));
            let words = lines
                .take_while(|line| !line.starts_with(next))
                .flat_map(str::split_whitespace);
            let text = words.collect::<Vec<_>>().join(" ");
            for part in parts.into_iter().chain(["`check` no lo ejecuta"]) {
                assert!(text.contains(part), "{part}: {text}");
            }
        }
    }

    #[test]
    fn la_ayuda_dice_que_agent_smoke_usa_la_cuenta_y_no_va_en_ci() {
        let words: Vec<&str> = USAGE
            .lines()
            .skip_while(|line| !line.starts_with("  agent-smoke [ARGUMENTOS] "))
            .take_while(|line| !line.starts_with("  bench "))
            .flat_map(str::split_whitespace)
            .collect();
        let text = words.join(" ");
        for part in [
            "tg-testkit",
            "Usa la cuenta de quien lo lanza",
            "sin mandar ningún mensaje",
            "--status manda dos mensajes fijos y gasta de esa cuenta",
            "solo con permiso expreso",
            "--help",
            "1 si no llega",
            "2 si",
            "la variable CI",
            "`check` no lo ejecuta",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
    }

    #[test]
    fn la_ayuda_nombra_los_dos_modos_de_bench_y_sus_archivos() {
        let words: Vec<&str> = USAGE
            .lines()
            .skip_while(|line| !line.starts_with("  bench --quick [--write-base] "))
            .take_while(|line| !line.starts_with("  fetch-native "))
            .flat_map(str::split_whitespace)
            .collect();
        let text = words.join(" ");
        let threshold = format!("más de un {} %", bench_base::THRESHOLD);
        for part in [
            "valgrind",
            threshold.as_str(),
            bench_base::FILE,
            " bench --full ",
            bench_history::FILE,
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
    }

    #[test]
    fn la_ayuda_nombra_la_descarga_de_las_bibliotecas_nativas() {
        assert!(
            USAGE
                .lines()
                .any(|line| line.starts_with("  fetch-native [--check] "))
        );
        for part in [
            "target/native/",
            "Windows x64",
            "red",
            "curl",
            "PowerShell 7",
        ] {
            assert!(USAGE.contains(part), "{part}");
        }
    }

    #[test]
    fn la_ayuda_nombra_la_compilacion_de_libghostty() {
        let lines: Vec<&str> = USAGE
            .lines()
            .skip_while(|line| !line.starts_with("  build-ghostty [--check] "))
            .take_while(|line| !line.starts_with("  help "))
            .collect();
        assert!(!lines.is_empty(), "{USAGE}");
        let text = lines.join(" ");
        for part in [
            "libghostty-vt",
            "Linux x86_64",
            "macOS aarch64",
            "Zig",
            "target/native/",
            "--check",
            "red",
            "Windows",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
    }

    #[test]
    fn la_ayuda_nombra_lo_del_instalador() {
        let text = |start: &str| -> String {
            let lines = USAGE.lines().skip_while(|line| !line.starts_with(start));
            let mut first = true;
            let lines =
                lines.take_while(|line| std::mem::take(&mut first) || line.starts_with("    "));
            lines
                .flat_map(str::split_whitespace)
                .collect::<Vec<_>>()
                .join(" ")
        };
        for (start, parts) in [
            (
                "  dist [--for-testing] ",
                ["target/dist/app/", "no se puede repartir", "--release"],
            ),
            (
                "  installer ",
                ["target/dist/installer/", "Baja vpk", ".NET"],
            ),
        ] {
            let text = text(start);
            for part in parts {
                assert!(text.contains(part), "{part}: {text}");
            }
        }
    }

    #[test]
    fn build_ghostty_rechaza_los_argumentos_que_no_entiende() {
        for rest in [&["--otra-cosa"][..], &["--check", "--check"], &["check"]] {
            let mut args = vec![OsString::from("build-ghostty")];
            args.extend(rest.iter().map(OsString::from));

            let error = run(&args).unwrap_err().message;

            assert_eq!(error, "uso: cargo xtask build-ghostty [--check]");
        }
    }

    #[test]
    fn fetch_native_rechaza_los_argumentos_que_no_entiende() {
        for rest in [&["--otra-cosa"][..], &["--check", "--check"], &["check"]] {
            let mut args = vec![OsString::from("fetch-native")];
            args.extend(rest.iter().map(OsString::from));

            let error = run(&args).unwrap_err().message;

            assert_eq!(error, "uso: cargo xtask fetch-native [--check]");
        }
    }

    #[test]
    fn un_comando_de_comprobacion_rechaza_los_argumentos_que_no_entiende() {
        for command in ["layers", "owners", "lints"] {
            let args = [OsString::from(command), OsString::from("--otra-cosa")];
            let error = run(&args).unwrap_err().message;
            let usage = format!("uso: cargo xtask {command} [--manifest-path RUTA]");
            assert_eq!(error, usage);
        }
    }
}
