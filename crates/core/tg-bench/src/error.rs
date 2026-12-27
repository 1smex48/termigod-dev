//! El error de un benchmark.

use std::fmt;

/// Por qué no se pudo medir un benchmark, para enseñárselo a una persona.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(String);

/// El resultado de lo que puede fallar en este crate.
pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl From<tg_vt::Error> for Error {
    fn from(error: tg_vt::Error) -> Self {
        Self(error.to_string())
    }
}
