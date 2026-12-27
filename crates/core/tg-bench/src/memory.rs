//! La memoria que ocupa un terminal.
//!
//! Como en S3 (nota 0004, «Memoria por terminal»), cada pasada es un proceso
//! nuevo que crea un terminal de 120x40, llena su historial y lo que pasa de
//! él, y saca un fotograma; lo que se mide es cuánto creció el proceso desde
//! justo antes de crearlo, con la entrada ya generada.
//!
//! S3 leía la memoria desde dentro del proceso, con el crate `memory-stats`.
//! Este crate no puede llevar bloques inseguros ni añade una dependencia solo
//! para eso, así que la lee desde fuera ([`Reader`]) mientras el proceso
//! espera:
//!
//! - en Windows, PowerShell (`pwsh`), que da la memoria privada: la misma
//!   cifra que la de S3;
//! - en Linux y macOS, `ps`, que da la memoria residente. Es otra cosa: no se
//!   compara con la de Windows.
//!
//! La pasada pequeña **no dice nada de la memoria**: llena el terminal, con
//! menos historial, para comprobar que el benchmark funciona, y si un terminal
//! pasara a ocupar el doble podría salir igual. Contar sus instrucciones es contar
//! otra vez las de `feed`. La memoria la vigila solo la medida de verdad.

use std::path::Path;
use std::process::Command;

use tg_vt::{SnapshotKind, TerminalBackend};

use crate::child::{Talk, say, wait};
use crate::loads::Load;
use crate::record::Work;
use crate::terminal::{feed_blocks, new_terminal, work_of};
use crate::{Error, Result};

/// Con qué se llena un terminal.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Fill {
    /// `None`: con nada.
    pub(crate) load: Option<Load>,
    /// Líneas de historial.
    pub(crate) history: usize,
}

const COLS: u16 = 120;
const ROWS: u16 = 40;
/// El bloque de la carga, como en S3, y el de la pasada pequeña.
const BLOCK: usize = 1 << 20;
const QUICK_BLOCK: usize = 64 << 10;
/// Cuántas veces menos historial tiene la pasada pequeña.
const QUICK_SHRINK: usize = 50;
/// Hasta dónde se espera a que el historial se llene, como en S3.
const FILL_LIMIT: usize = 1 << 30;
const MIB: f64 = (1 << 20) as f64;

/// Lo que dice el proceso que se mide cuando está listo para crear el
/// terminal. Después espera a que le escriban una línea.
const READY: &str = "listo";

impl Fill {
    fn block(self, size: usize) -> Vec<u8> {
        self.load.map(|load| load.bytes(size)).unwrap_or_default()
    }

    /// Un terminal con el historial lleno y un 10 % más de entrada, para que ya
    /// esté soltando líneas, como en S3.
    fn fill(self, block: &[u8]) -> Result<(Box<dyn TerminalBackend>, Work)> {
        let mut terminal = new_terminal(COLS, ROWS, self.history)?;
        let (mut bytes, mut events) = (0, 0);
        if !block.is_empty() {
            let target = (self.history + usize::from(ROWS)) as u64;
            while terminal.line_bounds().range().len() < target {
                if bytes >= FILL_LIMIT {
                    return Err(Error::new("el historial no se llena"));
                }
                let (fed, seen) = feed_blocks(terminal.as_mut(), block, block.len())?;
                bytes += fed;
                events += seen;
            }
            let (fed, seen) = feed_blocks(terminal.as_mut(), block, bytes / 10)?;
            bytes += fed;
            events += seen;
        }
        let frame = terminal.snapshot(SnapshotKind::Full)?;
        let work = Work {
            bytes: bytes as u64,
            events: events as u64,
            ..work_of(&frame)
        };
        Ok((terminal, work))
    }

    /// La pasada pequeña.
    pub(crate) fn quick(self) -> Result<Work> {
        let small = Self {
            history: self.history / QUICK_SHRINK,
            ..self
        };
        small.fill(&small.block(QUICK_BLOCK)).map(|(_, work)| work)
    }
}

/// Una pasada del benchmark de memoria `name`, en un proceso nuevo de `exe`: su
/// trabajo y los MiB que creció.
pub(crate) fn pass(exe: &Path, name: &str, reader: &mut Reader) -> Result<(Work, f64)> {
    let mut child = Talk::with_child(exe, name)?;
    let ready: String = child.answer()?;
    if ready != READY {
        return Err(Error::new(ready));
    }
    let before = reader.bytes(child.id())?;
    child.write("")?;
    let work = child.answer()?;
    let after = reader.bytes(child.id())?;
    Ok((work, mebibytes(before, after)))
}

/// Los MiB que van de `before` a `after`, que son bytes.
fn mebibytes(before: u64, after: u64) -> f64 {
    (after as f64 - before as f64) / MIB
}

/// El otro lado de [`pass`]: lo que hace el proceso que se mide.
pub(crate) fn child(fill: Fill) -> Result<()> {
    let block = fill.block(BLOCK);
    say(&READY)?;
    wait()?;
    let (terminal, work) = fill.fill(&block)?;
    say(&work)?;
    // Con el terminal y la entrada todavía en memoria, hasta que se lea.
    wait()?;
    drop((terminal, block));
    Ok(())
}

/// Lee la memoria de otro proceso.
pub(crate) enum Reader {
    /// Un `pwsh` que recibe identificadores y contesta con la memoria privada
    /// de cada uno, para no arrancarlo en cada lectura.
    PowerShell(Talk),
    /// `ps`, una vez por lectura.
    Ps,
}

// `Stop` va para todo el guion: con otro valor, un error dentro del bucle no lo
// acaba, y quien espera la respuesta se quedaría esperando.
const POWERSHELL: &str = "\
$ErrorActionPreference = 'Stop'
while ($null -ne ($id = [Console]::In.ReadLine())) {
    [Console]::Out.WriteLine((Get-Process -Id $id).PrivateMemorySize64)
}";

impl Reader {
    pub(crate) fn start() -> Result<Self> {
        if !cfg!(windows) {
            return Ok(Self::Ps);
        }
        let mut command = Command::new("pwsh");
        command
            .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"])
            .arg(POWERSHELL)
            .env("NO_COLOR", "1");
        Talk::start(&mut command).map(Self::PowerShell)
    }

    fn bytes(&mut self, id: u32) -> Result<u64> {
        let (answer, unit) = match self {
            Self::PowerShell(shell) => {
                shell.write(&id.to_string())?;
                (shell.read()?, 1)
            }
            Self::Ps => {
                let output = Command::new("ps")
                    .args(["-o", "rss=", "-p", &id.to_string()])
                    .output()
                    .map_err(|error| Error::new(format!("no se pudo lanzar `ps`: {error}")))?;
                // En KiB.
                (String::from_utf8_lossy(&output.stdout).into_owned(), 1024)
            }
        };
        let answer = answer.trim();
        let number = answer.parse::<u64>().map_err(|_| {
            Error::new(format!(
                "no se entiende la memoria que dice el sistema: «{answer}»"
            ))
        })?;
        Ok(number * unit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_lee_la_memoria_de_un_proceso_que_existe_y_la_de_otro_es_un_error() {
        let mut reader = Reader::start().unwrap();
        // Este mismo proceso ocupa entre 100 KiB y 1 GiB.
        let bytes = reader.bytes(std::process::id()).unwrap();
        assert!((100 << 10..1 << 30).contains(&bytes), "{bytes}");
        assert!(reader.bytes(u32::MAX - 1).is_err());
    }

    #[test]
    fn el_historial_se_llena_y_despues_llega_un_diez_por_ciento_mas() {
        let block = b"x\r\n".repeat(100);
        let fill = Fill {
            load: Some(Load::Ascii),
            history: 1000,
        };
        let (_, work) = fill.fill(&block).unwrap();
        // Once bloques de 100 líneas para llegar a 1040, y dos más: la décima
        // parte de once, en bloques enteros.
        assert_eq!((work.lines, work.bytes), (1040, 13 * 300));
    }

    #[test]
    fn lo_que_crece_un_proceso_sale_en_mib() {
        assert_eq!(mebibytes(5 << 20, 8 << 20), 3.0);
        assert_eq!(mebibytes(3 << 19, 1 << 20), -0.5);
    }

    /// Lo que decide qué se mide, escrito otra vez: con otro valor las medidas
    /// no se comparan con las guardadas, así que cambiarlo es a propósito.
    #[test]
    fn el_tamano_y_las_entradas_no_cambian() {
        assert_eq!((COLS, ROWS), (120, 40));
        assert_eq!((BLOCK, QUICK_BLOCK), (1_048_576, 65_536));
        assert_eq!((QUICK_SHRINK, FILL_LIMIT), (50, 1_073_741_824));
    }
}
