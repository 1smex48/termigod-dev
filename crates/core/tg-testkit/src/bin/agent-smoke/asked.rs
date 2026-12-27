//! Qué le pregunta el programa al terminal, de las cuatro consultas que se pueden
//! esconder.
//!
//! Se mira lo que sale del pseudoterminal, antes de que `tg-term` quite ninguna: así se
//! sabe también si pregunta lo que se le esconde. Esconder una que no hace no prueba
//! nada.

use std::io::{self, Read, Write};
use std::process::ExitStatus;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tg_pty::{ExitWaiter, Pty, PtySystem, Result, SpawnSpec};
use tg_term::HiddenQueries;
use tg_types::GridSize;

/// Las cuatro, en el orden en que se prueban.
pub const QUERIES: [Query; 4] = [
    Query::Version,
    Query::CellSize,
    Query::ProgramStatus,
    Query::KittyImages,
];

/// Una consulta de las que se pueden esconder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Query {
    Version,
    CellSize,
    ProgramStatus,
    KittyImages,
}

impl Query {
    pub fn name(self) -> &'static str {
        match self {
            Self::Version => "nombre y versión (CSI > q)",
            Self::CellSize => "tamaño de celda (CSI 16 t)",
            Self::ProgramStatus => "estado del programa (OSC 7501)",
            Self::KittyImages => "imágenes de kitty (APC G, a=q)",
        }
    }

    /// Lo que hay que pedirle a `tg-term` para esconder solo esta.
    pub fn hidden(self) -> HiddenQueries {
        let none = HiddenQueries::default();
        match self {
            Self::Version => HiddenQueries {
                version: true,
                ..none
            },
            Self::CellSize => HiddenQueries {
                cell_size: true,
                ..none
            },
            Self::ProgramStatus => HiddenQueries {
                program_status: true,
                ..none
            },
            Self::KittyImages => HiddenQueries {
                kitty_images: true,
                ..none
            },
        }
    }

    /// La consulta que es `sequence`, lo que va detrás de un `ESC`.
    fn of(sequence: &[u8]) -> Option<Self> {
        if sequence == b"[16t" {
            return Some(Self::CellSize);
        }
        if sequence == b"]7501;?" {
            return Some(Self::ProgramStatus);
        }
        if let Some(number) = sequence
            .strip_prefix(b"[>")
            .and_then(|rest| rest.strip_suffix(b"q"))
        {
            let is_number = number.iter().all(u8::is_ascii_digit);
            return is_number.then_some(Self::Version);
        }
        let keys = sequence.strip_prefix(b"_G")?.strip_suffix(b";")?;
        let mut keys = keys.split(|&byte| byte == b',');
        keys.any(|key| key == b"a=q").then_some(Self::KittyImages)
    }
}

/// Cuáles ha hecho, y lo demás que solo se sabe del pseudoterminal.
#[derive(Default)]
pub struct Asked {
    queries: [AtomicBool; QUERIES.len()],
    /// Cuántas veces ha contado su estado con OSC 7501.
    reports: AtomicUsize,
    /// Los programas que se han lanzado, en orden.
    pids: Mutex<Vec<u32>>,
}

impl Asked {
    pub fn has(&self, query: Query) -> bool {
        self.queries[query as usize].load(Ordering::SeqCst)
    }

    fn add(&self, query: Query) {
        self.queries[query as usize].store(true, Ordering::SeqCst);
    }

    /// Cuántos informes de su estado han salido del programa. A quien mira el terminal le
    /// pueden llegar menos: los del mismo registro que no se han leído se juntan.
    pub fn reports(&self) -> usize {
        self.reports.load(Ordering::SeqCst)
    }

    /// Los identificadores de los programas que se han lanzado, en orden.
    pub fn pids(&self) -> Vec<u32> {
        self.lock_pids().clone()
    }

    fn lock_pids(&self) -> MutexGuard<'_, Vec<u32>> {
        self.pids.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Lo más largo que se guarda de una secuencia. La más larga de las cuatro es la de las
/// imágenes, que no llega a la mitad antes de sus datos.
const LONGEST: usize = 256;

/// Busca las consultas en lo que escribe el programa, llegue partido por donde llegue.
struct Ear {
    asked: Arc<Asked>,
    /// Lo que va detrás del último `ESC`, mientras puede ser una.
    sequence: Option<Vec<u8>>,
}

impl Ear {
    fn hear(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            if byte == 0x1b {
                self.sequence = Some(Vec::new());
                continue;
            }
            let Some(sequence) = &mut self.sequence else {
                continue;
            };
            sequence.push(byte);
            if let Some([rest @ .., last]) = sequence.strip_prefix(b"]7501;")
                && rest.is_empty()
                && *last != b'?'
            {
                self.asked.reports.fetch_add(1, Ordering::SeqCst);
                self.sequence = None;
            } else if let Some(query) = Query::of(sequence) {
                self.asked.add(query);
                self.sequence = None;
            } else if sequence.len() == LONGEST {
                self.sequence = None;
            }
        }
    }
}

/// Unos pseudoterminales que apuntan en `asked` lo que preguntan sus programas. Todo lo
/// demás es de los de debajo.
pub struct Listening<P> {
    pub ptys: P,
    pub asked: Arc<Asked>,
}

impl<P: PtySystem> PtySystem for Listening<P> {
    fn spawn(&self, spec: SpawnSpec) -> Result<Box<dyn Pty>> {
        let pty = self.ptys.spawn(spec)?;
        self.asked.lock_pids().push(pty.pid());
        Ok(Box::new(Listened {
            pty,
            asked: Arc::clone(&self.asked),
        }))
    }
}

struct Listened {
    pty: Box<dyn Pty>,
    asked: Arc<Asked>,
}

impl Pty for Listened {
    fn take_reader(&mut self) -> Result<Box<dyn Read + Send>> {
        Ok(Box::new(Listener {
            reader: self.pty.take_reader()?,
            ear: Ear {
                asked: Arc::clone(&self.asked),
                sequence: None,
            },
        }))
    }

    fn take_writer(&mut self) -> Result<Box<dyn Write + Send>> {
        self.pty.take_writer()
    }

    fn resize(&self, size: GridSize) -> Result<()> {
        self.pty.resize(size)
    }

    fn try_wait(&mut self) -> Result<Option<ExitStatus>> {
        self.pty.try_wait()
    }

    fn exit_waiter(&mut self) -> Result<Box<dyn ExitWaiter>> {
        self.pty.exit_waiter()
    }

    fn pid(&self) -> u32 {
        self.pty.pid()
    }

    fn kill(&mut self) -> Result<()> {
        self.pty.kill()
    }

    fn close(&mut self) -> Result<()> {
        self.pty.close()
    }
}

struct Listener {
    reader: Box<dyn Read + Send>,
    ear: Ear,
}

impl Read for Listener {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.reader.read(buffer)?;
        self.ear.hear(&buffer[..count]);
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Las que oye en eso, dado entero y partido por cada sitio.
    #[track_caller]
    fn heard(text: &str) -> Vec<Query> {
        let hear = |parts: &[&[u8]]| {
            let asked = Arc::new(Asked::default());
            let mut ear = Ear {
                asked: Arc::clone(&asked),
                sequence: None,
            };
            for part in parts {
                ear.hear(part);
            }
            let mut found = QUERIES.to_vec();
            found.retain(|&query| asked.has(query));
            found
        };
        let whole = hear(&[text.as_bytes()]);
        for cut in 0..text.len() {
            let (before, after) = text.as_bytes().split_at(cut);
            assert_eq!(hear(&[before, after]), whole, "{text:?}, por {cut}");
        }
        whole
    }

    #[test]
    fn oye_las_cuatro_como_las_escribe_un_programa() {
        assert_eq!(heard("a\x1b[>0qb"), [Query::Version]);
        assert_eq!(heard("\x1b[>q"), [Query::Version]);
        assert_eq!(heard("\x1b[16t"), [Query::CellSize]);
        assert_eq!(heard("\x1b]7501;?\x1b\\"), [Query::ProgramStatus]);
        assert_eq!(
            heard("\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\"),
            [Query::KittyImages]
        );
        let all = "\x1b_Ga=q;\x1b\\\x1b]7501;?\x07\x1b[16t\x1b[>0q";
        assert_eq!(heard(all), QUERIES);
    }

    #[test]
    fn cuenta_los_informes_de_estado_y_no_la_pregunta() {
        let asked = Arc::new(Asked::default());
        let mut ear = Ear {
            asked: Arc::clone(&asked),
            sequence: None,
        };
        let text = "\x1b]7501;?\x1b\\\x1b]7501;state=idle\x1b\\\x1b]7501;id=a:state=clear\x07\
                    \x1b]750;x\x07\x1b]7501\x07";
        for byte in text.as_bytes() {
            ear.hear(&[*byte]);
        }
        assert_eq!(asked.reports(), 2);
    }

    #[test]
    fn lo_que_se_les_parece_no_cuenta() {
        let long = format!("\x1b_Gi={};a=q;", "1".repeat(LONGEST));
        for text in [
            "[16t",
            "\x1b[14t",
            "\x1b[>4;2m",
            "\x1b[>5u",
            "\x1b[ q",
            "\x1b[>0c",
            "\x1b]7501;state=idle\x1b\\",
            "\x1b_Ga=T,f=100;AAAA\x1b\\",
            "\x1b_Ga=T;a=q;\x1b\\",
            &long,
        ] {
            assert_eq!(heard(text), [], "{text:?}");
        }
    }

    /// Cada una enciende la suya en `tg-term`, y solo esa.
    #[test]
    fn cada_una_se_esconde_sola() {
        let flags = QUERIES.map(|query| {
            let hidden = query.hidden();
            [
                hidden.version,
                hidden.cell_size,
                hidden.program_status,
                hidden.kitty_images,
            ]
        });
        for (row, flags) in flags.iter().enumerate() {
            for (column, &flag) in flags.iter().enumerate() {
                assert_eq!(flag, row == column, "{:?}", QUERIES[row]);
            }
        }
    }
}
