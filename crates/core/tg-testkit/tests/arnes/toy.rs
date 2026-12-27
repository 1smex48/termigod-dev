//! El backend de juguete de los tests de `tg-testkit`.
//!
//! Es un terminal pequeño, escrito para probar el arnés, no para pintar
//! nada: el de `tg-vt` es privado de su crate, y este usa solo la API
//! pública, como lo hará el de cada núcleo. Sabe lo justo para pasar la
//! mayoría de los casos del corpus:
//!
//! - texto UTF-8 con ajuste automático (que se puede apagar con `?7`),
//!   caracteres anchos con su relleno, combinantes, ZWJ y selectores de
//!   variante en el grafema de la celda anterior, tabuladores cada 8
//!   columnas;
//! - CR, LF, BS y BEL; desplazamiento con historial, con numeración absoluta
//!   y un límite de líneas; `ESC 7`, `ESC 8`, `ESC M`, `ESC D`, `ESC E` y
//!   `ESC c`;
//! - CSI de movimiento, `H`, `J` y `K` con el fondo del momento, `@`, `P`,
//!   `X`, `L`, `M`, `S`, `T`, SGR con colores de 8, 16, 256 y RGB, `?h` y
//!   `?l`, `$p` con los modos que conoce, `6n`, `5n`, `c`, `>c`, `>q`,
//!   `16t`, `18t`, `14t`, `?996n` y la pila del teclado kitty (`>u`, `<u`,
//!   `=u` y `?u`), con una pila para cada pantalla;
//! - la pantalla alternativa (`?1049`), sin historial;
//! - OSC 0, 2, 7, 8, 9 (con `9;9` y `9;4`), 777 y 133; los demás, y los
//!   DCS y APC, se descartan;
//! - el modo 2026 con `SyncHold`, y fotogramas parciales que salen de
//!   comparar con el último entregado;
//! - el pegado, el foco y las teclas en el formato clásico, o en
//!   win32-input-mode con `encode_win32_key`. No tiene codificador del
//!   teclado kitty: con el protocolo activo, también manda el clásico.
//! - moverse por el historial, que guarda cada línea con el ancho que tenía, y el
//!   texto entre dos celdas.
//!
//! No sabe reajustar las líneas al cambiar de ancho, ni regiones de
//! desplazamiento, ni OSC 99 y 7501, ni modifyOtherKeys: los casos que los
//! piden se quedan para P9.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use tg_testkit::{CORPUS_INPUT, CORPUS_OPTIONS};
use tg_vt::{
    Cell, CellAttrs, CellPixels, CellPos, CellWidth, Color, ColorScheme, Cursor, CursorShape,
    Frame, FrameRow, GridSize, InputConfig, InputEvent, Key, KeyAction, KeyEncoding, KeyEvent,
    KittyKeyboardFlags, LineBounds, LineRange, Modes, MouseTracking, PromptMark, Scroll,
    SnapshotKind, SyncHold, TermEvent, TerminalBackend, TerminalOptions, TextSpan, Underline,
    encode_win32_key, key_encoding,
};

/// Un fallo puesto a propósito, para ver que el arnés lo encuentra.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flaw {
    /// No contesta a los atributos del dispositivo (`CSI c`).
    MissingReply,
    /// Contesta dos veces a la posición del cursor (`CSI 6 n`).
    ExtraReply,
    /// No avisa de la campana.
    MissingEvent,
    /// Pinta una «E» como «e».
    WrongCell,
    /// Manda la flecha abajo con la flecha arriba.
    BadKey,
    /// Una retención del modo 2026 no vence nunca.
    HoldNeverExpires,
    /// Entra en pánico con un byte 0x9c suelto.
    PanicsOnStrayByte,
    /// Con un byte 0x9c suelto, el proceso acaba en el acto y sin decir nada,
    /// como con un error de memoria.
    DiesOnStrayByte,
    /// Con un byte 0x9c suelto, no vuelve nunca.
    HangsOnStrayByte,
    /// No se mueve por el historial.
    ScrollIgnored,
    /// No se mueve por él unas líneas; sí a una línea concreta y abajo del todo.
    ScrollByIgnored,
    /// Al texto entre dos celdas le falta la última.
    SpanLosesLastCell,
    /// Los fotogramas parciales no traen la última fila.
    PartialMissesLastRow,
    /// Tras encoger, el fotograma deja el cursor fuera de la pantalla.
    CursorEscapesOnResize,
    /// Al cambiar de tamaño se queda con una columna de más.
    ResizeToWrongSize,
    /// Olvida el carácter UTF-8 a medias al empezar cada `feed`: uno partido
    /// entre dos `feed` se pierde.
    SplitUtf8Lost,
    /// `line_bounds` dice una línea conservada de más, al final.
    BoundsOffByOne,
    /// `scrollback_text` se salta la primera línea que se le pide.
    TextLosesFirstLine,
    /// Los fotogramas que se piden con `Full` dejan el cursor fuera de la
    /// pantalla.
    InvalidFullFrame,
    /// El primer fotograma que se pide con `SinceLast` sale parcial.
    FirstFramePartial,
    /// Un fotograma `SinceLast` solo trae lo que cambió en el último `feed`,
    /// no todo lo que cambió desde el fotograma anterior.
    PartialOnlyLastFeed,
}

/// Un backend de juguete correcto.
pub fn toy(size: GridSize) -> tg_vt::Result<Box<dyn TerminalBackend>> {
    Ok(Box::new(Toy::new(
        size,
        None,
        CORPUS_OPTIONS.scrollback_lines,
    )))
}

/// Uno con las opciones `options` y la regla de entrada `input`, y con el fallo
/// `flaw`, si se da uno.
pub fn toy_with_options(
    size: GridSize,
    options: TerminalOptions,
    input: InputConfig,
    flaw: Option<Flaw>,
) -> tg_vt::Result<Box<dyn TerminalBackend>> {
    Ok(Box::new(Toy {
        input,
        ..Toy::new(size, flaw, options.scrollback_lines)
    }))
}

/// Uno con el fallo `flaw`.
pub fn flawed(flaw: Flaw) -> impl FnMut(GridSize) -> tg_vt::Result<Box<dyn TerminalBackend>> {
    move |size| -> tg_vt::Result<Box<dyn TerminalBackend>> {
        Ok(Box::new(Toy::new(
            size,
            Some(flaw),
            CORPUS_OPTIONS.scrollback_lines,
        )))
    }
}

/// Backends que se turnan: el primero que crea es correcto, el segundo tiene
/// el fallo `flaw`, el tercero es correcto, y así. Es un núcleo cuyas
/// instancias no se portan igual con la misma entrada, como uno que guarda
/// estado en una variable global. Entre tres seguidos siempre hay uno de cada.
pub fn every_other(flaw: Flaw) -> impl FnMut(GridSize) -> tg_vt::Result<Box<dyn TerminalBackend>> {
    let mut created = 0u64;
    move |size| -> tg_vt::Result<Box<dyn TerminalBackend>> {
        created += 1;
        Ok(Box::new(Toy::new(
            size,
            created.is_multiple_of(2).then_some(flaw),
            CORPUS_OPTIONS.scrollback_lines,
        )))
    }
}

/// Uno correcto con la regla de entrada `input`.
pub fn toy_with_input(
    size: GridSize,
    input: InputConfig,
) -> tg_vt::Result<Box<dyn TerminalBackend>> {
    Ok(Box::new(Toy {
        input,
        ..Toy::new(size, None, CORPUS_OPTIONS.scrollback_lines)
    }))
}

/// Uno correcto que conserva `lines` líneas de historial.
pub fn with_history(
    lines: usize,
) -> impl FnMut(GridSize) -> tg_vt::Result<Box<dyn TerminalBackend>> {
    move |size| -> tg_vt::Result<Box<dyn TerminalBackend>> {
        Ok(Box::new(Toy::new(size, None, lines)))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Pen {
    fg: Color,
    bg: Color,
    attrs: CellAttrs,
    underline: Underline,
    link: Option<String>,
}

impl Pen {
    fn new() -> Self {
        Self {
            fg: Color::Default,
            bg: Color::Default,
            attrs: CellAttrs::NONE,
            underline: Underline::None,
            link: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ToyCell {
    ch: char,
    extra: String,
    width: CellWidth,
    fg: Color,
    bg: Color,
    attrs: CellAttrs,
    underline: Underline,
    link: Option<String>,
}

impl ToyCell {
    fn blank() -> Self {
        Self::erased(Color::Default)
    }

    fn erased(bg: Color) -> Self {
        Self {
            ch: ' ',
            extra: String::new(),
            width: CellWidth::Narrow,
            fg: Color::Default,
            bg,
            attrs: CellAttrs::NONE,
            underline: Underline::None,
            link: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Line {
    cells: Vec<ToyCell>,
    wrapped: bool,
}

impl Line {
    fn blank(cols: usize) -> Self {
        Self {
            cells: vec![ToyCell::blank(); cols],
            wrapped: false,
        }
    }

    /// El texto de la línea. Sin los espacios del final, salvo si sigue en
    /// la de abajo.
    fn text(&self) -> String {
        let mut text = String::new();
        for cell in &self.cells {
            if matches!(cell.width, CellWidth::Narrow | CellWidth::Wide) {
                text.push(cell.ch);
                text.push_str(&cell.extra);
            }
        }
        if !self.wrapped {
            text.truncate(text.trim_end_matches(' ').len());
        }
        text
    }

    fn set_cols(&mut self, cols: usize) {
        self.cells.resize(cols, ToyCell::blank());
        self.sanitize();
    }

    /// Quita las mitades sueltas de un carácter ancho.
    fn sanitize(&mut self) {
        let len = self.cells.len();
        for x in 0..len {
            let orphan = match self.cells[x].width {
                CellWidth::Wide => x + 1 >= len || self.cells[x + 1].width != CellWidth::SpacerTail,
                CellWidth::SpacerTail => x == 0 || self.cells[x - 1].width != CellWidth::Wide,
                CellWidth::Narrow | CellWidth::SpacerHead => false,
            };
            if orphan {
                self.cells[x] = ToyCell::blank();
            }
        }
    }

    /// Antes de escribir en `x`, deshace el carácter ancho del que forme
    /// parte.
    fn break_pair(&mut self, x: usize) {
        match self.cells.get(x).map(|cell| cell.width) {
            Some(CellWidth::Wide) => {
                if let Some(next) = self.cells.get_mut(x + 1) {
                    *next = ToyCell::blank();
                }
            }
            Some(CellWidth::SpacerTail) if x > 0 => self.cells[x - 1] = ToyCell::blank(),
            _ => {}
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Parser {
    Ground,
    Escape,
    EscIntermediate,
    Csi(Vec<u8>),
    Osc(Vec<u8>),
    OscEscape(Vec<u8>),
    /// Dentro de un DCS, APC, PM o SOS, que se descartan.
    Ignored,
    IgnoredEscape,
}

struct Saved {
    x: usize,
    y: usize,
    pen: Pen,
}

/// El backend de juguete.
pub struct Toy {
    flaw: Option<Flaw>,
    input: InputConfig,
    size: GridSize,
    cell_px: CellPixels,
    main: Vec<Line>,
    alt: Vec<Line>,
    alt_active: bool,
    history: VecDeque<Line>,
    history_cap: usize,
    evicted: u64,
    /// La línea que se ve arriba, si se ha subido por el historial.
    view: Option<u64>,
    x: usize,
    y: usize,
    pending_wrap: bool,
    autowrap: bool,
    cursor_visible: bool,
    saved: Saved,
    saved_main: Saved,
    pen: Pen,
    modes: Modes,
    title: String,
    kitty_main: Vec<u8>,
    kitty_alt: Vec<u8>,
    scheme: ColorScheme,
    sync: SyncHold,
    parser: Parser,
    utf8: Vec<u8>,
    last_cell: Option<(usize, usize)>,
    joining: bool,
    events: Vec<TermEvent>,
    out: Vec<u8>,
    delivered: Option<Frame>,
    /// Para el fallo que deja el cursor fuera tras encoger.
    escaped_cursor: Option<(usize, usize)>,
}

/// Lo más largo que se guarda de un OSC.
const MAX_SEQUENCE: usize = 4096;

impl Toy {
    fn new(size: GridSize, flaw: Option<Flaw>, history_cap: usize) -> Self {
        let cols = usize::from(size.cols());
        let rows = usize::from(size.rows());
        let mut toy = Self {
            flaw,
            input: CORPUS_INPUT,
            size,
            cell_px: tg_testkit::CELL_PX,
            main: vec![Line::blank(cols); rows],
            alt: vec![Line::blank(cols); rows],
            alt_active: false,
            history: VecDeque::new(),
            history_cap,
            evicted: 0,
            view: None,
            x: 0,
            y: 0,
            pending_wrap: false,
            autowrap: true,
            cursor_visible: true,
            saved: Saved {
                x: 0,
                y: 0,
                pen: Pen::new(),
            },
            saved_main: Saved {
                x: 0,
                y: 0,
                pen: Pen::new(),
            },
            pen: Pen::new(),
            modes: initial_modes(),
            title: String::new(),
            kitty_main: Vec::new(),
            kitty_alt: Vec::new(),
            scheme: ColorScheme::Dark,
            sync: SyncHold::new(),
            parser: Parser::Ground,
            utf8: Vec::new(),
            last_cell: None,
            joining: false,
            events: Vec::new(),
            out: Vec::new(),
            delivered: None,
            escaped_cursor: None,
        };
        if toy.has(Flaw::FirstFramePartial) {
            // Hace como si ya hubiera entregado la pantalla en blanco.
            toy.delivered = Some(toy.current_frame());
        }
        toy
    }

    fn has(&self, flaw: Flaw) -> bool {
        self.flaw == Some(flaw)
    }

    fn cols(&self) -> usize {
        usize::from(self.size.cols())
    }

    fn rows(&self) -> usize {
        usize::from(self.size.rows())
    }

    fn screen(&self) -> &Vec<Line> {
        if self.alt_active {
            &self.alt
        } else {
            &self.main
        }
    }

    fn screen_mut(&mut self) -> &mut Vec<Line> {
        if self.alt_active {
            &mut self.alt
        } else {
            &mut self.main
        }
    }

    fn line_mut(&mut self, y: usize) -> Option<&mut Line> {
        self.screen_mut().get_mut(y)
    }

    fn top_line(&self) -> u64 {
        self.evicted + self.history.len() as u64
    }

    fn bounds(&self) -> LineBounds {
        LineBounds {
            first: self.evicted,
            last: self.top_line() + self.size.rows() as u64 - 1,
        }
    }

    fn kitty_stack(&mut self) -> &mut Vec<u8> {
        if self.alt_active {
            &mut self.kitty_alt
        } else {
            &mut self.kitty_main
        }
    }

    fn refresh_kitty(&mut self) {
        let flags = self.kitty_stack().last().copied().unwrap_or(0);
        self.modes.kitty_keyboard = KittyKeyboardFlags::from_bits(flags & 0x1f);
    }

    fn reply(&mut self, bytes: &[u8]) {
        self.out.extend_from_slice(bytes);
    }

    // --- El intérprete --------------------------------------------------

    fn advance(&mut self, byte: u8) {
        match std::mem::replace(&mut self.parser, Parser::Ground) {
            Parser::Ground => self.ground(byte),
            Parser::Escape => self.escape(byte),
            Parser::EscIntermediate => {
                if (0x20..=0x2f).contains(&byte) {
                    self.parser = Parser::EscIntermediate;
                }
            }
            Parser::Csi(mut buf) => match byte {
                0x1b => self.parser = Parser::Escape,
                0x18 | 0x1a => {}
                0x40..=0x7e => self.csi(&buf, byte),
                0x20..=0x3f => {
                    if buf.len() < 64 {
                        buf.push(byte);
                    }
                    self.parser = Parser::Csi(buf);
                }
                0x00..=0x1f => {
                    self.control(byte);
                    self.parser = Parser::Csi(buf);
                }
                _ => {}
            },
            Parser::Osc(mut buf) => match byte {
                0x07 => self.osc(&buf),
                0x1b => self.parser = Parser::OscEscape(buf),
                0x18 | 0x1a => {}
                _ => {
                    if buf.len() < MAX_SEQUENCE {
                        buf.push(byte);
                    }
                    self.parser = Parser::Osc(buf);
                }
            },
            Parser::OscEscape(buf) => {
                self.osc(&buf);
                if byte != b'\\' {
                    self.escape(byte);
                }
            }
            Parser::Ignored => match byte {
                0x1b => self.parser = Parser::IgnoredEscape,
                0x18 | 0x1a => {}
                _ => self.parser = Parser::Ignored,
            },
            Parser::IgnoredEscape => {
                if byte != b'\\' {
                    self.escape(byte);
                }
            }
        }
    }

    fn escape(&mut self, byte: u8) {
        match byte {
            b'[' => self.parser = Parser::Csi(Vec::new()),
            b']' => self.parser = Parser::Osc(Vec::new()),
            b'P' | b'_' | b'^' | b'X' => self.parser = Parser::Ignored,
            b'7' => {
                self.saved = Saved {
                    x: self.x,
                    y: self.y,
                    pen: self.pen.clone(),
                };
            }
            b'8' => {
                self.x = self.saved.x.min(self.cols() - 1);
                self.y = self.saved.y.min(self.rows() - 1);
                self.pen = self.saved.pen.clone();
                self.pending_wrap = false;
            }
            b'c' => self.full_reset(),
            b'D' => self.line_feed(),
            b'E' => {
                self.x = 0;
                self.line_feed();
            }
            b'M' => self.reverse_index(),
            0x1b => self.parser = Parser::Escape,
            0x20..=0x2f => self.parser = Parser::EscIntermediate,
            _ => {}
        }
    }

    fn ground(&mut self, byte: u8) {
        if byte >= 0x80 {
            if byte == 0x9c && self.utf8.is_empty() {
                self.stray_byte();
            }
            self.utf8.push(byte);
            match std::str::from_utf8(&self.utf8) {
                Ok(text) => {
                    let chars: Vec<char> = text.chars().collect();
                    self.utf8.clear();
                    for ch in chars {
                        self.print(ch);
                    }
                }
                Err(error) if error.error_len().is_none() && self.utf8.len() < 4 => {}
                Err(_) => {
                    self.utf8.clear();
                    self.print(char::REPLACEMENT_CHARACTER);
                }
            }
            return;
        }
        self.utf8.clear();
        match byte {
            0x1b => self.parser = Parser::Escape,
            0x00..=0x1f => self.control(byte),
            0x20..=0x7e => self.print(char::from(byte)),
            _ => {}
        }
    }

    fn stray_byte(&self) {
        match self.flaw {
            Some(Flaw::PanicsOnStrayByte) => {
                panic!("el juguete no sabe qué hacer con un 0x9c suelto")
            }
            Some(Flaw::DiesOnStrayByte) => std::process::exit(86),
            Some(Flaw::HangsOnStrayByte) => loop {
                std::thread::sleep(Duration::from_secs(1));
            },
            _ => {}
        }
    }

    fn control(&mut self, byte: u8) {
        match byte {
            0x07 => {
                if !self.has(Flaw::MissingEvent) {
                    self.events.push(TermEvent::Bell);
                }
            }
            0x08 => {
                self.x = self.x.saturating_sub(1);
                self.pending_wrap = false;
            }
            0x09 => {
                self.x = ((self.x / 8 + 1) * 8).min(self.cols() - 1);
                self.pending_wrap = false;
            }
            0x0a..=0x0c => self.line_feed(),
            0x0d => {
                self.x = 0;
                self.pending_wrap = false;
            }
            _ => {}
        }
    }

    fn print(&mut self, ch: char) {
        if is_joiner(ch) || self.joining {
            let target = self.last_cell;
            if let Some((x, y)) = target
                && let Some(cell) = self.line_mut(y).and_then(|line| line.cells.get_mut(x))
                && cell.extra.len() < 64
            {
                cell.extra.push(ch);
                self.joining = ch == '\u{200d}';
                return;
            }
            self.joining = false;
        }
        let cols = self.cols();
        let wide = is_wide(ch) && cols >= 2;
        if self.pending_wrap {
            self.wrap();
        }
        if wide && self.x + 1 >= cols {
            if self.autowrap {
                let (x, y) = (self.x, self.y);
                if let Some(line) = self.line_mut(y) {
                    line.break_pair(x);
                    line.cells[x] = ToyCell {
                        width: CellWidth::SpacerHead,
                        ..ToyCell::blank()
                    };
                }
                self.wrap();
            } else {
                self.x = cols - 2;
            }
        }
        let (x, y) = (self.x, self.y);
        let pen = self.pen.clone();
        let cell = ToyCell {
            ch,
            extra: String::new(),
            width: if wide {
                CellWidth::Wide
            } else {
                CellWidth::Narrow
            },
            fg: pen.fg,
            bg: pen.bg,
            attrs: pen.attrs,
            underline: pen.underline,
            link: pen.link.clone(),
        };
        if let Some(line) = self.line_mut(y) {
            line.break_pair(x);
            if wide {
                line.break_pair(x + 1);
                line.cells[x + 1] = ToyCell {
                    ch: ' ',
                    extra: String::new(),
                    width: CellWidth::SpacerTail,
                    ..cell.clone()
                };
            }
            line.cells[x] = cell;
        }
        self.last_cell = Some((x, y));
        self.joining = false;
        let next = x + if wide { 2 } else { 1 };
        if next >= cols {
            self.x = cols - 1;
            self.pending_wrap = self.autowrap;
        } else {
            self.x = next;
        }
    }

    fn wrap(&mut self) {
        let y = self.y;
        if let Some(line) = self.line_mut(y) {
            line.wrapped = true;
        }
        self.x = 0;
        self.pending_wrap = false;
        self.line_feed();
    }

    fn line_feed(&mut self) {
        self.pending_wrap = false;
        if self.y + 1 >= self.rows() {
            self.scroll_up();
        } else {
            self.y += 1;
        }
    }

    fn scroll_up(&mut self) {
        let cols = self.cols();
        if self.alt_active {
            self.alt.remove(0);
            self.alt.push(Line::blank(cols));
        } else {
            let top = self.main.remove(0);
            self.push_history(top);
            self.main.push(Line::blank(cols));
        }
        self.last_cell = self
            .last_cell
            .and_then(|(x, y)| y.checked_sub(1).map(|y| (x, y)));
    }

    fn scroll_down(&mut self) {
        let cols = self.cols();
        let screen = self.screen_mut();
        screen.pop();
        screen.insert(0, Line::blank(cols));
        self.last_cell = None;
    }

    fn reverse_index(&mut self) {
        self.pending_wrap = false;
        if self.y == 0 {
            self.scroll_down();
        } else {
            self.y -= 1;
        }
    }

    fn push_history(&mut self, line: Line) {
        if self.history_cap == 0 {
            self.evicted += 1;
            return;
        }
        self.history.push_back(line);
        while self.history.len() > self.history_cap {
            self.history.pop_front();
            self.evicted += 1;
        }
    }

    fn full_reset(&mut self) {
        let (cols, rows) = (self.cols(), self.rows());
        self.main = vec![Line::blank(cols); rows];
        self.alt = vec![Line::blank(cols); rows];
        self.alt_active = false;
        self.x = 0;
        self.y = 0;
        self.pending_wrap = false;
        self.autowrap = true;
        self.cursor_visible = true;
        self.pen = Pen::new();
        self.modes = initial_modes();
        self.kitty_main.clear();
        self.kitty_alt.clear();
        self.sync.close();
        self.last_cell = None;
        self.joining = false;
    }

    // --- CSI ------------------------------------------------------------

    fn csi(&mut self, buf: &[u8], action: u8) {
        let (prefix, rest) = match buf.first() {
            Some(&marker @ (b'?' | b'>' | b'<' | b'=')) => (Some(marker), &buf[1..]),
            _ => (None, buf),
        };
        let split = rest
            .iter()
            .position(|byte| (0x20..=0x2f).contains(byte))
            .unwrap_or(rest.len());
        let (params, intermediates) = rest.split_at(split);
        if params
            .iter()
            .any(|byte| !byte.is_ascii_digit() && *byte != b';' && *byte != b':')
            || intermediates
                .iter()
                .any(|byte| !(0x20..=0x2f).contains(byte))
        {
            return;
        }
        let params: Vec<usize> = params
            .split(|byte| *byte == b';')
            .map(|group| {
                group
                    .split(|byte| *byte == b':')
                    .next()
                    .unwrap_or_default()
                    .iter()
                    .fold(0usize, |n, digit| {
                        (n * 10 + usize::from(digit - b'0')).min(65_535)
                    })
            })
            .collect();
        let param = |index: usize, default: usize| match params.get(index) {
            Some(0) | None => default,
            Some(value) => *value,
        };
        let raw = |index: usize| params.get(index).copied().unwrap_or(0);
        let (cols, rows) = (self.cols(), self.rows());
        match (prefix, intermediates, action) {
            (None, [], b'A') => self.move_to(self.x, self.y.saturating_sub(param(0, 1))),
            (None, [], b'B') => self.move_to(self.x, self.y + param(0, 1)),
            (None, [], b'C') => self.move_to(self.x + param(0, 1), self.y),
            (None, [], b'D') => self.move_to(self.x.saturating_sub(param(0, 1)), self.y),
            (None, [], b'E') => self.move_to(0, self.y + param(0, 1)),
            (None, [], b'F') => self.move_to(0, self.y.saturating_sub(param(0, 1))),
            (None, [], b'G') => self.move_to(param(0, 1) - 1, self.y),
            (None, [], b'd') => self.move_to(self.x, param(0, 1) - 1),
            (None, [], b'H' | b'f') => self.move_to(param(1, 1) - 1, param(0, 1) - 1),
            (None, [], b'J') => self.erase_display(raw(0)),
            (None, [], b'K') => self.erase_line(raw(0)),
            (None, [], b'@') => self.insert_chars(param(0, 1).min(cols)),
            (None, [], b'P') => self.delete_chars(param(0, 1).min(cols)),
            (None, [], b'X') => self.erase_chars(param(0, 1).min(cols)),
            (None, [], b'L') => self.insert_lines(param(0, 1).min(rows)),
            (None, [], b'M') => self.delete_lines(param(0, 1).min(rows)),
            (None, [], b'S') => {
                for _ in 0..param(0, 1).min(rows) {
                    self.scroll_up();
                }
            }
            (None, [], b'T') => {
                for _ in 0..param(0, 1).min(rows) {
                    self.scroll_down();
                }
            }
            (None, [], b'm') => self.sgr(&params),
            (None, [], b'n') => match raw(0) {
                5 => self.reply(b"\x1b[0n"),
                6 => {
                    let reply = format!("\x1b[{};{}R", self.y + 1, self.x + 1);
                    self.reply(reply.as_bytes());
                    if self.has(Flaw::ExtraReply) {
                        self.reply(reply.as_bytes());
                    }
                }
                _ => {}
            },
            (None, [], b'c') if raw(0) == 0 => {
                if !self.has(Flaw::MissingReply) {
                    self.reply(b"\x1b[?62;22c");
                }
            }
            (None, [], b't') => {
                let (w, h) = (
                    usize::from(self.cell_px.width()),
                    usize::from(self.cell_px.height()),
                );
                let reply = match raw(0) {
                    14 => Some(format!("\x1b[4;{};{}t", h * rows, w * cols)),
                    16 => Some(format!("\x1b[6;{h};{w}t")),
                    18 => Some(format!("\x1b[8;{rows};{cols}t")),
                    _ => None,
                };
                if let Some(reply) = reply {
                    self.reply(reply.as_bytes());
                }
            }
            (Some(b'?'), [], b'h' | b'l') => {
                for mode in &params {
                    self.set_mode(*mode, action == b'h');
                }
            }
            (Some(b'?'), [b'$'], b'p') => {
                let value = match self.mode_state(raw(0)) {
                    Some(true) => 1,
                    Some(false) => 2,
                    None => 0,
                };
                let reply = format!("\x1b[?{};{value}$y", raw(0));
                self.reply(reply.as_bytes());
            }
            (Some(b'?'), [], b'u') => {
                let reply = format!("\x1b[?{}u", self.modes.kitty_keyboard.bits());
                self.reply(reply.as_bytes());
            }
            (Some(b'?'), [], b'n') if raw(0) == 996 => {
                let report = self.scheme.report();
                self.reply(report);
            }
            (Some(b'>'), [], b'u') => {
                let flags = u8::try_from(raw(0) & 0x1f).unwrap_or(0);
                let stack = self.kitty_stack();
                if stack.len() >= 16 {
                    stack.remove(0);
                }
                stack.push(flags);
                self.refresh_kitty();
            }
            (Some(b'<'), [], b'u') => {
                let count = param(0, 1);
                let stack = self.kitty_stack();
                let keep = stack.len().saturating_sub(count);
                stack.truncate(keep);
                self.refresh_kitty();
            }
            (Some(b'='), [], b'u') => {
                let flags = u8::try_from(raw(0) & 0x1f).unwrap_or(0);
                let how = param(1, 1);
                let stack = self.kitty_stack();
                if stack.is_empty() {
                    stack.push(0);
                }
                if let Some(top) = stack.last_mut() {
                    *top = match how {
                        2 => *top | flags,
                        3 => *top & !flags,
                        _ => flags,
                    };
                }
                self.refresh_kitty();
            }
            (Some(b'>'), [], b'q') if raw(0) == 0 => self.reply(b"\x1bP>|juguete\x1b\\"),
            (Some(b'>'), [], b'c') => self.reply(b"\x1b[>0;10;1c"),
            _ => {}
        }
    }

    fn move_to(&mut self, x: usize, y: usize) {
        self.x = x.min(self.cols() - 1);
        self.y = y.min(self.rows() - 1);
        self.pending_wrap = false;
    }

    fn erase_cells(&mut self, y: usize, from: usize, to: usize) {
        let bg = self.pen.bg;
        if let Some(line) = self.line_mut(y) {
            let to = to.min(line.cells.len());
            line.cells[from.min(to)..to].fill(ToyCell::erased(bg));
            line.sanitize();
        }
    }

    fn erase_line(&mut self, how: usize) {
        let (x, y, cols) = (self.x, self.y, self.cols());
        match how {
            0 => {
                self.erase_cells(y, x, cols);
                if let Some(line) = self.line_mut(y) {
                    line.wrapped = false;
                }
            }
            1 => self.erase_cells(y, 0, x + 1),
            2 => {
                self.erase_cells(y, 0, cols);
                if let Some(line) = self.line_mut(y) {
                    line.wrapped = false;
                }
            }
            _ => {}
        }
    }

    fn erase_display(&mut self, how: usize) {
        let (y, rows, cols) = (self.y, self.rows(), self.cols());
        match how {
            0 => {
                self.erase_line(0);
                for row in y + 1..rows {
                    self.erase_cells(row, 0, cols);
                    if let Some(line) = self.line_mut(row) {
                        line.wrapped = false;
                    }
                }
            }
            1 => {
                for row in 0..y {
                    self.erase_cells(row, 0, cols);
                }
                self.erase_line(1);
            }
            2 => {
                for row in 0..rows {
                    self.erase_cells(row, 0, cols);
                    if let Some(line) = self.line_mut(row) {
                        line.wrapped = false;
                    }
                }
            }
            _ => {}
        }
    }

    fn insert_chars(&mut self, count: usize) {
        let (x, y) = (self.x, self.y);
        let bg = self.pen.bg;
        if let Some(line) = self.line_mut(y) {
            let len = line.cells.len();
            for _ in 0..count.min(len - x) {
                line.cells.insert(x, ToyCell::erased(bg));
            }
            line.cells.truncate(len);
            line.sanitize();
        }
        self.pending_wrap = false;
    }

    fn delete_chars(&mut self, count: usize) {
        let (x, y) = (self.x, self.y);
        let bg = self.pen.bg;
        if let Some(line) = self.line_mut(y) {
            let len = line.cells.len();
            let count = count.min(len - x);
            line.cells.drain(x..x + count);
            line.cells.resize(len, ToyCell::erased(bg));
            line.sanitize();
        }
        self.pending_wrap = false;
    }

    fn erase_chars(&mut self, count: usize) {
        let (x, y) = (self.x, self.y);
        self.erase_cells(y, x, x + count);
        self.pending_wrap = false;
    }

    fn insert_lines(&mut self, count: usize) {
        let (y, cols, rows) = (self.y, self.cols(), self.rows());
        let screen = self.screen_mut();
        for _ in 0..count.min(rows - y) {
            screen.insert(y, Line::blank(cols));
        }
        screen.truncate(rows);
        self.x = 0;
        self.pending_wrap = false;
        self.last_cell = None;
    }

    fn delete_lines(&mut self, count: usize) {
        let (y, cols, rows) = (self.y, self.cols(), self.rows());
        let screen = self.screen_mut();
        let count = count.min(rows - y);
        screen.drain(y..y + count);
        screen.resize(rows, Line::blank(cols));
        self.x = 0;
        self.pending_wrap = false;
        self.last_cell = None;
    }

    fn sgr(&mut self, params: &[usize]) {
        if params.is_empty() {
            self.pen = Pen {
                link: self.pen.link.clone(),
                ..Pen::new()
            };
            return;
        }
        let mut index = 0;
        while index < params.len() {
            let value = params[index];
            let attrs = &mut self.pen.attrs;
            let mut set = |flag: CellAttrs| *attrs = attrs.union(flag);
            match value {
                0 => {
                    self.pen = Pen {
                        link: self.pen.link.clone(),
                        ..Pen::new()
                    };
                }
                1 => set(CellAttrs::BOLD),
                2 => set(CellAttrs::FAINT),
                3 => set(CellAttrs::ITALIC),
                4 => self.pen.underline = Underline::Single,
                5 => set(CellAttrs::BLINK),
                7 => set(CellAttrs::INVERSE),
                8 => set(CellAttrs::INVISIBLE),
                9 => set(CellAttrs::STRIKETHROUGH),
                21 => self.pen.underline = Underline::Double,
                22 => self.remove(CellAttrs::BOLD.union(CellAttrs::FAINT)),
                23 => self.remove(CellAttrs::ITALIC),
                24 => self.pen.underline = Underline::None,
                25 => self.remove(CellAttrs::BLINK),
                27 => self.remove(CellAttrs::INVERSE),
                28 => self.remove(CellAttrs::INVISIBLE),
                29 => self.remove(CellAttrs::STRIKETHROUGH),
                53 => set(CellAttrs::OVERLINE),
                55 => self.remove(CellAttrs::OVERLINE),
                30..=37 => self.pen.fg = Color::Indexed(byte(value - 30)),
                39 => self.pen.fg = Color::Default,
                40..=47 => self.pen.bg = Color::Indexed(byte(value - 40)),
                49 => self.pen.bg = Color::Default,
                90..=97 => self.pen.fg = Color::Indexed(byte(value - 90 + 8)),
                100..=107 => self.pen.bg = Color::Indexed(byte(value - 100 + 8)),
                38 | 48 | 58 => {
                    let (color, used) = extended_color(&params[index + 1..]);
                    match (value, color) {
                        (38, Some(color)) => self.pen.fg = color,
                        (48, Some(color)) => self.pen.bg = color,
                        _ => {}
                    }
                    index += used;
                }
                _ => {}
            }
            index += 1;
        }
    }

    fn remove(&mut self, flags: CellAttrs) {
        self.pen.attrs = CellAttrs::from_bits(self.pen.attrs.bits() & !flags.bits());
    }

    fn mode_state(&self, mode: usize) -> Option<bool> {
        let modes = &self.modes;
        Some(match mode {
            1 => modes.app_cursor,
            7 => self.autowrap,
            25 => self.cursor_visible,
            1000 => modes.mouse_tracking == MouseTracking::Normal,
            1002 => modes.mouse_tracking == MouseTracking::Button,
            1003 => modes.mouse_tracking == MouseTracking::Any,
            1004 => modes.focus_events,
            1007 => modes.alternate_scroll,
            1049 => modes.alt_screen,
            2004 => modes.bracketed_paste,
            2026 => modes.sync_output,
            2027 => modes.grapheme_cluster,
            2031 => modes.color_scheme_reports,
            2048 => modes.in_band_size_reports,
            9001 => modes.win32_input,
            _ => return None,
        })
    }

    fn set_mode(&mut self, mode: usize, on: bool) {
        let mouse = |tracking: MouseTracking| if on { tracking } else { MouseTracking::Off };
        match mode {
            1 => self.modes.app_cursor = on,
            7 => {
                self.autowrap = on;
                if !on {
                    self.pending_wrap = false;
                }
            }
            25 => self.cursor_visible = on,
            1000 => self.modes.mouse_tracking = mouse(MouseTracking::Normal),
            1002 => self.modes.mouse_tracking = mouse(MouseTracking::Button),
            1003 => self.modes.mouse_tracking = mouse(MouseTracking::Any),
            1004 => self.modes.focus_events = on,
            1007 => self.modes.alternate_scroll = on,
            1049 => self.switch_screen(on),
            2004 => self.modes.bracketed_paste = on,
            2026 => {
                self.modes.sync_output = on;
                if on {
                    self.sync.open();
                } else {
                    self.sync.close();
                }
            }
            2027 => self.modes.grapheme_cluster = on,
            2031 => self.modes.color_scheme_reports = on,
            2048 => self.modes.in_band_size_reports = on,
            9001 => self.modes.win32_input = on,
            _ => {}
        }
    }

    fn switch_screen(&mut self, alt: bool) {
        if alt == self.alt_active {
            return;
        }
        let cols = self.cols();
        let rows = self.rows();
        if alt {
            self.saved_main = Saved {
                x: self.x,
                y: self.y,
                pen: self.pen.clone(),
            };
            self.alt = vec![Line::blank(cols); rows];
            self.kitty_alt.clear();
            self.alt_active = true;
        } else {
            self.alt_active = false;
            self.x = self.saved_main.x.min(cols - 1);
            self.y = self.saved_main.y.min(rows - 1);
            self.pen = self.saved_main.pen.clone();
        }
        self.modes.alt_screen = alt;
        self.pending_wrap = false;
        self.last_cell = None;
        self.refresh_kitty();
    }

    // --- OSC ------------------------------------------------------------

    fn osc(&mut self, bytes: &[u8]) {
        let text = String::from_utf8_lossy(bytes).into_owned();
        let (command, rest) = text.split_once(';').unwrap_or((text.as_str(), ""));
        match command {
            "0" | "2" => {
                self.title = rest.to_owned();
                self.events.push(TermEvent::Title(rest.to_owned()));
            }
            "7" => self.events.push(TermEvent::Cwd(rest.to_owned())),
            "8" => {
                let uri = rest.split_once(';').map_or("", |(_, uri)| uri);
                self.pen.link = (!uri.is_empty()).then(|| uri.to_owned());
            }
            "9" => {
                if let Some(path) = rest.strip_prefix("9;") {
                    self.events.push(TermEvent::Cwd(path.to_owned()));
                } else if !rest.starts_with("4;") {
                    self.events.push(TermEvent::Notification {
                        title: String::new(),
                        body: rest.to_owned(),
                    });
                }
            }
            "777" => {
                if let Some(notify) = rest.strip_prefix("notify;") {
                    let (title, body) = notify.split_once(';').unwrap_or((notify, ""));
                    self.events.push(TermEvent::Notification {
                        title: title.to_owned(),
                        body: body.to_owned(),
                    });
                }
            }
            "133" => {
                let mut parts = rest.split(';');
                let mark = match parts.next() {
                    Some("A") => Some(PromptMark::PromptStart),
                    Some("B") => Some(PromptMark::InputStart),
                    Some("C") => Some(PromptMark::OutputStart),
                    Some("D") => Some(PromptMark::CommandEnd {
                        exit_code: parts.next().and_then(|code| code.parse().ok()),
                    }),
                    _ => None,
                };
                if let Some(mark) = mark {
                    let line = self.top_line() + self.y as u64;
                    self.events.push(TermEvent::Prompt { mark, line });
                }
            }
            _ => {}
        }
    }

    // --- Fotogramas -----------------------------------------------------

    /// La línea con ese número, si se conserva.
    fn line_at(&self, number: u64) -> Option<&Line> {
        let index = usize::try_from(number.checked_sub(self.evicted)?).ok()?;
        match index.checked_sub(self.history.len()) {
            None => self.history.get(index),
            Some(y) => self.screen().get(y),
        }
    }

    /// La línea que se ve arriba.
    fn seen_top(&self) -> u64 {
        let screen = self.top_line();
        match self.view {
            Some(view) if !self.alt_active => view.clamp(self.evicted, screen),
            _ => screen,
        }
    }

    fn render_row(&self, y: usize) -> FrameRow {
        // Las del historial guardan el ancho que tenían al salir de la pantalla.
        let mut line = self
            .line_at(self.seen_top() + y as u64)
            .cloned()
            .unwrap_or_else(|| Line::blank(self.cols()));
        line.set_cols(self.cols());
        let mut graphemes = Vec::new();
        let mut links: Vec<String> = Vec::new();
        let cells = line
            .cells
            .iter()
            .map(|cell| {
                let grapheme = if cell.extra.is_empty() {
                    0
                } else {
                    graphemes.push(format!("{}{}", cell.ch, cell.extra));
                    u16::try_from(graphemes.len()).unwrap_or(0)
                };
                let link = match &cell.link {
                    None => 0,
                    Some(uri) => {
                        let position = match links.iter().position(|known| known == uri) {
                            Some(position) => position,
                            None => {
                                links.push(uri.clone());
                                links.len() - 1
                            }
                        };
                        u16::try_from(position + 1).unwrap_or(0)
                    }
                };
                let mut ch = cell.ch;
                if self.has(Flaw::WrongCell) && ch == 'E' && grapheme == 0 {
                    ch = 'e';
                }
                Cell {
                    ch,
                    grapheme,
                    width: cell.width,
                    fg: cell.fg,
                    bg: cell.bg,
                    attrs: cell.attrs,
                    underline: cell.underline,
                    underline_color: Color::Default,
                    link,
                }
            })
            .collect();
        FrameRow {
            y: u16::try_from(y).unwrap_or(u16::MAX),
            wrapped: line.wrapped,
            cells,
            graphemes,
            links,
        }
    }

    fn current_frame(&self) -> Frame {
        let (x, y) = self.escaped_cursor.unwrap_or((self.x, self.y));
        // El cursor va con su línea: si no se ve, se da abajo y sin pintar.
        let top_line = self.seen_top();
        let below = usize::try_from(self.top_line() - top_line).unwrap_or(usize::MAX);
        let seen = below == 0 || y.saturating_add(below) < self.rows();
        let y = if seen { y + below } else { self.rows() - 1 };
        Frame {
            size: self.size,
            full: true,
            rows: (0..self.rows()).map(|y| self.render_row(y)).collect(),
            cursor: Cursor {
                x: u16::try_from(x).unwrap_or(u16::MAX),
                y: u16::try_from(y).unwrap_or(u16::MAX),
                visible: self.cursor_visible && seen,
                shape: CursorShape::Block,
                blinking: false,
            },
            modes: self.modes,
            sync_held: false,
            title: self.title.clone(),
            top_line,
            lines: self.bounds(),
        }
    }

    // --- Entrada --------------------------------------------------------

    fn legacy_key(&self, key: &KeyEvent, out: &mut Vec<u8>) {
        if key.action == KeyAction::Release {
            return;
        }
        let mods = key.mods;
        let code = 1
            + u8::from(mods.shift)
            + 2 * u8::from(mods.alt)
            + 4 * u8::from(mods.ctrl)
            + 8 * u8::from(mods.super_key);
        let alt_prefix = |out: &mut Vec<u8>| {
            if mods.alt {
                out.push(0x1b);
            }
        };
        let letter = |out: &mut Vec<u8>, final_byte: u8| {
            if code > 1 {
                out.extend_from_slice(format!("\x1b[1;{code}").as_bytes());
                out.push(final_byte);
            } else if self.modes.app_cursor {
                out.extend_from_slice(&[0x1b, b'O', final_byte]);
            } else {
                out.extend_from_slice(&[0x1b, b'[', final_byte]);
            }
        };
        let tilde = |out: &mut Vec<u8>, number: u8| {
            if code > 1 {
                out.extend_from_slice(format!("\x1b[{number};{code}~").as_bytes());
            } else {
                out.extend_from_slice(format!("\x1b[{number}~").as_bytes());
            }
        };
        match key.key {
            Key::Char(ch) => {
                if mods.ctrl
                    && let Some(control) = control_code(ch)
                {
                    alt_prefix(out);
                    out.push(control);
                    return;
                }
                let text = key
                    .text
                    .clone()
                    .filter(|text| !text.is_empty())
                    .unwrap_or_else(|| {
                        if mods.shift {
                            ch.to_uppercase().collect()
                        } else {
                            ch.to_string()
                        }
                    });
                alt_prefix(out);
                out.extend_from_slice(text.as_bytes());
            }
            Key::Unidentified => {
                if let Some(text) = &key.text {
                    out.extend_from_slice(text.as_bytes());
                }
            }
            Key::Enter => {
                alt_prefix(out);
                out.push(b'\r');
            }
            Key::Tab if mods.shift => out.extend_from_slice(b"\x1b[Z"),
            Key::Tab => {
                alt_prefix(out);
                out.push(b'\t');
            }
            Key::Backspace => {
                alt_prefix(out);
                out.push(if mods.ctrl { 0x08 } else { 0x7f });
            }
            Key::Escape => {
                alt_prefix(out);
                out.push(0x1b);
            }
            Key::ArrowUp => letter(out, if self.has(Flaw::BadKey) { b'B' } else { b'A' }),
            Key::ArrowDown => letter(out, b'B'),
            Key::ArrowRight => letter(out, b'C'),
            Key::ArrowLeft => letter(out, b'D'),
            Key::Home => letter(out, b'H'),
            Key::End => letter(out, b'F'),
            Key::Insert => tilde(out, 2),
            Key::Delete => tilde(out, 3),
            Key::PageUp => tilde(out, 5),
            Key::PageDown => tilde(out, 6),
            Key::F(number @ 1..=4) => {
                let final_byte = b'P' + (number - 1);
                if code > 1 {
                    out.extend_from_slice(format!("\x1b[1;{code}").as_bytes());
                    out.push(final_byte);
                } else {
                    out.extend_from_slice(&[0x1b, b'O', final_byte]);
                }
            }
            Key::F(number @ 5..=12) => {
                let codes = [15, 17, 18, 19, 20, 21, 23, 24];
                if let Some(code) = codes.get(usize::from(number - 5)) {
                    tilde(out, *code);
                }
            }
            Key::F(_) => {}
        }
    }
}

impl TerminalBackend for Toy {
    fn feed(&mut self, bytes: &[u8], replies: &mut Vec<u8>) -> tg_vt::Result<()> {
        self.out.clear();
        if self.has(Flaw::SplitUtf8Lost) {
            self.utf8.clear();
        }
        if self.has(Flaw::PartialOnlyLastFeed)
            && !self.sync.is_held()
            && self
                .delivered
                .as_ref()
                .is_some_and(|delivered| delivered.size == self.size)
        {
            // Lo de antes de este `feed` lo da por entregado.
            self.delivered = Some(self.current_frame());
        }
        for &byte in bytes {
            self.advance(byte);
        }
        replies.append(&mut self.out);
        Ok(())
    }

    fn resize(&mut self, size: GridSize, cell_px: CellPixels) -> tg_vt::Result<()> {
        self.cell_px = cell_px;
        if size == self.size {
            return Ok(());
        }
        let size = if self.has(Flaw::ResizeToWrongSize) {
            GridSize::new(size.cols().saturating_add(1), size.rows()).unwrap_or(size)
        } else {
            size
        };
        let old = (self.x, self.y);
        self.sync.close();
        let old_rows = self.rows();
        let new_rows = usize::from(size.rows());
        let new_cols = usize::from(size.cols());
        if new_rows < old_rows {
            let excess = old_rows - new_rows;
            let main_cursor = if self.alt_active {
                self.saved_main.y
            } else {
                self.y
            };
            let push = (main_cursor + 1).saturating_sub(new_rows).min(excess);
            for _ in 0..push {
                let line = self.main.remove(0);
                self.push_history(line);
            }
            self.main.truncate(new_rows);
            let alt_push = if self.alt_active {
                (self.y + 1).saturating_sub(new_rows).min(excess)
            } else {
                0
            };
            self.alt.drain(..alt_push);
            self.alt.truncate(new_rows);
            if self.alt_active {
                self.saved_main.y = self.saved_main.y.saturating_sub(push);
                self.y = self.y.saturating_sub(alt_push);
            } else {
                self.y = self.y.saturating_sub(push);
            }
        } else {
            self.main.resize(new_rows, Line::blank(new_cols));
            self.alt.resize(new_rows, Line::blank(new_cols));
        }
        for line in self.main.iter_mut().chain(self.alt.iter_mut()) {
            line.set_cols(new_cols);
        }
        self.size = size;
        self.x = self.x.min(new_cols - 1);
        self.y = self.y.min(new_rows - 1);
        self.saved.x = self.saved.x.min(new_cols - 1);
        self.saved.y = self.saved.y.min(new_rows - 1);
        self.saved_main.x = self.saved_main.x.min(new_cols - 1);
        self.saved_main.y = self.saved_main.y.min(new_rows - 1);
        self.escaped_cursor =
            (self.has(Flaw::CursorEscapesOnResize) && old != (self.x, self.y)).then_some(old);
        self.pending_wrap = false;
        self.last_cell = None;
        self.joining = false;
        Ok(())
    }

    fn snapshot(&mut self, kind: SnapshotKind) -> tg_vt::Result<Frame> {
        let mut frame = self.take_snapshot(kind);
        if kind == SnapshotKind::Full && self.has(Flaw::InvalidFullFrame) {
            frame.cursor.x = self.size.cols();
        }
        Ok(frame)
    }

    fn encode_input(&mut self, ev: &InputEvent, out: &mut Vec<u8>) -> tg_vt::Result<()> {
        self.encode(ev, out);
        Ok(())
    }

    fn drain_events(&mut self) -> Vec<TermEvent> {
        std::mem::take(&mut self.events)
    }

    fn next_deadline(&self) -> Option<Instant> {
        self.sync.deadline()
    }

    fn tick(&mut self, now: Instant) {
        if self.has(Flaw::HoldNeverExpires) && self.sync.is_held() {
            return;
        }
        self.sync.tick(now);
    }

    fn set_color_scheme(&mut self, scheme: ColorScheme) -> tg_vt::Result<()> {
        self.scheme = scheme;
        Ok(())
    }

    fn line_bounds(&self) -> LineBounds {
        let mut bounds = self.bounds();
        if self.has(Flaw::BoundsOffByOne) {
            bounds.last += 1;
        }
        bounds
    }

    fn scroll(&mut self, to: Scroll) -> tg_vt::Result<()> {
        if self.has(Flaw::ScrollIgnored)
            || (self.has(Flaw::ScrollByIgnored) && matches!(to, Scroll::By(_)))
            || (self.alt_active && to != Scroll::Bottom)
        {
            return Ok(());
        }
        let screen = self.top_line();
        let top = self.view.unwrap_or(screen);
        self.view = to.target(top, self.evicted, screen);
        Ok(())
    }

    fn text(&self, span: TextSpan) -> tg_vt::Result<String> {
        let Some(span) = span.clamp_to(self.bounds(), self.size.cols()) else {
            return Ok(String::new());
        };
        let mut text = String::new();
        for number in span.from.line..=span.to.line {
            let Some(line) = self.line_at(number) else {
                break;
            };
            let mut line = line.clone();
            for (x, cell) in (0u16..).zip(&mut line.cells) {
                let pos = CellPos::new(number, x);
                if pos < span.from || span.to < pos {
                    *cell = ToyCell::blank();
                }
            }
            text.push_str(&line.text());
            if number < span.to.line && !line.wrapped {
                text.push('\n');
            }
        }
        if self.has(Flaw::SpanLosesLastCell) {
            text.pop();
        }
        Ok(text)
    }

    fn scrollback_text(&self, range: LineRange) -> String {
        let range = range.clamp_to(self.bounds());
        let start = if self.has(Flaw::TextLosesFirstLine) {
            range.start.saturating_add(1).min(range.end)
        } else {
            range.start
        };
        let mut text = String::new();
        for number in start..range.end {
            let Some(line) = self.line_at(number) else {
                break;
            };
            text.push_str(&line.text());
            if number + 1 < range.end && !line.wrapped {
                text.push('\n');
            }
        }
        text
    }
}

impl Toy {
    fn take_snapshot(&mut self, kind: SnapshotKind) -> Frame {
        let current = self.current_frame();
        let held = self.sync.is_held();
        let delivered = self
            .delivered
            .clone()
            .filter(|delivered| delivered.size == self.size);
        if held && let Some(mut frame) = delivered.clone() {
            frame.modes = current.modes;
            frame.sync_held = true;
            frame.full = kind == SnapshotKind::Full;
            if !frame.full {
                frame.rows.clear();
            }
            return frame;
        }
        let mut frame = current.clone();
        frame.sync_held = held;
        if kind == SnapshotKind::SinceLast
            && let Some(delivered) = delivered
        {
            frame.full = false;
            let last = u16::try_from(self.rows() - 1).unwrap_or(u16::MAX);
            frame.rows = current
                .rows
                .iter()
                .zip(&delivered.rows)
                .filter(|(now, before)| now != before)
                .filter(|(now, _)| !(self.has(Flaw::PartialMissesLastRow) && now.y == last))
                .map(|(now, _)| now.clone())
                .collect();
        }
        self.delivered = Some(current);
        frame
    }

    fn encode(&self, ev: &InputEvent, out: &mut Vec<u8>) {
        match ev {
            InputEvent::Paste(text) => {
                if self.modes.bracketed_paste {
                    out.extend_from_slice(b"\x1b[200~");
                    out.extend_from_slice(text.replace("\x1b[201~", "").as_bytes());
                    out.extend_from_slice(b"\x1b[201~");
                } else {
                    out.extend_from_slice(
                        text.replace("\r\n", "\r").replace('\n', "\r").as_bytes(),
                    );
                }
            }
            InputEvent::Focus(gained) => {
                if self.modes.focus_events {
                    out.extend_from_slice(if *gained { b"\x1b[I" } else { b"\x1b[O" });
                }
            }
            InputEvent::Mouse(_) => {}
            InputEvent::Key(key) => match key_encoding(&self.modes, self.input) {
                KeyEncoding::Win32 => encode_win32_key(key, out),
                KeyEncoding::Kitty | KeyEncoding::Legacy => self.legacy_key(key, out),
            },
        }
    }
}

fn initial_modes() -> Modes {
    Modes {
        grapheme_cluster: CORPUS_OPTIONS.grapheme_clustering,
        ..Modes::default()
    }
}

fn byte(value: usize) -> u8 {
    u8::try_from(value).unwrap_or(0)
}

/// Un color de 256 (`5;n`) o RGB (`2;r;g;b`) tras un 38, 48 o 58, y cuántos
/// parámetros usó.
fn extended_color(rest: &[usize]) -> (Option<Color>, usize) {
    match rest.first() {
        Some(5) => (rest.get(1).map(|n| Color::Indexed(byte(*n))), 2),
        Some(2) => match (rest.get(1), rest.get(2), rest.get(3)) {
            (Some(r), Some(g), Some(b)) => (Some(Color::Rgb(byte(*r), byte(*g), byte(*b))), 4),
            _ => (None, rest.len()),
        },
        _ => (None, 1),
    }
}

fn control_code(ch: char) -> Option<u8> {
    match ch {
        'a'..='z' => Some(ch as u8 - b'a' + 1),
        'A'..='Z' => Some(ch as u8 - b'A' + 1),
        '@' | ' ' | '2' => Some(0),
        '[' | '3' => Some(27),
        '\\' | '4' => Some(28),
        ']' | '5' => Some(29),
        '^' | '6' => Some(30),
        '_' | '-' | '7' => Some(31),
        '?' | '8' => Some(127),
        _ => None,
    }
}

/// Caracteres que van al grafema de la celda anterior.
fn is_joiner(ch: char) -> bool {
    matches!(
        u32::from(ch),
        0x0300..=0x036F
            | 0x0483..=0x0489
            | 0x093A..=0x094F
            | 0x0E31
            | 0x0E34..=0x0E3A
            | 0x0E47..=0x0E4E
            | 0x1AB0..=0x1AFF
            | 0x20D0..=0x20FF
            | 0x200D
            | 0xFE00..=0xFE0F
            | 0xFE20..=0xFE2F
            | 0x1F3FB..=0x1F3FF
    )
}

/// Caracteres de dos columnas.
fn is_wide(ch: char) -> bool {
    matches!(
        u32::from(ch),
        0x1100..=0x115F
            | 0x2E80..=0x303E
            | 0x3041..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA000..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE4F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F1E6..=0x1F1FF
            | 0x1F300..=0x1F64F
            | 0x1F900..=0x1F9FF
            | 0x20000..=0x3FFFD
    )
}
