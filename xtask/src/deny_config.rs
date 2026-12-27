//! Comprobación de `deny.toml`, la configuración de cargo-deny.
//!
//! `cargo xtask check` usa cargo-deny para revisar las dependencias: que sus
//! licencias sean compatibles con GPL-3.0-or-later, que todas vengan de
//! crates.io y que ninguna tenga un aviso de seguridad de RustSec ni esté
//! retirada; de las que están en dos versiones, solo avisa. Todo eso se
//! decide en `deny.toml`, y el mismo archivo sirve para aflojarlo sin tocar
//! una línea de código:
//!
//! - otra licencia en `allow`, una excepción para un crate (`exceptions`),
//!   una licencia declarada a mano (`clarify`), crates privados que no se
//!   miran (`[licenses.private]`) o un umbral de confianza más bajo
//!   (`confidence-threshold`);
//! - `ignore` en `[advisories]`, que calla un aviso; `yanked`, `unmaintained`
//!   o `unsound` rebajados; `db-urls` o `db-path`, que cambian la base de
//!   avisos por otra; `disable-yank-checking`. Hay un aviso callado, uno solo
//!   y con permiso del usuario (`IGNORED`);
//! - `allow-git`, `allow-registry`, `[sources.allow-org]` o `private`, que
//!   admiten otros orígenes;
//! - `exclude`, `targets`, `exclude-dev` o `exclude-unpublished` en
//!   `[graph]`, que sacan crates de todas las revisiones;
//! - `skip` y `skip-tree` en `[bans]`.
//!
//! Quitar una línea también afloja: lo que no se escribe vale lo que
//! cargo-deny trae por defecto. Sin `yanked`, una versión retirada es solo un
//! aviso; sin `unknown-git`, una dependencia de git, también; sin `unsound`,
//! no se mira un fallo de solidez de una dependencia indirecta; sin
//! `include-dev`, no se mira la licencia de las dependencias de los tests.
//!
//! Por eso el archivo tiene una única forma admitida: las tablas y las líneas
//! de `TABLES`, todas obligatorias y con su valor exacto, y en `allow`, solo
//! licencias de `LICENSES`. Es una lista de permitidos: lo que no está en
//! ella se rechaza. Si hace falta otra licencia u otra opción, se pregunta
//! antes, porque ampliarla cambia la regla, y después se amplía aquí, donde
//! el cambio queda a la vista. Cómo se lee el archivo está en
//! `strict_toml.rs`.
//!
//! cargo-deny lee además otros archivos, y también se vigilan:
//!
//! - Un archivo de excepciones de licencia, `deny.exceptions.toml`, que busca
//!   con cuatro nombres (`EXCEPTIONS`) en la raíz y en todas las carpetas
//!   superiores, y que lee siempre, se le diga o no qué configuración usar.
//!   No puede existir ninguno, tampoco fuera del repositorio.
//! - Si no se le dice qué configuración usar, la busca con otros tres nombres
//!   (`OTHER_NAMES`) además de `deny.toml`. `check` le pasa siempre
//!   `--config deny.toml`, así que no los leería; se rechazan igual, para que
//!   quien ejecute `cargo deny` a mano revise lo mismo que `check`.
//!
//! Lo que esto no ve:
//!
//! - Qué base de avisos hay en el disco. cargo-deny la descarga de
//!   `https://github.com/RustSec/advisory-db` a la carpeta de cargo
//!   (`CARGO_HOME`), y `check` falla si no puede descargarla; lo que haya en
//!   esa carpeta no se comprueba.
//! - Las versiones retiradas después de la última vez que cargo consultó el
//!   índice de crates.io: cargo-deny las mira en la copia local del índice.
//!   Si no puede leer esa copia, `check` falla, porque lo lanza con
//!   `-D index-failure` (ver `main.rs`).
//! - Los avisos de falta de mantenimiento de las dependencias indirectas:
//!   con `unmaintained = "workspace"`, cargo-deny no dice nada de ellos.
//! - Qué ejecutable hay detrás de `cargo deny` (ver `tools.rs`).
//! - Un cambio malintencionado, que puede cambiar a la vez este archivo y
//!   `deny.toml`. Contra eso solo protege revisar el PR.

use std::fs;
use std::path::Path;

use crate::strict_toml::{self, List, Table};

/// El archivo de configuración, desde la raíz del repositorio. Es también lo
/// que `check` pasa a cargo-deny con `--config`.
pub const FILE: &str = "deny.toml";

/// Las licencias que `deny.toml` puede admitir, con su identificador SPDX.
///
/// Son las que hacen falta para que pasen las dependencias de `Cargo.lock`, y
/// ninguna más: sin cualquiera de ellas, `cargo deny check licenses` falla. Lo
/// comprueba un test de este archivo, con cargo-deny de verdad.
///
/// Tres son de antes de que entrara GPUI: `GPL-3.0-or-later`, la de los crates
/// del propio workspace; `MIT`, la de casi todas las dependencias; y
/// `Unicode-3.0`, la que `unicode-ident` exige además de la suya. Las otras
/// nueve las pide GPUI o lo que trae debajo, y las autorizó el usuario el
/// 2026-12-25, con sus nombres delante, antes de que entrara (nota 0001,
/// «Decisiones (2026-12-25)»). Qué paquete pide cada una está en esa nota.
///
/// `cargo deny list` saca otras, como `Unlicense`, y no están: las dependencias
/// las ofrecen solo como alternativa a una de estas («Unlicense OR MIT»), así
/// que no hacen falta. La opción `unused-allowed-license = "deny"` de
/// `deny.toml` no basta para verlo: hace fallar a cargo-deny con una licencia
/// que ninguna dependencia nombra, no con una que nombran y sobra.
///
/// Todas son compatibles con GPL-3.0-or-later, según la lista de la FSF
/// (<https://www.gnu.org/licenses/license-list.html>).
///
/// Añadir una licencia cambia la regla: pregunta antes.
const LICENSES: [&str; 12] = [
    "0BSD",
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "BSL-1.0",
    "CC0-1.0",
    "GPL-3.0-or-later",
    "ISC",
    "MIT",
    "MPL-2.0",
    "Unicode-3.0",
    "Zlib",
];

/// El único aviso que se deja pasar: el valor de `ignore`, entero.
///
/// Es de `zbus`, con la que GPUI habla en Linux con el escritorio, y no hay
/// versión con la que quitarlo: se arregló en la 6.9.0, y la última
/// `accesskit_unix` y la última `atspi` piden todavía la 5. Otro programa del
/// mismo ordenador podría dejar a la app sin esa comunicación; no puede leer
/// nada suyo. Lo autorizó el usuario el 2026-12-27, por ahora y con dos
/// condiciones: que se quite en cuanto se pueda, y para eso
/// `unused-ignored-advisory = "deny"` hace fallar a cargo-deny cuando ya no
/// haga falta; y que no se reparta la app para Linux mientras siga. En Windows
/// y en macOS `zbus` no entra, y lo comprueba un test (nota 0001, «Decisiones
/// (2026-12-27), un aviso que se deja pasar»).
///
/// Callar otro cambia la regla: pregunta antes.
const IGNORED: &str = "[{ id = \"RUSTSEC-2026-0724\", reason = \"zbus 5, solo en Linux; \
                       sin arreglo hasta que accesskit_unix y atspi pasen a zbus 6\" }]";

/// La única forma admitida de `deny.toml`.
const TABLES: [Table; 5] = [
    Table {
        header: "[graph]",
        // Se revisan también las dependencias que solo entran con una
        // feature, como hacen clippy y los tests de `check`.
        lines: &[("all-features", "true")],
        list: None,
    },
    Table {
        header: "[advisories]",
        lines: &[
            // Una versión retirada de crates.io es un error. Por defecto es
            // un aviso. Una vulnerabilidad es siempre un error.
            ("yanked", "\"deny\""),
            // Un crate sin mantenimiento es un error cuando lo pide
            // directamente un crate del workspace. Es el valor por defecto
            // de cargo-deny, escrito para que no pueda bajarse a `"none"`.
            // En las dependencias indirectas no se mira: cargo-deny no dice
            // nada de ellas, ni como aviso.
            ("unmaintained", "\"workspace\""),
            // Un fallo de solidez es un error en cualquier dependencia,
            // también en las indirectas. Con el valor por defecto,
            // `"workspace"`, esas no se mirarían.
            ("unsound", "\"all\""),
            ("ignore", IGNORED),
            // Si el aviso callado ya no sale, es un error: hay que quitarlo.
            ("unused-ignored-advisory", "\"deny\""),
        ],
        list: None,
    },
    Table {
        header: "[licenses]",
        lines: &[
            // Una licencia de `allow` que ninguna dependencia nombra es un
            // error. La que nombran como alternativa a otra y no hace falta
            // no la ve esta opción: la ve un test (ver `LICENSES`).
            ("unused-allowed-license", "\"deny\""),
            // También las dependencias que solo usan los tests. Por defecto
            // no se miran.
            ("include-dev", "true"),
        ],
        list: Some(List {
            key: "allow",
            items: &LICENSES,
        }),
    },
    Table {
        header: "[bans]",
        // Dos versiones del mismo crate: solo aviso.
        lines: &[("multiple-versions", "\"warn\"")],
        list: None,
    },
    Table {
        header: "[sources]",
        // Todo viene de crates.io, el único registro que cargo-deny admite
        // si no se le dice otro: ni git ni otros registros.
        lines: &[
            ("unknown-registry", "\"deny\""),
            ("unknown-git", "\"deny\""),
        ],
        list: None,
    },
];

/// Los otros nombres con los que cargo-deny busca su configuración cuando no
/// se le pasa `--config`, desde la raíz.
const OTHER_NAMES: [&str; 3] = [".deny.toml", ".cargo/deny.toml", ".config/deny.toml"];

/// Los nombres con los que cargo-deny busca el archivo de excepciones de
/// licencia, en la raíz y en cada carpeta superior.
const EXCEPTIONS: [&str; 4] = [
    "deny.exceptions.toml",
    ".deny.exceptions.toml",
    ".cargo/deny.exceptions.toml",
    ".config/deny.exceptions.toml",
];

/// Lo que se le pide al archivo, para los mensajes.
const EXPECTED: &str = "Se espera que `deny.toml` tenga solo las tablas y las líneas que declara \
                        xtask/src/deny_config.rs, todas y con su valor exacto, además de \
                        comentarios y líneas en blanco, y que no exista ningún otro archivo de \
                        configuración ni de excepciones de cargo-deny";

/// Por qué no se admite nada más, para los mensajes.
const WHY: &str = "Una línea de más en `deny.toml` (otra licencia, otro `ignore`, `exceptions`, \
                   `allow-git`, `exclude`, `skip`...) afloja la revisión de dependencias, y una \
                   de menos la deja en lo que cargo-deny trae por defecto. Si hace falta otra \
                   licencia u otra opción, pregunta antes de añadirla: ampliar la lista de \
                   permitidos de xtask/src/deny_config.rs cambia la regla";

/// Comprueba la configuración de cargo-deny de la carpeta `root`, la raíz del
/// repositorio, e imprime el resultado. Devuelve `Err` con la lista de
/// problemas si hay alguno.
pub fn run(root: &Path) -> Result<(), String> {
    let problems = problems(root)?;
    if problems.is_empty() {
        println!(
            "configuración de deny: deny.toml lleva solo lo admitido y no hay archivos de \
             excepciones"
        );
        return Ok(());
    }
    let mut message = format!(
        "la comprobación de la configuración de cargo-deny encontró {} problema(s):",
        problems.len()
    );
    for problem in &problems {
        message.push_str("\n  - ");
        message.push_str(problem);
    }
    message.push_str(&format!("\n{EXPECTED}. {WHY}."));
    Err(message)
}

/// Los problemas de la configuración de cargo-deny de `root`. `Err` si no se
/// pudo leer.
fn problems(root: &Path) -> Result<Vec<String>, String> {
    let mut problems = strict_toml::file_problems(root, FILE, &TABLES)?;

    // Basta con que exista, aunque sea una carpeta o un enlace roto: ante la
    // duda, se rechaza.
    for name in OTHER_NAMES {
        if strict_toml::exists(&root.join(name))? {
            problems.push(format!(
                "existe `{name}`, otro de los nombres con los que cargo-deny busca su \
                 configuración: `check` solo usa `deny.toml`, y quien ejecute `cargo deny` a \
                 mano tiene que revisar lo mismo. Bórralo"
            ));
        }
    }
    for name in EXCEPTIONS {
        if strict_toml::exists(&root.join(name))? {
            problems.push(format!(
                "existe `{name}`, un archivo de excepciones de licencia: cargo-deny lo lee \
                 siempre, además de `deny.toml`. Bórralo"
            ));
        }
    }
    // En las carpetas superiores, un error al mirar no cuenta: son de fuera
    // del repositorio, y si aquí no se puede llegar al archivo, cargo-deny
    // tampoco puede.
    for folder in root.ancestors().skip(1) {
        for name in EXCEPTIONS {
            let path = folder.join(name);
            if fs::symlink_metadata(&path).is_ok() {
                problems.push(format!(
                    "existe {}, un archivo de excepciones de licencia en una carpeta superior \
                     al repositorio: cargo-deny lo lee siempre, además de `deny.toml`. Bórralo \
                     o cámbiale el nombre",
                    path.display()
                ));
            }
        }
    }
    Ok(problems)
}

/// Los problemas del texto de `deny.toml`, en el orden del archivo.
#[cfg(test)]
fn config_problems(text: &str) -> Vec<String> {
    strict_toml::problems(FILE, &TABLES, text)
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;
    use crate::testing::{TempWorkspace, cargo};
    use crate::tools;

    /// Un `deny.toml` admitido, sin comentarios.
    const GOOD: &str = "[graph]\nall-features = true\n\n[advisories]\nyanked = \"deny\"\nunmaintained = \"workspace\"\nunsound = \"all\"\nignore = [{ id = \"RUSTSEC-2026-0724\", reason = \"zbus 5, solo en Linux; sin arreglo hasta que accesskit_unix y atspi pasen a zbus 6\" }]\nunused-ignored-advisory = \"deny\"\n\n[licenses]\nallow = [\n    \"GPL-3.0-or-later\",\n    \"MIT\",\n    \"Unicode-3.0\",\n]\nunused-allowed-license = \"deny\"\ninclude-dev = true\n\n[bans]\nmultiple-versions = \"warn\"\n\n[sources]\nunknown-registry = \"deny\"\nunknown-git = \"deny\"\n";

    /// `GOOD` con `line` justo debajo de la cabecera `[table]`.
    fn with(table: &str, line: &str) -> String {
        let header = format!("[{table}]\n");
        assert!(GOOD.contains(&header), "{header}");
        GOOD.replace(&header, &format!("{header}{line}\n"))
    }

    /// Comprueba que `text` se rechaza y que algún problema nombra `part`.
    fn assert_rejected(text: &str, part: &str) {
        let problems = config_problems(text);
        assert!(!problems.is_empty(), "se aceptó:\n{text}");
        assert!(
            problems.iter().any(|problem| problem.contains(part)),
            "{part}\n{problems:?}"
        );
    }

    /// Un workspace con un `deny.toml` admitido y nada más.
    fn workspace(label: &str) -> TempWorkspace {
        let workspace = TempWorkspace::new(label, "[workspace]\n");
        workspace.write("deny.toml", GOOD);
        workspace
    }

    #[test]
    fn acepta_el_archivo_admitido() {
        assert_eq!(config_problems(GOOD), Vec::<String>::new());
    }

    #[test]
    fn acepta_comentarios_y_menos_licencias() {
        let text = GOOD
            .replace("[graph]", "# Dependencias.\n[graph] # todas")
            .replace("    \"Unicode-3.0\",\n", "")
            .replace("    \"MIT\",", "    \"MIT\", # Expat");

        assert_eq!(config_problems(&text), Vec::<String>::new());
    }

    #[test]
    fn el_deny_toml_del_repositorio_pasa() {
        assert_eq!(problems(&crate::workspace_root()), Ok(Vec::new()));
        assert_eq!(run(&crate::workspace_root()), Ok(()));
    }

    #[test]
    fn rechaza_otra_licencia() {
        for license in [
            // Incompatibles con GPL-3.0-or-later, o sin revisar.
            "GPL-2.0-only",
            "AGPL-3.0-only",
            "SSPL-1.0",
            "LicenseRef-propia",
            // Compatibles, y las dependencias de hoy las nombran, pero solo
            // como alternativa a otra admitida: no hacen falta.
            "Unlicense",
            // Parecidas a las admitidas, que nadie ha autorizado.
            "MPL-1.1",
            "BSD-4-Clause",
            "Apache-1.1",
            // Las admitidas, escritas de otra forma.
            "mit",
            "BSD-3-clause",
            "Apache-2.0 WITH LLVM-exception",
            "MIT OR Apache-2.0",
        ] {
            let text = GOOD.replace(
                "    \"MIT\",\n",
                &format!("    \"MIT\",\n    \"{license}\",\n"),
            );
            assert_rejected(&text, &format!("`\"{license}\",`"));
        }
    }

    #[test]
    fn rechaza_las_excepciones_y_las_aclaraciones_de_licencia() {
        assert_rejected(
            &with(
                "licenses",
                "exceptions = [{ allow = [\"SSPL-1.0\"], crate = \"x\" }]",
            ),
            "línea 12",
        );
        assert_rejected(
            &format!("{GOOD}\n[[licenses.exceptions]]\nallow = [\"SSPL-1.0\"]\ncrate = \"x\"\n"),
            "`[[licenses.exceptions]]`",
        );
        assert_rejected(
            &format!(
                "{GOOD}\n[[licenses.clarify]]\ncrate = \"x\"\nexpression = \"MIT\"\nlicense-files = []\n"
            ),
            "`[[licenses.clarify]]`",
        );
        assert_rejected(
            &format!("{GOOD}\n[licenses.private]\nignore = true\n"),
            "`[licenses.private]`",
        );
        assert_rejected(&with("licenses", "confidence-threshold = 0.1"), "línea 12");
    }

    #[test]
    fn rechaza_que_la_revision_de_licencias_mire_menos() {
        assert_rejected(
            &GOOD.replace("include-dev = true", "include-dev = false"),
            "`include-dev = false`",
        );
        assert_rejected(
            &GOOD.replace("include-dev = true\n", ""),
            "no tiene la línea `include-dev = true`",
        );
        assert_rejected(&with("licenses", "include-build = false"), "línea 12");
        assert_rejected(
            &GOOD.replace(
                "unused-allowed-license = \"deny\"",
                "unused-allowed-license = \"allow\"",
            ),
            "`unused-allowed-license = \"allow\"`",
        );
        assert_rejected(
            &GOOD.replace("unused-allowed-license = \"deny\"\n", ""),
            "no tiene la línea `unused-allowed-license = \"deny\"`",
        );
        // Sin la lista, cargo-deny no admite ninguna licencia; aun así se
        // exige, para que el archivo solo tenga una forma.
        assert_rejected(
            &GOOD.replace(
                "allow = [\n    \"GPL-3.0-or-later\",\n    \"MIT\",\n    \"Unicode-3.0\",\n]\n",
                "",
            ),
            "no tiene la lista `allow`",
        );
    }

    #[test]
    fn rechaza_que_se_calle_un_aviso() {
        assert_rejected(
            &with("advisories", "ignore = [\"RUSTSEC-2026-0649\"]"),
            "`ignore = [\"RUSTSEC-2026-0649\"]`",
        );
        // En varias líneas, y con la forma larga.
        assert_rejected(
            &with("advisories", "ignore = [\n    \"RUSTSEC-2026-0649\",\n]"),
            "línea 5",
        );
        assert_rejected(
            &with(
                "advisories",
                "ignore = [{ id = \"RUSTSEC-2026-0649\", reason = \"no nos afecta\" }]",
            ),
            "línea 5",
        );
        // Una versión retirada concreta.
        assert_rejected(
            &with("advisories", "ignore = [\"serde@1.0.229\"]"),
            "línea 5",
        );
        // Ni otro en el sitio del admitido, ni además de él, ni el mismo sin su motivo.
        let ignore = format!("ignore = {IGNORED}");
        assert!(GOOD.contains(&ignore));
        for other in [
            "ignore = [\"RUSTSEC-2026-0649\"]".to_owned(),
            "ignore = [\"RUSTSEC-2026-0724\"]".to_owned(),
            ignore.replace(" }]", " }, \"RUSTSEC-2026-0649\"]"),
        ] {
            assert_ne!(other, ignore);
            assert_rejected(&GOOD.replace(&ignore, &other), &format!("`{other}`"));
        }
        // Y cuando sobre, se tiene que notar.
        let unused = "unused-ignored-advisory = \"deny\"";
        for lower in ["warn", "allow"] {
            let lower = format!("unused-ignored-advisory = \"{lower}\"");
            assert_rejected(&GOOD.replace(unused, &lower), &format!("`{lower}`"));
        }
        assert_rejected(
            &GOOD.replace(&format!("{unused}\n"), ""),
            &format!("no tiene la línea `{unused}`"),
        );
    }

    #[test]
    fn rechaza_los_avisos_rebajados() {
        for (line, lower) in [
            ("yanked = \"deny\"", "yanked = \"warn\""),
            ("yanked = \"deny\"", "yanked = \"allow\""),
            ("unmaintained = \"workspace\"", "unmaintained = \"none\""),
            // `transitive` deja fuera justo las dependencias directas.
            (
                "unmaintained = \"workspace\"",
                "unmaintained = \"transitive\"",
            ),
            ("unsound = \"all\"", "unsound = \"workspace\""),
            ("unsound = \"all\"", "unsound = \"transitive\""),
            ("unsound = \"all\"", "unsound = \"none\""),
        ] {
            assert_rejected(&GOOD.replace(line, lower), &format!("`{lower}`"));
            // Quitarla la deja en el valor por defecto.
            assert_rejected(
                &GOOD.replace(&format!("{line}\n"), ""),
                &format!("no tiene la línea `{line}`"),
            );
        }
    }

    #[test]
    fn rechaza_otra_base_de_avisos_y_que_no_se_miren_los_retirados() {
        for line in [
            "db-urls = [\"https://example.invalid/avisos\"]",
            "db-urls = []",
            "db-path = \"avisos\"",
            "disable-yank-checking = true",
            "maximum-db-staleness = \"P10Y\"",
            "git-fetch-with-cli = false",
            "unused-ignored-advisory = \"allow\"",
            // Las opciones antiguas.
            "vulnerability = \"warn\"",
            "severity-threshold = \"critical\"",
        ] {
            assert_rejected(&with("advisories", line), &format!("`{line}`"));
        }
    }

    #[test]
    fn rechaza_otros_origenes() {
        for line in [
            "allow-git = [\"https://github.com/zed-industries/zed\"]",
            "allow-registry = [\"https://example.invalid/registro\"]",
            "allow-registry = []",
            "private = [\"https://example.invalid/\"]",
            "required-git-spec = \"any\"",
            "unused-allowed-source = \"allow\"",
        ] {
            assert_rejected(&with("sources", line), &format!("`{line}`"));
        }
        assert_rejected(
            &format!("{GOOD}\n[sources.allow-org]\ngithub = [\"zed-industries\"]\n"),
            "`[sources.allow-org]`",
        );
        for (line, lower) in [
            ("unknown-git = \"deny\"", "unknown-git = \"warn\""),
            ("unknown-git = \"deny\"", "unknown-git = \"allow\""),
            ("unknown-registry = \"deny\"", "unknown-registry = \"warn\""),
            (
                "unknown-registry = \"deny\"",
                "unknown-registry = \"allow\"",
            ),
        ] {
            assert_rejected(&GOOD.replace(line, lower), &format!("`{lower}`"));
            assert_rejected(
                &GOOD.replace(&format!("{line}\n"), ""),
                &format!("no tiene la línea `{line}`"),
            );
        }
    }

    #[test]
    fn rechaza_que_se_saquen_crates_de_la_revision() {
        for line in [
            "exclude = [\"serde_json\"]",
            "targets = [\"x86_64-unknown-linux-gnu\"]",
            "exclude-dev = true",
            "exclude-unpublished = true",
            "no-default-features = true",
            "features = []",
        ] {
            assert_rejected(&with("graph", line), &format!("`{line}`"));
        }
        assert_rejected(
            &GOOD.replace("all-features = true", "all-features = false"),
            "`all-features = false`",
        );
        assert_rejected(
            &GOOD.replace("all-features = true\n", ""),
            "no tiene la línea `all-features = true`",
        );
        // Las mismas opciones, escritas a la antigua, fuera de toda tabla.
        for line in [
            "exclude = [\"serde_json\"]",
            "targets = []",
            "exclude-dev = true",
        ] {
            assert_rejected(&format!("{line}\n{GOOD}"), "fuera de toda tabla");
        }
    }

    #[test]
    fn rechaza_que_se_salten_crates_en_los_duplicados_y_los_vetos() {
        for line in [
            "skip = [\"serde\"]",
            "skip = [{ crate = \"serde@1.0.229\", reason = \"de paso\" }]",
            "skip-tree = [\"serde\"]",
            "allow = [\"serde\"]",
            "allow-workspace = true",
            "allow-build-scripts = [\"serde\"]",
            "allow-wildcard-paths = true",
        ] {
            assert_rejected(&with("bans", line), &format!("`{line}`"));
        }
        assert_rejected(
            &GOOD.replace(
                "multiple-versions = \"warn\"",
                "multiple-versions = \"allow\"",
            ),
            "`multiple-versions = \"allow\"`",
        );
        assert_rejected(
            &format!("{GOOD}\n[[bans.skip]]\ncrate = \"serde\"\n"),
            "`[[bans.skip]]`",
        );
    }

    #[test]
    fn rechaza_cualquier_otra_tabla_y_otras_grafias() {
        for text in [
            format!("{GOOD}\n[output]\nfeature-depth = 1\n"),
            format!("{GOOD}\n[licenses]\n"),
            // Las mismas claves, con puntos o entre comillas.
            GOOD.replace(
                "[graph]\nall-features = true\n",
                "graph.all-features = true\n",
            ),
            GOOD.replace("[advisories]", "[\"advisories\"]"),
            GOOD.replace("yanked = \"deny\"", "yanked = 'deny'"),
            // La lista de licencias, en una línea.
            GOOD.replace(
                "allow = [\n    \"GPL-3.0-or-later\",\n    \"MIT\",\n    \"Unicode-3.0\",\n]",
                "allow = [\"GPL-3.0-or-later\", \"MIT\", \"Unicode-3.0\"]",
            ),
        ] {
            assert!(!config_problems(&text).is_empty(), "se aceptó:\n{text}");
        }
    }

    #[test]
    fn rechaza_un_bom() {
        let problems = config_problems(&format!("\u{FEFF}{GOOD}"));

        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("`deny.toml`"), "{problems:?}");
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
        for license in LICENSES {
            assert!(!license.contains('#'), "{license}");
        }
    }

    #[test]
    fn las_licencias_van_en_orden_y_sin_repetir() {
        let mut sorted = LICENSES.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted, LICENSES);
    }

    // ---------------------------------------------------------------
    // En disco.
    // ---------------------------------------------------------------

    #[test]
    fn en_disco_un_workspace_con_el_archivo_admitido_pasa() {
        let workspace = workspace("deny-admitido");

        assert_eq!(problems(workspace.root()), Ok(Vec::new()));
        assert_eq!(run(workspace.root()), Ok(()));
    }

    #[test]
    fn en_disco_falla_si_falta_deny_toml() {
        let workspace = TempWorkspace::new("deny-falta", "[workspace]\n");

        let problems = problems(workspace.root()).unwrap();

        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("falta `deny.toml`"), "{problems:?}");
        let error = run(workspace.root()).unwrap_err();
        assert!(error.contains("falta `deny.toml`"), "{error}");
        assert!(error.contains("xtask/src/deny_config.rs"), "{error}");
    }

    #[test]
    fn en_disco_falla_con_una_linea_de_mas_y_el_mensaje_dice_por_que() {
        let workspace = workspace("deny-linea");
        workspace.write(
            "deny.toml",
            &with("advisories", "ignore = [\"RUSTSEC-2026-0649\"]"),
        );

        let error = run(workspace.root()).unwrap_err();

        assert!(error.contains("1 problema(s)"), "{error}");
        assert!(error.contains("`deny.toml`, línea 5"), "{error}");
        assert!(error.contains("pregunta antes"), "{error}");
    }

    #[test]
    fn en_disco_falla_si_existe_un_archivo_de_excepciones() {
        for (index, name) in EXCEPTIONS.iter().enumerate() {
            let workspace = workspace(&format!("deny-excepciones-{index}"));
            workspace.write(
                name,
                "[[exceptions]]\nallow = [\"SSPL-1.0\"]\ncrate = \"x\"\n",
            );

            let problems = problems(workspace.root()).unwrap();

            assert_eq!(problems.len(), 1, "{name}\n{problems:?}");
            assert!(problems[0].contains(&format!("`{name}`")), "{problems:?}");
            assert!(problems[0].contains("excepciones"), "{problems:?}");
        }
    }

    #[test]
    fn en_disco_falla_si_el_archivo_de_excepciones_esta_en_una_carpeta_superior() {
        // El repositorio es la carpeta `repo/` del workspace temporal, y el
        // archivo de excepciones queda una carpeta más arriba.
        let workspace = TempWorkspace::new("deny-superior", "");
        workspace.write("repo/deny.toml", GOOD);
        let root = workspace.root().join("repo");
        assert_eq!(problems(&root), Ok(Vec::new()));

        workspace.write(".config/deny.exceptions.toml", "");

        let problems = problems(&root).unwrap();
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("deny.exceptions.toml"), "{problems:?}");
        assert!(problems[0].contains("carpeta superior"), "{problems:?}");
    }

    #[test]
    fn en_disco_falla_si_existe_la_configuracion_con_otro_nombre() {
        for (index, name) in OTHER_NAMES.iter().enumerate() {
            let workspace = workspace(&format!("deny-otro-nombre-{index}"));
            workspace.write(name, GOOD);

            let problems = problems(workspace.root()).unwrap();

            assert_eq!(problems.len(), 1, "{name}\n{problems:?}");
            assert!(problems[0].contains(&format!("`{name}`")), "{problems:?}");
        }
    }

    #[test]
    fn en_disco_basta_con_que_exista_aunque_sea_una_carpeta() {
        let workspace = workspace("deny-carpeta");
        workspace.write("deny.exceptions.toml/dentro.txt", "");

        let problems = problems(workspace.root()).unwrap();

        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(
            problems[0].contains("`deny.exceptions.toml`"),
            "{problems:?}"
        );
    }

    // ---------------------------------------------------------------
    // Con cargo-deny de verdad. Tiene que estar instalado: en CI lo instala
    // el workflow, y `check` lo comprueba antes de los tests.
    // ---------------------------------------------------------------

    /// Lo que dice `cargo deny check licenses` de las dependencias de este
    /// repositorio, las que describe `metadata`, con la configuración `config`:
    /// `Ok(true)` si pasan, `Ok(false)` si no, y `Err` si cargo-deny contestó otra
    /// cosa.
    fn licenses_pass(metadata: &Path, config: &Path) -> Result<bool, String> {
        let output = tools::DENY
            .command(&cargo(), &crate::workspace_root())
            // Sin color: CI lo pide con `CARGO_TERM_COLOR`, y partiría el
            // texto que se compara abajo.
            .args(["--color", "never", "--config"])
            .arg(config)
            .arg("--metadata-path")
            .arg(metadata)
            // Sin esto lanza `cargo fetch` cada vez.
            .arg("--offline")
            .args(["check", "licenses"])
            .output()
            .map_err(|error| format!("no se pudo ejecutar cargo-deny: {error}"))?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        match (stdout.trim(), output.status.success()) {
            ("licenses ok", true) => Ok(true),
            ("licenses FAILED", false) => Ok(false),
            (other, _) => Err(format!(
                "no se entiende lo que contestó cargo-deny ({}): {other:?}\n{}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            )),
        }
    }

    /// El aviso que se deja pasar es de un crate que solo entra en Linux. Si algún día entra
    /// en otro sistema, el permiso del usuario ya no vale.
    #[test]
    fn cargo_real_el_crate_del_aviso_solo_entra_en_linux() {
        for (target, enters) in [
            ("x86_64-pc-windows-msvc", false),
            ("aarch64-apple-darwin", false),
            ("x86_64-unknown-linux-gnu", true),
        ] {
            let output = Command::new(cargo())
                .args(["tree", "--locked", "--workspace", "--all-features"])
                .args(["--prefix", "none", "--format", "{p}", "--target", target])
                .current_dir(crate::workspace_root())
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            let tree = String::from_utf8(output.stdout).unwrap();
            assert!(tree.contains("gpui-pre v"), "{target}: no se ha visto nada");
            let is_there = tree.lines().any(|line| line.starts_with("zbus v"));
            assert_eq!(is_there, enters, "{target}");
        }
    }

    #[test]
    fn cargo_real_cada_licencia_admitida_hace_falta() {
        let text = fs::read_to_string(crate::workspace_root().join(FILE)).unwrap();
        let workspace = TempWorkspace::new("deny-licencias", "");

        // `unused-allowed-license` solo caza la licencia que ninguna
        // dependencia nombra. La que nombran como alternativa a otra ya
        // admitida («MIT OR Apache-2.0») pasaría sin hacer falta. Aquí se
        // quita cada una, y sin ella las dependencias de hoy tienen que
        // dejar de pasar.
        let mut configs = vec![workspace.root().join("entero.toml")];
        workspace.write("entero.toml", &text);
        for (index, license) in LICENSES.iter().enumerate() {
            let item = format!("\"{license}\",");
            let kept: Vec<&str> = text
                .lines()
                .filter(|line| line.split('#').next().unwrap_or_default().trim() != item)
                .collect();
            assert_eq!(
                kept.len() + 1,
                text.lines().count(),
                "`deny.toml` no lleva `{license}` una vez: si ya no hace falta, quítala también \
                 de `LICENSES`"
            );
            let name = format!("sin-{index}.toml");
            workspace.write(&name, &format!("{}\n", kept.join("\n")));
            configs.push(workspace.root().join(name));
        }

        // Las dependencias se piden una vez, y no una por revisión: con GPUI son
        // cientos de paquetes, y cargo hace esperar a los que lo piden a la vez, también
        // a los demás tests. Lo que falte por bajar se baja aquí.
        let metadata = Command::new(cargo())
            .args(["metadata", "--locked", "--format-version", "1"])
            .arg("--all-features")
            .current_dir(crate::workspace_root())
            .output()
            .unwrap();
        assert!(metadata.status.success(), "{metadata:?}");
        let metadata_file = workspace.root().join("metadata.json");
        fs::write(&metadata_file, metadata.stdout).unwrap();

        // Todas las revisiones a la vez: cada una lanza cargo-deny.
        let passed: Vec<bool> = std::thread::scope(|scope| {
            let runs: Vec<_> = configs
                .iter()
                .map(|config| scope.spawn(|| licenses_pass(&metadata_file, config)))
                .collect();
            runs.into_iter()
                .map(|run| run.join().unwrap().unwrap())
                .collect()
        });

        assert!(passed[0], "`deny.toml` no pasa tal como está");
        for (license, passed) in LICENSES.iter().zip(&passed[1..]) {
            assert!(
                !passed,
                "sin `{license}`, las dependencias de hoy pasan igual: no hace falta. Quítala \
                 de `deny.toml` y de `LICENSES`"
            );
        }
    }
}
