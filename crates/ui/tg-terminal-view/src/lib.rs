//! La vista de un terminal.
//!
//! [`TerminalView`] es una vista de GPUI por terminal. Guarda su pantalla, le aplica lo
//! que llega del núcleo y la pinta: los fondos, el texto en su rejilla con el contraste
//! mínimo, las líneas, las cajas y los bloques, y el cursor. Con el sitio que le dan
//! calcula las columnas y las filas, y se las manda al núcleo.
//!
//! Con el foco, le manda al programa lo que se escribe: las teclas, con lo que piden los
//! tres formatos de `tg-vt`, y lo que da un método de entrada, que mientras se compone se
//! pinta en el cursor. Los atajos de la app van antes. Cuando el programa acaba, las teclas
//! dejan de ser suyas.
//!
//! El ratón es del programa si lo pide. Con Mayús, o con la vista subida por el historial,
//! es de la vista: la rueda y la barra mueven el historial, arrastrar selecciona, y con
//! Ctrl, o Cmd en macOS, un enlace enseña a dónde lleva y se abre. Copiar y pegar son
//! [acciones](actions), con las teclas de cada sistema.
//!
//! La abre quien recibe [`Event::Opened`](tg_core::Event::Opened), y le pasa los
//! [`Event::Updated`](tg_core::Event::Updated) de su terminal. Para que copiar funcione, le
//! pasa también los [`Event::TextRead`](tg_core::Event::TextRead) y los errores de
//! [`Request::ReadText`](tg_core::Request::ReadText):
//!
//! ```no_run
//! # use std::sync::Arc;
//! # use gpui::{App, AppContext, Entity, Window};
//! # use tg_core::{CoreHandle, Event, TermUpdate};
//! # use tg_settings::Settings;
//! # use tg_terminal_view::TerminalView;
//! # use tg_types::TerminalId;
//! # use tg_vt::{Frame, TextSpan};
//! # fn opened(
//! #     terminal: TerminalId, screen: Frame, core: Arc<CoreHandle>, settings: &Settings,
//! #     window: &mut Window, cx: &mut App,
//! # ) -> Entity<TerminalView> {
//! let view = cx.new(|cx| TerminalView::new(terminal, screen, core, settings, window, cx));
//! # view
//! # }
//! # fn updated(view: &Entity<TerminalView>, update: TermUpdate, cx: &mut App) {
//! let result = view.update(cx, |view, cx| view.apply(update, cx));
//! # let _ = result;
//! # }
//! # fn read(view: &Entity<TerminalView>, span: TextSpan, text: String, cx: &mut App) {
//! view.update(cx, |view, cx| view.text_read(span, text, cx));
//! # }
//! # fn failed(view: &Entity<TerminalView>, cx: &mut App) {
//! view.update(cx, |view, _| view.read_failed());
//! # }
//! ```
//!
//! Las decisiones, con sus motivos y lo medido, están en
//! `docs/decisions/0012-tg-terminal-view.md`.

#![warn(missing_docs)]

pub mod actions;
mod blink;
mod compose;
#[cfg(test)]
mod corpus;
mod element;
mod keys;
mod links;
#[cfg(test)]
mod live;
#[cfg(test)]
mod measure;
mod metrics;
mod mouse;
mod paint;
#[cfg(test)]
mod programa;
#[cfg(test)]
mod psreadline;
mod scrollbar;
mod selection;
mod shapes;
mod spans;
#[cfg(test)]
mod testing;
mod text;
mod typing;
mod view;

pub use view::TerminalView;
