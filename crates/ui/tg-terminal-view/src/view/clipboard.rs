//! Copiar y pegar.

use gpui::{
    ClipboardEntry, ClipboardItem, Context, KeyBinding, KeyDownEvent, KeystrokeEvent,
    OperatingSystem, Window,
};
use tg_core::Command;
use tg_vt::{InputEvent, TextSpan};

use super::TerminalView;
use crate::actions::{Copy, CopyIfSelected, Paste};

/// Dónde valen los atajos de la vista: en cualquier terminal, con el programa en marcha o
/// acabado.
///
/// Está escrito así para que pierdan con cualquiera de la app. GPUI hace caso antes al
/// atajo del contexto más de dentro, y a igual sitio, al último que se puso. Con `Terminal`
/// a secas, los de aquí ganarían a los que la app tenga en su espacio de trabajo. Esto dice
/// «en la raíz, si más adentro hay un terminal», que es lo más de fuera que hay: la raíz es
/// la de GPUI Kit, que toda ventana de la app lleva.
const CONTEXT: &str = "Root && !(!Terminal)";

/// Los atajos de copiar y pegar de cada sistema.
pub(super) fn bindings(os: OperatingSystem) -> Vec<KeyBinding> {
    let context = Some(CONTEXT);
    if matches!(os, OperatingSystem::Mac | OperatingSystem::Ios) {
        return vec![
            KeyBinding::new("cmd-c", Copy, context),
            KeyBinding::new("cmd-v", Paste, context),
        ];
    }
    let mut bindings = vec![
        KeyBinding::new("ctrl-c", CopyIfSelected, context),
        KeyBinding::new("ctrl-shift-c", Copy, context),
        KeyBinding::new("ctrl-shift-v", Paste, context),
        KeyBinding::new("shift-insert", Paste, context),
    ];
    // En Linux es del programa, como en sus terminales.
    if os == OperatingSystem::Windows {
        bindings.push(KeyBinding::new("ctrl-v", Paste, context));
    }
    bindings
}

impl TerminalView {
    pub(super) fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        self.copy_selection(cx);
    }

    /// Sin nada seleccionado, la tecla sigue su camino hasta el programa.
    pub(super) fn copy_if_selected(
        &mut self,
        _: &CopyIfSelected,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.copy_selection(cx) {
            cx.propagate();
        }
    }

    /// Pide el texto de lo seleccionado y quita la selección, sin esperar a que llegue: así
    /// el Ctrl+C siguiente ya es para el programa. Devuelve si había algo.
    fn copy_selection(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(span) = self.selected() else {
            return false;
        };
        self.reading.push_back(span);
        (self.send)(Command::ReadText {
            terminal: self.terminal,
            span,
        });
        self.deselect(cx);
        true
    }

    /// Ya se ha hecho lo que pide una tecla, en cualquier ventana. Si es copiar de aquí, se
    /// apunta: al quitarse la selección, sus repeticiones serían un Ctrl+C para el programa.
    /// También las de Ctrl+Mayús+C, si se suelta antes Mayús.
    pub(super) fn keystroke_done(&mut self, event: &KeystrokeEvent, window: &Window) {
        let action = event.action.as_ref().map(|action| action.as_any());
        let copies =
            action.is_some_and(|action| action.is::<Copy>() || action.is::<CopyIfSelected>());
        if copies && self.focus.is_focused(window) {
            self.copy_key = Some(event.keystroke.key.clone());
        }
    }

    /// Si es la tecla con la que se ha copiado, que sigue pulsada: no es para nadie. Con
    /// cualquier otra, deja de contar.
    pub(super) fn is_copying_still(&mut self, event: &KeyDownEvent) -> bool {
        let is_same = self.copy_key.as_ref() == Some(&event.keystroke.key);
        // En X11, GPUI no dice nunca que una tecla se repite. En los demás sí, y hace falta
        // mirarlo: macOS no dice que se suelta una que iba con Cmd.
        let os = self.keyboard.os;
        let is_unsure = matches!(os, OperatingSystem::Linux | OperatingSystem::FreeBsd);
        let repeats = is_same && (event.is_held || is_unsure);
        if !repeats {
            self.copy_key = None;
        }
        repeats
    }

    /// Ha llegado el texto que se pidió para copiarlo, y va al portapapeles: es lo que trae
    /// [`Event::TextRead`](tg_core::Event::TextRead) con el terminal de esta vista.
    ///
    /// Uno que no ha pedido esta vista no hace nada, y si ha pedido dos seguidos solo vale
    /// el último. Uno vacío, porque esas líneas ya no están o no había nada escrito, tampoco:
    /// se queda lo que hubiera en el portapapeles.
    pub fn text_read(&mut self, span: TextSpan, text: String, cx: &mut Context<Self>) {
        let Some(place) = self.reading.iter().position(|asked| *asked == span) else {
            return;
        };
        // Llegan en orden: las de antes ya no van a llegar.
        self.reading.drain(..=place);
        if self.reading.is_empty() && !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    /// El núcleo no ha podido leer el texto que se pidió para copiarlo: un
    /// [`Event::Error`](tg_core::Event::Error) de
    /// [`Request::ReadText`](tg_core::Request::ReadText) con el terminal de esta vista. El
    /// portapapeles se queda como estaba. Avisar a quien copiaba es cosa de quien lo recibe.
    ///
    /// El error no dice de qué trozo es. Como las respuestas de un terminal llegan en orden,
    /// es del primero que falta. Si el terminal se ve en dos vistas y lo pidió la otra, aquí
    /// se pierde una copia.
    pub fn read_failed(&mut self) {
        self.reading.pop_front();
    }

    /// Le manda al programa lo que hay en el portapapeles, entero y de una vez. Cómo le
    /// llega, entre corchetes o no, lo decide el núcleo.
    pub(super) fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        // Solo el texto. De unos archivos copiados GPUI daría las rutas, una pegada a otra.
        let entries = cx.read_from_clipboard().map(ClipboardItem::into_entries);
        let text = entries
            .into_iter()
            .flatten()
            .filter_map(|entry| match entry {
                ClipboardEntry::String(text) => Some(text.text().clone()),
                _ => None,
            });
        let text: String = text.collect();
        if !text.is_empty() {
            self.deselect(cx);
            // GPUI ya lo hace en Windows y en Wayland. Sin hacerlo en los demás, un salto de
            // línea de Windows le llegaría a un shell como dos Intros.
            self.input(InputEvent::Paste(text.replace("\r\n", "\n")));
        }
    }
}

#[cfg(test)]
mod tests;
