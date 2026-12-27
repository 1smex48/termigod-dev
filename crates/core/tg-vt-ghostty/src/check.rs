//! Los códigos de resultado de libghostty-vt, convertidos en `tg_vt::Error`.
//!
//! Toda llamada que devuelve un `GhosttyResult` pasa por [`check`] (o por
//! [`check_value`], cuando `GHOSTTY_NO_VALUE` es una respuesta normal), así
//! que ningún código se queda sin mirar. El prototipo S3 ignoraba 34 de las
//! 51 llamadas que devuelven uno.

use crate::ffi::{self, GResult};

/// El nombre de un código, como en `types.h`, y qué quiere decir.
pub(crate) fn describe(code: GResult) -> String {
    let text = match code {
        ffi::SUCCESS => "GHOSTTY_SUCCESS",
        ffi::OUT_OF_MEMORY => "GHOSTTY_OUT_OF_MEMORY: no había memoria",
        ffi::INVALID_VALUE => "GHOSTTY_INVALID_VALUE: un argumento no es válido",
        ffi::OUT_OF_SPACE => "GHOSTTY_OUT_OF_SPACE: no cabía en el búfer",
        ffi::NO_VALUE => "GHOSTTY_NO_VALUE: no hay valor",
        ffi::IO_ERROR => "GHOSTTY_IO_ERROR: falló una lectura o una escritura",
        ffi::LIMIT_EXCEEDED => "GHOSTTY_LIMIT_EXCEEDED: se pasó de un límite",
        ffi::REJECTED => "GHOSTTY_REJECTED: la biblioteca lo rechazó",
        ffi::UNSUPPORTED => "GHOSTTY_UNSUPPORTED: esta versión de la biblioteca no lo conoce",
        other => return format!("código de resultado desconocido {other}"),
    };
    text.to_owned()
}

/// `Ok` si `code` es `GHOSTTY_SUCCESS`; si no, el error de `operation`.
pub(crate) fn check(code: GResult, operation: &str) -> tg_vt::Result<()> {
    if code == ffi::SUCCESS {
        Ok(())
    } else {
        Err(tg_vt::Error::new(operation, describe(code)))
    }
}

/// Como [`check`], pero `GHOSTTY_NO_VALUE` es `Ok(false)`: hay llamadas para
/// las que «no hay valor» es una respuesta, como el color de fondo propio de
/// una celda que no lo tiene.
pub(crate) fn check_value(code: GResult, operation: &str) -> tg_vt::Result<bool> {
    match code {
        ffi::SUCCESS => Ok(true),
        ffi::NO_VALUE => Ok(false),
        other => Err(tg_vt::Error::new(operation, describe(other))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_exito_pasa_y_cada_error_dice_su_nombre() {
        assert!(check(ffi::SUCCESS, "algo").is_ok());
        for (code, name) in [
            (ffi::OUT_OF_MEMORY, "GHOSTTY_OUT_OF_MEMORY"),
            (ffi::INVALID_VALUE, "GHOSTTY_INVALID_VALUE"),
            (ffi::OUT_OF_SPACE, "GHOSTTY_OUT_OF_SPACE"),
            (ffi::NO_VALUE, "GHOSTTY_NO_VALUE"),
            (ffi::IO_ERROR, "GHOSTTY_IO_ERROR"),
            (ffi::LIMIT_EXCEEDED, "GHOSTTY_LIMIT_EXCEEDED"),
            (ffi::REJECTED, "GHOSTTY_REJECTED"),
            (ffi::UNSUPPORTED, "GHOSTTY_UNSUPPORTED"),
        ] {
            let error = check(code, "leer el título").unwrap_err();
            assert_eq!(error.operation(), "leer el título");
            assert!(error.detail().starts_with(name), "{error}");
        }
        assert!(
            check(-99, "x")
                .unwrap_err()
                .detail()
                .contains("desconocido -99")
        );
    }

    #[test]
    fn sin_valor_no_es_un_error_si_se_pide_asi() {
        assert_eq!(check_value(ffi::SUCCESS, "x").ok(), Some(true));
        assert_eq!(check_value(ffi::NO_VALUE, "x").ok(), Some(false));
        assert!(check_value(ffi::INVALID_VALUE, "x").is_err());
    }
}
