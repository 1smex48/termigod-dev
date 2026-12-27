//! Qué versión dice el programa que es. Lo usa `build.rs`, y la biblioteca, solo para probarlo.

use std::ffi::OsString;

/// La variable de entorno con la que se da la versión al compilar. `build.rs` se la pasa al
/// código con el mismo nombre, también cuando no se da ninguna.
pub(crate) const VARIABLE: &str = "TERMIGOD_VERSION";

/// La versión que se da al compilar o, si no se da ninguna, la del paquete.
///
/// Una que no es semver es un error, también la vacía: así falla la compilación y no el
/// instalador, que la compara con la que haya puesta.
pub(crate) fn choose(given: Option<OsString>, package: &str) -> Result<String, String> {
    let Some(given) = given else {
        return Ok(package.to_owned());
    };
    match given.into_string() {
        Ok(version) if is_semver(&version) => Ok(version),
        // Escapado: lo que se escribe para cargo es una sola línea.
        Ok(other) => Err(refused(&other.escape_debug().to_string())),
        Err(other) => Err(refused(&format!("{other:?}"))),
    }
}

fn refused(given: &str) -> String {
    format!(
        "{VARIABLE} dice «{given}», y eso no es una versión: tiene que ser como 0.1.0 o como \
         0.1.0-dev.5"
    )
}

/// Si `text` cumple <https://semver.org/lang/es/>, versión 2.0.0.
fn is_semver(text: &str) -> bool {
    let (text, build) = match text.split_once('+') {
        Some((text, build)) => (text, Some(build)),
        None => (text, None),
    };
    let (numbers, before) = match text.split_once('-') {
        Some((numbers, before)) => (numbers, Some(before)),
        None => (text, None),
    };
    numbers.split('.').count() == 3
        && numbers
            .split('.')
            .all(|part| is_number(part) && is_short(part))
        && before.is_none_or(|before| {
            before
                .split('.')
                .all(|part| is_identifier(part) && (is_number(part) || !is_digits(part)))
        })
        && build.is_none_or(|build| build.split('.').all(is_identifier))
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// Un número sin ceros delante.
fn is_number(text: &str) -> bool {
    is_digits(text) && (text == "0" || !text.starts_with('0'))
}

/// Si cabe donde lo guarda el instalador, que es un entero de 32 bits con signo.
fn is_short(number: &str) -> bool {
    number.parse::<i32>().is_ok()
}

fn is_identifier(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chosen(given: &str) -> Result<String, String> {
        choose(Some(given.into()), "0.0.0")
    }

    #[test]
    fn sin_ninguna_es_la_del_paquete() {
        assert_eq!(choose(None, "0.0.0"), Ok("0.0.0".to_owned()));
    }

    #[test]
    fn la_que_se_da_gana_si_es_semver() {
        for version in [
            "0.1.0",
            "10.20.30",
            "0.1.0-dev.5",
            "0.1.0-nightly.20270105",
            "1.0.0-0",
            "1.0.0-0a.x-y.--",
            "1.0.0+001.a",
            "1.0.0-rc.1+abc",
        ] {
            assert_eq!(chosen(version), Ok(version.to_owned()));
        }
    }

    #[test]
    fn lo_que_no_es_semver_se_dice() {
        for version in [
            "",
            " ",
            "0.1",
            "0.1.0.0",
            "v0.1.0",
            "0.01.0",
            "0.1.0 ",
            "0.1.x",
            "0.1.-1",
            "0.1.0-",
            "0.1.0-dev.05",
            "0.1.0-dev..5",
            "0.1.0-dév",
            "0.1.0+",
            "0.1.0+a+b",
            "0.1.0-dev.${{ github.run_number }}",
            "99999999999.0.0",
        ] {
            let error = chosen(version).unwrap_err();
            assert!(error.contains(&format!("«{version}»")), "{error}");
            assert!(error.starts_with("TERMIGOD_VERSION dice "), "{error}");
        }
    }

    /// `build.rs` lo escribe en su salida, y cargo lee cada línea como una orden.
    #[test]
    fn el_error_es_siempre_una_linea() {
        let error = chosen("0.1.0\ncargo::rustc-env=OTRA=1").unwrap_err();
        assert_eq!(error.lines().count(), 1, "{error}");
    }
}
