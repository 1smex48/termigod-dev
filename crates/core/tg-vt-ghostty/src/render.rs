//! Lectura de la pantalla desde un estado de render de libghostty-vt: filas,
//! celdas y cursor, ya convertidos a los tipos de `tg-vt`.
//!
//! La conversión de celdas y estilos viene de
//! `spikes/s3-vt/src/ghostty/mod.rs:499-794`, del prototipo S3, con estos
//! cambios: cada código de resultado se comprueba; las celdas de relleno
//! guardan su anchura (`SpacerTail` y `SpacerHead`) en vez de un número; el
//! grafema se lee entero aunque pase de 16 puntos de código; y los
//! atributos, el subrayado y su color salen todos, no solo los que pintaba el
//! prototipo.

use std::ptr;

use tg_vt::{Cell, CellAttrs, CellWidth, Color, Cursor, CursorShape, FrameRow, Underline};

use crate::check::{check, check_value};
use crate::ffi;
use crate::handles::{RenderStateHandle, RowCellsHandle, RowIteratorHandle, TerminalHandle};
use crate::sink::terminal_get;

/// Recorre las filas del estado de render y llama a `visit` con cada una que
/// haya que leer: todas si `all` o si la biblioteca dice que cambió todo, y
/// si no, solo las que marca como cambiadas.
pub(crate) fn read_rows(
    render: &RenderStateHandle,
    rows_iter: &RowIteratorHandle,
    cells: &RowCellsHandle,
    terminal: &TerminalHandle,
    cols: u16,
    all: bool,
    mut visit: impl FnMut(FrameRow),
) -> tg_vt::Result<()> {
    let mut dirty = ffi::RENDER_DIRTY_FALSE;
    // SAFETY: el estado de render está vivo y `dirty` es del tipo que dice la
    // cabecera para `GHOSTTY_RENDER_STATE_DATA_DIRTY`.
    let code = unsafe {
        ffi::ghostty_render_state_get(
            render.raw(),
            ffi::RENDER_DATA_DIRTY,
            ptr::from_mut(&mut dirty).cast(),
        )
    };
    check(code, "leer si cambió la pantalla")?;
    let read_all = all || dirty == ffi::RENDER_DIRTY_FULL;

    let mut iterator = rows_iter.raw();
    // SAFETY: el estado de render está vivo; la biblioteca prepara el
    // iterador ya creado, al que apunta `iterator`.
    let code = unsafe {
        ffi::ghostty_render_state_get(
            render.raw(),
            ffi::RENDER_DATA_ROW_ITERATOR,
            ptr::from_mut(&mut iterator).cast(),
        )
    };
    check(code, "recorrer las filas")?;

    let mut y = 0u16;
    // SAFETY: el iterador se acaba de preparar con un estado de render que no
    // se toca hasta acabar el recorrido.
    while unsafe { ffi::ghostty_render_state_row_iterator_next(iterator) } {
        let mut row_dirty = false;
        if !read_all {
            // SAFETY: el iterador está parado en una fila; la salida es un
            // `bool`, como dice la cabecera.
            let code = unsafe {
                ffi::ghostty_render_state_row_get(
                    iterator,
                    ffi::RENDER_ROW_DATA_DIRTY,
                    ptr::from_mut(&mut row_dirty).cast(),
                )
            };
            check(code, "leer si cambió una fila")?;
        }
        if read_all || row_dirty {
            visit(read_row(iterator, cells, terminal, y, cols)?);
        }
        y = y.saturating_add(1);
    }
    Ok(())
}

/// Lee la fila en la que está parado el iterador.
fn read_row(
    iterator: ffi::RowIterator,
    cells: &RowCellsHandle,
    terminal: &TerminalHandle,
    y: u16,
    cols: u16,
) -> tg_vt::Result<FrameRow> {
    let mut raw_row: ffi::RawRow = 0;
    // SAFETY: el iterador está parado en una fila; la salida es un
    // `GhosttyRow`.
    let code = unsafe {
        ffi::ghostty_render_state_row_get(
            iterator,
            ffi::RENDER_ROW_DATA_RAW,
            ptr::from_mut(&mut raw_row).cast(),
        )
    };
    check(code, "leer una fila")?;
    let wrapped = row_get(
        raw_row,
        ffi::ROW_DATA_WRAP,
        "leer si una fila sigue en la siguiente",
    )?;

    let mut row_cells = cells.raw();
    // SAFETY: la biblioteca prepara el iterador de celdas ya creado, al que
    // apunta `row_cells`, con las celdas de la fila actual.
    let code = unsafe {
        ffi::ghostty_render_state_row_get(
            iterator,
            ffi::RENDER_ROW_DATA_CELLS,
            ptr::from_mut(&mut row_cells).cast(),
        )
    };
    check(code, "leer las celdas de una fila")?;

    let mut row = FrameRow {
        y,
        wrapped,
        cells: Vec::with_capacity(usize::from(cols)),
        graphemes: Vec::new(),
        links: Vec::new(),
    };
    let mut has_wide = false;
    let mut x = 0u16;
    // SAFETY: recorrido de las celdas de la fila actual.
    while unsafe { ffi::ghostty_render_state_row_cells_next(row_cells) } {
        if x >= cols {
            break;
        }
        let cell = read_cell(row_cells, terminal, x, y, &mut row)?;
        has_wide |= matches!(cell.width, CellWidth::Wide | CellWidth::SpacerTail);
        row.cells.push(cell);
        x += 1;
    }
    // El fotograma pide tantas celdas como columnas.
    row.cells.resize(usize::from(cols), Cell::BLANK);
    if has_wide {
        mend_halves(&mut row.cells);
    }
    Ok(row)
}

/// Quita las mitades sueltas de un carácter ancho, que un fotograma no puede llevar. La
/// biblioteca las deja al borrar un carácter con una mitad protegida (`ESC V`) y la
/// otra no (medido). La primera se queda como una celda normal con su carácter, que es
/// lo que dice el texto del terminal, y la segunda, en blanco.
fn mend_halves(cells: &mut [Cell]) {
    for x in 0..cells.len() {
        let is = |at: Option<usize>, width| {
            at.and_then(|at| cells.get(at))
                .is_some_and(|cell| cell.width == width)
        };
        let alone = (is(Some(x), CellWidth::Wide) && !is(Some(x + 1), CellWidth::SpacerTail))
            || (is(Some(x), CellWidth::SpacerTail) && !is(x.checked_sub(1), CellWidth::Wide));
        if alone && let Some(cell) = cells.get_mut(x) {
            cell.width = CellWidth::Narrow;
        }
    }
}

/// Lee la celda en la que está parado el iterador de celdas.
fn read_cell(
    row_cells: ffi::RowCells,
    terminal: &TerminalHandle,
    x: u16,
    y: u16,
    row: &mut FrameRow,
) -> tg_vt::Result<Cell> {
    let mut raw: ffi::RawCell = 0;
    // SAFETY: el iterador de celdas está parado en una celda; la salida es un
    // `GhosttyCell`.
    let code = unsafe {
        ffi::ghostty_render_state_row_cells_get(
            row_cells,
            ffi::RENDER_CELLS_DATA_RAW,
            ptr::from_mut(&mut raw).cast(),
        )
    };
    check(code, "leer una celda")?;

    let codepoint: u32 = cell_get(
        raw,
        ffi::CELL_DATA_CODEPOINT,
        "leer el carácter de una celda",
    )?;
    let content: i32 = cell_get(raw, ffi::CELL_DATA_CONTENT_TAG, "leer qué lleva una celda")?;
    let wide: i32 = cell_get(raw, ffi::CELL_DATA_WIDE, "leer la anchura de una celda")?;
    let has_styling: bool = cell_get(
        raw,
        ffi::CELL_DATA_HAS_STYLING,
        "leer si una celda tiene estilo",
    )?;
    let has_link: bool = cell_get(
        raw,
        ffi::CELL_DATA_HAS_HYPERLINK,
        "leer si una celda es un enlace",
    )?;

    let mut cell = Cell::BLANK;
    cell.width = match wide {
        ffi::CELL_WIDE_WIDE => CellWidth::Wide,
        ffi::CELL_WIDE_SPACER_TAIL => CellWidth::SpacerTail,
        ffi::CELL_WIDE_SPACER_HEAD => CellWidth::SpacerHead,
        _ => CellWidth::Narrow,
    };

    if has_styling {
        let mut style = ffi::Style::default();
        // SAFETY: la salida es un `GhosttyStyle`.
        let code = unsafe {
            ffi::ghostty_render_state_row_cells_get(
                row_cells,
                ffi::RENDER_CELLS_DATA_STYLE,
                ptr::from_mut(&mut style).cast(),
            )
        };
        check(code, "leer el estilo de una celda")?;
        apply_style(&mut cell, &style);
    }

    match content {
        ffi::CELL_CONTENT_BG_COLOR_PALETTE => {
            let index: u8 = cell_get(
                raw,
                ffi::CELL_DATA_COLOR_PALETTE,
                "leer el fondo de una celda",
            )?;
            cell.bg = Color::Indexed(index);
        }
        ffi::CELL_CONTENT_BG_COLOR_RGB => {
            let rgb: ffi::ColorRgb =
                cell_get(raw, ffi::CELL_DATA_COLOR_RGB, "leer el fondo de una celda")?;
            cell.bg = Color::Rgb(rgb.r, rgb.g, rgb.b);
        }
        tag => {
            let text_cell = matches!(cell.width, CellWidth::Narrow | CellWidth::Wide);
            if text_cell && let Some(ch) = char::from_u32(codepoint).filter(|&ch| ch != '\0') {
                cell.ch = ch;
                if tag == ffi::CELL_CONTENT_CODEPOINT_GRAPHEME {
                    let grapheme = read_grapheme(row_cells)?;
                    if grapheme.chars().nth(1).is_some() && grapheme.starts_with(ch) {
                        cell.grapheme = intern(&mut row.graphemes, grapheme);
                    }
                }
            }
        }
    }

    if has_link && let Some(uri) = hyperlink_at(terminal, x, y)? {
        cell.link = intern(&mut row.links, uri);
    }
    Ok(cell)
}

/// Lee un dato de una celda cruda.
pub(crate) fn cell_get<T: Default>(
    raw: ffi::RawCell,
    data: i32,
    operation: &str,
) -> tg_vt::Result<T> {
    let mut out = T::default();
    // SAFETY: quien llama pide para cada dato el tipo que dice la cabecera;
    // `ghostty_cell_get` solo lee el valor de 64 bits.
    let code = unsafe { ffi::ghostty_cell_get(raw, data, ptr::from_mut(&mut out).cast()) };
    check(code, operation)?;
    Ok(out)
}

/// Un dato de sí o no de una fila.
pub(crate) fn row_get(raw: ffi::RawRow, data: i32, operation: &str) -> tg_vt::Result<bool> {
    let mut out = false;
    // SAFETY: `raw` es un valor que ha dado la biblioteca, y quien llama solo
    // pide datos que son un `bool`.
    let code = unsafe { ffi::ghostty_row_get(raw, data, ptr::from_mut(&mut out).cast()) };
    check(code, operation)?;
    Ok(out)
}

/// El grafema entero de la celda actual, con su primer punto de código.
fn read_grapheme(row_cells: ffi::RowCells) -> tg_vt::Result<String> {
    let mut codepoints = vec![0u32; 16];
    loop {
        let mut buffer = ffi::CodepointBuffer {
            ptr: codepoints.as_mut_ptr(),
            cap: codepoints.len(),
            len: 0,
        };
        // SAFETY: el búfer tiene `cap` puntos de código y la biblioteca no
        // escribe más.
        let code = unsafe {
            ffi::ghostty_render_state_row_cells_get(
                row_cells,
                ffi::RENDER_CELLS_DATA_GRAPHEMES_BUF,
                ptr::from_mut(&mut buffer).cast(),
            )
        };
        if code == ffi::OUT_OF_SPACE && buffer.len > codepoints.len() {
            codepoints.resize(buffer.len, 0);
            continue;
        }
        check(code, "leer el grafema de una celda")?;
        let len = buffer.len.min(codepoints.len());
        return Ok(codepoints
            .iter()
            .take(len)
            .filter_map(|&codepoint| char::from_u32(codepoint))
            .collect());
    }
}

/// La dirección del enlace (OSC 8) de la celda `(x, y)` de la pantalla.
fn hyperlink_at(terminal: &TerminalHandle, x: u16, y: u16) -> tg_vt::Result<Option<String>> {
    let mut grid_ref = ffi::GridRef::ZERO;
    let point = ffi::Point::new(ffi::POINT_TAG_VIEWPORT, x, u32::from(y));
    // SAFETY: la terminal está viva; la referencia se usa enseguida, sin
    // tocar la terminal entre medias.
    let code = unsafe { ffi::ghostty_terminal_grid_ref(terminal.raw(), point, &mut grid_ref) };
    if !check_value(code, "buscar la celda de un enlace")? {
        return Ok(None);
    }
    let mut buffer = vec![0u8; 256];
    loop {
        let mut written = 0usize;
        // SAFETY: el búfer tiene el tamaño que se declara; la referencia es
        // de esta misma llamada.
        let code = unsafe {
            ffi::ghostty_grid_ref_hyperlink_uri(
                &grid_ref,
                buffer.as_mut_ptr(),
                buffer.len(),
                &mut written,
            )
        };
        if code == ffi::OUT_OF_SPACE && written > buffer.len() {
            buffer.resize(written, 0);
            continue;
        }
        if !check_value(code, "leer la dirección de un enlace")? || written == 0 {
            return Ok(None);
        }
        buffer.truncate(written);
        return Ok(Some(String::from_utf8_lossy(&buffer).into_owned()));
    }
}

/// El puesto de `text` en `table`, contando desde 1; lo añade si no está.
fn intern(table: &mut Vec<String>, text: String) -> u16 {
    let index = match table.iter().position(|entry| *entry == text) {
        Some(index) => index,
        None => {
            table.push(text);
            table.len() - 1
        }
    };
    u16::try_from(index + 1).unwrap_or(0)
}

fn convert_color(color: ffi::StyleColor) -> Color {
    match color.tag {
        ffi::STYLE_COLOR_PALETTE => Color::Indexed(color.value[0]),
        ffi::STYLE_COLOR_RGB => Color::Rgb(color.value[0], color.value[1], color.value[2]),
        _ => Color::Default,
    }
}

/// Pone en `cell` los colores, los atributos y el subrayado de `style`.
pub(crate) fn apply_style(cell: &mut Cell, style: &ffi::Style) {
    cell.fg = convert_color(style.fg_color);
    cell.bg = convert_color(style.bg_color);
    cell.underline_color = convert_color(style.underline_color);
    let mut attrs = CellAttrs::NONE;
    for (flag, attr) in [
        (ffi::STYLE_FLAG_BOLD, CellAttrs::BOLD),
        (ffi::STYLE_FLAG_ITALIC, CellAttrs::ITALIC),
        (ffi::STYLE_FLAG_FAINT, CellAttrs::FAINT),
        (ffi::STYLE_FLAG_BLINK, CellAttrs::BLINK),
        (ffi::STYLE_FLAG_INVERSE, CellAttrs::INVERSE),
        (ffi::STYLE_FLAG_INVISIBLE, CellAttrs::INVISIBLE),
        (ffi::STYLE_FLAG_STRIKETHROUGH, CellAttrs::STRIKETHROUGH),
        (ffi::STYLE_FLAG_OVERLINE, CellAttrs::OVERLINE),
    ] {
        if style.flags & flag != 0 {
            attrs = attrs | attr;
        }
    }
    cell.attrs = attrs;
    cell.underline = match (style.flags & ffi::STYLE_UNDERLINE_MASK) >> ffi::STYLE_UNDERLINE_SHIFT {
        0 => Underline::None,
        ffi::SGR_UNDERLINE_DOUBLE => Underline::Double,
        ffi::SGR_UNDERLINE_CURLY => Underline::Curly,
        ffi::SGR_UNDERLINE_DOTTED => Underline::Dotted,
        ffi::SGR_UNDERLINE_DASHED => Underline::Dashed,
        // El sencillo, y uno que esta versión no conozca: subrayado es.
        _ => Underline::Single,
    };
}

/// El cursor del estado de render, dentro de una rejilla de `cols` por
/// `rows`. Si queda por debajo de lo que se ve, porque la vista está subida
/// por el historial, no se ve y va en la fila de abajo, en su columna.
pub(crate) fn read_cursor(
    render: &RenderStateHandle,
    terminal: &TerminalHandle,
    cols: u16,
    rows: u16,
) -> tg_vt::Result<Cursor> {
    let mut state = ffi::RenderStateCursor::sized();
    // SAFETY: la salida es un `GhosttyRenderStateCursor` con `size` puesto.
    let code = unsafe {
        ffi::ghostty_render_state_get(
            render.raw(),
            ffi::RENDER_DATA_CURSOR,
            ptr::from_mut(&mut state).cast(),
        )
    };
    check(code, "leer el cursor")?;
    let (x, y) = if state.viewport_has_value {
        (state.viewport_x, state.viewport_y)
    } else {
        // Por debajo de lo que se ve: la columna se lee de la terminal. Sin
        // valor, la primera.
        // SAFETY: la terminal está viva y el dato es `uint16_t`.
        let x = unsafe {
            terminal_get::<u16>(
                terminal.raw(),
                ffi::DATA_CURSOR_X,
                "leer la columna del cursor",
            )?
        };
        (x.unwrap_or(0), u16::MAX)
    };
    Ok(Cursor {
        x: x.min(cols.saturating_sub(1)),
        y: y.min(rows.saturating_sub(1)),
        visible: state.visible && state.viewport_has_value,
        shape: match state.visual_style {
            ffi::CURSOR_STYLE_BAR => CursorShape::Bar,
            ffi::CURSOR_STYLE_UNDERLINE => CursorShape::Underline,
            // El bloque hueco es el que se pinta sin foco: eso lo decide la
            // vista.
            _ => CursorShape::Block,
        },
        blinking: state.blinking,
    })
}
