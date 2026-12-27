//! Comprobación de `.config/nextest.toml`, la configuración de cargo-nextest.
//!
//! `cargo xtask check` ejecuta los tests con cargo-nextest, y ese archivo le
//! pone un límite de tiempo a cada uno: un test que se queda colgado se mata y
//! cuenta como fallo, en lugar de dejar `check` esperando. El mismo archivo
//! sirve para que los tests pasen sin pasar, sin tocar una línea de código:
//!
//! - `default-filter` deja fuera los tests que diga, y `run-extra-args` puede
//!   pasarles `--skip`;
//! - `retries` repite un test que falla hasta que pasa, y `flaky-result`
//!   decide si ese test cuenta como bueno: un test inestable queda escondido;
//! - `[[profile.default.overrides]]` hace cualquiera de esas cosas solo con
//!   los tests que elija;
//! - otro perfil (`[profile.ci]`, `[profile.default-miri]`) lleva las mismas
//!   opciones a quien lo use;
//! - los scripts de preparación (`[scripts]`, `[script]`,
//!   `[[profile.default.scripts]]`, `experimental`) ejecutan otro programa
//!   antes de los tests o alrededor de cada uno;
//! - un `slow-timeout` más largo, sin `terminate-after` o con
//!   `on-timeout = "pass"` deja un test colgado esperando o lo da por bueno.
//!
//! Por eso el archivo tiene una única forma admitida: la tabla
//! `[profile.default]` con el límite de tiempo de `TABLES`, y nada más. Es
//! una lista de permitidos: lo que no está en ella se rechaza. Si hace falta
//! otra opción, se pregunta antes, porque ampliarla cambia la regla, y después
//! se amplía aquí, donde el cambio queda a la vista. Cómo se lee el archivo
//! está en `strict_toml.rs`.
//!
//! cargo-nextest cambia lo que hace por otras vías, y `check` las cierra al
//! lanzarlo (ver `NEXTEST_ARGS` en `main.rs` y `Tool::command` en
//! `tools.rs`):
//!
//! - Sus variables de entorno (`NEXTEST_PROFILE`, `NEXTEST_RETRIES`,
//!   `NEXTEST_NO_TESTS`...): se lanza sin ninguna.
//! - La configuración del usuario, la de su carpeta personal: se lanza con
//!   `--user-config-file none`.
//! - Otro perfil: se lanza con `--profile default`. Sin eso, la variable
//!   `MIRI_SYSROOT` elegiría el perfil `default-miri`.
//!
//! cargo-nextest solo lee este archivo en la raíz del workspace. Un
//! `.config/nextest.toml` en la carpeta de un crate no lo lee nadie, así que
//! no se vigila.
//!
//! Lo que esto no ve: las variables de entorno de cargo (`RUSTFLAGS`,
//! `CARGO_BUILD_TARGET`...), qué ejecutable hay detrás de `cargo nextest`
//! (ver `tools.rs`) ni un cambio malintencionado, que puede cambiar a la vez
//! este archivo y `.config/nextest.toml`. Contra eso solo protege revisar el
//! PR.
//!
//! Y lo que el límite no cubre: los doctests. cargo-nextest no los ejecuta;
//! `check` los lanza aparte con `cargo test --doc` (ver `DOCTEST_ARGS` en
//! `main.rs`), que no tiene límite de tiempo. Un doctest colgado deja `check`
//! esperando.

use std::path::Path;

use crate::strict_toml::{self, Table};

/// El archivo de configuración, desde la raíz del repositorio. Es también lo
/// que `check` pasa a cargo-nextest con `--config-file`.
pub const FILE: &str = ".config/nextest.toml";

/// La única forma admitida de `.config/nextest.toml`.
///
/// Un test que tarda más de 30 segundos sale marcado como lento, y a los 120
/// (cuatro periodos) cargo-nextest lo mata y cuenta como fallo. El 2026-12-19
/// el test más lento, uno de `xtask` que lanza un `cargo metadata` de verdad,
/// tardó 3,9 segundos en la máquina de desarrollo: el límite deja unas treinta
/// veces ese tiempo para los runners de CI, que son más lentos. Cambiar las
/// cifras cambia la regla: pregunta antes.
const TABLES: [Table; 1] = [Table {
    header: "[profile.default]",
    lines: &[("slow-timeout", "{ period = \"30s\", terminate-after = 4 }")],
    list: None,
}];

/// Lo que se le pide al archivo, para los mensajes.
const EXPECTED: &str = "Se espera que `.config/nextest.toml` tenga solo la tabla \
                        `[profile.default]` con una única línea, \
                        `slow-timeout = { period = \"30s\", terminate-after = 4 }`, además de \
                        comentarios y líneas en blanco";

/// Por qué no se admite nada más, para los mensajes.
const WHY: &str = "Cualquier otra opción de cargo-nextest en el repositorio (`default-filter`, \
                   `retries`, `overrides`, otro perfil, scripts de preparación, otro límite de \
                   tiempo...) puede hacer que un test que falla o que se cuelga no cuente. Si \
                   hace falta otra, pregunta antes de añadirla: ampliar la lista de permitidos \
                   de xtask/src/nextest_config.rs cambia la regla";

/// Comprueba la configuración de cargo-nextest de la carpeta `root`, la raíz
/// del repositorio, e imprime el resultado. Devuelve `Err` con la lista de
/// problemas si hay alguno.
pub fn run(root: &Path) -> Result<(), String> {
    let problems = problems(root)?;
    if problems.is_empty() {
        println!(
            "configuración de nextest: .config/nextest.toml solo pone el límite de tiempo por \
             test"
        );
        return Ok(());
    }
    let mut message = format!(
        "la comprobación de la configuración de cargo-nextest encontró {} problema(s):",
        problems.len()
    );
    for problem in &problems {
        message.push_str("\n  - ");
        message.push_str(problem);
    }
    message.push_str(&format!("\n{EXPECTED}. {WHY}."));
    Err(message)
}

/// Los problemas de la configuración de cargo-nextest de `root`. `Err` si no
/// se pudo leer.
fn problems(root: &Path) -> Result<Vec<String>, String> {
    strict_toml::file_problems(root, FILE, &TABLES)
}

/// Los problemas del texto de `.config/nextest.toml`, en el orden del
/// archivo.
#[cfg(test)]
fn config_problems(text: &str) -> Vec<String> {
    strict_toml::problems(FILE, &TABLES, text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempWorkspace;

    /// Un `.config/nextest.toml` admitido, sin comentarios.
    const GOOD: &str =
        "[profile.default]\nslow-timeout = { period = \"30s\", terminate-after = 4 }\n";

    /// Comprueba que `text` se rechaza y que algún problema nombra `part`.
    fn assert_rejected(text: &str, part: &str) {
        let problems = config_problems(text);
        assert!(!problems.is_empty(), "se aceptó:\n{text}");
        assert!(
            problems.iter().any(|problem| problem.contains(part)),
            "{part}\n{problems:?}"
        );
    }

    /// Comprueba que `GOOD` con `line` dentro de `[profile.default]` se
    /// rechaza por esa línea.
    fn assert_line_rejected(line: &str) {
        assert_rejected(&format!("{GOOD}{line}\n"), &format!("línea 3: `{line}`"));
    }

    #[test]
    fn acepta_el_archivo_admitido() {
        assert_eq!(config_problems(GOOD), Vec::<String>::new());
    }

    #[test]
    fn acepta_comentarios_y_lineas_en_blanco() {
        let text = "# Límite de tiempo por test.\n\n[profile.default] # el perfil de siempre\n\n# Lento a los 30 s.\nslow-timeout = { period = \"30s\", terminate-after = 4 } # y fuera a los 120\n";

        assert_eq!(config_problems(text), Vec::<String>::new());
    }

    #[test]
    fn el_nextest_toml_del_repositorio_pasa() {
        assert_eq!(problems(&crate::workspace_root()), Ok(Vec::new()));
        assert_eq!(run(&crate::workspace_root()), Ok(()));
    }

    #[test]
    fn rechaza_que_se_dejen_tests_fuera() {
        assert_line_rejected("default-filter = \"not test(cargo_real)\"");
        assert_line_rejected("default-filter = \"package(tg-types)\"");
        assert_line_rejected("run-extra-args = [\"--skip\", \"cargo_real\"]");
        // En la tabla de un perfil que hereda del de siempre.
        assert_rejected(
            &format!(
                "{GOOD}\n[profile.rapido]\ninherits = \"default\"\ndefault-filter = \"none()\"\n"
            ),
            "`[profile.rapido]`",
        );
    }

    #[test]
    fn rechaza_que_se_repitan_los_tests_que_fallan() {
        assert_line_rejected("retries = 3");
        assert_line_rejected("retries = { backoff = \"fixed\", count = 5, delay = \"1s\" }");
        assert_line_rejected("flaky-result = \"pass\"");
    }

    #[test]
    fn rechaza_las_excepciones_por_test() {
        let problems = config_problems(&format!(
            "{GOOD}\n[[profile.default.overrides]]\nfilter = \"test(cargo_real)\"\nretries = 5\n"
        ));

        assert_eq!(problems.len(), 3, "{problems:?}");
        assert!(
            problems[0].contains("línea 4: `[[profile.default.overrides]]`"),
            "{problems:?}"
        );
        // Tampoco para alargar el límite de unos pocos tests.
        assert_rejected(
            &format!(
                "{GOOD}\n[[profile.default.overrides]]\nfilter = \"all()\"\nslow-timeout = \"1h\"\n"
            ),
            "`[[profile.default.overrides]]`",
        );
        // Ni escritas en línea.
        assert_line_rejected("overrides = [{ filter = \"all()\", retries = 5 }]");
    }

    #[test]
    fn rechaza_otros_perfiles() {
        for header in [
            "[profile.ci]",
            "[profile.default-miri]",
            "[profile.default.junit]",
            "[profile.default.slow-timeout]",
        ] {
            assert_rejected(&format!("{GOOD}\n{header}\n"), &format!("`{header}`"));
        }
    }

    #[test]
    fn rechaza_los_scripts_de_preparacion() {
        for text in [
            format!("experimental = [\"setup-scripts\"]\n{GOOD}"),
            format!("{GOOD}\n[scripts.setup.preparar]\ncommand = \"preparar\"\n"),
            format!("{GOOD}\n[script.preparar]\ncommand = \"preparar\"\n"),
            format!("{GOOD}\n[scripts.wrapper.envolver]\ncommand = \"envolver\"\n"),
            format!(
                "{GOOD}\n[[profile.default.scripts]]\nfilter = \"all()\"\nsetup = \"preparar\"\n"
            ),
        ] {
            assert!(!config_problems(&text).is_empty(), "se aceptó:\n{text}");
        }
    }

    #[test]
    fn rechaza_otro_limite_de_tiempo() {
        for value in [
            // Más largo.
            "{ period = \"30s\", terminate-after = 400 }",
            "{ period = \"1h\", terminate-after = 4 }",
            "{ period = \"30m\", terminate-after = 4 }",
            // Sin matar el test: solo lo marca como lento.
            "\"30s\"",
            "{ period = \"30s\" }",
            // Lo mata y lo da por bueno.
            "{ period = \"30s\", terminate-after = 4, on-timeout = \"pass\" }",
            // Más corto, o con otro margen para cerrarse: no afloja, pero
            // cambia la regla.
            "{ period = \"1s\", terminate-after = 4 }",
            "{ period = \"30s\", terminate-after = 4, grace-period = \"0s\" }",
            // Lo mismo, escrito de otra forma.
            "{ terminate-after = 4, period = \"30s\" }",
            "{period=\"30s\",terminate-after=4}",
        ] {
            let line = format!("slow-timeout = {value}");
            let text = GOOD.replace(
                "slow-timeout = { period = \"30s\", terminate-after = 4 }",
                &line,
            );
            assert_rejected(&text, &format!("línea 2: `{line}`"));
        }
    }

    #[test]
    fn rechaza_que_falte_el_limite_de_tiempo() {
        assert_rejected(
            "[profile.default]\n",
            "no tiene la línea `slow-timeout = { period = \"30s\", terminate-after = 4 }`",
        );
        assert_rejected(
            "[profile.default]\n# slow-timeout = { period = \"30s\", terminate-after = 4 }\n",
            "no tiene la línea",
        );
        assert_rejected("", "no tiene la tabla `[profile.default]`");
        assert_rejected("# Nada.\n", "no tiene la tabla `[profile.default]`");
    }

    #[test]
    fn rechaza_cualquier_otra_opcion() {
        for line in [
            "global-timeout = \"1h\"",
            "leak-timeout = \"1s\"",
            "leak-timeout = { period = \"1s\", result = \"pass\" }",
            "test-threads = 1",
            "threads-required = 1",
            "fail-fast = false",
            "status-level = \"none\"",
            "final-status-level = \"none\"",
            "failure-output = \"never\"",
            "success-output = \"never\"",
            "inherits = \"ci\"",
            "junit = { path = \"junit.xml\" }",
            "archive = { include = [] }",
        ] {
            assert_line_rejected(line);
        }
        for text in [
            format!("nextest-version = \"0.9.154\"\n{GOOD}"),
            format!("store = {{ dir = \"otra\" }}\n{GOOD}"),
            format!("{GOOD}\n[store]\ndir = \"otra\"\n"),
            format!("{GOOD}\n[test-groups]\nserie = {{ max-threads = 1 }}\n"),
            format!("{GOOD}\n[test-groups.serie]\nmax-threads = 1\n"),
            // Otras grafías de lo admitido.
            "profile.default.slow-timeout = { period = \"30s\", terminate-after = 4 }\n".to_owned(),
            "[profile]\ndefault = { slow-timeout = { period = \"30s\", terminate-after = 4 } }\n"
                .to_owned(),
            GOOD.replace("[profile.default]", "[profile.\"default\"]"),
            GOOD.replace("[profile.default]", "[ profile.default ]"),
            format!("{GOOD}{GOOD}"),
        ] {
            assert!(!config_problems(&text).is_empty(), "se aceptó:\n{text}");
        }
    }

    #[test]
    fn rechaza_un_bom() {
        let problems = config_problems(&format!("\u{FEFF}{GOOD}"));

        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(
            problems[0].contains("`.config/nextest.toml`"),
            "{problems:?}"
        );
        assert!(problems[0].contains("BOM"), "{problems:?}");
    }

    #[test]
    fn las_lineas_declaradas_no_llevan_almohadilla() {
        // `strict_toml` corta cada línea en el primer `#`.
        for table in &TABLES {
            assert!(!table.header.contains('#'));
            for (key, value) in table.lines {
                assert!(!key.contains('#') && !value.contains('#'), "{key}");
            }
        }
    }

    #[test]
    fn el_mensaje_de_lo_esperado_dice_la_linea_admitida() {
        let (key, value) = TABLES[0].lines[0];

        assert!(EXPECTED.contains(TABLES[0].header));
        assert!(EXPECTED.contains(&format!("{key} = {value}")));
    }

    // ---------------------------------------------------------------
    // En disco.
    // ---------------------------------------------------------------

    #[test]
    fn en_disco_un_workspace_con_el_archivo_admitido_pasa() {
        let workspace = TempWorkspace::new("nextest-admitido", "[workspace]\n");
        workspace.write(".config/nextest.toml", GOOD);

        assert_eq!(problems(workspace.root()), Ok(Vec::new()));
        assert_eq!(run(workspace.root()), Ok(()));
    }

    #[test]
    fn en_disco_falla_si_falta_el_archivo() {
        let workspace = TempWorkspace::new("nextest-falta", "[workspace]\n");

        let problems = problems(workspace.root()).unwrap();

        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(
            problems[0].contains("falta `.config/nextest.toml`"),
            "{problems:?}"
        );
        // En otra carpeta no vale: cargo-nextest solo lo lee en la raíz.
        workspace.write("xtask/.config/nextest.toml", GOOD);
        workspace.write("nextest.toml", GOOD);
        assert_eq!(self::problems(workspace.root()).unwrap().len(), 1);
    }

    #[test]
    fn en_disco_falla_con_una_linea_de_mas_y_el_mensaje_dice_por_que() {
        let workspace = TempWorkspace::new("nextest-linea", "[workspace]\n");
        workspace.write(".config/nextest.toml", &format!("{GOOD}retries = 3\n"));

        let error = run(workspace.root()).unwrap_err();

        assert!(error.contains("1 problema(s)"), "{error}");
        assert!(
            error.contains("`.config/nextest.toml`, línea 3: `retries = 3`"),
            "{error}"
        );
        assert!(error.contains("pregunta antes"), "{error}");
        assert!(error.contains("xtask/src/nextest_config.rs"), "{error}");
    }
}
