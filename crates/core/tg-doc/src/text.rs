//! De los bytes de un archivo a su texto, y al revés sin que cambie lo que no se ha tocado.

use std::fmt;

use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

/// La marca con la que empiezan algunos archivos en UTF-8 (BOM).
const BOM: &[u8] = b"\xEF\xBB\xBF";

/// Por qué un archivo no se puede editar. Su texto es una frase para una persona, sin la ruta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotEditable {
    /// No hay nada con ese nombre.
    Missing,
    /// Hay otra cosa: una carpeta, un dispositivo…
    NotAFile,
    /// Pasa de [`MAX_BYTES`](crate::MAX_BYTES).
    TooBig,
    /// Lleva algún byte a cero, que en un texto no sale nunca.
    Binary,
    /// Es texto, o lo parece, con otra codificación: UTF-16, Latin-1…
    NotUtf8,
}

impl fmt::Display for NotEditable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Missing => "ya no está",
            Self::NotAFile => "no es un archivo",
            Self::TooBig => "es demasiado grande para editarlo: pasa de 50 MB",
            Self::Binary => "no es un archivo de texto",
            Self::NotUtf8 => "no está en UTF-8, la única codificación que se puede editar",
        })
    }
}

/// Cómo acaban las líneas de un archivo en el que todas acaban igual.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Ending {
    Lf,
    CrLf,
}

/// Lo que hay que saber de un archivo, además de su texto, para volver a escribirlo.
///
/// Si acaba o no en un salto de línea no hace falta: lo dice el propio texto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Shape {
    /// Si empieza con la marca. No va en el texto, donde sería un carácter que no se ve.
    bom: bool,
    /// Cómo acaban todas sus líneas, o `None` si no hay ninguna que acabe, si las hay de las dos
    /// formas o si lleva algún `\r` suelto. Entonces cada una se queda como venga.
    ending: Option<Ending>,
}

/// El texto de un archivo, con sus saltos de línea tal como están, y la forma que tenía.
pub(crate) fn decode(mut bytes: Vec<u8>) -> Result<(Shape, String), NotEditable> {
    // UTF-16 lleva ceros, pero con su marca se sabe que no es un binario.
    if bytes.starts_with(b"\xFF\xFE") || bytes.starts_with(b"\xFE\xFF") {
        return Err(NotEditable::NotUtf8);
    }
    if bytes.contains(&0) {
        return Err(NotEditable::Binary);
    }
    let bom = bytes.starts_with(BOM);
    if bom {
        bytes.drain(..BOM.len());
    }
    // El error lleva dentro los bytes del archivo: no pasa de aquí.
    let text = String::from_utf8(bytes).map_err(|_| NotEditable::NotUtf8)?;
    let ending = ending(&text);
    Ok((Shape { bom, ending }, text))
}

fn ending(text: &str) -> Option<Ending> {
    let both = text.matches("\r\n").count();
    let returns = text.matches('\r').count();
    let feeds = text.matches('\n').count();
    match (returns, feeds) {
        (0, 1..) => Some(Ending::Lf),
        _ if both > 0 && both == returns && both == feeds => Some(Ending::CrLf),
        _ => None,
    }
}

impl Shape {
    /// Los bytes con los que se guarda ese texto. Con el que dio [`decode`], los mismos que
    /// había.
    ///
    /// En un archivo en el que todas las líneas acaban igual, las nuevas acaban así también: el
    /// editor pone siempre `\n`, y lo pegado trae lo suyo.
    pub(crate) fn encode(&self, text: &str) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(BOM.len() + text.len());
        if self.bom {
            bytes.extend_from_slice(BOM);
        }
        let Some(ending) = self.ending else {
            bytes.extend_from_slice(text.as_bytes());
            return bytes;
        };
        for line in text.split_inclusive('\n') {
            let Some(content) = line.strip_suffix('\n') else {
                bytes.extend_from_slice(line.as_bytes());
                break;
            };
            match ending {
                Ending::Lf => {
                    bytes.extend_from_slice(content.trim_end_matches('\r').as_bytes());
                    bytes.push(b'\n');
                }
                Ending::CrLf => {
                    bytes.extend_from_slice(
                        content.strip_suffix('\r').unwrap_or(content).as_bytes(),
                    );
                    bytes.extend_from_slice(b"\r\n");
                }
            }
        }
        bytes
    }
}
