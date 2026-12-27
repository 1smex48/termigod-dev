//! Cuántas líneas de tests hay por cada una de código, en cada crate del workspace.
//! Sale en el resumen de `cargo xtask mutants`, que es quien dice si esos tests notan
//! algo: la proporción sola no lo dice.
//!
//! **Qué es una línea.** La que lleva algo que no es un comentario. Las de una cadena de
//! varias líneas cuentan.
//!
//! **Qué es de tests.** Los `.rs` de las carpetas `tests/` y `benches/` del crate; en los
//! demás, lo que hay detrás de `#[cfg(test)]`, y el archivo entero si lo que hay es un
//! `mod` de otro archivo, o si empieza con `#![cfg(test)]`. Lo demás es código, también lo
//! que solo sirve para probar, como `tg-testkit`, y los ejemplos de la documentación no
//! cuentan: son comentarios. No se ve una condición escrita de otra forma, como
//! `cfg(all(test, windows))`: cuenta como código.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::lints::{group_end, rust_files, skip_non_code};
use crate::metadata::Metadata;

/// Las líneas de un crate.
#[derive(Debug, PartialEq, Eq)]
pub struct Lines {
    pub krate: String,
    pub code: usize,
    pub tests: usize,
}

/// Las de cada miembro del workspace, por orden de nombre.
pub fn measure(metadata: &Metadata) -> Result<Vec<Lines>, String> {
    let mut all = Vec::new();
    for package in metadata.members()? {
        let folder = package.manifest_path.parent().unwrap_or(Path::new(""));
        let mut sources = Vec::new();
        for path in rust_files(folder)?.files {
            let text = fs::read_to_string(&path)
                .map_err(|error| format!("no se pudo leer {}: {error}", path.display()))?;
            sources.push((path, text));
        }
        let (code, tests) = count(folder, &sources);
        all.push(Lines {
            krate: package.name.clone(),
            code,
            tests,
        });
    }
    Ok(all)
}

/// Las líneas de código y las de tests de los archivos de un crate, que está en
/// `folder`.
fn count(folder: &Path, sources: &[(PathBuf, String)]) -> (usize, usize) {
    // Un `mod` de tests puede declarar otros, y no llevan la condición: con él va también
    // la carpeta de los suyos.
    let mut test_files = BTreeSet::new();
    let mut test_folders = vec![folder.join("tests"), folder.join("benches")];
    for (path, text) in sources {
        for name in test_items(text).1 {
            let base = module_folder(path);
            test_files.insert(base.join(format!("{name}.rs")));
            test_folders.push(base.join(name));
        }
    }
    let (mut code, mut tests) = (0, 0);
    for (path, text) in sources {
        let lines = lines_with_code(text);
        let all_tests = text.trim_start().starts_with("#![cfg(test)]")
            || test_files.contains(path)
            || test_folders.iter().any(|folder| path.starts_with(folder));
        let of_tests = if all_tests {
            lines.len()
        } else {
            let ranges = test_items(text).0;
            let is_test =
                |line: &&usize| ranges.iter().any(|(from, to)| (from..=to).contains(line));
            lines.iter().filter(is_test).count()
        };
        tests += of_tests;
        code += lines.len() - of_tests;
    }
    (code, tests)
}

/// La carpeta en la que se buscan los módulos que declara `path`.
fn module_folder(path: &Path) -> PathBuf {
    let stem = path.file_stem().and_then(|stem| stem.to_str());
    match stem {
        Some("mod" | "lib" | "main") | None => path.parent().unwrap_or(path).to_path_buf(),
        Some(_) => path.with_extension(""),
    }
}

/// Las líneas de `text` que llevan algo que no es un comentario, contando desde 1.
fn lines_with_code(text: &str) -> BTreeSet<usize> {
    let mut lines = BTreeSet::new();
    let (mut position, mut line) = (0, 1);
    while let Some(character) = text[position..].chars().next() {
        let length = match skip_non_code(text, position) {
            Some(after) => text.len() - after.len() - position,
            None => character.len_utf8(),
        };
        let piece = &text[position..position + length];
        let is_comment = piece.starts_with("//") || piece.starts_with("/*");
        for part in piece.split_inclusive('\n') {
            if !is_comment && !part.trim().is_empty() {
                lines.insert(line);
            }
            line += usize::from(part.ends_with('\n'));
        }
        position += length;
    }
    lines
}

/// Lo que hay detrás de cada `#[cfg(test)]` de `text`: de qué línea a cuál va, y los
/// nombres de los módulos que están en otro archivo.
fn test_items(text: &str) -> (Vec<(usize, usize)>, Vec<&str>) {
    const CONDITION: &str = "#[cfg(test)]";
    let line_of = |position: usize| text[..position].matches('\n').count() + 1;
    let (mut ranges, mut modules) = (Vec::new(), Vec::new());
    let mut position = 0;
    while let Some(character) = text[position..].chars().next() {
        if let Some(after) = skip_non_code(text, position) {
            position = text.len() - after.len();
            continue;
        }
        if !text[position..].starts_with(CONDITION) {
            position += character.len_utf8();
            continue;
        }
        let item = position + CONDITION.len();
        let end = item_end(text, item);
        ranges.push((line_of(position), line_of(end)));
        let mut words = text[item..end].split_whitespace();
        if let Some(module) = words.by_ref().skip_while(|word| *word != "mod").nth(1)
            && text[end..].starts_with(';')
        {
            modules.push(module);
        }
        position = end;
    }
    (ranges, modules)
}

/// Dónde acaba lo que empieza en `start`: en su `;`, en la llave que cierra la primera que
/// abre o, si es un campo o un argumento, en su coma o donde se cierra lo que lo lleva.
fn item_end(text: &str, start: usize) -> usize {
    let mut position = start;
    // Los `<` sin cerrar: la coma de unos genéricos no acaba nada. Un `>` de `->` no cierra.
    let mut generics = 0_usize;
    while let Some(character) = text[position..].chars().next() {
        if let Some(after) = skip_non_code(text, position) {
            position = text.len() - after.len();
            continue;
        }
        let before = &text[start..position];
        match character {
            ';' => return position,
            // Tampoco las de un `where`.
            ',' if generics == 0 && before.split_whitespace().all(|word| word != "where") => {
                return position;
            }
            ')' | ']' | '}' => return start + before.trim_end().len(),
            '(' | '[' | '{' => {
                let close = match character {
                    '(' => ')',
                    '[' => ']',
                    _ => '}',
                };
                let inside = position + 1;
                let Some(end) = group_end(&text[inside..], character, close, false) else {
                    return text.len();
                };
                position = inside + end;
                if character == '{' {
                    return position;
                }
            }
            '<' => generics += 1,
            '>' if !before.ends_with(['-', '=']) => generics = generics.saturating_sub(1),
            _ => {}
        }
        position += character.len_utf8();
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counted(files: &[(&str, &str)]) -> (usize, usize) {
        let folder = Path::new("uno");
        let sources: Vec<(PathBuf, String)> = files
            .iter()
            .map(|(path, text)| (folder.join(path), (*text).to_owned()))
            .collect();
        count(folder, &sources)
    }

    #[test]
    fn los_comentarios_y_las_lineas_en_blanco_no_cuentan_y_las_cadenas_si() {
        let text =
            "//! Uno.\n\n/* dos\n   tres */\nfn a() { // aquí sí\n    b(\"x\n\n  // y\n\");\n}\n";
        // `fn a`, las tres de la cadena que llevan algo, y la llave.
        assert_eq!(counted(&[("src/lib.rs", text)]), (5, 0));
        assert_eq!(counted(&[("src/lib.rs", "")]), (0, 0));
    }

    #[test]
    fn lo_de_detras_de_la_condicion_es_de_tests_hasta_donde_acaba() {
        // Las llaves de una cadena, de un carácter y de un comentario no cierran nada.
        let text = "fn a() {}\n#[cfg(test)]\nmod tests {\n    // }\n    fn b() {\n        c('}', \"}\n}\");\n    }\n}\nfn d() {}\n#[cfg(test)]\nuse x::y;\nfn e() {}\n";
        assert_eq!(counted(&[("src/lib.rs", text)]), (3, 9));
        // Escrita dentro de una cadena o de un comentario no es una condición.
        let quoted = "fn a() { b(\"#[cfg(test)] mod x {\"); }\n// #[cfg(test)]\nfn c() {}\n";
        assert_eq!(counted(&[("src/lib.rs", quoted)]), (2, 0));
    }

    /// Un campo o un argumento acaba en su coma, o donde acaba lo que lo lleva dentro. Las
    /// comas de una firma no acaban nada.
    #[test]
    fn detras_de_un_campo_de_tests_vuelve_a_haber_codigo() {
        for (text, expected) in [
            (
                "struct A {\n    #[cfg(test)]\n    b: Map<u8, u8>,\n    c: u8,\n}\nfn d() {\n}\n",
                (5, 2),
            ),
            (
                "struct A {\n    c: u8,\n    #[cfg(test)]\n    b: u8\n}\nfn d() {\n}\n",
                (5, 2),
            ),
            (
                "fn a() {\n    b(\n        1,\n        #[cfg(test)]\n        c(1, 2)\n    );\n}\n",
                (5, 2),
            ),
            (
                "#[cfg(test)]\nfn a<B, C: Fn(B) -> B>(\n    b: B,\n    c: [C; 2],\n) -> Map<B, C>\nwhere\n    B: X<C>,\n    C: Y,\n{\n    c\n}\nfn d() {}\n",
                (1, 11),
            ),
        ] {
            assert_eq!(counted(&[("src/lib.rs", text)]), expected, "{text}");
        }
    }

    #[test]
    fn un_modulo_de_tests_en_otro_archivo_cuenta_entero_con_los_suyos() {
        let files = [
            ("src/lib.rs", "mod a;\n#[cfg(test)]\nmod tests;\n"),
            ("src/tests.rs", "mod deep;\nfn t() {}\n"),
            ("src/tests/deep.rs", "fn u() {}\n"),
            ("src/a.rs", "fn a() {}\n#[cfg(test)]\nmod tests;\n"),
            ("src/a/tests.rs", "fn v() {}\n"),
            ("src/a/other.rs", "fn w() {}\n"),
            ("src/b.rs", "#![cfg(test)]\nfn x() {}\n"),
            ("tests/all.rs", "fn y() {}\n"),
        ];
        // De código: `mod a;`, `fn a` y `fn w`.
        assert_eq!(counted(&files), (3, 11));
    }

    /// Este mismo archivo, contado a mano por otro lado: lo de tests empieza en su única
    /// condición y llega hasta el final.
    #[test]
    fn el_propio_repositorio_se_cuenta_entero() {
        let manifest = crate::workspace_root().join("Cargo.toml");
        let metadata = crate::metadata::load(&crate::testing::cargo(), &manifest).unwrap();
        let all = measure(&metadata).unwrap();
        assert_eq!(all.len(), metadata.workspace_members.len());
        for lines in &all {
            assert!(lines.code > 0 && lines.tests > 0, "{lines:?}");
        }
    }
}
