//! El error de este crate y su `Result`.

use std::fmt;

/// Un backend no pudo hacer lo que se le pidió.
///
/// Es el error de los métodos de [`TerminalBackend`](crate::TerminalBackend)
/// que pueden fallar. Lleva dos textos: qué se le pedía al núcleo
/// ([`operation`](Self::operation)) y qué contestó o por qué no pudo
/// ([`detail`](Self::detail)). Los escribe el backend, que es quien sabe qué
/// llamada falló; quien recibe el error lo apunta y decide si sigue con ese
/// terminal.
///
/// No distingue clases de fallo. Los núcleos devuelven unos pocos códigos
/// (sin memoria, valor no válido) y nadie decide todavía nada distinto según
/// cuál sea; cuando haga falta, se añade aquí sin tocar el trait.
///
/// ```
/// let error = tg_vt::Error::new("redimensionar", "el núcleo devolvió -1 (sin memoria)");
/// assert_eq!(
///     error.to_string(),
///     "el núcleo de terminal falló en «redimensionar»: el núcleo devolvió -1 (sin memoria)"
/// );
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    operation: String,
    detail: String,
}

impl Error {
    /// Crea el error de una operación que falló.
    ///
    /// `operation` nombra lo que se pedía, en pocas palabras («alimentar»,
    /// «redimensionar», «leer el fotograma»); `detail`, lo que pasó.
    pub fn new(operation: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            operation: operation.into(),
            detail: detail.into(),
        }
    }

    /// Lo que se le pedía al núcleo.
    pub fn operation(&self) -> &str {
        &self.operation
    }

    /// Lo que contestó el núcleo, o por qué no se pudo.
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "el núcleo de terminal falló en «{}»: {}",
            self.operation, self.detail
        )
    }
}

impl std::error::Error for Error {}

/// El `Result` de este crate: si no se dice otro, el error es [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conserva_la_operacion_y_el_detalle() {
        let error = Error::new("alimentar", "sin memoria");
        assert_eq!(error.operation(), "alimentar");
        assert_eq!(error.detail(), "sin memoria");
    }

    #[test]
    fn el_mensaje_dice_en_espanol_que_se_pedia_y_que_paso() {
        assert_eq!(
            Error::new("leer el fotograma", "el núcleo devolvió -2").to_string(),
            "el núcleo de terminal falló en «leer el fotograma»: el núcleo devolvió -2"
        );
    }

    #[test]
    fn es_un_error_estandar_que_se_puede_mandar_a_otro_hilo() {
        fn assert_error<E: std::error::Error + Send + Sync + 'static>() {}
        assert_error::<Error>();
    }

    #[test]
    fn el_result_del_crate_lleva_este_error_si_no_se_dice_otro() {
        fn falla() -> Result<()> {
            Err(Error::new("probar", "a propósito"))
        }
        fn con_otro_error() -> Result<u8, String> {
            Ok(7)
        }
        assert_eq!(falla().unwrap_err().operation(), "probar");
        assert_eq!(con_otro_error(), Ok(7));
    }
}
