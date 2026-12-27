//! Comprobación de la configuración de clippy del workspace.
//!
//! Clippy lee sus opciones de un archivo `clippy.toml` o `.clippy.toml`. Lo
//! busca en la carpeta del crate que revisa y, si no lo encuentra, en las
//! superiores, y usa el primero que encuentra; en una misma carpeta gana
//! `.clippy.toml`. Algunas opciones rebajan los lints del workspace sin
//! ningún atributo en el código: con `allow-unwrap-types`, una sola línea
//! permite `unwrap` y `expect` sobre los tipos que nombra.
//!
//! Por eso, como en `cargo_config.rs`, hay una lista de permitidos:
//!
//! - El `clippy.toml` de la raíz del workspace solo puede tener las líneas
//!   de `ALLOWED` y las listas de `LISTS`, que solo añaden avisos, además de
//!   comentarios y líneas en blanco. Ni una marca BOM al principio.
//!   Ampliar `ALLOWED` o `LISTS` cambia la regla: se pregunta antes.
//! - No puede haber `.clippy.toml` en la raíz.
//! - No puede haber `clippy.toml` ni `.clippy.toml` en la carpeta de ningún
//!   miembro ni en las carpetas que hay entre ella y la raíz (`crates/`,
//!   `crates/core/`...): clippy los usaría en lugar del de la raíz.
//!
//! Basta con que el archivo exista, aunque sea una carpeta o un enlace roto:
//! ante la duda, se rechaza.
//!
//! Que falte el `clippy.toml` raíz no es un problema para esta comprobación:
//! sin él no se permite nada. En este repositorio lo exige un test de
//! `lints.rs` (`clippy_toml_permite_unwrap_y_expect_solo_en_los_tests`), y
//! los workspaces temporales de los tests no lo tienen.
//!
//! Lo que esto no ve:
//!
//! - La variable de entorno que cambia la carpeta desde la que clippy empieza
//!   a buscar (la tercera de `CLIPPY_VARIABLES`, en `lints.rs`; no se nombra
//!   aquí porque la comprobación de lints también lee este archivo). Puesta
//!   en el entorno de quien ejecuta cargo, queda fuera de alcance, como
//!   `RUSTFLAGS`. Escrita en un `.rs`, como en un script de build que se la
//!   pase a su crate con la instrucción `rustc-env` de cargo, la rechaza la
//!   comprobación de lints.
//! - Un `clippy.toml` en una carpeta superior a la raíz, que clippy usaría
//!   si la raíz no tuviera el suyo. Pasa lo mismo con la configuración de
//!   cargo de fuera del repositorio.
//!
//! Se ejecuta dentro de la comprobación de lints, que ya tiene la lista de
//! miembros de `cargo metadata`.

use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::metadata::Metadata;

/// Los dos nombres que clippy busca en cada carpeta, en su orden.
const FILE_NAMES: [&str; 2] = [".clippy.toml", "clippy.toml"];

/// Las únicas opciones admitidas en el `clippy.toml` raíz, con su valor.
const ALLOWED: [(&str, &str); 2] = [
    ("allow-unwrap-in-tests", "true"),
    ("allow-expect-in-tests", "true"),
];

/// Las listas admitidas en el `clippy.toml` raíz. Solo añaden avisos: cada
/// elemento prohíbe una macro, un método o un tipo. Sirven, por ejemplo, para
/// que ningún crate salvo su dueño use una dependencia.
const LISTS: [&str; 3] = [
    "disallowed-macros",
    "disallowed-methods",
    "disallowed-types",
];

/// Los problemas de la configuración de clippy del workspace de `metadata`,
/// primero los de la raíz y después los de las carpetas de los miembros, en
/// orden alfabético. `Err` si no se pudo leer algo.
pub fn problems(metadata: &Metadata) -> Result<Vec<String>, String> {
    let root = &metadata.workspace_root;
    let mut problems = Vec::new();

    if exists(&root.join(".clippy.toml"))? {
        problems.push(
            "existe `.clippy.toml` en la raíz del workspace: clippy lo prefiere al `clippy.toml` \
             de la misma carpeta y no lee el otro. Bórralo: la configuración de clippy va solo \
             en `clippy.toml`"
                .to_owned(),
        );
    }
    let config = root.join("clippy.toml");
    match fs::read(&config) {
        // Los bytes que no sean UTF-8 se sustituyen: la línea que los tenga
        // deja de ser una de las admitidas y se rechaza.
        Ok(bytes) => problems.extend(root_config_problems(&String::from_utf8_lossy(&bytes))),
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(format!("no se pudo leer {}: {error}", config.display())),
    }

    for folder in member_folders(metadata)? {
        for name in FILE_NAMES {
            let file = folder.join(name);
            if exists(&file)? {
                problems.push(format!(
                    "existe `{}`: clippy usa el primer `clippy.toml` o `.clippy.toml` que \
                     encuentra desde la carpeta del crate hacia arriba, así que este sustituye al \
                     de la raíz en los crates que tiene debajo, con las opciones que traiga. \
                     Bórralo: la configuración de clippy va solo en el `clippy.toml` raíz",
                    metadata.relative(&file)
                ));
            }
        }
    }
    Ok(problems)
}

/// Los problemas del texto del `clippy.toml` raíz, en el orden del archivo.
///
/// No es un lector de TOML. Cada línea, sin comentarios y sin espacios a los
/// lados, tiene que estar vacía, ser una de `ALLOWED` o abrir una de `LISTS`
/// (`clave = [`). Como no se admite ninguna otra línea, tampoco puede colarse
/// una cadena de varias líneas que haga parecer otra cosa a las siguientes.
///
/// Una lista se lee pieza a pieza hasta el `]` que la cierra (ver
/// `list_end`), y detrás, en esa línea, solo puede haber un comentario. Si
/// algo de dentro no se sabe leer, no se sabe dónde acaba la lista, así que se
/// rechaza y el resto del archivo no se revisa.
fn root_config_problems(text: &str) -> Vec<String> {
    let mut problems = Vec::new();
    // Clippy acepta la marca BOM, pero no se ve y haría que la primera línea
    // pareciera admitida y se rechazara. Se avisa una vez, como en
    // `cargo_config.rs`, y el resto se revisa sin ella.
    let text = match text.strip_prefix('\u{FEFF}') {
        Some(rest) => {
            problems.push(
                "`clippy.toml` empieza con una marca BOM (U+FEFF), un carácter invisible que \
                 esta comprobación no admite. Guárdalo como UTF-8 sin BOM"
                    .to_owned(),
            );
            rest
        }
        None => text,
    };

    // `start` es la posición en `text` de la línea que se revisa.
    let mut start = 0;
    while start < text.len() {
        let rest = &text[start..];
        let line_length = rest.find('\n').map_or(rest.len(), |end| end + 1);
        let next = start + line_length;
        let number = line_at(text, start);
        let raw = &rest[..line_length];
        // Sin el salto de línea, `\n` o `\r\n`, como con `str::lines`.
        let raw = match raw.strip_suffix('\n') {
            Some(line) => line.strip_suffix('\r').unwrap_or(line),
            None => raw,
        };

        if let Some((key, list)) = list_opening(raw) {
            let list_start = start + list;
            match list_end(&text[list_start..]) {
                Ok(length) => {
                    // Detrás del `]`, en su línea, solo un comentario.
                    let after = list_start + length;
                    let tail = &text[after..];
                    let tail_length = tail.find('\n').map_or(tail.len(), |end| end + 1);
                    let content = tail[..tail_length].trim_end_matches(['\n', '\r']);
                    let content = content.trim_start_matches([' ', '\t']);
                    if !(content.is_empty() || content.starts_with('#')) {
                        problems.push(format!(
                            "`clippy.toml`, línea {}: detrás del `]` que cierra la lista \
                             `{key}` solo se admite un comentario, y hay `{}`",
                            line_at(text, after),
                            crate::cargo_config::visible(content)
                        ));
                    }
                    start = after + tail_length;
                }
                Err((position, reason)) => {
                    // Si no se cierra, el fallo está al final del archivo: se
                    // señala la línea que la abre.
                    let line = if list_start + position >= text.len() {
                        number
                    } else {
                        line_at(text, list_start + position)
                    };
                    problems.push(format!(
                        "`clippy.toml`, línea {line}: la lista `{key}` de la línea {number} \
                         {reason}. Esta comprobación solo admite en ella cadenas de una línea y \
                         tablas en línea como `{{ path = \"...\", reason = \"...\" }}`, \
                         separadas por comas, con comentarios fuera de las tablas. Como no se \
                         sabe dónde acaba, el resto del archivo no se revisa"
                    ));
                    return problems;
                }
            }
            continue;
        }

        // Corta en el primer `#` sin mirar si está dentro de una cadena.
        // Ninguna línea admitida lleva `#`, así que cortar de más solo puede
        // convertir una línea en otra que no se admite.
        let line = raw.split('#').next().unwrap_or_default();
        let line = line.trim_matches([' ', '\t']);
        if !(line.is_empty() || ALLOWED.iter().any(|allowed| is_option(line, *allowed))) {
            problems.push(not_allowed(number, line));
        }
        start = next;
    }
    problems
}

/// El problema de una línea que no se admite.
fn not_allowed(number: usize, line: &str) -> String {
    let allowed: Vec<String> = ALLOWED
        .iter()
        .map(|(key, value)| format!("`{key} = {value}`"))
        .collect();
    let lists: Vec<String> = LISTS.iter().map(|key| format!("`{key} = [...]`")).collect();
    let lists = match lists.split_last() {
        Some((last, others)) if !others.is_empty() => format!("{} y {last}", others.join(", ")),
        _ => lists.concat(),
    };
    format!(
        "`clippy.toml`, línea {number}: `{}` no está admitido. El `clippy.toml` raíz solo \
         admite {}, y las listas {}, que solo añaden avisos, además de comentarios y líneas en \
         blanco: otras opciones, como `allow-unwrap-types`, dejan pasar `unwrap` y `expect` \
         fuera de los tests sin ningún atributo en el código. Si hace falta otra opción, \
         pregunta antes de añadirla: ampliar la lista de permitidos de \
         xtask/src/clippy_config.rs cambia la regla",
        crate::cargo_config::visible(line),
        allowed.join(" y "),
        lists
    )
}

/// La línea (la primera es la 1) en la que está la posición `position`.
fn line_at(text: &str, position: usize) -> usize {
    text[..position].matches('\n').count() + 1
}

/// Si la línea abre una de `LISTS`, escrita como `clave = [`, con los
/// espacios que sean, la clave y la posición en la línea de lo que sigue al
/// `[`. Otras formas que TOML entiende igual (la clave entre comillas, una
/// tabla `[[clave]]`) no se admiten.
fn list_opening(line: &str) -> Option<(&'static str, usize)> {
    let content = line.trim_start_matches([' ', '\t']);
    let (key, after_key) = LISTS
        .iter()
        .find_map(|key| Some((*key, content.strip_prefix(key)?)))?;
    let value = after_key
        .trim_start_matches([' ', '\t'])
        .strip_prefix('=')?;
    let list = value.trim_start_matches([' ', '\t']).strip_prefix('[')?;
    Some((key, line.len() - list.len()))
}

/// Recorre una de `LISTS` desde justo detrás de su `[` y devuelve la
/// longitud hasta el `]` que la cierra, incluido.
///
/// Solo admite lo que hace falta para sus elementos: espacios y saltos de
/// línea, comas, comentarios, cadenas de una línea (ver `string_length`) y
/// tablas en línea en una sola línea, sin comentarios, con claves sin
/// comillas, `=`, cadenas y valores sin comillas como `true`. Con eso, el `]`
/// que encuentra es el mismo que encuentra TOML. Lo demás, como otra lista
/// dentro, una cadena de varias líneas o un carácter que TOML no lee como
/// espacio, da `Err` con su posición y el motivo.
fn list_end(list: &str) -> Result<usize, (usize, String)> {
    let mut position = 0;
    let mut in_table = false;
    while let Some(character) = list[position..].chars().next() {
        let rest = &list[position..];
        match character {
            ' ' | '\t' | ',' => position += 1,
            '\n' | '\r' if in_table => {
                return Err((
                    position,
                    "parte una tabla en línea en varias líneas".to_owned(),
                ));
            }
            '\n' => position += 1,
            // TOML solo admite un retorno de carro delante de un salto de línea.
            '\r' if rest.starts_with("\r\n") => position += 1,
            '#' if in_table => {
                return Err((
                    position,
                    "tiene un comentario dentro de una tabla en línea".to_owned(),
                ));
            }
            '#' => position += rest.find('\n').unwrap_or(rest.len()),
            '"' | '\'' => match string_length(rest) {
                Some(length) => position += length,
                None => {
                    return Err((
                        position,
                        "tiene una cadena que no se cierra en su línea o de varias líneas \
                         (comillas triples)"
                            .to_owned(),
                    ));
                }
            },
            '{' if !in_table => {
                in_table = true;
                position += 1;
            }
            '}' if in_table => {
                in_table = false;
                position += 1;
            }
            '=' if in_table => position += 1,
            ']' if !in_table => return Ok(position + 1),
            _ if in_table && is_bare_key_character(character) => {
                position += rest
                    .find(|next| !is_bare_key_character(next))
                    .unwrap_or(rest.len());
            }
            _ => {
                return Err((
                    position,
                    format!(
                        "tiene `{}` donde no se admite",
                        crate::cargo_config::visible(&character.to_string())
                    ),
                ));
            }
        }
    }
    Err((list.len(), "no se cierra".to_owned()))
}

/// Si `text` empieza por una cadena de TOML de una línea, con comillas
/// dobles (con escapes) o simples (sin ellos), su longitud con las comillas.
/// `None` si no se cierra en su línea o si es de varias líneas.
fn string_length(text: &str) -> Option<usize> {
    let quote = text.chars().next()?;
    let triple = if quote == '"' { "\"\"\"" } else { "'''" };
    if text.starts_with(triple) {
        return None;
    }
    let mut escaped = false;
    for (position, character) in text.char_indices().skip(1) {
        if matches!(character, '\n' | '\r') {
            return None;
        }
        if escaped {
            escaped = false;
        } else if character == '\\' && quote == '"' {
            escaped = true;
        } else if character == quote {
            return Some(position + 1);
        }
    }
    None
}

/// Los caracteres de una clave sin comillas de TOML.
fn is_bare_key_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '-' | '_')
}

/// `true` si la línea es la opción `option`, con los espacios que sean
/// alrededor del `=`.
fn is_option(line: &str, (key, value): (&str, &str)) -> bool {
    line.split_once('=')
        .is_some_and(|(found_key, found_value)| {
            found_key.trim_matches([' ', '\t']) == key
                && found_value.trim_matches([' ', '\t']) == value
        })
}

/// `true` si existe algo en `path`, aunque sea una carpeta o un enlace roto.
fn exists(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(format!(
            "no se pudo comprobar si existe {}: {error}",
            path.display()
        )),
    }
}

/// Las carpetas en las que clippy busca su configuración para algún miembro
/// antes de llegar a la raíz: la del miembro y las que hay entre ella y la
/// raíz, sin repetir y en orden alfabético.
fn member_folders(metadata: &Metadata) -> Result<Vec<PathBuf>, String> {
    let root = &metadata.workspace_root;
    let mut folders = BTreeSet::new();
    for package in metadata.members()? {
        let folder = package
            .manifest_path
            .parent()
            .ok_or_else(|| format!("{} no está en una carpeta", package.manifest_path.display()))?;
        // De un miembro fuera de la raíz no se mira nada: la comprobación de
        // capas ya lo rechaza.
        folders.extend(
            folder
                .ancestors()
                .take_while(|current| *current != root.as_path() && current.starts_with(root))
                .map(Path::to_path_buf),
        );
    }
    Ok(folders.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata;
    use crate::testing::{TempWorkspace, cargo};

    /// El `clippy.toml` del repositorio tal como está hoy.
    const TODAY: &str = "# En los tests sí se permiten `unwrap` y `expect`: un fallo ahí es justo lo que queremos ver.\nallow-unwrap-in-tests = true\nallow-expect-in-tests = true\n";

    // ---------------------------------------------------------------
    // El texto del `clippy.toml` raíz.
    // ---------------------------------------------------------------

    #[test]
    fn acepta_el_clippy_toml_de_hoy_y_el_del_repositorio() {
        assert_eq!(root_config_problems(TODAY), Vec::<String>::new());
        let repository = fs::read_to_string(crate::workspace_root().join("clippy.toml")).unwrap();
        assert_eq!(root_config_problems(&repository), Vec::<String>::new());
    }

    #[test]
    fn acepta_comentarios_espacios_y_finales_de_linea_de_windows() {
        for text in [
            "\n# Solo en los tests.\n\nallow-unwrap-in-tests=true   # sí\n\tallow-expect-in-tests\t=\ttrue\n",
            "allow-unwrap-in-tests = true\r\nallow-expect-in-tests = true\r\n",
            // Una sola de las dos, o ninguna: no permiten nada más.
            "allow-expect-in-tests = true",
            "",
        ] {
            assert_eq!(root_config_problems(text), Vec::<String>::new(), "{text}");
        }
    }

    #[test]
    fn rechaza_cualquier_otra_opcion_y_dice_en_que_linea_esta() {
        // Con esta línea, clippy permite `unwrap` y `expect` sobre esos
        // tipos fuera de los tests, sin ningún atributo en el código.
        let problems = root_config_problems(&format!(
            "{TODAY}allow-unwrap-types = [\"core::option::Option\"]\n"
        ));
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("línea 4"), "{problems:?}");
        assert!(problems[0].contains("`allow-unwrap-types"), "{problems:?}");
        assert!(
            problems[0].contains("xtask/src/clippy_config.rs"),
            "{problems:?}"
        );

        for extra in [
            "allow-unwrap-in-tests = false\n",
            "msrv = \"1.100\"\n",
            "\"allow-unwrap-in-tests\" = true\n",
            "[clippy]\n",
            "allow-unwrap-in-tests = true, allow-unwrap-types = []\n",
        ] {
            let problems = root_config_problems(&format!("{TODAY}{extra}"));
            assert_eq!(problems.len(), 1, "{extra}\n{problems:?}");
        }
    }

    #[test]
    fn el_mensaje_nombra_las_listas_admitidas_y_pide_preguntar_antes_de_ampliarlas() {
        let problems = root_config_problems(&format!(
            "{TODAY}allow-unwrap-types = [\"core::option::Option\"]\n"
        ));

        assert_eq!(problems.len(), 1, "{problems:?}");
        for list in LISTS {
            assert!(
                problems[0].contains(&format!("`{list} = [...]`")),
                "{list}: {problems:?}"
            );
        }
        assert!(problems[0].contains("pregunta"), "{problems:?}");
    }

    // ---------------------------------------------------------------
    // Las listas que solo añaden avisos: `disallowed-methods`,
    // `disallowed-types` y `disallowed-macros`.
    // ---------------------------------------------------------------

    /// Una lista como la que haría cumplir la regla de AGENTS.md sobre los
    /// procesos hijos: el caso de la revisión.
    const DISALLOWED: &str = "disallowed-methods = [\n    { path = \"std::process::Command::new\", reason = \"usa tg_pty, dueño de los procesos hijos\" },\n]\n";

    /// Con la forma del `clippy.toml` de Sikemux: finales de línea de Windows,
    /// `disallowed-types` y `disallowed-methods` con tablas en línea, una
    /// razón con barras invertidas escapadas y otra con comillas invertidas,
    /// y después las dos opciones de siempre.
    const SIKEMUX: &str = "disallowed-types = [\r\n    { path = \"portable_pty::NativePtySystem\", reason = \"usa tg_pty::abrir, que arranca el shell con el comando del núcleo\" },\r\n]\r\ndisallowed-methods = [\r\n    { path = \"portable_pty::native_pty_system\", reason = \"usa tg_pty::abrir\" },\r\n    { path = \"std::process::Command::new\", reason = \"usa tg_pty::comando, para que el hijo herede el PATH del usuario\" },\r\n    { path = \"std::fs::canonicalize\", reason = \"usa tg_fs::ruta_real, que quita el prefijo \\\\\\\\?\\\\ de Windows\" },\r\n    { path = \"gpui::StatefulInteractiveElement::on_click\", reason = \"usa `clicks`, que muestra la mano\" },\r\n]\r\nallow-unwrap-in-tests = true\r\nallow-expect-in-tests = true\r\n";

    #[test]
    fn acepta_las_listas_que_solo_anaden_avisos() {
        for text in [
            [TODAY, DISALLOWED].concat(),
            [DISALLOWED, TODAY].concat(),
            SIKEMUX.to_owned(),
            [
                TODAY,
                "disallowed-types = []\ndisallowed-macros = [\"std::dbg\", 'std::todo']\n",
            ]
            .concat(),
            // Elementos comentados, comentarios dentro y detrás, y la última
            // coma.
            [
                TODAY,
                "disallowed-types = [\n    # { path = \"std::collections::HashMap\", replacement = \"collections::HashMap\" },\n]\n",
            ]
            .concat(),
            [
                TODAY,
                "disallowed-methods = [ # con ] y \" en el comentario\n    \"std::process::exit\", # otro\n    { path = \"std::env::set_var\", reason = \"no es seguro con hilos\", replacement = \"nada\", allow-invalid = true }\n]   # fin\n",
            ]
            .concat(),
            // Un `]`, un `#` o unas comillas dentro de una cadena no cierran
            // nada.
            [
                TODAY,
                "disallowed-methods = [\n    { path = \"a::b\", reason = \"usa [x] # y \\\"z\\\", o 'w'\" },\n    { path = 'c::d', reason = 'con \" y ] dentro' },\n]\n",
            ]
            .concat(),
            // Tabuladores.
            [TODAY, DISALLOWED].concat().replace("    ", "\t"),
        ] {
            assert_eq!(root_config_problems(&text), Vec::<String>::new(), "{text}");
        }
    }

    #[test]
    fn el_clippy_toml_de_sikemux_solo_tropieza_con_sus_otras_dos_opciones() {
        let text = format!(
            "{SIKEMUX}allow-panic-in-tests = true\r\nallow-indexing-slicing-in-tests = true\r\n"
        );

        let problems = root_config_problems(&text);

        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[0].contains("línea 12"), "{problems:?}");
        assert!(problems[1].contains("línea 13"), "{problems:?}");
    }

    #[test]
    fn rechaza_otra_clave_dentro_o_detras_de_una_lista() {
        for (extra, line) in [
            // Detrás del `]` que la cierra, en la misma línea.
            (
                "disallowed-methods = [\"a\"] allow-unwrap-types = [\"core::option::Option\"]\n",
                4,
            ),
            ("disallowed-methods = [\"a\"], allow-unwrap-types = []\n", 4),
            (
                "disallowed-methods = [\n    \"a\",\n] allow-unwrap-types = []\n",
                6,
            ),
            // Dentro de la lista, sin cerrarla.
            (
                "disallowed-methods = [\n    \"a\",\nallow-unwrap-types = [\"core::option::Option\"]\n]\n",
                6,
            ),
            // Un comentario esconde el `]`: la línea siguiente sigue dentro.
            (
                "disallowed-methods = [\"a\" # ]\nallow-unwrap-types = [\"core::option::Option\"]\n",
                5,
            ),
            // Una cadena literal no tiene escapes: `'a\'` se cierra en su
            // segundo apóstrofo, la lista también, y la línea siguiente queda
            // fuera.
            (
                "disallowed-methods = ['a\\']\nallow-unwrap-types = [\"core::option::Option\"]\n",
                5,
            ),
            // Una cadena de varias líneas puede esconder cualquier cosa.
            (
                "disallowed-methods = [\"\"\"\n]\nallow-unwrap-types = [\"x\"]\n\"\"\"]\n",
                4,
            ),
            ("disallowed-methods = ['''\n]\n''']\n", 4),
            // Una cadena que no se cierra en su línea.
            ("disallowed-methods = [\"a\n\"]\n", 4),
            // Una lista dentro de una tabla o dentro de la lista.
            (
                "disallowed-methods = [ { path = \"a\", allow-unwrap-types = [\"x\"] } ]\n",
                4,
            ),
            ("disallowed-methods = [ [\"a\"] ]\n", 4),
            // Una tabla en línea partida en varias líneas.
            (
                "disallowed-methods = [\n    { path = \"a\",\n      reason = \"b\" },\n]\n",
                5,
            ),
            // Un espacio que TOML no admite.
            ("disallowed-methods = [\u{a0}\"a\"]\n", 4),
        ] {
            let problems = root_config_problems(&format!("{TODAY}{extra}"));
            assert_eq!(problems.len(), 1, "{extra}\n{problems:?}");
            assert!(
                problems[0].contains(&format!("línea {line}")),
                "{extra}\n{problems:?}"
            );
        }
    }

    #[test]
    fn rechaza_una_lista_que_no_se_cierra() {
        let problems =
            root_config_problems(&format!("{TODAY}disallowed-methods = [\n    \"a\",\n"));

        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("no se cierra"), "{problems:?}");
    }

    #[test]
    fn rechaza_las_listas_escritas_de_otra_forma_y_las_demas_listas() {
        for extra in [
            "\"disallowed-methods\" = [\"a\"]\n",
            "[[disallowed-methods]]\npath = \"a\"\n",
            "disallowed-methods.path = \"a\"\n",
            "disallowed-methods = \"a\"\n",
            "disallowed-names = [\"foo\"]\n",
            "allow-unwrap-types = [\n    \"core::option::Option\",\n]\n",
        ] {
            let problems = root_config_problems(&format!("{TODAY}{extra}"));
            assert!(!problems.is_empty(), "{extra}");
        }
    }

    // ---------------------------------------------------------------
    // Lo que no se ve: la marca BOM y los caracteres invisibles.
    // ---------------------------------------------------------------

    #[test]
    fn un_bom_al_principio_da_un_solo_problema_que_lo_nombra() {
        // Clippy lo acepta, y lo escriben `Out-File` y `Set-Content -Encoding
        // UTF8` de Windows PowerShell 5.1.
        let problems = root_config_problems(&format!("\u{FEFF}{TODAY}"));
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("BOM"), "{problems:?}");
        assert!(problems[0].contains("U+FEFF"), "{problems:?}");
        assert!(problems[0].contains("sin BOM"), "{problems:?}");

        // El resto del archivo se revisa igual.
        let problems = root_config_problems(&format!(
            "\u{FEFF}{TODAY}allow-unwrap-types = [\"core::option::Option\"]\n"
        ));
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[0].contains("BOM"), "{problems:?}");
        assert!(problems[1].contains("línea 4"), "{problems:?}");
    }

    #[test]
    fn muestra_tal_cual_las_letras_que_no_son_ascii() {
        let problems = root_config_problems(&format!("{TODAY}nota = \"dueño\"\n"));

        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("`nota = \"dueño\"`"), "{problems:?}");
    }

    // ---------------------------------------------------------------
    // Los archivos de configuración de clippy, con `cargo metadata` de
    // verdad sobre un workspace temporal.
    // ---------------------------------------------------------------

    const ROOT: &str = "[workspace]\nresolver = \"3\"\nmembers = [\"crates/core/*\", \"xtask\"]\n";

    /// Workspace con dos miembros, `tg-a` y `xtask`, y el `clippy.toml` raíz
    /// de hoy.
    fn workspace(label: &str) -> TempWorkspace {
        let workspace = TempWorkspace::new(&format!("clippy-{label}"), ROOT);
        workspace.krate("crates/core/tg-a", "tg-a", "");
        workspace.krate("xtask", "xtask", "");
        workspace.write("clippy.toml", TODAY);
        workspace
    }

    fn found(workspace: &TempWorkspace) -> Vec<String> {
        problems(&metadata::load(&cargo(), &workspace.manifest()).unwrap()).unwrap()
    }

    #[test]
    fn cargo_real_un_workspace_con_el_clippy_toml_de_hoy_pasa() {
        let workspace = workspace("base");

        assert_eq!(found(&workspace), Vec::<String>::new());
    }

    #[test]
    fn cargo_real_las_listas_que_solo_anaden_avisos_pasan() {
        let workspace = workspace("listas");
        workspace.write("clippy.toml", &[TODAY, DISALLOWED].concat());

        assert_eq!(found(&workspace), Vec::<String>::new());
    }

    #[test]
    fn cargo_real_sin_clippy_toml_raiz_no_hay_problema() {
        // Así son los workspaces temporales de los demás tests.
        let workspace = workspace("sin-raiz");
        fs::remove_file(workspace.root().join("clippy.toml")).unwrap();

        assert_eq!(found(&workspace), Vec::<String>::new());
    }

    #[test]
    fn cargo_real_un_clippy_toml_propio_de_un_crate_hace_fallar_la_comprobacion() {
        for name in FILE_NAMES {
            let workspace = workspace(&format!("crate{name}"));
            // Clippy usaría este y no el de la raíz: con él, `unwrap` y
            // `expect` pasan fuera de los tests.
            workspace.write(
                &format!("crates/core/tg-a/{name}"),
                &format!(
                    "{TODAY}allow-unwrap-types = [\"core::option::Option\", \"core::result::Result\"]\n"
                ),
            );

            let problems = found(&workspace);

            assert_eq!(problems.len(), 1, "{name}: {problems:?}");
            assert!(
                problems[0].contains(&format!("`crates/core/tg-a/{name}`")),
                "{problems:?}"
            );
        }
    }

    #[test]
    fn cargo_real_un_clippy_toml_en_las_carpetas_intermedias_o_en_xtask_tambien_falla() {
        let workspace = workspace("intermedias");
        workspace.write("crates/clippy.toml", TODAY);
        workspace.write("crates/core/.clippy.toml", TODAY);
        workspace.write("xtask/clippy.toml", TODAY);
        // Clippy no lo busca dentro de `src/`, ni fuera del camino de los
        // miembros.
        workspace.write("crates/core/tg-a/src/clippy.toml", TODAY);
        workspace.write("docs/clippy.toml", TODAY);

        let problems = found(&workspace);

        assert_eq!(problems.len(), 3, "{problems:?}");
        for file in [
            "`crates/clippy.toml`",
            "`crates/core/.clippy.toml`",
            "`xtask/clippy.toml`",
        ] {
            assert!(
                problems.iter().any(|problem| problem.contains(file)),
                "{file}: {problems:?}"
            );
        }
    }

    #[test]
    fn cargo_real_un_clippy_toml_que_es_una_carpeta_tambien_falla() {
        let workspace = workspace("carpeta");
        fs::create_dir_all(workspace.root().join("crates/core/tg-a/clippy.toml")).unwrap();

        let problems = found(&workspace);

        assert_eq!(problems.len(), 1, "{problems:?}");
    }

    #[test]
    fn cargo_real_un_clippy_toml_con_punto_en_la_raiz_hace_fallar_la_comprobacion() {
        let workspace = workspace("raiz-punto");
        // Clippy lo prefiere al `clippy.toml` de la misma carpeta.
        workspace.write(".clippy.toml", TODAY);

        let problems = found(&workspace);

        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("`.clippy.toml`"), "{problems:?}");
    }

    #[test]
    fn cargo_real_una_opcion_de_mas_en_el_clippy_toml_raiz_hace_fallar_la_comprobacion() {
        let workspace = workspace("raiz-opcion");
        workspace.write(
            "clippy.toml",
            &format!("{TODAY}allow-unwrap-types = [\"core::option::Option\"]\n"),
        );

        let problems = found(&workspace);

        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("`clippy.toml`"), "{problems:?}");
        assert!(problems[0].contains("línea 4"), "{problems:?}");
    }
}
