//! El binario `vt-suite` con los backends de este sistema. Solo se compila
//! con la feature `vt-suite`: `cargo xtask check` la enciende, y a mano es
//! `cargo nextest run -p tg-testkit --all-features`.

#[cfg(test)]
mod tests {
    use std::env::consts::{ARCH, OS};
    use std::fs;
    use std::path::PathBuf;
    use std::process::{Command, Output};

    /// Si este sistema tiene backend, con la misma lista que el test de
    /// `tg-vt-ghostty`: si la de `vt-suite` se equivoca, falla aquí.
    fn has_backend() -> bool {
        matches!((OS, ARCH), ("windows", "x86_64") | ("macos", "aarch64"))
            || ((OS, ARCH) == ("linux", "x86_64") && cfg!(target_env = "gnu"))
    }

    fn vt_suite(args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_vt-suite"))
            .args(args)
            .output()
            .unwrap()
    }

    fn text(bytes: &[u8]) -> String {
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    /// Una carpeta temporal propia de un test, que se borra al soltarla.
    struct Folder(PathBuf);

    impl Folder {
        fn new(label: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("tg-vt-suite-{}-{label}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn arg(&self) -> &str {
            self.0.to_str().unwrap()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Cuántas capturas hay en la carpeta de S4. Solo se cuentan los archivos.
    /// La ruta está escrita aquí y no se le pide a la biblioteca: si la de
    /// `vt-suite` se equivoca, diría «no ejecutado» y pasaría.
    fn real_captures() -> usize {
        let dir = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../spikes/s4-conpty/capturas"
        );
        fs::read_dir(dir).map_or(0, |entries| {
            let names = entries.map(|entry| entry.unwrap().file_name());
            names
                .filter(|name| name.to_string_lossy().ends_with(".bin"))
                .count()
        })
    }

    /// Es el único test de este crate que pasa capturas de verdad, así que si
    /// falla no enseña lo que escribió el programa: el informe sale limpio,
    /// pero lo que el backend escribiera por su cuenta podría ser parte de una
    /// captura. Si lo que falla es el corpus o una tabla, falla también el test
    /// de la captura inventada, que sí enseña el informe.
    #[test]
    fn el_corpus_las_tablas_y_las_capturas_que_haya_pasan() {
        let output = vt_suite(&[]);
        let files = real_captures();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let shown = if files == 0 {
            format!("{stdout}\n{}", String::from_utf8_lossy(&output.stderr))
        } else {
            format!(
                "código {:?}, {} bytes en la salida y {} en la de errores, que no se enseñan porque pueden llevar algo de una captura",
                output.status.code(),
                output.stdout.len(),
                output.stderr.len()
            )
        };
        assert!(output.stderr.is_empty(), "{shown}");
        if !has_backend() {
            assert_eq!(output.status.code(), Some(1), "{shown}");
            assert!(stdout.contains("no hay ningún backend"), "{shown}");
            return;
        }
        assert_eq!(output.status.code(), Some(0), "{shown}");
        let lines: Vec<&str> = stdout.lines().collect();
        assert_eq!(lines.len(), 5, "{shown}");
        // Estas dos se escriben antes de leer ninguna captura.
        assert_eq!(
            lines[0],
            "libghostty, corpus: 77 casos, 172 comprobaciones, 171 cumplidas, fallos conocidos: 1"
        );
        assert_eq!(
            lines[1],
            "libghostty, teclas y ratón: 15 tablas, 133 comprobaciones, 133 cumplidas, fallos conocidos: 0"
        );
        // Las capturas no están en git: en CI no se ejecutan.
        let captures = if files == 0 {
            "libghostty, capturas: no ejecutado: no hay capturas en ".to_owned()
        } else {
            format!("libghostty, capturas: {files} capturas, ")
        };
        assert!(lines[2].starts_with(&captures), "{files}; {shown}");
        // Las sesiones, que son de quien ejecuta esto, solo si se piden.
        assert!(
            lines[3] == "libghostty, sesiones: no ejecutado: se piden con --sessions",
            "{shown}"
        );
        assert!(lines[4] == "vt-suite: pasa", "{shown}");
    }

    #[test]
    fn con_una_captura_que_falla_o_sin_las_que_se_piden_el_codigo_es_1() {
        let folder = Folder::new("captures");
        let run = |expected: Option<i32>, line: &str| {
            let output = vt_suite(&["--captures", folder.arg()]);
            let stdout = text(&output.stdout);
            assert_eq!(output.status.code(), expected, "{stdout}");
            assert!(!has_backend() || stdout.contains(line), "{stdout}");
        };
        run(Some(1), "capturas: FALLA. No hay capturas en ");
        fs::write(folder.0.join("una.bin"), "hola\r\n").unwrap();
        let passes = i32::from(!has_backend());
        run(Some(passes), "capturas: 1 capturas, 6 bytes\n");
        fs::write(folder.0.join("otra.bin"), "").unwrap();
        run(Some(1), "\n- captura «otra.bin»: está vacía\n");
    }

    #[test]
    fn un_argumento_que_no_existe_es_un_error_de_uso() {
        for (args, problem) in [
            (&["--nada"][..], "no se entiende «--nada»"),
            (&["corpus"], "no se entiende «corpus»"),
            (&["--captures"], "a `--captures` le falta la carpeta"),
            (
                &["--captures", "a", "--captures", "b"],
                "`--captures` va una sola vez",
            ),
            (
                &["--sessions", "a", "--sessions", "b"],
                "`--sessions` va una sola vez",
            ),
            (&["--sessions", "a", "b"], "no se entiende «b»"),
            // Lo que empieza por un guion no es la carpeta.
            (&["--sessions", "a", "--nada"], "no se entiende «--nada»"),
        ] {
            let output = vt_suite(args);
            let stderr = text(&output.stderr);
            assert_eq!(output.status.code(), Some(2), "{args:?}: {stderr}");
            assert!(stderr.contains(problem), "{args:?}: {stderr}");
            assert!(stderr.contains("Uso: vt-suite"), "{args:?}: {stderr}");
            assert_eq!(text(&output.stdout), "", "{args:?}");
        }
    }

    #[test]
    fn la_ayuda_dice_los_codigos_de_salida() {
        let output = vt_suite(&["--help"]);
        assert_eq!(output.status.code(), Some(0));
        let stdout = text(&output.stdout);
        for part in ["Uso: vt-suite", "--captures", "--sessions", "0", "1", "2"] {
            assert!(stdout.contains(part), "falta «{part}» en {stdout}");
        }
    }
}
