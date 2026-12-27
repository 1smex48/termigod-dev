//! El error de este crate y su `Result`.

use std::fmt;
use std::io;

/// Un pseudoterminal no pudo hacer lo que se le pidió.
///
/// Lleva dos textos, como el error de `tg-vt`: qué se pedía
/// ([`operation`](Self::operation)) y qué pasó ([`detail`](Self::detail)). Si
/// lo dijo el sistema, lleva además su número ([`os_error`](Self::os_error)),
/// para poder distinguir los casos sin leer el texto.
///
/// Es público, y se puede crear, para que un `Pty` de mentira en los tests de
/// otro crate devuelva los mismos errores.
///
/// ```
/// let error = tg_pty::Error::new("redimensionar", "el pseudoterminal ya está cerrado");
/// assert_eq!(
///     error.to_string(),
///     "el pseudoterminal falló en «redimensionar»: el pseudoterminal ya está cerrado"
/// );
/// assert_eq!(error.os_error(), None);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    operation: String,
    detail: String,
    os_error: Option<i32>,
}

impl Error {
    /// Crea el error de una operación que falló.
    ///
    /// `operation` nombra lo que se pedía, en pocas palabras («lanzar el
    /// programa», «redimensionar»); `detail`, lo que pasó.
    pub fn new(operation: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            operation: operation.into(),
            detail: detail.into(),
            os_error: None,
        }
    }

    /// Crea el error de una operación que falló porque el sistema dijo que no.
    /// `detail` dice qué se intentaba, y detrás va lo que dijo el sistema.
    pub fn system(
        operation: impl Into<String>,
        detail: impl fmt::Display,
        error: &io::Error,
    ) -> Self {
        Self {
            os_error: error.raw_os_error(),
            ..Self::new(operation, format!("{detail}: {error}"))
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

    /// El número de error del sistema, si lo dio él.
    pub fn os_error(&self) -> Option<i32> {
        self.os_error
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "el pseudoterminal falló en «{}»: {}",
            self.operation, self.detail
        )
    }
}

impl std::error::Error for Error {}

/// Lo que devuelven las operaciones de este crate que pueden fallar.
pub type Result<T, E = Error> = std::result::Result<T, E>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_del_sistema_lleva_su_numero_y_lo_dice() {
        let error = Error::system(
            "lanzar el programa",
            "no existe «x»",
            &io::Error::from_raw_os_error(2),
        );
        assert_eq!(error.os_error(), Some(2));
        assert_eq!(error.operation(), "lanzar el programa");
        assert!(error.detail().starts_with("no existe «x»: "), "{error}");
        assert!(error.detail().ends_with("(os error 2)"), "{error}");
        // Uno de la biblioteca estándar, sin número.
        let error = Error::system("x", "y", &io::Error::other("z"));
        assert_eq!((error.detail(), error.os_error()), ("y: z", None));
    }
}
