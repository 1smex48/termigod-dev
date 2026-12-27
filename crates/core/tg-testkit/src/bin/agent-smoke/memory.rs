//! `--memory`: cuánta memoria gastan tres sesiones del mismo agente a la vez.
//!
//! De los procesos solo se mira quién lanzó a cada uno, cuándo empezó y cuánto ocupa. Ni
//! se dice cómo se llaman: entre lo que lanza un agente hay cosas del usuario, como sus
//! servidores MCP.

use std::collections::HashMap;
use std::io::{self, Write};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use crate::asked::Asked;
use crate::journal::Journal;
use crate::native::new_host;
use crate::program::Agent;
use crate::visit::{Answers, Launch, Visit, Waits, not_opened};
use tg_agent::Start;

/// Cuántas.
const SESSIONS: usize = 3;

/// Lo que mide la memoria en cada sistema. En Linux y macOS, `ps` no dice la privada: lo que
/// comparten varios procesos se cuenta en cada uno.
const MEASURED: &str = if cfg!(windows) {
    "memoria privada"
} else {
    "memoria residente, que cuenta lo compartido en cada proceso"
};

/// Las abre de una en una, espera a que lleven un rato quietas, suma la memoria de cada
/// árbol de procesos y sale de ellas. Dice si ha ido bien.
pub fn run(
    agent: &Agent,
    waits: &Waits,
    out: &mut dyn Write,
    stop: &AtomicBool,
) -> io::Result<bool> {
    let asked = Arc::new(Asked::default());
    let host = match new_host(&asked) {
        Ok(host) => host,
        Err(why) => {
            writeln!(out, "FALLA {}", not_opened(why))?;
            return Ok(false);
        }
    };
    let mut journals = [(); SESSIONS].map(|()| Journal::silent(Instant::now()));
    let mut visits: Vec<Visit<'_, '_>> = Vec::new();
    let slots = (1..).zip(&mut journals);
    let work = || -> io::Result<bool> {
        for (number, journal) in slots {
            let start = Instant::now();
            let launch = Launch::new(agent, Start::New, Answers::default());
            let opened = Visit::open(&host, launch, journal, start, waits.arrive, stop);
            let arrived = opened.and_then(|mut visit| {
                let arrived = visit.arrive(start, waits.arrive);
                visits.push(visit);
                arrived
            });
            let name = format!("Arranque {number} de {SESSIONS}");
            match arrived {
                Ok(arrival) => {
                    let after = arrival.after.as_millis();
                    writeln!(out, "{name}: llega a su pantalla principal en {after} ms")?;
                }
                Err(problem) => {
                    writeln!(out, "{name}: FALLA {problem}")?;
                    return Ok(false);
                }
            }
        }
        let until = Instant::now() + waits.quiet;
        for visit in &mut visits {
            if let Err(problem) = visit.rest_until(until) {
                writeln!(out, "FALLA {problem}")?;
                return Ok(false);
            }
        }
        let mut good = tell(&asked.pids(), out)?;
        for (number, visit) in (1..).zip(&mut visits) {
            match visit.leave() {
                Ok(left) => {
                    let after = left.after.as_millis();
                    writeln!(out, "El {number} sale en {after} ms")?;
                }
                Err(problem) => {
                    writeln!(out, "El {number}: FALLA {problem}")?;
                    good = false;
                }
            }
        }
        Ok(good)
    };
    let good = work();
    // Vaya como vaya, también si no se ha podido escribir.
    let mut leftovers = false;
    for visit in visits {
        leftovers |= !visit.close();
    }
    if leftovers {
        writeln!(out, "FALLA: DESPUÉS DE CERRARLOS QUEDAN PROGRAMAS VIVOS")?;
    }
    Ok(good? && !leftovers)
}

/// Dice lo que ocupa el árbol de cada uno de esos programas, y la suma.
fn tell(roots: &[u32], out: &mut dyn Write) -> io::Result<bool> {
    let trees = processes().and_then(|processes| {
        let trees = roots.iter().map(|&root| tree(&processes, root));
        let trees: Option<Vec<_>> = trees.collect();
        trees.ok_or_else(|| "no están todos en la lista de procesos".to_owned())
    });
    let trees = match trees {
        Ok(trees) => trees,
        Err(problem) => {
            writeln!(out, "FALLA al medir la memoria: {problem}")?;
            return Ok(false);
        }
    };
    for (number, tree) in (1..).zip(&trees) {
        writeln!(out, "Memoria del {number}: {}", shown(tree))?;
    }
    let all = Tree {
        processes: trees.iter().map(|tree| tree.processes).sum(),
        bytes: trees.iter().map(|tree| tree.bytes).sum(),
    };
    writeln!(out, "Entre los tres: {} ({MEASURED})", shown(&all))?;
    Ok(true)
}

fn shown(tree: &Tree) -> String {
    let used = format!("{:.1}", tree.bytes as f64 / f64::from(1 << 20));
    let plural = if tree.processes == 1 { "" } else { "s" };
    let used = used.replace('.', ",");
    format!("{used} MiB, en {} proceso{plural}", tree.processes)
}

/// Un proceso del sistema.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Process {
    id: u32,
    parent: u32,
    /// Cuándo empezó, en unidades del sistema. 0 si no hace falta saberlo.
    started: u64,
    bytes: u64,
}

/// Lo que ocupa un programa con todo lo que ha lanzado.
#[derive(Debug, PartialEq, Eq)]
struct Tree {
    processes: usize,
    bytes: u64,
}

/// El árbol de `root`, si está. No cuenta lo que haya lanzado un proceso que ya ha acabado.
fn tree(processes: &[Process], root: u32) -> Option<Tree> {
    let root = processes.iter().find(|process| process.id == root)?;
    let mut inside = HashMap::from([(root.id, *root)]);
    loop {
        let before = inside.len();
        for process in processes {
            // En Windows un identificador se vuelve a usar: uno más viejo que su padre es
            // de otro que se llamaba igual.
            let parent = inside.get(&process.parent);
            if parent.is_some_and(|parent| parent.started <= process.started) {
                inside.entry(process.id).or_insert(*process);
            }
        }
        if inside.len() == before {
            break;
        }
    }
    Some(Tree {
        processes: inside.len(),
        bytes: inside.values().map(|process| process.bytes).sum(),
    })
}

// Un proceso por línea: identificador, padre, bytes y cuándo empezó.
#[cfg(windows)]
const LIST: &str = "\
$ErrorActionPreference = 'Stop'
Get-CimInstance Win32_Process |
    Where-Object CreationDate |
    ForEach-Object {
        $_.ProcessId, $_.ParentProcessId, $_.PrivatePageCount,
            $_.CreationDate.ToFileTimeUtc() -join ' '
    }";

/// El PowerShell que trae Windows, por su ruta: no hace falta ninguno en el `PATH`.
#[cfg(windows)]
fn list() -> Command {
    let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let shell = r"System32\WindowsPowerShell\v1.0\powershell.exe";
    let mut command = Command::new(std::path::Path::new(&windows).join(shell));
    command
        .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"])
        .arg(LIST);
    command
}

#[cfg(unix)]
fn list() -> Command {
    let mut command = Command::new("/bin/ps");
    command.args(["-A", "-o", "pid=,ppid=,rss="]);
    command
}

fn processes() -> Result<Vec<Process>, String> {
    let output = list().stdin(Stdio::null()).output();
    let output = output.map_err(|error| format!("no se pudo listar los procesos: {error}"))?;
    let processes = parse(&String::from_utf8_lossy(&output.stdout));
    let processes = processes.filter(|_| output.status.success());
    // Lo que diga el sistema no se repite: puede llevar algo de la máquina.
    processes.ok_or_else(|| "no se entiende la lista de procesos del sistema".to_owned())
}

/// Lee la lista. `None` si hay una línea que no se entiende.
fn parse(list: &str) -> Option<Vec<Process>> {
    // `ps` da KiB, y Windows, bytes.
    let unit = if cfg!(windows) { 1 } else { 1024 };
    let lines = list.lines().filter(|line| !line.trim().is_empty());
    let process = |line: &str| {
        let mut words = line.split_whitespace();
        let process = Process {
            id: words.next()?.parse().ok()?,
            parent: words.next()?.parse().ok()?,
            bytes: words.next()?.parse::<u64>().ok()? * unit,
            // `ps` no lo dice, ni hace falta: allí un proceso que pierde a su padre pasa a
            // ser de otro.
            started: words.next().map_or(Some(0), |word| word.parse().ok())?,
        };
        words.next().is_none().then_some(process)
    };
    lines.map(process).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(id: u32, parent: u32, started: u64) -> Process {
        Process {
            id,
            parent,
            started,
            bytes: 1 << id,
        }
    }

    #[test]
    fn el_arbol_lleva_a_los_nietos_y_a_nadie_mas() {
        let processes = [
            // Un nieto, delante de su padre.
            process(4, 3, 30),
            process(2, 1, 10),
            process(3, 2, 20),
            // De otro.
            process(5, 1, 40),
            // Su padre se llamaba como el nuestro, y era otro.
            process(6, 2, 5),
            // Un ciclo, que Windows permite.
            process(7, 7, 50),
        ];
        let expected = Tree {
            processes: 3,
            bytes: (1 << 2) + (1 << 3) + (1 << 4),
        };
        assert_eq!(tree(&processes, 2), Some(expected));
        let alone = Tree {
            processes: 1,
            bytes: 1 << 7,
        };
        assert_eq!(tree(&processes, 7), Some(alone));
        assert_eq!(tree(&processes, 9), None);
    }

    #[test]
    fn se_lee_la_lista_del_sistema_con_este_proceso_dentro() {
        let processes = processes().unwrap();
        let ours = tree(&processes, std::process::id()).unwrap();
        // Este proceso y, si todavía está, el que hace la lista.
        assert!((1 << 17..1 << 32).contains(&ours.bytes), "{ours:?}");
        for list in ["1 2", "1 2 x", "1 2 3 4 5", "a 2 3 4"] {
            assert_eq!(parse(list), None, "{list}");
        }
        assert_eq!(parse("\n"), Some(Vec::new()));
    }

    #[test]
    fn la_memoria_se_dice_en_mebibytes() {
        let shown = |processes, bytes| shown(&Tree { processes, bytes });
        assert_eq!(shown(1, 3 << 19), "1,5 MiB, en 1 proceso");
        assert_eq!(shown(4, 300 << 20), "300,0 MiB, en 4 procesos");
    }
}
