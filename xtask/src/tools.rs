//! Las herramientas externas que usa `cargo xtask check`, con su versión
//! exacta.
//!
//! cargo-nextest ejecuta los tests y cargo-deny revisa las dependencias. No
//! son dependencias del workspace: se instalan aparte, como subcomandos de
//! cargo, y nada las fija en `Cargo.lock`. Por eso `check` empieza por
//! comprobar que están y que son exactamente la versión de `TOOLS`. Con otra
//! versión, las listas de permitidos de `deny_config.rs` y de
//! `nextest_config.rs` dejarían de valer: se escribieron leyendo qué opciones
//! entiende esa versión y dónde busca su configuración.
//!
//! Las versiones se declaran aquí y en ningún otro sitio del código. El
//! workflow de CI las repite, porque las instala antes de compilar xtask, y un
//! test de `main.rs` comprueba que son las mismas.
//!
//! Lo que esto no ve: qué ejecutable hay detrás del nombre. `check` pregunta
//! la versión con `cargo <subcomando> --version` y se fía de la respuesta; un
//! programa distinto que se llame igual y conteste lo mismo pasa.

use std::env;
use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::process::Command;

use crate::cargo_config::visible;

/// Una herramienta que se instala aparte, como subcomando de cargo.
pub struct Tool {
    /// Su paquete en crates.io. Su ejecutable se llama igual.
    pub package: &'static str,
    /// El subcomando con el que cargo la lanza: `cargo <subcommand>`.
    pub subcommand: &'static str,
    /// La versión que `check` exige, exacta.
    pub version: &'static str,
}

pub const NEXTEST: Tool = Tool {
    package: "cargo-nextest",
    subcommand: "nextest",
    version: "0.9.154",
};

pub const DENY: Tool = Tool {
    package: "cargo-deny",
    subcommand: "deny",
    version: "0.22.3",
};

/// La de `cargo xtask mutants`. No está en `TOOLS`: `check` no la usa, y no hay que
/// instalarla para trabajar aquí.
pub const MUTANTS: Tool = Tool {
    package: "cargo-mutants",
    subcommand: "mutants",
    version: "27.1.0",
};

/// Todas, en el orden en que se comprueban.
pub const TOOLS: [&Tool; 2] = [&NEXTEST, &DENY];

/// Por qué se exige la versión exacta, para los mensajes.
const WHY: &str = "Se exige la versión exacta de cada herramienta porque las listas de \
                   permitidos de xtask/src/deny_config.rs y de xtask/src/nextest_config.rs se \
                   escribieron para ella: otra versión puede entender otras opciones o buscar su \
                   configuración en otro sitio. Las versiones se declaran en xtask/src/tools.rs; \
                   cambiarlas es un cambio aparte, con esas dos listas revisadas";

impl Tool {
    /// El comando que instala la versión exigida, para los mensajes.
    pub fn install_command(&self) -> String {
        format!(
            "cargo install --locked {} --version {}",
            self.package, self.version
        )
    }

    /// `cargo <subcomando>`, listo para añadirle argumentos, en la carpeta
    /// `root` y sin las variables de entorno de `is_tool_variable`.
    pub fn command(&self, cargo: &OsStr, root: &Path) -> Command {
        let mut command = Command::new(cargo);
        command.arg(self.subcommand).current_dir(root);
        remove_variables(&mut command);
        command
    }
}

/// Quita de `command` las del entorno de este proceso que son de las de
/// `is_tool_variable`.
pub fn remove_variables(command: &mut Command) {
    remove_tool_variables(command, env::vars_os().map(|(name, _)| name));
}

/// Quita de `command` las variables de `names` que son de las de
/// `is_tool_variable`. Las demás se heredan.
fn remove_tool_variables(command: &mut Command, names: impl IntoIterator<Item = OsString>) {
    for name in names {
        if is_tool_variable(&name) {
            command.env_remove(name);
        }
    }
}

/// `true` si la variable de entorno es de las que cargo-nextest lee para
/// cambiar lo que hace: todas las que empiezan por `NEXTEST` o por
/// `__NEXTEST`. Con ellas se elige otro perfil, se repiten los tests que
/// fallan, se da por bueno que no haya tests o se finge otra versión, sin
/// tocar un solo archivo. `check` lanza las herramientas sin ellas.
///
/// En Windows, los nombres de las variables no distinguen mayúsculas, así que
/// aquí tampoco. cargo-deny no lee ninguna variable propia. Las de cargo
/// (`CARGO_*`, `RUSTFLAGS`...) no se quitan: las necesita.
pub fn is_tool_variable(name: &OsStr) -> bool {
    let name = name.to_string_lossy().to_ascii_uppercase();
    name.starts_with("NEXTEST") || name.starts_with("__NEXTEST")
}

/// Lo que contestó `cargo <subcomando> --version`.
#[derive(Debug, PartialEq, Eq)]
enum Answer {
    /// No se pudo ejecutar o acabó con error; con el motivo.
    Failed(String),
    /// Acabó bien y esta es su salida.
    Output(String),
}

/// Comprueba que todas las herramientas están instaladas en su versión, e
/// imprime el resultado. Devuelve `Err` con la lista de problemas si hay
/// alguno.
pub fn run(cargo: &OsStr, root: &Path) -> Result<(), String> {
    let problems: Vec<String> = TOOLS
        .iter()
        .filter_map(|tool| problem(tool, &ask(cargo, root, tool)))
        .collect();
    if problems.is_empty() {
        let found: Vec<String> = TOOLS
            .iter()
            .map(|tool| format!("{} {}", tool.package, tool.version))
            .collect();
        println!("herramientas: {}", found.join(" y "));
        return Ok(());
    }
    let mut message = format!(
        "la comprobación de las herramientas encontró {} problema(s):",
        problems.len()
    );
    for problem in &problems {
        message.push_str("\n  - ");
        message.push_str(problem);
    }
    message.push_str(&format!("\n{WHY}."));
    Err(message)
}

/// Comprueba que `tool` está instalada en su versión.
pub fn require(cargo: &OsStr, root: &Path, tool: &Tool) -> Result<(), String> {
    problem(tool, &ask(cargo, root, tool)).map_or(Ok(()), Err)
}

/// La versión que dice la salida de `cargo <subcomando> --version`, o `None`
/// si la salida no empieza por el nombre del paquete seguido de una versión.
///
/// Las dos herramientas escriben en la primera línea `<paquete> <versión>`;
/// cargo-nextest añade detrás el commit y la fecha, y más líneas.
fn installed_version<'a>(tool: &Tool, output: &'a str) -> Option<&'a str> {
    let mut words = output.lines().next()?.split(' ');
    let package = words.next()?;
    let version = words.next()?;
    (package == tool.package && !version.is_empty()).then_some(version)
}

/// El problema de la herramienta `tool` a la vista de lo que contestó, o
/// `None` si es la versión exigida.
fn problem(tool: &Tool, answer: &Answer) -> Option<String> {
    let question = format!("cargo {} --version", tool.subcommand);
    let found = match answer {
        Answer::Failed(reason) => format!(
            "`{}` no está instalado o no se pudo ejecutar (`{question}`: {reason})",
            tool.package
        ),
        Answer::Output(output) => match installed_version(tool, output) {
            Some(version) if version == tool.version => return None,
            Some(version) => format!(
                "`{}` está en la versión `{}`",
                tool.package,
                visible(version)
            ),
            None => match output.lines().next() {
                Some(line) => format!(
                    "no se entiende lo que contestó `{question}`: `{}`",
                    visible(line)
                ),
                None => format!("`{question}` no escribió nada"),
            },
        },
    };
    Some(format!(
        "{found}. Se exige la {}. Instálala con `{}`",
        tool.version,
        tool.install_command()
    ))
}

/// Pregunta la versión de `tool` con el `cargo` dado, desde la carpeta
/// `root`.
fn ask(cargo: &OsStr, root: &Path, tool: &Tool) -> Answer {
    let output = match tool.command(cargo, root).arg("--version").output() {
        Ok(output) => output,
        Err(error) => return Answer::Failed(error.to_string()),
    };
    if output.status.success() {
        return Answer::Output(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    // Cuando falta el subcomando, cargo lo dice en la primera línea.
    let stderr = String::from_utf8_lossy(&output.stderr);
    let reason = stderr
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map_or_else(|| output.status.to_string(), visible);
    Answer::Failed(reason)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::cargo;

    /// La salida de `cargo nextest --version` de la 0.9.154 en Windows,
    /// copiada el 2026-12-19.
    const NEXTEST_OUTPUT: &str = "cargo-nextest 0.9.154 (9849ad241 2026-12-14)\nrelease: 0.9.154\ncommit-hash: 9849ad24192005e6bea8180681ceb80686fcd5ee\ncommit-date: 2026-12-14\nhost: x86_64-pc-windows-msvc\n";

    /// La salida de `cargo deny --version` de la 0.22.3, copiada el mismo día.
    const DENY_OUTPUT: &str = "cargo-deny 0.22.3\n";

    fn output(text: &str) -> Answer {
        Answer::Output(text.to_owned())
    }

    #[test]
    fn lee_la_version_de_las_salidas_reales() {
        assert_eq!(installed_version(&NEXTEST, NEXTEST_OUTPUT), Some("0.9.154"));
        assert_eq!(installed_version(&DENY, DENY_OUTPUT), Some("0.22.3"));
        // Con finales de línea de Windows y sin salto final.
        assert_eq!(
            installed_version(&NEXTEST, &NEXTEST_OUTPUT.replace('\n', "\r\n")),
            Some("0.9.154")
        );
        assert_eq!(
            installed_version(&DENY, "cargo-deny 0.22.3\r\n"),
            Some("0.22.3")
        );
        assert_eq!(
            installed_version(&DENY, "cargo-deny 0.22.3"),
            Some("0.22.3")
        );
        // La versión es lo que va detrás del nombre, sea la que sea.
        assert_eq!(
            installed_version(&DENY, "cargo-deny 0.19.0\n"),
            Some("0.19.0")
        );
    }

    #[test]
    fn no_lee_version_de_una_salida_rara() {
        for text in [
            "",
            "\n",
            "   \n",
            // Solo el nombre, o la versión en otra línea.
            "cargo-nextest\n",
            "cargo-nextest\n0.9.154\n",
            // Otro nombre delante: el del subcomando, el de la otra
            // herramienta o ninguno.
            "nextest 0.9.154\n",
            "cargo-deny 0.9.154\n",
            "0.9.154\n",
            "cargo nextest 0.9.154\n",
            "cargo-nextest-extra 0.9.154\n",
            // Lo que contesta cargo cuando no encuentra el subcomando, si
            // llegara por la salida normal.
            "error: no such command: `nextest`\n",
            // La primera línea es otra cosa.
            "aviso: hay una versión nueva\ncargo-nextest 0.9.154\n",
        ] {
            assert_eq!(installed_version(&NEXTEST, text), None, "{text:?}");
        }
    }

    #[test]
    fn la_version_exigida_pasa() {
        assert_eq!(problem(&NEXTEST, &output(NEXTEST_OUTPUT)), None);
        assert_eq!(problem(&DENY, &output(DENY_OUTPUT)), None);
    }

    #[test]
    fn otra_version_falla_y_dice_cual_hay_y_como_instalar_la_exigida() {
        for found in [
            // Anterior, posterior y parecidas.
            "0.9.153",
            "0.9.155",
            "0.10.0",
            "0.9.1540",
            "0.9.15",
            "0.9.154-rc.1",
            "0.9.154+local",
            "v0.9.154",
            "0.9.154.",
        ] {
            let reason = problem(
                &NEXTEST,
                &output(&format!("cargo-nextest {found} (abc 2026-01-01)\n")),
            )
            .unwrap_or_else(|| panic!("se aceptó la versión {found}"));
            assert!(reason.contains(&format!("`{found}`")), "{reason}");
            assert!(reason.contains("0.9.154"), "{reason}");
            assert!(
                reason.contains("`cargo install --locked cargo-nextest --version 0.9.154`"),
                "{reason}"
            );
        }

        let reason = problem(&DENY, &output("cargo-deny 0.22.2\n")).unwrap();
        assert!(reason.contains("`0.22.2`"), "{reason}");
        assert!(
            reason.contains("`cargo install --locked cargo-deny --version 0.22.3`"),
            "{reason}"
        );
    }

    #[test]
    fn si_falta_dice_como_instalarla() {
        // Lo que escribe cargo cuando no encuentra el subcomando.
        let answer = Answer::Failed("error: no such command: `deny`".to_owned());

        let reason = problem(&DENY, &answer).unwrap();

        assert!(reason.contains("cargo-deny"), "{reason}");
        assert!(reason.contains("no such command"), "{reason}");
        assert!(
            reason.contains("`cargo install --locked cargo-deny --version 0.22.3`"),
            "{reason}"
        );
    }

    #[test]
    fn una_salida_que_no_se_entiende_falla_y_la_muestra() {
        let reason = problem(&NEXTEST, &output("nextest\u{a0}0.9.154\n")).unwrap();

        // Con lo que no se ve, a la vista.
        assert!(reason.contains("`nextest\\u{a0}0.9.154`"), "{reason}");
        assert!(reason.contains("cargo nextest --version"), "{reason}");
        assert!(
            reason.contains("`cargo install --locked cargo-nextest --version 0.9.154`"),
            "{reason}"
        );

        let reason = problem(&NEXTEST, &output("")).unwrap();
        assert!(reason.contains("no escribió nada"), "{reason}");
    }

    #[test]
    fn los_comandos_de_instalacion_llevan_locked_y_la_version_exacta() {
        assert_eq!(
            NEXTEST.install_command(),
            "cargo install --locked cargo-nextest --version 0.9.154"
        );
        assert_eq!(
            DENY.install_command(),
            "cargo install --locked cargo-deny --version 0.22.3"
        );
    }

    #[test]
    fn las_variables_de_nextest_se_reconocen_sin_distinguir_mayusculas() {
        for name in [
            "NEXTEST",
            "NEXTEST_PROFILE",
            "NEXTEST_RETRIES",
            "NEXTEST_NO_TESTS",
            "NEXTEST_EXPERIMENTAL_SETUP_SCRIPTS",
            "__NEXTEST_TEST_VERSION",
            "nextest_profile",
            "Nextest_Retries",
            "__nextest_test_version",
        ] {
            assert!(is_tool_variable(OsStr::new(name)), "{name}");
        }
        for name in [
            "PATH",
            "CARGO",
            "CARGO_HOME",
            "CARGO_TERM_COLOR",
            "RUSTFLAGS",
            "MI_NEXTEST_PROFILE",
            "_NEXTEST",
            "NEXTES",
            "",
        ] {
            assert!(!is_tool_variable(OsStr::new(name)), "{name}");
        }
    }

    #[test]
    fn el_comando_lleva_el_subcomando_y_la_carpeta() {
        let command = NEXTEST.command(OsStr::new("cargo"), Path::new("raiz"));

        assert_eq!(command.get_program(), "cargo");
        assert_eq!(command.get_args().collect::<Vec<_>>(), ["nextest"]);
        assert_eq!(command.get_current_dir(), Some(Path::new("raiz")));
        // Solo quita variables; no pone ninguna.
        assert!(
            command
                .get_envs()
                .all(|(name, value)| value.is_none() && is_tool_variable(name))
        );
    }

    #[test]
    fn el_comando_se_lanza_sin_las_variables_de_nextest() {
        let mut command = Command::new("cargo");

        remove_tool_variables(
            &mut command,
            [
                "PATH",
                "NEXTEST_PROFILE",
                "CARGO_HOME",
                "nextest_retries",
                "__NEXTEST_TEST_VERSION",
            ]
            .map(OsString::from),
        );

        // Las tres quedan apuntadas para quitarse; las otras dos, sin tocar.
        let mut removed: Vec<(&OsStr, Option<&OsStr>)> = command.get_envs().collect();
        removed.sort();
        let mut expected = vec![
            (OsStr::new("NEXTEST_PROFILE"), None),
            (OsStr::new("nextest_retries"), None),
            (OsStr::new("__NEXTEST_TEST_VERSION"), None),
        ];
        expected.sort();
        assert_eq!(removed, expected);
    }

    #[test]
    fn cada_herramienta_se_declara_una_vez() {
        assert_eq!(TOOLS.len(), 2);
        assert_ne!(TOOLS[0].package, TOOLS[1].package);
        assert_ne!(TOOLS[0].subcommand, TOOLS[1].subcommand);
        for tool in TOOLS.into_iter().chain([&MUTANTS]) {
            assert_eq!(tool.package, format!("cargo-{}", tool.subcommand));
            // Tres números separados por puntos, sin nada más.
            let parts: Vec<&str> = tool.version.split('.').collect();
            assert_eq!(parts.len(), 3, "{}", tool.version);
            for part in parts {
                assert!(part.parse::<u32>().is_ok(), "{}", tool.version);
            }
        }
    }

    // ---------------------------------------------------------------
    // Con las herramientas de verdad. Tienen que estar instaladas: en CI
    // las instala el workflow, y `check` las comprueba antes de los tests.
    // ---------------------------------------------------------------

    #[test]
    fn cargo_real_las_herramientas_de_esta_maquina_pasan() {
        for tool in TOOLS {
            let answer = ask(&cargo(), &crate::workspace_root(), tool);

            assert_eq!(problem(tool, &answer), None, "{answer:?}");
        }
        assert_eq!(run(&cargo(), &crate::workspace_root()), Ok(()));
    }

    #[test]
    fn cargo_real_un_subcomando_que_no_existe_cuenta_como_no_instalado() {
        let missing = Tool {
            package: "cargo-termigod-no-existe",
            subcommand: "termigod-no-existe",
            version: "1.2.3",
        };

        let answer = ask(&cargo(), &crate::workspace_root(), &missing);

        assert!(matches!(answer, Answer::Failed(_)), "{answer:?}");
        let reason = problem(&missing, &answer).unwrap();
        assert!(
            reason.contains("`cargo install --locked cargo-termigod-no-existe --version 1.2.3`"),
            "{reason}"
        );
    }
}
