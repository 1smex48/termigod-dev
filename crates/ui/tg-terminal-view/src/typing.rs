//! Lo que se está escribiendo: qué teclas están pulsadas, cuál espera su texto y qué se
//! está componiendo.
//!
//! Lo que escribe una tecla llega dos veces: en la tecla y, si nadie se la queda, como
//! texto que da el sistema. Solo se manda una: la tecla que escribe se guarda aquí y se
//! manda cuando llega su texto. Así una tecla muerta, que no llega a escribir, no se
//! manda, y lo que da un método de entrada, que no tiene tecla, va suelto.

use tg_vt::{Key, KeyEvent};

use crate::compose::Composition;
use crate::keys::{self, Press};

/// Lo que hay a medias. Vacío, nada.
#[derive(Debug, Default)]
pub(crate) struct Typing {
    /// Lo que se espera que dé el sistema por la última tecla.
    waiting: Option<Waiting>,
    /// Las teclas que se han mandado y siguen pulsadas.
    down: Vec<KeyEvent>,
    pub composition: Option<Composition>,
}

#[derive(Debug)]
struct Waiting {
    text: String,
    /// La tecla que lo escribe, o nada si ya se ha mandado.
    event: Option<KeyEvent>,
}

impl Typing {
    /// Se pulsa una tecla. Devuelve si ya no la tiene que ver nadie más.
    pub fn press(&mut self, press: Press, mut send: impl FnMut(KeyEvent)) -> bool {
        self.waiting = None;
        match press {
            Press::Leave => false,
            Press::Send(event) => {
                self.send(event, &mut send);
                true
            }
            Press::Write(event) => {
                self.waiting = event.text.clone().map(|text| Waiting {
                    text,
                    event: Some(event),
                });
                false
            }
            Press::Accent(accent, event) => {
                self.send(keys::text(&accent), &mut send);
                self.send(event, &mut send);
                self.waiting = Some(Waiting {
                    text: accent,
                    event: None,
                });
                false
            }
        }
    }

    /// Cambia lo que se está componiendo, o lo deja. Devuelve si es otra cosa.
    pub fn compose(&mut self, composition: Option<Composition>) -> bool {
        self.waiting = None;
        let changed = self.composition != composition;
        self.composition = composition;
        changed
    }

    /// El sistema da un texto que ya es definitivo. Vacío, solo acaba la composición.
    pub fn text(&mut self, text: &str, mut send: impl FnMut(KeyEvent)) {
        self.composition = None;
        let text = keys::visible(text);
        if text.is_empty() {
            return;
        }
        let Some(waiting) = self.waiting.take() else {
            return self.send(keys::text(&text), &mut send);
        };
        match waiting.text.strip_prefix(&*text) {
            // Todo lo que faltaba.
            Some("") => {
                if let Some(event) = waiting.event {
                    let text = Some(text);
                    self.send(KeyEvent { text, ..event }, &mut send);
                }
            }
            // Windows da el acento de una muerta y después la letra con la que no
            // combina: el acento va suelto, y la letra es de la tecla.
            Some(rest) => {
                self.waiting = Some(Waiting {
                    text: rest.to_owned(),
                    event: waiting.event,
                });
                self.send(keys::text(&text), &mut send);
            }
            None => self.send(keys::text(&text), &mut send),
        }
    }

    /// Se suelta una tecla. Devuelve si era de las que se habían mandado.
    pub fn release(
        &mut self,
        key: Option<Key>,
        held: gpui::Modifiers,
        mut send: impl FnMut(KeyEvent),
    ) -> bool {
        let position = self.down.iter().position(|event| Some(event.key) == key);
        let Some(position) = position else {
            return false;
        };
        send(keys::release(self.down.remove(position), held));
        true
    }

    /// Suelta todas las teclas: lo que pase con ellas ya no se va a saber.
    pub fn release_all(&mut self, mut send: impl FnMut(KeyEvent)) {
        self.waiting = None;
        for event in self.down.drain(..) {
            send(keys::release(event, gpui::Modifiers::default()));
        }
    }

    /// Manda una tecla que se pulsa, y la apunta para cuando se suelte.
    fn send(&mut self, event: KeyEvent, send: &mut impl FnMut(KeyEvent)) {
        // El texto suelto no es de ninguna tecla, así que nadie lo va a soltar.
        if event.key != Key::Unidentified {
            self.down.retain(|down| down.key != event.key);
            self.down.push(event.clone());
        }
        send(event);
    }
}

#[cfg(test)]
mod tests;
