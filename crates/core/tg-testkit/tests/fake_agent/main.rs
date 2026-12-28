//! El binario `fake-agent` ejecutando un guion de cada tipo, por tuberías.
//!
//! Lo que solo se ve en un terminal de verdad (el modo crudo, el tamaño,
//! `keys` y el Ctrl+C de una consola de Windows) lo prueban los tests de
//! `tg-pty`, que son los que tienen uno.

#[cfg(test)]
mod cast;
#[cfg(test)]
mod folder;
#[cfg(test)]
mod input;
#[cfg(test)]
mod output;
#[cfg(test)]
mod paste;
#[cfg(test)]
mod process;
#[cfg(test)]
mod support;
