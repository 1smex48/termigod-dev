//! Lo que comparten los tests: cómo se crea el backend y cómo se usa.

use tg_testkit::{CELL_PX, CORPUS_INPUT, CORPUS_OPTIONS};
use tg_vt::{Frame, GridSize, InputConfig, SnapshotKind, TerminalBackend, TerminalOptions};
use tg_vt_ghostty::GhosttyBackend;

/// Un backend con las opciones y la regla de entrada del corpus.
pub fn corpus_backend(size: GridSize) -> tg_vt::Result<Box<dyn TerminalBackend>> {
    backend_with(size, CORPUS_OPTIONS, CORPUS_INPUT)
}

/// Un backend con las opciones `options` y la regla de entrada `input`.
pub fn backend_with(
    size: GridSize,
    options: TerminalOptions,
    input: InputConfig,
) -> tg_vt::Result<Box<dyn TerminalBackend>> {
    Ok(Box::new(GhosttyBackend::new(size, options, input)?))
}

/// Un tamaño de rejilla.
pub fn size(cols: u16, rows: u16) -> GridSize {
    GridSize::new(cols, rows).unwrap()
}

/// Un backend del corpus de `cols` por `rows`, ya con su primer `resize`,
/// como lo usa la app.
pub fn ready(cols: u16, rows: u16) -> GhosttyBackend {
    let size = size(cols, rows);
    let mut backend = GhosttyBackend::new(size, CORPUS_OPTIONS, CORPUS_INPUT).unwrap();
    backend.resize(size, CELL_PX).unwrap();
    backend
}

/// Da `bytes` al backend y devuelve las respuestas.
pub fn feed(backend: &mut dyn TerminalBackend, bytes: &[u8]) -> Vec<u8> {
    let mut replies = Vec::new();
    backend.feed(bytes, &mut replies).unwrap();
    replies
}

/// Un fotograma completo, comprobado.
pub fn full(backend: &mut dyn TerminalBackend) -> Frame {
    let frame = backend.snapshot(SnapshotKind::Full).unwrap();
    frame.validate().unwrap();
    frame
}

/// El texto de la fila `y`, sin los espacios del final.
pub fn row_text(frame: &Frame, y: usize) -> String {
    frame.rows[y].text().trim_end().to_owned()
}
