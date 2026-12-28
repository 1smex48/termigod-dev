//! Entender un parche de `git diff-tree --patch`, como lo pide [`tg_git::Git::diff`].
//!
//! Son bytes, y lo que haya en los archivos puede ser cualquier cosa, también algo que parezca una
//! cabecera. Por eso las líneas de un trozo se cuentan con lo que dice el suyo, y no se reconocen
//! por cómo empiezan. **Lo que no se espera es un error**: saltárselo sería callar un cambio.
//!
//! Lo que hace git y no es evidente, visto con la 2.55.0:
//!
//! - Una ruta con comillas, barras invertidas o caracteres de control va entre comillas, como una
//!   cadena de C. Una con espacios, no, y entonces la cabecera `diff --git` no dice dónde acaba la
//!   primera: solo se sabe porque las dos son la misma. Si no lo son, hay líneas `rename`.
//! - Detrás de una ruta con espacios, `---` y `+++` llevan un tabulador, también si va entre
//!   comillas.
//! - Un archivo que pasa a ser un enlace o un submódulo son dos seguidos, borrado y nuevo, con la
//!   misma ruta.
//! - Uno vacío, nuevo o borrado, no lleva nada detrás de `index`; y sin la línea `index`, lo de
//!   dentro no ha cambiado.

use std::path::PathBuf;

use tg_git::DifferenceKind;

use crate::patch::{Content, FileChange, FileMode, Hunk, Line, LineKind, PatchError};
use crate::tree::is_object;

type Result<T> = std::result::Result<T, PatchError>;

/// El archivo vacío, para git: con SHA-1 y con SHA-256.
const EMPTY: [&[u8]; 2] = [
    b"e69de29bb2d1d6434b8b29ae775ad8c2e48c5391",
    b"473a0f4c3be8a93681a267e3b1e9a7dcda1185436fe141f7749120a303721813",
];

/// Lo que va detrás de una línea que no acaba en un salto. Git no lo traduce.
const NO_END: &[u8] = b"\\ No newline at end of file";

/// Todos los archivos del parche.
pub(crate) fn files(patch: &[u8]) -> Result<Vec<FileChange>> {
    let mut lines = Lines {
        rest: patch,
        number: 0,
    };
    let mut files: Vec<FileChange> = Vec::new();
    let mut last_name = Vec::new();
    while !lines.rest.is_empty() {
        let (name, file) = file(&mut lines)?;
        match files.last_mut() {
            Some(last) if last_name == name && is_retyped(last, &file) => retype(last, file),
            _ => files.push(file),
        }
        last_name = name;
    }
    Ok(files)
}

struct Lines<'a> {
    rest: &'a [u8],
    /// Cuál se ha leído la última, contando desde la 1.
    number: usize,
}

impl<'a> Lines<'a> {
    fn next(&mut self) -> Result<&'a [u8]> {
        let end = self.rest.iter().position(|&byte| byte == b'\n');
        self.number += 1;
        let end = end.ok_or_else(|| self.wrong("está cortado"))?;
        let line = &self.rest[..end];
        self.rest = &self.rest[end + 1..];
        Ok(line)
    }

    /// La siguiente, sin `start`, si empieza así. Si no, se queda para después.
    fn next_after(&mut self, start: &[u8]) -> Result<Option<&'a [u8]>> {
        if !self.rest.starts_with(start) {
            return Ok(None);
        }
        Ok(self.next()?.strip_prefix(start))
    }

    /// Que lo último que se ha leído está mal.
    fn wrong(&self, why: &'static str) -> PatchError {
        PatchError::Broken {
            line: self.number,
            why,
        }
    }
}

/// Lo que dice la cabecera de un archivo.
#[derive(Default)]
struct Head<'a> {
    modes: [Option<FileMode>; 2],
    is_new: bool,
    is_deleted: bool,
    names: [Option<Vec<u8>>; 2],
    /// Lo que llevaba y lo que lleva dentro, si es distinto.
    objects: Option<[&'a [u8]; 2]>,
}

/// El siguiente archivo, con su ruta tal como la da git: en Windows, la de [`path`] puede ser la misma
/// para dos distintas.
fn file(lines: &mut Lines<'_>) -> Result<(Vec<u8>, FileChange)> {
    let Some(names) = lines.next_after(b"diff --git ")? else {
        lines.next()?;
        return Err(lines.wrong("no empieza ningún archivo"));
    };
    let start = lines.number;
    let at_start = |why| PatchError::Broken { line: start, why };
    let head = head(lines)?;
    let [from, to] = match head.names {
        [Some(from), Some(to)] if !head.is_new && !head.is_deleted => [from, to],
        [None, None] => {
            let name = same_name(names).ok_or_else(|| at_start("no se sabe de qué archivo es"))?;
            [name.clone(), name]
        }
        _ => return Err(at_start("no se sabe cómo se llama el archivo")),
    };
    let content = content(
        lines,
        &head.objects,
        head.is_new,
        head.is_deleted,
        [&from, &to],
    )?;
    let kind = match (head.is_new, head.is_deleted) {
        (false, false) if head.modes[0].is_some() != head.modes[1].is_some() => {
            return Err(at_start("falta qué clase de archivo es"));
        }
        (false, false) if from != to => DifferenceKind::Renamed { from: path(&from) },
        (false, false) if head.objects.is_none() && head.modes == [None; 2] => {
            return Err(at_start("no se dice qué ha cambiado"));
        }
        (false, false) => DifferenceKind::Modified,
        (true, false) => DifferenceKind::Added,
        (false, true) => DifferenceKind::Deleted,
        (true, true) => return Err(at_start("es nuevo y borrado a la vez")),
    };
    let [mode_before, mode_after] = head.modes;
    let file = FileChange {
        path: path(&to),
        kind,
        mode_before,
        mode_after,
        content,
    };
    Ok((to, file))
}

fn head<'a>(lines: &mut Lines<'a>) -> Result<Head<'a>> {
    let mut head = Head::default();
    loop {
        if let Some(text) = lines.next_after(b"old mode ")? {
            head.modes[0] = Some(mode(text, lines)?);
        } else if let Some(text) = lines.next_after(b"new mode ")? {
            head.modes[1] = Some(mode(text, lines)?);
        } else if let Some(text) = lines.next_after(b"new file mode ")? {
            head.modes[1] = Some(mode(text, lines)?);
            head.is_new = true;
        } else if let Some(text) = lines.next_after(b"deleted file mode ")? {
            head.modes[0] = Some(mode(text, lines)?);
            head.is_deleted = true;
        } else if let Some(text) = lines.next_after(b"rename from ")? {
            head.names[0] = Some(name(text).ok_or_else(|| lines.wrong(BAD_PATH))?);
        } else if let Some(text) = lines.next_after(b"rename to ")? {
            head.names[1] = Some(name(text).ok_or_else(|| lines.wrong(BAD_PATH))?);
        } else if let Some(text) = lines.next_after(b"index ")? {
            let wrong = || lines.wrong("no se entiende la línea «index»");
            let mut fields = text.splitn(2, |&byte| byte == b' ');
            let objects = fields.next().and_then(objects).ok_or_else(wrong)?;
            head.objects = Some(objects);
            if let Some(text) = fields.next() {
                head.modes = [Some(mode(text, lines)?); 2];
            }
        } else if lines.next_after(b"similarity index ")?.is_none() {
            return Ok(head);
        }
    }
}

/// `OBJETO..OBJETO`
fn objects(text: &[u8]) -> Option<[&[u8]; 2]> {
    let half = text.len().checked_sub(2)? / 2;
    let (before, after) = (text.get(..half)?, text.get(half + 2..)?);
    let is_good = text[half..].starts_with(b"..") && is_object(before) && is_object(after);
    is_good.then_some([before, after])
}

/// Git solo guarda cinco, y los da siempre con seis cifras.
fn mode(text: &[u8], lines: &Lines<'_>) -> Result<FileMode> {
    match text {
        b"100644" => Ok(FileMode::Regular),
        b"100755" => Ok(FileMode::Executable),
        b"120000" => Ok(FileMode::Link),
        b"160000" => Ok(FileMode::Submodule),
        _ => Err(lines.wrong("no se sabe qué clase de archivo es")),
    }
}

/// Lo que va detrás de la cabecera.
fn content(
    lines: &mut Lines<'_>,
    objects: &Option<[&[u8]; 2]>,
    is_new: bool,
    is_deleted: bool,
    names: [&[u8]; 2],
) -> Result<Content> {
    let Some([before, after]) = objects else {
        // Si no se dice qué llevaba y qué lleva, es lo mismo.
        return if is_new || is_deleted {
            Err(lines.wrong("falta la línea «index»"))
        } else {
            Ok(Content::Text(Vec::new()))
        };
    };
    if let Some(text) = lines.next_after(b"Binary files ")? {
        return if text.ends_with(b" differ") {
            Ok(Content::Binary)
        } else {
            Err(lines.wrong("no se entiende qué dice de un archivo que no es de texto"))
        };
    }
    let Some(before_label) = lines.next_after(b"--- ")? else {
        let is_empty = is_new && EMPTY.contains(after) || is_deleted && EMPTY.contains(before);
        return if is_empty {
            Ok(Content::Text(Vec::new()))
        } else {
            Err(lines.wrong("falta lo que ha cambiado"))
        };
    };
    let wrong_name = "el nombre no es el de la cabecera";
    if label(before_label, b"a/") != Some((!is_new).then(|| names[0].to_vec())) {
        return Err(lines.wrong(wrong_name));
    }
    let after_label = lines.next_after(b"+++ ")?;
    let after_label = after_label.ok_or_else(|| lines.wrong("falta la línea «+++»"))?;
    if label(after_label, b"b/") != Some((!is_deleted).then(|| names[1].to_vec())) {
        return Err(lines.wrong(wrong_name));
    }
    let mut hunks: Vec<Hunk> = Vec::new();
    while let Some(header) = lines.next_after(b"@@ ")? {
        let ends = hunks
            .last()
            .map_or((1, 1), |last| (last.before.end, last.after.end));
        hunks.push(hunk(header, ends, lines)?);
    }
    if hunks.is_empty() {
        return Err(lines.wrong("falta lo que ha cambiado"));
    }
    Ok(Content::Text(hunks))
}

/// Un trozo, desde detrás de su primer `@@`. `ends` es donde acabó el anterior en cada lado.
fn hunk(header: &[u8], ends: (u32, u32), lines: &mut Lines<'_>) -> Result<Hunk> {
    let ranges = ranges(header).ok_or_else(|| lines.wrong("no se entiende la línea «@@»"))?;
    let [before, after] = ranges;
    // Entre dos trozos no cambia nada: hay las mismas líneas en un lado que en el otro.
    let gaps = [
        before.start.checked_sub(ends.0),
        after.start.checked_sub(ends.1),
    ];
    if gaps[0].is_none() || gaps[0] != gaps[1] {
        return Err(lines.wrong("los trozos no encajan"));
    }
    let mut left = [before.len(), after.len()];
    let mut inside: Vec<Line> = Vec::new();
    loop {
        if lines.rest.starts_with(NO_END) {
            let is_whole = lines.next()? == NO_END;
            match inside.last_mut().filter(|line| line.ends && is_whole) {
                Some(line) => line.ends = false,
                None => return Err(lines.wrong("no se sabe qué línea no acaba en un salto")),
            }
            continue;
        }
        if left == [0, 0] {
            break;
        }
        let line = lines.next()?;
        let (kind, [from_before, from_after]) = match line.first() {
            Some(b' ') => (LineKind::Same, [1, 1]),
            Some(b'-') => (LineKind::Removed, [1, 0]),
            Some(b'+') => (LineKind::Added, [0, 1]),
            _ => return Err(lines.wrong("el trozo acaba antes de tiempo")),
        };
        let rest = [
            left[0].checked_sub(from_before),
            left[1].checked_sub(from_after),
        ];
        let [Some(rest_before), Some(rest_after)] = rest else {
            return Err(lines.wrong("el trozo tiene más líneas de las que dice"));
        };
        left = [rest_before, rest_after];
        inside.push(Line {
            kind,
            text: line[1..].to_vec(),
            ends: true,
        });
    }
    Ok(Hunk {
        before,
        after,
        lines: inside,
    })
}

/// `-1,4 +1,5 @@ y lo que sea`: qué líneas ocupa en cada lado.
fn ranges(header: &[u8]) -> Option<[std::ops::Range<u32>; 2]> {
    let mut fields = header.splitn(3, |&byte| byte == b' ');
    let before = range(fields.next()?.strip_prefix(b"-")?)?;
    let after = range(fields.next()?.strip_prefix(b"+")?)?;
    // Detrás va el principio de la función en la que está, que no hace falta.
    let end = fields.next()?;
    (end == b"@@" || end.starts_with(b"@@ ")).then_some([before, after])
}

/// `1,4`, o `1` si es una sola. Si no hay ninguna dice la de delante.
fn range(text: &[u8]) -> Option<std::ops::Range<u32>> {
    let text = str::from_utf8(text).ok()?;
    let number = |text: &str| {
        let is_number = text.bytes().all(|byte| byte.is_ascii_digit());
        is_number.then(|| text.parse::<u32>().ok())?
    };
    let (start, count) = text.split_once(',').unwrap_or((text, "1"));
    let (start, count) = (number(start)?, number(count)?);
    let start = if count == 0 {
        start.checked_add(1)?
    } else {
        start
    };
    (start > 0).then_some(start..start.checked_add(count)?)
}

const BAD_PATH: &str = "no se entiende la ruta";

/// El nombre del archivo, si en `a/NOMBRE b/NOMBRE` es el mismo las dos veces.
fn same_name(names: &[u8]) -> Option<Vec<u8>> {
    let [before, after] = if names.starts_with(b"\"") {
        let (before, rest) = unquote(names)?;
        [before, name(rest.strip_prefix(b" ")?)?]
    } else {
        let half = names.len() / 2;
        let is_split = names.get(half) == Some(&b' ') && names.len() % 2 == 1;
        is_split.then(|| [names[..half].to_vec(), names[half + 1..].to_vec()])?
    };
    let name = before.strip_prefix(b"a/")?;
    (after.strip_prefix(b"b/") == Some(name) && !name.is_empty()).then(|| name.to_vec())
}

/// La ruta que va detrás de `---` o de `+++`: `Some(None)` es que ahí no hay archivo.
fn label(text: &[u8], prefix: &[u8]) -> Option<Option<Vec<u8>>> {
    if text == b"/dev/null" {
        return Some(None);
    }
    let name = name(text.strip_suffix(b"\t").unwrap_or(text))?;
    Some(Some(name.strip_prefix(prefix)?.to_vec()))
}

/// Una ruta sola, con comillas o sin ellas.
fn name(text: &[u8]) -> Option<Vec<u8>> {
    if !text.starts_with(b"\"") {
        return (!text.is_empty()).then(|| text.to_vec());
    }
    let (name, rest) = unquote(text)?;
    (rest.is_empty() && !name.is_empty()).then_some(name)
}

/// Lo que va entre comillas, y lo que hay detrás.
fn unquote(text: &[u8]) -> Option<(Vec<u8>, &[u8])> {
    let mut rest = text.strip_prefix(b"\"")?;
    let mut name = Vec::new();
    loop {
        let (&byte, after) = rest.split_first()?;
        rest = after;
        match byte {
            b'"' => return Some((name, rest)),
            b'\\' => {}
            _ => {
                name.push(byte);
                continue;
            }
        }
        let (&escaped, after) = rest.split_first()?;
        rest = after;
        name.push(match escaped {
            b'a' => 0x07,
            b'b' => 0x08,
            b't' => b'\t',
            b'n' => b'\n',
            b'v' => 0x0b,
            b'f' => 0x0c,
            b'r' => b'\r',
            b'"' | b'\\' => escaped,
            b'0'..=b'3' => {
                let (digits, after) = rest.split_at_checked(2)?;
                rest = after;
                digits.iter().try_fold(escaped - b'0', |byte, digit| {
                    matches!(digit, b'0'..=b'7').then(|| byte * 8 + (digit - b'0'))
                })?
            }
            _ => return None,
        });
    }
}

/// Una ruta, como las da `tg_git`.
#[cfg(unix)]
fn path(bytes: &[u8]) -> PathBuf {
    let name: std::ffi::OsString = std::os::unix::ffi::OsStringExt::from_vec(bytes.to_vec());
    name.into()
}

/// Una ruta, como las da `tg_git`: git usa `/` también en Windows, y lo que no es UTF-8 sale con el
/// carácter de sustitución.
#[cfg(windows)]
fn path(bytes: &[u8]) -> PathBuf {
    let name = String::from_utf8_lossy(bytes);
    std::path::Path::new(&*name).components().collect()
}

/// Si dos con la misma ruta son las mitades de un archivo que ahora es de otra clase.
fn is_retyped(deleted: &FileChange, added: &FileChange) -> bool {
    let kinds = (&deleted.kind, &added.kind);
    kinds == (&DifferenceKind::Deleted, &DifferenceKind::Added)
}

/// Las junta. Lo que llevaba va quitado entero, y lo que lleva, nuevo entero.
fn retype(file: &mut FileChange, added: FileChange) {
    file.kind = DifferenceKind::Retyped;
    file.mode_after = added.mode_after;
    let old = std::mem::replace(&mut file.content, Content::Binary);
    if let (Content::Text(old), Content::Text(new)) = (old, added.content) {
        let hunks = old.into_iter().chain(new);
        let whole = hunks.reduce(|old, new| Hunk {
            before: old.before,
            after: new.after,
            lines: [old.lines, new.lines].concat(),
        });
        file.content = Content::Text(whole.into_iter().collect());
    }
}
