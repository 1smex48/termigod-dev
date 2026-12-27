//! Lo que se guarda en un archivo esperado y cómo se dice la primera
//! diferencia.
//!
//! Un fotograma no se guarda tal cual: uno de 40 por 6 son 240 celdas con
//! nueve campos cada una. Se guarda su forma compacta, [`FrameRecord`]: el
//! texto de cada fila y, aparte, solo las celdas que no son un carácter
//! estrecho sin estilo. Dos fotogramas dan el mismo registro si se pintan
//! igual: los grafemas y los enlaces van por su texto, no por su índice en
//! las tablas de la fila.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tg_vt::{
    Cell, CellAttrs, CellWidth, Color, Cursor, Frame, FrameRow, GridSize, LineBounds, Modes,
    TermEvent, Underline,
};

use crate::case::Case;
use crate::outcome::{Outcome, StepOutcome};
use crate::show::show_short;

/// Bytes que se guardan como texto si son UTF-8 válido y, si no, como lista
/// de números.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "BytesRepr", into = "BytesRepr")]
pub struct Bytes(pub Vec<u8>);

impl Bytes {
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum BytesRepr {
    Text(String),
    Raw(Vec<u8>),
}

impl From<BytesRepr> for Bytes {
    fn from(repr: BytesRepr) -> Self {
        match repr {
            BytesRepr::Text(text) => Self(text.into_bytes()),
            BytesRepr::Raw(bytes) => Self(bytes),
        }
    }
}

impl From<Bytes> for BytesRepr {
    fn from(bytes: Bytes) -> Self {
        match String::from_utf8(bytes.0) {
            Ok(text) => Self::Text(text),
            Err(error) => Self::Raw(error.into_bytes()),
        }
    }
}

/// Todo lo que se observó al ejecutar un caso en un backend: lo que guarda
/// su archivo esperado.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaseRecord {
    /// El nombre del caso.
    pub case: String,
    /// Columnas y filas con las que se crea el backend: las del caso
    /// ([`Case::size`]). El tamaño de cada fotograma va en el fotograma.
    pub size: (u16, u16),
    /// Lo de cada paso, y lo del fotograma final como último elemento.
    pub steps: Vec<StepRecord>,
    /// Lo que dio `line_bounds` al final.
    pub line_bounds: LineBounds,
    /// El texto guardado al final.
    pub text: TextRecord,
}

/// Lo que se observó en un paso.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepRecord {
    /// El nombre del paso ([`Case::step_names`]).
    pub step: String,
    /// Las respuestas al PTY de su `feed`.
    #[serde(default, skip_serializing_if = "Bytes::is_empty")]
    pub replies: Bytes,
    /// Los eventos que salieron después.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<TermEvent>,
    /// Si era una entrada, sus bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<Bytes>,
    /// El plazo de `next_deadline` después del paso, en milisegundos desde
    /// t0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deadline_ms: Option<u64>,
    /// Si pedía un fotograma, la pantalla entera.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<FrameRecord>,
}

/// Una pantalla entera, en forma compacta.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameRecord {
    /// Columnas y filas.
    pub size: GridSize,
    /// El cursor.
    pub cursor: Cursor,
    /// Los modos.
    pub modes: Modes,
    /// Si había una retención del modo 2026.
    pub sync_held: bool,
    /// El título.
    pub title: String,
    /// La línea de la fila 0.
    pub top_line: u64,
    /// Las líneas conservadas.
    pub lines: LineBounds,
    /// Las filas que no están vacías, en orden. Una fila que falta es una
    /// fila de celdas vacías sin estilo.
    pub rows: Vec<RowRecord>,
}

/// Una fila en forma compacta.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RowRecord {
    /// La fila.
    pub y: u16,
    /// La línea sigue en la fila de abajo.
    #[serde(default, skip_serializing_if = "is_false")]
    pub wrapped: bool,
    /// El `ch` de cada celda estrecha o ancha, de izquierda a derecha, sin
    /// los espacios (U+0020) del final. Las celdas de relleno de los
    /// caracteres anchos no ponen nada.
    pub text: String,
    /// Las celdas que no son un carácter estrecho sin estilo, en orden.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cells: Vec<CellRecord>,
}

/// Una celda con algo más que un carácter estrecho sin estilo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CellRecord {
    /// La columna.
    pub x: u16,
    /// El carácter.
    pub ch: char,
    /// El grafema entero, si tiene más de un punto de código.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grapheme: Option<String>,
    /// El ancho.
    #[serde(default, skip_serializing_if = "is_default")]
    pub width: CellWidth,
    /// El color del texto.
    #[serde(default, skip_serializing_if = "is_default")]
    pub fg: Color,
    /// El color del fondo.
    #[serde(default, skip_serializing_if = "is_default")]
    pub bg: Color,
    /// Los atributos.
    #[serde(default, skip_serializing_if = "is_default")]
    pub attrs: CellAttrs,
    /// El subrayado.
    #[serde(default, skip_serializing_if = "is_default")]
    pub underline: Underline,
    /// El color del subrayado.
    #[serde(default, skip_serializing_if = "is_default")]
    pub underline_color: Color,
    /// La dirección del enlace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

/// El texto guardado. Si tiene más de 200 líneas, se guardan las 100
/// primeras y las 100 últimas.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextRecord {
    /// Cuántas líneas tiene: los trozos que quedan al partirlo por `\n`, y
    /// 0 si está vacío.
    pub lines: usize,
    /// Las primeras líneas, tal cual, con sus espacios del final.
    pub head: Vec<String>,
    /// Las últimas, si no caben todas en `head`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tail: Vec<String>,
}

/// Cuántas líneas del principio y del final se guardan de un texto largo.
const TEXT_KEEP: usize = 100;

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

impl CaseRecord {
    /// El registro de lo que dejó `outcome` al ejecutar `case`.
    pub fn new(case: &Case, outcome: &Outcome) -> Self {
        let names = case.step_names();
        let steps = outcome
            .all_steps()
            .enumerate()
            .map(|(index, step)| {
                StepRecord::new(names.get(index).cloned().unwrap_or_default(), step)
            })
            .collect();
        Self {
            case: case.name.to_owned(),
            size: case.size,
            steps,
            line_bounds: outcome.line_bounds,
            text: TextRecord::new(&outcome.text),
        }
    }
}

impl StepRecord {
    fn new(step: String, outcome: &StepOutcome) -> Self {
        Self {
            step,
            replies: Bytes(outcome.replies.clone()),
            events: outcome.events.clone(),
            input: outcome
                .input
                .as_ref()
                .map(|(_, bytes)| Bytes(bytes.clone())),
            deadline_ms: outcome
                .deadline
                .map(|deadline| u64::try_from(deadline.as_millis()).unwrap_or(u64::MAX)),
            frame: outcome.frame.as_ref().map(FrameRecord::new),
        }
    }
}

impl FrameRecord {
    /// La forma compacta de `frame`, que tiene que ser completo.
    pub fn new(frame: &Frame) -> Self {
        Self {
            size: frame.size,
            cursor: frame.cursor,
            modes: frame.modes,
            sync_held: frame.sync_held,
            title: frame.title.clone(),
            top_line: frame.top_line,
            lines: frame.lines,
            rows: frame.rows.iter().filter_map(RowRecord::new).collect(),
        }
    }

    fn row(&self, y: u16) -> Option<&RowRecord> {
        self.rows.iter().find(|row| row.y == y)
    }
}

impl RowRecord {
    /// La forma compacta de `row`. `None` si es una fila vacía.
    fn new(row: &FrameRow) -> Option<Self> {
        let mut text = String::new();
        let mut cells = Vec::new();
        for (x, cell) in (0u16..).zip(&row.cells) {
            if matches!(cell.width, CellWidth::Narrow | CellWidth::Wide) {
                text.push(cell.ch);
            }
            if !is_plain(cell) {
                cells.push(CellRecord {
                    x,
                    ch: cell.ch,
                    grapheme: row.grapheme_of(cell).map(str::to_owned),
                    width: cell.width,
                    fg: cell.fg,
                    bg: cell.bg,
                    attrs: cell.attrs,
                    underline: cell.underline,
                    underline_color: cell.underline_color,
                    link: row.link_of(cell).map(str::to_owned),
                });
            }
        }
        text.truncate(text.trim_end_matches(' ').len());
        if text.is_empty() && cells.is_empty() && !row.wrapped {
            return None;
        }
        Some(Self {
            y: row.y,
            wrapped: row.wrapped,
            text,
            cells,
        })
    }
}

impl CellRecord {
    fn plain(x: u16, ch: char) -> Self {
        Self {
            x,
            ch,
            grapheme: None,
            width: CellWidth::Narrow,
            fg: Color::Default,
            bg: Color::Default,
            attrs: CellAttrs::NONE,
            underline: Underline::None,
            underline_color: Color::Default,
            link: None,
        }
    }

    /// La celda en un mensaje: el carácter y lo que no sea lo de siempre.
    fn describe(&self) -> String {
        let mut parts = vec![format!("{:?}", self.ch)];
        if let Some(grapheme) = &self.grapheme {
            parts.push(format!("grafema {grapheme:?}"));
        }
        if self.width != CellWidth::Narrow {
            parts.push(format!("{:?}", self.width));
        }
        if self.fg != Color::Default {
            parts.push(format!("fg {:?}", self.fg));
        }
        if self.bg != Color::Default {
            parts.push(format!("bg {:?}", self.bg));
        }
        if self.attrs != CellAttrs::NONE {
            parts.push(format!("attrs {}", self.attrs.bits()));
        }
        if self.underline != Underline::None {
            parts.push(format!("subrayado {:?}", self.underline));
        }
        if self.underline_color != Color::Default {
            parts.push(format!("color de subrayado {:?}", self.underline_color));
        }
        if let Some(link) = &self.link {
            parts.push(format!("enlace {link:?}"));
        }
        parts.join(", ")
    }
}

/// Un carácter estrecho sin estilo, sin grafema y sin enlace.
fn is_plain(cell: &Cell) -> bool {
    cell.width == CellWidth::Narrow
        && cell.grapheme == 0
        && cell.link == 0
        && cell.fg == Color::Default
        && cell.bg == Color::Default
        && cell.underline_color == Color::Default
        && cell.attrs == CellAttrs::NONE
        && cell.underline == Underline::None
}

impl TextRecord {
    fn new(text: &str) -> Self {
        let lines: Vec<&str> = if text.is_empty() {
            Vec::new()
        } else {
            text.split('\n').collect()
        };
        let owned = |part: &[&str]| part.iter().map(|line| (*line).to_owned()).collect();
        if lines.len() <= 2 * TEXT_KEEP {
            return Self {
                lines: lines.len(),
                head: owned(&lines),
                tail: Vec::new(),
            };
        }
        Self {
            lines: lines.len(),
            head: owned(&lines[..TEXT_KEEP]),
            tail: owned(&lines[lines.len() - TEXT_KEEP..]),
        }
    }
}

/// Las celdas de una fila, de la columna 0 a la última, sacadas de su forma
/// compacta. `Err` si el registro no cuadra (un archivo editado a mano).
fn expand(row: Option<&RowRecord>, cols: u16) -> Result<Vec<CellRecord>, String> {
    let Some(row) = row else {
        return Ok((0..cols).map(|x| CellRecord::plain(x, ' ')).collect());
    };
    let mut chars = row.text.chars();
    let mut specials = row.cells.iter().peekable();
    let mut cells = Vec::with_capacity(usize::from(cols));
    for x in 0..cols {
        match specials.next_if(|cell| cell.x == x) {
            Some(cell) => {
                if matches!(cell.width, CellWidth::Narrow | CellWidth::Wide) {
                    let ch = chars.next().unwrap_or(' ');
                    if ch != cell.ch {
                        return Err(format!(
                            "la celda de la columna {x} lleva {:?} y el texto de la fila, {ch:?}",
                            cell.ch
                        ));
                    }
                }
                cells.push(cell.clone());
            }
            None => cells.push(CellRecord::plain(x, chars.next().unwrap_or(' '))),
        }
    }
    if let Some(cell) = specials.next() {
        return Err(format!(
            "la celda de la columna {} está fuera de orden o fuera de la fila",
            cell.x
        ));
    }
    if chars.next().is_some() {
        return Err("el texto tiene más caracteres que celdas tiene la fila".to_owned());
    }
    Ok(cells)
}

/// La primera diferencia entre lo esperado y lo observado, dicha con el
/// paso en el que ocurre. `None` si son iguales.
pub(crate) fn case_difference(expected: &CaseRecord, found: &CaseRecord) -> Option<String> {
    if expected.case != found.case {
        return Some(format!(
            "el archivo es del caso «{}», no de «{}»",
            expected.case, found.case
        ));
    }
    if expected.size != found.size {
        return Some(format!(
            "tamaño con el que se crea el backend: el archivo dice {}x{} y el caso, {}x{}: el caso cambió, y el archivo hay que escribirlo otra vez",
            expected.size.0, expected.size.1, found.size.0, found.size.1
        ));
    }
    for (index, (want, got)) in expected.steps.iter().zip(&found.steps).enumerate() {
        if want.step != got.step {
            return Some(format!(
                "el paso {index} se llama «{}» en el archivo y «{}» en el caso: el caso cambió, y el archivo hay que escribirlo otra vez",
                want.step, got.step
            ));
        }
        if let Some(detail) = step_difference(want, got) {
            return Some(format!("paso «{}»: {detail}", got.step));
        }
    }
    if expected.steps.len() != found.steps.len() {
        return Some(format!(
            "el archivo tiene {} pasos y el caso {}: el caso cambió, y el archivo hay que escribirlo otra vez",
            expected.steps.len(),
            found.steps.len()
        ));
    }
    if expected.line_bounds != found.line_bounds {
        return Some(format!(
            "al final, line_bounds: se esperaba {:?} y salió {:?}",
            expected.line_bounds, found.line_bounds
        ));
    }
    text_difference(&expected.text, &found.text)
}

fn step_difference(want: &StepRecord, got: &StepRecord) -> Option<String> {
    if want.replies != got.replies {
        return Some(format!(
            "respuestas al PTY: se esperaba {} y salió {}",
            show_short(&want.replies.0, 120),
            show_short(&got.replies.0, 120)
        ));
    }
    if want.events != got.events {
        let index = want
            .events
            .iter()
            .zip(&got.events)
            .position(|(a, b)| a != b)
            .unwrap_or(want.events.len().min(got.events.len()));
        let show_event = |event: Option<&TermEvent>| {
            event.map_or_else(|| "ninguno".to_owned(), |event| format!("{event:?}"))
        };
        return Some(format!(
            "evento {index}: se esperaba {} y salió {}",
            show_event(want.events.get(index)),
            show_event(got.events.get(index))
        ));
    }
    if want.input != got.input {
        let show_input = |input: &Option<Bytes>| {
            input
                .as_ref()
                .map_or_else(|| "nada".to_owned(), |bytes| show_short(&bytes.0, 120))
        };
        return Some(format!(
            "entrada: se esperaba {} y salió {}",
            show_input(&want.input),
            show_input(&got.input)
        ));
    }
    if want.deadline_ms != got.deadline_ms {
        let show_deadline = |deadline: Option<u64>| {
            deadline.map_or_else(|| "ninguno".to_owned(), |ms| format!("t0 + {ms}ms"))
        };
        return Some(format!(
            "plazo de next_deadline: se esperaba {} y salió {}",
            show_deadline(want.deadline_ms),
            show_deadline(got.deadline_ms)
        ));
    }
    match (&want.frame, &got.frame) {
        (Some(want), Some(got)) => {
            frame_difference(want, got).map(|detail| format!("fotograma: {detail}"))
        }
        (None, None) => None,
        (Some(_), None) => Some("se esperaba un fotograma y no lo hay".to_owned()),
        (None, Some(_)) => Some("hay un fotograma que el archivo no tiene".to_owned()),
    }
}

/// La primera diferencia entre dos pantallas: la primera celda distinta,
/// con su fila y su columna, o el primer campo distinto fuera de las filas.
pub(crate) fn frame_difference(want: &FrameRecord, got: &FrameRecord) -> Option<String> {
    if want.size != got.size {
        return Some(format!(
            "tamaño: se esperaba {} y salió {}",
            want.size, got.size
        ));
    }
    let cols = want.size.cols();
    for (name, record) in [("esperado", want), ("observado", got)] {
        let mut previous = None;
        for row in &record.rows {
            if row.y >= want.size.rows() || previous.is_some_and(|previous| previous >= row.y) {
                return Some(format!(
                    "el registro {name} tiene la fila {} fuera de orden o fuera de la pantalla",
                    row.y
                ));
            }
            previous = Some(row.y);
        }
    }
    for y in 0..want.size.rows() {
        let (want_row, got_row) = (want.row(y), got.row(y));
        let want_cells = match expand(want_row, cols) {
            Ok(cells) => cells,
            Err(detail) => {
                return Some(format!(
                    "el archivo esperado está mal formado en la fila {y}: {detail}"
                ));
            }
        };
        let got_cells = match expand(got_row, cols) {
            Ok(cells) => cells,
            Err(detail) => {
                return Some(format!(
                    "el registro observado está mal formado en la fila {y}: {detail}"
                ));
            }
        };
        if let Some((a, b)) = want_cells.iter().zip(&got_cells).find(|(a, b)| a != b) {
            return Some(format!(
                "fila {y}, columna {}: se esperaba {} y salió {}",
                a.x,
                a.describe(),
                b.describe()
            ));
        }
        let wrapped = |row: Option<&RowRecord>| row.is_some_and(|row| row.wrapped);
        if wrapped(want_row) != wrapped(got_row) {
            return Some(format!(
                "fila {y}: se esperaba wrapped = {} y salió {}",
                wrapped(want_row),
                wrapped(got_row)
            ));
        }
    }
    let fields = [
        ("cursor", to_value(&want.cursor), to_value(&got.cursor)),
        ("modes", to_value(&want.modes), to_value(&got.modes)),
        (
            "sync_held",
            Value::Bool(want.sync_held),
            Value::Bool(got.sync_held),
        ),
        (
            "title",
            Value::String(want.title.clone()),
            Value::String(got.title.clone()),
        ),
        (
            "top_line",
            Value::from(want.top_line),
            Value::from(got.top_line),
        ),
        ("lines", to_value(&want.lines), to_value(&got.lines)),
    ];
    fields
        .into_iter()
        .find_map(|(name, a, b)| value_difference(name, &a, &b))
}

fn to_value<T: Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

/// El primer campo distinto entre dos valores, con su ruta.
fn value_difference(path: &str, want: &Value, got: &Value) -> Option<String> {
    if want == got {
        return None;
    }
    if let (Value::Object(a), Value::Object(b)) = (want, got) {
        for (key, a_value) in a {
            let b_value = b.get(key).unwrap_or(&Value::Null);
            if let Some(detail) = value_difference(&format!("{path}.{key}"), a_value, b_value) {
                return Some(detail);
            }
        }
        if let Some((key, b_value)) = b.iter().find(|(key, _)| !a.contains_key(*key)) {
            return Some(format!("{path}.{key}: no se esperaba y salió {b_value}"));
        }
    }
    Some(format!("{path}: se esperaba {want} y salió {got}"))
}

fn text_difference(want: &TextRecord, got: &TextRecord) -> Option<String> {
    let line = |list: &[String], index: usize| {
        list.get(index)
            .map_or_else(|| "ninguna".to_owned(), |line| format!("{line:?}"))
    };
    if want.head != got.head {
        let index = want
            .head
            .iter()
            .zip(&got.head)
            .position(|(a, b)| a != b)
            .unwrap_or(want.head.len().min(got.head.len()));
        return Some(format!(
            "texto guardado, línea {index} contando desde la primera: se esperaba {} y salió {}",
            line(&want.head, index),
            line(&got.head, index)
        ));
    }
    if want.tail != got.tail {
        let index = want
            .tail
            .iter()
            .zip(&got.tail)
            .position(|(a, b)| a != b)
            .unwrap_or(want.tail.len().min(got.tail.len()));
        return Some(format!(
            "texto guardado, línea {index} de las {TEXT_KEEP} últimas: se esperaba {} y salió {}",
            line(&want.tail, index),
            line(&got.tail, index)
        ));
    }
    if want.lines != got.lines {
        return Some(format!(
            "texto guardado: se esperaban {} líneas y salieron {}",
            want.lines, got.lines
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(cols: u16, rows: u16) -> GridSize {
        GridSize::new(cols, rows).unwrap()
    }

    #[test]
    fn los_bytes_van_como_texto_si_son_utf8_y_si_no_como_numeros() {
        assert_eq!(
            serde_json::to_string(&Bytes(b"\x1b[c".to_vec())).unwrap(),
            r#""\u001b[c""#
        );
        assert_eq!(
            serde_json::to_string(&Bytes(vec![0xff, 0x41])).unwrap(),
            "[255,65]"
        );
        for bytes in [b"\x1b[c".to_vec(), vec![0xff, 0x41], Vec::new()] {
            let json = serde_json::to_string(&Bytes(bytes.clone())).unwrap();
            assert_eq!(serde_json::from_str::<Bytes>(&json).unwrap(), Bytes(bytes));
        }
    }

    #[test]
    fn una_fila_guarda_su_texto_y_solo_las_celdas_especiales() {
        let mut frame = Frame::blank(size(6, 2));
        let row = &mut frame.rows[0];
        row.cells[0] = Cell::narrow('a');
        row.cells[1] = Cell {
            width: CellWidth::Wide,
            ..Cell::narrow('漢')
        };
        row.cells[2] = Cell {
            width: CellWidth::SpacerTail,
            ..Cell::BLANK
        };
        row.cells[3] = Cell {
            bg: Color::Indexed(4),
            ..Cell::BLANK
        };
        let record = FrameRecord::new(&frame);
        assert_eq!(record.rows.len(), 1, "la fila vacía no se guarda");
        let row = &record.rows[0];
        // El espacio con fondo de la columna 3 va en sus celdas, no en el
        // texto: el texto pierde los espacios del final.
        assert_eq!(row.text, "a漢");
        assert_eq!(
            row.cells.iter().map(|cell| cell.x).collect::<Vec<_>>(),
            [1, 2, 3]
        );

        let cells = expand(Some(row), 6).unwrap();
        for (x, cell) in (0u16..).zip(&cells) {
            let original = &frame.rows[0].cells[usize::from(x)];
            assert_eq!(cell.ch, original.ch, "columna {x}");
            assert_eq!(cell.width, original.width, "columna {x}");
            assert_eq!(cell.bg, original.bg, "columna {x}");
        }
    }

    #[test]
    fn un_espacio_que_no_es_el_ascii_no_se_recorta() {
        let mut frame = Frame::blank(size(4, 1));
        frame.rows[0].cells[0] = Cell::narrow('\u{a0}');
        let record = FrameRecord::new(&frame);
        assert_eq!(record.rows[0].text, "\u{a0}");
    }

    #[test]
    fn la_diferencia_dice_la_fila_y_la_columna() {
        let mut frame = Frame::blank(size(5, 3));
        frame.rows[2].cells[3] = Cell::narrow('x');
        let want = FrameRecord::new(&frame);
        frame.rows[2].cells[3] = Cell::narrow('y');
        let got = FrameRecord::new(&frame);
        assert_eq!(
            frame_difference(&want, &got).unwrap(),
            "fila 2, columna 3: se esperaba 'x' y salió 'y'"
        );
        let mut moved = got.clone();
        moved.cursor.x = 4;
        assert_eq!(
            frame_difference(&got, &moved).unwrap(),
            "cursor.x: se esperaba 0 y salió 4"
        );
        let mut modes = got.clone();
        modes.modes.sync_output = true;
        assert_eq!(
            frame_difference(&got, &modes).unwrap(),
            "modes.sync_output: se esperaba false y salió true"
        );
    }

    #[test]
    fn un_registro_que_no_cuadra_se_dice_mal_formado() {
        let row = RowRecord {
            y: 0,
            wrapped: false,
            text: "abcdef".to_owned(),
            cells: Vec::new(),
        };
        assert!(
            expand(Some(&row), 4)
                .unwrap_err()
                .contains("más caracteres")
        );
        let row = RowRecord {
            y: 0,
            wrapped: false,
            text: "ab".to_owned(),
            cells: vec![CellRecord::plain(0, 'z')],
        };
        assert!(expand(Some(&row), 4).unwrap_err().contains("columna 0"));
    }

    #[test]
    fn un_texto_largo_guarda_el_principio_y_el_final() {
        let text: Vec<String> = (0..250).map(|n| format!("L{n}")).collect();
        let record = TextRecord::new(&text.join("\n"));
        assert_eq!(record.lines, 250);
        assert_eq!(record.head.first().unwrap(), "L0");
        assert_eq!(record.tail.last().unwrap(), "L249");
        assert_eq!(record.head.len() + record.tail.len(), 200);
        assert_eq!(TextRecord::new("").lines, 0);
        assert_eq!(TextRecord::new("a  \n").head, ["a  ", ""]);
    }
}
