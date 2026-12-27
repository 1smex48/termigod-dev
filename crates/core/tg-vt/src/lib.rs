//! La frontera entre Termigod y el núcleo de terminal.
//!
//! Un núcleo de terminal (libghostty-vt, o `alacritty_terminal` de reserva)
//! interpreta lo que escribe un programa y lleva la pantalla. Este crate fija
//! lo que el resto de Termigod ve de él, sin nombrar ninguno: el trait
//! [`TerminalBackend`] y los datos que entran y salen por él. Cada núcleo
//! tiene su crate, que implementa el trait y es el único que nombra su
//! biblioteca.
//!
//! Qué hay:
//!
//! - [`TerminalBackend`], con [`SnapshotKind`], [`ColorScheme`] y
//!   [`TerminalOptions`], las opciones con las que se construye un backend.
//!   La forma del trait está aprobada en la nota de decisión 0004
//!   («Decisiones (2026-12-17)», punto 8); `set_default_colors` lo añadió la
//!   0007, y `scroll`, otra decisión de la 0004 («Decisiones (2026-12-25),
//!   paquete P22, cambio previo»). Cambiarla exige otra nota.
//! - [`TerminalColors`], con su [`Palette`] de 256 colores [`Rgb`]: los
//!   colores por defecto del terminal, los del tema, con los que el núcleo
//!   contesta a los programas que los preguntan.
//! - [`Frame`]: el fotograma que pinta la vista, con sus filas
//!   ([`FrameRow`]), celdas ([`Cell`]), cursor ([`Cursor`]) y modos
//!   ([`Modes`]). Son datos planos y serializables, sin tipos de ningún
//!   núcleo. Sus invariantes se comprueban con [`Frame::validate`].
//! - [`InputEvent`]: la entrada del usuario (tecla, ratón, pegado y foco) que
//!   el backend convierte en bytes para el programa.
//! - Lo común a los núcleos para codificar las teclas: la regla de entrada
//!   ([`key_encoding`], con [`InputConfig`] y [`KeyEncoding`]), que elige
//!   entre el teclado kitty, win32-input-mode y el formato clásico, y el
//!   codificador de win32-input-mode ([`encode_win32_key`]).
//! - [`SyncHold`] y [`SYNC_HOLD_TIMEOUT`]: la política del plazo de la
//!   salida sincronizada (modo 2026), que cada backend usa para
//!   `next_deadline`, `tick` y [`Frame::sync_held`].
//! - [`TermEvent`]: lo que el terminal cuenta de sí mismo (título,
//!   directorio, avisos, estado del programa, marcas de prompt y campana).
//! - [`GridSize`], que viene de `tg-types`, [`CellPixels`], y la numeración
//!   absoluta de las líneas: [`LineBounds`] y [`LineRange`].
//! - [`Scroll`]: a dónde se mueve por el historial lo que se ve.
//! - Los dos avisos que el trait no tiene por dónde escribir al programa, y
//!   que escribe en el PTY quien llama: [`ColorScheme::report`], el del
//!   cambio de tema (modo 2031), e [`in_band_size_report`], el del cambio de
//!   tamaño (modo 2048).
//! - [`Error`] y [`Result`], el error de los métodos del trait, y
//!   [`FrameError`] y [`CellPixelsError`], los de los tipos con reglas.
//!
//! Con la feature `contract` hay además un módulo `contract`: el contrato
//! común de los backends, sus siete reglas («las respuestas salen en
//! `replies` desde el primer byte», «`snapshot` refleja todo lo alimentado»,
//! la de la retención de la salida sincronizada, la de `tick`, la de las
//! consultas de color, la de moverse por el historial y la del texto entre dos
//! celdas), como funciones que reciben una función que crea un backend y dicen
//! si lo cumple. Es código de pruebas, y por eso va tras una feature: cada
//! backend lo pide en sus `[dev-dependencies]` y lo llama desde sus tests, y la
//! app no lo compila.

#![warn(missing_docs)]

mod backend;
mod colors;
mod error;
mod event;
mod frame;
mod geometry;
mod input;
mod input_rule;
mod options;
mod sync;
mod win32;

#[cfg(any(test, feature = "contract"))]
pub mod contract;

#[cfg(test)]
mod toy;

pub use tg_types::{GridSize, GridSizeError};

pub use backend::{ColorScheme, SnapshotKind, TerminalBackend};
pub use colors::{Palette, Rgb, TerminalColors};
pub use error::{Error, Result};
pub use event::{ProgramState, ProgramStatus, PromptMark, StatusKind, TermEvent};
pub use frame::{
    Cell, CellAttrs, CellWidth, Color, Cursor, CursorShape, Frame, FrameError, FrameRow,
    KittyKeyboardFlags, Modes, MouseTracking, Underline,
};
pub use geometry::{
    CellPixels, CellPixelsError, CellPos, LineBounds, LineRange, Scroll, TextSpan,
    in_band_size_report,
};
pub use input::{
    InputEvent, Key, KeyAction, KeyEvent, Modifiers, MouseButton, MouseEvent, MouseEventKind,
    PhysicalKey, WheelDirection,
};
pub use input_rule::{InputConfig, KeyEncoding, key_encoding};
pub use options::TerminalOptions;
pub use sync::{SYNC_HOLD_TIMEOUT, SyncHold};
pub use win32::encode_win32_key;
