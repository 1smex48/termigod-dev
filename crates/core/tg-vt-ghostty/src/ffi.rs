//! Declaraciones a mano de la parte del ABI de C de libghostty-vt 1.0.2 que
//! usa el backend.
//!
//! Salen de las cabeceras de la versión fijada, no de un generador. Las
//! dejan en `target/native/ghostty-vt-1.0.2/include/ghostty/vt/` `cargo xtask
//! fetch-native`, en Windows, y `cargo xtask build-ghostty`, en Linux y macOS,
//! idénticas en los tres sistemas (lo comprueba `xtask` con sus SHA-256). La
//! base es `spikes/s3-vt/src/ghostty/ffi.rs`, del prototipo S3, que es código
//! del proyecto; aquí se han añadido los tipos y funciones que el prototipo no
//! usaba (estado de la terminal, referencias con seguimiento, ratón,
//! reinicio, tema, cursor del estado de render) y se ha corregido la unión de
//! las secuencias desconocidas, que el prototipo leía con el brazo de APC.
//!
//! Los `enum` de C están declarados como `: int` (`GHOSTTY_ENUM_TYPED`, en
//! `types.h`), así que aquí son `i32`. Que tamaños, alineaciones, posiciones de
//! los campos y valores de los `enum` coinciden con los de la biblioteca lo
//! comprueba un test contra `ghostty_type_json`, el manifiesto de tipos que la
//! propia biblioteca lleva dentro (módulo `tests`, al final), en los tres
//! sistemas.
//!
//! # Lo mismo en los tres sistemas
//!
//! Los tres son de 64 bits (Windows x64, Linux x86_64 y macOS arm64), y las
//! cabeceras de la 1.0.2 solo usan enteros de anchura fija, `size_t`,
//! `intptr_t`, `uintptr_t`, `bool`, `char` (en `const char*`), `float` (en
//! `GhosttyMousePosition`), `double` y `enum` del tamaño de un `int`, que
//! miden lo mismo en los tres; `char` lleva signo en los tres (`c_char` es
//! `i8`). Ningún `long` ni `unsigned long`, que mide 32 bits en Windows y 64
//! en los otros dos (leído en las 36 cabeceras, sin los comentarios). Sin
//! `: int`, en C anterior a C23, cada `enum` acaba en un valor centinela
//! `INT_MAX`, que lo hace del tamaño de un `int`. Así que `usize` es `size_t`
//! y estas declaraciones valen sin cambios en los tres. Cómo se pasan los
//! `struct` por valor (`Point`, `GString`, `MousePosition`) lo decide
//! `extern "C"` en cada sistema.

use std::ffi::{c_char, c_void};

// Lo de arriba solo vale en 64 bits: si un día se enlaza en un sistema de 32,
// que no compile.
const _: () = assert!(size_of::<usize>() == 8 && size_of::<*const c_void>() == 8);

// --- Resultados (`types.h`, `GhosttyResult`) -------------------------------

/// Código de resultado de casi todas las funciones.
pub(crate) type GResult = i32;
pub(crate) const SUCCESS: GResult = 0;
pub(crate) const OUT_OF_MEMORY: GResult = -1;
pub(crate) const INVALID_VALUE: GResult = -2;
pub(crate) const OUT_OF_SPACE: GResult = -3;
pub(crate) const NO_VALUE: GResult = -4;
pub(crate) const IO_ERROR: GResult = -5;
pub(crate) const LIMIT_EXCEEDED: GResult = -6;
pub(crate) const REJECTED: GResult = -7;
pub(crate) const UNSUPPORTED: GResult = -8;

// --- Manejadores opacos ----------------------------------------------------

pub(crate) type Terminal = *mut c_void;
pub(crate) type RenderState = *mut c_void;
pub(crate) type RowIterator = *mut c_void;
pub(crate) type RowCells = *mut c_void;
pub(crate) type Formatter = *mut c_void;
pub(crate) type KeyEncoder = *mut c_void;
pub(crate) type KeyEvent = *mut c_void;
pub(crate) type MouseEncoder = *mut c_void;
pub(crate) type MouseEvent = *mut c_void;
pub(crate) type TrackedGridRef = *mut c_void;
/// `GhosttyCell` y `GhosttyRow`: valores opacos de 64 bits (`screen.h`).
pub(crate) type RawCell = u64;
pub(crate) type RawRow = u64;

// --- Tipos comunes (`types.h`, `color.h`, `style.h`) -----------------------

/// `GhosttyString`: bytes prestados, sin cero al final.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct GString {
    pub(crate) ptr: *const u8,
    pub(crate) len: usize,
}

/// `GhosttyCodepointBuffer`.
#[repr(C)]
#[derive(Debug)]
pub(crate) struct CodepointBuffer {
    pub(crate) ptr: *mut u32,
    pub(crate) cap: usize,
    pub(crate) len: usize,
}

/// `GhosttyColorRgb`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ColorRgb {
    pub(crate) r: u8,
    pub(crate) g: u8,
    pub(crate) b: u8,
}

pub(crate) const STYLE_COLOR_NONE: u8 = 0;
pub(crate) const STYLE_COLOR_PALETTE: u8 = 1;
pub(crate) const STYLE_COLOR_RGB: u8 = 2;

/// `GhosttyStyleColor`: una etiqueta de un byte y una unión de índice de
/// paleta (un byte) o RGB (tres). Con `STYLE_COLOR_PALETTE`, el índice es
/// `value[0]`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct StyleColor {
    pub(crate) tag: u8,
    pub(crate) value: [u8; 3],
}

pub(crate) const STYLE_FLAG_BOLD: u16 = 1 << 0;
pub(crate) const STYLE_FLAG_ITALIC: u16 = 1 << 1;
pub(crate) const STYLE_FLAG_FAINT: u16 = 1 << 2;
pub(crate) const STYLE_FLAG_BLINK: u16 = 1 << 3;
pub(crate) const STYLE_FLAG_INVERSE: u16 = 1 << 4;
pub(crate) const STYLE_FLAG_INVISIBLE: u16 = 1 << 5;
pub(crate) const STYLE_FLAG_STRIKETHROUGH: u16 = 1 << 6;
pub(crate) const STYLE_FLAG_OVERLINE: u16 = 1 << 7;
/// El subrayado va en los bits 8 a 10 (`GHOSTTY_STYLE_UNDERLINE_MASK`).
pub(crate) const STYLE_UNDERLINE_SHIFT: u16 = 8;
pub(crate) const STYLE_UNDERLINE_MASK: u16 = 0x7 << STYLE_UNDERLINE_SHIFT;

// `GhosttySgrUnderline` (`sgr.h`).
pub(crate) const SGR_UNDERLINE_SINGLE: u16 = 1;
pub(crate) const SGR_UNDERLINE_DOUBLE: u16 = 2;
pub(crate) const SGR_UNDERLINE_CURLY: u16 = 3;
pub(crate) const SGR_UNDERLINE_DOTTED: u16 = 4;
pub(crate) const SGR_UNDERLINE_DASHED: u16 = 5;

/// `GhosttyStyle`: 16 bytes en todas las plataformas.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Style {
    pub(crate) fg_color: StyleColor,
    pub(crate) bg_color: StyleColor,
    pub(crate) underline_color: StyleColor,
    pub(crate) flags: u16,
    pub(crate) reserved: u16,
}

// --- Modos (`modes.h`) -----------------------------------------------------

/// `GhosttyTerminalModeConfig`, de `GHOSTTY_TERMINAL_DATA_MODE`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct ModeConfig {
    /// `GhosttyMode`: el número del modo en los bits 0 a 14; el bit 15 dice
    /// si es un modo ANSI (sin `?`).
    pub(crate) mode: u16,
    pub(crate) value: bool,
}

/// Un modo privado de DEC (`CSI ? n h`): el bit 15 a cero
/// (`ghostty_mode_new(n, false)`).
pub(crate) const fn dec_mode(value: u16) -> u16 {
    value & 0x7fff
}

// --- Puntos y referencias (`point.h`, `grid_ref.h`, `selection.h`) ---------

pub(crate) const POINT_TAG_ACTIVE: i32 = 0;
pub(crate) const POINT_TAG_VIEWPORT: i32 = 1;
pub(crate) const POINT_TAG_SCREEN: i32 = 2;

/// `GhosttyPointCoordinate`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct PointCoordinate {
    pub(crate) x: u16,
    pub(crate) y: u32,
}

/// `GhosttyPointValue`.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) union PointValue {
    pub(crate) coordinate: PointCoordinate,
    pub(crate) padding: [u64; 2],
}

/// `GhosttyPoint`.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Point {
    pub(crate) tag: i32,
    pub(crate) value: PointValue,
}

impl Point {
    pub(crate) const fn new(tag: i32, x: u16, y: u32) -> Self {
        Self {
            tag,
            value: PointValue {
                coordinate: PointCoordinate { x, y },
            },
        }
    }
}

// --- Mover la vista por el historial (`terminal.h`) ------------------------

pub(crate) const SCROLL_VIEWPORT_BOTTOM: i32 = 1;
pub(crate) const SCROLL_VIEWPORT_ROW: i32 = 3;

/// `GhosttyTerminalScrollViewportValue`.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) union ScrollViewportValue {
    pub(crate) delta: isize,
    pub(crate) row: usize,
    pub(crate) delta_prompt: isize,
    pub(crate) padding: [u64; 2],
}

/// `GhosttyTerminalScrollViewport`: adónde se mueve la vista.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct ScrollViewport {
    pub(crate) tag: i32,
    pub(crate) value: ScrollViewportValue,
}

impl ScrollViewport {
    /// Abajo del todo: la pantalla.
    pub(crate) const BOTTOM: Self = Self {
        tag: SCROLL_VIEWPORT_BOTTOM,
        value: ScrollViewportValue { padding: [0; 2] },
    };

    /// La fila `row`, contando desde la más antigua, arriba del todo.
    pub(crate) const fn row(row: usize) -> Self {
        Self {
            tag: SCROLL_VIEWPORT_ROW,
            value: ScrollViewportValue { row },
        }
    }
}

/// `GhosttyGridRef`: válida hasta la siguiente llamada que cambie la
/// terminal.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct GridRef {
    pub(crate) node: *mut c_void,
    pub(crate) x: u16,
    pub(crate) y: u16,
}

impl GridRef {
    pub(crate) const ZERO: Self = Self {
        node: std::ptr::null_mut(),
        x: 0,
        y: 0,
    };
}

/// `GhosttySelection`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct Selection {
    pub(crate) start: GridRef,
    pub(crate) end: GridRef,
    pub(crate) rectangle: bool,
}

// --- Datos de las celdas y las filas (`screen.h`) --------------------------

pub(crate) const CELL_DATA_CODEPOINT: i32 = 1;
pub(crate) const CELL_DATA_CONTENT_TAG: i32 = 2;
pub(crate) const CELL_DATA_WIDE: i32 = 3;
pub(crate) const CELL_DATA_HAS_TEXT: i32 = 4;
pub(crate) const CELL_DATA_HAS_STYLING: i32 = 5;
pub(crate) const CELL_DATA_HAS_HYPERLINK: i32 = 7;
pub(crate) const CELL_DATA_COLOR_PALETTE: i32 = 10;
pub(crate) const CELL_DATA_COLOR_RGB: i32 = 11;

pub(crate) const CELL_CONTENT_CODEPOINT: i32 = 0;
pub(crate) const CELL_CONTENT_CODEPOINT_GRAPHEME: i32 = 1;
pub(crate) const CELL_CONTENT_BG_COLOR_PALETTE: i32 = 2;
pub(crate) const CELL_CONTENT_BG_COLOR_RGB: i32 = 3;

pub(crate) const CELL_WIDE_NARROW: i32 = 0;
pub(crate) const CELL_WIDE_WIDE: i32 = 1;
pub(crate) const CELL_WIDE_SPACER_TAIL: i32 = 2;
pub(crate) const CELL_WIDE_SPACER_HEAD: i32 = 3;

pub(crate) const ROW_DATA_WRAP: i32 = 1;
pub(crate) const ROW_DATA_WRAP_CONTINUATION: i32 = 2;

// --- Terminal (`terminal.h`) -----------------------------------------------

// `GhosttyTerminalOption`.
pub(crate) const OPT_USERDATA: i32 = 1;
pub(crate) const OPT_WRITE_PTY: i32 = 2;
pub(crate) const OPT_BELL: i32 = 3;
pub(crate) const OPT_TITLE_CHANGED: i32 = 6;
pub(crate) const OPT_SIZE: i32 = 7;
pub(crate) const OPT_COLOR_SCHEME: i32 = 8;
pub(crate) const OPT_COLOR_FOREGROUND: i32 = 12;
pub(crate) const OPT_COLOR_BACKGROUND: i32 = 13;
pub(crate) const OPT_COLOR_CURSOR: i32 = 14;
pub(crate) const OPT_COLOR_PALETTE: i32 = 15;
pub(crate) const OPT_KITTY_IMAGE_STORAGE_LIMIT: i32 = 16;
pub(crate) const OPT_KITTY_IMAGE_MEDIUM_FILE: i32 = 17;
pub(crate) const OPT_KITTY_IMAGE_MEDIUM_TEMP_FILE: i32 = 18;
pub(crate) const OPT_KITTY_IMAGE_MEDIUM_SHARED_MEM: i32 = 19;
pub(crate) const OPT_APC_MAX_BYTES: i32 = 20;
pub(crate) const OPT_APC_MAX_BYTES_KITTY: i32 = 21;
pub(crate) const OPT_DEFAULT_CURSOR_BLINK: i32 = 24;
pub(crate) const OPT_PWD_CHANGED: i32 = 26;
pub(crate) const OPT_SCROLLBACK_MAX_BYTES: i32 = 28;
pub(crate) const OPT_SCROLLBACK_MAX_LINES: i32 = 29;
pub(crate) const OPT_DESKTOP_NOTIFICATION: i32 = 30;
pub(crate) const OPT_MODE_DEFAULT: i32 = 34;
pub(crate) const OPT_UNKNOWN_SEQUENCE: i32 = 36;
pub(crate) const OPT_UNKNOWN_MAX_BYTES: i32 = 37;
pub(crate) const OPT_CLIPBOARD_WRITE_MAX_BYTES: i32 = 40;
pub(crate) const OPT_RESIZE_PULL_SCROLLBACK: i32 = 41;
pub(crate) const OPT_RENDER_HOLD: i32 = 42;
pub(crate) const OPT_SEMANTIC_PROMPT: i32 = 43;
pub(crate) const OPT_RESET: i32 = 44;
pub(crate) const OPT_PROGRAM_STATUS: i32 = 47;

// `GhosttyTerminalData`.
pub(crate) const DATA_INVALID: i32 = 0;
pub(crate) const DATA_COLS: i32 = 1;
pub(crate) const DATA_ROWS: i32 = 2;
pub(crate) const DATA_CURSOR_X: i32 = 3;
pub(crate) const DATA_CURSOR_Y: i32 = 4;
pub(crate) const DATA_ACTIVE_SCREEN: i32 = 6;
pub(crate) const DATA_KITTY_KEYBOARD_FLAGS: i32 = 8;
pub(crate) const DATA_TITLE: i32 = 12;
pub(crate) const DATA_PWD: i32 = 13;
pub(crate) const DATA_SCROLLBACK_ROWS: i32 = 15;
pub(crate) const DATA_KITTY_IMAGE_STORAGE_LIMIT: i32 = 26;
pub(crate) const DATA_SCROLLBACK_MAX_BYTES: i32 = 34;
pub(crate) const DATA_SCROLLBACK_MAX_LINES: i32 = 35;
pub(crate) const DATA_MODE: i32 = 37;
pub(crate) const DATA_CLIPBOARD_WRITE_MAX_BYTES: i32 = 40;

// `GhosttyTerminalScreen`.
pub(crate) const SCREEN_PRIMARY: i32 = 0;
pub(crate) const SCREEN_ALTERNATE: i32 = 1;

// `GhosttyColorScheme` (`device.h`).
pub(crate) const COLOR_SCHEME_LIGHT: i32 = 0;
pub(crate) const COLOR_SCHEME_DARK: i32 = 1;

// `GhosttyTerminalUnknownSequenceTag`.
pub(crate) const UNKNOWN_SEQUENCE_APC: i32 = 0;
pub(crate) const UNKNOWN_SEQUENCE_OSC: i32 = 1;

// `GhosttyProgramStatusState` y `GhosttyProgramStatusKind`.
pub(crate) const PROGRAM_STATUS_STATE_IDLE: i32 = 0;
pub(crate) const PROGRAM_STATUS_STATE_WORKING: i32 = 1;
pub(crate) const PROGRAM_STATUS_STATE_DONE: i32 = 2;
pub(crate) const PROGRAM_STATUS_STATE_BLOCKED: i32 = 3;
pub(crate) const PROGRAM_STATUS_STATE_ERROR: i32 = 4;
pub(crate) const PROGRAM_STATUS_STATE_CLEAR: i32 = 5;
pub(crate) const PROGRAM_STATUS_KIND_PERMISSION: i32 = 1;
pub(crate) const PROGRAM_STATUS_KIND_QUESTION: i32 = 2;
pub(crate) const PROGRAM_STATUS_KIND_AUTH: i32 = 3;

// `GhosttySemanticPromptKind`.
pub(crate) const SEMANTIC_PROMPT_PROMPT_START: i32 = 1;
pub(crate) const SEMANTIC_PROMPT_INPUT_START: i32 = 2;
pub(crate) const SEMANTIC_PROMPT_OUTPUT_START: i32 = 3;
pub(crate) const SEMANTIC_PROMPT_COMMAND_END: i32 = 4;

/// `GhosttyTerminalDesktopNotification`.
#[repr(C)]
#[derive(Debug)]
pub(crate) struct DesktopNotification {
    pub(crate) title: GString,
    pub(crate) body: GString,
}

/// `GhosttyTerminalProgramStatus`: 80 bytes en 64 bits.
#[repr(C)]
#[derive(Debug)]
pub(crate) struct ProgramStatus {
    pub(crate) state: i32,
    pub(crate) kind: i32,
    pub(crate) progress: i8,
    pub(crate) id: GString,
    pub(crate) app: GString,
    pub(crate) title: GString,
    pub(crate) message: GString,
}

/// `GhosttyTerminalSemanticPrompt`: 48 bytes en 64 bits.
#[repr(C)]
#[derive(Debug)]
pub(crate) struct SemanticPrompt {
    pub(crate) kind: i32,
    pub(crate) prompt_kind: i32,
    pub(crate) has_exit_code: bool,
    pub(crate) exit_code: i32,
    pub(crate) command: GString,
    pub(crate) error: GString,
}

/// `GhosttySizeReportSize` (`size_report.h`): lo que se contesta a
/// `CSI 14/16/18 t` y lo que lleva el aviso del modo 2048.
#[repr(C)]
#[derive(Debug, Default)]
pub(crate) struct SizeReportSize {
    pub(crate) rows: u16,
    pub(crate) columns: u16,
    pub(crate) cell_width: u32,
    pub(crate) cell_height: u32,
}

/// `GhosttyTerminalUnknownStringSequence`, el brazo de APC.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct UnknownStringSequence {
    pub(crate) truncated: bool,
    pub(crate) content: GString,
}

/// `GhosttyTerminalUnknownOscSequence`, el brazo de OSC.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct UnknownOscSequence {
    pub(crate) truncated: bool,
    pub(crate) content: GString,
    /// `GhosttyOscTerminator`: 0 es ST y 1 es BEL.
    pub(crate) terminator: i32,
}

/// `GhosttyTerminalUnknownSequenceValue`. Solo se lee el brazo que dice la
/// etiqueta de [`UnknownSequence`].
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) union UnknownSequenceValue {
    pub(crate) apc: UnknownStringSequence,
    pub(crate) osc: UnknownOscSequence,
    pub(crate) padding: [u64; 16],
}

/// `GhosttyTerminalUnknownSequence`.
#[repr(C)]
pub(crate) struct UnknownSequence {
    pub(crate) tag: i32,
    pub(crate) value: UnknownSequenceValue,
}

pub(crate) type WritePtyFn = extern "C" fn(Terminal, *mut c_void, *const u8, usize);
pub(crate) type NotifyFn = extern "C" fn(Terminal, *mut c_void);
pub(crate) type SizeFn = extern "C" fn(Terminal, *mut c_void, *mut SizeReportSize) -> bool;
pub(crate) type ColorSchemeFn = extern "C" fn(Terminal, *mut c_void, *mut i32) -> bool;
pub(crate) type RenderHoldFn = extern "C" fn(Terminal, *mut c_void, bool);
pub(crate) type DesktopNotificationFn =
    extern "C" fn(Terminal, *mut c_void, *const DesktopNotification);
pub(crate) type ProgramStatusFn = extern "C" fn(Terminal, *mut c_void, *const ProgramStatus);
pub(crate) type SemanticPromptFn = extern "C" fn(Terminal, *mut c_void, *const SemanticPrompt);
pub(crate) type UnknownSequenceFn = extern "C" fn(Terminal, *mut c_void, *const UnknownSequence);

// --- Estado de render (`render.h`) -----------------------------------------

pub(crate) const RENDER_DATA_DIRTY: i32 = 3;
pub(crate) const RENDER_DATA_ROW_ITERATOR: i32 = 4;
pub(crate) const RENDER_DATA_CURSOR: i32 = 18;

pub(crate) const RENDER_DIRTY_FALSE: i32 = 0;
pub(crate) const RENDER_DIRTY_PARTIAL: i32 = 1;
pub(crate) const RENDER_DIRTY_FULL: i32 = 2;

pub(crate) const RENDER_ROW_DATA_DIRTY: i32 = 1;
pub(crate) const RENDER_ROW_DATA_RAW: i32 = 2;
pub(crate) const RENDER_ROW_DATA_CELLS: i32 = 3;

pub(crate) const RENDER_CELLS_DATA_RAW: i32 = 1;
pub(crate) const RENDER_CELLS_DATA_STYLE: i32 = 2;
pub(crate) const RENDER_CELLS_DATA_GRAPHEMES_LEN: i32 = 3;
pub(crate) const RENDER_CELLS_DATA_GRAPHEMES_BUF: i32 = 4;

// `GhosttyCursorStyle` (`types.h`).
pub(crate) const CURSOR_STYLE_BAR: i32 = 0;
pub(crate) const CURSOR_STYLE_BLOCK: i32 = 1;
pub(crate) const CURSOR_STYLE_UNDERLINE: i32 = 2;
pub(crate) const CURSOR_STYLE_BLOCK_HOLLOW: i32 = 3;

/// `GhosttyRenderStateCursor`, estructura con tamaño: se inicia con
/// [`RenderStateCursor::sized`].
#[repr(C)]
#[derive(Debug, Default)]
pub(crate) struct RenderStateCursor {
    pub(crate) size: usize,
    pub(crate) viewport_has_value: bool,
    pub(crate) viewport_x: u16,
    pub(crate) viewport_y: u16,
    pub(crate) wide_tail: bool,
    pub(crate) visible: bool,
    pub(crate) blinking: bool,
    pub(crate) password_input: bool,
    pub(crate) visual_style: i32,
}

impl RenderStateCursor {
    /// Vacía, con `size` puesto, como `GHOSTTY_INIT_SIZED`.
    pub(crate) fn sized() -> Self {
        Self {
            size: size_of::<Self>(),
            ..Self::default()
        }
    }
}

// --- Formateador (`formatter.h`) -------------------------------------------

pub(crate) const FORMATTER_OPT_UNWRAP: i32 = 2;
pub(crate) const FORMATTER_OPT_SELECTION: i32 = 4;

// --- Teclas (`key/event.h`, `key/encoder.h`) -------------------------------

pub(crate) const KEY_ACTION_RELEASE: i32 = 0;
pub(crate) const KEY_ACTION_PRESS: i32 = 1;
pub(crate) const KEY_ACTION_REPEAT: i32 = 2;

pub(crate) const MODS_SHIFT: u16 = 1 << 0;
pub(crate) const MODS_CTRL: u16 = 1 << 1;
pub(crate) const MODS_ALT: u16 = 1 << 2;
pub(crate) const MODS_SUPER: u16 = 1 << 3;
pub(crate) const MODS_CAPS_LOCK: u16 = 1 << 4;

// `GhosttyKey`: solo las que da `tg_vt::Key`.
pub(crate) const KEY_UNIDENTIFIED: i32 = 0;
pub(crate) const KEY_BACKQUOTE: i32 = 1;
pub(crate) const KEY_BACKSLASH: i32 = 2;
pub(crate) const KEY_BRACKET_LEFT: i32 = 3;
pub(crate) const KEY_BRACKET_RIGHT: i32 = 4;
pub(crate) const KEY_COMMA: i32 = 5;
pub(crate) const KEY_DIGIT_0: i32 = 6;
pub(crate) const KEY_EQUAL: i32 = 16;
pub(crate) const KEY_A: i32 = 20;
pub(crate) const KEY_MINUS: i32 = 46;
pub(crate) const KEY_PERIOD: i32 = 47;
pub(crate) const KEY_QUOTE: i32 = 48;
pub(crate) const KEY_SEMICOLON: i32 = 49;
pub(crate) const KEY_SLASH: i32 = 50;
pub(crate) const KEY_BACKSPACE: i32 = 53;
pub(crate) const KEY_ENTER: i32 = 58;
pub(crate) const KEY_SPACE: i32 = 63;
pub(crate) const KEY_TAB: i32 = 64;
pub(crate) const KEY_DELETE: i32 = 68;
pub(crate) const KEY_END: i32 = 69;
pub(crate) const KEY_HOME: i32 = 71;
pub(crate) const KEY_INSERT: i32 = 72;
pub(crate) const KEY_PAGE_DOWN: i32 = 73;
pub(crate) const KEY_PAGE_UP: i32 = 74;
pub(crate) const KEY_ARROW_DOWN: i32 = 75;
pub(crate) const KEY_ARROW_LEFT: i32 = 76;
pub(crate) const KEY_ARROW_RIGHT: i32 = 77;
pub(crate) const KEY_ARROW_UP: i32 = 78;
pub(crate) const KEY_ESCAPE: i32 = 120;
pub(crate) const KEY_F1: i32 = 121;

/// `GHOSTTY_KEY_ENCODER_OPT_KITTY_FLAGS` (`GhosttyKittyKeyFlags`, un byte).
pub(crate) const KEY_ENCODER_OPT_KITTY_FLAGS: i32 = 6;
/// `GHOSTTY_KEY_ENCODER_OPT_MACOS_OPTION_AS_ALT` (`GhosttyOptionAsAlt`): si
/// la tecla Option de macOS cuenta como Alt. Solo cambia algo en macOS.
pub(crate) const KEY_ENCODER_OPT_MACOS_OPTION_AS_ALT: i32 = 7;

// `GhosttyOptionAsAlt` (`key/encoder.h`).
pub(crate) const OPTION_AS_ALT_FALSE: i32 = 0;
pub(crate) const OPTION_AS_ALT_TRUE: i32 = 1;
pub(crate) const OPTION_AS_ALT_LEFT: i32 = 2;
pub(crate) const OPTION_AS_ALT_RIGHT: i32 = 3;

// --- Ratón (`mouse/event.h`, `mouse/encoder.h`) ----------------------------

pub(crate) const MOUSE_ACTION_PRESS: i32 = 0;
pub(crate) const MOUSE_ACTION_RELEASE: i32 = 1;
pub(crate) const MOUSE_ACTION_MOTION: i32 = 2;

pub(crate) const MOUSE_BUTTON_LEFT: i32 = 1;
pub(crate) const MOUSE_BUTTON_RIGHT: i32 = 2;
pub(crate) const MOUSE_BUTTON_MIDDLE: i32 = 3;
pub(crate) const MOUSE_BUTTON_FOUR: i32 = 4;
pub(crate) const MOUSE_BUTTON_FIVE: i32 = 5;
pub(crate) const MOUSE_BUTTON_SIX: i32 = 6;
pub(crate) const MOUSE_BUTTON_SEVEN: i32 = 7;

pub(crate) const MOUSE_ENCODER_OPT_SIZE: i32 = 3;
pub(crate) const MOUSE_ENCODER_OPT_ANY_BUTTON_PRESSED: i32 = 4;

/// `GhosttyMousePosition`, en píxeles de la superficie.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct MousePosition {
    pub(crate) x: f32,
    pub(crate) y: f32,
}

/// `GhosttyMouseEncoderSize`, estructura con tamaño.
#[repr(C)]
#[derive(Debug, Default)]
pub(crate) struct MouseEncoderSize {
    pub(crate) size: usize,
    pub(crate) screen_width: u32,
    pub(crate) screen_height: u32,
    pub(crate) cell_width: u32,
    pub(crate) cell_height: u32,
    pub(crate) padding_top: u32,
    pub(crate) padding_bottom: u32,
    pub(crate) padding_right: u32,
    pub(crate) padding_left: u32,
}

// --- Foco (`focus.h`) y datos de la compilación (`build_info.h`) -----------

pub(crate) const FOCUS_GAINED: i32 = 0;
pub(crate) const FOCUS_LOST: i32 = 1;

pub(crate) const BUILD_INFO_VERSION_MAJOR: i32 = 6;
pub(crate) const BUILD_INFO_VERSION_MINOR: i32 = 7;
pub(crate) const BUILD_INFO_VERSION_PATCH: i32 = 8;

unsafe extern "C" {
    pub(crate) fn ghostty_build_info(data: i32, out: *mut c_void) -> GResult;
    pub(crate) fn ghostty_type_json() -> *const c_char;

    pub(crate) fn ghostty_terminal_new(
        allocator: *const c_void,
        terminal: *mut Terminal,
        cols: u16,
        rows: u16,
    ) -> GResult;
    pub(crate) fn ghostty_terminal_free(terminal: Terminal);
    pub(crate) fn ghostty_terminal_resize(
        terminal: Terminal,
        cols: u16,
        rows: u16,
        cell_width_px: u32,
        cell_height_px: u32,
    ) -> GResult;
    pub(crate) fn ghostty_terminal_set(
        terminal: Terminal,
        option: i32,
        value: *const c_void,
    ) -> GResult;
    pub(crate) fn ghostty_terminal_get(terminal: Terminal, data: i32, out: *mut c_void) -> GResult;
    pub(crate) fn ghostty_terminal_vt_write(terminal: Terminal, data: *const u8, len: usize);
    pub(crate) fn ghostty_terminal_scroll_viewport(
        terminal: Terminal,
        behavior: ScrollViewport,
    ) -> GResult;
    pub(crate) fn ghostty_terminal_grid_ref(
        terminal: Terminal,
        point: Point,
        out: *mut GridRef,
    ) -> GResult;
    pub(crate) fn ghostty_terminal_grid_ref_track(
        terminal: Terminal,
        point: Point,
        out: *mut TrackedGridRef,
    ) -> GResult;

    pub(crate) fn ghostty_tracked_grid_ref_free(tracked: TrackedGridRef);
    pub(crate) fn ghostty_tracked_grid_ref_point(
        tracked: TrackedGridRef,
        tag: i32,
        out: *mut PointCoordinate,
    ) -> GResult;
    pub(crate) fn ghostty_tracked_grid_ref_set(
        tracked: TrackedGridRef,
        terminal: Terminal,
        point: Point,
    ) -> GResult;

    pub(crate) fn ghostty_grid_ref_cell(grid_ref: *const GridRef, out: *mut RawCell) -> GResult;
    pub(crate) fn ghostty_grid_ref_row(grid_ref: *const GridRef, out: *mut RawRow) -> GResult;
    pub(crate) fn ghostty_grid_ref_hyperlink_uri(
        grid_ref: *const GridRef,
        buf: *mut u8,
        buf_len: usize,
        out_written: *mut usize,
    ) -> GResult;

    pub(crate) fn ghostty_render_state_new(
        allocator: *const c_void,
        state: *mut RenderState,
    ) -> GResult;
    pub(crate) fn ghostty_render_state_free(state: RenderState);
    pub(crate) fn ghostty_render_state_update(state: RenderState, terminal: Terminal) -> GResult;
    pub(crate) fn ghostty_render_state_clean(state: RenderState) -> GResult;
    pub(crate) fn ghostty_render_state_get(
        state: RenderState,
        data: i32,
        out: *mut c_void,
    ) -> GResult;

    pub(crate) fn ghostty_render_state_row_iterator_new(
        allocator: *const c_void,
        out: *mut RowIterator,
    ) -> GResult;
    pub(crate) fn ghostty_render_state_row_iterator_free(iterator: RowIterator);
    pub(crate) fn ghostty_render_state_row_iterator_next(iterator: RowIterator) -> bool;
    pub(crate) fn ghostty_render_state_row_get(
        iterator: RowIterator,
        data: i32,
        out: *mut c_void,
    ) -> GResult;

    pub(crate) fn ghostty_render_state_row_cells_new(
        allocator: *const c_void,
        out: *mut RowCells,
    ) -> GResult;
    pub(crate) fn ghostty_render_state_row_cells_free(cells: RowCells);
    pub(crate) fn ghostty_render_state_row_cells_next(cells: RowCells) -> bool;
    pub(crate) fn ghostty_render_state_row_cells_get(
        cells: RowCells,
        data: i32,
        out: *mut c_void,
    ) -> GResult;

    pub(crate) fn ghostty_cell_get(cell: RawCell, data: i32, out: *mut c_void) -> GResult;
    pub(crate) fn ghostty_row_get(row: RawRow, data: i32, out: *mut c_void) -> GResult;

    pub(crate) fn ghostty_formatter_terminal_new(
        allocator: *const c_void,
        formatter: *mut Formatter,
        terminal: Terminal,
    ) -> GResult;
    pub(crate) fn ghostty_formatter_set(
        formatter: Formatter,
        option: i32,
        value: *const c_void,
    ) -> GResult;
    pub(crate) fn ghostty_formatter_format_buf(
        formatter: Formatter,
        buf: *mut u8,
        buf_len: usize,
        out_written: *mut usize,
    ) -> GResult;
    pub(crate) fn ghostty_formatter_free(formatter: Formatter);

    pub(crate) fn ghostty_key_encoder_new(
        allocator: *const c_void,
        encoder: *mut KeyEncoder,
    ) -> GResult;
    pub(crate) fn ghostty_key_encoder_free(encoder: KeyEncoder);
    pub(crate) fn ghostty_key_encoder_set(
        encoder: KeyEncoder,
        option: i32,
        value: *const c_void,
    ) -> GResult;
    pub(crate) fn ghostty_key_encoder_set_from_terminal(
        encoder: KeyEncoder,
        terminal: Terminal,
    ) -> GResult;
    pub(crate) fn ghostty_key_encoder_encode(
        encoder: KeyEncoder,
        event: KeyEvent,
        buf: *mut u8,
        buf_len: usize,
        out_written: *mut usize,
    ) -> GResult;

    pub(crate) fn ghostty_key_event_new(allocator: *const c_void, event: *mut KeyEvent) -> GResult;
    pub(crate) fn ghostty_key_event_free(event: KeyEvent);
    pub(crate) fn ghostty_key_event_set_action(event: KeyEvent, action: i32) -> GResult;
    pub(crate) fn ghostty_key_event_set_key(event: KeyEvent, key: i32) -> GResult;
    pub(crate) fn ghostty_key_event_set_mods(event: KeyEvent, mods: u16) -> GResult;
    pub(crate) fn ghostty_key_event_set_consumed_mods(event: KeyEvent, mods: u16) -> GResult;
    pub(crate) fn ghostty_key_event_set_utf8(event: KeyEvent, utf8: GString) -> GResult;
    pub(crate) fn ghostty_key_event_set_unshifted_codepoint(
        event: KeyEvent,
        codepoint: u32,
    ) -> GResult;
    /// Solo para los tests, que miran qué punto de código recibió el evento.
    #[cfg(test)]
    pub(crate) fn ghostty_key_event_get_unshifted_codepoint(event: KeyEvent) -> u32;

    pub(crate) fn ghostty_mouse_encoder_new(
        allocator: *const c_void,
        encoder: *mut MouseEncoder,
    ) -> GResult;
    pub(crate) fn ghostty_mouse_encoder_free(encoder: MouseEncoder);
    pub(crate) fn ghostty_mouse_encoder_set(
        encoder: MouseEncoder,
        option: i32,
        value: *const c_void,
    ) -> GResult;
    pub(crate) fn ghostty_mouse_encoder_set_from_terminal(
        encoder: MouseEncoder,
        terminal: Terminal,
    ) -> GResult;
    pub(crate) fn ghostty_mouse_encoder_encode(
        encoder: MouseEncoder,
        event: MouseEvent,
        buf: *mut u8,
        buf_len: usize,
        out_written: *mut usize,
    ) -> GResult;

    pub(crate) fn ghostty_mouse_event_new(
        allocator: *const c_void,
        event: *mut MouseEvent,
    ) -> GResult;
    pub(crate) fn ghostty_mouse_event_free(event: MouseEvent);
    pub(crate) fn ghostty_mouse_event_set_action(event: MouseEvent, action: i32) -> GResult;
    pub(crate) fn ghostty_mouse_event_set_button(event: MouseEvent, button: i32) -> GResult;
    pub(crate) fn ghostty_mouse_event_clear_button(event: MouseEvent) -> GResult;
    pub(crate) fn ghostty_mouse_event_set_mods(event: MouseEvent, mods: u16) -> GResult;
    pub(crate) fn ghostty_mouse_event_set_position(
        event: MouseEvent,
        position: MousePosition,
    ) -> GResult;

    pub(crate) fn ghostty_paste_encode(
        data: *mut c_char,
        data_len: usize,
        bracketed: bool,
        buf: *mut u8,
        buf_len: usize,
        out_written: *mut usize,
    ) -> GResult;
    pub(crate) fn ghostty_focus_encode(
        event: i32,
        buf: *mut u8,
        buf_len: usize,
        out_written: *mut usize,
    ) -> GResult;
}

#[cfg(test)]
mod tests {
    //! Las declaraciones de arriba contra el manifiesto de tipos de la
    //! biblioteca enlazada (`ghostty_type_json`, en `types.h`): tamaño y
    //! alineación de los `struct` y las uniones; posición, tamaño y tipo de
    //! cada uno de sus campos; y el valor de cada constante de un `enum`.
    //! Corren en los tres sistemas: en cada uno, contra su biblioteca (la DLL
    //! de Windows y la estática de Linux y de macOS).

    use std::ffi::CStr;
    use std::mem::{align_of, offset_of, size_of};

    use serde_json::Value;

    use super::*;

    /// Cómo nombra el manifiesto el tipo de un campo declarado en Rust: el
    /// entero, `bool`, `f32`, puntero o tabla que es, o el nombre en C del
    /// `struct` o la unión.
    trait Manifested {
        const NAME: &'static str;
    }

    macro_rules! manifested {
        ($($ty:ty => $name:literal),* $(,)?) => {
            $(impl Manifested for $ty {
                const NAME: &'static str = $name;
            })*
        };
    }

    manifested!(
        u8 => "u8",
        u16 => "u16",
        u32 => "u32",
        u64 => "u64",
        // Este crate solo se compila en 64 bits.
        usize => "u64",
        i8 => "i8",
        i32 => "i32",
        isize => "i64",
        bool => "bool",
        f32 => "f32",
        GString => "GhosttyString",
        StyleColor => "GhosttyStyleColor",
        PointCoordinate => "GhosttyPointCoordinate",
        PointValue => "GhosttyPointValue",
        ScrollViewportValue => "GhosttyTerminalScrollViewportValue",
        GridRef => "GhosttyGridRef",
        UnknownStringSequence => "GhosttyTerminalUnknownStringSequence",
        UnknownOscSequence => "GhosttyTerminalUnknownOscSequence",
        UnknownSequenceValue => "GhosttyTerminalUnknownSequenceValue",
    );

    impl<T> Manifested for *const T {
        const NAME: &'static str = "pointer";
    }

    impl<T> Manifested for *mut T {
        const NAME: &'static str = "pointer";
    }

    impl<T, const N: usize> Manifested for [T; N] {
        const NAME: &'static str = "array";
    }

    /// Un campo declarado en Rust: su nombre en C, su posición, su tamaño y
    /// cómo nombra el manifiesto su tipo.
    struct Field {
        name: &'static str,
        offset: usize,
        size: usize,
        ty: &'static str,
    }

    /// Un campo del tipo `T`. `access` solo dice el tipo del campo: no se
    /// llama nunca.
    fn field_of<T, F: Manifested>(
        name: &'static str,
        offset: usize,
        access: fn(&T) -> &F,
    ) -> Field {
        let _ = access;
        Field {
            name,
            offset,
            size: size_of::<F>(),
            ty: F::NAME,
        }
    }

    /// Un campo de un `struct`, con su nombre de Rust o con el que se le da.
    macro_rules! field {
        ($ty:ty, $field:ident) => {
            field!($ty, $field as stringify!($field))
        };
        ($ty:ty, $field:ident as $name:expr) => {
            field_of::<$ty, _>($name, offset_of!($ty, $field), |value| &value.$field)
        };
    }

    /// Un campo de una unión, con su nombre de Rust o con el que se le da.
    macro_rules! union_field {
        ($ty:ty, $field:ident) => {
            union_field!($ty, $field as stringify!($field))
        };
        ($ty:ty, $field:ident as $name:expr) => {
            field_of::<$ty, _>($name, offset_of!($ty, $field), |value| {
                // SAFETY: la función no se llama nunca: solo dice el tipo
                // del campo.
                unsafe { &value.$field }
            })
        };
    }

    /// Si el tipo de un campo en Rust, `rust`, casa con el que da el
    /// manifiesto en `info`. El tamaño se compara aparte.
    fn same_type(manifest: &Value, rust: &str, info: &Value) -> bool {
        let c = info["type"].as_str().unwrap_or_default();
        if rust == c {
            return true;
        }
        let named = &manifest["types"][c];
        match (rust, named["kind"].as_str()) {
            // Un `enum` de C guardado en un entero.
            ("u8" | "u16" | "u32" | "u64" | "i8" | "i32", Some("enum")) => true,
            // Un alias de un entero, o unas banderas sobre él.
            (_, Some("alias")) => named["type"] == rust,
            (_, Some("packed")) => named["underlying"] == rust,
            // Una unión de C declarada en Rust como sus bytes.
            ("array", Some("union")) => true,
            _ => false,
        }
    }

    fn manifest() -> Value {
        // SAFETY: la función no tiene argumentos y devuelve una cadena
        // estática terminada en cero que vive lo que la biblioteca.
        let text = unsafe { CStr::from_ptr(ghostty_type_json()) };
        serde_json::from_str(text.to_str().unwrap()).unwrap()
    }

    /// Un tipo del manifiesto, que tiene que estar.
    fn ty<'a>(manifest: &'a Value, name: &str) -> &'a Value {
        let ty = &manifest["types"][name];
        assert!(ty.is_object(), "el manifiesto no tiene el tipo {name}");
        ty
    }

    /// Comprueba tamaño, alineación y los campos de un `struct` o una unión:
    /// posición, tamaño y tipo de cada uno. Los que el manifiesto tiene de
    /// más tienen que ser relleno (`_padding`).
    fn layout(manifest: &Value, name: &str, size: usize, align: usize, fields: &[Field]) {
        let ty = ty(manifest, name);
        assert_eq!(ty["size"].as_u64(), Some(size as u64), "tamaño de {name}");
        assert_eq!(
            ty["align"].as_u64(),
            Some(align as u64),
            "alineación de {name}"
        );
        let declared = ty["fields"].as_object().unwrap();
        for field in fields {
            let info = declared
                .get(field.name)
                .unwrap_or_else(|| panic!("{name} no tiene el campo {}", field.name));
            assert_eq!(
                info["offset"].as_u64(),
                Some(field.offset as u64),
                "posición de {name}.{}",
                field.name
            );
            assert_eq!(
                info["size"].as_u64(),
                Some(field.size as u64),
                "tamaño de {name}.{}",
                field.name
            );
            assert!(
                same_type(manifest, field.ty, info),
                "tipo de {name}.{}: en Rust, {}; en la biblioteca, {}",
                field.name,
                field.ty,
                info["type"]
            );
        }
        for key in declared.keys() {
            assert!(
                key == "_padding" || fields.iter().any(|field| field.name == key),
                "{name}.{key} no está declarado aquí"
            );
        }
    }

    /// Comprueba que cada constante tiene el valor del `enum` de C.
    fn values(manifest: &Value, name: &str, constants: &[(&str, i64)]) {
        let ty = ty(manifest, name);
        assert_eq!(ty["kind"], "enum", "{name}");
        assert_eq!(ty["underlying"], "i32", "{name}");
        for (short, value) in constants {
            assert_eq!(
                ty["values"][*short].as_i64(),
                Some(*value),
                "{name}: {short}"
            );
        }
    }

    #[test]
    fn los_struct_y_las_uniones_casan_con_la_biblioteca() {
        let m = manifest();
        layout(
            &m,
            "GhosttyString",
            size_of::<GString>(),
            align_of::<GString>(),
            &[field!(GString, ptr), field!(GString, len)],
        );
        layout(
            &m,
            "GhosttyCodepointBuffer",
            size_of::<CodepointBuffer>(),
            align_of::<CodepointBuffer>(),
            &[
                field!(CodepointBuffer, ptr),
                field!(CodepointBuffer, cap),
                field!(CodepointBuffer, len),
            ],
        );
        layout(
            &m,
            "GhosttyColorRgb",
            size_of::<ColorRgb>(),
            align_of::<ColorRgb>(),
            &[
                field!(ColorRgb, r),
                field!(ColorRgb, g),
                field!(ColorRgb, b),
            ],
        );
        layout(
            &m,
            "GhosttyStyleColor",
            size_of::<StyleColor>(),
            align_of::<StyleColor>(),
            &[field!(StyleColor, tag), field!(StyleColor, value)],
        );
        layout(
            &m,
            "GhosttyStyle",
            size_of::<Style>(),
            align_of::<Style>(),
            &[
                field!(Style, fg_color),
                field!(Style, bg_color),
                field!(Style, underline_color),
                field!(Style, flags),
                field!(Style, reserved),
            ],
        );
        layout(
            &m,
            "GhosttyTerminalModeConfig",
            size_of::<ModeConfig>(),
            align_of::<ModeConfig>(),
            &[field!(ModeConfig, mode), field!(ModeConfig, value)],
        );
        layout(
            &m,
            "GhosttyPointCoordinate",
            size_of::<PointCoordinate>(),
            align_of::<PointCoordinate>(),
            &[field!(PointCoordinate, x), field!(PointCoordinate, y)],
        );
        layout(
            &m,
            "GhosttyPointValue",
            size_of::<PointValue>(),
            align_of::<PointValue>(),
            &[
                union_field!(PointValue, coordinate),
                union_field!(PointValue, padding as "_padding"),
            ],
        );
        layout(
            &m,
            "GhosttyPoint",
            size_of::<Point>(),
            align_of::<Point>(),
            &[field!(Point, tag), field!(Point, value)],
        );
        layout(
            &m,
            "GhosttyTerminalScrollViewportValue",
            size_of::<ScrollViewportValue>(),
            align_of::<ScrollViewportValue>(),
            &[
                union_field!(ScrollViewportValue, delta),
                union_field!(ScrollViewportValue, row),
                union_field!(ScrollViewportValue, delta_prompt),
                union_field!(ScrollViewportValue, padding as "_padding"),
            ],
        );
        layout(
            &m,
            "GhosttyTerminalScrollViewport",
            size_of::<ScrollViewport>(),
            align_of::<ScrollViewport>(),
            &[field!(ScrollViewport, tag), field!(ScrollViewport, value)],
        );
        layout(
            &m,
            "GhosttyGridRef",
            size_of::<GridRef>(),
            align_of::<GridRef>(),
            &[
                field!(GridRef, node),
                field!(GridRef, x),
                field!(GridRef, y),
            ],
        );
        layout(
            &m,
            "GhosttySelection",
            size_of::<Selection>(),
            align_of::<Selection>(),
            &[
                field!(Selection, start),
                field!(Selection, end),
                field!(Selection, rectangle),
            ],
        );
        layout(
            &m,
            "GhosttyTerminalDesktopNotification",
            size_of::<DesktopNotification>(),
            align_of::<DesktopNotification>(),
            &[
                field!(DesktopNotification, title),
                field!(DesktopNotification, body),
            ],
        );
        layout(
            &m,
            "GhosttyTerminalProgramStatus",
            size_of::<ProgramStatus>(),
            align_of::<ProgramStatus>(),
            &[
                field!(ProgramStatus, state),
                field!(ProgramStatus, kind),
                field!(ProgramStatus, progress),
                field!(ProgramStatus, id),
                field!(ProgramStatus, app),
                field!(ProgramStatus, title),
                field!(ProgramStatus, message),
            ],
        );
        layout(
            &m,
            "GhosttyTerminalSemanticPrompt",
            size_of::<SemanticPrompt>(),
            align_of::<SemanticPrompt>(),
            &[
                field!(SemanticPrompt, kind),
                field!(SemanticPrompt, prompt_kind),
                field!(SemanticPrompt, has_exit_code),
                field!(SemanticPrompt, exit_code),
                field!(SemanticPrompt, command),
                field!(SemanticPrompt, error),
            ],
        );
        layout(
            &m,
            "GhosttySizeReportSize",
            size_of::<SizeReportSize>(),
            align_of::<SizeReportSize>(),
            &[
                field!(SizeReportSize, rows),
                field!(SizeReportSize, columns),
                field!(SizeReportSize, cell_width),
                field!(SizeReportSize, cell_height),
            ],
        );
        layout(
            &m,
            "GhosttyTerminalUnknownStringSequence",
            size_of::<UnknownStringSequence>(),
            align_of::<UnknownStringSequence>(),
            &[
                field!(UnknownStringSequence, truncated),
                field!(UnknownStringSequence, content),
            ],
        );
        layout(
            &m,
            "GhosttyTerminalUnknownOscSequence",
            size_of::<UnknownOscSequence>(),
            align_of::<UnknownOscSequence>(),
            &[
                field!(UnknownOscSequence, truncated),
                field!(UnknownOscSequence, content),
                field!(UnknownOscSequence, terminator),
            ],
        );
        layout(
            &m,
            "GhosttyTerminalUnknownSequenceValue",
            size_of::<UnknownSequenceValue>(),
            align_of::<UnknownSequenceValue>(),
            &[
                union_field!(UnknownSequenceValue, apc),
                union_field!(UnknownSequenceValue, osc),
                union_field!(UnknownSequenceValue, padding as "_padding"),
            ],
        );
        layout(
            &m,
            "GhosttyTerminalUnknownSequence",
            size_of::<UnknownSequence>(),
            align_of::<UnknownSequence>(),
            &[field!(UnknownSequence, tag), field!(UnknownSequence, value)],
        );
        layout(
            &m,
            "GhosttyRenderStateCursor",
            size_of::<RenderStateCursor>(),
            align_of::<RenderStateCursor>(),
            &[
                field!(RenderStateCursor, size),
                field!(RenderStateCursor, viewport_has_value),
                field!(RenderStateCursor, viewport_x),
                field!(RenderStateCursor, viewport_y),
                field!(RenderStateCursor, wide_tail),
                field!(RenderStateCursor, visible),
                field!(RenderStateCursor, blinking),
                field!(RenderStateCursor, password_input),
                field!(RenderStateCursor, visual_style),
            ],
        );
        layout(
            &m,
            "GhosttyMousePosition",
            size_of::<MousePosition>(),
            align_of::<MousePosition>(),
            &[field!(MousePosition, x), field!(MousePosition, y)],
        );
        layout(
            &m,
            "GhosttyMouseEncoderSize",
            size_of::<MouseEncoderSize>(),
            align_of::<MouseEncoderSize>(),
            &[
                field!(MouseEncoderSize, size),
                field!(MouseEncoderSize, screen_width),
                field!(MouseEncoderSize, screen_height),
                field!(MouseEncoderSize, cell_width),
                field!(MouseEncoderSize, cell_height),
                field!(MouseEncoderSize, padding_top),
                field!(MouseEncoderSize, padding_bottom),
                field!(MouseEncoderSize, padding_right),
                field!(MouseEncoderSize, padding_left),
            ],
        );
    }

    #[test]
    fn las_banderas_de_estilo_casan_con_la_biblioteca() {
        let m = manifest();
        let flags = ty(&m, "GhosttyStyleFlags");
        assert_eq!(flags["underlying"], "u16");
        let bit = |name: &str| 1u16 << flags["bits"][name]["lsb"].as_u64().unwrap();
        assert_eq!(STYLE_FLAG_BOLD, bit("bold"));
        assert_eq!(STYLE_FLAG_ITALIC, bit("italic"));
        assert_eq!(STYLE_FLAG_FAINT, bit("faint"));
        assert_eq!(STYLE_FLAG_BLINK, bit("blink"));
        assert_eq!(STYLE_FLAG_INVERSE, bit("inverse"));
        assert_eq!(STYLE_FLAG_INVISIBLE, bit("invisible"));
        assert_eq!(STYLE_FLAG_STRIKETHROUGH, bit("strikethrough"));
        assert_eq!(STYLE_FLAG_OVERLINE, bit("overline"));
        let underline = &flags["bits"]["underline"];
        assert_eq!(
            underline["lsb"].as_u64(),
            Some(u64::from(STYLE_UNDERLINE_SHIFT))
        );
        assert_eq!(
            ((1u16 << underline["width"].as_u64().unwrap()) - 1) << STYLE_UNDERLINE_SHIFT,
            STYLE_UNDERLINE_MASK
        );
        assert_eq!(ty(&m, "GhosttyMods")["size"].as_u64(), Some(2));
    }

    #[test]
    fn los_valores_de_los_enum_casan_con_la_biblioteca() {
        let m = manifest();
        values(
            &m,
            "GhosttyResult",
            &[
                ("SUCCESS", SUCCESS.into()),
                ("OUT_OF_MEMORY", OUT_OF_MEMORY.into()),
                ("INVALID_VALUE", INVALID_VALUE.into()),
                ("OUT_OF_SPACE", OUT_OF_SPACE.into()),
                ("NO_VALUE", NO_VALUE.into()),
                ("IO_ERROR", IO_ERROR.into()),
                ("LIMIT_EXCEEDED", LIMIT_EXCEEDED.into()),
                ("REJECTED", REJECTED.into()),
                ("UNSUPPORTED", UNSUPPORTED.into()),
            ],
        );
        values(
            &m,
            "GhosttyStyleColorTag",
            &[
                ("NONE", STYLE_COLOR_NONE.into()),
                ("PALETTE", STYLE_COLOR_PALETTE.into()),
                ("RGB", STYLE_COLOR_RGB.into()),
            ],
        );
        values(
            &m,
            "GhosttySgrUnderline",
            &[
                ("SINGLE", SGR_UNDERLINE_SINGLE.into()),
                ("DOUBLE", SGR_UNDERLINE_DOUBLE.into()),
                ("CURLY", SGR_UNDERLINE_CURLY.into()),
                ("DOTTED", SGR_UNDERLINE_DOTTED.into()),
                ("DASHED", SGR_UNDERLINE_DASHED.into()),
            ],
        );
        values(
            &m,
            "GhosttyPointTag",
            &[
                ("ACTIVE", POINT_TAG_ACTIVE.into()),
                ("VIEWPORT", POINT_TAG_VIEWPORT.into()),
                ("SCREEN", POINT_TAG_SCREEN.into()),
            ],
        );
        values(
            &m,
            "GhosttyTerminalScrollViewportTag",
            &[
                ("BOTTOM", SCROLL_VIEWPORT_BOTTOM.into()),
                ("ROW", SCROLL_VIEWPORT_ROW.into()),
            ],
        );
        values(
            &m,
            "GhosttyCellData",
            &[
                ("CODEPOINT", CELL_DATA_CODEPOINT.into()),
                ("CONTENT_TAG", CELL_DATA_CONTENT_TAG.into()),
                ("WIDE", CELL_DATA_WIDE.into()),
                ("HAS_TEXT", CELL_DATA_HAS_TEXT.into()),
                ("HAS_STYLING", CELL_DATA_HAS_STYLING.into()),
                ("HAS_HYPERLINK", CELL_DATA_HAS_HYPERLINK.into()),
                ("COLOR_PALETTE", CELL_DATA_COLOR_PALETTE.into()),
                ("COLOR_RGB", CELL_DATA_COLOR_RGB.into()),
            ],
        );
        values(
            &m,
            "GhosttyCellContentTag",
            &[
                ("CODEPOINT", CELL_CONTENT_CODEPOINT.into()),
                ("CODEPOINT_GRAPHEME", CELL_CONTENT_CODEPOINT_GRAPHEME.into()),
                ("BG_COLOR_PALETTE", CELL_CONTENT_BG_COLOR_PALETTE.into()),
                ("BG_COLOR_RGB", CELL_CONTENT_BG_COLOR_RGB.into()),
            ],
        );
        values(
            &m,
            "GhosttyCellWide",
            &[
                ("NARROW", CELL_WIDE_NARROW.into()),
                ("WIDE", CELL_WIDE_WIDE.into()),
                ("SPACER_TAIL", CELL_WIDE_SPACER_TAIL.into()),
                ("SPACER_HEAD", CELL_WIDE_SPACER_HEAD.into()),
            ],
        );
        values(
            &m,
            "GhosttyRowData",
            &[
                ("WRAP", ROW_DATA_WRAP.into()),
                ("WRAP_CONTINUATION", ROW_DATA_WRAP_CONTINUATION.into()),
            ],
        );
        values(
            &m,
            "GhosttyTerminalOption",
            &[
                ("USERDATA", OPT_USERDATA.into()),
                ("WRITE_PTY", OPT_WRITE_PTY.into()),
                ("BELL", OPT_BELL.into()),
                ("TITLE_CHANGED", OPT_TITLE_CHANGED.into()),
                ("SIZE", OPT_SIZE.into()),
                ("COLOR_SCHEME", OPT_COLOR_SCHEME.into()),
                ("COLOR_FOREGROUND", OPT_COLOR_FOREGROUND.into()),
                ("COLOR_BACKGROUND", OPT_COLOR_BACKGROUND.into()),
                ("COLOR_CURSOR", OPT_COLOR_CURSOR.into()),
                ("COLOR_PALETTE", OPT_COLOR_PALETTE.into()),
                (
                    "KITTY_IMAGE_STORAGE_LIMIT",
                    OPT_KITTY_IMAGE_STORAGE_LIMIT.into(),
                ),
                (
                    "KITTY_IMAGE_MEDIUM_FILE",
                    OPT_KITTY_IMAGE_MEDIUM_FILE.into(),
                ),
                (
                    "KITTY_IMAGE_MEDIUM_TEMP_FILE",
                    OPT_KITTY_IMAGE_MEDIUM_TEMP_FILE.into(),
                ),
                (
                    "KITTY_IMAGE_MEDIUM_SHARED_MEM",
                    OPT_KITTY_IMAGE_MEDIUM_SHARED_MEM.into(),
                ),
                ("APC_MAX_BYTES", OPT_APC_MAX_BYTES.into()),
                ("APC_MAX_BYTES_KITTY", OPT_APC_MAX_BYTES_KITTY.into()),
                ("DEFAULT_CURSOR_BLINK", OPT_DEFAULT_CURSOR_BLINK.into()),
                ("PWD_CHANGED", OPT_PWD_CHANGED.into()),
                ("SCROLLBACK_MAX_BYTES", OPT_SCROLLBACK_MAX_BYTES.into()),
                ("SCROLLBACK_MAX_LINES", OPT_SCROLLBACK_MAX_LINES.into()),
                ("DESKTOP_NOTIFICATION", OPT_DESKTOP_NOTIFICATION.into()),
                ("MODE_DEFAULT", OPT_MODE_DEFAULT.into()),
                ("UNKNOWN_SEQUENCE", OPT_UNKNOWN_SEQUENCE.into()),
                ("UNKNOWN_MAX_BYTES", OPT_UNKNOWN_MAX_BYTES.into()),
                (
                    "CLIPBOARD_WRITE_MAX_BYTES",
                    OPT_CLIPBOARD_WRITE_MAX_BYTES.into(),
                ),
                ("RESIZE_PULL_SCROLLBACK", OPT_RESIZE_PULL_SCROLLBACK.into()),
                ("RENDER_HOLD", OPT_RENDER_HOLD.into()),
                ("SEMANTIC_PROMPT", OPT_SEMANTIC_PROMPT.into()),
                ("RESET", OPT_RESET.into()),
                ("PROGRAM_STATUS", OPT_PROGRAM_STATUS.into()),
            ],
        );
        values(
            &m,
            "GhosttyTerminalData",
            &[
                ("INVALID", DATA_INVALID.into()),
                ("COLS", DATA_COLS.into()),
                ("ROWS", DATA_ROWS.into()),
                ("CURSOR_X", DATA_CURSOR_X.into()),
                ("CURSOR_Y", DATA_CURSOR_Y.into()),
                ("ACTIVE_SCREEN", DATA_ACTIVE_SCREEN.into()),
                ("KITTY_KEYBOARD_FLAGS", DATA_KITTY_KEYBOARD_FLAGS.into()),
                ("TITLE", DATA_TITLE.into()),
                ("PWD", DATA_PWD.into()),
                ("SCROLLBACK_ROWS", DATA_SCROLLBACK_ROWS.into()),
                (
                    "KITTY_IMAGE_STORAGE_LIMIT",
                    DATA_KITTY_IMAGE_STORAGE_LIMIT.into(),
                ),
                ("SCROLLBACK_MAX_BYTES", DATA_SCROLLBACK_MAX_BYTES.into()),
                ("SCROLLBACK_MAX_LINES", DATA_SCROLLBACK_MAX_LINES.into()),
                ("MODE", DATA_MODE.into()),
                (
                    "CLIPBOARD_WRITE_MAX_BYTES",
                    DATA_CLIPBOARD_WRITE_MAX_BYTES.into(),
                ),
            ],
        );
        values(
            &m,
            "GhosttyTerminalScreen",
            &[
                ("PRIMARY", SCREEN_PRIMARY.into()),
                ("ALTERNATE", SCREEN_ALTERNATE.into()),
            ],
        );
        values(
            &m,
            "GhosttyColorScheme",
            &[
                ("LIGHT", COLOR_SCHEME_LIGHT.into()),
                ("DARK", COLOR_SCHEME_DARK.into()),
            ],
        );
        values(
            &m,
            "GhosttyTerminalUnknownSequenceTag",
            &[
                ("APC", UNKNOWN_SEQUENCE_APC.into()),
                ("OSC", UNKNOWN_SEQUENCE_OSC.into()),
            ],
        );
        values(
            &m,
            "GhosttyProgramStatusState",
            &[
                ("IDLE", PROGRAM_STATUS_STATE_IDLE.into()),
                ("WORKING", PROGRAM_STATUS_STATE_WORKING.into()),
                ("DONE", PROGRAM_STATUS_STATE_DONE.into()),
                ("BLOCKED", PROGRAM_STATUS_STATE_BLOCKED.into()),
                ("ERROR", PROGRAM_STATUS_STATE_ERROR.into()),
                ("CLEAR", PROGRAM_STATUS_STATE_CLEAR.into()),
            ],
        );
        values(
            &m,
            "GhosttyProgramStatusKind",
            &[
                ("PERMISSION", PROGRAM_STATUS_KIND_PERMISSION.into()),
                ("QUESTION", PROGRAM_STATUS_KIND_QUESTION.into()),
                ("AUTH", PROGRAM_STATUS_KIND_AUTH.into()),
            ],
        );
        values(
            &m,
            "GhosttySemanticPromptKind",
            &[
                ("PROMPT_START", SEMANTIC_PROMPT_PROMPT_START.into()),
                ("INPUT_START", SEMANTIC_PROMPT_INPUT_START.into()),
                ("OUTPUT_START", SEMANTIC_PROMPT_OUTPUT_START.into()),
                ("COMMAND_END", SEMANTIC_PROMPT_COMMAND_END.into()),
            ],
        );
        values(
            &m,
            "GhosttyRenderStateData",
            &[
                ("DIRTY", RENDER_DATA_DIRTY.into()),
                ("ROW_ITERATOR", RENDER_DATA_ROW_ITERATOR.into()),
                ("CURSOR", RENDER_DATA_CURSOR.into()),
            ],
        );
        values(
            &m,
            "GhosttyRenderStateDirty",
            &[
                ("FALSE", RENDER_DIRTY_FALSE.into()),
                ("PARTIAL", RENDER_DIRTY_PARTIAL.into()),
                ("FULL", RENDER_DIRTY_FULL.into()),
            ],
        );
        values(
            &m,
            "GhosttyRenderStateRowData",
            &[
                ("DIRTY", RENDER_ROW_DATA_DIRTY.into()),
                ("RAW", RENDER_ROW_DATA_RAW.into()),
                ("CELLS", RENDER_ROW_DATA_CELLS.into()),
            ],
        );
        values(
            &m,
            "GhosttyRenderStateRowCellsData",
            &[
                ("RAW", RENDER_CELLS_DATA_RAW.into()),
                ("STYLE", RENDER_CELLS_DATA_STYLE.into()),
                ("GRAPHEMES_LEN", RENDER_CELLS_DATA_GRAPHEMES_LEN.into()),
                ("GRAPHEMES_BUF", RENDER_CELLS_DATA_GRAPHEMES_BUF.into()),
            ],
        );
        values(
            &m,
            "GhosttyCursorStyle",
            &[
                ("BAR", CURSOR_STYLE_BAR.into()),
                ("BLOCK", CURSOR_STYLE_BLOCK.into()),
                ("UNDERLINE", CURSOR_STYLE_UNDERLINE.into()),
                ("BLOCK_HOLLOW", CURSOR_STYLE_BLOCK_HOLLOW.into()),
            ],
        );
        values(
            &m,
            "GhosttyFormatterOption",
            &[
                ("UNWRAP", FORMATTER_OPT_UNWRAP.into()),
                ("SELECTION", FORMATTER_OPT_SELECTION.into()),
            ],
        );
        values(
            &m,
            "GhosttyKeyAction",
            &[
                ("RELEASE", KEY_ACTION_RELEASE.into()),
                ("PRESS", KEY_ACTION_PRESS.into()),
                ("REPEAT", KEY_ACTION_REPEAT.into()),
            ],
        );
        values(
            &m,
            "GhosttyKeyEncoderOption",
            &[
                ("KITTY_FLAGS", KEY_ENCODER_OPT_KITTY_FLAGS.into()),
                (
                    "MACOS_OPTION_AS_ALT",
                    KEY_ENCODER_OPT_MACOS_OPTION_AS_ALT.into(),
                ),
            ],
        );
        values(
            &m,
            "GhosttyOptionAsAlt",
            &[
                ("FALSE", OPTION_AS_ALT_FALSE.into()),
                ("TRUE", OPTION_AS_ALT_TRUE.into()),
                ("LEFT", OPTION_AS_ALT_LEFT.into()),
                ("RIGHT", OPTION_AS_ALT_RIGHT.into()),
            ],
        );
        values(
            &m,
            "GhosttyKey",
            &[
                ("UNIDENTIFIED", KEY_UNIDENTIFIED.into()),
                ("BACKQUOTE", KEY_BACKQUOTE.into()),
                ("BACKSLASH", KEY_BACKSLASH.into()),
                ("BRACKET_LEFT", KEY_BRACKET_LEFT.into()),
                ("BRACKET_RIGHT", KEY_BRACKET_RIGHT.into()),
                ("COMMA", KEY_COMMA.into()),
                ("DIGIT_0", KEY_DIGIT_0.into()),
                ("DIGIT_9", i64::from(KEY_DIGIT_0) + 9),
                ("EQUAL", KEY_EQUAL.into()),
                ("A", KEY_A.into()),
                ("Z", i64::from(KEY_A) + 25),
                ("MINUS", KEY_MINUS.into()),
                ("PERIOD", KEY_PERIOD.into()),
                ("QUOTE", KEY_QUOTE.into()),
                ("SEMICOLON", KEY_SEMICOLON.into()),
                ("SLASH", KEY_SLASH.into()),
                ("BACKSPACE", KEY_BACKSPACE.into()),
                ("ENTER", KEY_ENTER.into()),
                ("SPACE", KEY_SPACE.into()),
                ("TAB", KEY_TAB.into()),
                ("DELETE", KEY_DELETE.into()),
                ("END", KEY_END.into()),
                ("HOME", KEY_HOME.into()),
                ("INSERT", KEY_INSERT.into()),
                ("PAGE_DOWN", KEY_PAGE_DOWN.into()),
                ("PAGE_UP", KEY_PAGE_UP.into()),
                ("ARROW_DOWN", KEY_ARROW_DOWN.into()),
                ("ARROW_LEFT", KEY_ARROW_LEFT.into()),
                ("ARROW_RIGHT", KEY_ARROW_RIGHT.into()),
                ("ARROW_UP", KEY_ARROW_UP.into()),
                ("ESCAPE", KEY_ESCAPE.into()),
                ("F1", KEY_F1.into()),
                ("F24", i64::from(KEY_F1) + 23),
            ],
        );
        values(
            &m,
            "GhosttyMouseAction",
            &[
                ("PRESS", MOUSE_ACTION_PRESS.into()),
                ("RELEASE", MOUSE_ACTION_RELEASE.into()),
                ("MOTION", MOUSE_ACTION_MOTION.into()),
            ],
        );
        values(
            &m,
            "GhosttyMouseButton",
            &[
                ("LEFT", MOUSE_BUTTON_LEFT.into()),
                ("RIGHT", MOUSE_BUTTON_RIGHT.into()),
                ("MIDDLE", MOUSE_BUTTON_MIDDLE.into()),
                ("FOUR", MOUSE_BUTTON_FOUR.into()),
                ("FIVE", MOUSE_BUTTON_FIVE.into()),
                ("SIX", MOUSE_BUTTON_SIX.into()),
                ("SEVEN", MOUSE_BUTTON_SEVEN.into()),
            ],
        );
        values(
            &m,
            "GhosttyMouseEncoderOption",
            &[
                ("SIZE", MOUSE_ENCODER_OPT_SIZE.into()),
                (
                    "ANY_BUTTON_PRESSED",
                    MOUSE_ENCODER_OPT_ANY_BUTTON_PRESSED.into(),
                ),
            ],
        );
        values(
            &m,
            "GhosttyFocusEvent",
            &[("GAINED", FOCUS_GAINED.into()), ("LOST", FOCUS_LOST.into())],
        );
        values(
            &m,
            "GhosttyBuildInfo",
            &[
                ("VERSION_MAJOR", BUILD_INFO_VERSION_MAJOR.into()),
                ("VERSION_MINOR", BUILD_INFO_VERSION_MINOR.into()),
                ("VERSION_PATCH", BUILD_INFO_VERSION_PATCH.into()),
            ],
        );
    }

    #[test]
    fn el_manifiesto_es_de_la_version_fijada() {
        let m = manifest();
        assert_eq!(m["library_version"], "1.0.2");
    }
}
