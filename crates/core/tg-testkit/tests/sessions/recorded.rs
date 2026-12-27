//! Grabar una sesión, y cambiarle algo al archivo sin que deje de ser válido.

use std::fs;
use std::io::{self, Cursor, Read, Write};
use std::path::PathBuf;
use std::pin::pin;
use std::process::ExitStatus;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use serde_json::Value;
use tg_pty::{ClosePolicy, CommandSpec, ExitWaiter, GlyphWidth, Pty, PtySystem, SpawnSpec};
use tg_term::{HiddenQueries, InProcHost, OpenSpec, TerminalHost, Theme, Updates};
use tg_vt::{
    CellPixels, ColorScheme, GridSize, InputConfig, Palette, Rgb, TerminalColors, TerminalOptions,
};
use tg_vt_ghostty::{GhosttyBackend, RESIZE_PULLS_SCROLLBACK};

/// Lo que no puede salir nunca.
pub const SECRET: &str = "SECRETO";

/// Lo que escribe el programa de una sesión: el título, la carpeta, un aviso, un
/// enlace y unas filas, todo con [`SECRET`]; dos preguntas, dónde está el cursor y de
/// qué color es el texto; y una familia de emojis, que ocupa lo que diga una opción
/// del núcleo.
pub fn output() -> Vec<u8> {
    let mut text = format!(
        "\x1b]0;{SECRET} título\x07\x1b]7;file:///{SECRET}\x07\x1b]9;{SECRET} aviso\x07\
         \x1b]8;;https://{SECRET}.example\x07enlace\x1b]8;;\x07\x1b[6n\x1b]10;?\x07"
    );
    for line in 0..30 {
        text.push_str(&format!("{SECRET} ñandú {line}\r\n"));
    }
    text.push_str("👨\u{200d}👩\u{200d}👧\r\n");
    text.into_bytes()
}

/// Graba una sesión entera en la que el programa escribe `output` y sale. Tiene
/// un resumen, el del final.
pub fn record(output: &[u8]) -> Vec<u8> {
    let folder = Folder::new("grabar");
    let host = InProcHost::new(Program(output.to_vec()), |size, options, input| {
        Ok(Box::new(GhosttyBackend::new(size, options, input)?))
    });
    let id = wait(host.open(spec(folder.path()))).unwrap();
    let (_, mut updates) = wait(host.attach(id)).unwrap();
    wait(host.close(id)).unwrap();
    while let Some(update) = wait(updates.next()) {
        assert_eq!(update.failure, None);
    }
    let files: Vec<_> = fs::read_dir(folder.path()).unwrap().collect();
    let [Ok(file)] = &files[..] else {
        panic!("{files:?}");
    };
    fs::read(file.path()).unwrap()
}

fn spec(record_to: PathBuf) -> OpenSpec {
    let gray = Rgb::new(7, 7, 7);
    OpenSpec {
        spawn: SpawnSpec {
            command: CommandSpec::Args {
                program: "programa".into(),
                args: Vec::new(),
            },
            cwd: std::env::temp_dir(),
            env: Vec::new(),
            size: GridSize::new(40, 10).unwrap(),
            glyph_width: GlyphWidth::Grapheme,
            on_close: ClosePolicy::KillTree,
        },
        cell_px: CellPixels::new(8, 16).unwrap(),
        options: TerminalOptions {
            scrollback_lines: 1000,
            scrollback_max_bytes: None,
            grapheme_clustering: true,
            resize_pulls_scrollback: RESIZE_PULLS_SCROLLBACK,
            kitty_image_storage_limit: 0,
        },
        input: InputConfig::ALL,
        theme: Theme {
            scheme: ColorScheme::Dark,
            colors: TerminalColors {
                foreground: gray,
                background: gray,
                cursor: gray,
                palette: Palette::xterm([gray; 16]),
            },
        },
        record_to: Some(record_to),
        hidden_queries: HiddenQueries::default(),
    }
}

/// Espera a que acabe `future`. Los de `tg-term` no necesitan ningún runtime.
fn wait<T>(future: impl Future<Output = T>) -> T {
    let mut future = pin!(future);
    loop {
        if let Poll::Ready(value) = future
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            return value;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Lanza un programa que escribe eso y sale.
struct Program(Vec<u8>);

impl PtySystem for Program {
    fn spawn(&self, _: SpawnSpec) -> tg_pty::Result<Box<dyn Pty>> {
        Ok(Box::new(Terminal(self.0.clone())))
    }
}

struct Terminal(Vec<u8>);

impl Pty for Terminal {
    fn take_reader(&mut self) -> tg_pty::Result<Box<dyn Read + Send>> {
        Ok(Box::new(Cursor::new(std::mem::take(&mut self.0))))
    }

    fn take_writer(&mut self) -> tg_pty::Result<Box<dyn Write + Send>> {
        Ok(Box::new(io::sink()))
    }

    fn resize(&self, _: GridSize) -> tg_pty::Result<()> {
        Ok(())
    }

    fn try_wait(&mut self) -> tg_pty::Result<Option<ExitStatus>> {
        Ok(Some(ExitStatus::default()))
    }

    fn exit_waiter(&mut self) -> tg_pty::Result<Box<dyn ExitWaiter>> {
        Ok(Box::new(Exited))
    }

    fn pid(&self) -> u32 {
        1
    }

    fn kill(&mut self) -> tg_pty::Result<()> {
        Ok(())
    }

    fn close(&mut self) -> tg_pty::Result<()> {
        Ok(())
    }
}

struct Exited;

impl ExitWaiter for Exited {
    fn wait(self: Box<Self>) -> tg_pty::Result<ExitStatus> {
        Ok(ExitStatus::default())
    }
}

/// Una grabación por dentro. `tg-term` no deja escribir una desde fuera, así que
/// esto sigue la nota 0009, «Decisiones (2026-12-24), segundo cambio», punto 2.
#[derive(Clone)]
pub struct Recording {
    pub version: u32,
    pub records: Vec<Record>,
}

#[derive(Clone)]
pub struct Record {
    kind: u8,
    time: u64,
    content: Vec<u8>,
}

impl Record {
    pub fn is_summary(&self) -> bool {
        self.content.starts_with(b"{\"Summary\":")
    }
}

const MAGIC: &[u8] = b"tgrecord";

impl Recording {
    pub fn new(bytes: &[u8]) -> Self {
        let (magic, mut rest) = bytes.split_at(MAGIC.len());
        assert_eq!(magic, MAGIC);
        let version = u32::from_le_bytes(take(&mut rest));
        let mut records = Vec::new();
        while !rest.is_empty() {
            let [kind] = take(&mut rest);
            let time = u64::from_le_bytes(take(&mut rest));
            let len = u32::from_le_bytes(take(&mut rest));
            let (content, after) = rest.split_at(len as usize);
            rest = after;
            let _sum: [u8; 8] = take(&mut rest);
            records.push(Record {
                kind,
                time,
                content: content.to_vec(),
            });
        }
        let recording = Self { version, records };
        // Si esto no se escribe igual, lo de abajo está mal.
        assert_eq!(recording.bytes(), bytes);
        recording
    }

    /// El archivo, con las sumas que tocan.
    pub fn bytes(&self) -> Vec<u8> {
        let mut bytes = [MAGIC, &self.version.to_le_bytes()].concat();
        let mut sum = 0x9E37_79B9_7F4A_7C15;
        for Record {
            kind,
            time,
            content,
        } in &self.records
        {
            bytes.push(*kind);
            bytes.extend(time.to_le_bytes());
            bytes.extend((content.len() as u32).to_le_bytes());
            bytes.extend(content);
            for word in [u64::from(*kind), *time, content.len() as u64] {
                add_word(&mut sum, word);
            }
            for word in content.chunks(8) {
                let mut padded = [0; 8];
                padded[..word.len()].copy_from_slice(word);
                add_word(&mut sum, u64::from_le_bytes(padded));
            }
            bytes.extend(sum.to_le_bytes());
        }
        bytes
    }

    /// Dónde está el último resumen.
    pub fn last_summary(&self) -> usize {
        self.records.iter().rposition(Record::is_summary).unwrap()
    }

    /// Pone cada registro un segundo después del anterior, empezando en 0.
    pub fn one_per_second(&mut self) {
        for (record, second) in self.records.iter_mut().zip(0..) {
            record.time = second * 1_000_000_000;
        }
    }

    /// Cambia el JSON de un registro.
    pub fn edit(&mut self, record: usize, change: impl FnOnce(&mut Value)) {
        let content = &mut self.records[record].content;
        let mut value = serde_json::from_slice(content).unwrap();
        change(&mut value);
        *content = serde_json::to_vec(&value).unwrap();
    }
}

fn take<const N: usize>(rest: &mut &[u8]) -> [u8; N] {
    let (taken, after) = rest.split_first_chunk().unwrap();
    *rest = after;
    *taken
}

fn add_word(sum: &mut u64, word: u64) {
    *sum = (*sum ^ word).wrapping_mul(0xD6E8_FEB8_6659_FD93);
    *sum ^= *sum >> 32;
}

/// Una carpeta temporal vacía, que se borra al soltarla.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new(label: &str) -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("tg-sessions-{}-{label}-{count}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub fn path(&self) -> PathBuf {
        self.0.clone()
    }

    /// Deja dentro un archivo.
    pub fn write(&self, name: &str, bytes: &[u8]) {
        fs::write(self.0.join(name), bytes).unwrap();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
        // Un test pone un archivo en su lugar.
        let _ = fs::remove_file(&self.0);
    }
}
