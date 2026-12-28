//! Lo que comparten los tests: parches escritos como los de git, sin git.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::path::{Path, PathBuf};

use similar::{Algorithm, DiffOp, DiffTag, capture_diff_slices, group_diff_ops};
use tg_git::Patch;

use crate::{ChangeSet, TreeId};

/// Una foto inventada.
pub(crate) fn tree(number: u32) -> TreeId {
    TreeId::new(&format!("{number:040x}")).unwrap()
}

/// Un parche de git, sin nada demasiado grande.
pub(crate) fn patch(bytes: &[u8]) -> Patch {
    let (bytes, too_big) = (bytes.to_vec(), Vec::new());
    Patch { bytes, too_big }
}

/// Lo que cambia de la foto `from` a la `to` si unos archivos pasan de una forma a otra.
pub(crate) fn changes(from: u32, to: u32, before: &Files, after: &Files) -> ChangeSet {
    let bytes = write_patch(before, after, &BTreeMap::new(), 3);
    ChangeSet::read(tree(from), tree(to), &patch(&bytes), Vec::new()).unwrap()
}

/// Los archivos de una foto, por su ruta.
pub(crate) type Files = BTreeMap<String, Vec<u8>>;

pub(crate) fn files<const N: usize>(files: [(&str, &str); N]) -> Files {
    let files = files.map(|(path, text)| (path.to_owned(), text.as_bytes().to_vec()));
    files.into()
}

/// El parche que daría git con `context` líneas alrededor. `renames` dice cómo se llama ahora un
/// archivo que ha cambiado de nombre: git lo adivina, y aquí se sabe.
///
/// Cada línea que quita o que pone sale de comparar los dos textos con `similar`, y no con git. Lo que
/// escribe git de verdad está copiado en los tests de `patch.rs`.
pub(crate) fn write_patch(
    before: &Files,
    after: &Files,
    renames: &BTreeMap<String, String>,
    context: usize,
) -> Vec<u8> {
    let mut patch = Vec::new();
    let mut pairs: Vec<(Option<&String>, Option<&String>)> = Vec::new();
    for old in before.keys() {
        let new = renames.get(old).unwrap_or(old);
        let new = after.get_key_value(new).map(|(new, _)| new);
        pairs.push((Some(old), new));
    }
    for new in after.keys() {
        if !pairs.iter().any(|(_, one)| *one == Some(new)) {
            pairs.push((None, Some(new)));
        }
    }
    pairs.sort_by_key(|(old, new)| new.or(*old));
    for (old, new) in pairs {
        let inside = |files: &Files, path: Option<&String>| {
            path.and_then(|path| files.get(path))
                .cloned()
                .unwrap_or_default()
        };
        let (from, to) = (inside(before, old), inside(after, new));
        if old == new && from == to {
            continue;
        }
        let name = |path: Option<&String>| path.or(new).or(old).unwrap().clone();
        let mut head = format!("diff --git a/{} b/{}\n", name(old), name(new));
        match (old, new) {
            (None, _) => head.push_str("new file mode 100644\n"),
            (_, None) => head.push_str("deleted file mode 100644\n"),
            (Some(old), Some(new)) if old != new => {
                write!(
                    head,
                    "similarity index 50%\nrename from {old}\nrename to {new}\n"
                )
                .unwrap();
            }
            _ => {}
        }
        if from != to || old.is_none() || new.is_none() {
            let mode = if old.is_some() && new.is_some() {
                " 100644"
            } else {
                ""
            };
            let [a, b] = [(old, &from), (new, &to)]
                .map(|(path, inside)| path.map_or("0".repeat(40), |_| object(inside)));
            writeln!(head, "index {a}..{b}{mode}").unwrap();
        }
        let hunks = write_hunks(&from, &to, context);
        if !hunks.is_empty() {
            for (mark, side, path) in [("---", "a", old), ("+++", "b", new)] {
                match path {
                    Some(path) => {
                        let tab = if path.contains(' ') { "\t" } else { "" };
                        writeln!(head, "{mark} {side}/{path}{tab}").unwrap();
                    }
                    None => writeln!(head, "{mark} /dev/null").unwrap(),
                }
            }
        }
        patch.extend(head.into_bytes());
        patch.extend(hunks);
    }
    patch
}

fn object(inside: &[u8]) -> String {
    if inside.is_empty() {
        return "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391".to_owned();
    }
    let mut hasher = DefaultHasher::new();
    inside.hash(&mut hasher);
    format!("{:040x}", hasher.finish())
}

fn write_hunks(before: &[u8], after: &[u8], context: usize) -> Vec<u8> {
    let split = |text| <[u8]>::split_inclusive(text, |byte| *byte == b'\n').collect::<Vec<_>>();
    let (old, new) = (split(before), split(after));
    let mut hunks = Vec::new();
    // `similar` no siempre dice bien en qué punto del otro lado va lo que solo está en uno.
    let mut at = (0, 0);
    let ops = capture_diff_slices(Algorithm::Myers, &old, &new).into_iter();
    let ops = ops.map(|op| {
        let ((old_index, new_index), old_len) = (at, op.old_range().len());
        let new_len = op.new_range().len();
        at = (old_index + old_len, new_index + new_len);
        match op.tag() {
            DiffTag::Equal => DiffOp::Equal {
                old_index,
                new_index,
                len: old_len,
            },
            _ => DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len,
            },
        }
    });
    let ops = ops.collect();
    for group in group_diff_ops(ops, context) {
        let (Some(first), Some(last)) = (group.first(), group.last()) else {
            continue;
        };
        let range = |start: usize, end: usize| match end - start {
            0 => format!("{start},0"),
            1 => format!("{}", start + 1),
            count => format!("{},{count}", start + 1),
        };
        let from = range(first.old_range().start, last.old_range().end);
        let to = range(first.new_range().start, last.new_range().end);
        hunks.extend(format!("@@ -{from} +{to} @@ código\n").into_bytes());
        for op in &group {
            let is_same = op.tag() == DiffTag::Equal;
            let old = old[op.old_range()].iter();
            let new = new[op.new_range()].iter();
            let old = old.map(|line| (if is_same { b' ' } else { b'-' }, line));
            let new = new.filter(|_| !is_same).map(|line| (b'+', line));
            for (mark, line) in old.chain(new) {
                hunks.push(mark);
                hunks.extend(*line);
                if !line.ends_with(b"\n") {
                    hunks.extend(b"\n\\ No newline at end of file\n");
                }
            }
        }
    }
    hunks
}

/// Una carpeta que se borra al soltarla.
pub(crate) struct Folder(PathBuf);

impl Folder {
    /// `label` tiene que ser distinto en cada test.
    pub(crate) fn new(label: &str) -> Self {
        let name = format!("tg-review-{}-{label}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
