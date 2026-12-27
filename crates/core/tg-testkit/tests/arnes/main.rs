//! Los tests de `tg-testkit`: la forma del corpus, el arnés, los archivos
//! esperados, la entrada aleatoria, las tablas de entrada, las capturas y la
//! batería de `vt-suite`, con un backend de juguete que vive aquí ([`toy`]) y
//! sus variantes rotas a propósito.
//!
//! Usan solo la API pública, como la usarán los tests de cada backend.

#[cfg(test)]
mod added;
#[cfg(test)]
mod captures;
#[cfg(test)]
mod corpus;
#[cfg(test)]
mod expected;
#[cfg(test)]
mod fuzz;
#[cfg(test)]
mod harness;
#[cfg(test)]
mod long;
#[cfg(test)]
mod suite;
#[cfg(test)]
mod support;
#[cfg(test)]
mod tables;
#[cfg(test)]
mod toy;
