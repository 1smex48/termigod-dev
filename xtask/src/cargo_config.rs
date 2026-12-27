//! Comprobación de la configuración de cargo del repositorio.
//!
//! Cargo lee su configuración de `.cargo/config.toml` y de `.cargo/config`,
//! el nombre antiguo, en la carpeta desde la que se ejecuta y en todas las
//! superiores. Esa configuración cambia lo que se compila sin tocar ningún
//! `Cargo.toml`:
//!
//! - `[source]` sustituye crates.io por una carpeta o por otro registro, y
//!   `cargo metadata` sigue diciendo que los paquetes vienen de crates.io. La
//!   comprobación de capas no lo ve (ver `CRATES_IO_SOURCE` en `layers.rs`).
//! - `[patch]` y `paths` cambian una dependencia por código local.
//! - `[env]`, y `rustflags` en `[build]` o `[target]`, cambian cómo se
//!   compila. Unos `rustflags` con `-A` pueden rebajar un lint del workspace
//!   sin que la comprobación de lints lo vea.
//!
//! Por eso la raíz del repositorio admite una sola configuración: la tabla
//! `[alias]` con el alias de `cargo xtask` y su valor exacto. Es una lista
//! de permitidos: lo que no está en ella se rechaza. Si un día hace falta
//! otra cosa (vendorizar, un enlazador por target), se pregunta antes, porque
//! ampliarla cambia la regla, y después se amplía aquí, donde el cambio queda
//! a la vista.
//!
//! El archivo se lee como texto, línea a línea, y solo se admite una forma de
//! escribirlo, con comentarios y líneas en blanco. Otras formas que cargo
//! entiende igual se rechazan con un mensaje que dice cuál se espera.
//!
//! Lo que esto no ve: la configuración de las carpetas superiores al
//! repositorio y la de `CARGO_HOME`, la de una subcarpeta (cargo solo la lee
//! cuando se ejecuta desde dentro de ella) ni las variables de entorno como
//! `RUSTFLAGS`.
//!
//! Tampoco para un cambio malintencionado. Cargo aplica la configuración al
//! compilar y al ejecutar el propio xtask, antes de este paso. Un `runner`
//! en `[target]` basta para que `cargo run` ejecute otro programa en lugar de
//! xtask, y un `rustc-wrapper` en `[build]`, para que xtask no se compile
//! como está escrito. En los dos casos este paso no llega a ejecutarse o no
//! hace lo que dice, y el resultado puede salir bien. CI cierra la vía del
//! `runner`: compila xtask con `cargo build` y ejecuta el binario sin pasar
//! por `cargo run`. Siguen abiertas las que actúan al compilar xtask o
//! deciden dónde queda el binario. Por ejemplo:
//!
//! - `rustc-wrapper` o `rustc` en `[build]`, que cambian el compilador;
//! - `linker` en `[target]`, que cambia el enlazador;
//! - `rustflags` en `[build]` o en `[target]`, que cambian cómo se compila;
//! - `[source]`, que sustituye las dependencias de xtask (serde y serde_json)
//!   por otro código;
//! - `paths`, que cambia esas dependencias por código local, y `[patch]`,
//!   que hace lo mismo con su cambio en `Cargo.lock`, que el mismo PR puede
//!   traer;
//! - `target-dir` o `target` en `[build]`, que dejan el binario en otra
//!   carpeta, y CI ejecuta lo que haya en `target/debug/`.
//!
//! Contra ellas, y contra quien cambie también esta regla, solo protege
//! revisar el PR.
//!
//! Los workspaces temporales de los tests no pasan por aquí: `check` lo
//! ejecuta solo sobre la raíz del repositorio, y su registro falso (ver
//! `testing.rs`) no pasaría.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;

/// La cabecera de la única tabla admitida.
const ALIAS_TABLE: &str = "[alias]";

/// El único alias admitido y su valor exacto, con las comillas.
const XTASK_ALIAS: (&str, &str) = ("xtask", "\"run --package xtask --\"");

/// Lo que se le pide a la configuración, para los mensajes.
const EXPECTED: &str = "Se espera que `.cargo/config.toml` tenga solo la tabla `[alias]` con una \
                        única línea, `xtask = \"run --package xtask --\"`, además de comentarios \
                        y líneas en blanco, y que no exista `.cargo/config`";

/// Por qué no se admite nada más, para los mensajes.
const WHY: &str = "Cualquier otra configuración de cargo en el repositorio (`[source]`, \
                   `[patch]`, `paths`, `[env]`, `[build]`, `[target]`...) cambia qué se compila \
                   o cómo sin que las demás comprobaciones lo vean. Si hace falta otra, \
                   pregunta antes de añadirla: ampliar la lista de permitidos de \
                   xtask/src/cargo_config.rs cambia la regla";

/// Comprueba la configuración de cargo de la carpeta `root`, la raíz del
/// repositorio, e imprime el resultado. Devuelve `Err` con la lista de
/// problemas si hay alguno.
pub fn run(root: &Path) -> Result<(), String> {
    let problems = problems(root)?;
    if problems.is_empty() {
        println!("configuración de cargo: .cargo/config.toml solo define el alias `xtask`");
        return Ok(());
    }
    let mut message = format!(
        "la comprobación de la configuración de cargo encontró {} problema(s):",
        problems.len()
    );
    for problem in &problems {
        message.push_str("\n  - ");
        message.push_str(problem);
    }
    message.push_str(&format!("\n{EXPECTED}. {WHY}."));
    Err(message)
}

/// Los problemas de la carpeta `.cargo/` de `root`. `Err` si no se pudo
/// leer.
fn problems(root: &Path) -> Result<Vec<String>, String> {
    let folder = root.join(".cargo");
    let mut problems = Vec::new();

    // Basta con que exista, aunque sea una carpeta o un enlace roto: ante la
    // duda, se rechaza.
    let legacy = folder.join("config");
    match fs::symlink_metadata(&legacy) {
        Ok(_) => problems.push(
            "existe `.cargo/config`, el nombre antiguo del archivo de configuración: cargo lo \
             sigue leyendo, y si también existe `.cargo/config.toml` usa el antiguo. Bórralo"
                .to_owned(),
        ),
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => {
            return Err(format!(
                "no se pudo comprobar si existe {}: {error}",
                legacy.display()
            ));
        }
    }

    let current = folder.join("config.toml");
    match fs::read(&current) {
        // Los bytes que no sean UTF-8 se sustituyen: la línea que los tenga
        // deja de ser una de las admitidas y se rechaza.
        Ok(bytes) => problems.extend(config_problems(&String::from_utf8_lossy(&bytes))),
        Err(error) if error.kind() == ErrorKind::NotFound => problems
            .push("falta `.cargo/config.toml`, que define el alias de `cargo xtask`".to_owned()),
        Err(error) => return Err(format!("no se pudo leer {}: {error}", current.display())),
    }
    Ok(problems)
}

/// Los problemas del texto de `.cargo/config.toml`, en el orden del archivo.
///
/// No es un lector de TOML. Cada línea, sin comentarios y sin espacios a los
/// lados, tiene que estar vacía, ser `[alias]` o ser el alias `xtask` dentro
/// de esa tabla. Como no se admite ninguna otra línea, tampoco puede colarse
/// una cadena de varias líneas que haga parecer otra cosa a las siguientes.
fn config_problems(text: &str) -> Vec<String> {
    let mut problems = Vec::new();
    // Cargo acepta la marca BOM, pero no se ve y haría que la primera línea
    // pareciera igual a la esperada y se rechazara. Se avisa una vez y el
    // resto se revisa sin ella.
    let text = match text.strip_prefix('\u{FEFF}') {
        Some(rest) => {
            problems.push(
                "`.cargo/config.toml` empieza con una marca BOM (U+FEFF), un carácter \
                 invisible que esta comprobación no admite. Guárdalo como UTF-8 sin BOM"
                    .to_owned(),
            );
            rest
        }
        None => text,
    };
    let mut in_alias = false;
    let mut tables = 0;
    let mut aliases = 0;
    for (index, line) in text.lines().enumerate() {
        // Corta en el primer `#` sin mirar si está dentro de una cadena. Ni
        // `[alias]` ni el alias llevan `#`, así que cortar de más solo puede
        // convertir una línea en otra que no se admite.
        let line = line.split('#').next().unwrap_or_default();
        let line = line.trim_matches([' ', '\t']);
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            in_alias = line == ALIAS_TABLE;
            if in_alias {
                tables += 1;
                continue;
            }
        } else if in_alias && is_xtask_alias(line) {
            aliases += 1;
            continue;
        }
        problems.push(format!(
            "`.cargo/config.toml`, línea {}: `{}` no está admitido",
            index + 1,
            visible(line)
        ));
    }

    match (tables, aliases) {
        (1, 1) => {}
        (_, 0) => problems.push(
            "`.cargo/config.toml` no define el alias `xtask` dentro de la tabla `[alias]`"
                .to_owned(),
        ),
        _ => problems
            .push("`.cargo/config.toml` repite la tabla `[alias]` o el alias `xtask`".to_owned()),
    }
    problems
}

/// La línea con los caracteres que no se ven escritos como escapes de Rust
/// (`\t`, `\u{a0}`...), para que el mensaje muestre por qué no es igual a la
/// esperada (ver `is_invisible`). Lo demás queda tal cual, también las letras
/// que no son ASCII, como la `ñ`. También la usa `clippy_config.rs`.
pub fn visible(line: &str) -> String {
    line.chars()
        .map(|character| {
            if !is_invisible(character) {
                character.to_string()
            } else if character.is_ascii() {
                character.escape_debug().to_string()
            } else {
                character.escape_unicode().to_string()
            }
        })
        .collect()
}

/// `true` si el carácter no se ve, o no se distingue de un espacio, al
/// mostrar la línea: los de control, los espacios distintos del espacio
/// normal, y los de formato y de relleno que no ocupan sitio, como el espacio
/// de ancho cero (U+200B), las marcas de dirección de escritura (U+200E,
/// U+200F y U+202A a U+202E), la marca BOM (U+FEFF), los selectores de
/// variante y las etiquetas (U+E0000 a U+E0FFF).
fn is_invisible(character: char) -> bool {
    character.is_control()
        || (character.is_whitespace() && character != ' ')
        || matches!(
            character,
            '\u{ad}'
                | '\u{34f}'
                | '\u{61c}'
                | '\u{115f}'..='\u{1160}'
                | '\u{17b4}'..='\u{17b5}'
                | '\u{180b}'..='\u{180f}'
                | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{3164}'
                | '\u{fe00}'..='\u{fe0f}'
                | '\u{feff}'
                | '\u{ffa0}'
                | '\u{fff0}'..='\u{fffb}'
                | '\u{1d173}'..='\u{1d17a}'
                | '\u{e0000}'..='\u{e0fff}'
        )
}

/// `true` si la línea es `xtask = "run --package xtask --"`, con los espacios
/// que sean alrededor del `=`.
fn is_xtask_alias(line: &str) -> bool {
    let (key, value) = XTASK_ALIAS;
    line.split_once('=')
        .is_some_and(|(found_key, found_value)| {
            found_key.trim_matches([' ', '\t']) == key
                && found_value.trim_matches([' ', '\t']) == value
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempWorkspace;

    /// El `.cargo/config.toml` del repositorio tal como está hoy.
    const TODAY: &str = "[alias]\n# `cargo xtask <comando>` compila y ejecuta el crate xtask de este workspace.\nxtask = \"run --package xtask --\"\n";

    fn accepted(text: &str) -> bool {
        config_problems(text).is_empty()
    }

    fn assert_rejected(texts: &[&str]) {
        for text in texts {
            assert!(!accepted(text), "se aceptó:\n{text}");
        }
    }

    // ---------------------------------------------------------------
    // El texto de `.cargo/config.toml`.
    // ---------------------------------------------------------------

    #[test]
    fn acepta_el_archivo_de_hoy() {
        assert_eq!(config_problems(TODAY), Vec::<String>::new());
    }

    #[test]
    fn acepta_comentarios_espacios_y_finales_de_linea_de_windows() {
        for text in [
            "# Configuración de cargo.\n\n[alias]   # alias\n\n  xtask=\"run --package xtask --\"   # el de siempre\n\n# fin\n",
            "[alias]\r\nxtask = \"run --package xtask --\"\r\n",
            "\t[alias]\n\txtask\t=\t\"run --package xtask --\"\n",
            // Sin salto de línea al final del archivo.
            "[alias]\nxtask = \"run --package xtask --\"",
        ] {
            assert!(accepted(text), "se rechazó:\n{text}");
        }
    }

    #[test]
    fn rechaza_sustituir_crates_io_u_otro_registro() {
        assert_rejected(&[
            // Lo que escribe `cargo vendor`.
            "[alias]\nxtask = \"run --package xtask --\"\n\n[source.crates-io]\nreplace-with = \"vendored-sources\"\n\n[source.vendored-sources]\ndirectory = \"vendor\"\n",
            "[source.crates-io]\nreplace-with = \"otro\"\n\n[alias]\nxtask = \"run --package xtask --\"\n",
            "source.crates-io.replace-with = \"otro\"\n\n[alias]\nxtask = \"run --package xtask --\"\n",
            "[alias]\nxtask = \"run --package xtask --\"\n\n[registries.otro]\nindex = \"sparse+https://example.invalid/index/\"\n",
            "[alias]\nxtask = \"run --package xtask --\"\n\n[registry]\ndefault = \"otro\"\n",
        ]);
    }

    #[test]
    fn rechaza_patch_y_paths() {
        assert_rejected(&[
            "[alias]\nxtask = \"run --package xtask --\"\n\n[patch.crates-io]\nserde = { path = \"../serde\" }\n",
            "[alias]\nxtask = \"run --package xtask --\"\n\n[patch.'https://example.invalid/zed']\ngpui = { path = \"../gpui\" }\n",
            "paths = [\"../serde\"]\n\n[alias]\nxtask = \"run --package xtask --\"\n",
            "[alias]\nxtask = \"run --package xtask --\"\npaths = [\"../serde\"]\n",
        ]);
    }

    #[test]
    fn rechaza_env_y_opciones_de_compilacion() {
        assert_rejected(&[
            "[alias]\nxtask = \"run --package xtask --\"\n\n[env]\nTERMIGOD = \"1\"\n",
            "[alias]\nxtask = \"run --package xtask --\"\n\n[build]\nrustflags = [\"-A\", \"unsafe_code\"]\n",
            "[alias]\nxtask = \"run --package xtask --\"\n\n[target.x86_64-pc-windows-msvc]\nrustflags = [\"-A\", \"warnings\"]\n",
            "[alias]\nxtask = \"run --package xtask --\"\n\n[target.'cfg(windows)']\nlinker = \"otro.exe\"\n",
            "[alias]\nxtask = \"run --package xtask --\"\n\n[net]\noffline = true\n",
            "[alias]\nxtask = \"run --package xtask --\"\n\n[unstable]\nbuild-std = [\"std\"]\n",
            "include = \"otro.toml\"\n\n[alias]\nxtask = \"run --package xtask --\"\n",
        ]);
    }

    #[test]
    fn rechaza_otros_alias_y_otro_valor_para_xtask() {
        assert_rejected(&[
            "[alias]\nxtask = \"run --package xtask --\"\nb = \"build\"\n",
            "[alias]\nb = \"build\"\nxtask = \"run --package xtask --\"\n",
            // Con este valor, `cargo xtask check` saldría bien sin comprobar nada.
            "[alias]\nxtask = \"run --package xtask -- help\"\n",
            "[alias]\nxtask = \"run -p xtask --\"\n",
            "[alias]\nxtask = \"run --package xtask -- \"\n",
            "[alias]\nxtask = \"run --release --package xtask --\"\n",
            "[alias]\nxtask = [\"run\", \"--package\", \"xtask\", \"--\"]\n",
            "[alias]\nbuild = \"run --package xtask --\"\n",
        ]);
    }

    #[test]
    fn rechaza_otras_grafias_validas() {
        // Son TOML válido y cargo las entiende igual, pero esta comprobación
        // lee el archivo línea a línea y solo admite una forma de escribirlo.
        assert_rejected(&[
            "alias.xtask = \"run --package xtask --\"\n",
            "alias = { xtask = \"run --package xtask --\" }\n",
            "[ alias ]\nxtask = \"run --package xtask --\"\n",
            "[\"alias\"]\nxtask = \"run --package xtask --\"\n",
            "[alias]\n\"xtask\" = \"run --package xtask --\"\n",
            "[alias]\nxtask = 'run --package xtask --'\n",
            "[alias]\nxtask = \"\"\"run --package xtask --\"\"\"\n",
        ]);
    }

    #[test]
    fn rechaza_un_archivo_sin_el_alias_o_con_el_alias_repetido() {
        assert_rejected(&[
            "",
            "# Nada.\n",
            "[alias]\n",
            "[alias]\n# xtask = \"run --package xtask --\"\n",
            // Fuera de la tabla `[alias]` no es un alias.
            "xtask = \"run --package xtask --\"\n[alias]\n",
            "[alias]\nxtask = \"run --package xtask --\"\n[alias]\nxtask = \"run --package xtask --\"\n",
            "[alias]\nxtask = \"run --package xtask --\"\nxtask = \"run --package xtask --\"\n",
        ]);
    }

    #[test]
    fn dice_en_que_linea_esta_lo_que_sobra() {
        let problems = config_problems(
            "[alias]\nxtask = \"run --package xtask --\"\n\n[env]\nTERMIGOD = \"1\" # comentario\n",
        );

        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[0].contains("línea 4"), "{problems:?}");
        assert!(problems[0].contains("`[env]`"), "{problems:?}");
        assert!(problems[1].contains("línea 5"), "{problems:?}");
        assert!(problems[1].contains("`TERMIGOD = \"1\"`"), "{problems:?}");
    }

    #[test]
    fn un_bom_al_principio_da_un_solo_problema_que_lo_nombra() {
        // Cargo lo acepta, y algunos editores y PowerShell 5.1 lo escriben.
        let problems = config_problems("\u{FEFF}[alias]\nxtask = \"run --package xtask --\"\n");

        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("BOM"), "{problems:?}");
        assert!(problems[0].contains("U+FEFF"), "{problems:?}");

        // El resto del archivo se revisa igual.
        let problems = config_problems(&format!("\u{FEFF}{TODAY}\n[env]\nTERMIGOD = \"1\"\n"));
        assert_eq!(problems.len(), 3, "{problems:?}");
        assert!(problems[0].contains("BOM"), "{problems:?}");
        assert!(problems[1].contains("`[env]`"), "{problems:?}");
    }

    #[test]
    fn muestra_los_caracteres_invisibles_de_las_lineas_que_rechaza() {
        // Un espacio duro delante de `xtask`.
        let problems = config_problems("[alias]\n\u{a0}xtask = \"run --package xtask --\"\n");
        assert!(
            problems
                .iter()
                .any(|problem| problem.contains("`\\u{a0}xtask = \"run --package xtask --\"`")),
            "{problems:?}"
        );

        // Un espacio de ancho cero detrás, y una marca BOM en medio.
        let problems = config_problems("[alias]\nxtask\u{200B} = \"run --package xtask --\"\n");
        assert!(
            problems
                .iter()
                .any(|problem| problem.contains("`xtask\\u{200b} = ")),
            "{problems:?}"
        );
        let problems = config_problems("[alias]\n\u{FEFF}xtask = \"run --package xtask --\"\n");
        assert!(
            problems
                .iter()
                .any(|problem| problem.contains("`\\u{feff}xtask = ")),
            "{problems:?}"
        );
    }

    #[test]
    fn visible_deja_tal_cual_las_letras_que_no_son_ascii() {
        // En un proyecto en español, la línea rechazada tiene que leerse.
        for line in [
            "reason = \"usa tg_pty, dueño de los procesos hijos\"",
            "configuración = \"ñandú, acción, pingüino, Ελληνικά, 漢字, →\"",
        ] {
            assert_eq!(visible(line), line);
        }
    }

    #[test]
    fn visible_escapa_solo_lo_que_no_se_ve() {
        for (character, escaped) in [
            // Controles.
            ('\t', "\\t"),
            ('\r', "\\r"),
            ('\u{1b}', "\\u{1b}"),
            ('\u{7f}', "\\u{7f}"),
            ('\u{85}', "\\u{85}"),
            // Espacios distintos del espacio normal.
            ('\u{a0}', "\\u{a0}"),
            ('\u{2028}', "\\u{2028}"),
            ('\u{3000}', "\\u{3000}"),
            // Caracteres de formato o de relleno que no ocupan sitio.
            ('\u{ad}', "\\u{ad}"),
            ('\u{200b}', "\\u{200b}"),
            ('\u{200d}', "\\u{200d}"),
            ('\u{200e}', "\\u{200e}"),
            ('\u{200f}', "\\u{200f}"),
            ('\u{202e}', "\\u{202e}"),
            ('\u{2060}', "\\u{2060}"),
            ('\u{2066}', "\\u{2066}"),
            ('\u{3164}', "\\u{3164}"),
            ('\u{fe0f}', "\\u{fe0f}"),
            ('\u{feff}', "\\u{feff}"),
            ('\u{e0041}', "\\u{e0041}"),
        ] {
            assert_eq!(
                visible(&format!("a{character}b")),
                format!("a{escaped}b"),
                "{character:?}"
            );
        }
    }

    // ---------------------------------------------------------------
    // Los archivos de la carpeta `.cargo/`.
    // ---------------------------------------------------------------

    #[test]
    fn la_raiz_del_repositorio_pasa() {
        assert_eq!(problems(&crate::workspace_root()), Ok(Vec::new()));
    }

    #[test]
    fn un_config_sin_extension_hace_fallar_la_comprobacion() {
        let workspace = TempWorkspace::new("config-antiguo", "");
        workspace.write(".cargo/config.toml", TODAY);

        // Antes del cambio: pasa.
        assert_eq!(problems(workspace.root()), Ok(Vec::new()));

        // Cargo también lee el nombre antiguo, aunque tenga lo mismo.
        workspace.write(".cargo/config", TODAY);

        let found = problems(workspace.root()).unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("`.cargo/config`"), "{found:?}");
    }

    #[test]
    fn sin_config_toml_falla_la_comprobacion() {
        let workspace = TempWorkspace::new("config-ausente", "");

        let found = problems(workspace.root()).unwrap();

        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("`.cargo/config.toml`"), "{found:?}");
    }

    #[test]
    fn el_registro_falso_de_los_tests_no_pasaria_esta_comprobacion() {
        // Por eso este paso mira solo la raíz del repositorio y no está
        // dentro de la comprobación de capas ni de la de lints, que los
        // tests ejecutan sobre workspaces con ese registro.
        let workspace = TempWorkspace::new("config-registro", "");
        workspace.external("paquete", "");

        let found = problems(workspace.root()).unwrap();

        assert!(
            found
                .iter()
                .any(|problem| problem.contains("[source.crates-io]")),
            "{found:?}"
        );
    }

    #[test]
    fn el_error_dice_que_se_espera() {
        let workspace = TempWorkspace::new("config-mensaje", "");
        workspace.write(
            ".cargo/config.toml",
            &format!("{TODAY}\n[source.crates-io]\nreplace-with = \"otro\"\n"),
        );

        let error = run(workspace.root()).unwrap_err();

        assert!(error.contains("`[source.crates-io]`"), "{error}");
        assert!(error.contains("[alias]"), "{error}");
        assert!(
            error.contains("xtask = \"run --package xtask --\""),
            "{error}"
        );
        assert!(error.contains("xtask/src/cargo_config.rs"), "{error}");
        // Ampliar la lista cambia la regla: antes se pregunta.
        assert!(error.contains("pregunta"), "{error}");
    }
}
