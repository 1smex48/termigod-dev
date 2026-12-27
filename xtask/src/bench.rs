//! `cargo xtask bench`: ejecuta los benchmarks de `tg-bench` (nota 0004,
//! «Decisiones (2026-12-24), paquete P20»).
//!
//! El binario va aparte, compilado por `program::build` con `--release`, para
//! que `xtask` no compile el núcleo. Qué benchmarks hay lo dice él (`--list`), y
//! también cuáles no se cuentan (`counted`): añadir uno no pide cambiar nada
//! aquí, solo dar su base si se cuenta.
//!
//! - **`--quick`**, que ejecuta CI: la pasada pequeña de cada uno, en un
//!   proceso por benchmark. En Windows y macOS comprueba que funcionan. En
//!   Linux, además, cuenta sus instrucciones con cachegrind y las compara con
//!   `bench/base-quick.json` (`bench_base.rs`), menos las de los que no se
//!   cuentan, que solo ejecuta. Con `--write-base`, que solo vale en Linux,
//!   escribe ese archivo con lo contado.
//! - **`--full`**, en local antes de cada etiqueta: mide de verdad y añade una
//!   línea a `bench/history.jsonl` (`bench_history.rs`).
//!
//! # Que el recuento solo cambie con el código
//!
//! Lo que se puede fijar se fija, y lo que no, se apunta en la base y se compara
//! en cada informe:
//!
//! - **El entorno y las rutas** van en la pila y mueven lo que hay detrás. El
//!   proceso contado recibe solo las variables de [`FIXED_ENV`] y se lanza como
//!   `./tg-bench` desde su carpeta. Así tampoco valen `VALGRIND_OPTS` ni el
//!   `.valgrindrc` de la carpeta personal, que cambian lo que hace valgrind.
//! - **Las opciones de compilación** que vienen del entorno se quitan
//!   ([`changes_the_build`]).
//! - **La CPU**. La glibc, simdutf y Highway eligen versión de sus funciones
//!   según la que ven, y dentro de valgrind ven la que él presenta, que solo
//!   depende de unas pocas capacidades de la de verdad: esas son las que se
//!   apuntan ([`CPU_FLAGS`]), y el modelo solo se enseña. También los hilos,
//!   por si un asignador de memoria reparte según cuántos hay.
//! - **Las versiones** de valgrind, de la glibc y de Rust se apuntan. La de Rust
//!   la fija `rust-toolchain.toml`; la glibc viene con la imagen del runner, y
//!   valgrind, del repositorio de Ubuntu.
//!
//! Lo que puede moverlo todavía está en el punto 2 de la nota.

use std::collections::BTreeMap;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, BufRead, BufReader, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;

use crate::bench_base::{self, Base, THRESHOLD};
use crate::bench_history::{self, Entry, Record};
use crate::build_ghostty_tools::run_captured;
use crate::program;

const USAGE: &str = "uso: cargo xtask bench --quick [--write-base], o cargo xtask bench --full";

/// El crate, que se llama igual que su binario.
const PACKAGE: &str = "tg-bench";

/// Los argumentos con los que se compila, sin red si no falta nada y sin
/// tocar `Cargo.lock`.
const BUILD_ARGS: [&str; 7] = [
    "build",
    "--locked",
    "--release",
    "--package",
    PACKAGE,
    "--bin",
    PACKAGE,
];

/// Las pasadas de `--full`, las de S3 y las de la nota 0004: con la máquina
/// quieta, dos o tres minutos en total, más de la mitad los de latencia.
const PASSES: usize = 5;

/// Todo el entorno del proceso contado, igual en cualquier máquina. Con este
/// `PATH` se busca también valgrind, que lo hereda.
const FIXED_ENV: [(&str, &str); 2] = [("LC_ALL", "C"), ("PATH", "/usr/local/bin:/usr/bin:/bin")];

/// Contar instrucciones y nada más: ni caché, ni saltos, ni el servidor para
/// depurar, que crea archivos.
const VALGRIND_ARGS: [&str; 4] = [
    "--tool=cachegrind",
    "--cache-sim=no",
    "--branch-sim=no",
    "--vgdb=no",
];

/// Dónde deja cachegrind el detalle de cada benchmark, junto al binario. Se
/// queda ahí para poder mirarlo con `cg_annotate`.
const DETAIL: &str = "cachegrind";

/// Las capacidades de la CPU, con el nombre de `/proc/cpuinfo`, de las que
/// depende la que valgrind presenta en x86-64.
const CPU_FLAGS: [&str; 9] = [
    "pni", "ssse3", "cx16", "rdtscp", "avx", "avx2", "f16c", "rdrand", "rdseed",
];

const INSTALL_VALGRIND: &str = "En Linux, `bench --quick` cuenta instrucciones con cachegrind, \
                                que viene con valgrind. En Debian y Ubuntu se instala con `sudo \
                                apt-get install valgrind`. Se busca en /usr/local/bin, /usr/bin \
                                y /bin";

/// La máquina en la que corre el comando. Un test pone otro sistema y otros
/// programas, y así prueba en Windows lo que se hace en Linux.
struct Machine {
    /// Como `std::env::consts::OS`.
    os: &'static str,
    /// La carpeta de los programas. Vacía, se buscan por su nombre.
    programs: PathBuf,
    cpuinfo: PathBuf,
}

/// Lo que se pide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Request {
    Quick { write_base: bool },
    Full,
}

fn parse(args: &[OsString]) -> Result<Request, String> {
    let args: Vec<_> = args.iter().map(|arg| arg.to_string_lossy()).collect();
    match args.iter().map(AsRef::as_ref).collect::<Vec<_>>()[..] {
        ["--quick"] => Ok(Request::Quick { write_base: false }),
        ["--quick", "--write-base"] => Ok(Request::Quick { write_base: true }),
        ["--full"] => Ok(Request::Full),
        _ => Err(USAGE.to_owned()),
    }
}

/// `cargo` es el programa, sin argumentos, y `root`, la raíz del workspace.
pub fn run(cargo: Command, root: &Path, args: &[OsString]) -> Result<(), String> {
    let machine = Machine {
        os: env::consts::OS,
        programs: PathBuf::new(),
        cpuinfo: PathBuf::from("/proc/cpuinfo"),
    };
    machine.run(cargo, root, args, &mut io::stdout())
}

fn say(out: &mut dyn Write, text: &str) -> Result<(), String> {
    writeln!(out, "{text}").map_err(|error| format!("no se pudo escribir el resultado: {error}"))
}

impl Machine {
    fn run(
        &self,
        mut cargo: Command,
        root: &Path,
        args: &[OsString],
        out: &mut dyn Write,
    ) -> Result<(), String> {
        fix_build(&mut cargo, env::vars_os().map(|(name, _)| name));
        match parse(args)? {
            Request::Full => self.full(cargo, root, out),
            Request::Quick { write_base } if self.os == "linux" => {
                self.count_all(cargo, root, write_base, out)
            }
            Request::Quick { write_base: true } => Err(format!(
                "--write-base solo vale en Linux, que es donde se cuentan instrucciones. Desde \
                 otro sistema, el contenido de {} se copia de lo que escribe este mismo comando \
                 en el CI",
                bench_base::FILE
            )),
            Request::Quick { .. } => self.try_all(cargo, root, out),
        }
    }

    fn program(&self, name: &str) -> Command {
        Command::new(self.programs.join(name))
    }

    /// Un programa con el entorno fijo.
    fn isolated(&self, name: &str) -> Command {
        let mut command = self.program(name);
        command.env_clear().envs(FIXED_ENV);
        command
    }

    /// `--quick` fuera de Linux: que cada benchmark funcione.
    fn try_all(&self, cargo: Command, root: &Path, out: &mut dyn Write) -> Result<(), String> {
        let program = program::build(cargo, root, &BUILD_ARGS)?;
        let listed = list(&program)?;
        let mut failed = Vec::new();
        for Listed { name, .. } in &listed {
            if let Err(error) = try_one(&program, name) {
                failed.push(format!("{name} ({error})"));
            }
        }
        if !failed.is_empty() {
            return Err(format!(
                "fallan {} de {} benchmarks: {}. Lo que dijo cada uno está justo encima",
                failed.len(),
                listed.len(),
                failed.join(", ")
            ));
        }
        say(
            out,
            &format!(
                "bench --quick: funcionan los {}. Aquí no se comprueba que no vayan más lentos: \
                 las instrucciones se cuentan en Linux.",
                listed.len()
            ),
        )
    }

    /// `--quick` en Linux: cuenta las instrucciones de cada benchmark y las
    /// compara con la base, o la escribe.
    fn count_all(
        &self,
        cargo: Command,
        root: &Path,
        write_base: bool,
        out: &mut dyn Write,
    ) -> Result<(), String> {
        // Antes de compilar: sin valgrind no hay nada que hacer.
        let environment = self.environment(root)?;
        let program = program::build(cargo, root, &BUILD_ARGS)?;
        let mut problems = Vec::new();
        let mut counts = Vec::new();
        let mut uncounted = Vec::new();
        for Listed { name, counted } in list(&program)? {
            if !counted {
                if let Err(error) = try_one(&program, &name) {
                    problems.push(format!("{name}: falla ({error})"));
                }
                uncounted.push(name);
                continue;
            }
            let count = self.count(&program, &name, out);
            let count = count.map_err(|error| problems.push(format!("{name}: {error}")));
            counts.push((name, count.ok()));
        }
        let all_counted = problems.is_empty();

        // Aunque la base falte o no se entienda se enseña todo: es con lo que
        // se escribe la nueva.
        let path = root.join(bench_base::FILE);
        let base = match fs::read_to_string(&path) {
            Ok(text) => Base::parse(&text),
            Err(error) if error.kind() == ErrorKind::NotFound => {
                Err(format!("todavía no hay base: falta {}", bench_base::FILE))
            }
            Err(error) => Err(format!("no se pudo leer {}: {error}", bench_base::FILE)),
        };
        let base = base.map_err(|error| problems.push(error)).ok();
        let known = base.clone().unwrap_or_default();
        let rows = bench_base::compare(&known.instructions, &counts);
        let (with, differs) = bench_base::environment(&known.environment, &environment);
        problems.extend(bench_base::problems(&rows));
        let cpu = self.cpu(root).unwrap_or_else(|error| error);
        say(
            out,
            &format!(
                "Instrucciones de la pasada pequeña de cada benchmark, contadas con cachegrind. \
                 Falla si una sube más de un {THRESHOLD} %.\n{}\n\nCon qué se han contado, en {cpu}:\n{with}",
                bench_base::table(&rows)
            ),
        )?;
        if !uncounted.is_empty() {
            say(
                out,
                &format!(
                    "\nEjecutados sin contar, porque `{PACKAGE}` dice que su recuento no es siempre el \
                     mismo: {}.",
                    uncounted.join(", ")
                ),
            )?;
        }
        if let Some(notice) = bench_base::improvements(&rows) {
            say(out, &format!("\n{notice}"))?;
        }
        if differs && base.is_some() {
            say(
                out,
                "\nNo se ha contado con lo mismo que la base: una diferencia puede venir de ahí y \
                 no del código.",
            )?;
        }

        // Con uno sin contar, la base nueva no estaría completa.
        if all_counted {
            let new = Base {
                environment,
                instructions: counts
                    .into_iter()
                    .filter_map(|(name, count)| Some((name, count?)))
                    .collect(),
            };
            if write_base {
                path.parent()
                    .map_or(Ok(()), fs::create_dir_all)
                    .and_then(|()| fs::write(&path, new.render().map_err(io::Error::other)?))
                    .map_err(|error| {
                        format!("no se pudo escribir {}: {error}", bench_base::FILE)
                    })?;
                return say(out, &format!("\nEscrita la base en {}.", bench_base::FILE));
            }
            if base.as_ref() != Some(&new) {
                say(out, &format!("\n{}", proposal(&new)?))?;
            }
        }
        if problems.is_empty() {
            return say(out, "\nbench --quick: todo bien.");
        }
        Err(format!(
            "bench --quick:\n  - {}\nEl detalle de cada benchmark está en la carpeta `{DETAIL}`, \
             junto al binario, y se lee con `cg_annotate`. Cómo se cambia la base está en \
             AGENTS.md, en «Comandos»",
            problems.join("\n  - ")
        ))
    }

    /// Las instrucciones de la pasada pequeña de un benchmark. Si falla, lo que
    /// dijeron él y valgrind va a `out`: en el CI es lo único que dice por qué.
    fn count(&self, program: &Path, name: &str, out: &mut dyn Write) -> Result<u64, String> {
        let (Some(folder), Some(file)) = (program.parent(), program.file_name()) else {
            return Err(format!("no se entiende la ruta {}", program.display()));
        };
        // La ruta se le da contada desde la carpeta: valgrind sustituye los `%`
        // de esta opción, y la carpeta de alguien puede llevar uno.
        let detail = format!("{DETAIL}/{name}.out");
        let path = folder.join(&detail);
        fs::create_dir_all(folder.join(DETAIL))
            .map_err(|error| format!("no se pudo crear la carpeta `{DETAIL}`: {error}"))?;
        // El de antes no puede pasar por el de ahora.
        if let Err(error) = fs::remove_file(&path)
            && error.kind() != ErrorKind::NotFound
        {
            return Err(format!("no se pudo borrar {}: {error}", path.display()));
        }
        let output = self
            .isolated("valgrind")
            .args(VALGRIND_ARGS)
            .arg(format!("--cachegrind-out-file={detail}"))
            .arg(Path::new(".").join(file))
            .args(["--quick", "--json", "--name", name])
            .current_dir(folder)
            .stdin(Stdio::null())
            .output()
            .map_err(|error| format!("no se pudo ejecutar valgrind: {error}"))?;
        if !output.status.success() {
            for text in [&output.stdout, &output.stderr] {
                say(out, String::from_utf8_lossy(text).trim_end())?;
            }
            return Err(format!(
                "falla bajo cachegrind ({}). Lo que dijo está más arriba",
                output.status
            ));
        }
        let detail = fs::read(&path)
            .map_err(|error| format!("no se pudo leer {}: {error}", path.display()))?;
        bench_base::instructions(&String::from_utf8_lossy(&detail))
    }

    /// Lo que se apunta en la base: ver la documentación del módulo.
    fn environment(&self, root: &Path) -> Result<BTreeMap<String, String>, String> {
        let valgrind = run_captured(
            self.isolated("valgrind").arg("--version"),
            "preguntar su versión",
        )
        .map_err(|error| format!("{error}. {INSTALL_VALGRIND}"))?;
        let glibc = run_captured(
            self.isolated("ldd").arg("--version"),
            "preguntar la versión de la glibc",
        )?;
        let flags = self.cpuinfo("flags").unwrap_or_default();
        let flags: Vec<&str> = CPU_FLAGS
            .into_iter()
            .filter(|flag| flags.split_whitespace().any(|has| has == *flag))
            .collect();
        let first_line = |text: &str| text.lines().next().unwrap_or_default().trim().to_owned();
        Ok([
            ("valgrind", first_line(&valgrind)),
            ("glibc", first_line(&glibc)),
            ("rustc", self.rustc(root)?),
            ("cpu", flags.join(" ")),
            ("threads", threads()?.to_string()),
        ]
        .map(|(name, value)| (name.to_owned(), value))
        .into())
    }

    /// El valor del primer campo `field` de `/proc/cpuinfo`.
    fn cpuinfo(&self, field: &str) -> Option<String> {
        let text = fs::read_to_string(&self.cpuinfo).ok()?;
        text.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            (name.trim() == field).then(|| value.trim().to_owned())
        })
    }

    /// El modelo de la CPU.
    fn cpu(&self, root: &Path) -> Result<String, String> {
        const TASK: &str = "preguntar el modelo de la CPU";
        let name = match self.os {
            "windows" => {
                let key = r"HKLM\HARDWARE\DESCRIPTION\System\CentralProcessor\0";
                let mut reg = self.program("reg");
                reg.args(["query", key, "/v", "ProcessorNameString"]);
                let answer = run_captured(reg.current_dir(root), TASK)?;
                answer
                    .split_once("REG_SZ")
                    .map(|(_, name)| name.trim().to_owned())
            }
            "macos" => {
                let mut sysctl = self.program("sysctl");
                sysctl.args(["-n", "machdep.cpu.brand_string"]);
                Some(run_captured(&mut sysctl, TASK)?.trim().to_owned())
            }
            _ => self.cpuinfo("model name"),
        };
        name.filter(|name| !name.is_empty())
            .ok_or_else(|| "una CPU que el sistema no sabe nombrar".to_owned())
    }

    /// La versión de Rust con la que compila cargo en `root`.
    fn rustc(&self, root: &Path) -> Result<String, String> {
        let mut rustc = self.program("rustc");
        rustc.arg("--version").current_dir(root);
        run_captured(&mut rustc, "preguntar su versión").map(|text| text.trim().to_owned())
    }

    fn git(&self, root: &Path, args: &[&str]) -> Result<String, String> {
        let mut git = self.program("git");
        git.args(args).current_dir(root);
        run_captured(&mut git, "leer el commit").map(|text| text.trim().to_owned())
    }

    /// `--full`: mide y añade una línea a la historia.
    fn full(&self, cargo: Command, root: &Path, out: &mut dyn Write) -> Result<(), String> {
        // Lo que puede fallar sin medir, antes de medir.
        let path = root.join(bench_history::FILE);
        let history = bench_history::read(&path)?;
        // Un archivo sin seguir también cuenta: puede ser código. El de la
        // historia no, que cambia con cada ejecución de este comando.
        let changes = self.git(
            root,
            &[
                "status",
                "--porcelain",
                "--untracked-files=normal",
                "--",
                ".",
                &format!(":(exclude){}", bench_history::FILE),
            ],
        )?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|error| format!("el reloj del sistema está antes de 1970: {error}"))?;
        let mut entry = Entry {
            date: bench_history::date(now.as_secs()),
            commit: self.git(root, &["rev-parse", "HEAD"])?,
            clean: changes.is_empty(),
            os: self.os.to_owned(),
            arch: env::consts::ARCH.to_owned(),
            cpu: self.cpu(root)?,
            threads: threads()?,
            rustc: self.rustc(root)?,
            benches: BTreeMap::new(),
        };
        let program = program::build(cargo, root, &BUILD_ARGS)?;
        say(
            out,
            &format!(
                "Midiendo en {}, con {PASSES} pasadas de cada benchmark. Tarda dos o tres \
                 minutos; con la máquina ocupada las cifras no valen.",
                entry.cpu
            ),
        )?;
        let records = measure(&program, out)?;
        entry.benches = bench_history::measured(&records)?;

        let before = bench_history::previous(&history, &entry);
        let (caps, warnings) = bench_history::budget(&records, &entry.benches);
        say(
            out,
            &format!(
                "\n{}\n\nTopes del presupuesto (docs/plan.md):\n{caps}\n{}",
                bench_history::comparison(&records, &entry.benches, before),
                bench_history::NOT_MEASURED
            ),
        )?;
        bench_history::append(&path, &entry)?;
        say(
            out,
            &format!("\nAñadida una línea a {}.", bench_history::FILE),
        )?;
        if !entry.clean {
            say(
                out,
                "AVISO: hay cambios sin guardar en git, y la línea lo dice (`clean`: false).",
            )?;
        }
        for warning in &warnings {
            say(out, &format!("AVISO: {warning}."))?;
        }
        if !warnings.is_empty() {
            say(
                out,
                "Repítelo con la máquina quieta. Si sigue igual, una nota de decisión tiene que \
                 decir qué se hace antes de poner la etiqueta (docs/plan-hito-1.md, criterio 14).",
            )?;
        }
        Ok(())
    }
}

/// Quita del entorno de `cargo`, que tiene las variables `names`, las que
/// cambian cómo compila.
fn fix_build(cargo: &mut Command, names: impl Iterator<Item = OsString>) {
    for name in names.filter(|name| changes_the_build(name)) {
        cargo.env_remove(name);
    }
}

/// `true` si la variable de entorno cambia cómo compila cargo, y con ello lo que
/// se cuenta o se mide, sin que lo diga el repositorio.
fn changes_the_build(name: &OsStr) -> bool {
    let name = name.to_string_lossy().to_ascii_uppercase();
    name.contains("RUSTFLAGS") || name.starts_with("CARGO_PROFILE_")
}

fn threads() -> Result<usize, String> {
    std::thread::available_parallelism()
        .map(usize::from)
        .map_err(|error| format!("no se sabe cuántos hilos hay: {error}"))
}

/// Lo que se usa de cada línea de la lista.
#[derive(Deserialize)]
struct Listed {
    name: String,
    /// Si las instrucciones de su pasada pequeña son siempre las mismas. Cuáles
    /// no, lo dice solo `tg-bench`.
    counted: bool,
}

/// Los benchmarks, en su orden.
fn list(program: &Path) -> Result<Vec<Listed>, String> {
    let mut command = Command::new(program);
    let text = run_captured(command.args(["--list", "--json"]), "pedir la lista")?;
    let listed: Vec<Listed> = text
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()
        .map_err(|error| format!("no se entiende la lista de `{PACKAGE}`: {error}"))?;
    if listed.is_empty() {
        return Err(format!("`{PACKAGE}` no tiene ningún benchmark"));
    }
    Ok(listed)
}

/// Ejecuta la pasada pequeña de un benchmark, con su salida a la vista.
fn try_one(program: &Path, name: &str) -> Result<(), String> {
    let status = Command::new(program)
        .args(["--quick", "--name", name])
        .status()
        .map_err(|error| format!("no se pudo ejecutar: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(status.to_string())
    }
}

/// Mide todos, enseñando cada uno en cuanto acaba.
fn measure(program: &Path, out: &mut dyn Write) -> Result<Vec<Record>, String> {
    let mut process = Command::new(program)
        .args(["--json", "--passes", &PASSES.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|error| format!("no se pudo ejecutar {}: {error}", program.display()))?;
    let mut records: Vec<Record> = Vec::new();
    let mut read = || -> Result<(), String> {
        let Some(stdout) = process.stdout.take() else {
            return Ok(());
        };
        for line in BufReader::new(stdout).lines() {
            let line = line.map_err(|error| format!("no se pudo leer de `{PACKAGE}`: {error}"))?;
            let record: Record = serde_json::from_str(&line)
                .map_err(|error| format!("no se entiende lo que dice `{PACKAGE}`: {error}"))?;
            say(out, &record.progress())?;
            records.push(record);
        }
        Ok(())
    };
    let read = read();
    if read.is_err() {
        // Nadie va a leer lo que falta.
        let _ = process.kill();
    }
    let status = process
        .wait()
        .map_err(|error| format!("no se pudo esperar a `{PACKAGE}`: {error}"))?;
    read?;
    // Si uno falla, `measured` dice cuál y por qué; esto es lo que no dice nadie.
    if !status.success() && records.iter().all(|record| record.error.is_none()) {
        return Err(format!("`{PACKAGE}` falló ({status})"));
    }
    Ok(records)
}

/// El archivo de la base con lo que se acaba de contar, entre dos marcas, para
/// copiarlo del registro del CI.
fn proposal(new: &Base) -> Result<String, String> {
    let file = bench_base::FILE;
    Ok(format!(
        "Con lo contado ahora, {file} sería lo que hay entre las dos marcas. Solo hace falta \
         cambiarlo si algo de arriba falla o ha bajado.\n\
         ----- empieza {file} -----\n{}----- acaba {file} -----",
        new.render()?
    ))
}

#[cfg(test)]
mod tests {
    use std::env::consts::EXE_SUFFIX;

    use super::*;
    use crate::metadata;
    use crate::testing::{TempFolder, cargo};

    /// Todos los programas de mentira en uno: es el del nombre con el que se
    /// lanza. Contesta lo que dice `guion.txt`, que está a su lado: en la
    /// primera entrada (`@<código> <programa> <argumentos>`) con la que empieza
    /// la orden, las líneas que la siguen. Apunta en `ordenes.txt` cada orden,
    /// la carpeta y, si son pocas, las variables de entorno; y en
    /// `<programa>.entorno`, los nombres de todas las de su última orden.
    ///
    /// Con `--cachegrind-out-file` hace de valgrind: dice algo por la salida de
    /// errores, ejecuta el programa que le dan y escribe lo que diga la entrada
    /// `cachegrind <benchmark>`.
    const FAKE: &str = r##"
use std::{env, fs, io::Write, process::{Command, exit}};

fn answer(script: &str, call: &str) -> (i32, String) {
    let mut lines = script.lines();
    while let Some(line) = lines.next() {
        let Some((code, start)) = line.strip_prefix('@').and_then(|line| line.split_once(' ')) else {
            continue;
        };
        if call.starts_with(start) {
            let text = lines.take_while(|line| !line.starts_with('@'));
            return (code.parse().unwrap(), text.map(|line| format!("{line}\n")).collect());
        }
    }
    (99, format!("sin guion: {call}\n"))
}

fn main() {
    let exe = env::current_exe().unwrap();
    let folder = exe.parent().unwrap();
    let args: Vec<String> = env::args().skip(1).collect();
    let call = format!("{} {}", exe.file_stem().unwrap().to_str().unwrap(), args.join(" "));
    let names: Vec<String> = env::vars_os().map(|(name, _)| name.into_string().unwrap()).collect();
    fs::write(exe.with_extension("entorno"), names.join("\n")).unwrap();
    let mut vars: Vec<_> = env::vars_os().map(|(name, value)| format!("{name:?}={value:?}")).collect();
    vars.sort();
    let vars = if vars.len() < 6 { vars.join(" ") } else { "muchas".to_owned() };
    let here = env::current_dir().unwrap();
    let here = here.file_name().unwrap().to_str().unwrap();
    let mut log = fs::File::options().create(true).append(true).open(folder.join("ordenes.txt")).unwrap();
    log.write_all(format!("{call} | {here} | {vars}\n").as_bytes()).unwrap();

    let script = fs::read_to_string(folder.join("guion.txt")).unwrap();
    if let Some(out) = args.iter().find_map(|arg| arg.strip_prefix("--cachegrind-out-file=")) {
        eprintln!("==1== dicho por valgrind");
        let client = args.iter().position(|arg| !arg.starts_with("--")).unwrap();
        let status = Command::new(&args[client]).args(&args[client + 1..]).status().unwrap();
        let (code, text) = answer(&script, &format!("cachegrind {}", args.last().unwrap()));
        if code == 0 {
            fs::write(out, text).unwrap();
        }
        exit(status.code().unwrap());
    }
    let (code, text) = answer(&script, &call);
    print!("{text}");
    exit(code);
}
"##;

    /// Los nombres de los benchmarks de mentira.
    const NAMES: [&str; 2] = ["feed-mixed", "memory-10k-ascii"];

    /// Un repositorio de mentira, con sus programas en `programas/`.
    ///
    /// Los tests que lo usan tardan menos de un segundo, y de 1 a 4 con la máquina
    /// ocupada: se van en compilar esos programas y en lanzar un proceso por
    /// orden, que es lo que prueban.
    struct Project {
        folder: TempFolder,
        machine: Machine,
    }

    impl Project {
        fn new(label: &str, os: &'static str) -> Self {
            let folder = TempFolder::new(label);
            let programs = folder.path().join("programas");
            fs::create_dir(&programs).unwrap();
            let source = programs.join("mentira.rs");
            fs::write(&source, FAKE).unwrap();
            let fake = programs.join(format!("mentira{EXE_SUFFIX}"));
            let built = Command::new("rustc")
                .args(["--edition", "2024", "-o"])
                .args([&fake, &source])
                .current_dir(crate::workspace_root())
                .status()
                .unwrap();
            assert!(built.success());
            for name in [
                "cargo", "tg-bench", "valgrind", "ldd", "rustc", "git", "reg", "sysctl",
            ] {
                // Enlazado y no copiado: en Unix no se puede ejecutar un archivo
                // que otro hilo de los tests tenga abierto para escribir.
                fs::hard_link(&fake, programs.join(format!("{name}{EXE_SUFFIX}"))).unwrap();
            }
            let cpuinfo = folder.path().join("cpuinfo");
            fs::write(
                &cpuinfo,
                "processor\t: 0\nmodel name\t: CPU de Linux\nflags\t\t: fpu avx2 sse2 rdtscp avx pni\n",
            )
            .unwrap();
            let machine = Machine {
                os,
                programs,
                cpuinfo,
            };
            let project = Self { folder, machine };
            project.script(&project.default_script());
            project
        }

        fn script(&self, text: &str) {
            fs::write(self.machine.programs.join("guion.txt"), text).unwrap();
        }

        /// Todo va bien, y hay dos benchmarks.
        fn default_script(&self) -> String {
            let program = self.machine.programs.join(format!("tg-bench{EXE_SUFFIX}"));
            let artifact =
                serde_json::json!({"reason": "compiler-artifact", "executable": program});
            let [first, second] = NAMES;
            format!(
                r#"@0 cargo build --locked --release --package tg-bench --bin tg-bench --message-format json-render-diagnostics
{{"reason":"compiler-artifact","executable":null}}
{artifact}
@0 tg-bench --list --json
{{"name":"{first}","what":"uno","unit":"MB/s","better":"higher","counted":true}}
{{"name":"{second}","what":"otro","unit":"MiB","better":"lower","counted":true}}
@0 tg-bench --quick --json --name {first}
@0 tg-bench --quick --json --name {second}
@0 tg-bench --quick --name {first}
@0 tg-bench --quick --name {second}
@0 tg-bench --json --passes 5
{{"name":"{first}","mode":"measure","unit":"MB/s","better":"higher","measure":{{"median":200.0,"best":210.0,"passes":[200.0,210.0]}}}}
{{"name":"{second}","mode":"measure","unit":"MiB","better":"lower","measure":{{"median":11.0,"best":10.5,"passes":[11.0,10.5]}}}}
@0 cachegrind {first}
cmd: ./tg-bench
events: Ir
fn=main
1 1000
summary: 1000
@0 cachegrind {second}
events: Ir
summary: 2000
@0 valgrind --version
valgrind-3.22.0
@0 ldd --version
ldd (Ubuntu GLIBC 2.39-0ubuntu8.6) 2.39
Copyright
@0 rustc --version
rustc 1.100.1 (de mentira)
@0 git rev-parse HEAD
0123456789abcdef0123456789abcdef01234567
@0 git status --porcelain
@0 reg query

HKEY_LOCAL_MACHINE\HARDWARE
    ProcessorNameString    REG_SZ    CPU de Windows

@0 sysctl -n machdep.cpu.brand_string
CPU de macOS
"#
            )
        }

        /// Cambia `from`, que tiene que estar, por `to` en el guion de serie.
        fn script_with(&self, from: &str, to: &str) {
            let script = self.default_script();
            assert!(script.contains(from), "{from}");
            self.script(&script.replace(from, to));
        }

        /// Ejecuta `cargo xtask bench <args>`: lo que salió y cómo acabó.
        fn run(&self, args: &[&str]) -> (String, Result<(), String>) {
            let args: Vec<OsString> = args.iter().map(OsString::from).collect();
            let mut out = Vec::new();
            let cargo = self.machine.program("cargo");
            let result = self.machine.run(cargo, self.folder.path(), &args, &mut out);
            (String::from_utf8(out).unwrap(), result)
        }

        /// Las órdenes lanzadas desde la última vez que se preguntó.
        fn calls(&self) -> Vec<String> {
            let log = self.machine.programs.join("ordenes.txt");
            let text = fs::read_to_string(&log).unwrap_or_default();
            let _ = fs::remove_file(log);
            text.lines().map(str::to_owned).collect()
        }

        fn path(&self, file: &str) -> PathBuf {
            self.folder.path().join(file)
        }
    }

    /// Lo que hay entre las dos marcas de la salida.
    fn proposed(output: &str) -> &str {
        let (_, rest) = output
            .split_once("----- empieza bench/base-quick.json -----\n")
            .unwrap();
        rest.split_once("----- acaba bench/base-quick.json -----")
            .unwrap()
            .0
    }

    #[test]
    fn en_linux_sin_base_falla_ensenando_el_archivo_y_con_el_pasa() {
        let project = Project::new("bench-linux", "linux");
        let (output, result) = project.run(&["--quick"]);
        let error = result.unwrap_err();
        assert!(
            error.starts_with(
                "bench --quick:\n  - todavía no hay base: falta bench/base-quick.json\n  - no están en la base: feed-mixed, memory-10k-ascii\nEl detalle"
            ),
            "{error}"
        );
        assert_eq!(output.matches("SIN BASE").count(), 2, "{output}");
        assert!(output.contains("Con qué se han contado, en CPU de Linux:"));
        // Falla solo por la base: no dice que se haya contado con otra cosa.
        assert!(
            !output.contains("No se ha contado con lo mismo"),
            "{output}"
        );
        assert!(!project.path("bench").exists());

        // Cada benchmark, en su proceso, desde la carpeta del binario y sin más
        // entorno que el fijo.
        let folder = "programas";
        let env = r#""LC_ALL"="C" "PATH"="/usr/local/bin:/usr/bin:/bin""#;
        let calls = project.calls();
        let counted: Vec<&String> = calls
            .iter()
            .filter(|call| call.contains("--quick") || call.contains("--version"))
            .collect();
        let root = folder_name(project.folder.path());
        let mut expected = vec![
            format!("valgrind --version | {} | {env}", here()),
            format!("ldd --version | {} | {env}", here()),
            format!("rustc --version | {root} | muchas"),
        ];
        for name in NAMES {
            expected.push(format!(
                "valgrind --tool=cachegrind --cache-sim=no --branch-sim=no --vgdb=no \
                 --cachegrind-out-file=cachegrind/{name}.out {} --quick --json --name {name} \
                 | {folder} | {env}",
                Path::new(".")
                    .join(format!("tg-bench{EXE_SUFFIX}"))
                    .display()
            ));
            expected.push(format!(
                "tg-bench --quick --json --name {name} | {folder} | {env}"
            ));
        }
        assert!(
            counted.iter().copied().eq(&expected),
            "{counted:#?}\n{expected:#?}"
        );

        // Lo que enseña es el archivo exacto: copiado tal cual, pasa, y ya no
        // hay nada que proponer.
        let file = proposed(&output);
        let threads = threads().unwrap();
        assert_eq!(
            file,
            format!(
                r#"{{
  "environment": {{
    "cpu": "pni rdtscp avx avx2",
    "glibc": "ldd (Ubuntu GLIBC 2.39-0ubuntu8.6) 2.39",
    "rustc": "rustc 1.100.1 (de mentira)",
    "threads": "{threads}",
    "valgrind": "valgrind-3.22.0"
  }},
  "instructions": {{
    "feed-mixed": 1000,
    "memory-10k-ascii": 2000
  }}
}}
"#
            )
        );
        let path = project.path("bench/base-quick.json");
        fs::create_dir(project.path("bench")).unwrap();
        fs::write(&path, file).unwrap();
        let (output, result) = project.run(&["--quick"]);
        assert_eq!(result, Ok(()));
        assert!(output.contains("+0.000 %"), "{output}");
        assert!(output.ends_with("bench --quick: todo bien.\n"), "{output}");
        assert!(!output.contains("empieza"), "{output}");
    }

    #[test]
    fn en_linux_falla_si_uno_sube_de_mas_o_ya_no_existe_y_una_bajada_solo_se_avisa() {
        let project = Project::new("bench-linux-base", "linux");
        let path = project.path("bench/base-quick.json");
        let (output, result) = project.run(&["--quick", "--write-base"]);
        assert_eq!(result, Ok(()));
        assert!(output.ends_with("Escrita la base en bench/base-quick.json.\n"));
        let text = fs::read_to_string(&path).unwrap();
        let file = text.as_str();
        assert_eq!(Base::parse(file).unwrap().instructions.len(), 2);

        // Uno justo en el margen y otro que baja mucho: pasa, avisa de la bajada
        // y enseña el archivo, porque ha cambiado.
        project.script(
            &project
                .default_script()
                .replace("summary: 1000\n", "summary: 1020\n")
                .replace("summary: 2000\n", "summary: 999\n"),
        );
        let (output, result) = project.run(&["--quick"]);
        assert_eq!(result, Ok(()));
        assert!(output.contains("Bajan más de un 2 %: memory-10k-ascii (-50.050 %)"));
        assert!(proposed(&output).contains("\"feed-mixed\": 1020"));
        assert!(!output.contains("No se ha contado con lo mismo"));

        // Una instrucción más no pasa, y uno que ya no existe tampoco. Si además
        // la glibc es otra, lo dice.
        let gone = "{\"name\":\"memory-10k-ascii\",\"what\":\"otro\",\"unit\":\"MiB\",\"better\":\"lower\",\"counted\":true}\n";
        project.script(
            &project
                .default_script()
                .replace("summary: 1000\n", "summary: 1021\n")
                .replace("ubuntu8.6", "ubuntu8.7")
                .replace(gone, ""),
        );
        let (output, result) = project.run(&["--quick"]);
        let error = result.unwrap_err();
        for part in [
            "suben más de un 2 %: feed-mixed (+2.100 %)\n",
            "ya no existen: memory-10k-ascii\n",
        ] {
            assert!(error.contains(part), "{part}\n{error}");
        }
        assert!(output.contains("No se ha contado con lo mismo que la base"));
        assert!(proposed(&output).contains("ubuntu8.7"));
        assert!(!proposed(&output).contains("memory-10k-ascii"));
        // Fallar no cambia la base.
        assert_eq!(fs::read_to_string(&path).unwrap(), file);

        // Una base que no se entiende falla, y enseña con qué cambiarla.
        fs::write(&path, "{}").unwrap();
        project.script(&project.default_script());
        let (output, result) = project.run(&["--quick"]);
        assert!(result.unwrap_err().contains("no se entiende"));
        assert_eq!(proposed(&output), file);
    }

    #[test]
    fn en_linux_con_uno_sin_contar_ni_propone_ni_escribe_la_base() {
        let project = Project::new("bench-write-base", "linux");
        let fails = "@0 tg-bench --quick --json --name feed-mixed\n";
        project.script_with(fails, &(fails.replace("@0", "@1") + "dicho por tg-bench\n"));
        let (output, result) = project.run(&["--quick"]);
        let error = result.unwrap_err();
        assert!(
            error.contains("- feed-mixed: falla bajo cachegrind ("),
            "{error}"
        );
        // Lo que dijeron valgrind y el benchmark está en la salida, y solo de ese.
        for said in ["==1== dicho por valgrind\n", "dicho por tg-bench\n"] {
            assert_eq!(output.matches(said).count(), 1, "{said}\n{output}");
        }
        // El que va detrás se cuenta igual, y no se propone una base a medias.
        assert!(output.contains("  FALLA\n") && output.contains("2000"));
        assert!(!output.contains("empieza"), "{output}");

        // Si cachegrind no deja su archivo, no vale el de la vez anterior.
        let detail = "@0 cachegrind memory-10k-ascii\n";
        project.script_with(detail, &detail.replace("@0", "@1"));
        let (output, result) = project.run(&["--quick", "--write-base"]);
        let error = result.unwrap_err();
        assert!(
            error.contains("- memory-10k-ascii: no se pudo leer "),
            "{error}"
        );
        assert!(!output.contains("empieza"), "{output}");
        assert!(!project.path("bench").exists());
    }

    /// Los que llevan hilos: con valgrind darían otro recuento cada vez.
    #[test]
    fn en_linux_los_que_no_se_cuentan_se_ejecutan_sin_valgrind_y_no_piden_base() {
        let project = Project::new("bench-sin-contar", "linux");
        let listed = "@0 tg-bench --list --json\n";
        let runs = "@0 tg-bench --quick --name latency-echo\n";
        let with = |counted: &str| {
            let new =
                format!("{runs}{listed}{{\"name\":\"latency-echo\",\"unit\":\"us\"{counted}}}\n");
            project.default_script().replace(listed, &new)
        };
        let script = with(",\"counted\":false");
        project.script(&script);
        let (output, result) = project.run(&["--quick", "--write-base"]);
        assert_eq!(result, Ok(()));
        assert!(output.contains("no es siempre el mismo: latency-echo.\n"));
        let path = project.path("bench/base-quick.json");
        let base = Base::parse(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(base.instructions.len(), 2);
        let calls = project.calls();
        let run: Vec<&String> = calls
            .iter()
            .filter(|call| call.contains("latency-echo"))
            .collect();
        assert_eq!(run.len(), 1);
        assert!(run[0].starts_with("tg-bench --quick --name latency-echo | "));
        // Con esa base pasa: no lo echa en falta.
        let (output, result) = project.run(&["--quick"]);
        assert_eq!(result, Ok(()));
        assert!(!output.contains("empieza"), "{output}");

        // Si falla, falla todo, aunque los que se cuentan estén bien.
        project.script(&script.replace(runs, &runs.replace("@0", "@1")));
        let error = project.run(&["--quick"]).1.unwrap_err();
        assert!(error.contains("\n  - latency-echo: falla ("), "{error}");

        // Quien no lo diga no se cuenta ni se deja de contar sin querer.
        project.script(&with(""));
        let error = project.run(&["--quick"]).1.unwrap_err();
        assert!(error.starts_with("no se entiende la lista de `tg-bench`: "));
    }

    #[test]
    fn en_linux_sin_valgrind_dice_como_se_instala_y_no_compila() {
        let project = Project::new("bench-sin-valgrind", "linux");
        let valgrind = format!("valgrind{EXE_SUFFIX}");
        fs::remove_file(project.machine.programs.join(valgrind)).unwrap();
        let error = project.run(&["--quick"]).1.unwrap_err();
        assert!(error.contains("sudo apt-get install valgrind"), "{error}");
        assert_eq!(project.calls(), Vec::<String>::new());
    }

    #[test]
    fn fuera_de_linux_ejecuta_cada_uno_en_su_proceso_y_falla_si_alguno_falla() {
        let project = Project::new("bench-windows", "windows");
        let (output, result) = project.run(&["--quick"]);
        assert_eq!(result, Ok(()));
        assert!(output.starts_with("bench --quick: funcionan los 2."));
        let calls = project.calls();
        let run: Vec<&str> = calls
            .iter()
            .filter_map(|call| call.split_once(" | ").map(|(call, _)| call))
            .skip(1)
            .collect();
        let expected = [
            "tg-bench --list --json",
            "tg-bench --quick --name feed-mixed",
            "tg-bench --quick --name memory-10k-ascii",
        ];
        assert_eq!(run, expected);

        // Falla el primero, y el segundo se ejecuta igual.
        let fails = "@0 tg-bench --quick --name feed-mixed\n";
        project.script_with(fails, &fails.replace("@0", "@1"));
        let error = project.run(&["--quick"]).1.unwrap_err();
        assert!(
            error.starts_with("fallan 1 de 2 benchmarks: feed-mixed ("),
            "{error}"
        );
        assert_eq!(project.calls().len(), 4);

        // Que no se pueda ejecutar también es que falla.
        let error = try_one(Path::new("no-existe-este-programa"), "feed-mixed").unwrap_err();
        assert!(error.starts_with("no se pudo ejecutar: "), "{error}");

        // Sin ningún benchmark no se ha probado nada.
        project.script_with(
            "@0 tg-bench --list --json\n",
            "@0 tg-bench --list --json\n@0 -\n",
        );
        let error = project.run(&["--quick"]).1.unwrap_err();
        assert_eq!(error, "`tg-bench` no tiene ningún benchmark");
        project.calls();

        // La base solo se escribe donde se cuenta.
        let error = project.run(&["--quick", "--write-base"]).1.unwrap_err();
        assert!(error.starts_with("--write-base solo vale en Linux"));
        assert_eq!(project.calls(), Vec::<String>::new());
    }

    #[test]
    fn full_anade_una_linea_y_la_compara_con_la_anterior() {
        let project = Project::new("bench-full", "windows");
        let path = project.path("bench/history.jsonl");
        let (output, result) = project.run(&["--full"]);
        assert_eq!(result, Ok(()));
        for part in [
            "Midiendo en CPU de Windows, con 5 pasadas",
            "  feed-mixed                    200.00 MB/s  mejor 210.00\n",
            "no hay ninguna línea de este sistema y esta CPU",
            "bien  feed-mixed: 200.00 MB/s",
            "ningún benchmark «memory-10k-mixed» mide en MiB",
            "Sin medir, porque se hace en la app, y todavía no está",
            "Añadida una línea a bench/history.jsonl.",
        ] {
            assert!(output.contains(part), "{part}\n{output}");
        }
        assert!(!output.contains("cambios sin guardar"), "{output}");
        let status = "git status --porcelain --untracked-files=normal -- . \
                      :(exclude)bench/history.jsonl | ";
        let calls = project.calls();
        assert!(calls.iter().any(|call| call.starts_with(status)));
        // Lo que se le pregunta a git es de este repositorio, no del de la
        // carpeta desde la que se lanza el comando.
        let root = format!(" | {} | ", folder_name(project.folder.path()));
        let git: Vec<_> = calls
            .iter()
            .filter(|call| call.starts_with("git "))
            .collect();
        assert_eq!(git.len(), 2);
        assert!(git.iter().all(|call| call.contains(&root)), "{git:#?}");

        // Con cambios sin guardar, y más lento: lo dice, y la línea se añade.
        project.script(
            &project
                .default_script()
                .replace(
                    "@0 git status --porcelain\n",
                    "@0 git status --porcelain\n M x\n",
                )
                .replace("\"median\":200.0", "\"median\":100.0"),
        );
        let (output, result) = project.run(&["--full"]);
        assert_eq!(result, Ok(()));
        for part in [
            "200.00    100.00    -50.0 % peor",
            "AVISO: hay cambios sin guardar en git",
            "AVISO: feed-mixed: 100.00 MB/s",
            "Repítelo con la máquina quieta",
        ] {
            assert!(output.contains(part), "{part}\n{output}");
        }

        let history = bench_history::read(&path).unwrap();
        let clean: Vec<bool> = history.iter().map(|entry| entry.clean).collect();
        assert_eq!(clean, [true, false]);
        let entry = &history[0];
        assert_eq!(entry.commit, "0123456789abcdef0123456789abcdef01234567");
        assert_eq!((&*entry.os, &*entry.cpu), ("windows", "CPU de Windows"));
        assert_eq!(entry.rustc, "rustc 1.100.1 (de mentira)");
        assert_eq!(entry.threads, threads().unwrap());
        assert_eq!(entry.benches.len(), 2);
        // Ninguna ruta: ni la del repositorio ni la de los programas.
        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.replace("MB/s", "").contains(['\\', '/']), "{text}");
    }

    #[test]
    fn full_no_escribe_nada_si_algo_falla() {
        let project = Project::new("bench-full-falla", "windows");
        let path = project.path("bench/history.jsonl");
        // Falla uno, acaba mal sin decirlo, no se entiende o no hay commit.
        for (from, to, expected) in [
            (
                r#""measure":{"median":11.0,"best":10.5,"passes":[11.0,10.5]}"#,
                r#""error":"no va""#,
                "memory-10k-ascii: no va",
            ),
            (
                "@0 tg-bench --json --passes 5",
                "@1 tg-bench --json --passes 5",
                "`tg-bench` falló (",
            ),
            (
                "{\"name\":\"feed-mixed\",\"mode\"",
                "nada",
                "no se entiende lo que dice",
            ),
            (
                "@0 git rev-parse",
                "@128 git rev-parse",
                "falló al leer el commit",
            ),
        ] {
            project.script_with(from, to);
            let error = project.run(&["--full"]).1.unwrap_err();
            assert!(error.contains(expected), "{error}");
            assert!(!project.path("bench").exists(), "{expected}");
        }

        // Una historia que no se entiende se dice antes de medir.
        fs::create_dir(project.path("bench")).unwrap();
        fs::write(&path, "nada\n").unwrap();
        project.calls();
        let error = project.run(&["--full"]).1.unwrap_err();
        assert!(error.contains("línea 1: no se entiende"), "{error}");
        assert_eq!(project.calls(), Vec::<String>::new());
        assert_eq!(fs::read_to_string(&path).unwrap(), "nada\n");
    }

    #[test]
    fn full_pregunta_la_cpu_como_la_da_cada_sistema() {
        let mut project = Project::new("bench-full-cpu", "linux");
        let path = project.path("bench/history.jsonl");
        for (os, cpu) in [("linux", "CPU de Linux"), ("macos", "CPU de macOS")] {
            project.machine.os = os;
            assert_eq!(project.run(&["--full"]).1, Ok(()));
            let history = bench_history::read(&path).unwrap();
            assert_eq!(history.last().map(|entry| &*entry.cpu), Some(cpu));
        }
    }

    fn folder_name(path: &Path) -> String {
        path.file_name().unwrap().to_string_lossy().into_owned()
    }

    /// La carpeta desde la que corren los tests.
    fn here() -> String {
        folder_name(&env::current_dir().unwrap())
    }

    #[test]
    fn lo_que_no_se_entiende_se_rechaza_y_lo_demas_llega_desde_xtask() {
        for args in [
            &[][..],
            &["--write-base"],
            &["--quick", "--full"],
            &["--full", "--write-base"],
            &["--quick", "--write-base", "--quick"],
            &["quick"],
        ] {
            let run = |cargo| {
                let args: Vec<OsString> =
                    ["bench"].iter().chain(args).map(OsString::from).collect();
                crate::run_in(&args, cargo, &crate::workspace_root(), None)
            };
            let failure = run(Command::new("no-existe-este-cargo")).unwrap_err();
            assert_eq!((failure.code, &*failure.message), (1, USAGE), "{args:?}");
        }
        let args = ["bench", "--quick"].map(OsString::from);
        let cargo = Command::new("no-existe-este-cargo");
        let failure = crate::run_in(&args, cargo, &crate::workspace_root(), None).unwrap_err();
        // En un Linux sin valgrind, lo primero que falta es él.
        let missing = ["`cargo build --locked --release ", "sudo apt-get install"];
        assert!(
            missing.iter().any(|text| failure.message.contains(text)),
            "{failure:?}"
        );
    }

    #[test]
    fn se_quitan_las_variables_que_cambian_como_se_compila() {
        for name in [
            "RUSTFLAGS",
            "CARGO_ENCODED_RUSTFLAGS",
            "CARGO_BUILD_RUSTFLAGS",
            "CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS",
            "CARGO_PROFILE_RELEASE_OPT_LEVEL",
            "cargo_profile_release_lto",
        ] {
            assert!(changes_the_build(OsStr::new(name)), "{name}");
        }
        for name in ["PATH", "CARGO_TARGET_DIR", "CARGO_HOME", "RUSTUP_TOOLCHAIN"] {
            assert!(!changes_the_build(OsStr::new(name)), "{name}");
        }
    }

    /// Esas variables son las de quien lanza `bench`, y las de este proceso no se
    /// pueden cambiar sin código inseguro. Por eso el test se lanza a sí mismo con
    /// ellas puestas, y es el segundo proceso el que mira qué le llega a cargo.
    #[test]
    fn a_cargo_no_le_llegan_las_variables_que_cambian_como_compila() {
        const NAME: &str =
            "bench::tests::a_cargo_no_le_llegan_las_variables_que_cambian_como_compila";
        const ARRIVES: &str = "TERMIGOD_XTASK_BENCH_LLEGA";
        const REMOVED: [&str; 2] = ["RUSTFLAGS", "CARGO_PROFILE_RELEASE_LTO"];
        if env::var_os(ARRIVES).is_none() {
            let output = Command::new(env::current_exe().unwrap())
                .args(["--exact", NAME])
                .env(ARRIVES, "1")
                .envs(REMOVED.map(|name| (name, "off")))
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&output.stdout);
            // Con otro nombre no ejecutaría ninguno, y también acabaría bien.
            assert!(output.status.success(), "{text}");
            assert!(text.contains("1 passed"), "{text}");
            return;
        }
        let mut project = Project::new("bench-entorno", "linux");
        for (os, mode) in [
            ("linux", "--quick"),
            ("windows", "--quick"),
            ("windows", "--full"),
        ] {
            project.machine.os = os;
            // Lo que diga el comando no importa: en Linux falla, sin base.
            let _ = project.run(&[mode]);
            let file = project.machine.programs.join("cargo.entorno");
            let names = fs::read_to_string(&file).unwrap();
            fs::remove_file(file).unwrap();
            let arrives = |name| names.lines().any(|line| line == name);
            assert!(arrives(ARRIVES), "{os} {mode}: {names}");
            assert!(!REMOVED.into_iter().any(arrives), "{os} {mode}: {names}");
        }
    }

    /// Los tests de arriba usan un `tg-bench` de mentira: aquí se mira que el
    /// de verdad tiene ese binario.
    #[test]
    fn tg_bench_tiene_el_binario() {
        let manifest = crate::workspace_root().join("Cargo.toml");
        let metadata = metadata::load(&cargo(), &manifest).unwrap();
        let members = metadata.members().unwrap();
        let package = members.iter().find(|package| package.name == PACKAGE);
        assert!(
            package.is_some_and(|package| {
                package
                    .targets
                    .iter()
                    .any(|target| target.name == PACKAGE && target.kind == ["bin"])
            }),
            "{package:?}"
        );
    }
}
