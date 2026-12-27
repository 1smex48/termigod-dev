//! `cargo xtask mutants`: cambia el código del núcleo de una forma cada vez, con
//! cargo-mutants, y cuenta los cambios que ningún test nota.
//!
//! **Solo en un CI de Linux.** Los cambios se hacen en los propios archivos del
//! repositorio (`--in-place`): en una copia no estaría `target/native/`, donde
//! `tg-vt-ghostty` busca su biblioteca. En la máquina de alguien, una pasada cortada
//! dejaría un cambio puesto, y por eso se niega. Y el tope de tiempo lo pone el `timeout`
//! de Linux: manda un Ctrl+C, cargo-mutants deja de probar, y lo que llevaba queda
//! escrito.
//!
//! **Un trozo cada noche.** El núcleo entero no cabe en una. Los cambios se reparten en
//! [`SHARDS`] trozos, siempre los mismos con el mismo código, y a cada ejecución del
//! workflow le toca el siguiente. Si esa ejecución solo lanza otro trabajo, su trozo queda
//! para otra vuelta. Dentro del trozo van en un orden al azar: si no cabe entero, a la vez
//! siguiente se prueban otros.
//!
//! **Qué no dice.** De cada cambio se pasan los tests de su propio crate y no los de los
//! demás, que es lo que hace cargo-mutants de serie: uno que solo note otro crate sale
//! como que no lo nota nadie. Los doctests tampoco se pasan. Y no bloquea nada: con cambios
//! sin notar, el comando acaba bien. Solo falla si no pudo probar, y no haber probado ninguno
//! es no haber podido: si no, saldría bien todas las noches sin mirar nada.
//!
//! Los tests los lanza cargo-nextest con la configuración que usa `check`, menos una
//! cosa: para en el primero que falla, porque uno ya nota el cambio.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use serde::de::IgnoredAny;

use crate::test_ratio::{self, Lines};
use crate::{metadata, tools};

const USAGE: &str = "uso: cargo xtask mutants NÚMERO MINUTOS RESUMEN, con el número de la \
                     ejecución, los minutos que puede durar y el archivo del resumen";

/// En cuántos trozos se reparten los cambios. Es una estimación, sin haber lanzado
/// todavía ninguna pasada: unos 4.000 cambios, y 100 en una hora. La primera dice cuántos
/// hay de verdad en su trozo.
///
/// Es primo a propósito: el número de la ejecución sube también con las que solo lanzan otro
/// trabajo, y así, aunque se alternen siempre igual, a la larga tocan todos los trozos.
const SHARDS: u64 = 41;

/// Dónde deja cargo-mutants lo suyo: dentro, en `mutants.out/`.
const OUTPUT: &str = "target/mutants";

/// Cuántos cambios sin notar se escriben en el resumen. Los demás, en el artefacto.
const SHOWN: usize = 100;

/// Los argumentos fijos de `cargo mutants`. Detrás van el trozo y, tras `--`, los de
/// cargo-nextest.
const ARGS: [&str; 11] = [
    "--no-config",
    "--in-place",
    "--file",
    "crates/core/**/*.rs",
    "--all-features",
    "--test-tool",
    "nextest",
    "--shuffle",
    "--output",
    OUTPUT,
    "--no-times",
];

/// Los de `check` que aquí no valen: qué tests se pasan lo dice cargo-mutants, que pone
/// también las features, y se para en el primero que falla.
const NOT_FROM_CHECK: [&str; 4] = ["run", "--workspace", "--all-features", "--no-fail-fast"];

/// Lo que se cuenta de cada cambio, con el archivo en el que lo deja cargo-mutants y cómo
/// se llama en el resumen.
const RESULTS: [(&str, &str); 4] = [
    ("caught.txt", "Los nota un test"),
    ("missed.txt", "No los nota ninguno"),
    ("timeout.txt", "No acaban a tiempo"),
    ("unviable.txt", "No compilan"),
];

pub fn run(
    cargo: &OsStr,
    root: &Path,
    args: &[OsString],
    ci: Option<&OsStr>,
) -> Result<(), String> {
    let [number, minutes, summary] = args else {
        return Err(USAGE.to_owned());
    };
    let parse = |text: &OsString| text.to_str().and_then(|text| text.parse::<u64>().ok());
    let (Some(number), Some(minutes @ 1..=360)) = (parse(number), parse(minutes)) else {
        return Err(USAGE.to_owned());
    };
    if ci.is_none_or(OsStr::is_empty) || !cfg!(target_os = "linux") {
        return Err(
            "`mutants` cambia el código del repositorio mientras prueba, y solo se ejecuta en un \
             CI de Linux: no está puesta la variable de entorno `CI`, o el sistema es otro"
                .to_owned(),
        );
    }
    tools::require(cargo, root, &tools::MUTANTS)?;
    // Antes de tocar nada: se leen los mismos archivos.
    let lines = test_ratio::measure(&metadata::load(cargo, &root.join("Cargo.toml"))?)?;

    let mut command = command(cargo, root, number, minutes);
    println!(
        "mutants: trozo {} de {SHARDS}, {minutes} min",
        number % SHARDS + 1
    );
    let started = Instant::now();
    let status = command
        .status()
        .map_err(|error| format!("no se pudo ejecutar `timeout … cargo mutants`: {error}"))?;
    let past_limit = started.elapsed() >= Duration::from_secs(minutes * 60);
    let results = Results::read(&root.join(OUTPUT).join("mutants.out"));
    let ending = ending(status.code(), past_limit, results.tested());
    let text = report(number % SHARDS, &ending, &results, &lines);
    let path = root.join(summary);
    fs::write(&path, text)
        .map_err(|error| format!("no se pudo escribir {}: {error}", path.display()))?;
    ending.map(|_| ())
}

/// `cargo mutants` con su tope de tiempo. A los dos minutos de pedirle que pare, se le
/// corta.
fn command(cargo: &OsStr, root: &Path, number: u64, minutes: u64) -> Command {
    let mut command = Command::new("timeout");
    command
        .args(["--signal=INT", "--kill-after=2m"])
        .arg(format!("{minutes}m"))
        .arg(cargo)
        .arg(tools::MUTANTS.subcommand)
        .args(ARGS)
        .arg("--shard")
        .arg(format!("{}/{SHARDS}", number % SHARDS))
        .arg("--")
        .args(nextest_args())
        .current_dir(root)
        // Los tests no usan la red, y un cambio no tiene por qué dársela a cargo.
        .env("CARGO_NET_OFFLINE", "true");
    tools::remove_variables(&mut command);
    command
}

/// Los argumentos de `check` para cargo-nextest, menos [`NOT_FROM_CHECK`].
fn nextest_args() -> impl Iterator<Item = &'static str> {
    crate::NEXTEST_ARGS
        .into_iter()
        .filter(|arg| !NOT_FROM_CHECK.contains(arg))
}

/// Qué quiere decir cómo acabó, con lo que probó: `Ok` si probó algo, con lo que se dice de
/// ello. `past_limit` es que ya había pasado el tope.
///
/// Al pasar el tope, `timeout` acaba con 124. Si tiene que matar a cargo-mutants, se mata
/// también a sí mismo, porque manda la señal a todo su grupo, y no queda ningún código.
fn ending(code: Option<i32>, past_limit: bool, tested: usize) -> Result<&'static str, String> {
    let out_of_time = code == Some(124) || (code.is_none() && past_limit);
    match code {
        _ if out_of_time && tested > 0 => Ok("Se acabó el tiempo antes que el trozo."),
        _ if out_of_time => Err("se acabó el tiempo antes de probar ningún cambio".to_owned()),
        Some(0 | 2 | 3) if tested > 0 => Ok("Probó el trozo entero."),
        Some(0 | 2 | 3) => Err(
            "cargo-mutants acabó bien sin probar ningún cambio, como si no hubiera ninguno"
                .to_owned(),
        ),
        Some(4) => Err(
            "los tests ya fallaban sin cambiar nada, y no se ha probado ningún cambio".to_owned(),
        ),
        Some(code) => Err(format!("cargo-mutants falló con el código {code}")),
        None => Err("cargo-mutants acabó por una señal".to_owned()),
    }
}

/// Lo que ha dejado cargo-mutants.
#[derive(Debug, Default)]
struct Results {
    /// Los cambios que hay en el trozo, si lo dejó escrito.
    planned: Option<usize>,
    /// Los de cada archivo de [`RESULTS`], en su orden.
    found: [Vec<String>; RESULTS.len()],
}

impl Results {
    /// Un archivo que no está es que no llegó a escribirlo.
    fn read(folder: &Path) -> Self {
        let text = |name: &str| fs::read_to_string(folder.join(name)).unwrap_or_default();
        let planned = serde_json::from_str::<Vec<IgnoredAny>>(&text("mutants.json"));
        Self {
            planned: planned.ok().map(|all| all.len()),
            found: RESULTS.map(|(name, _)| text(name).lines().map(str::to_owned).collect()),
        }
    }

    /// Cuántos cambios se probaron.
    fn tested(&self) -> usize {
        self.found.iter().map(Vec::len).sum()
    }
}

/// El crate de un cambio, que se llama como su carpeta: cada línea empieza por la ruta del
/// archivo, `crates/core/<crate>/src/…:línea:columna: …`.
fn krate(line: &str) -> &str {
    line.split('/').nth(2).unwrap_or("?")
}

/// El resumen, en Markdown.
fn report(shard: u64, ending: &Result<&str, String>, results: &Results, lines: &[Lines]) -> String {
    let mut text = format!(
        "## Mutantes del núcleo: trozo {} de {SHARDS}\n\n",
        shard + 1
    );
    let tested = results.tested();
    let planned = results
        .planned
        .map_or("no se sabe cuántos".to_owned(), |all| all.to_string());
    let ending = match ending {
        Ok(ending) => (*ending).to_owned(),
        Err(error) => format!("**Falló**: {error}."),
    };
    let _ = writeln!(text, "{ending} Cambios probados: {tested}, de {planned}.\n");
    text += "Cada cambio se prueba con los tests de su propio crate: uno que solo notaran los de \
             otro sale como que no lo nota ninguno.\n\n";

    let mut crates: BTreeMap<&str, [usize; RESULTS.len()]> = BTreeMap::new();
    for (index, found) in results.found.iter().enumerate() {
        for line in found {
            crates.entry(krate(line)).or_default()[index] += 1;
        }
    }
    if !crates.is_empty() {
        let names = RESULTS.map(|(_, name)| name).join(" | ");
        let _ = writeln!(
            text,
            "| Crate | {names} |\n|---|{}",
            "---|".repeat(RESULTS.len())
        );
        for (krate, counts) in crates {
            let counts = counts.map(|count| count.to_string()).join(" | ");
            let _ = writeln!(text, "| {krate} | {counts} |");
        }
        text.push('\n');
    }
    let missed = &results.found[1];
    if !missed.is_empty() {
        let shown = missed.len().min(SHOWN);
        let _ = writeln!(
            text,
            "### Los que no nota ningún test ({shown} de {})\n\n~~~~~~text",
            missed.len()
        );
        for line in missed.iter().take(SHOWN) {
            let _ = writeln!(text, "{line}");
        }
        text += "~~~~~~\n\nTodos están en el artefacto, con lo que dijo cada prueba.\n\n";
    }
    text += "## Líneas de tests por cada una de código\n\nSin comentarios ni líneas en blanco. \
             `tg-testkit` y `tg-bench` son para probar, y aquí cuentan como código.\n\n\
             | Crate | Código | Tests | Tests por línea |\n|---|---|---|---|\n";
    for Lines { krate, code, tests } in lines {
        // En centésimas, y con coma.
        let ratio = (tests * 100 + code / 2).checked_div(*code).unwrap_or(0);
        let _ = writeln!(
            text,
            "| {krate} | {code} | {tests} | {},{:02} |",
            ratio / 100,
            ratio % 100
        );
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempFolder;

    fn arguments(command: &Command) -> Vec<&str> {
        command
            .get_args()
            .map(|arg| arg.to_str().unwrap())
            .collect()
    }

    #[test]
    fn la_orden_lleva_el_tope_el_trozo_y_los_tests_como_los_lanza_check() {
        let command = command(OsStr::new("cargo"), Path::new("raiz"), 87, 60);
        assert_eq!(command.get_program(), "timeout");
        assert_eq!(command.get_current_dir(), Some(Path::new("raiz")));
        let args = arguments(&command);
        assert_eq!(
            args[..5],
            ["--signal=INT", "--kill-after=2m", "60m", "cargo", "mutants"]
        );
        // Sin `--in-place`, la copia no tendría la biblioteca nativa. Sin `--output`, lo
        // dejaría donde no se mira, y sin `--no-config` leería la configuración que haya.
        assert_eq!(
            args[5..],
            [
                "--no-config",
                "--in-place",
                "--file",
                "crates/core/**/*.rs",
                "--all-features",
                "--test-tool",
                "nextest",
                "--shuffle",
                "--output",
                "target/mutants",
                "--no-times",
                "--shard",
                "5/41",
                "--",
                // La configuración vigilada, y ninguna otra; y que no haya tests es un fallo.
                "--config-file",
                ".config/nextest.toml",
                "--user-config-file",
                "none",
                "--profile",
                "default",
                "--no-tests",
                "fail",
            ]
        );
        assert!(
            command
                .get_envs()
                .any(|(name, value)| name == "CARGO_NET_OFFLINE" && value == Some("true".as_ref()))
        );
        // cargo-nextest pone las suyas a este mismo test: ahí hay algo que quitar.
        for (name, _) in std::env::vars_os().filter(|(name, _)| tools::is_tool_variable(name)) {
            assert!(
                command.get_envs().any(|pair| pair == (name.as_ref(), None)),
                "{name:?}"
            );
        }
    }

    /// El número sube también con las ejecuciones que solo lanzan otro trabajo. Aunque se
    /// alternen siempre los mismos, a los mutantes les tocan todos los trozos.
    #[test]
    fn se_prueban_todos_los_trozos_aunque_se_alternen_los_trabajos() {
        for every in 1..=10 {
            let mut shards: Vec<String> = (1..=SHARDS)
                .map(|turn| {
                    let command = command(OsStr::new("cargo"), Path::new(""), turn * every, 1);
                    let args = arguments(&command);
                    let flag = args.iter().position(|arg| *arg == "--shard").unwrap();
                    args[flag + 1].to_owned()
                })
                .collect();
            // Los trozos de cargo-mutants se cuentan desde 0.
            let mut all: Vec<String> = (0..SHARDS).map(|n| format!("{n}/{SHARDS}")).collect();
            shards.sort_unstable();
            all.sort_unstable();
            assert_eq!(shards, all, "una de cada {every}");
        }
    }

    #[test]
    fn se_niega_fuera_de_un_ci_de_linux_y_con_argumentos_que_no_valen() {
        let run = |args: &[&str], ci: Option<&str>| {
            let args: Vec<OsString> = args.iter().map(OsString::from).collect();
            let cargo = OsStr::new("no-existe-este-cargo");
            run(cargo, Path::new("no-existe"), &args, ci.map(OsStr::new)).unwrap_err()
        };
        for ci in [None, Some("")] {
            let error = run(&["1", "60", "a.md"], ci);
            assert!(
                error.contains("cambia el código del repositorio"),
                "{error}"
            );
        }
        if !cfg!(target_os = "linux") {
            assert!(run(&["1", "60", "a.md"], Some("true")).contains("Linux"));
        }
        for args in [
            &[][..],
            &["1", "60"],
            &["uno", "60", "a.md"],
            &["1", "0", "a.md"],
            &["1", "-5", "a.md"],
            &["1", "361", "a.md"],
        ] {
            assert_eq!(run(args, Some("true")), USAGE, "{args:?}");
        }
    }

    #[test]
    fn que_haya_cambios_sin_notar_no_es_un_fallo_y_que_no_se_pueda_probar_si() {
        for code in [0, 2, 3, 124] {
            assert!(ending(Some(code), false, 1).is_ok(), "{code}");
        }
        for code in [Some(1), Some(4), Some(70), Some(127), None] {
            assert!(ending(code, false, 1).is_err(), "{code:?}");
        }
        let error = ending(Some(4), false, 0).unwrap_err();
        assert!(error.contains("ya fallaban"), "{error}");
        // Sin código porque lo mató `timeout`, y no porque lo matara otro antes.
        assert_eq!(ending(None, true, 1), ending(Some(124), true, 1));
    }

    /// Lo que pasaría todas las noches si preparar los tests se comiera el tiempo, o si los
    /// archivos dejaran de estar donde se buscan.
    #[test]
    fn una_noche_que_no_prueba_ningun_cambio_es_un_fallo() {
        let folder = TempFolder::new("mutants-nada");
        for (planned, code, past_limit, part) in [
            ("[]", Some(0), false, "sin probar ningún cambio"),
            ("[{}, {}]", Some(124), true, "se acabó el tiempo antes"),
            ("[{}, {}]", None, true, "se acabó el tiempo antes"),
        ] {
            fs::write(folder.path().join("mutants.json"), planned).unwrap();
            let results = Results::read(folder.path());
            let ending = ending(code, past_limit, results.tested());
            assert!(
                ending.as_ref().is_err_and(|error| error.contains(part)),
                "{code:?}: {ending:?}"
            );
            let text = report(0, &ending, &results, &[]);
            assert!(text.contains("**Falló**: "), "{text}");
            assert!(text.contains("Cambios probados: 0, de "), "{text}");
        }
    }

    #[test]
    fn el_resumen_cuenta_por_crate_y_ensena_los_que_no_nota_nadie() {
        let folder = TempFolder::new("mutants-resumen");
        let write = |name: &str, text: &str| fs::write(folder.path().join(name), text).unwrap();
        write("mutants.json", "[{\"a\": 1}, {}, {}, {}, {}, {}]");
        write(
            "caught.txt",
            "crates/core/tg-vt/src/a.rs:1:2: replace a -> b with ()\n\
             crates/core/tg-vt/src/a.rs:3:2: replace + with -\n\
             crates/core/tg-pty/src/b.rs:1:2: replace c with ()\n",
        );
        let missed: String = (0..150)
            .map(|line| format!("crates/core/tg-vt/src/c.rs:{line}:1: replace < with ==\n"))
            .collect();
        write("missed.txt", &missed);
        // `timeout.txt` y `unviable.txt` no están: no hubo ninguno.
        let results = Results::read(folder.path());
        let lines = [Lines {
            krate: "tg-vt".to_owned(),
            code: 200,
            tests: 301,
        }];
        let text = report(
            6,
            &ending(Some(124), true, results.tested()),
            &results,
            &lines,
        );
        for part in [
            "trozo 7 de 41",
            "Se acabó el tiempo antes que el trozo. Cambios probados: 153, de 6.",
            "| tg-pty | 1 | 0 | 0 | 0 |\n| tg-vt | 2 | 150 | 0 | 0 |\n",
            "(100 de 150)",
            "c.rs:99:1: replace < with ==\n~~~~~~\n",
            "| tg-vt | 200 | 301 | 1,51 |\n",
        ] {
            assert!(text.contains(part), "falta «{part}» en:\n{text}");
        }
        assert!(!text.contains("c.rs:100:1"), "{text}");

        // Sin nada que contar dice por qué, y las líneas salen igual.
        let none = Results::read(&folder.path().join("no-esta"));
        let text = report(0, &ending(Some(4), false, none.tested()), &none, &lines);
        assert!(text.contains("**Falló**: los tests ya fallaban"), "{text}");
        assert!(
            text.contains("Cambios probados: 0, de no se sabe cuántos"),
            "{text}"
        );
        assert!(text.contains("| tg-vt | 200 |"), "{text}");
    }
}
