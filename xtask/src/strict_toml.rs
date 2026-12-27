//! Lectura estricta de un archivo de configuración en TOML del que solo se
//! admite una forma de escribirlo.
//!
//! La usan `deny_config.rs` y `nextest_config.rs`. Como en `cargo_config.rs`
//! y en `clippy_config.rs`, no es un lector de TOML: el archivo se lee línea a
//! línea y cada una, sin comentarios y sin espacios a los lados, tiene que
//! estar vacía o ser una de las que declara quien llama:
//!
//! - la cabecera de una tabla (`Table::header`), escrita tal cual;
//! - una línea `clave = valor` de esa tabla (`Table::lines`), con la clave y
//!   el valor exactos y los espacios que sean alrededor del `=`;
//! - la lista de esa tabla (`Table::list`): una línea `clave = [`, un elemento
//!   por línea, escrito como `"elemento",`, y una línea `]` que la cierra.
//!
//! Una línea con un carácter de control que no sea el tabulador se rechaza
//! entera, aunque el carácter esté en un comentario.
//!
//! Todo lo declarado es obligatorio y va una sola vez: las tablas, las líneas
//! y la lista. De la lista se admite cualquier parte de sus elementos, sin
//! repetir. El orden de las tablas, y el de las líneas dentro de cada una, da
//! igual.
//!
//! Que todo sea obligatorio es lo que distingue esta lectura de la de
//! `clippy_config.rs`: en `deny.toml`, quitar una línea afloja tanto como
//! añadir otra, porque lo que no se escribe vale lo que la herramienta trae
//! por defecto.
//!
//! Como no se admite ninguna otra línea, tampoco puede colarse una cadena de
//! varias líneas que haga parecer otra cosa a las siguientes, y un archivo
//! que pasa se lee igual aquí que con un lector de TOML de verdad. Otras
//! formas que TOML entiende igual (`tabla.clave = valor`, una tabla en línea,
//! claves entre comillas, comillas simples, una lista en una sola línea) se
//! rechazan.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use crate::cargo_config::visible;

/// Una tabla del archivo, con todo lo que se admite dentro.
pub struct Table {
    /// La cabecera, con sus corchetes: `[advisories]`.
    pub header: &'static str,
    /// Las líneas `clave = valor` de la tabla, con el valor tal como se
    /// escribe (las cadenas, con sus comillas). Todas son obligatorias.
    pub lines: &'static [(&'static str, &'static str)],
    /// La lista de la tabla, si tiene una.
    pub list: Option<List>,
}

/// Una lista de cadenas de una tabla. Es obligatoria; sus elementos, no.
pub struct List {
    pub key: &'static str,
    /// Los elementos admitidos, sin comillas.
    pub items: &'static [&'static str],
}

/// Los problemas del archivo `file` de la carpeta `root`: que falte, o los de
/// su texto. `Err` si no se pudo leer.
pub fn file_problems(root: &Path, file: &str, tables: &[Table]) -> Result<Vec<String>, String> {
    let path = root.join(file);
    match fs::read(&path) {
        // Los bytes que no sean UTF-8 se sustituyen: la línea que los tenga
        // deja de ser una de las admitidas y se rechaza.
        Ok(bytes) => Ok(problems(file, tables, &String::from_utf8_lossy(&bytes))),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(vec![format!("falta `{file}`")]),
        Err(error) => Err(format!("no se pudo leer {}: {error}", path.display())),
    }
}

/// `true` si existe algo en `path`, aunque sea una carpeta o un enlace roto.
pub fn exists(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(format!(
            "no se pudo comprobar si existe {}: {error}",
            path.display()
        )),
    }
}

/// Los problemas del texto del archivo `file`, en el orden del archivo, y al
/// final lo que falta. `file` es el nombre con el que lo dicen los mensajes.
pub fn problems(file: &str, tables: &[Table], text: &str) -> Vec<String> {
    let mut problems = Vec::new();
    // Las herramientas aceptan la marca BOM, pero no se ve y haría que la
    // primera línea pareciera admitida y se rechazara. Se avisa una vez,
    // como en `cargo_config.rs`, y el resto se revisa sin ella.
    let text = match text.strip_prefix('\u{FEFF}') {
        Some(rest) => {
            problems.push(format!(
                "`{file}` empieza con una marca BOM (U+FEFF), un carácter invisible que esta \
                 comprobación no admite. Guárdalo como UTF-8 sin BOM"
            ));
            rest
        }
        None => text,
    };

    let mut seen: Vec<Seen> = tables.iter().map(Seen::new).collect();
    let mut place = Place::Start;
    // La tabla de la lista abierta y la línea que la abre.
    let mut open_list: Option<(usize, usize)> = None;

    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        // TOML no admite caracteres de control, salvo el tabulador, ni
        // siquiera en un comentario. Aquí tampoco: si la herramienta tomara
        // uno por un salto de línea, lo que va detrás dejaría de ser
        // comentario.
        if line
            .chars()
            .any(|character| character.is_control() && character != '\t')
        {
            problems.push(format!(
                "`{file}`, línea {number}: `{}` lleva un carácter de control, que no se admite \
                 ni en un comentario",
                visible(line)
            ));
            continue;
        }
        // Corta en el primer `#` sin mirar si está dentro de una cadena.
        // Quien declara las líneas no puede poner un `#` en ellas (lo
        // comprueba un test de cada archivo), así que cortar de más solo
        // puede convertir una línea en otra que no se admite.
        let line = line.split('#').next().unwrap_or_default();
        let line = line.trim_matches([' ', '\t']);
        if line.is_empty() {
            continue;
        }
        let rejected = |context: &str| {
            format!(
                "`{file}`, línea {number}: `{}` no está admitido {context}",
                visible(line)
            )
        };
        let repeated = |what: &str| format!("`{file}`, línea {number}: repite {what}");

        if let Some((table, _)) = open_list {
            let Some(list) = &tables[table].list else {
                continue;
            };
            if line == "]" {
                open_list = None;
                continue;
            }
            let position = item(line).and_then(|name| list.items.iter().position(|i| *i == name));
            match position {
                Some(position) if seen[table].items[position] => problems.push(repeated(&format!(
                    "`{}` en la lista `{}`",
                    visible(line),
                    list.key
                ))),
                Some(position) => seen[table].items[position] = true,
                None => problems.push(rejected(&format!(
                    "en la lista `{}`: cada elemento va en su línea, escrito como `\"nombre\",`, \
                     y la cierra una línea con `]`",
                    list.key
                ))),
            }
            continue;
        }

        if line.starts_with('[') {
            match tables.iter().position(|table| table.header == line) {
                Some(table) => {
                    if seen[table].header {
                        problems.push(repeated(&format!("la tabla `{line}`")));
                    }
                    seen[table].header = true;
                    place = Place::Table(table);
                }
                None => {
                    problems.push(rejected("como tabla"));
                    place = Place::Rejected;
                }
            }
            continue;
        }

        let table = match place {
            Place::Table(table) => table,
            Place::Start => {
                problems.push(rejected("fuera de toda tabla"));
                continue;
            }
            Place::Rejected => {
                problems.push(rejected("porque su tabla tampoco lo está"));
                continue;
            }
        };
        let declared = &tables[table];
        let pair = line.split_once('=').map(|(key, value)| {
            (
                key.trim_matches([' ', '\t']),
                value.trim_matches([' ', '\t']),
            )
        });
        let position = pair.and_then(|pair| declared.lines.iter().position(|line| *line == pair));
        if let Some(position) = position {
            if seen[table].lines[position] {
                problems.push(repeated(&format!("la línea `{}`", visible(line))));
            }
            seen[table].lines[position] = true;
        } else if let Some(list) = declared
            .list
            .as_ref()
            .filter(|list| pair == Some((list.key, "[")))
        {
            if seen[table].list {
                problems.push(repeated(&format!("la lista `{}`", list.key)));
            }
            seen[table].list = true;
            open_list = Some((table, number));
        } else {
            problems.push(rejected(&format!("en la tabla `{}`", declared.header)));
        }
    }

    if let Some((table, number)) = open_list
        && let Some(list) = &tables[table].list
    {
        problems.push(format!(
            "`{file}`, línea {number}: la lista `{}` no se cierra: falta una línea con `]`",
            list.key
        ));
    }

    for (table, seen) in tables.iter().zip(&seen) {
        if !seen.header {
            problems.push(format!("`{file}` no tiene la tabla `{}`", table.header));
            continue;
        }
        for ((key, value), _) in table
            .lines
            .iter()
            .zip(&seen.lines)
            .filter(|(_, seen)| !**seen)
        {
            problems.push(format!(
                "`{file}` no tiene la línea `{key} = {value}` en la tabla `{}`",
                table.header
            ));
        }
        if let Some(list) = table.list.as_ref().filter(|_| !seen.list) {
            problems.push(format!(
                "`{file}` no tiene la lista `{}` en la tabla `{}`",
                list.key, table.header
            ));
        }
    }
    problems
}

/// En qué parte del archivo está la línea que se revisa.
#[derive(Clone, Copy)]
enum Place {
    /// Antes de la primera tabla.
    Start,
    /// Dentro de una tabla que no se admite.
    Rejected,
    /// Dentro de la tabla que ocupa esta posición entre las declaradas.
    Table(usize),
}

/// Lo que ya se ha visto de una tabla.
struct Seen {
    header: bool,
    lines: Vec<bool>,
    list: bool,
    items: Vec<bool>,
}

impl Seen {
    fn new(table: &Table) -> Self {
        Self {
            header: false,
            lines: vec![false; table.lines.len()],
            list: false,
            items: vec![false; table.list.as_ref().map_or(0, |list| list.items.len())],
        }
    }
}

/// El nombre de un elemento de lista escrito como `"nombre",`.
fn item(line: &str) -> Option<&str> {
    line.strip_prefix('"')?.strip_suffix("\",")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Una configuración de ejemplo con todo lo que se puede declarar.
    const TABLES: [Table; 2] = [
        Table {
            header: "[uno]",
            lines: &[("nivel", "\"deny\""), ("activo", "true")],
            list: None,
        },
        Table {
            header: "[dos.tres]",
            lines: &[("limite", "{ periodo = \"30s\", veces = 4 }")],
            list: Some(List {
                key: "permitidos",
                items: &["MIT", "Apache-2.0"],
            }),
        },
    ];

    /// El archivo que cumple `TABLES`, escrito de la forma habitual.
    const GOOD: &str = "[uno]\nnivel = \"deny\"\nactivo = true\n\n[dos.tres]\nlimite = { periodo = \"30s\", veces = 4 }\npermitidos = [\n    \"MIT\",\n    \"Apache-2.0\",\n]\n";

    fn found(text: &str) -> Vec<String> {
        problems("ejemplo.toml", &TABLES, text)
    }

    fn assert_one(text: &str, expected: &[&str]) {
        let problems = found(text);
        assert_eq!(problems.len(), 1, "{text}\n{problems:?}");
        for part in expected {
            assert!(problems[0].contains(part), "{part}\n{problems:?}");
        }
    }

    #[test]
    fn acepta_el_archivo_completo() {
        assert_eq!(found(GOOD), Vec::<String>::new());
    }

    #[test]
    fn acepta_comentarios_espacios_otro_orden_y_finales_de_linea_de_windows() {
        for text in [
            // Comentarios en línea aparte, detrás de una línea y dentro de la
            // lista; tabuladores; líneas en blanco.
            "# Ejemplo.\n\n[uno]   # tabla\n\tnivel=\"deny\"   # nivel\n  activo\t=\ttrue\n\n[dos.tres]\nlimite = { periodo = \"30s\", veces = 4 } # límite\npermitidos = [ # lista\n    # El primero.\n    \"MIT\", # permisiva\n\n    \"Apache-2.0\",\n] # fin\n",
            // Las tablas y las líneas, en otro orden.
            "[dos.tres]\npermitidos = [\n    \"Apache-2.0\",\n    \"MIT\",\n]\nlimite = { periodo = \"30s\", veces = 4 }\n[uno]\nactivo = true\nnivel = \"deny\"\n",
            // Finales de línea de Windows.
            &GOOD.replace('\n', "\r\n"),
            // Sin salto de línea al final.
            GOOD.trim_end(),
        ] {
            assert_eq!(found(text), Vec::<String>::new(), "{text}");
        }
    }

    #[test]
    fn de_la_lista_se_admite_cualquier_parte_de_sus_elementos() {
        for text in [
            GOOD.replace("    \"MIT\",\n", ""),
            GOOD.replace("    \"Apache-2.0\",\n", ""),
            GOOD.replace("    \"MIT\",\n    \"Apache-2.0\",\n", ""),
        ] {
            assert_eq!(found(&text), Vec::<String>::new(), "{text}");
        }
    }

    #[test]
    fn rechaza_una_linea_de_mas_y_dice_donde_esta() {
        // Dentro de una tabla admitida.
        assert_one(
            &GOOD.replace("activo = true\n", "activo = true\notra = 1 # comentario\n"),
            &["`ejemplo.toml`, línea 4", "`otra = 1`", "`[uno]`"],
        );
        // Antes de la primera tabla.
        assert_one(
            &format!("suelta = true\n{GOOD}"),
            &["línea 1", "`suelta = true`", "fuera de toda tabla"],
        );
        // Una clave admitida, con otro valor.
        let problems = found(&GOOD.replace("nivel = \"deny\"", "nivel = \"warn\""));
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[0].contains("línea 2"), "{problems:?}");
        assert!(problems[0].contains("`nivel = \"warn\"`"), "{problems:?}");
        assert!(
            problems[1].contains("no tiene la línea `nivel = \"deny\"`"),
            "{problems:?}"
        );
        // Una línea de otra tabla.
        let problems = found(&GOOD.replace(
            "activo = true\n",
            "activo = true\nlimite = { periodo = \"30s\", veces = 4 }\n",
        ));
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("línea 4"), "{problems:?}");
    }

    #[test]
    fn rechaza_otra_tabla_y_todo_lo_que_lleve_dentro() {
        let problems = found(&format!(
            "{GOOD}\n[cuatro]\nnivel = \"deny\"\nactivo = true\n"
        ));

        assert_eq!(problems.len(), 3, "{problems:?}");
        assert!(problems[0].contains("línea 12"), "{problems:?}");
        assert!(problems[0].contains("`[cuatro]`"), "{problems:?}");
        // Sus líneas no cuentan como las de `[uno]`, aunque se escriban igual.
        assert!(problems[1].contains("línea 13"), "{problems:?}");
        assert!(problems[2].contains("línea 14"), "{problems:?}");

        for extra in [
            "[[uno]]\n",
            "[uno.cuatro]\n",
            "[dos]\n",
            "[dos.tres.cuatro]\n",
            "[[dos.tres.permitidos]]\n",
        ] {
            let problems = found(&format!("{GOOD}{extra}"));
            assert_eq!(problems.len(), 1, "{extra}\n{problems:?}");
        }
    }

    #[test]
    fn rechaza_un_elemento_de_mas_en_la_lista() {
        assert_one(
            &GOOD.replace("    \"MIT\",\n", "    \"MIT\",\n    \"GPL-2.0-only\",\n"),
            &["línea 9", "`\"GPL-2.0-only\",`", "`permitidos`"],
        );
        for extra in [
            // Una clave dentro de la lista.
            "otra = 1\n",
            // Otra lista o una tabla en línea dentro.
            "[\"MIT\"],\n",
            "{ nombre = \"MIT\" },\n",
            // Dos elementos en una línea.
            "\"MIT\", \"ISC\",\n",
            // Comillas simples.
            "'ISC',\n",
        ] {
            let problems = found(&GOOD.replace("    \"MIT\",\n", &format!("    {extra}")));
            assert_eq!(problems.len(), 1, "{extra}\n{problems:?}");
            assert!(problems[0].contains("línea 8"), "{extra}\n{problems:?}");
        }
    }

    #[test]
    fn rechaza_lo_que_va_detras_del_cierre_de_la_lista_en_su_linea() {
        // Con esto, un lector de TOML vería otra clave detrás de la lista.
        let problems = found(&GOOD.replace(
            "\"Apache-2.0\",\n]\n",
            "\"Apache-2.0\",\n] otra = [\"ISC\"]\n",
        ));

        assert!(!problems.is_empty());
        assert!(problems[0].contains("línea 10"), "{problems:?}");
    }

    #[test]
    fn rechaza_una_lista_que_no_se_cierra() {
        let problems = found(GOOD.trim_end().trim_end_matches(']'));

        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("línea 7"), "{problems:?}");
        assert!(problems[0].contains("no se cierra"), "{problems:?}");
    }

    #[test]
    fn rechaza_lo_que_falta() {
        // Una línea.
        assert_one(
            &GOOD.replace("activo = true\n", ""),
            &["no tiene la línea `activo = true`", "`[uno]`"],
        );
        // Una línea comentada no cuenta.
        assert_one(
            &GOOD.replace("activo = true\n", "# activo = true\n"),
            &["no tiene la línea `activo = true`"],
        );
        // La lista entera.
        assert_one(
            &GOOD.replace("permitidos = [\n    \"MIT\",\n    \"Apache-2.0\",\n]\n", ""),
            &["no tiene la lista `permitidos`", "`[dos.tres]`"],
        );
        // Una tabla entera: se dice una vez, sin repetir cada línea suya.
        assert_one(
            "[uno]\nnivel = \"deny\"\nactivo = true\n",
            &["no tiene la tabla `[dos.tres]`"],
        );
        // Un archivo vacío: una vez por tabla.
        let problems = found("");
        assert_eq!(problems.len(), 2, "{problems:?}");
    }

    #[test]
    fn rechaza_lo_que_se_repite() {
        // Una línea.
        assert_one(
            &GOOD.replace("activo = true\n", "activo = true\nactivo = true\n"),
            &["línea 4", "repite", "`activo = true`"],
        );
        // Un elemento de la lista.
        assert_one(
            &GOOD.replace("    \"MIT\",\n", "    \"MIT\",\n    \"MIT\",\n"),
            &["línea 9", "repite", "`\"MIT\",`"],
        );
        // Una tabla.
        assert_one(
            &format!("{GOOD}[uno]\n"),
            &["línea 11", "repite", "`[uno]`"],
        );
        // La lista.
        assert_one(
            &format!("{GOOD}permitidos = [\n]\n"),
            &["línea 11", "repite", "`permitidos`"],
        );
    }

    #[test]
    fn rechaza_otras_grafias_validas() {
        // Son TOML válido y dicen lo mismo, pero solo se admite una forma.
        for text in [
            GOOD.replace("[uno]\nnivel = \"deny\"\n", "uno.nivel = \"deny\"\n[uno]\n"),
            GOOD.replace("[uno]", "[ uno ]"),
            GOOD.replace("[uno]", "[\"uno\"]"),
            GOOD.replace("nivel = \"deny\"", "\"nivel\" = \"deny\""),
            GOOD.replace("nivel = \"deny\"", "nivel = 'deny'"),
            GOOD.replace("nivel = \"deny\"", "nivel = \"\"\"deny\"\"\""),
            GOOD.replace("veces = 4 }", "veces = 4, }"),
            GOOD.replace(
                "{ periodo = \"30s\", veces = 4 }",
                "{periodo=\"30s\",veces=4}",
            ),
            // La lista, en una sola línea, o con el último elemento sin coma.
            GOOD.replace(
                "permitidos = [\n    \"MIT\",\n    \"Apache-2.0\",\n]",
                "permitidos = [\"MIT\", \"Apache-2.0\"]",
            ),
            GOOD.replace("\"Apache-2.0\",\n", "\"Apache-2.0\"\n"),
        ] {
            assert!(!found(&text).is_empty(), "se aceptó:\n{text}");
        }
    }

    #[test]
    fn una_cadena_de_varias_lineas_no_esconde_nada() {
        // Para un lector de TOML, lo de dentro de las comillas triples es un
        // valor y las tablas de verdad no están. Aquí se rechaza la línea que
        // la abre y la que la cierra.
        let problems = found(&format!("x = \"\"\"\n{GOOD}\"\"\"\n"));

        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[0].contains("línea 1"), "{problems:?}");
        assert!(problems[1].contains("línea 12"), "{problems:?}");
    }

    #[test]
    fn rechaza_un_caracter_de_control_aunque_este_en_un_comentario() {
        // Un retorno de carro suelto dentro de un comentario: si la
        // herramienta lo tomara por un salto de línea, lo que sigue sería una
        // línea más del archivo.
        let problems = found(&GOOD.replace("[uno]\n", "[uno] # tabla\ractivo = false\n"));
        assert!(!problems.is_empty());
        assert!(problems[0].contains("línea 1"), "{problems:?}");
        assert!(problems[0].contains("carácter de control"), "{problems:?}");
        assert!(problems[0].contains("\\r"), "{problems:?}");

        // Un salto de página y un carácter nulo, en una línea que solo es un
        // comentario: un único problema.
        for control in ['\u{c}', '\0', '\u{b}', '\u{85}', '\u{7f}'] {
            let problems = found(&format!("# nota{control}\n{GOOD}"));
            assert_eq!(problems.len(), 1, "{control:?}\n{problems:?}");
            assert!(problems[0].contains("línea 1"), "{problems:?}");
        }
        // El tabulador sí se admite, también en un comentario.
        assert_eq!(found(&format!("#\tnota\n{GOOD}")), Vec::<String>::new());
    }

    #[test]
    fn un_bom_al_principio_da_un_solo_problema_que_lo_nombra() {
        let problems = found(&format!("\u{FEFF}{GOOD}"));
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("`ejemplo.toml`"), "{problems:?}");
        assert!(problems[0].contains("BOM"), "{problems:?}");
        assert!(problems[0].contains("U+FEFF"), "{problems:?}");
        assert!(problems[0].contains("sin BOM"), "{problems:?}");

        // El resto del archivo se revisa igual.
        let problems = found(&format!("\u{FEFF}{GOOD}otra = 1\n"));
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[1].contains("línea 11"), "{problems:?}");
    }

    #[test]
    fn muestra_los_caracteres_invisibles_de_las_lineas_que_rechaza() {
        // Un espacio duro delante de la clave y un espacio de ancho cero
        // detrás: no se ven, y la línea deja de ser la admitida.
        let problems = found(&GOOD.replace("activo = true", "\u{a0}activo = true"));
        assert!(
            problems
                .iter()
                .any(|problem| problem.contains("`\\u{a0}activo = true`")),
            "{problems:?}"
        );
        let problems = found(&GOOD.replace("activo = true", "activo\u{200b} = true"));
        assert!(
            problems
                .iter()
                .any(|problem| problem.contains("`activo\\u{200b} = true`")),
            "{problems:?}"
        );
        // Un retorno de carro suelto en medio de una línea.
        let problems = found(&GOOD.replace("activo = true", "activo = true\ractivo = true"));
        assert!(
            problems.iter().any(|problem| problem.contains("\\r")),
            "{problems:?}"
        );
    }
}
