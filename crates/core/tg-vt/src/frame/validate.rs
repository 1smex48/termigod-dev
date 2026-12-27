//! La comprobación de las invariantes de un fotograma y su error.

use std::fmt;

use tg_types::GridSize;

use super::{CellWidth, Frame, FrameRow};
use crate::LineBounds;

impl Frame {
    /// Comprueba las invariantes de un fotograma, las siete de [`Frame`].
    ///
    /// Es una pasada por las celdas, sin reservar memoria: en una pantalla de
    /// 200 por 60 son 12.000 celdas. Devuelve la primera que no se cumple.
    pub fn validate(&self) -> Result<(), FrameError> {
        let cols = self.size.cols();
        let rows = self.size.rows();

        if self.full && self.rows.len() != usize::from(rows) {
            return Err(FrameError::RowCount {
                expected: rows,
                found: self.rows.len(),
            });
        }
        let mut previous: Option<u16> = None;
        for (index, row) in self.rows.iter().enumerate() {
            if row.y >= rows {
                return Err(FrameError::RowOutOfGrid { y: row.y, rows });
            }
            let in_order = if self.full {
                usize::from(row.y) == index
            } else {
                previous.is_none_or(|previous| previous < row.y)
            };
            if !in_order {
                return Err(FrameError::RowOrder { index, y: row.y });
            }
            previous = Some(row.y);
            row.validate(cols)?;
        }

        if self.cursor.x >= cols || self.cursor.y >= rows {
            return Err(FrameError::CursorOutOfGrid {
                x: self.cursor.x,
                y: self.cursor.y,
                size: self.size,
            });
        }

        let unknown = self.modes.kitty_keyboard.unknown_bits();
        if unknown != 0 {
            return Err(FrameError::UnknownKittyFlags { bits: unknown });
        }

        let bottom = self.top_line.checked_add(u64::from(rows - 1));
        let lines_fit = self.lines.first <= self.lines.last
            && self.lines.first <= self.top_line
            && bottom.is_some_and(|bottom| bottom <= self.lines.last);
        if !lines_fit {
            return Err(FrameError::LineNumbers {
                top_line: self.top_line,
                lines: self.lines,
                rows,
            });
        }
        Ok(())
    }
}

impl FrameRow {
    /// Las invariantes 2, 3 y 4 de [`Frame`] en esta fila.
    fn validate(&self, cols: u16) -> Result<(), FrameError> {
        let y = self.y;
        if self.cells.len() != usize::from(cols) {
            return Err(FrameError::CellCount {
                y,
                expected: cols,
                found: self.cells.len(),
            });
        }
        // La fila tiene `cols` celdas, así que cada posición cabe en un u16.
        let mut after_wide = false;
        for (x, cell) in (0..cols).zip(&self.cells) {
            if cell.grapheme != 0 {
                match self.grapheme_of(cell) {
                    None => {
                        return Err(FrameError::GraphemeIndex {
                            y,
                            x,
                            index: cell.grapheme,
                            len: self.graphemes.len(),
                        });
                    }
                    Some(grapheme) if !grapheme.starts_with(cell.ch) => {
                        return Err(FrameError::GraphemeMismatch { y, x });
                    }
                    Some(_) => {}
                }
            }
            if cell.link != 0 && self.link_of(cell).is_none() {
                return Err(FrameError::LinkIndex {
                    y,
                    x,
                    index: cell.link,
                    len: self.links.len(),
                });
            }
            let unknown = cell.attrs.unknown_bits();
            if unknown != 0 {
                return Err(FrameError::UnknownAttrs {
                    y,
                    x,
                    bits: unknown,
                });
            }
            let is_tail = cell.width == CellWidth::SpacerTail;
            if after_wide && !is_tail {
                return Err(FrameError::WideWithoutTail { y, x: x - 1 });
            }
            if is_tail && !after_wide {
                return Err(FrameError::TailWithoutWide { y, x });
            }
            after_wide = cell.width == CellWidth::Wide;
        }
        if after_wide {
            return Err(FrameError::WideWithoutTail { y, x: cols - 1 });
        }
        Ok(())
    }
}

/// Por qué un fotograma no está bien formado, o por qué no se pudo aplicar
/// uno parcial sobre otro.
///
/// Cada variante dice qué invariante de [`Frame`] se rompió y dónde. `y` es
/// la fila y `x` la columna, contando desde 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameError {
    /// Un fotograma completo no trae tantas filas como dice su tamaño.
    RowCount {
        /// Las filas que dice el tamaño.
        expected: u16,
        /// Las que trae.
        found: usize,
    },
    /// Las filas no van en orden: en un fotograma completo, la del puesto
    /// `index` tiene que llevar `y == index`; en uno parcial, cada `y` tiene
    /// que ser mayor que el anterior.
    RowOrder {
        /// El puesto de la fila en el fotograma.
        index: usize,
        /// El `y` que lleva.
        y: u16,
    },
    /// Una fila cae fuera de la pantalla.
    RowOutOfGrid {
        /// El `y` de la fila.
        y: u16,
        /// Las filas de la pantalla.
        rows: u16,
    },
    /// Una fila no trae tantas celdas como columnas.
    CellCount {
        /// La fila.
        y: u16,
        /// Las columnas que dice el tamaño.
        expected: u16,
        /// Las celdas que trae.
        found: usize,
    },
    /// Una celda nombra un grafema que no está en la tabla de su fila.
    GraphemeIndex {
        /// La fila.
        y: u16,
        /// La columna.
        x: u16,
        /// El índice de la celda, que cuenta desde 1.
        index: u16,
        /// Las entradas que tiene la tabla.
        len: usize,
    },
    /// El grafema de una celda no empieza por su `ch`.
    GraphemeMismatch {
        /// La fila.
        y: u16,
        /// La columna.
        x: u16,
    },
    /// Una celda nombra un enlace que no está en la tabla de su fila.
    LinkIndex {
        /// La fila.
        y: u16,
        /// La columna.
        x: u16,
        /// El índice de la celda, que cuenta desde 1.
        index: u16,
        /// Las entradas que tiene la tabla.
        len: usize,
    },
    /// Los atributos de una celda llevan bits que no son de ninguno.
    UnknownAttrs {
        /// La fila.
        y: u16,
        /// La columna.
        x: u16,
        /// Los bits que sobran.
        bits: u16,
    },
    /// Una celda ancha no va seguida de su segunda mitad.
    WideWithoutTail {
        /// La fila.
        y: u16,
        /// La columna de la celda ancha.
        x: u16,
    },
    /// La segunda mitad de un carácter ancho no va detrás de una celda ancha.
    TailWithoutWide {
        /// La fila.
        y: u16,
        /// La columna de la segunda mitad.
        x: u16,
    },
    /// El cursor está fuera de la pantalla.
    CursorOutOfGrid {
        /// La columna del cursor.
        x: u16,
        /// La fila del cursor.
        y: u16,
        /// El tamaño de la pantalla.
        size: GridSize,
    },
    /// Los flags del teclado kitty llevan bits que no son de ninguno.
    UnknownKittyFlags {
        /// Los bits que sobran.
        bits: u8,
    },
    /// Las filas de la pantalla no caen dentro de las líneas conservadas, o
    /// la primera línea conservada es posterior a la última.
    LineNumbers {
        /// La línea de la fila 0.
        top_line: u64,
        /// Las líneas conservadas.
        lines: LineBounds,
        /// Las filas de la pantalla.
        rows: u16,
    },
    /// Se quiso aplicar un fotograma parcial sobre otro que no es completo.
    PartialBase,
    /// Se quiso aplicar un fotograma parcial sobre otro de distinto tamaño.
    SizeMismatch {
        /// El tamaño del fotograma que se tenía.
        base: GridSize,
        /// El tamaño del parcial.
        update: GridSize,
    },
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let prefix = match self {
            Self::PartialBase | Self::SizeMismatch { .. } => "no se puede aplicar el fotograma: ",
            _ => "fotograma mal formado: ",
        };
        f.write_str(prefix)?;
        match *self {
            Self::RowCount { expected, found } => write!(
                f,
                "es completo y trae {found} filas, cuando su tamaño dice {expected}"
            ),
            Self::RowOrder { index, y } => write!(
                f,
                "la fila que ocupa el puesto {index} lleva `y` = {y}; las filas van en \
                 orden creciente y sin repetirse, y en un fotograma completo, todas y \
                 desde la 0"
            ),
            Self::RowOutOfGrid { y, rows } => write!(
                f,
                "trae la fila {y}, y la pantalla tiene {rows} (de la 0 a la {})",
                rows.saturating_sub(1)
            ),
            Self::CellCount { y, expected, found } => write!(
                f,
                "la fila {y} trae {found} celdas, cuando su tamaño dice {expected} columnas"
            ),
            Self::GraphemeIndex { y, x, index, len } => write!(
                f,
                "la celda de la fila {y}, columna {x}, nombra el grafema {index}, y la \
                 tabla de su fila tiene {len}"
            ),
            Self::GraphemeMismatch { y, x } => write!(
                f,
                "el grafema de la celda de la fila {y}, columna {x}, no empieza por el \
                 `ch` de la celda"
            ),
            Self::LinkIndex { y, x, index, len } => write!(
                f,
                "la celda de la fila {y}, columna {x}, nombra el enlace {index}, y la \
                 tabla de su fila tiene {len}"
            ),
            Self::UnknownAttrs { y, x, bits } => write!(
                f,
                "los atributos de la celda de la fila {y}, columna {x}, llevan bits que \
                 no son de ninguno ({bits:#06x})"
            ),
            Self::WideWithoutTail { y, x } => write!(
                f,
                "la celda ancha de la fila {y}, columna {x}, no va seguida de su segunda \
                 mitad"
            ),
            Self::TailWithoutWide { y, x } => write!(
                f,
                "la celda de la fila {y}, columna {x}, es la segunda mitad de un \
                 carácter ancho y no tiene delante la primera"
            ),
            Self::CursorOutOfGrid { x, y, size } => write!(
                f,
                "el cursor está en la fila {y}, columna {x}, fuera de una pantalla de \
                 {size}"
            ),
            Self::UnknownKittyFlags { bits } => write!(
                f,
                "los flags del teclado kitty llevan bits que no son de ninguno \
                 ({bits:#04x})"
            ),
            Self::LineNumbers {
                top_line,
                lines,
                rows,
            } => write!(
                f,
                "una pantalla de {rows} filas que empieza en la línea {top_line} no \
                 cabe en las líneas conservadas, de la {} a la {}",
                lines.first, lines.last
            ),
            Self::PartialBase => write!(
                f,
                "un fotograma parcial solo se aplica sobre uno completo, y el que se \
                 tenía no lo es"
            ),
            Self::SizeMismatch { base, update } => write!(
                f,
                "un fotograma parcial de {update} no se aplica sobre uno de {base}; \
                 tras un cambio de tamaño, el fotograma tiene que ser completo"
            ),
        }
    }
}

impl std::error::Error for FrameError {}
