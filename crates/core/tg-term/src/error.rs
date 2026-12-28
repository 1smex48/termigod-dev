//! El error de este crate y su `Result`.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Un terminal no pudo hacer lo que se le pidió.
///
/// Lleva dos textos, como los errores de `tg-pty` y de `tg-vt`: qué se pedía
/// ([`operation`](Self::operation)) y qué pasó ([`detail`](Self::detail)). Y
/// dice aparte si es que el terminal ya no está ([`is_closed`](Self::is_closed)),
/// que es lo normal cuando se cruzan una orden y un cierre.
///
/// Se serializa porque en el hito 4 vuelve de otro proceso.
///
/// ```
/// let error = tg_term::Error::new("escribir en term-3", "la cola está llena");
/// assert_eq!(
///     error.to_string(),
///     "el terminal falló en «escribir en term-3»: la cola está llena"
/// );
/// assert!(!error.is_closed());
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Error {
    operation: String,
    detail: String,
    closed: bool,
}

impl Error {
    /// Crea el error de una operación que falló en un terminal que sigue
    /// abierto.
    pub fn new(operation: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            operation: operation.into(),
            detail: detail.into(),
            closed: false,
        }
    }

    /// Crea el error de una operación que no se pudo hacer porque el terminal
    /// está cerrado, se está cerrando o ha fallado entero.
    pub fn closed(operation: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            closed: true,
            ..Self::new(operation, detail)
        }
    }

    /// Lo que se pedía.
    pub fn operation(&self) -> &str {
        &self.operation
    }

    /// Lo que pasó.
    pub fn detail(&self) -> &str {
        &self.detail
    }

    /// Si es que el terminal ya no atiende a nadie, y pedir lo mismo otra vez no
    /// sirve de nada.
    pub fn is_closed(&self) -> bool {
        self.closed
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "el terminal falló en «{}»: {}",
            self.operation, self.detail
        )
    }
}

impl std::error::Error for Error {}

/// Lo que devuelven las operaciones de este crate que pueden fallar.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Por qué no se pudo, antes de saber qué se pedía: eso lo pone quien recibió la
/// orden, con [`during`](Self::during).
#[derive(Debug, Clone)]
pub(crate) struct Failed {
    detail: String,
    closed: bool,
}

impl Failed {
    /// El terminal ya no atiende a nadie.
    pub(crate) fn closed(detail: impl Into<String>) -> Self {
        Self {
            detail: detail.into(),
            closed: true,
        }
    }

    /// No se hace, y el terminal sigue como estaba.
    pub(crate) fn refused(detail: impl Into<String>) -> Self {
        Self {
            detail: detail.into(),
            closed: false,
        }
    }

    /// Lo mismo que [`Error::is_closed`].
    pub(crate) fn is_closed(&self) -> bool {
        self.closed
    }

    pub(crate) fn during(self, operation: String) -> Error {
        Error {
            operation,
            detail: self.detail,
            closed: self.closed,
        }
    }
}

/// Lo que dicen los demás crates ya cuenta qué se estaba haciendo.
macro_rules! failed_from {
    ($($error:ty),+) => {$(
        impl From<$error> for Failed {
            fn from(error: $error) -> Self {
                Self {
                    detail: error.to_string(),
                    closed: false,
                }
            }
        }
    )+};
}
failed_from!(tg_pty::Error, tg_vt::Error, std::io::Error);
