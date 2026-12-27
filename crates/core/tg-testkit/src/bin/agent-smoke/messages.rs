//! Lo único que `--status` puede escribirle a un agente: dos mensajes, una vez cada uno.
//!
//! Son los del plan (`docs/plan-hito-2.md`, «Lo que es del usuario»,
//! punto 2). No hay forma de mandar otro texto: quien teclea en el terminal
//! ([`Visit::send`](crate::visit::Visit::send)) pide un [`Message`], aquí se hacen los
//! dos que hay, mandar uno lo gasta y no se pueden copiar.

use std::sync::atomic::{AtomicBool, Ordering};

/// El archivo que pide el segundo.
pub const FILE_NAME: &str = "vacio-termigod.txt";

/// Uno de los dos, sin mandar.
pub struct Message(&'static str);

impl Message {
    pub fn text(&self) -> &'static str {
        self.0
    }

    /// Uno cualquiera, para mandárselo a un pseudoterminal de mentira.
    #[cfg(test)]
    pub fn fake() -> Self {
        Self("x")
    }
}

/// Los dos.
pub struct Messages {
    pub first: Message,
    pub second: Message,
}

impl Messages {
    /// Los da una vez en todo el proceso. Después, `None`.
    pub fn take() -> Option<Self> {
        static TAKEN: AtomicBool = AtomicBool::new(false);
        let is_first_time = !TAKEN.swap(true, Ordering::SeqCst);
        is_first_time.then_some(Self {
            first: Message("di hola"),
            second: Message("crea un archivo vacío llamado vacio-termigod.txt"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn son_los_dos_autorizados_y_solo_salen_una_vez() {
        let messages = Messages::take().unwrap();
        assert_eq!(messages.first.text(), "di hola");
        let second = messages.second.text();
        assert_eq!(second, format!("crea un archivo vacío llamado {FILE_NAME}"));
        assert!(Messages::take().is_none());
    }
}
