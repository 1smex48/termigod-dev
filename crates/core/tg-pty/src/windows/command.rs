//! Lo que recibe `CreateProcessW`: la ruta del programa, su línea, su entorno
//! y su carpeta, en UTF-16.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Component, Path, PathBuf, Prefix};

use windows_sys::Win32::Globalization::{CSTR_EQUAL, CSTR_LESS_THAN, CompareStringOrdinal};

use super::SPAWN;
use crate::{CommandSpec, Error, Result};

/// Todo lo de un programa, comprobado y acabado en cero.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Command {
    /// La ruta completa. Con ella Windows no busca el programa en ningún
    /// sitio; sin ella lo buscaría, entre otros, en la carpeta actual.
    pub(super) program: Vec<u16>,
    pub(super) line: Vec<u16>,
    pub(super) env: Vec<u16>,
    pub(super) cwd: Vec<u16>,
}

impl Command {
    pub(super) fn new(
        command: &CommandSpec,
        cwd: &Path,
        env: &[(OsString, OsString)],
    ) -> Result<Self> {
        let (program, line) = match command {
            CommandSpec::Args { program, args } => {
                if is_batch(program) {
                    return Err(Error::new(
                        SPAWN,
                        format!(
                            "«{}» lo lee cmd.exe, que no sigue las reglas de comillas con las \
                             que se pasan los argumentos: tiene que ir con la línea ya montada",
                            program.display()
                        ),
                    ));
                }
                (program, args_line(program, args)?)
            }
            CommandSpec::Line { program, line } => (program, wide("la línea", line)?),
        };
        for (what, path) in [("del programa", &**program), ("de la carpeta", cwd)] {
            if !path.is_absolute() {
                return Err(Error::new(
                    SPAWN,
                    format!(
                        "hace falta la ruta completa {what}, no «{}»",
                        path.display()
                    ),
                ));
            }
        }
        // Con el prefijo, el programa ve así su propia ruta, y no todos lo entienden.
        // Pero uno con una ruta de 260 caracteres o más solo se puede lanzar con él.
        let program = match program.as_os_str().encode_wide().count() {
            ..260 => plain(program),
            _ => program.into(),
        };
        Ok(Self {
            program: wide("la ruta del programa", program.as_os_str())?,
            line,
            env: env_block(env)?,
            cwd: wide("la ruta de la carpeta", plain(cwd).as_os_str())?,
        })
    }
}

/// `path` sin el prefijo `\\?\`, o `\\?\UNC\` si es de la red, que le pone
/// `Path::canonicalize`, si sin él es la misma. Es lo que hace la biblioteca
/// estándar.
///
/// Windows lo admite, pero hay shells que no: `cmd` se va a la carpeta de
/// Windows, y en PowerShell falla `cd ..`. A una carpeta no le hace falta por
/// larga que sea su ruta: la de un proceso no puede pasar de 258 caracteres, con
/// él o sin él.
fn plain(path: &Path) -> Cow<'_, Path> {
    let kind = match path.components().next() {
        Some(Component::Prefix(prefix)) => Some(prefix.kind()),
        _ => None,
    };
    let (start, prefix) = match kind {
        Some(Prefix::VerbatimDisk(_)) => ("", r"\\?\"),
        Some(Prefix::VerbatimUNC(..)) => (r"\\", r"\\?\UNC\"),
        _ => return path.into(),
    };
    let units = path.as_os_str().encode_wide().skip(prefix.len());
    let units: Vec<u16> = start.encode_utf16().chain(units).collect();
    let short = PathBuf::from(OsString::from_wide(&units));
    // Con el prefijo la ruta va tal cual, y sin él Windows le quita, por
    // ejemplo, los puntos del final de un nombre. Si no cambia nada, es la
    // misma.
    if std::path::absolute(&short).is_ok_and(|path| path.as_os_str() == short.as_os_str()) {
        return short.into();
    }
    path.into()
}

/// `text` en UTF-16 y acabado en cero. Si ya llevaba uno es un error, porque
/// Windows lo cortaría ahí sin decir nada.
fn wide(what: &str, text: &OsStr) -> Result<Vec<u16>> {
    let mut out = Vec::with_capacity(text.len() + 1);
    push(what, text, &mut out)?;
    out.push(0);
    Ok(out)
}

fn push(what: &str, text: &OsStr, out: &mut Vec<u16>) -> Result<()> {
    let start = out.len();
    out.extend(text.encode_wide());
    if out[start..].contains(&0) {
        return Err(Error::new(
            SPAWN,
            format!("{what} lleva dentro un carácter nulo"),
        ));
    }
    Ok(())
}

/// Si Windows ejecutaría `program` con `cmd.exe`. Al abrir un archivo se come
/// los puntos y los espacios del final de su nombre.
fn is_batch(program: &Path) -> bool {
    let name = program.as_os_str().to_string_lossy().to_ascii_lowercase();
    let name = name.trim_end_matches(['.', ' ']);
    name.ends_with(".bat") || name.ends_with(".cmd")
}

const SPACE: u16 = b' ' as u16;
const TAB: u16 = b'\t' as u16;
const NEWLINE: u16 = b'\n' as u16;
const VERTICAL_TAB: u16 = 0x0b;
const QUOTE: u16 = b'"' as u16;
const BACKSLASH: u16 = b'\\' as u16;

/// La línea de `program` con `args`, con las reglas de comillas del runtime de
/// C de Microsoft.
fn args_line(program: &Path, args: &[impl AsRef<OsStr>]) -> Result<Vec<u16>> {
    // El nombre del programa tiene otras reglas: va entre comillas y nada lo
    // escapa. Una ruta no puede llevar comillas.
    let mut line = vec![QUOTE];
    push("la ruta del programa", program.as_os_str(), &mut line)?;
    if line[1..].contains(&QUOTE) {
        return Err(Error::new(
            SPAWN,
            format!("«{}» no puede ser una ruta", program.display()),
        ));
    }
    line.push(QUOTE);
    for arg in args {
        let mut text = Vec::new();
        push("un argumento", arg.as_ref(), &mut text)?;
        line.push(SPACE);
        quote(&text, &mut line);
    }
    line.push(0);
    Ok(line)
}

/// Añade `arg` a `line` de forma que el programa lo lea igual.
///
/// Dentro de las comillas, una barra invertida solo significa algo si la sigue
/// una comilla: entonces dos son una, y la comilla lleva delante una más.
fn quote(arg: &[u16], line: &mut Vec<u16>) {
    let special = [SPACE, TAB, NEWLINE, VERTICAL_TAB, QUOTE];
    if !arg.is_empty() && !arg.iter().any(|unit| special.contains(unit)) {
        line.extend_from_slice(arg);
        return;
    }
    line.push(QUOTE);
    let mut backslashes = 0;
    for &unit in arg {
        match unit {
            BACKSLASH => backslashes += 1,
            QUOTE => {
                line.extend(std::iter::repeat_n(BACKSLASH, backslashes + 1));
                backslashes = 0;
            }
            _ => backslashes = 0,
        }
        line.push(unit);
    }
    // Las del final van delante de la comilla que cierra.
    line.extend(std::iter::repeat_n(BACKSLASH, backslashes));
    line.push(QUOTE);
}

/// El entorno como lo quiere Windows: `NOMBRE=valor` y un cero por cada
/// variable, en orden alfabético, y otro cero al final. Nunca sale vacío, que
/// Windows entendería como «el de este proceso».
fn env_block(env: &[(impl AsRef<OsStr>, impl AsRef<OsStr>)]) -> Result<Vec<u16>> {
    let mut variables = Vec::with_capacity(env.len());
    for (name, value) in env {
        let (name, value) = (name.as_ref(), value.as_ref());
        let units: Vec<u16> = name.encode_wide().collect();
        // Los nombres que empiezan por `=` existen: `=C:` es la carpeta actual
        // de esa unidad.
        if units.is_empty() || units[1..].contains(&u16::from(b'=')) {
            return Err(Error::new(
                SPAWN,
                format!("«{}» no puede ser una variable de entorno", name.display()),
            ));
        }
        variables.push((units, value));
    }
    // Conserva el orden entre las iguales.
    variables.sort_by(|(a, _), (b, _)| compare_names(a, b));

    let mut block = Vec::new();
    for same in variables.chunk_by(|(a, _), (b, _)| compare_names(a, b).is_eq()) {
        // Vale la última, con el nombre de la primera. Es lo que hace Windows si se
        // le da otro valor a una que ya está, y también la biblioteca estándar.
        let ([(name, _), ..], [.., (_, value)]) = (same, same) else {
            continue;
        };
        let start = block.len();
        block.extend_from_slice(name);
        if block[start..].contains(&0) {
            return Err(Error::new(
                SPAWN,
                "el nombre de una variable de entorno lleva dentro un carácter nulo",
            ));
        }
        block.push(b'='.into());
        // Sin el valor, que puede ser una clave.
        let what = format!(
            "la variable de entorno «{}»",
            String::from_utf16_lossy(name)
        );
        push(&what, value, &mut block)?;
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    Ok(block)
}

/// Compara dos nombres como los compara Windows, sin distinguir mayúsculas.
fn compare_names(a: &[u16], b: &[u16]) -> Ordering {
    let len = |name: &[u16]| i32::try_from(name.len()).unwrap_or(i32::MAX);
    // SAFETY: cada puntero va con su longitud.
    match unsafe { CompareStringOrdinal(a.as_ptr(), len(a), b.as_ptr(), len(b), 1) } {
        CSTR_LESS_THAN => Ordering::Less,
        CSTR_EQUAL => Ordering::Equal,
        _ => Ordering::Greater,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(units: &[u16]) -> String {
        String::from_utf16(units).unwrap()
    }

    fn line(program: &str, args: &[&str]) -> String {
        let line = args_line(Path::new(program), args).unwrap();
        assert_eq!(line.last(), Some(&0));
        text(&line[..line.len() - 1])
    }

    #[test]
    fn cada_argumento_lleva_solo_las_comillas_que_necesita() {
        for (arg, expected) in [
            ("llano", "llano"),
            ("--a=b", "--a=b"),
            (r"C:\una\ruta\", r"C:\una\ruta\"),
            ("", r#""""#),
            ("con espacio", r#""con espacio""#),
            ("con\ttab", "\"con\ttab\""),
            ("dos\nlíneas", "\"dos\nlíneas\""),
            (r#"di "hola""#, r#""di \"hola\"""#),
            (r#"\""#, r#""\\\"""#),
            // Una barra solo se dobla delante de una comilla, también de la
            // que cierra.
            (r"C:\con espacio\", r#""C:\con espacio\\""#),
            (r"a\\b c", r#""a\\b c""#),
            (r#"a\\"b"#, r#""a\\\\\"b""#),
        ] {
            assert_eq!(
                line("p.exe", &[arg]),
                format!("\"p.exe\" {expected}"),
                "{arg}"
            );
        }
        assert_eq!(line(r"C:\a b\p.exe", &[]), r#""C:\a b\p.exe""#);
        assert_eq!(line("p.exe", &["a", "", "b"]), r#""p.exe" a "" b"#);
    }

    #[test]
    fn lo_que_no_es_unicode_pasa_tal_cual() {
        let lone = OsString::from_wide(&[0xd83d, 0x0041]);
        let line = args_line(Path::new("p"), &[lone]).unwrap();
        assert_eq!(line[line.len() - 3..], [0xd83d, 0x0041, 0]);
    }

    #[test]
    fn el_entorno_va_en_orden_y_las_repetidas_son_una() {
        let env = [
            ("Zeta", "1"),
            ("ruta", "vieja"),
            ("=C:", r"C:\x"),
            ("alfa", "a=b"),
            ("RUTA", ""),
            // `ñ` y `Ñ` son la misma, y `_` va detrás de las letras. Queda el primer
            // nombre, con el último valor.
            ("ñ", "1"),
            ("Ñ", "2"),
            ("_", "x"),
            ("Ruta", "nueva"),
        ];
        assert_eq!(
            text(&env_block(&env).unwrap()),
            "=C:=C:\\x\0alfa=a=b\0ruta=nueva\0Zeta=1\0_=x\0ñ=2\0\0"
        );
    }

    #[test]
    fn un_entorno_vacio_es_un_entorno_vacio() {
        let none: [(&str, &str); 0] = [];
        assert_eq!(env_block(&none).unwrap(), [0, 0]);
    }

    #[test]
    fn lo_que_windows_cortaria_o_leeria_mal_es_un_error() {
        for name in ["", "A=B", "=C:=", "A\0B"] {
            assert!(env_block(&[(name, "x")]).is_err(), "{name:?}");
        }
        let error = env_block(&[("CLAVE", "sec\0reto")]).unwrap_err();
        assert!(error.detail().contains("«CLAVE»"), "{error}");
        assert!(!error.detail().contains("sec"), "{error}");
        assert!(args_line(Path::new("p"), &["a\0b"]).is_err());
        assert!(args_line(Path::new("p\"q"), &[""; 0]).is_err());
        assert!(wide("x", OsStr::new("a\0b")).is_err());
    }

    #[test]
    fn a_la_carpeta_se_le_quita_el_prefijo_si_sin_el_es_la_misma() {
        for (dir, expected) in [
            (r"\\?\C:\", r"C:\"),
            (
                r"\\?\c:\mi carpeta (ñandú) & más",
                r"c:\mi carpeta (ñandú) & más",
            ),
            (r"\\?\C:\a\", r"C:\a\"),
            (r"\\?\UNC\servidor\datos", r"\\servidor\datos"),
            (r"\\?\UNC\servidor\datos\mi ñ\", r"\\servidor\datos\mi ñ\"),
        ] {
            assert_eq!(plain(Path::new(dir)).as_os_str(), expected, "{dir}");
        }
        for dir in [
            r"C:\a",
            r"C:\a\..\b.",
            r"\\servidor\datos",
            r"\\?\UNC\servidor\datos\a.",
            r"\\?\UNC\servidor\datos\a/b",
            r"\\?\Volume{00000000-0000-0000-0000-000000000000}\a",
            // Sin el prefijo, Windows leería otra cosa.
            r"\\?\C:",
            r"\\?\C:\a.",
            r"\\?\C:\a ",
            r"\\?\C:\a.\b",
            r"\\?\C:\a\..\b",
            r"\\?\C:\a/b",
            r"\\?\C:\a\\b",
            r"\\?\C:\a\NUL",
        ] {
            assert_eq!(plain(Path::new(dir)).as_os_str(), dir, "{dir}");
        }
    }

    #[test]
    fn el_programa_pierde_el_prefijo_si_sin_el_se_puede_lanzar() {
        let long = format!(r"\\?\C:\{}\p.exe", "x".repeat(247));
        assert_eq!(long.len(), 260);
        let shorter = long.replacen('x', "", 1);
        for (program, expected) in [
            (r"C:\a b\p.exe", r"C:\a b\p.exe"),
            (r"\\?\C:\a b\p.exe", r"C:\a b\p.exe"),
            (r"\\?\C:\a.\p.exe", r"\\?\C:\a.\p.exe"),
            (&shorter, &shorter[4..]),
            (&long, &long),
        ] {
            let command = CommandSpec::Args {
                program: program.into(),
                args: Vec::new(),
            };
            let command = Command::new(&command, Path::new(r"C:\"), &[]).unwrap();
            assert_eq!(text(&command.program), format!("{expected}\0"));
            // Su nombre en la línea, como lo pide quien lanza.
            assert_eq!(text(&command.line), format!("\"{program}\"\0"));
        }
    }

    #[test]
    fn se_reconoce_lo_que_ejecuta_cmd() {
        for name in [
            "a.bat",
            "a.CMD",
            "a.exe.Bat",
            "a.cmd. .",
            "a.bat ",
            "a.cmd...",
        ] {
            assert!(is_batch(&Path::new(r"C:\x y").join(name)), "{name}");
        }
        for name in ["a.exe", "a", "bat", "cmd.exe", "a.bat.exe", "a.cmdx"] {
            assert!(!is_batch(&Path::new(r"C:\x.cmd").join(name)), "{name}");
        }
    }
}
