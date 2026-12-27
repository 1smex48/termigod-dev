//! Lo que se escribe en la vista: las teclas y el método de entrada.
//!
//! GPUI mira primero los atajos de la app y después le da la tecla a la vista. Si la
//! vista se la queda, ahí acaba. Si no, el sistema da el texto que escribe, ya con las
//! teclas muertas y con el método de entrada hechos, y llega por [`Ime`].

use std::ops::Range;

use gpui::{
    App, Bounds, Context, Global, InputHandler, KeyBinding, KeyDownEvent, KeyUpEvent, Pixels,
    Point, UTF16Selection, Unbind, WeakEntity, Window,
};
use tg_core::Command;
use tg_vt::{InputEvent, KeyEncoding, KeyEvent, key_encoding};

use super::{TerminalView, clipboard};
use crate::compose::Composition;
use crate::keys::Press;

/// El contexto de teclas de la vista. `Terminal` está siempre, para los atajos que la app
/// tenga en él: con el programa acabado, el terminal se sigue viendo. `running`, solo
/// mientras el programa está en marcha.
pub(super) fn context(alive: bool) -> &'static str {
    if alive {
        "Terminal running"
    } else {
        "Terminal"
    }
}

/// Los atajos de la vista ya están puestos en esta app.
struct Bound;

impl Global for Bound {}

/// Pone los atajos de copiar y pegar, y deja para el programa las teclas que la raíz de
/// GPUI Kit usa en toda la ventana: Tab y Mayús+Tab, con las que cambia el foco, y Ctrl+C,
/// con la que copia.
///
/// Se quitan esas tres acciones y no las teclas: si la app les pone un atajo suyo, gana
/// el suyo.
pub(super) fn bind_keys(cx: &mut App) {
    if cx.has_global::<Bound>() {
        return;
    }
    cx.set_global(Bound);
    let unbind = |keys, action: &'static str| {
        let action = Unbind(action.into());
        KeyBinding::new(keys, action, Some("Terminal && running"))
    };
    cx.bind_keys([
        unbind("tab", "root::Tab"),
        unbind("shift-tab", "root::TabPrev"),
        unbind("ctrl-c", "input::Copy"),
    ]);
    cx.bind_keys(clipboard::bindings(cx.platform_info().os));
}

impl TerminalView {
    pub(super) fn key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_copying_still(event) {
            return cx.stop_propagation();
        }
        let encoding = key_encoding(&self.frame.modes, self.input);
        let win32 = encoding == KeyEncoding::Win32;
        let press = self.keyboard.press(event, window.capslock().on, win32);
        // Las que escriben la quitan al llegar su texto.
        if matches!(press, Press::Send(_)) {
            self.deselect(cx);
        }
        let send = Self::sender(self.terminal, &*self.send);
        if self.typing.press(press, send) {
            cx.stop_propagation();
        }
    }

    pub(super) fn key_up(&mut self, event: &KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.copy_key.as_ref() == Some(&event.keystroke.key) {
            self.copy_key = None;
        }
        let key = self.keyboard.key(&event.keystroke);
        let send = Self::sender(self.terminal, &*self.send);
        if self.typing.release(key, event.keystroke.modifiers, send) {
            cx.stop_propagation();
        }
    }

    /// Las teclas dejan de llegar. No pide que se repinte: GPUI llama aquí cuando ya ha
    /// pintado sin el foco, y no haría caso.
    pub(super) fn stop_typing(&mut self, window: &Window) {
        let send = Self::sender(self.terminal, &*self.send);
        self.typing.release_all(send);
        self.copy_key = None;
        // Si solo ha cambiado la ventana que está delante, el sistema sigue con lo que se
        // estaba componiendo, y cuando acabe lo dirá.
        if window.is_window_active() || !self.focus.is_focused(window) {
            self.typing.compose(None);
        }
    }

    /// El programa ha acabado: ya no hay a quién escribir.
    pub(super) fn stop_program(&mut self, cx: &mut Context<Self>) {
        if self.alive {
            self.alive = false;
            self.typing = Default::default();
            cx.notify();
        }
    }

    /// El sistema da un texto que ya es definitivo.
    fn type_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        if self.typing.composition.is_some() {
            cx.notify();
        }
        // Vacío, no escribe nada: solo acaba lo que se componía.
        if !text.is_empty() {
            self.deselect(cx);
        }
        let send = Self::sender(self.terminal, &*self.send);
        self.typing.text(text, send);
    }

    fn compose(&mut self, composition: Option<Composition>, cx: &mut Context<Self>) {
        if self.alive && self.typing.compose(composition) {
            cx.notify();
        }
    }

    fn sender(terminal: tg_types::TerminalId, send: &dyn Fn(Command)) -> impl FnMut(KeyEvent) + '_ {
        move |event| {
            send(Command::Input {
                terminal,
                event: InputEvent::Key(event),
            });
        }
    }

    #[cfg(test)]
    pub(crate) fn set_keyboard(&mut self, keyboard: crate::keys::Keyboard) {
        self.keyboard = keyboard;
    }
}

/// Por donde el sistema escribe en la vista que tiene el foco.
pub(crate) struct Ime {
    /// Sin retenerla: la ventana guarda esto hasta que otro escribe en ella.
    view: WeakEntity<TerminalView>,
}

impl Ime {
    pub fn new(view: WeakEntity<TerminalView>) -> Self {
        Self { view }
    }

    fn read<R>(&self, cx: &App, f: impl FnOnce(&TerminalView) -> R) -> Option<R> {
        self.view.read_with(cx, |view, _| f(view)).ok()
    }

    /// Si la vista ya no está, no hay nada que hacer.
    fn update(&self, cx: &mut App, f: impl FnOnce(&mut TerminalView, &mut Context<TerminalView>)) {
        let _ = self.view.update(cx, f);
    }
}

/// Las posiciones son las de lo que se está componiendo: lo demás ya es del programa, y
/// el sistema no puede cambiarlo.
impl InputHandler for Ime {
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<UTF16Selection> {
        let caret = self.read(cx, |view| {
            let composition = view.typing.composition.as_ref();
            composition.map_or(0, |composition| composition.caret)
        })?;
        Some(UTF16Selection {
            range: caret..caret,
            reversed: false,
        })
    }

    fn marked_text_range(&mut self, _: &mut Window, cx: &mut App) -> Option<Range<usize>> {
        let composition = self.read(cx, |view| view.typing.composition.clone())??;
        Some(0..composition.len())
    }

    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut App,
    ) -> Option<String> {
        None
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut App,
    ) {
        self.update(cx, |view, cx| view.type_text(text, cx));
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut App,
    ) {
        let composition = Composition::new(text, selected.map(|selected| selected.end));
        self.update(cx, |view, cx| view.compose(composition, cx));
    }

    /// Lo que se componía se olvida: si el sistema lo da por bueno, lo escribe él.
    fn unmark_text(&mut self, _: &mut Window, cx: &mut App) {
        self.update(cx, |view, cx| view.compose(None, cx));
    }

    /// Dónde poner la ventana de candidatos: junto a lo que se compone, o al cursor.
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<Bounds<Pixels>> {
        self.read(cx, TerminalView::writing_bounds)?
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut App,
    ) -> Option<usize> {
        None
    }

    /// Una tecla que se queda pulsada se repite. Si no, macOS enseña un menú con sus
    /// acentos.
    fn apple_press_and_hold_enabled(&mut self) -> bool {
        false
    }

    /// Si no hay a quién escribirle, el sistema no pone el método de entrada.
    fn accepts_text_input(&mut self, _: &mut Window, cx: &mut App) -> bool {
        self.read(cx, |view| view.alive).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests;
