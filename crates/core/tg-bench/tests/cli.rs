//! El binario `tg-bench`, como lo lanzará `cargo xtask bench`.

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::process::{Command, Output};
    use std::time::{Duration, Instant};

    use serde_json::Value;
    use tg_bench::{Record, benches};

    fn tg_bench(args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_tg-bench"))
            .args(args)
            .output()
            .unwrap()
    }

    /// La salida, si el código es `code`.
    fn stdout(args: &[&str], code: i32) -> String {
        let output = tg_bench(args);
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        assert_eq!(output.status.code(), Some(code), "{args:?}: {stderr}");
        String::from_utf8(output.stdout).unwrap()
    }

    #[test]
    fn la_lista_los_ensena_todos_y_en_json_uno_por_linea() {
        let text = stdout(&["--list"], 0);
        let json = stdout(&["--list", "--json"], 0);
        assert_eq!(text.lines().count(), benches().len());
        assert_eq!(json.lines().count(), benches().len());
        for ((bench, line), json) in benches().iter().zip(text.lines()).zip(json.lines()) {
            assert!(line.starts_with(bench.name), "{line}");
            assert!(line.ends_with(bench.what), "{line}");
            let value: Value = serde_json::from_str(json).unwrap();
            let unit = serde_json::to_value(bench.unit()).unwrap();
            assert_eq!(value["name"], bench.name);
            assert_eq!(value["what"], bench.what);
            assert_eq!(value["unit"], unit);
            let better = serde_json::to_value(bench.unit().better()).unwrap();
            assert_eq!(value["better"], better);
            assert_eq!(value["counted"], bench.counted());
        }
    }

    /// Dos procesos distintos escriben lo mismo, byte a byte: el mismo trabajo
    /// y la misma huella de lo que queda en la pantalla, en todos.
    #[test]
    fn la_pasada_pequena_hace_siempre_lo_mismo_y_lo_dice_en_json() {
        let first = stdout(&["--quick", "--json"], 0);
        assert_eq!(first, stdout(&["--quick", "--json"], 0));
        let records: Vec<Record> = first
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let names: Vec<&str> = records.iter().map(|record| &*record.name).collect();
        let expected: Vec<&str> = benches().iter().map(|bench| bench.name).collect();
        assert_eq!(names, expected);
        for record in &records {
            assert_eq!(record.mode, "quick", "{}", record.name);
            assert_eq!(record.error, None, "{}", record.name);
            assert_eq!(record.measure, None, "{}", record.name);
            assert_eq!(record.work.as_ref().unwrap().digest.len(), 16);
        }
    }

    #[test]
    fn uno_solo_por_su_nombre_hace_lo_mismo_que_con_los_demas() {
        let all = stdout(&["--quick", "--json", "--filter", "snapshot"], 0);
        assert_eq!(all.lines().count(), 6);
        let one = stdout(&["--quick", "--json", "--name", "snapshot-fresh-120x40"], 0);
        assert_eq!(one.lines().count(), 1);
        assert!(all.contains(&one), "{one}");
        // Para una persona, el nombre y que ha ido bien.
        let output = tg_bench(&["--quick", "--name", "memory-empty"]);
        assert_eq!(output.status.code(), Some(0));
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.starts_with("memory-empty "), "{text}");
        assert!(text.contains(" bien: 0 bytes"), "{text}");
        // Sin avisos: lo de compilar con `--release` es para medir.
        assert!(output.stderr.is_empty());
    }

    /// Un benchmark de los que se miden con el reloj, de principio a fin: dos
    /// pasadas, cada una en su proceso.
    #[test]
    fn al_medir_salen_tantos_valores_como_pasadas() {
        let args = [
            "--json",
            "--passes",
            "2",
            "--name",
            "snapshot-partial-120x40",
        ];
        let output = tg_bench(&args);
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(0), "{stderr}");
        // Sin optimizar, las cifras no valen, y se dice una vez.
        let warnings = stderr.matches("sin optimizar").count();
        assert_eq!(warnings, usize::from(cfg!(debug_assertions)), "{stderr}");

        let record: Record = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!((&*record.mode, record.error), ("measure", None));
        assert_eq!(record.work.unwrap().frames, 10_000);
        let measure = record.measure.unwrap();
        assert_eq!(measure.passes.len(), 2);
        assert!(measure.passes.iter().all(|micros| *micros > 0.0));
        assert!(measure.best <= measure.median);
    }

    /// La única pasada de medir de latencia de los tests: la pequeña, que es la de
    /// los demás y la del CI, no lleva reloj, y sin esto `cargo xtask bench
    /// --full` se podría romper sin que fallara nada.
    ///
    /// Dura unos cinco segundos, y casi todo es callar: 20 ms antes de cada uno de
    /// los 221 pasos. Por eso se mira también cuánto ha tardado.
    #[test]
    fn de_la_latencia_se_miden_los_tres_percentiles_de_una_pasada_entera() {
        let start = Instant::now();
        let line = stdout(&["--json", "--passes", "1", "--name", "latency-echo"], 0);
        let spent = start.elapsed();
        assert!(spent >= Duration::from_millis(221 * 20), "{spent:?}");
        let record: Record = serde_json::from_str(&line).unwrap();
        assert_eq!((&*record.mode, record.error), ("measure", None));
        let work = record.work.unwrap();
        assert_eq!((work.frames, work.rows), (200, 200));
        let measure = record.measure.unwrap();
        assert_eq!(measure.passes, [measure.median]);
        let (p50, p90) = (measure.p50.unwrap(), measure.p90.unwrap());
        assert!(0.0 < p50 && p50 <= p90 && p90 <= measure.median, "{line}");
    }

    /// Las únicas medidas de memoria de los tests, con el proceso aparte y con
    /// el programa del sistema que la lee.
    #[test]
    fn la_memoria_se_mide_en_un_proceso_aparte() {
        for (name, lines, mib) in [
            // En Windows, la memoria privada, que se repite de una vez a otra:
            // el margen es estrecho para que no pasen el conjunto de trabajo
            // (1,0 en el vacío) ni la entrada, que es otro MiB. En Linux y
            // macOS es la residente.
            (
                "memory-empty",
                40,
                if cfg!(windows) { 1.7..2.6 } else { 0.0..20.0 },
            ),
            (
                "memory-10k-ascii",
                10_040,
                if cfg!(windows) { 10.9..11.9 } else { 5.0..40.0 },
            ),
        ] {
            let line = stdout(&["--json", "--passes", "1", "--name", name], 0);
            let record: Record = serde_json::from_str(&line).unwrap();
            assert_eq!((&*record.mode, record.error), ("measure", None));
            assert_eq!(record.work.unwrap().lines, lines);
            let measure = record.measure.unwrap();
            assert_eq!(measure.passes, [measure.median]);
            assert!(
                mib.contains(&measure.median),
                "{name}: {} MiB",
                measure.median
            );
        }
    }

    #[test]
    fn lo_que_no_existe_o_no_se_entiende_es_un_error_y_no_ejecuta_nada() {
        for (args, problem) in [
            (
                &["--name", "nada"][..],
                "no hay ningún benchmark que se llame «nada»",
            ),
            (
                &["--name", "feed"],
                "no hay ningún benchmark que se llame «feed»",
            ),
            (
                &["--quick", "--name", "feed-ascii", "--name", "nada"],
                "no hay ningún benchmark que se llame «nada»",
            ),
            (
                &["--list", "--filter", "nada"],
                "ningún benchmark lleva «nada» en el nombre",
            ),
            // Un guion con la variable sin poner no los mide todos.
            (&["--filter", ""], "un trozo vacío no elige ninguno"),
            (&["feed-ascii"], "no se entiende «feed-ascii»"),
            (&["--name"], "a `--name` le falta su valor"),
            (&["--passes", "0"], "«0» no es un número de pasadas"),
            (
                &["--quick", "--passes", "2"],
                "`--quick` es una sola pasada",
            ),
        ] {
            let output = tg_bench(args);
            let stderr = String::from_utf8(output.stderr).unwrap();
            assert_eq!(output.status.code(), Some(2), "{args:?}: {stderr}");
            assert!(stderr.contains(problem), "{args:?}: {stderr}");
            assert!(stderr.contains("Uso: tg-bench"), "{args:?}: {stderr}");
            assert!(output.stdout.is_empty(), "{args:?}");
        }
    }

    /// Los de memoria se pueden hacer fallar desde fuera: sin el programa del
    /// sistema que la lee. El que va detrás se ejecuta igual.
    #[test]
    fn un_benchmark_que_falla_acaba_con_1_y_su_linea_dice_por_que() {
        let output = Command::new(env!("CARGO_BIN_EXE_tg-bench"))
            .args(["--json", "--passes", "1", "--filter", "memory-1"])
            .env("PATH", "no-existe")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert_eq!(stdout.lines().count(), 4, "{stdout}");
        for line in stdout.lines() {
            let record: Record = serde_json::from_str(line).unwrap();
            assert!(record.error.unwrap().contains("no se pudo lanzar"));
            assert_eq!((record.work, record.measure), (None, None));
        }
    }

    /// Con el otro lado cerrado, como en `tg-bench --list | true`.
    #[test]
    fn si_no_puede_escribir_lo_dice_y_acaba_con_1() {
        for args in [
            &["--help"][..],
            &["--list"],
            &["--quick", "--json", "--name", "memory-empty"],
        ] {
            let (reader, writer) = std::io::pipe().unwrap();
            drop(reader);
            let output = Command::new(env!("CARGO_BIN_EXE_tg-bench"))
                .args(args)
                .stdout(writer)
                .output()
                .unwrap();
            let stderr = String::from_utf8(output.stderr).unwrap();
            assert_eq!(output.status.code(), Some(1), "{args:?}: {stderr}");
            assert!(
                stderr.contains("no se puede escribir"),
                "{args:?}: {stderr}"
            );
        }
    }

    /// Lo que falla en el proceso que se mide llega a quien lo lanzó.
    #[test]
    fn el_proceso_que_se_mide_dice_por_la_salida_que_ha_fallado() {
        let text = stdout(&["--child", "nada"], 1);
        assert_eq!(text.trim(), "no hay ningún benchmark que se llame «nada»");
    }

    #[test]
    fn la_ayuda_nombra_todas_las_opciones_y_los_codigos() {
        let help = stdout(&["--help"], 0);
        let options: BTreeSet<&str> = help
            .split(|ch: char| !(ch.is_ascii_lowercase() || ch == '-'))
            .filter(|word| word.starts_with("--"))
            .collect();
        let expected = [
            "--filter",
            "--help",
            "--json",
            "--list",
            "--name",
            "--passes",
            "--quick",
            "--release",
        ];
        assert!(options.iter().eq(expected.iter()), "{options:?}");
        for code in ["  0  ", "  1  ", "  2  "] {
            assert!(help.contains(code), "{help}");
        }
    }
}
