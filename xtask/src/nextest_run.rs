//! El paso «tests» de `check`: que cargo-nextest acabe bien y que además diga que ha pasado
//! todos los tests.
//!
//! El código con el que acaba no basta. A un programa lo puede matar otro, como un
//! antivirus, con el código que quiera, y también con un 0: así dio `check` por buena una
//! tanda que se había cortado con cientos de tests sin pasar (nota 0001, «Decisiones
//! (2026-12-27)»). Su última línea sí lo dice:
//!
//! ```text
//!      Summary [ 141.027s] 3097 tests run: 3097 passed (4 slow), 0 skipped
//! ```
//!
//! Si se para antes, en vez de «3097» pone «2685/3097». Para leerla se le da una tubería en
//! vez de la salida de errores, así que en un terminal no enseña su barra ni sus colores.

use std::io::{self, BufRead, BufReader, Write};
use std::process::Command;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

/// Lo que se espera, cuando ya ha acabado, a leer lo último que dijo. No se espera al final
/// de la tubería: un programa que un test haya dejado en marcha puede tenerla abierta.
const REST: Duration = Duration::from_secs(5);

/// Ejecuta `command`, que se nombra como `line`, y copia en `err` lo que diga por la salida
/// de errores según llega.
pub fn run(
    mut command: Command,
    line: &str,
    mut err: impl Write + Send + 'static,
) -> Result<(), String> {
    let failed = |error| format!("no se pudo ejecutar `{line}`: {error}");
    let (said, pipe) = io::pipe().map_err(failed)?;
    command.stderr(pipe);
    let mut child = command.spawn().map_err(failed)?;
    // `command` guarda una copia de la tubería.
    drop(command);
    let (found, summaries) = mpsc::channel();
    let reader = thread::spawn(move || {
        for line in BufReader::new(said).split(b'\n') {
            let Ok(line) = line else { return };
            // Si no se puede enseñar, se sigue leyendo: nadie más vacía la tubería.
            let _ = err.write_all(&line).and_then(|()| err.write_all(b"\n"));
            if let Some(summary) = summary(&String::from_utf8_lossy(&line)) {
                let _ = found.send(summary);
            }
        }
    });
    let status = child.wait().map_err(failed)?;
    if !status.success() {
        // Lo que quede por enseñar dice qué test ha fallado.
        while summaries.recv_timeout(REST).is_ok() {}
        return Err(format!("`{line}` falló ({status})"));
    }
    // El último, por si un test enseña el de otra tanda.
    let mut last = summaries.recv_timeout(REST).ok();
    while let Ok(summary) = summaries.recv_timeout(Duration::from_millis(200)) {
        last = Some(summary);
    }
    drop(reader);
    match last {
        Some(Summary::All) => Ok(()),
        Some(Summary::Cut(count)) => Err(format!(
            "`{line}` acabó con código 0, pero solo ha pasado {count} tests"
        )),
        None => Err(format!(
            "`{line}` acabó con código 0 sin decir cuántos tests ha pasado: algo lo ha cortado, \
             como un antivirus, y no se sabe cuáles faltan"
        )),
    }
}

/// Lo que dice la última línea de cargo-nextest.
#[derive(Debug, PartialEq, Eq)]
enum Summary {
    All,
    /// Los que ha pasado y los que había, como los escribe: `2685/3097`.
    Cut(String),
}

/// Lo que dice `line`, si es esa línea.
fn summary(line: &str) -> Option<Summary> {
    let line = without_colors(line);
    let rest = line.trim_start().strip_prefix("Summary [")?;
    let (count, rest) = rest.split_once("] ")?.1.split_once(' ')?;
    if !(rest.starts_with("tests run: ") || rest.starts_with("test run: ")) {
        return None;
    }
    Some(match count.parse::<u32>() {
        Ok(1..) => Summary::All,
        _ => Summary::Cut(count.to_owned()),
    })
}

/// `line` sin los colores, que CI pide con `CARGO_TERM_COLOR`.
fn without_colors(line: &str) -> String {
    let mut parts = line.split("\u{1b}[");
    let mut plain = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        plain.push_str(part.split_once('m').map_or(part, |(_, text)| text));
    }
    plain
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::path::Path;
    use std::process::{Stdio, exit};
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    use super::*;
    use crate::testing::TempFolder;

    const ALL: &str = "     Summary [ 141.027s] 3097 tests run: 3097 passed (4 slow), 0 skipped";

    #[test]
    fn el_resumen_dice_si_han_pasado_todos() {
        for (line, expected) in [
            (ALL, Some(Summary::All)),
            (
                "\u{1b}[32;1m     Summary\u{1b}[0m [   0.025s] \u{1b}[1m68\u{1b}[0m tests run: \
                 \u{1b}[1m68\u{1b}[0m \u{1b}[32;1mpassed\u{1b}[0m, \u{1b}[1m0\u{1b}[0m skipped",
                Some(Summary::All),
            ),
            (
                "     Summary [   0.001s] 1 test run: 1 passed, 0 skipped\r",
                Some(Summary::All),
            ),
            (
                "\u{1b}[31;1m     Summary\u{1b}[0m [   2.388s] \u{1b}[1m22\u{1b}[0m/\u{1b}[1m68\
                 \u{1b}[0m tests run: \u{1b}[1m22\u{1b}[0m passed",
                Some(Summary::Cut("22/68".to_owned())),
            ),
            (
                "     Summary [   0.000s] 0 tests run: 0 passed, 0 skipped",
                Some(Summary::Cut("0".to_owned())),
            ),
            ("        PASS [   0.012s] tg-pty un_test", None),
            ("Summary", None),
            ("     Summary [   0.001s] ", None),
            ("     Summary [   0.001s] 3 cosas distintas", None),
            ("", None),
        ] {
            assert_eq!(summary(line), expected, "{line:?}");
        }
    }

    /// Lo que se enseña, y se puede mirar después.
    #[derive(Clone, Default)]
    struct Screen(Arc<Mutex<Vec<u8>>>);

    impl Write for Screen {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    const SAY: &str = "TERMIGOD_XTASK_NEXTEST_SAY";
    const CODE: &str = "TERMIGOD_XTASK_NEXTEST_CODE";
    const LEFT: &str = "TERMIGOD_XTASK_NEXTEST_LEFT";
    const HOLD: &str = "TERMIGOD_XTASK_NEXTEST_HOLD";

    /// Este mismo ejecutable, haciendo de cargo-nextest: lo que hace está en
    /// [`no_es_un_test_es_el_programa_de_los_demas`].
    fn program() -> Command {
        let mut command = Command::new(env::current_exe().unwrap());
        command
            .args(["--exact", "--nocapture"])
            .arg("nextest_run::tests::no_es_un_test_es_el_programa_de_los_demas")
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        command
    }

    #[test]
    #[expect(
        clippy::zombie_processes,
        reason = "dejarlo en marcha es lo que se prueba"
    )]
    fn no_es_un_test_es_el_programa_de_los_demas() {
        if let Some(file) = env::var_os(HOLD) {
            let limit = Instant::now() + Duration::from_secs(60);
            while !Path::new(&file).exists() && Instant::now() < limit {
                thread::sleep(Duration::from_millis(20));
            }
            exit(0);
        }
        let Some(code) = env::var_os(CODE) else {
            return;
        };
        if let Some(file) = env::var_os(LEFT) {
            // Con la salida de errores de este, que es la tubería.
            program().env(HOLD, file).spawn().unwrap();
        }
        eprintln!("{}", env::var(SAY).unwrap());
        exit(code.to_str().unwrap().parse().unwrap());
    }

    fn try_it(said: &str, code: i32) -> (Result<(), String>, String) {
        let mut command = program();
        command.env(SAY, said).env(CODE, code.to_string());
        let screen = Screen::default();
        let result = run(command, "cargo nextest run", screen.clone());
        let shown = String::from_utf8(screen.0.lock().unwrap().clone()).unwrap();
        (result, shown)
    }

    #[test]
    fn solo_vale_si_acaba_bien_y_los_ha_pasado_todos() {
        let (result, shown) = try_it(&format!("        PASS uno\n{ALL}"), 0);
        assert_eq!(result, Ok(()));
        assert!(
            shown.contains("PASS uno\n") && shown.contains(ALL),
            "{shown}"
        );

        // Lo que pasó: muerto a la mitad, y con un 0.
        let (result, shown) = try_it("        PASS uno\n        PASS dos", 0);
        let error = result.unwrap_err();
        assert!(error.contains("algo lo ha cortado"), "{error}");
        assert!(shown.contains("PASS dos"), "{shown}");

        let cut = ALL.replace("] 3097 ", "] 2685/3097 ");
        let error = try_it(&cut, 0).0.unwrap_err();
        assert!(error.contains("solo ha pasado 2685/3097 tests"), "{error}");

        // Un resumen de antes no vale por el último.
        let error = try_it(&format!("{ALL}\n{cut}"), 0).0.unwrap_err();
        assert!(error.contains("2685/3097"), "{error}");

        let error = try_it(ALL, 100).0.unwrap_err();
        assert!(
            error.contains("falló (") && error.contains("100"),
            "{error}"
        );
    }

    /// Un test puede dejar algo en marcha con la tubería abierta. Sin límite, `check` se
    /// quedaría esperándolo.
    #[test]
    fn no_espera_a_lo_que_un_test_haya_dejado_en_marcha() {
        let folder = TempFolder::new("nextest-run-suelto");
        let end = folder.path().join("fin");
        for code in ["0", "100"] {
            let mut command = program();
            command.env(SAY, ALL).env(CODE, code).env(LEFT, &end);
            let started = Instant::now();
            let result = run(command, "cargo nextest run", Screen::default());
            assert!(started.elapsed() < Duration::from_secs(40), "{result:?}");
            assert_eq!(result.is_ok(), code == "0", "{result:?}");
        }
        std::fs::write(end, "").unwrap();
    }
}
