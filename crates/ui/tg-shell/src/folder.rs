//! La carpeta en la que dice estar un programa.

use std::path::PathBuf;

/// Una carpeta como la cuenta un programa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Folder {
    /// Cómo se llama: la última parte de su ruta.
    pub(crate) name: String,
    /// Dónde está, si es una ruta de este sistema en la que se puede abrir otro terminal.
    /// La de un equipo al que se ha entrado por SSH puede parecerlo sin serlo: eso solo se
    /// ve al ir a usarla.
    pub(crate) path: Option<PathBuf>,
}

impl Folder {
    /// La que eligió el usuario, o la que se hizo para él. A diferencia de la que dice un
    /// programa, vale para abrir otro terminal sea cual sea.
    pub(crate) fn chosen(path: PathBuf) -> Self {
        let name = path.file_name().unwrap_or(path.as_os_str());
        Self {
            name: name.to_string_lossy().into_owned(),
            path: Some(path),
        }
    }

    /// Lee lo que trae [`TermEvent::Cwd`](tg_vt::TermEvent::Cwd): la dirección de OSC 7,
    /// como `file://equipo/C:/con%20espacio`, o la ruta suelta de OSC 9;9. `None` si no
    /// dice ninguna carpeta.
    ///
    /// El equipo no se mira: para saber si es este habría que preguntarle su nombre al
    /// sistema, y cada shell lo escribe a su manera.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let path = match text.split_once("://") {
            Some((scheme, rest)) if scheme.eq_ignore_ascii_case("file") => {
                decode(&rest[rest.find('/')?..])?
            }
            Some(_) => return None,
            None => text.trim_matches('"').to_owned(),
        };
        if path.is_empty() || path.contains(char::is_control) {
            return None;
        }
        let is_separator = |c| c == '/' || (cfg!(windows) && c == '\\');
        let last = path.rsplit(is_separator).find(|part| !part.is_empty());
        let name = last.unwrap_or(&path).to_owned();
        let path = if cfg!(windows) {
            windows_path(&path)
        } else {
            path.starts_with('/').then_some(path)
        };
        Some(Self {
            name,
            path: path.map(PathBuf::from),
        })
    }
}

/// Una carpeta de una unidad, `C:\carpeta`, también como la escribe una dirección:
/// `/C:/carpeta`.
///
/// Ninguna otra vale para abrir. La carpeta la dice cualquier cosa que se escriba en el
/// terminal, como un archivo que se enseña o un equipo al que se ha entrado, y con mirar si
/// existe `\\equipo\cosas` Windows ya se conecta a ese equipo.
fn windows_path(path: &str) -> Option<String> {
    let inside = path.strip_prefix('/').unwrap_or(path);
    let mut start = inside.chars();
    match (start.next(), start.next(), start.next()) {
        (Some(drive), Some(':'), None | Some('/' | '\\')) if drive.is_ascii_alphabetic() => {
            let mut path = inside.replace('/', "\\");
            // `C:` a secas no es la raíz: es la carpeta en la que esté esa unidad.
            if path.len() == 2 {
                path.push('\\');
            }
            Some(path)
        }
        _ => None,
    }
}

/// Deshace los `%20` de una dirección. `None` si lo que queda no es texto.
fn decode(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let [first, after @ ..] = rest {
        let digit = |index: usize| char::from(*after.get(index)?).to_digit(16);
        rest = match (first, digit(0), digit(1)) {
            (b'%', Some(high), Some(low)) => {
                bytes.push((high * 16 + low) as u8);
                &after[2..]
            }
            _ => {
                bytes.push(*first);
                after
            }
        };
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> (String, Option<String>) {
        let folder = Folder::parse(text).unwrap_or_else(|| panic!("{text}"));
        let path = folder.path.map(|path| path.to_str().unwrap().to_owned());
        (folder.name, path)
    }

    fn found(name: &str, path: Option<&str>) -> (String, Option<String>) {
        (name.to_owned(), path.map(str::to_owned))
    }

    #[cfg(windows)]
    #[test]
    fn las_formas_de_decir_una_carpeta() {
        for (text, name, path) in [
            // OSC 7, con equipo y sin él.
            (
                "file://PC/C:/con%20espacio/a",
                "a",
                Some(r"C:\con espacio\a"),
            ),
            ("file:///C:/a/", "a", Some(r"C:\a\")),
            ("FILE:///c:/%C3%B1", "ñ", Some(r"c:\ñ")),
            ("file:///C:/", "C:", Some(r"C:\")),
            ("file:///C:", "C:", Some(r"C:\")),
            // OSC 9;9.
            (r"C:\a\b", "b", Some(r"C:\a\b")),
            (
                "\"C:\\con espacio\"",
                "con espacio",
                Some(r"C:\con espacio"),
            ),
            // Las de red y las de dispositivo solo sirven de título: con mirar si existe la
            // carpeta, Windows ya se conecta a ese equipo.
            (r"\\equipo\cosas\a", "a", None),
            ("//equipo/cosas/a", "a", None),
            ("file:////equipo/cosas/a", "a", None),
            ("file://PC///equipo/cosas/a", "a", None),
            ("file://PC/%5C%5Cequipo%5Ccosas%5Ca", "a", None),
            (r"\\?\UNC\equipo\cosas\a", "a", None),
            (r"\\.\UNC\equipo\cosas\a", "a", None),
            (r"\\?\C:\a", "a", None),
            (r"\\.\pipe\a", "a", None),
            (r"\??\UNC\equipo\a", "a", None),
            // Tampoco las que dependen de dónde se esté.
            (r"\a", "a", None),
            (r"C:a", "C:a", None),
            // Las de WSL, SSH y Git Bash no son de Windows.
            ("file://PC/home/ana", "ana", None),
            ("file://PC/c/Users/ana", "ana", None),
            ("file:///", "/", None),
        ] {
            assert_eq!(parse(text), found(name, path), "{text}");
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn las_formas_de_decir_una_carpeta() {
        for (text, name, path) in [
            ("file://pc/home/ana", "ana", Some("/home/ana")),
            ("file:///con%20espacio/a/", "a", Some("/con espacio/a/")),
            ("File:///%C3%B1", "ñ", Some("/ñ")),
            ("file:///", "/", Some("/")),
            (r"file:///a\b", r"a\b", Some(r"/a\b")),
            ("/home/ana", "ana", Some("/home/ana")),
            (r"C:\a", r"C:\a", None),
        ] {
            assert_eq!(parse(text), found(name, path), "{text}");
        }
    }

    #[test]
    fn lo_que_no_dice_ninguna_carpeta() {
        for text in [
            "",
            "\"\"",
            "file://",
            "file://equipo",
            "https://ejemplo.org/a",
            // Ni texto que no lo es, ni saltos de línea en una pestaña.
            "file:///%FF",
            "file:///a%0Ab",
        ] {
            assert_eq!(Folder::parse(text), None, "{text}");
        }
    }

    #[test]
    fn un_tanto_por_ciento_suelto_se_queda() {
        assert_eq!(decode("/100%/%4/%zz%"), Some("/100%/%4/%zz%".to_owned()));
        assert_eq!(decode("%25%2f%2F"), Some("%//".to_owned()));
    }
}
