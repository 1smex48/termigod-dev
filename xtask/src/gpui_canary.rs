//! `cargo xtask gpui-canary`: pone las versiones más nuevas de los cuatro crates de GPUI
//! que fija el `Cargo.toml` raíz, compila con ellas `crates/ui/*` y `crates/bins/*` y pasa
//! sus tests. Sirve para saber cuanto antes que la subida del cierre del hito va a costar.
//!
//! **Solo en un CI**: reescribe `Cargo.toml` y `Cargo.lock`, y no siempre los deja como
//! estaban.
//!
//! **Qué versiones.** La más nueva de `gpui-component`, y las de `gpui-kit-assets` y
//! `gpui-pre` que usa ella, que solo encaja con una `gpui-pre` (`docs/reference-pins.md`);
//! la misma, de `gpui-pre-platform`. Una `gpui-pre` más nueva que GPUI Kit todavía no admite
//! no se puede usar, y no es un fallo. Si el kit no la usa de serie, porque para él es
//! opcional, se coge la de su `gpui-pre-macros`, y se dice. Se buscan en un proyecto aparte,
//! sin lo demás del workspace: si la más nueva chocara con otra versión fijada, cargo se
//! quedaría aquí con la vieja sin decir nada. Las demás dependencias se quedan como están en
//! `Cargo.lock`, menos las que pidan esos cuatro. Se cogen aunque pidan un Rust más nuevo que
//! el fijado: entonces no compilan, y es lo que hay que saber.
//!
//! **Qué se ejecuta.** `cargo update` con esas versiones exactas, y `cargo build` y
//! `cargo nextest run` de esos crates, con los argumentos de `check`. Ni clippy, ni
//! cargo-deny, ni lo demás de `check`: un aviso, una licencia nueva o una versión que no es
//! la fijada no dicen que no se pueda subir. Si no hay ninguna más nueva, no compila nada: es
//! lo que ya prueba el CI.
//!
//! **De quién es el fallo.** Una orden que falla se repite con las versiones fijadas. Si con
//! ellas acaba bien, deja en un archivo, en Markdown, lo que hace falta para entenderlo; si
//! también falla, es algo nuestro o de la red, y el comando acaba mal sin dejar ninguno. Un
//! test que falle solo a veces puede engañarlo. De dar el aviso se encarga otro trabajo del
//! workflow, si hay informe: lo pone en el resumen de la ejecución y falla. En este se ejecuta
//! lo que traen esas versiones.

use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};

use crate::metadata::{self, Metadata};
use crate::tools;

const USAGE: &str = "uso: cargo xtask gpui-canary INFORME, con el archivo en el que se escribe \
                     lo que haya fallado";

/// Los cuatro, como se llaman en crates.io.
const PACKAGES: [&str; 4] = [PRE, "gpui-pre-platform", COMPONENT, ASSETS];
const PRE: &str = "gpui-pre";
const COMPONENT: &str = "gpui-component";
const ASSETS: &str = "gpui-kit-assets";

/// Las macros de GPUI. Cada `gpui-pre` pide las de su misma versión exacta, así que con unas
/// solo encaja una `gpui-pre`.
const MACROS: &str = "gpui-pre-macros";

/// La carpeta del proyecto aparte en el que se buscan las versiones.
const LOOKUP: &str = "target/canario-gpui";

/// Las carpetas de lo que usa GPUI.
const FOLDERS: [&str; 2] = ["crates/ui/", "crates/bins/"];

/// Cuántas líneas del final de lo que falló van en el informe, y lo más largas que son. El
/// informe pasa de un trabajo a otro en una variable de entorno, y Linux no admite una de más de
/// 128 KiB.
const LINES: usize = 150;
const LINE: usize = 300;

/// Prepara una orden, con el cargo, la raíz y los `--package` de los crates.
type Check = fn(&OsStr, &Path, &[String]) -> Command;

/// Las órdenes que se prueban, seguidas, con lo que quiere decir que falle cada una. La
/// primera pone `Cargo.lock` al día.
const CHECKS: [(&str, Check); 3] = [
    ("las dependencias no encajan", update),
    ("no compila", build),
    ("compila, y no pasa los tests", test),
];

/// Lo que falló: qué se estaba haciendo y lo último que dijo.
#[derive(Debug)]
struct Problem {
    what: String,
    said: String,
}

pub fn run(
    cargo: &OsStr,
    root: &Path,
    args: &[OsString],
    ci: Option<&OsStr>,
) -> Result<(), String> {
    let [report] = args else {
        return Err(USAGE.to_owned());
    };
    if ci.is_none_or(OsStr::is_empty) {
        return Err(
            "`gpui-canary` reescribe `Cargo.toml` y `Cargo.lock` con versiones que no son las \
             fijadas, y solo se ejecuta en un CI: no está puesta la variable de entorno `CI`"
                .to_owned(),
        );
    }
    canary(cargo, root, &root.join(report), &mut io::stdout())
}

fn canary(cargo: &OsStr, root: &Path, report: &Path, out: &mut dyn Write) -> Result<(), String> {
    let manifest = read(&root.join("Cargo.toml"))?;
    let before = pins(&manifest)?;
    let (after, note) = newest(&look_up(cargo, root, &before[2], out)?, &before)?;
    for ((package, old), new) in PACKAGES.iter().zip(&before).zip(&after) {
        say(out, &format!("canario: {package} {old} -> {new}"))?;
    }
    if let Some(note) = &note {
        say(out, &format!("canario: {note}"))?;
    }
    if after == before {
        return say(
            out,
            "canario: no hay ninguna más nueva, y estas ya las prueba el CI",
        );
    }
    let Some(problem) = attempt(cargo, root, &manifest, &after, out)? else {
        return say(out, "canario: compila y pasa los tests");
    };
    write(
        report,
        &describe(&problem, &before, &after, note.as_deref()),
    )?;
    Err(format!(
        "con las versiones más nuevas de GPUI, {}. El informe está en {}",
        problem.what,
        report.display()
    ))
}

/// Prueba las versiones `after`. Devuelve lo que falle con ellas y no con las fijadas, que
/// son las de `manifest`. Un error es que no se ha podido saber.
fn attempt(
    cargo: &OsStr,
    root: &Path,
    manifest: &str,
    after: &[String; 4],
    out: &mut dyn Write,
) -> Result<Option<Problem>, String> {
    let [toml, lock] = ["Cargo.toml", "Cargo.lock"].map(|name| root.join(name));
    let locked = read(&lock)?;
    let packages = packages(&metadata::load_as(cargo, &toml, &["--no-deps"])?)?;
    let exact = after.each_ref().map(|version| format!("={version}"));
    write(&toml, &with_requirements(manifest, &exact)?)?;
    for (what, command) in CHECKS {
        let mut check = || step(command(cargo, root, &packages), root, what, out);
        let Some(problem) = check()? else {
            continue;
        };
        write(&toml, manifest)?;
        write(&lock, &locked)?;
        if check()?.is_none() {
            return Ok(Some(problem));
        }
        return Err(format!(
            "{}, y con las fijadas también falla: es algo nuestro o de la red, y de las \
             versiones nuevas no se sabe nada. No se deja informe",
            problem.what
        ));
    }
    Ok(None)
}

fn update(cargo: &OsStr, _: &Path, _: &[String]) -> Command {
    let mut command = Command::new(cargo);
    command.arg("update").args(PACKAGES);
    command
}

fn build(cargo: &OsStr, _: &Path, packages: &[String]) -> Command {
    let mut command = Command::new(cargo);
    command.args(["build", "--locked"]).args(packages);
    command
}

fn test(cargo: &OsStr, root: &Path, packages: &[String]) -> Command {
    let mut command = tools::NEXTEST.command(cargo, root);
    let shared = crate::NEXTEST_ARGS.into_iter();
    command.args(shared.filter(|arg| *arg != "--workspace"));
    command.arg("--locked").args(packages);
    command
}

fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|error| format!("no se pudo leer {}: {error}", path.display()))
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    fs::write(path, text)
        .map_err(|error| format!("no se pudo escribir {}: {error}", path.display()))
}

fn say(out: &mut dyn Write, text: &str) -> Result<(), String> {
    writeln!(out, "{text}").map_err(|error| format!("no se pudo escribir: {error}"))
}

/// Dónde está, en `manifest`, el requisito de versión de `package` en
/// `[workspace.dependencies]`, sin las comillas.
fn requirement<'a>(manifest: &'a str, package: &str) -> Result<&'a str, String> {
    let mut lines = manifest
        .lines()
        .skip_while(|line| *line != "[workspace.dependencies]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter(|line| {
            line.starts_with(&format!("{package} = "))
                || (!line.starts_with('#') && line.contains(&format!("package = \"{package}\"")))
        });
    let problem = || format!("no se encuentra una sola versión de `{package}` en Cargo.toml");
    let (Some(line), None) = (lines.next(), lines.next()) else {
        return Err(problem());
    };
    // Lo que va entre comillas es lo impar.
    let mut quoted = line.split('"').skip(1).step_by(2);
    quoted
        .find(|text| text.starts_with('='))
        .ok_or_else(problem)
}

/// Las versiones que fija `manifest`, en el orden de [`PACKAGES`].
fn pins(manifest: &str) -> Result<[String; 4], String> {
    let mut pins = [const { String::new() }; 4];
    for (pin, package) in pins.iter_mut().zip(PACKAGES) {
        *pin = requirement(manifest, package)?[1..].to_owned();
    }
    Ok(pins)
}

/// `manifest` con otros requisitos para los cuatro, y todo lo demás igual.
fn with_requirements(manifest: &str, requirements: &[String; 4]) -> Result<String, String> {
    let mut places = Vec::new();
    for (package, new) in PACKAGES.iter().zip(requirements) {
        let old = requirement(manifest, package)?;
        places.push((
            old.as_ptr().addr() - manifest.as_ptr().addr(),
            old.len(),
            new,
        ));
    }
    places.sort_unstable();
    let mut text = manifest.to_owned();
    for (start, length, new) in places.into_iter().rev() {
        text.replace_range(start..start + length, new);
    }
    Ok(text)
}

/// El `Cargo.lock` de un proyecto que solo usa `gpui-component`, desde la versión `pinned`.
fn look_up(
    cargo: &OsStr,
    root: &Path,
    pinned: &str,
    out: &mut dyn Write,
) -> Result<String, String> {
    let folder = root.join(LOOKUP);
    let source = folder.join("src");
    fs::create_dir_all(&source)
        .map_err(|error| format!("no se pudo crear {}: {error}", source.display()))?;
    write(&source.join("lib.rs"), "")?;
    let manifest = format!(
        "[package]\nname = \"canario\"\nversion = \"0.0.0\"\nedition = \"2024\"\n\n\
         [dependencies]\n{COMPONENT} = \">={pinned}\"\n\n[workspace]\n"
    );
    write(&folder.join("Cargo.toml"), &manifest)?;
    let mut command = Command::new(cargo);
    command.arg("generate-lockfile");
    let what = "no se pueden buscar las versiones más nuevas";
    match step(command, &folder, what, out)? {
        None => read(&folder.join("Cargo.lock")),
        Some(problem) => Err(problem.what),
    }
}

/// Las versiones que se prueban: la de `gpui-component` que hay en `lock` y las que usa ella.
/// Si deja de usar alguna, esa se queda en la de `pinned`, y ya dirá cargo si importa.
///
/// Menos `gpui-pre`, que es de donde sale todo lo demás: si no la usa, es la de su
/// [`MACROS`]. Lo segundo que devuelve es lo que hay que saber entonces.
fn newest(lock: &str, pinned: &[String; 4]) -> Result<([String; 4], Option<String>), String> {
    let block = |name: &str| {
        let line = format!("name = \"{name}\"");
        lock.split("[[package]]")
            .find(|block| block.lines().any(|other| other == line))
    };
    let version = |block: &str| {
        let version = |line: &str| line.strip_prefix("version = \"").map(str::to_owned);
        let found = block.lines().find_map(version);
        found.map(|text| text.trim_end_matches('"').to_owned())
    };
    let problem = || format!("cargo no da ninguna versión de `{COMPONENT}`");
    let component = block(COMPONENT).ok_or_else(problem)?;
    // Cada dependencia es `"nombre",` o, si en el archivo hay varias, `"nombre versión",`.
    let used = |name: &str| {
        let found = component.lines().find_map(|line| {
            let mut words = line.trim().trim_matches(['"', ',']).split(' ');
            (words.next() == Some(name)).then(|| words.next().map(str::to_owned))
        });
        found?.or_else(|| version(block(name)?))
    };
    let [pre, _, _, assets] = pinned;
    let kit = version(component).ok_or_else(problem)?;
    let absent = format!("`{COMPONENT}` {kit} no usa `{PRE}` de serie");
    let (pre, note) = match (used(PRE), used(MACROS)) {
        (Some(pre), _) => (pre, None),
        (None, Some(macros)) => {
            let note = format!(
                "{absent}. Se prueba con la {macros}, que es la de su `{MACROS}`; si no compila, \
                 mira primero si hay que pedírsela en sus `features`"
            );
            (macros, Some(note))
        }
        (None, None) => {
            let note = format!("{absent}, ni `{MACROS}`. Se prueba con la fijada, la {pre}");
            (pre.clone(), Some(note))
        }
    };
    let assets = used(ASSETS).unwrap_or_else(|| assets.clone());
    Ok(([pre.clone(), pre, kit, assets], note))
}

/// `--package` y el nombre de cada crate de [`FOLDERS`].
fn packages(metadata: &Metadata) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    for package in metadata.members()? {
        let path = metadata.relative(&package.manifest_path);
        if FOLDERS.iter().any(|folder| path.starts_with(folder)) {
            args.extend(["--package".to_owned(), package.name.clone()]);
        }
    }
    if args.is_empty() {
        return Err("no hay ningún crate en crates/ui/ ni en crates/bins/".to_owned());
    }
    Ok(args)
}

/// Ejecuta una orden en `folder`, enseñando lo que dice. Si falla lo devuelve, y `what` es lo
/// que quiere decir.
fn step(
    mut command: Command,
    folder: &Path,
    what: &str,
    out: &mut dyn Write,
) -> Result<Option<Problem>, String> {
    command
        .current_dir(folder)
        // Sin colores, que en el informe son basura.
        .env("CARGO_TERM_COLOR", "never")
        .env("CARGO_RESOLVER_INCOMPATIBLE_RUST_VERSIONS", "allow");
    let args: Vec<String> = command
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let line = format!("cargo {}", args.join(" "));
    say(out, &format!("==> {line}"))?;
    let (status, said) =
        follow(command, out).map_err(|error| format!("no se pudo ejecutar `{line}`: {error}"))?;
    Ok((!status.success()).then(|| Problem {
        what: format!("{what}: `{line}` falló ({status})"),
        said,
    }))
}

/// Ejecuta `command`, copia en `out` lo que diga por las dos salidas y devuelve las últimas
/// [`LINES`] líneas.
fn follow(mut command: Command, out: &mut dyn Write) -> io::Result<(ExitStatus, String)> {
    let (said, pipe) = io::pipe()?;
    command
        .stdin(Stdio::null())
        .stdout(pipe.try_clone()?)
        .stderr(pipe);
    let mut child = command.spawn()?;
    // La tubería acaba cuando no la tiene abierta nadie, y `command` guarda dos copias.
    drop(command);
    let mut last = VecDeque::with_capacity(LINES);
    for line in BufReader::new(said).split(b'\n') {
        let line = String::from_utf8_lossy(&line?).trim_end().to_owned();
        writeln!(out, "{line}")?;
        if last.len() == LINES {
            last.pop_front();
        }
        last.push_back(line.chars().take(LINE).collect::<String>());
    }
    Ok((child.wait()?, Vec::from(last).join("\n")))
}

/// El informe, en Markdown. `note` es lo que hay que saber de cómo se eligieron las versiones.
fn describe(
    problem: &Problem,
    before: &[String; 4],
    after: &[String; 4],
    note: Option<&str>,
) -> String {
    let mut text = format!(
        "Con las versiones más nuevas de GPUI, {}.\n\n| Crate | Fijada | Probada |\n|---|---|---|\n",
        problem.what
    );
    for ((package, old), new) in PACKAGES.iter().zip(before).zip(after) {
        let _ = writeln!(text, "| `{package}` | {old} | {new} |");
    }
    if let Some(note) = note {
        let _ = writeln!(text, "\n{note}.");
    }
    // Una valla más larga que cualquiera que haya dentro: lo que dice un script de build de
    // una de esas versiones no puede cerrarla.
    let inside = problem.said.split(|c| c != '~').map(str::len).max();
    let fence = "~".repeat(inside.map_or(6, |inside| 6.max(inside + 1)));
    let _ = write!(
        text,
        "\nLas últimas líneas de lo que dijo:\n\n{fence}text\n{}\n{fence}\n",
        problem.said
    );
    text += "\nCon las versiones fijadas, esa misma orden acaba bien: se ha probado justo \
             después. Si no es algo que falla solo a veces, es lo que habrá que cambiar en la \
             próxima subida de GPUI (`AGENTS.md`, «Versiones fijadas»).\n";
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{TempWorkspace, cargo};

    #[test]
    fn el_cargo_toml_del_repositorio_se_lee_y_se_cambia_solo_en_las_cuatro_versiones() {
        let manifest = read(&crate::workspace_root().join("Cargo.toml")).unwrap();
        let before = pins(&manifest).unwrap();
        for pin in &before {
            assert!(pin.starts_with(|c: char| c.is_ascii_digit()), "{before:?}");
        }
        let same = before.each_ref().map(|pin| format!("={pin}"));
        assert_eq!(with_requirements(&manifest, &same).unwrap(), manifest);

        let new = ["=1.0.0", "=2.0.0", "=3.0.0", "=4.0.0"].map(str::to_owned);
        let changed = with_requirements(&manifest, &new).unwrap();
        assert_eq!(
            pins(&changed).unwrap(),
            ["1.0.0", "2.0.0", "3.0.0", "4.0.0"]
        );
        let different = manifest
            .lines()
            .zip(changed.lines())
            .filter(|(a, b)| a != b);
        assert_eq!(different.count(), 4);
    }

    #[test]
    fn sin_una_sola_version_exacta_se_dice_de_cual() {
        let good = "[workspace.dependencies]\ngpui = { package = \"gpui-pre\", version = \"=0.3.15\" }\ngpui-component = \"=0.12.0\"\n[otra]\ngpui-kit-assets = \"=1.0.0\"\n";
        assert_eq!(requirement(good, "gpui-pre"), Ok("=0.3.15"));
        assert_eq!(requirement(good, "gpui-component"), Ok("=0.12.0"));
        // En otra tabla, dos veces, o sin fijar.
        let twice = good.replace("[otra]\n", "gpui-component = \"=0.13.0\"\n");
        let loose = good.replace("\"=0.12.0\"", "\"0.12.0\"");
        for (manifest, package) in [
            (good, "gpui-kit-assets"),
            (&twice, "gpui-component"),
            (&loose, "gpui-component"),
        ] {
            let error = requirement(manifest, package).unwrap_err();
            assert!(error.contains(&format!("`{package}`")), "{error}");
        }
    }

    #[test]
    fn fuera_de_un_ci_se_niega_sin_tocar_nada() {
        let run = |args: &[&str], ci: Option<&str>| {
            let args: Vec<OsString> = args.iter().map(OsString::from).collect();
            run(
                OsStr::new("no-existe"),
                Path::new("no-existe"),
                &args,
                ci.map(OsStr::new),
            )
        };
        for ci in [None, Some("")] {
            let error = run(&["informe.md"], ci).unwrap_err();
            assert!(error.contains("solo se ejecuta en un CI"), "{error}");
        }
        assert_eq!(run(&[], Some("true")), Err(USAGE.to_owned()));
    }

    /// Un paquete publicado: su nombre, su versión, sus dependencias y su código.
    type Published = (
        &'static str,
        &'static str,
        &'static [&'static str],
        &'static str,
    );

    /// Un workspace con una vista que usa los cuatro, un programa, un crate del núcleo que no
    /// compila, y un crates.io de mentira en una carpeta con esos paquetes. Cargo no puede
    /// salir a la red.
    ///
    /// Los tests que lo compilan usan cargo y cargo-nextest de verdad, que es lo que hay que
    /// probar: solos tardan de medio segundo a uno y medio, y dentro de `check` pasan de
    /// cinco, porque se reparten la máquina con los demás.
    struct Project(TempWorkspace);

    impl Project {
        fn new(label: &str, published: &[Published], view: &str) -> Self {
            let project = Self(TempWorkspace::new(
                label,
                "[workspace]\nresolver = \"3\"\nmembers = [\"crates/*/*\"]\n\n\
                 [workspace.dependencies]\n\
                 gpui = { package = \"gpui-pre\", version = \"=0.3.15\" }\n\
                 gpui-component = \"=0.12.0\"\ngpui-kit-assets = \"=0.12.0\"\n\
                 gpui_platform = { package = \"gpui-pre-platform\", version = \"=0.3.15\" }\n\
                 otra = \"1.0.0\"\n",
            ));
            let write = |path: &str, text: &str| project.0.write(path, text);
            write(
                ".cargo/config.toml",
                "[net]\noffline = true\n\n[source.crates-io]\nreplace-with = \"registro\"\n\n\
                 [source.registro]\ndirectory = \"registro\"\n",
            );
            let config = crate::workspace_root().join(crate::nextest_config::FILE);
            write(crate::nextest_config::FILE, &read(&config).unwrap());
            for (name, version, dependencies, source) in published {
                let folder = format!("registro/{name}-{version}");
                let dependencies = dependencies.join("\n");
                write(
                    &format!("{folder}/Cargo.toml"),
                    &format!(
                        "[package]\nname = \"{name}\"\nversion = \"{version}\"\n\
                         edition = \"2024\"\n\n[dependencies]\n{dependencies}\n"
                    ),
                );
                write(&format!("{folder}/src/lib.rs"), source);
                write(&format!("{folder}/.cargo-checksum.json"), "{\"files\":{}}");
            }
            project.0.krate("crates/core/nucleo", "nucleo", "");
            write("crates/core/nucleo/src/lib.rs", "no compila\n");
            project.0.krate("crates/bins/programa", "programa", "");
            project.0.krate(
                "crates/ui/vista",
                "vista",
                "[dependencies]\ngpui.workspace = true\ngpui-component.workspace = true\n\
                 gpui-kit-assets.workspace = true\ngpui_platform.workspace = true\n\
                 otra.workspace = true\n",
            );
            write("crates/ui/vista/src/lib.rs", view);
            project
        }

        /// Apunta en `Cargo.lock` las versiones fijadas, con las viejas de lo demás.
        fn locked(self, others: &str) -> Self {
            let packages = [
                (
                    "gpui-component",
                    "0.12.0",
                    &["gpui-kit-assets", "gpui-pre"][..],
                ),
                ("gpui-kit-assets", "0.12.0", &[]),
                ("gpui-pre", "0.3.15", &[]),
                ("gpui-pre-platform", "0.3.15", &["gpui-pre"]),
                ("otra", others, &[]),
            ];
            let mut text = "version = 4\n".to_owned();
            for (name, version, dependencies) in packages {
                text += &format!(
                    "\n[[package]]\nname = \"{name}\"\nversion = \"{version}\"\n\
                     source = \"registry+https://github.com/rust-lang/crates.io-index\"\n\
                     dependencies = {dependencies:?}\n"
                );
            }
            // Los miembros también: si falta algo, `--locked` no lo admite.
            text += "\n[[package]]\nname = \"nucleo\"\nversion = \"0.0.0\"\n\n\
                     [[package]]\nname = \"programa\"\nversion = \"0.0.0\"\n\n\
                     [[package]]\nname = \"vista\"\nversion = \"0.0.0\"\ndependencies = [\
                     \"gpui-component\", \"gpui-kit-assets\", \"gpui-pre\", \
                     \"gpui-pre-platform\", \"otra\"]\n";
            self.0.write("Cargo.lock", &text);
            self
        }

        /// Pasa el canario: cómo acaba, lo que dice y el informe, si lo hay.
        fn run(&self) -> (Result<(), String>, String, Option<String>) {
            let report = self.0.root().join("informe.md");
            let mut said = Vec::new();
            let result = canary(&cargo(), self.0.root(), &report, &mut said);
            let said = String::from_utf8(said).unwrap();
            (result, said, fs::read_to_string(report).ok())
        }

        fn text(&self, path: &str) -> String {
            read(&self.0.root().join(path)).unwrap()
        }
    }

    const PINNED: [Published; 5] = [
        ("gpui-pre", "0.3.15", &[], "pub const NEW: bool = false;"),
        (
            "gpui-pre-platform",
            "0.3.15",
            &["gpui-pre = \"=0.3.15\""],
            "",
        ),
        (
            "gpui-component",
            "0.12.0",
            &["gpui-pre = \"=0.3.15\"", "gpui-kit-assets = \"0.12.0\""],
            "",
        ),
        ("gpui-kit-assets", "0.12.0", &[], ""),
        ("otra", "1.0.0", &[], ""),
    ];

    /// Con otra `gpui-pre` más nueva que ningún GPUI Kit admite, y una versión nueva de lo
    /// que no es GPUI, que no se toca.
    const NEWER: [Published; 8] = [
        (
            "gpui-pre",
            "0.3.17",
            &[],
            "pub const NEW: bool = true;\npub fn new() {}",
        ),
        ("gpui-pre", "0.3.18", &[], "pub fn newest() {}"),
        ("gpui-pre", "0.4.0", &[], "pub fn next() {}"),
        (
            "gpui-pre-platform",
            "0.3.17",
            &["gpui-pre = \"=0.3.17\""],
            "",
        ),
        ("gpui-pre-platform", "0.4.0", &["gpui-pre = \"=0.4.0\""], ""),
        (
            "gpui-component",
            "0.13.0",
            &["gpui-pre = \"=0.3.17\"", "gpui-kit-assets = \"0.13.0\""],
            "",
        ),
        ("gpui-kit-assets", "0.13.0", &[], ""),
        ("otra", "1.1.0", &[], ""),
    ];

    /// Un test que solo pasa con la `gpui-pre` fijada.
    const OLD_ONLY: &str = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn uno() {\n        assert!(!gpui::NEW);\n    }\n}\n";

    #[test]
    fn pone_la_gpui_que_pide_el_kit_mas_nuevo_y_no_toca_lo_demas() {
        let published = [&PINNED[..], &NEWER].concat();
        let view = format!(
            "pub fn a() {{ gpui::new() }}\n{}",
            OLD_ONLY.replace("!gpui", "gpui")
        );
        let project = Project::new("canario-pasa", &published, &view).locked("1.0.0");
        let (result, said, report) = project.run();
        assert_eq!(result, Ok(()), "{said}");
        assert_eq!(report, None);
        assert!(said.contains("compila y pasa los tests"), "{said}");
        // La interfaz y los programas, y no el núcleo; una vez cada orden.
        for start in ["==> cargo build --locked", "==> cargo nextest run"] {
            let mut lines = said.lines().filter(|line| line.starts_with(start));
            let line = lines.next().unwrap();
            assert!(
                line.ends_with(" --package programa --package vista"),
                "{line}"
            );
            assert_eq!(lines.next(), None, "{said}");
        }
        let manifest = project.text("Cargo.toml");
        assert_eq!(
            pins(&manifest).unwrap(),
            ["0.3.17", "0.3.17", "0.13.0", "0.13.0"]
        );
        let lock = project.text("Cargo.lock");
        for (name, version, count) in [
            ("gpui-pre", "0.3.17", 1),
            ("gpui-pre", "0.4.0", 0),
            ("gpui-pre", "0.3.15", 0),
            ("otra", "1.0.0", 1),
            ("otra", "1.1.0", 0),
        ] {
            let entry = format!("name = \"{name}\"\nversion = \"{version}\"\n");
            assert_eq!(lock.matches(&entry).count(), count, "{entry}\n{lock}");
        }
    }

    /// Si se deja elegir a cargo, se queda con la vieja sin decir nada, y parece que no hay
    /// ninguna más nueva.
    #[test]
    fn si_la_mas_nueva_choca_con_otra_version_fijada_lo_dice() {
        const CLASH: Published = (
            "gpui-component",
            "0.13.0",
            &[
                "gpui-pre = \"=0.3.17\"",
                "gpui-kit-assets = \"0.12.0\"",
                "otra = \"1.1.0\"",
            ],
            "",
        );
        let others = NEWER
            .iter()
            .filter(|(name, ..)| ![CLASH.0, "gpui-kit-assets"].contains(name));
        let published: Vec<Published> = PINNED.iter().chain(others).copied().collect();
        let published = [&published[..], &[CLASH]].concat();
        let project = Project::new("canario-choca", &published, "").locked("1.0.0");
        let manifest = project.text("Cargo.toml");
        let pinned = manifest.replace("otra = \"1.0.0\"", "otra = \"=1.0.0\"");
        assert_ne!(pinned, manifest);
        project.0.write("Cargo.toml", &pinned);
        let (result, said, report) = project.run();
        assert!(result.is_err(), "{said}");
        let report = report.unwrap();
        for part in [
            "las dependencias no encajan: `cargo update ",
            "| `gpui-component` | 0.12.0 | 0.13.0 |",
            "| `gpui-kit-assets` | 0.12.0 | 0.12.0 |",
            // Lo que explica cargo.
            "failed to select a version for `otra`",
        ] {
            assert!(report.contains(part), "falta «{part}» en:\n{report}");
        }
        assert!(!said.contains("cargo build"), "{said}");
    }

    /// Lo que pasó con `gpui-component` 1.1.0: sin ninguna `gpui-pre` a la vista, se probaba
    /// con la fijada, que no puede encajar. Con la de sus macros encaja, y si no compila, el
    /// informe dice por dónde empezar a mirar.
    #[test]
    fn si_el_kit_no_usa_gpui_pre_de_serie_se_prueba_la_de_sus_macros() {
        let published: [Published; 11] = [
            ("gpui-pre-macros", "0.3.15", &[], ""),
            ("gpui-pre-macros", "0.3.17", &[], ""),
            ("gpui-pre-macros", "0.3.18", &[], ""),
            (
                "gpui-pre",
                "0.3.15",
                &["gpui-pre-macros = \"=0.3.15\""],
                PINNED[0].3,
            ),
            (
                "gpui-pre",
                "0.3.17",
                &["gpui-pre-macros = \"=0.3.17\""],
                NEWER[0].3,
            ),
            ("gpui-pre", "0.3.18", &["gpui-pre-macros = \"=0.3.18\""], ""),
            PINNED[1],
            NEWER[3],
            (
                "gpui-component",
                "0.12.0",
                &[
                    "gpui-pre = \"=0.3.15\"",
                    "gpui-pre-macros = \"=0.3.15\"",
                    "gpui-kit-assets = \"0.12.0\"",
                ],
                "",
            ),
            (
                "gpui-component",
                "0.13.0",
                &[
                    "gpui-pre-macros = \"=0.3.17\"",
                    "gpui-kit-assets = \"0.12.0\"",
                ],
                "",
            ),
            PINNED[3],
        ];
        let published = [&published[..], &[PINNED[4]]].concat();
        let view = "const _: () = assert!(!gpui::NEW, \"solo con la vieja\");\n";
        let project = Project::new("canario-macros", &published, view);
        // `locked` no apunta las macros, y aquí no hay nada viejo que conservar.
        let mut lock = Command::new(cargo());
        lock.arg("generate-lockfile");
        let failed = step(lock, project.0.root(), "", &mut Vec::new()).unwrap();
        assert!(failed.is_none(), "{failed:?}");
        let (result, said, report) = project.run();
        assert!(result.is_err(), "{said}");
        for part in [
            "canario: gpui-pre 0.3.15 -> 0.3.17\n",
            "canario: gpui-pre-platform 0.3.15 -> 0.3.17\n",
            "canario: gpui-component 0.12.0 -> 0.13.0\n",
            "canario: `gpui-component` 0.13.0 no usa `gpui-pre` de serie",
        ] {
            assert!(said.contains(part), "falta «{part}» en:\n{said}");
        }
        let report = report.unwrap();
        for part in [
            "no compila: `cargo build ",
            "solo con la vieja",
            "\n`gpui-component` 0.13.0 no usa `gpui-pre` de serie. Se prueba con la 0.3.17",
            "mira primero si hay que pedírsela en sus `features`.\n",
        ] {
            assert!(report.contains(part), "falta «{part}» en:\n{report}");
        }
    }

    /// La que usa el kit, y no la primera ni la más nueva que haya por ahí.
    #[test]
    fn la_gpui_que_cuenta_es_la_que_usa_el_kit() {
        let package = |name: &str, version: &str, dependencies: &[&str]| {
            format!(
                "[[package]]\nname = \"{name}\"\nversion = \"{version}\"\n\
                 dependencies = [\n{}]\n\n",
                dependencies
                    .iter()
                    .map(|dependency| format!(" \"{dependency}\",\n"))
                    .collect::<String>()
            )
        };
        let versions = |uses: &[&str]| {
            let lock = [
                "version = 4\n\n".to_owned(),
                package("gpui-component-macros", "0.9.0", &[]),
                package("gpui-component", "0.13.0", uses),
                package("gpui-kit-assets", "0.13.1", &["gpui-pre 0.4.0"]),
                package("gpui-pre", "0.4.0", &[]),
                package("gpui-pre", "0.3.17", &[]),
                package("gpui-pre-macros", "0.3.16", &[]),
            ];
            let pinned = ["0.3.15", "0.3.15", "0.12.0", "0.12.0"].map(str::to_owned);
            newest(&lock.concat(), &pinned).unwrap()
        };
        for (uses, pre, assets, said) in [
            (
                &["gpui-kit-assets", "gpui-pre 0.3.17", "gpui-pre-macros"][..],
                "0.3.17",
                "0.13.1",
                "",
            ),
            (
                &["gpui-kit-assets", "gpui-pre 0.4.0"],
                "0.4.0",
                "0.13.1",
                "",
            ),
            // Si solo hay una, cargo no dice cuál.
            (&["gpui-kit-assets", "gpui-pre"], "0.4.0", "0.13.1", ""),
            // La de sus macros, y no la que haya por ahí ni la fijada.
            (
                &["gpui-pre-macros"],
                "0.3.16",
                "0.12.0",
                "Se prueba con la 0.3.16, que es la de su `gpui-pre-macros`",
            ),
            // Lo que ya no usa se queda como está.
            (
                &[],
                "0.3.15",
                "0.12.0",
                "Se prueba con la fijada, la 0.3.15",
            ),
        ] {
            let (versions, note) = versions(uses);
            assert_eq!(versions, [pre, pre, "0.13.0", assets], "{uses:?}");
            let note = note.unwrap_or_default();
            assert_eq!(note.is_empty(), said.is_empty(), "{uses:?}: {note}");
            assert!(note.contains(said), "falta «{said}» en: {note}");
        }
        let error = newest("version = 4\n", &[const { String::new() }; 4]).unwrap_err();
        assert!(
            error.contains("ninguna versión de `gpui-component`"),
            "{error}"
        );
    }

    /// Sin decir nada, cargo se quedaría con una anterior que sí admita este Rust.
    #[test]
    fn una_version_que_pide_otro_rust_se_prueba_y_se_dice() {
        let published = [&PINNED[..], &NEWER].concat();
        let project = Project::new("canario-rust", &published, "").locked("1.0.0");
        let path = "registro/gpui-component-0.13.0/Cargo.toml";
        let manifest = project.text(path);
        let newer = manifest.replace("edition =", "rust-version = \"1.999\"\nedition =");
        assert_ne!(newer, manifest);
        project.0.write(path, &newer);
        let (result, said, report) = project.run();
        assert!(result.is_err(), "{said}");
        let report = report.unwrap();
        for part in ["| `gpui-component` | 0.12.0 | 0.13.0 |", "1.999"] {
            assert!(report.contains(part), "falta «{part}» en:\n{report}");
        }
    }

    #[test]
    fn si_no_hay_ninguna_mas_nueva_no_compila_nada() {
        let project = Project::new("canario-igual", &PINNED, "no compila").locked("1.0.0");
        let manifest = project.text("Cargo.toml");
        let (result, said, report) = project.run();
        assert_eq!(result, Ok(()), "{said}");
        assert_eq!(report, None);
        assert!(said.contains("no hay ninguna más nueva"), "{said}");
        assert!(!said.contains("cargo build"), "{said}");
        assert_eq!(project.text("Cargo.toml"), manifest);
    }

    /// La vista `view` funciona con las versiones fijadas y no con las nuevas. Lo que hace
    /// falta para entender el fallo va en el informe, y lo de que con las fijadas acaba bien
    /// se ha comprobado: la orden que empieza por `order` sale dos veces.
    fn leaves_a_report(label: &str, view: &str, order: &str, parts: [&str; 2]) {
        let published = [&PINNED[..], &NEWER].concat();
        let project = Project::new(label, &published, view).locked("1.0.0");
        let (result, said, report) = project.run();
        assert!(result.is_err(), "{said}");
        assert_eq!(said.matches(order).count(), 2, "{said}");
        let report = report.unwrap();
        for part in parts.into_iter().chain([
            "| `gpui-component` | 0.12.0 | 0.13.0 |",
            "| `gpui-pre` | 0.3.15 | 0.3.17 |",
            "~~~~~~text\n",
            "Con las versiones fijadas, esa misma orden acaba bien",
        ]) {
            assert!(report.contains(part), "falta «{part}» en:\n{report}");
        }
        // Sin colores.
        assert!(!report.contains('\x1b'), "{report}");
    }

    #[test]
    fn si_no_compila_deja_el_informe() {
        leaves_a_report(
            "canario-no-compila",
            "const _: () = assert!(!gpui::NEW, \"solo con la vieja\");\n",
            "==> cargo build ",
            [
                "no compila: `cargo build --locked --package programa --package vista`",
                "solo con la vieja",
            ],
        );
    }

    #[test]
    fn si_no_pasa_los_tests_deja_el_informe() {
        leaves_a_report(
            "canario-no-pasa",
            OLD_ONLY,
            "==> cargo nextest run ",
            [
                "compila, y no pasa los tests: `cargo nextest run",
                "assertion failed: !gpui::NEW",
            ],
        );
    }

    /// Lo que tampoco funciona con las fijadas no es un aviso de GPUI: sin informe, el
    /// workflow no da el aviso.
    #[test]
    fn lo_que_tambien_falla_con_las_fijadas_no_se_achaca_a_las_nuevas() {
        let published = [&PINNED[..], &NEWER].concat();
        let view = "pub fn a() { gpui::nada() }\n";
        let project = Project::new("canario-nuestro", &published, view).locked("1.0.0");
        let before = ["Cargo.toml", "Cargo.lock"].map(|path| project.text(path));
        let (result, said, report) = project.run();
        let error = result.unwrap_err();
        assert!(error.contains("con las fijadas también falla"), "{error}");
        assert_eq!(report, None);
        assert_eq!(said.matches("==> cargo build ").count(), 2, "{said}");
        let missing = "cannot find function `nada`";
        assert_eq!(said.matches(missing).count(), 2, "{said}");
        // La segunda vez, de verdad con las fijadas.
        assert_eq!(
            before,
            ["Cargo.toml", "Cargo.lock"].map(|path| project.text(path))
        );
    }

    /// Lo que dice un script de build o un test puede llevar una valla dentro.
    #[test]
    fn lo_que_dice_una_orden_no_cierra_la_valla_del_informe() {
        let versions = [const { String::new() }; 4];
        for (said, fence) in [
            ("nada", "~~~~~~"),
            ("uno\n  ~~~~~~\n@alguien", "~~~~~~~"),
            ("~~~~~~~~~ ~~~", "~~~~~~~~~~"),
        ] {
            let problem = Problem {
                what: "no compila".to_owned(),
                said: said.to_owned(),
            };
            let report = describe(&problem, &versions, &versions, Some("una nota"));
            let block = format!("\n{fence}text\n{said}\n{fence}\n");
            assert!(report.contains(&block), "{report}");
            assert!(report.contains("|\n\nuna nota.\n\n"), "{report}");
        }
    }

    #[test]
    fn del_final_de_lo_que_dice_solo_van_las_ultimas_lineas() {
        const AGAIN: &str = "TERMIGOD_XTASK_CANARY";
        if std::env::var_os(AGAIN).is_some() {
            for line in 0..LINES + 50 {
                println!("línea {line} {}", "x".repeat(LINE));
            }
            return;
        }
        let mut command = Command::new(std::env::current_exe().unwrap());
        let name = "gpui_canary::tests::del_final_de_lo_que_dice_solo_van_las_ultimas_lineas";
        command
            .args(["--exact", name, "--nocapture"])
            .env(AGAIN, "1");
        let mut out = Vec::new();
        let (status, said) = follow(command, &mut out).unwrap();
        assert!(status.success());
        assert!(String::from_utf8(out).unwrap().contains("línea 0 "));
        assert_eq!(said.split('\n').count(), LINES);
        assert!(!said.contains("línea 0 "));
        assert!(said.lines().all(|line| line.chars().count() <= LINE));
    }
}
