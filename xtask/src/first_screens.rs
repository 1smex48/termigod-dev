//! `cargo xtask first-screens`: baja Claude Code, Codex y opencode, en la versión que se fija
//! aquí, y lanza cada uno dentro del terminal de Termigod, sin ventana y **sin ninguna cuenta**,
//! hasta su primera pantalla. Es el trabajo `agentes` de `nightly.yml`, y sirve para enterarse de
//! que una versión nuestra ya no los abre, no los pinta o no los cierra. No dice nada de lo que
//! hacen con una sesión iniciada: eso lo mira `cargo xtask agent-smoke`, en local.
//!
//! **Solo en un CI**: ejecuta tres programas de fuera. Quien los lanza es `agent-smoke
//! --first-screen`, de `tg-testkit`, que también se niega sin la variable `CI`, y que además no
//! les deja ver ninguna cuenta: les da una carpeta de usuario vacía y un entorno sin claves.
//!
//! **Lo que se baja** es el paquete de cada sistema del registro de npm, que lleva el ejecutable,
//! sin npm y sin ejecutar ningún guion de instalación. Se comprueba con el SHA-512 que publica el
//! registro, fijado aquí, antes de escribirlo en el disco, y se saca como el Zig de
//! `build-ghostty`, mirando antes cada entrada. Queda en la carpeta temporal del sistema, y no en
//! `target/`, porque `agent-smoke` no hace caso de un agente que esté dentro del repositorio.
//!
//! **Las versiones están solo aquí.** Para cambiar una, se cambian a la vez la versión y sus tres
//! resúmenes, que son el `dist.integrity` de `https://registry.npmjs.org/PAQUETE/VERSIÓN`, sin el
//! `sha512-` de delante. Conviene que sea la misma que se leyó para la definición de
//! `crates/core/tg-agent-pty/agents/`.
//!
//! **Que uno falle no para a los otros**: van uno detrás de otro, el resumen dice cómo le ha ido a
//! cada uno, y el comando acaba mal si ha fallado alguno. Se escribe antes de empezar cada uno y al
//! acabar, y así, si algo corta el trabajo a la mitad, dice con cuál estaba y cuáles faltan.

use std::env;
use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::fs;
use std::io::{BufRead, BufReader};
use std::iter;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::build_ghostty::{check_extracted, check_tar};
use crate::build_ghostty_tools::{tar_extract, tar_list};
use crate::hashes::Pinned;
use crate::native_tools::curl_download;
use crate::{native, program, testkit};

const USAGE: &str = "uso: cargo xtask first-screens RESUMEN, con el archivo en el que se escribe \
                     cómo le ha ido a cada agente";

/// El programa que los lanza, de `tg-testkit`.
const SMOKE: &str = "agent-smoke";

/// De dónde se bajan. No redirige a otro sitio.
const HOSTS: [&str; 1] = ["registry.npmjs.org"];

/// Lo más que puede ocupar un paquete. El mayor de los que se conoce el tamaño, el de Codex para
/// Windows, son 173 MB.
const LIMIT: u64 = 400_000_000;

/// La carpeta que lleva dentro un paquete de npm.
const TOP: &str = "package";

/// Lo que se espera a la primera pantalla, en segundos. Es mucho por la primera vez que arranca
/// un programa de 300 MB en un runner.
const TIMEOUT: &str = "120";

/// Los sistemas para los que hay un paquete fijado, como los llama Rust: son los de los runners
/// del trabajo.
pub const SYSTEMS: [(&str, &str); 3] = [
    ("windows", "x86_64"),
    ("linux", "x86_64"),
    ("macos", "aarch64"),
];

/// Un agente, en la versión que se prueba.
#[derive(Debug, Clone, Copy)]
struct Agent {
    /// Con qué nombre lo conoce `agent-smoke`.
    id: &'static str,
    /// Cómo se llama, como lo escribe `agent-smoke`.
    name: &'static str,
    /// Su programa, sin la extensión que lleva en Windows.
    program: &'static str,
    version: &'static str,
    /// Dónde está el paquete en el registro, con `SISTEMA` y `VERSIÓN` por poner.
    tarball: &'static str,
    /// Cómo llama a cada sistema de [`SYSTEMS`], en su orden, y el SHA-512 de ese paquete.
    packages: [(&'static str, &'static str); SYSTEMS.len()],
}

/// Los tres. Los resúmenes son los que da el registro, leídos el 2026-12-28.
const AGENTS: [Agent; 3] = [
    Agent {
        id: "claude-code",
        name: "Claude Code",
        program: "claude",
        version: "2.1.358",
        tarball: "@anthropic-ai/claude-code-SISTEMA/-/claude-code-SISTEMA-VERSIÓN.tgz",
        packages: [
            (
                "win32-x64",
                "b9yS5gEnQTGbNsu3FIhbqlgQ9g7Yplc9VCZWuOHR2Y4Wc996iZ/u8+3BE8W2IkPGn0+iqnaX/7gQ+NZbL3OHGA==",
            ),
            (
                "linux-x64",
                "hJzq7K+oWwLZAe6VlpCAvk2WE3ZQKybzSveBE3a+9VD5ICQHkoc+J5wu1aiabJuTafMImHES9i9CQYI6LfF1KA==",
            ),
            (
                "darwin-arm64",
                "ygAGn2BPSlrr3kACiuPG5P3keIb4MEJaUFVWIdquH2Y+3cTrIwWKCowp1HqBfQi3UUS+q0YCMK0v3LqucM0Q2A==",
            ),
        ],
    },
    Agent {
        id: "codex",
        name: "Codex",
        program: "codex",
        version: "0.180.0",
        tarball: "@openai/codex/-/codex-VERSIÓN-SISTEMA.tgz",
        packages: [
            (
                "win32-x64",
                "d2lvL89PG2IqUOoF66EeGOUP9swhXcXDrjcEUqf0oEwa6jUWbGGpi6pnZWugr4UsqsHNcPgMlA5JnHINRH6g0Q==",
            ),
            (
                "linux-x64",
                "J4NDVus5omTCK+onN+a8KFUcXmP2ddc3FB/FPikrGQfIU5eJyMZ/5gu5bvp49+9pbbvx2YwO6VDMqmT+arcyQg==",
            ),
            (
                "darwin-arm64",
                "19IG8fNGmwNPqdkP9EusfDJKCP1iexr+WqpgUMSBD5fSstK25p4G+g4w43G1Mlu286PI+nFEDWyA1bjVSTxAJA==",
            ),
        ],
    },
    // El paquete `opencode-ai` es de la versión 1, que la app no reconoce (nota 0015).
    Agent {
        id: "opencode",
        name: "opencode",
        program: "opencode",
        version: "2.6.7",
        tarball: "@opencode/cli-SISTEMA/-/cli-SISTEMA-VERSIÓN.tgz",
        packages: [
            (
                "windows-x64",
                "GcyU7j+4Q8SWX3unm+/15bhkp2e82zMCCzvdGmG5zKze8OoqFB4UDuElAtQDwLVEPezRTOd1kTsw5kGzkyQsFg==",
            ),
            (
                "linux-x64",
                "4pfpm0qmYurFPWJe30ev/hw6BTub0mgdLkBgqukTsQxwOh/DIF0erJsB0mSbT6VSMJS8i/ZyHlMOQVAvSfbvRA==",
            ),
            (
                "darwin-arm64",
                "mgAUxpX7mVpQRyMUaEFw2/bZI6GiVSr56aCCEShJGHRB+AYIG9bZhj/+v4VCITClBbUVKxu8PV1Q6F2tWAYtHw==",
            ),
        ],
    },
];

impl Agent {
    /// La dirección de su paquete para ese sistema de [`SYSTEMS`], y lo que tiene que dar.
    fn package(&self, system: usize) -> (String, Pinned) {
        let (name, hash) = self.packages[system];
        let path = self
            .tarball
            .replace("SISTEMA", name)
            .replace("VERSIÓN", self.version);
        let url = format!("https://{}/{path}", HOSTS[0]);
        (url, Pinned::Sha512Base64(hash))
    }

    /// Cómo se llama el archivo de su programa en este sistema.
    fn file(&self) -> String {
        format!("{}{}", self.program, env::consts::EXE_SUFFIX)
    }
}

/// Cómo le ha ido a uno.
struct Outcome {
    name: &'static str,
    version: &'static str,
    /// Lo que ha dicho `agent-smoke`, que no lleva nada de la pantalla. Vacío si no se llegó a
    /// lanzar.
    said: String,
    result: Result<(), String>,
}

/// Pide una dirección y da lo que llega.
type Download<'a> = &'a dyn Fn(&str) -> Result<Vec<u8>, String>;

/// Lanza un agente, que está en esa carpeta, y apunta lo que diga `agent-smoke`.
type Launch<'a> = &'a dyn Fn(&Agent, &Path, &mut String) -> Result<(), String>;

/// `cargo` es el programa, sin argumentos, y `ci`, lo que vale la variable de entorno `CI`.
pub fn run(
    cargo: Command,
    root: &Path,
    args: &[OsString],
    ci: Option<&OsStr>,
) -> Result<(), String> {
    let [summary] = args else {
        return Err(USAGE.to_owned());
    };
    if ci.is_none_or(OsStr::is_empty) {
        return Err(
            "`first-screens` baja y ejecuta tres agentes de código, y solo se ejecuta en un CI: \
             no está puesta la variable de entorno `CI`"
                .to_owned(),
        );
    }
    let system = system(env::consts::OS, env::consts::ARCH)?;
    // Antes de bajar nada: si no compila, no hay con qué lanzarlos.
    let smoke = program::build(cargo, root, &testkit::build_args(SMOKE))?;
    let folder = Folder::new()?;
    all(
        &AGENTS,
        system,
        &folder.0,
        &root.join(summary),
        &|url| curl_download(url, LIMIT, &HOSTS),
        &|agent, programs, said| launch(command(&smoke, agent, programs)?, said),
    )
}

/// Qué sistema de [`SYSTEMS`] es ese.
fn system(os: &str, arch: &str) -> Result<usize, String> {
    let mut systems = SYSTEMS.iter();
    systems
        .position(|system| *system == (os, arch))
        .ok_or_else(|| format!("no hay ningún paquete fijado para {os} {arch}"))
}

/// Dónde se dejan mientras se prueban. Se borra al acabar.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Result<Self, String> {
        let path = env::temp_dir().join(format!("termigod-agentes-{}", std::process::id()));
        native::remove(&path)?;
        fs::create_dir(&path)
            .map_err(|error| format!("no se pudo crear {}: {error}", path.display()))?;
        Ok(Self(path))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        if let Err(error) = native::remove(&self.0) {
            println!("aviso: {error}");
        }
    }
}

/// Prueba esos agentes, uno detrás de otro, y deja en `summary` cómo le ha ido a cada uno.
fn all(
    agents: &[Agent],
    system: usize,
    folder: &Path,
    summary: &Path,
    download: Download<'_>,
    launch: Launch<'_>,
) -> Result<(), String> {
    let save = |outcomes: &[Outcome], left: &[Agent]| {
        fs::write(summary, report(SYSTEMS[system], outcomes, left))
            .map_err(|error| format!("no se pudo escribir {}: {error}", summary.display()))
    };
    let mut outcomes = Vec::new();
    for (done, agent) in agents.iter().enumerate() {
        save(&outcomes, &agents[done..])?;
        println!("\n{} {}", agent.name, agent.version);
        let mut said = String::new();
        let result = prepare(agent, system, folder, download)
            .and_then(|programs| launch(agent, &programs, &mut said))
            .and_then(|()| check_version(agent, &said));
        if let Err(problem) = &result {
            println!("FALLA: {problem}");
        }
        outcomes.push(Outcome {
            name: agent.name,
            version: agent.version,
            said,
            result,
        });
    }
    save(&outcomes, &[])?;
    let failed = outcomes.iter().filter(|outcome| outcome.result.is_err());
    let failed: Vec<&str> = failed.map(|outcome| outcome.name).collect();
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!("no ha ido bien: {}", failed.join(", ")))
    }
}

/// Baja un agente, comprueba que es el fijado y lo saca en `folder`. Da la carpeta en la que
/// queda su programa.
fn prepare(
    agent: &Agent,
    system: usize,
    folder: &Path,
    download: Download<'_>,
) -> Result<PathBuf, String> {
    let (url, hash) = agent.package(system);
    println!("  se pide {url}");
    let bytes = download(&url)?;
    hash.check(&bytes).map_err(|reason| {
        format!("lo descargado de {url} no es lo fijado y se descarta: {reason}")
    })?;
    unpack(&bytes, &folder.join(agent.id), &agent.file())
}

/// Saca en `folder`, que no existe, un paquete de npm, y da la carpeta en la que está su único
/// archivo llamado `file`.
///
/// Se busca por el nombre y no por una ruta fija: cada uno lo pone en un sitio, y el de Claude
/// Code no está escrito en ninguno que se pueda leer sin bajarlo.
fn unpack(bytes: &[u8], folder: &Path, file: &str) -> Result<PathBuf, String> {
    const ARCHIVE: &str = "paquete.tgz";
    let archive = folder.join(ARCHIVE);
    let into = folder.join("sacado");
    fs::create_dir_all(&into)
        .and_then(|()| fs::write(&archive, bytes))
        .map_err(|error| format!("no se pudo escribir {}: {error}", archive.display()))?;
    let listing = tar_list(&archive, "el paquete")?;
    check_tar(&listing, ARCHIVE, TOP)?;
    tar_extract(&archive, &into, "el paquete")?;
    check_extracted(&into, TOP)?;
    // Son cientos de MB, y ya no hace falta.
    native::remove(&archive)?;

    let mut found = Vec::new();
    find(&into, file, &mut found)
        .map_err(|error| format!("no se pudo mirar lo que lleva el paquete: {error}"))?;
    let [folder] = &found[..] else {
        return Err(format!(
            "el paquete tiene que llevar un archivo `{file}`, y lleva {}",
            found.len()
        ));
    };
    make_executable(&folder.join(file))
        .map_err(|error| format!("no se pudo hacer ejecutable `{file}`: {error}"))?;
    Ok(folder.clone())
}

/// Apunta en `found` las carpetas que tienen dentro un archivo llamado `file`, sin entrar en los
/// enlaces.
fn find(folder: &Path, file: &str, found: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            find(&entry.path(), file, found)?;
        } else if kind.is_file() && entry.file_name() == file {
            found.push(folder.to_owned());
        }
    }
    Ok(())
}

/// Lo que hace npm con el programa de un paquete al instalarlo. En Windows no hace falta.
fn make_executable(program: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(program, fs::Permissions::from_mode(0o755))?;
    }
    #[cfg(not(unix))]
    let _ = program;
    Ok(())
}

/// `agent-smoke`, que está en `smoke`, para ese agente. Lo busca en el `PATH`, así que su carpeta
/// va la primera: si el runner trae otro, no se usa.
fn command(smoke: &Path, agent: &Agent, programs: &Path) -> Result<Command, String> {
    let path = env::var_os("PATH").unwrap_or_default();
    let folders = iter::once(programs.to_owned()).chain(env::split_paths(&path));
    let path = env::join_paths(folders)
        .map_err(|error| format!("no se pudo poner su carpeta en el PATH: {error}"))?;
    let mut command = Command::new(smoke);
    command
        .args(["--first-screen", "--agent", agent.id, "--timeout", TIMEOUT])
        .env("PATH", path);
    Ok(command)
}

/// Ejecuta `command` y apunta en `said` lo que escribe, que sale además según llega. Si acaba
/// mal, el error es lo último que dijo, que lleva «FALLA». Si no lo lleva es que se ha roto él, y
/// lo que explique por qué va a la salida de errores, que no se recoge.
fn launch(mut command: Command, said: &mut String) -> Result<(), String> {
    let failed = |error| format!("no se pudo ejecutar `{SMOKE}`: {error}");
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    if let Some(output) = child.stdout.take() {
        for line in BufReader::new(output).split(b'\n') {
            let line = line.map_err(failed)?;
            let line = String::from_utf8_lossy(&line);
            let line = line.trim_end();
            println!("  {line}");
            said.push_str(line);
            said.push('\n');
        }
    }
    let status = child.wait().map_err(failed)?;
    if status.success() {
        return Ok(());
    }
    match said.lines().last() {
        Some(last) if last.contains("FALLA") => Err(last.to_owned()),
        _ => Err(format!(
            "`{SMOKE}` se ha roto ({status}). Si ha dicho por qué, está en el registro del trabajo"
        )),
    }
}

/// `Ok` si lo que se ha lanzado dice que es el agente fijado, en la versión fijada. Si no dice
/// una versión que se entienda, la definición de `tg-agent-pty` ya no vale, y también es un fallo.
fn check_version(agent: &Agent, said: &str) -> Result<(), String> {
    let first = said.lines().next().unwrap_or_default();
    let expected = format!("{} {},", agent.name, agent.version);
    if first.starts_with(&expected) {
        Ok(())
    } else {
        Err(format!(
            "se ha probado «{first}», y tenía que ser {} {}",
            agent.name, agent.version
        ))
    }
}

/// El resumen, en Markdown. `left` son los que faltan: el primero, al que se está probando.
fn report((os, arch): (&str, &str), outcomes: &[Outcome], left: &[Agent]) -> String {
    let mut text = format!(
        "## Los agentes, sin cuenta y hasta su primera pantalla: {os} {arch}\n\n\
         | Agente | | |\n|---|---|---|\n"
    );
    for outcome in outcomes {
        let (how, what) = match &outcome.result {
            Ok(()) => ("Bien", outcome.said.lines().last().unwrap_or_default()),
            Err(problem) => ("**Falla**", problem.as_str()),
        };
        let what = what.replace('|', "\\|").replace('\n', " ");
        let (name, version) = (outcome.name, outcome.version);
        let _ = writeln!(text, "| {name} {version} | {how} | {what} |");
    }
    for (place, Agent { name, version, .. }) in left.iter().enumerate() {
        let how = match place {
            0 => "| **Sin acabar** | se cortó mientras se probaba |",
            _ => "| **Sin probar** | se cortó antes de llegar a él |",
        };
        let _ = writeln!(text, "| {name} {version} {how}");
    }
    for outcome in outcomes.iter().filter(|outcome| !outcome.said.is_empty()) {
        let (name, said) = (outcome.name, &outcome.said);
        let _ = write!(text, "\n### {name}\n\n~~~~~~text\n{said}~~~~~~\n");
    }
    text
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::native_tools::allowed_url_in;
    use crate::testing::{TempFolder, TempWorkspace, cargo};

    #[test]
    fn cada_paquete_se_pide_al_registro_de_npm_con_su_resumen() {
        let mut seen = Vec::new();
        for agent in &AGENTS {
            for system in 0..SYSTEMS.len() {
                let (url, hash) = agent.package(system);
                assert_eq!(allowed_url_in(&url, &HOSTS), Ok(()), "{url}");
                assert_eq!(url.matches(agent.version).count(), 1, "{url}");
                assert!(
                    !url.contains("SISTEMA") && !url.contains("VERSIÓN"),
                    "{url}"
                );
                // Un SHA-512 en base64: 64 bytes, con su relleno.
                let expected = hash.expected();
                assert_eq!((hash.algorithm(), expected.len()), ("SHA-512", 88), "{url}");
                assert!(expected.ends_with("=="), "{url}");
                seen.extend([url, expected.to_owned()]);
            }
        }
        let all = seen.len();
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), all, "hay alguno repetido");
        let url = |agent: usize, system| AGENTS[agent].package(system).0;
        assert_eq!(
            [url(0, 0), url(1, 1), url(2, 2)],
            [
                "https://registry.npmjs.org/@anthropic-ai/claude-code-win32-x64/-/claude-code-win32-x64-2.1.358.tgz",
                "https://registry.npmjs.org/@openai/codex/-/codex-0.180.0-linux-x64.tgz",
                "https://registry.npmjs.org/@opencode/cli-darwin-arm64/-/cli-darwin-arm64-2.6.7.tgz",
            ]
        );
    }

    /// Los tres números de una versión.
    fn numbers(version: &str) -> [u32; 3] {
        let numbers: Vec<u32> = version
            .split('.')
            .map(|part| part.parse().unwrap())
            .collect();
        numbers.try_into().unwrap()
    }

    /// Son los de las definiciones de la app, y no anteriores a la primera versión que cuenta su
    /// estado: con una anterior no se probaría lo mismo.
    #[test]
    fn son_los_agentes_de_la_app_en_una_version_que_vale() {
        let folder = crate::workspace_root().join("crates/core/tg-agent-pty/agents");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), AGENTS.len());
        for agent in &AGENTS {
            let path = folder.join(format!("{}.toml", agent.id));
            let text = fs::read_to_string(path).unwrap();
            let field = |name: &str| {
                let start = format!("{name} = \"");
                let mut lines = text.lines();
                let value = lines.find_map(|line| line.strip_prefix(&start));
                value.unwrap().trim_end_matches('"').to_owned()
            };
            assert_eq!(field("id"), agent.id);
            assert_eq!(field("name"), agent.name);
            assert_eq!(field("program"), agent.program);
            let minimum = field("minimum_version");
            assert!(numbers(agent.version) >= numbers(&minimum), "{}", agent.id);
        }
    }

    #[test]
    fn hay_paquete_para_los_runners_del_trabajo_y_para_ninguno_mas() {
        assert_eq!(system("windows", "x86_64"), Ok(0));
        assert_eq!(system("macos", "aarch64"), Ok(2));
        for (os, arch) in [("linux", "aarch64"), ("freebsd", "x86_64")] {
            let error = system(os, arch).unwrap_err();
            assert!(error.ends_with(&format!("{os} {arch}")), "{error}");
        }
    }

    /// Ni compila, ni baja, ni ejecuta nada.
    #[test]
    fn fuera_de_un_ci_se_niega() {
        let folder = TempFolder::new("first-screens-fuera");
        let summary = OsString::from("resumen.md");
        let run = |args: &[OsString], ci: Option<&str>| {
            let cargo = Command::new("no-existe-este-cargo");
            run(cargo, folder.path(), args, ci.map(OsStr::new)).unwrap_err()
        };
        for ci in [None, Some("")] {
            let error = run(std::slice::from_ref(&summary), ci);
            assert!(error.contains("solo se ejecuta en un CI"), "{error}");
        }
        for args in [&[][..], &[summary.clone(), summary.clone()]] {
            assert_eq!(run(args, Some("true")), USAGE);
        }
        // Con ella, lo primero es compilar.
        let error = run(std::slice::from_ref(&summary), Some("true"));
        let expected = "no se pudo ejecutar `cargo build ";
        assert!(error.starts_with(expected), "{error}");
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
    }

    /// Un paquete hecho con el `tar` de este sistema, con esos archivos dentro de `top`.
    fn package(folder: &Path, top: &str, files: &[&str]) -> Vec<u8> {
        let source = folder.join("origen");
        for file in files {
            let path = source.join(top).join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, format!("soy {file}")).unwrap();
        }
        let archive = folder.join("hecho.tgz");
        let status = Command::new("tar")
            .arg("-czf")
            .arg(&archive)
            .arg("-C")
            .arg(&source)
            .arg(top)
            .status()
            .unwrap();
        assert!(status.success());
        fs::remove_dir_all(source).unwrap();
        fs::read(archive).unwrap()
    }

    #[test]
    fn se_saca_y_se_encuentra_el_programa_este_donde_este() {
        let temp = TempFolder::new("first-screens-sacar");
        let made = |files: &[&str]| package(temp.path(), TOP, files);
        let bytes = made(&["package.json", "vendor/x/bin/codex.exe", "bin/codex.js"]);
        let folder = temp.path().join("bueno");
        let programs = unpack(&bytes, &folder, "codex.exe").unwrap();
        let expected = "sacado/package/vendor/x/bin";
        assert_eq!(programs, native::join(&folder, expected));
        let program = programs.join("codex.exe");
        assert_eq!(fs::read(&program).unwrap(), b"soy vendor/x/bin/codex.exe");
        // Lo bajado, que ocupa mucho, ya no está.
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&program).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o755);
        }

        for (label, files, count) in [
            ("ninguno", &["claude", "claude.exe/leeme"][..], 0),
            ("dos", &["claude.exe", "otra/claude.exe"], 2),
        ] {
            let folder = temp.path().join(label);
            let error = unpack(&made(files), &folder, "claude.exe").unwrap_err();
            let expected = format!("un archivo `claude.exe`, y lleva {count}");
            assert!(error.ends_with(&expected), "{error}");
        }
    }

    #[test]
    fn uno_que_no_es_un_paquete_de_npm_no_se_saca() {
        let temp = TempFolder::new("first-screens-raro");
        let bytes = package(temp.path(), "otra", &["claude.exe"]);
        let folder = temp.path().join("raro");
        let error = unpack(&bytes, &folder, "claude.exe").unwrap_err();
        assert!(error.contains("no está dentro de `package/`"), "{error}");
        assert_eq!(fs::read_dir(folder.join("sacado")).unwrap().count(), 0);
    }

    /// Con un paquete de verdad: el segundo no va bien, y a los otros se les prueba igual.
    #[test]
    fn que_uno_falle_no_para_a_los_otros() {
        let temp = TempFolder::new("first-screens-todos");
        let file = AGENTS[0].file();
        let bytes = package(temp.path(), TOP, &[file.as_str()]);
        let hash: &'static str = Pinned::Sha512Base64("").actual(&bytes).leak();
        let agents = AGENTS.map(|agent| Agent {
            program: "claude",
            packages: agent.packages.map(|(name, _)| (name, hash)),
            ..agent
        });
        let launched = RefCell::new(Vec::new());
        let launch = |agent: &Agent, programs: &Path, said: &mut String| {
            assert!(programs.join(&file).is_file());
            launched.borrow_mut().push(agent.id);
            // El tercero dice que es de otra versión.
            let version = if agent.id == "opencode" {
                "1.0.0"
            } else {
                agent.version
            };
            said.push_str(&format!("{} {version}, x\nPrimera pantalla\n", agent.name));
            if agent.id == "codex" {
                Err("no llega".to_owned())
            } else {
                Ok(())
            }
        };
        let summary = temp.path().join("resumen.md");
        let download = |_: &str| Ok(bytes.clone());
        let run = |agents: &[Agent]| all(agents, 0, temp.path(), &summary, &download, &launch);

        assert_eq!(run(&agents).unwrap_err(), "no ha ido bien: Codex, opencode");
        assert_eq!(*launched.borrow(), ["claude-code", "codex", "opencode"]);
        let text = fs::read_to_string(&summary).unwrap();
        for line in [
            "| Claude Code 2.1.358 | Bien | Primera pantalla |\n",
            "| Codex 0.180.0 | **Falla** | no llega |\n",
            "| opencode 2.6.7 | **Falla** | se ha probado «opencode 1.0.0, x», y tenía que ser",
        ] {
            assert!(text.contains(line), "falta «{line}»:\n{text}");
        }
        fs::remove_dir_all(temp.path().join("claude-code")).unwrap();
        assert_eq!(run(&agents[..1]), Ok(()));
    }

    #[test]
    fn lo_que_no_se_baja_o_no_es_lo_fijado_no_se_lanza_y_el_resumen_lo_dice() {
        let temp = TempFolder::new("first-screens-otra-cosa");
        let summary = temp.path().join("resumen.md");
        let asked = RefCell::new(Vec::new());
        let download = |url: &str| {
            // Lo escrito hasta ahora, que es lo que queda si algo lo corta aquí.
            let written = fs::read_to_string(&summary).unwrap_or_default();
            let count = |how: &str| written.matches(&format!("| **{how}** |")).count();
            asked
                .borrow_mut()
                .push(["Falla", "Sin acabar", "Sin probar"].map(count));
            if url.contains("codex") {
                Err("se cortó | la red".to_owned())
            } else {
                Ok(b"otra cosa".to_vec())
            }
        };
        let launch = |_: &Agent, _: &Path, _: &mut String| panic!("no hay nada que lanzar");
        let error = all(&AGENTS, 1, temp.path(), &summary, &download, &launch).unwrap_err();
        assert_eq!(error, "no ha ido bien: Claude Code, Codex, opencode");
        assert_eq!(*asked.borrow(), [[0, 1, 2], [1, 1, 1], [2, 1, 0]]);
        let text = fs::read_to_string(&summary).unwrap();
        assert!(text.contains("primera pantalla: linux x86_64\n"), "{text}");
        assert!(!text.contains("**Sin "), "{text}");
        for line in [
            "| Claude Code 2.1.358 | **Falla** | lo descargado de https://registry.npmjs.org/",
            "| Codex 0.180.0 | **Falla** | se cortó \\| la red |\n",
            "| opencode 2.6.7 | **Falla** | lo descargado de https://registry.npmjs.org/",
        ] {
            assert!(text.contains(line), "falta «{line}»:\n{text}");
        }
        // De lo que no es lo fijado no se escribe nada en el disco.
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
    }

    #[test]
    fn el_resumen_lleva_como_le_ha_ido_a_cada_uno_y_lo_que_ha_dicho() {
        let outcome = |agent: usize, said: &str, result| Outcome {
            name: AGENTS[agent].name,
            version: AGENTS[agent].version,
            said: said.to_owned(),
            result,
        };
        let outcomes = [
            outcome(0, "Claude Code 2.1.358, x\nPrimera pantalla, y\n", Ok(())),
            outcome(1, "", Err("no baja".to_owned())),
            outcome(2, "a\nFALLA b\n", Err("FALLA b".to_owned())),
        ];
        assert_eq!(
            report(("windows", "x86_64"), &outcomes, &[]),
            "## Los agentes, sin cuenta y hasta su primera pantalla: windows x86_64\n\n\
             | Agente | | |\n|---|---|---|\n\
             | Claude Code 2.1.358 | Bien | Primera pantalla, y |\n\
             | Codex 0.180.0 | **Falla** | no baja |\n\
             | opencode 2.6.7 | **Falla** | FALLA b |\n\
             \n### Claude Code\n\n~~~~~~text\nClaude Code 2.1.358, x\nPrimera pantalla, y\n~~~~~~\n\
             \n### opencode\n\n~~~~~~text\na\nFALLA b\n~~~~~~\n"
        );
        // Mientras se prueba el segundo, que es lo que queda si algo lo corta.
        let text = report(("linux", "x86_64"), &outcomes[..1], &AGENTS[1..]);
        let rows: Vec<&str> = text.lines().skip(4).take(4).collect();
        assert_eq!(
            rows,
            [
                "| Claude Code 2.1.358 | Bien | Primera pantalla, y |",
                "| Codex 0.180.0 | **Sin acabar** | se cortó mientras se probaba |",
                "| opencode 2.6.7 | **Sin probar** | se cortó antes de llegar a él |",
                "",
            ]
        );
    }

    #[test]
    fn se_prueba_la_version_fijada_y_no_otra() {
        let agent = &AGENTS[0];
        let good = "Claude Code 2.1.358, sin ninguna cuenta, en un terminal de 120x40\nmás\n";
        assert_eq!(check_version(agent, good), Ok(()));
        for said in [
            "",
            "más\nClaude Code 2.1.358, x\n",
            "Claude Code 2.1.3589, x\n",
            "Claude Code 2.1.357, x\n",
            "Claude Code, que no dice una versión que se entienda, x\n",
            "Codex 2.1.358, x\n",
        ] {
            let error = check_version(agent, said).unwrap_err();
            assert!(
                error.ends_with("tenía que ser Claude Code 2.1.358"),
                "{error}"
            );
        }
    }

    /// Un `agent-smoke` de mentira, compilado aquí, que dice con qué lo han lanzado. Con Codex
    /// acaba bien; con opencode, mal, y dice por qué; y con Claude Code se rompe.
    #[test]
    fn se_lanza_con_su_carpeta_la_primera_del_path_y_se_apunta_lo_que_dice() {
        let project = TempWorkspace::new(
            "first-screens-lanzar",
            "[workspace]\nresolver = \"3\"\nmembers = [\"app\"]\n",
        );
        project.krate("app", "app", "");
        let source = "\
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    println!(\"{}\", args.join(\" \"));
    let path = std::env::var_os(\"PATH\").unwrap();
    println!(\"{}\", std::env::split_paths(&path).next().unwrap().display());
    if args[2] == \"opencode\" {
        println!(\"FALLA algo\");
    }
    std::process::exit(match &*args[2] {
        \"codex\" => 0,
        \"opencode\" => 1,
        _ => 101,
    });
}
";
        project.write("app/src/main.rs", source);
        let mut build = Command::new(cargo());
        build.env("CARGO_TARGET_DIR", project.root().join("compilado"));
        let smoke = program::build(build, project.root(), &["build", "--bin", "app"]).unwrap();
        let programs = project.root().join("programas");

        let launched = |agent: usize| {
            let mut said = String::new();
            let command = command(&smoke, &AGENTS[agent], &programs).unwrap();
            let result = launch(command, &mut said);
            (result, said)
        };
        let said = |id: &str| {
            let programs = programs.display();
            format!("--first-screen --agent {id} --timeout {TIMEOUT}\n{programs}\n")
        };
        assert_eq!(launched(1), (Ok(()), said("codex")));
        let (result, text) = launched(2);
        assert_eq!(result, Err("FALLA algo".to_owned()));
        assert_eq!(text, format!("{}FALLA algo\n", said("opencode")));
        // Lo último que dijo no es el motivo.
        let (result, text) = launched(0);
        let error = result.unwrap_err();
        assert!(
            error.starts_with("`agent-smoke` se ha roto (") && error.contains("101"),
            "{error}"
        );
        assert_eq!(text, said("claude-code"));

        let mut said = String::new();
        let error = launch(Command::new("no-existe-este-programa"), &mut said).unwrap_err();
        assert!(
            error.starts_with("no se pudo ejecutar `agent-smoke`"),
            "{error}"
        );
        assert_eq!(said, "");
    }
}
