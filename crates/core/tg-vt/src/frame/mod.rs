//! El fotograma: lo que la vista necesita para pintar un terminal, como datos
//! planos.
//!
//! Un [`Frame`] no lleva ningún tipo de ningún núcleo de terminal, y todo lo
//! que tiene dentro se serializa con `serde` en los dos sentidos: en el
//! hito 4 cruzará la frontera de un proceso. Las derivaciones son las
//! sencillas de `serde` (sin campos omitidos ni enumeraciones sin etiqueta),
//! para que valga también un formato binario que no se describa a sí mismo.
//!
//! Qué tiene que cumplir un fotograma, y quién lo garantiza, está en
//! [`Frame`], apartado «Invariantes».

mod cell;
mod modes;
mod validate;

#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};
use tg_types::GridSize;

pub use cell::{Cell, CellAttrs, CellWidth, Color, Underline};
pub use modes::{KittyKeyboardFlags, Modes, MouseTracking};
pub use validate::FrameError;

use crate::LineBounds;

/// Un fotograma del terminal: las filas que se ven, el cursor, los modos y
/// dónde cae lo que se ve dentro del historial.
///
/// Lo devuelve [`TerminalBackend::snapshot`](crate::TerminalBackend::snapshot).
/// Lo que se ve es la pantalla, salvo que se haya movido por el historial con
/// [`TerminalBackend::scroll`](crate::TerminalBackend::scroll). Abajo y en el
/// resto de este módulo, «la pantalla» es lo que se ve, esté donde esté.
/// Puede ser **completo** ([`full`](Self::full)), con todas las filas de la
/// pantalla, o **parcial**, con solo las que cambiaron desde el fotograma
/// anterior. Todo lo que no son filas (cursor, modos, título, líneas) viaja
/// entero en los dos casos. Quien pinta guarda el último fotograma completo
/// y le va aplicando los parciales con [`apply`](Self::apply).
///
/// # Invariantes
///
/// Un fotograma bien formado cumple todo esto:
///
/// 1. Si es completo, trae tantas filas como dice `size`, en orden y sin
///    saltos: la fila que ocupa el puesto `i` lleva `y == i`. Si es parcial,
///    sus filas van en orden creciente de `y`, sin repetirse, y todas caen
///    dentro de la pantalla.
/// 2. Cada fila trae tantas celdas como columnas dice `size`.
/// 3. En cada celda, `grapheme` y `link` valen 0 o apuntan a una entrada que
///    existe en las tablas de su fila; el grafema apuntado empieza por el
///    `ch` de la celda; y `attrs` no lleva bits desconocidos.
/// 4. Una celda [`CellWidth::Wide`] va seguida, en su misma fila, de una
///    [`CellWidth::SpacerTail`], y toda `SpacerTail` va detrás de una `Wide`.
///    Dónde cae una [`CellWidth::SpacerHead`] no es una invariante y no se
///    comprueba: quien pinta la trata como una celda vacía, esté donde esté.
/// 5. El cursor está dentro de la pantalla.
/// 6. `modes.kitty_keyboard` no lleva bits desconocidos.
/// 7. `lines.first <= lines.last`, y las filas de la pantalla caen dentro de
///    lo conservado: `lines.first <= top_line` y
///    `top_line + filas - 1 <= lines.last`.
///
/// **Quién las garantiza:** el backend que construye el fotograma. Si su
/// núcleo le da algo que las rompe, lo arregla él antes de entregarlo. Quien
/// recibe un fotograma de un backend puede indexar con ellas sin comprobar
/// nada.
///
/// **Cómo se comprueban:** [`validate`](Self::validate) las recorre todas en
/// una pasada por las celdas. Deserializar **no** valida: quien lea un
/// fotograma de fuera de su proceso llama a `validate` antes de fiarse. Las
/// funciones del contrato común (módulo `contract`, tras la feature
/// `contract`) validan cada fotograma que les da un backend, así que los
/// tests de cada backend lo comprueban.
///
/// ```
/// use tg_vt::{Frame, GridSize};
///
/// let frame = Frame::blank(GridSize::new(80, 24)?);
/// assert!(frame.full);
/// assert_eq!(frame.rows.len(), 24);
/// assert!(frame.validate().is_ok());
/// # Ok::<(), tg_vt::GridSizeError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frame {
    /// Columnas y filas de la pantalla.
    pub size: GridSize,
    /// `true`: [`rows`](Self::rows) trae todas las filas de la pantalla.
    /// `false`: solo las que cambiaron desde el fotograma anterior.
    pub full: bool,
    /// Las filas.
    pub rows: Vec<FrameRow>,
    /// El cursor.
    pub cursor: Cursor,
    /// Los modos del terminal que importan fuera del núcleo. Incluyen
    /// win32-input-mode (`?9001`) y el teclado kitty.
    pub modes: Modes,
    /// Hay una retención de salida sincronizada (modo 2026) sin vencer: el
    /// programa pidió que no se pinte hasta que termine, y el backend no
    /// entrega filas nuevas mientras dure. Lo que dice el fotograma, salvo
    /// los modos, es lo del último que entregó (ver
    /// [`TerminalBackend::snapshot`](crate::TerminalBackend::snapshot)).
    /// Si está puesto, también lo está
    /// [`Modes::sync_output`](crate::Modes::sync_output).
    pub sync_held: bool,
    /// El título que puso el programa (OSC 0 u OSC 2). Vacío si no ha puesto
    /// ninguno o lo quitó.
    pub title: String,
    /// La línea, con la numeración absoluta de [`LineBounds`], que ocupa la
    /// fila 0 de lo que se ve. Con ella una línea absoluta se convierte en
    /// fila: `fila = línea - top_line`.
    pub top_line: u64,
    /// Primera y última línea que conserva el terminal, se vean o no.
    ///
    /// Con ellas y con `top_line` se pinta una barra de desplazamiento: de
    /// todas las líneas, [`history_lines`](Self::history_lines) quedan por
    /// encima de lo que se ve y [`lines_below`](Self::lines_below), por
    /// debajo.
    pub lines: LineBounds,
}

impl Frame {
    /// Un fotograma completo de un terminal recién creado de ese tamaño:
    /// todas las celdas vacías, el cursor arriba a la izquierda y visible,
    /// ningún modo, sin título y sin historial.
    pub fn blank(size: GridSize) -> Self {
        Self {
            size,
            full: true,
            rows: (0..size.rows())
                .map(|y| FrameRow::blank(y, size.cols()))
                .collect(),
            cursor: Cursor {
                x: 0,
                y: 0,
                visible: true,
                shape: CursorShape::Block,
                blinking: false,
            },
            modes: Modes::default(),
            sync_held: false,
            title: String::new(),
            top_line: 0,
            lines: LineBounds {
                first: 0,
                last: u64::from(size.rows() - 1),
            },
        }
    }

    /// Cuántas líneas de historial hay por encima de lo que se ve.
    pub const fn history_lines(&self) -> u64 {
        self.top_line.saturating_sub(self.lines.first)
    }

    /// Cuántas líneas hay por debajo de lo que se ve. Con 0 se está abajo: se
    /// ve la pantalla, y se mueve con lo que escribe el programa.
    pub const fn lines_below(&self) -> u64 {
        // La última línea es siempre la fila de abajo de la pantalla.
        let after = self.top_line.saturating_add(self.size.rows() as u64);
        self.lines.last.saturating_add(1).saturating_sub(after)
    }

    /// Aplica `update`, el fotograma siguiente a este, y deja en `self` el
    /// estado completo de la pantalla.
    ///
    /// Si `update` es completo, lo sustituye todo. Si es parcial, sustituye
    /// las filas que trae y todo lo que no son filas (cursor, modos,
    /// retención, título y líneas).
    ///
    /// Falla, sin cambiar nada, si `update` es parcial y no se puede aplicar
    /// aquí: `self` no es un fotograma completo, los tamaños no coinciden o
    /// una fila cae fuera. No valida lo demás: para eso está
    /// [`validate`](Self::validate).
    pub fn apply(&mut self, update: Frame) -> Result<(), FrameError> {
        if update.full {
            *self = update;
            return Ok(());
        }
        if !self.full {
            return Err(FrameError::PartialBase);
        }
        if update.size != self.size {
            return Err(FrameError::SizeMismatch {
                base: self.size,
                update: update.size,
            });
        }
        if let Some(row) = update
            .rows
            .iter()
            .find(|row| usize::from(row.y) >= self.rows.len())
        {
            return Err(FrameError::RowOutOfGrid {
                y: row.y,
                rows: self.size.rows(),
            });
        }
        for row in update.rows {
            if let Some(slot) = self.rows.get_mut(usize::from(row.y)) {
                *slot = row;
            }
        }
        self.cursor = update.cursor;
        self.modes = update.modes;
        self.sync_held = update.sync_held;
        self.title = update.title;
        self.top_line = update.top_line;
        self.lines = update.lines;
        Ok(())
    }
}

/// Una fila de la pantalla, con las tablas de lo que no cabe en sus celdas.
///
/// Las tablas son de la fila y no del fotograma, para que cada fila se baste
/// sola: aplicar un fotograma parcial es cambiar filas enteras, sin rehacer
/// índices. Un enlace que ocupa varias filas repite su dirección en cada una.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameRow {
    /// Fila dentro de la pantalla, con la 0 arriba.
    pub y: u16,
    /// La línea no acaba aquí: sigue en la fila de abajo porque no cabía
    /// (ajuste automático). Al copiar texto, las dos filas van seguidas, sin
    /// salto de línea entre ellas.
    pub wrapped: bool,
    /// Las celdas, de izquierda a derecha: tantas como columnas.
    pub cells: Vec<Cell>,
    /// Los grafemas de más de un punto de código de esta fila, enteros (el
    /// primer punto de código incluido). Las celdas los nombran con
    /// [`Cell::grapheme`].
    pub graphemes: Vec<String>,
    /// Las direcciones de los enlaces (OSC 8) de esta fila. Las celdas las
    /// nombran con [`Cell::link`].
    pub links: Vec<String>,
}

impl FrameRow {
    /// Una fila vacía de `cols` columnas, en la posición `y`.
    pub fn blank(y: u16, cols: u16) -> Self {
        Self {
            y,
            wrapped: false,
            cells: vec![Cell::BLANK; usize::from(cols)],
            graphemes: Vec::new(),
            links: Vec::new(),
        }
    }

    /// El grafema completo de `cell`, si tiene más de un punto de código.
    ///
    /// `None` si el texto de la celda es solo su `ch`, o si su índice no
    /// existe en esta fila. `cell` tiene que ser una celda de esta fila.
    pub fn grapheme_of(&self, cell: &Cell) -> Option<&str> {
        lookup(&self.graphemes, cell.grapheme)
    }

    /// La dirección del enlace de `cell`, si es parte de uno.
    ///
    /// `None` si la celda no tiene enlace, o si su índice no existe en esta
    /// fila. `cell` tiene que ser una celda de esta fila.
    pub fn link_of(&self, cell: &Cell) -> Option<&str> {
        lookup(&self.links, cell.link)
    }

    /// El texto de la fila: el de cada celda, de izquierda a derecha, con
    /// sus grafemas enteros. Las celdas de relleno de los caracteres anchos
    /// no añaden nada, y las vacías añaden su espacio: no se recorta el
    /// final.
    pub fn text(&self) -> String {
        let mut text = String::with_capacity(self.cells.len());
        for cell in &self.cells {
            match cell.width {
                CellWidth::SpacerTail | CellWidth::SpacerHead => {}
                CellWidth::Narrow | CellWidth::Wide => match self.grapheme_of(cell) {
                    Some(grapheme) => text.push_str(grapheme),
                    None => text.push(cell.ch),
                },
            }
        }
        text
    }
}

/// La entrada de `table` que nombra `index`, que cuenta desde 1 y vale 0
/// cuando no nombra ninguna.
fn lookup(table: &[String], index: u16) -> Option<&str> {
    let position = usize::from(index.checked_sub(1)?);
    table.get(position).map(String::as_str)
}

/// El cursor del terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Cursor {
    /// Columna, con la 0 a la izquierda.
    pub x: u16,
    /// Fila de la pantalla, con la 0 arriba.
    pub y: u16,
    /// El programa quiere que se vea (`?25`). Si es `false`, no se pinta.
    pub visible: bool,
    /// La forma que pidió el programa.
    pub shape: CursorShape,
    /// Parpadea, porque es el de serie o porque lo pidió el programa. Si lo
    /// hace de verdad lo decide la vista, con el ajuste del usuario.
    pub blinking: bool,
}

/// Forma del cursor (DECSCUSR). Que se pinte hueco cuando la ventana no
/// tiene el foco es cosa de la vista.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum CursorShape {
    /// Un bloque que cubre la celda.
    #[default]
    Block,
    /// Una barra vertical a la izquierda de la celda.
    Bar,
    /// Una raya bajo la celda.
    Underline,
}
