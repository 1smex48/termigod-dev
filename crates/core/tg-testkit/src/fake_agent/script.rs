//! Un guion entero: leerlo, escribirlo y dejarlo en un archivo.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::order::Order;
use super::temp::TempFolder;

/// Un guion: una lista de órdenes.
///
/// ```
/// use tg_testkit::fake_agent::{Order, Script};
///
/// let script = Script::from([Order::SyncBegin, Order::Write("a\r\n".into()), Order::Die(1)]);
/// assert_eq!(script.to_string(), "sync-begin\nwrite a\\x0d\\x0a\ndie 1\n");
/// assert_eq!(Script::parse(script.to_string().as_bytes()).unwrap(), script);
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Script(Vec<Order>);

/// Una línea mal escrita de un guion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptError {
    /// La línea, contada desde 1.
    pub line: usize,
    /// Qué le pasa.
    pub reason: String,
}

impl fmt::Display for ScriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "línea {}: {}", self.line, self.reason)
    }
}

impl std::error::Error for ScriptError {}

impl<O: Into<Vec<Order>>> From<O> for Script {
    fn from(orders: O) -> Self {
        Self(orders.into())
    }
}

/// El texto del guion, una orden por línea.
impl fmt::Display for Script {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|order| writeln!(f, "{order}"))
    }
}

impl Script {
    /// Lee el texto de un guion. Se para en la primera línea mal escrita.
    pub fn parse(text: &[u8]) -> Result<Self, ScriptError> {
        let mut orders: Vec<Order> = Vec::new();
        for (index, line) in text.split(|&byte| byte == b'\n').enumerate() {
            let error = |reason: String| ScriptError {
                line: index + 1,
                reason,
            };
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            let line = str::from_utf8(line).map_err(|_| error("no es UTF-8 válido".to_owned()))?;
            if index == 0 && line.starts_with('\u{feff}') {
                return Err(error(
                    "empieza por una marca BOM: guárdalo como UTF-8 sin BOM".to_owned(),
                ));
            }
            let line = line.trim_start();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line.ends_with(char::is_whitespace) {
                return Err(error(
                    "acaba en un espacio, que no se ve: quítalo o escríbelo `\\x20`".to_owned(),
                ));
            }
            if let Some(last) = orders.last().filter(|order| order.is_last()) {
                return Err(error(format!(
                    "no se ejecuta nunca, porque va detrás de `{last}`"
                )));
            }
            orders.push(Order::parse(line).map_err(error)?);
        }
        Ok(Self(orders))
    }

    /// Sus órdenes.
    pub fn orders(&self) -> &[Order] {
        &self.0
    }

    /// Lo escribe en una carpeta temporal nueva, que se borra al soltar lo
    /// que devuelve.
    ///
    /// Falla si `fake-agent` no fuera a leer este mismo guion, para que se vea
    /// en el test que lo montó mal: un número fuera de los límites, algo
    /// detrás de `exit` o un nombre de variable con un espacio.
    pub fn save_temp(&self) -> io::Result<ScriptFile> {
        let text = self.checked_text()?;
        let file = ScriptFile {
            dir: TempFolder::new()?,
        };
        fs::write(file.path(), text)?;
        Ok(file)
    }

    /// Su texto, si al leerlo sale este mismo guion.
    pub(super) fn checked_text(&self) -> io::Result<String> {
        let invalid = |error: String| io::Error::new(io::ErrorKind::InvalidInput, error);
        let text = self.to_string();
        let read = Self::parse(text.as_bytes()).map_err(|error| invalid(error.to_string()))?;
        if read != *self {
            return Err(invalid(format!("al leerlo sale otro guion:\n{text}")));
        }
        Ok(text)
    }
}

/// Un guion guardado en su propia carpeta temporal, que se borra al soltarlo.
///
/// En Windows la carpeta no se puede borrar mientras un proceso la tenga como
/// carpeta actual, y uno recién matado aún la tiene un momento. Se reintenta
/// durante medio segundo; si ni así, se queda.
#[derive(Debug)]
pub struct ScriptFile {
    dir: TempFolder,
}

impl ScriptFile {
    /// La carpeta, que no tiene nada más.
    pub fn dir(&self) -> &Path {
        self.dir.path()
    }

    /// El nombre del guion dentro de [`dir`](Self::dir). No necesita comillas
    /// en ningún shell.
    pub fn name(&self) -> &'static str {
        "guion.txt"
    }

    /// La ruta del guion.
    pub fn path(&self) -> PathBuf {
        self.dir().join(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_saltan_los_comentarios_las_lineas_en_blanco_y_la_sangria() {
        let text = "# Un guion\r\n\r\n  \t# sangrado\n   write a\r\n\t\npid\nexit 3";
        assert_eq!(
            Script::parse(text.as_bytes()).unwrap().orders(),
            [Order::Write("a".into()), Order::Pid, Order::Exit(3)]
        );
        assert_eq!(Script::parse(b"").unwrap(), Script::default());
    }

    #[test]
    fn cada_error_dice_su_linea() {
        for (text, line, reason) in [
            (&b"pid\n\n# nada\nfoo"[..], 4, "`foo`"),
            (b"pid\r\nsleep x\r\n", 2, "no `x`"),
            (b"pid\nwrite a \npid", 2, "acaba en un espacio"),
            (b"pid\nwrite a\t", 2, "acaba en un espacio"),
            (b"pid\nwrite \xff", 2, "UTF-8"),
            (b"\xef\xbb\xbfpid", 1, "marca BOM"),
            (b"exit 1\n\n# vale\npid", 4, "detrás de `exit 1`"),
            (b"hang\npid", 2, "detrás de `hang`"),
            (b"die 2\nexit 1", 2, "detrás de `die 2`"),
        ] {
            let error = Script::parse(text).unwrap_err();
            assert_eq!(error.line, line, "{error}");
            assert!(error.reason.contains(reason), "{error}");
            assert!(
                error.to_string().starts_with(&format!("línea {line}: ")),
                "{error}"
            );
        }
    }

    #[test]
    fn el_archivo_temporal_lleva_el_guion_y_se_borra_solo() {
        let script = Script::from([Order::Write("ñ ".into()), Order::Hang]);
        let first = script.save_temp().unwrap();
        let second = script.save_temp().unwrap();
        assert_ne!(first.dir(), second.dir());
        let text = fs::read(first.path()).unwrap();
        assert_eq!(Script::parse(&text).unwrap(), script);
        let dir = first.dir().to_owned();
        drop(first);
        assert!(!dir.exists());
        assert!(second.path().is_file());
    }

    #[test]
    fn un_guion_que_no_se_leeria_igual_no_se_guarda() {
        for (order, reason) in [
            (Order::Exit(121), "línea 2: los códigos de salida"),
            (Order::KittyPush(99), "línea 2: N de `kitty-push`"),
            (Order::Flood(0), "línea 2: N de `flood`"),
            (Order::Sleep(500_000), "línea 2: MS de `sleep`"),
            (Order::Write(Vec::new()), "línea 2: "),
            (Order::Env("A B".to_owned()), "línea 2: a `env` le sobra"),
            // Se lee, pero como dos órdenes.
            (Order::Env("A\npid".to_owned()), "al leerlo sale otro"),
        ] {
            let error = Script::from([Order::Pid, order]).save_temp().unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
            assert!(error.to_string().contains(reason), "{error}");
        }
    }
}
