//! El archivo: escribirlo y leerlo.

use std::io::{self, ErrorKind, Read, Write};

use serde::{Deserialize, Serialize};
use tg_types::GridSize;
use tg_vt::{CellPixels, InputConfig, Scroll, TerminalOptions};

use super::Problem;
use super::mixer::Mixer;
use super::summary::Summary;
use crate::{HiddenQueries, Theme};

/// Con lo que empieza una grabación.
const MAGIC: &[u8; 8] = b"tgrecord";

/// La versión del formato. Sube si cambia algo del archivo o de cómo se cuenta un
/// resumen: las de antes dejan de poderse leer, y se dice.
///
/// La 2 añade [`Entry::Scroll`]. En la 3, el cursor de serie parpadea.
pub(crate) const VERSION: u32 = 3;

/// Los dos tipos de registro.
const OUTPUT: u8 = 0;
const JSON: u8 = 1;

/// Lo que puede ocupar un registro. Los de verdad se quedan en la cuarta parte.
/// Un archivo dañado que diga más no reserva nada.
const MAX_PAYLOAD: usize = 256 * 1024;

/// Las celdas que puede tener una pantalla. Ninguna de verdad se acerca, y una de
/// un archivo malintencionado no se come la memoria.
const MAX_CELLS: u32 = 1 << 20;

/// Cada cosa que se graba. Lo grande va aparte: puede haber muchas esperando a que
/// se escriban, y todas ocupan lo que la mayor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) enum Entry {
    /// El primero.
    Start(Box<Start>),
    /// Lo que se le va a dar al núcleo, de una vez. Va sin envolver.
    #[serde(skip)]
    Output(Vec<u8>),
    /// El tamaño al que va a cambiar.
    Size(GridSize, CellPixels),
    /// El tema al que va a cambiar.
    Theme(Box<Theme>),
    /// Adónde se va a mover la pantalla por el historial.
    Scroll(Scroll),
    Summary(Summary),
    /// El último.
    End,
}

/// Lo que hace falta para construir el mismo núcleo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Start {
    /// El sistema y la arquitectura de quien grabó.
    pub system: String,
    pub size: GridSize,
    pub cell_px: CellPixels,
    pub options: TerminalOptions,
    pub input: InputConfig,
    pub theme: Theme,
    /// Las consultas que no están, porque se quitaron antes de grabar.
    pub hidden_queries: HiddenQueries,
}

pub(crate) struct Writer<W> {
    out: W,
    sum: Mixer,
    /// Cuántos bytes lleva.
    pub written: u64,
}

impl<W: Write> Writer<W> {
    pub(crate) fn new(out: W) -> io::Result<Self> {
        let mut writer = Self {
            out,
            sum: Mixer::new(),
            written: 0,
        };
        writer.put(MAGIC)?;
        writer.put(&VERSION.to_le_bytes())?;
        Ok(writer)
    }

    fn put(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.written += bytes.len() as u64;
        self.out.write_all(bytes)
    }

    /// Añade un registro. `time` son los nanosegundos desde el principio.
    pub(crate) fn write(&mut self, time: u64, entry: &Entry) -> io::Result<()> {
        let json;
        let (kind, payload) = match entry {
            Entry::Output(bytes) => (OUTPUT, bytes),
            other => {
                json = serde_json::to_vec(other)?;
                (JSON, &json)
            }
        };
        self.put(&[kind])?;
        self.put(&time.to_le_bytes())?;
        self.put(&(payload.len() as u32).to_le_bytes())?;
        self.put(payload)?;
        let sum = add_record(&mut self.sum, kind, time, payload);
        self.put(&sum.to_le_bytes())
    }

    pub(crate) fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

/// La suma con la que acaba un registro. Cuenta también todos los anteriores: así
/// se nota si falta uno, si sobra o si están en otro orden.
fn add_record(sum: &mut Mixer, kind: u8, time: u64, payload: &[u8]) -> u64 {
    sum.word(kind.into());
    sum.word(time);
    sum.bytes(payload);
    sum.value()
}

pub(crate) struct Reader<R> {
    input: R,
    sum: Mixer,
}

impl<R: Read> Reader<R> {
    /// Lee el principio.
    pub(crate) fn new(input: R) -> Result<Self, Problem> {
        let mut reader = Self {
            input,
            sum: Mixer::new(),
        };
        if &reader.take()? != MAGIC {
            return Err(Problem::NotARecording);
        }
        match u32::from_le_bytes(reader.take()?) {
            VERSION => Ok(reader),
            other => Err(Problem::Version(other)),
        }
    }

    fn take<const N: usize>(&mut self) -> Result<[u8; N], Problem> {
        let mut bytes = [0; N];
        self.input.read_exact(&mut bytes)?;
        Ok(bytes)
    }

    /// El registro siguiente, y su hora.
    pub(crate) fn next(&mut self) -> Result<(u64, Entry), Problem> {
        let [kind] = self.take()?;
        let time = u64::from_le_bytes(self.take()?);
        let len = u32::from_le_bytes(self.take()?) as usize;
        if len > MAX_PAYLOAD {
            return Err(Problem::Damaged);
        }
        let mut payload = vec![0; len];
        self.input.read_exact(&mut payload)?;
        let sum = add_record(&mut self.sum, kind, time, &payload);
        if u64::from_le_bytes(self.take()?) != sum {
            return Err(Problem::Damaged);
        }
        let entry = match kind {
            OUTPUT => Entry::Output(payload),
            JSON => serde_json::from_slice(&payload).map_err(|_| Problem::Damaged)?,
            _ => return Err(Problem::Damaged),
        };
        let size = match &entry {
            Entry::Start(start) => Some(start.size),
            Entry::Size(size, _) => Some(*size),
            _ => None,
        };
        if size.is_some_and(|size| u32::from(size.cols()) * u32::from(size.rows()) > MAX_CELLS) {
            return Err(Problem::Damaged);
        }
        Ok((time, entry))
    }

    /// Comprueba que no hay nada más.
    pub(crate) fn finish(mut self) -> Result<(), Problem> {
        match self.take::<1>() {
            Err(Problem::Cut) => Ok(()),
            Ok(_) => Err(Problem::Damaged),
            Err(problem) => Err(problem),
        }
    }
}

impl From<io::Error> for Problem {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            ErrorKind::UnexpectedEof => Self::Cut,
            kind => Self::Read(kind),
        }
    }
}
