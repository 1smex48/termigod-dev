//! Grabar una sesión mientras pasa ([`recording`](crate::recording)).
//!
//! El actor apunta cada cosa en una cola y no toca el disco: lo hace un hilo de esta
//! grabación. Un disco que tarda, que se llena o que falla corta la grabación, y el
//! terminal sigue.

use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{self, BufWriter, ErrorKind, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tg_vt::Frame;

use crate::actor::{helper, panic_text};
use crate::inbox::Inbox;
use crate::recording::{EXTENSION, Entry, Start, Summary, Traffic, Writer};

/// Crea en esa carpeta el archivo de una grabación.
type NewFile = dyn Fn(&Path) -> io::Result<Box<dyn Write + Send>> + Send + Sync;

/// Con qué se graba, para que un test ponga otra cosa.
#[derive(Clone)]
pub(crate) struct Studio {
    pub new_file: Arc<NewFile>,
    /// Lo que pasa como poco entre un resumen y el siguiente.
    pub every: Duration,
    /// Lo que puede haber en memoria sin escribir.
    pub queue: usize,
    /// Lo que puede ocupar el archivo.
    pub file: u64,
    /// Lo que se espera al cerrar a que acabe de escribirse.
    pub grace: Duration,
}

impl Default for Studio {
    fn default() -> Self {
        const MIB: usize = 1024 * 1024;
        Self {
            new_file: Arc::new(|folder| Ok(Box::new(new_file(folder)?))),
            every: Duration::from_secs(1),
            queue: 16 * MIB,
            file: 256 * MIB as u64,
            grace: Duration::from_secs(2),
        }
    }
}

type Line = (u64, Entry);

/// Lo que cuenta cada cosa en la cola, además de lo que lleve aparte: lo que ocupa
/// ella, y lo que gastan de más la cola y cada petición de memoria.
const ENTRY_COST: usize = 128;
const _: () = assert!(size_of::<Line>() + 48 <= ENTRY_COST);

/// El lado del actor.
pub(crate) struct Recorder {
    /// `None` desde que no se apunta nada más: falta que acabe de escribirse.
    line: Option<mpsc::Sender<Line>>,
    thread: JoinHandle<()>,
    /// Lo que hay en la cola.
    queued: Arc<AtomicUsize>,
    limit: usize,
    every: Duration,
    start: Instant,
    /// La última hora que se le ha dado al núcleo. Es la de todo lo que se apunta.
    now: Instant,
    /// Si ha pasado algo desde el último resumen.
    changed: bool,
    summary_from: Instant,
    traffic: Traffic,
}

/// No cabe nada más en la cola.
pub(crate) struct Full;

impl Recorder {
    /// Empieza a grabar en `folder`. El hilo que escribe avisa por `inbox` cuando
    /// acaba, y también si no puede seguir.
    pub(crate) fn new(
        inbox: &Arc<Inbox>,
        studio: &Studio,
        folder: PathBuf,
        start: Start,
    ) -> io::Result<Self> {
        let (line, lines) = mpsc::channel();
        let queued = Arc::new(AtomicUsize::new(0));
        let thread = {
            let (studio, queued) = (studio.clone(), Arc::clone(&queued));
            helper(inbox, "grabador", move |inbox| {
                let write = || write_all(&studio, &folder, &lines, &queued);
                let written = catch_unwind(AssertUnwindSafe(write));
                let written = written.unwrap_or_else(|panic| Err(panic_text(panic.as_ref())));
                inbox.recording_ended(written);
            })?
        };
        let now = Instant::now();
        let mut recorder = Self {
            line: Some(line),
            thread,
            queued,
            limit: studio.queue,
            every: studio.every,
            start: now,
            now,
            changed: false,
            summary_from: now + studio.every,
            traffic: Traffic::new(),
        };
        // En una cola vacía cabe.
        let _ = recorder.add(Entry::Start(Box::new(start)));
        Ok(recorder)
    }

    pub(crate) fn tick(&mut self, now: Instant) {
        self.now = now;
    }

    /// Apunta algo que se le va a dar al núcleo.
    pub(crate) fn add(&mut self, entry: Entry) -> Result<(), Full> {
        let Some(line) = &self.line else {
            return Ok(());
        };
        let cost = cost(&entry);
        if self.queued.fetch_add(cost, Ordering::Relaxed) + cost > self.limit {
            return Err(Full);
        }
        let time = self.now.duration_since(self.start).as_nanos();
        self.changed = true;
        // Si ya no escucha es que ha fallado, y lo dice él.
        let _ = line.send((u64::try_from(time).unwrap_or(u64::MAX), entry));
        Ok(())
    }

    /// Cuenta lo que ha salido del núcleo.
    pub(crate) fn traffic(&mut self) -> &mut Traffic {
        &mut self.traffic
    }

    /// Cuándo toca otro resumen. `None` si no ha pasado nada desde el último.
    pub(crate) fn summary_from(&self) -> Option<Instant> {
        (self.changed && self.line.is_some()).then_some(self.summary_from)
    }

    /// Apunta cómo está la pantalla.
    pub(crate) fn add_summary(&mut self, frame: &Frame) -> Result<(), Full> {
        self.add(Entry::Summary(Summary::new(frame, &self.traffic)))?;
        self.changed = false;
        self.summary_from = Instant::now() + self.every;
        Ok(())
    }

    /// Ya no se apunta nada más. Lo que hay en la cola se acaba de escribir.
    pub(crate) fn stop(&mut self) {
        self.line = None;
    }

    /// Espera al hilo, que ya ha avisado de que acababa.
    pub(crate) fn join(self) {
        let _ = self.thread.join();
    }
}

/// Lo que cuenta en la cola.
pub(crate) fn cost(entry: &Entry) -> usize {
    let apart = match entry {
        Entry::Start(start) => size_of_val(&**start),
        Entry::Output(bytes) => bytes.len(),
        Entry::Theme(theme) => size_of_val(&**theme),
        Entry::Size(..) | Entry::Scroll(_) | Entry::Summary(_) | Entry::End => 0,
    };
    ENTRY_COST + apart
}

/// Lo que hace el hilo que escribe. Acaba cuando el actor deja de apuntar o cuando
/// algo falla, y entonces dice por qué.
fn write_all(
    studio: &Studio,
    folder: &Path,
    lines: &mpsc::Receiver<Line>,
    queued: &AtomicUsize,
) -> Result<(), String> {
    let write = || -> io::Result<()> {
        let mut writer = Writer::new(BufWriter::new((studio.new_file)(folder)?))?;
        loop {
            let (time, entry) = match lines.try_recv() {
                Ok(next) => next,
                Err(_) => {
                    // Lo que está en el archivo no se pierde aunque la app muera.
                    writer.flush()?;
                    match lines.recv() {
                        Ok(next) => next,
                        Err(_) => return Ok(()),
                    }
                }
            };
            if writer.written > studio.file {
                return Err(io::Error::other("ha llegado al tamaño máximo"));
            }
            writer.write(time, &entry)?;
            queued.fetch_sub(cost(&entry), Ordering::Relaxed);
        }
    };
    write().map_err(|error| error.to_string())
}

/// Crea un archivo que no existía, y su carpeta si falta. Del usuario solo dice a
/// qué hora empezó. En Linux y macOS no lo puede leer nadie más.
fn new_file(folder: &Path) -> io::Result<File> {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    builder.create(folder)?;
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    let (time, process) = (since.unwrap_or_default().as_millis(), std::process::id());
    let mut number = 0;
    loop {
        // Si ya hay otro de este milisegundo, el siguiente.
        let name = format!("term-{time}-{process}-{number}.{EXTENSION}");
        match options.open(folder.join(name)) {
            Err(error) if error.kind() == ErrorKind::AlreadyExists => number += 1,
            result => return result,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Los demás tests ponen los suyos.
    #[test]
    fn los_limites_son_los_decididos() {
        let Studio {
            new_file: _,
            every,
            queue,
            file,
            grace,
        } = Studio::default();
        assert_eq!(every, Duration::from_secs(1));
        assert_eq!(queue, 16_777_216);
        assert_eq!(file, 268_435_456);
        assert_eq!(grace, Duration::from_secs(2));
    }
}
