//! Lo que `cargo xtask bench --full` guarda y enseña (ver `bench.rs`): la línea
//! de `bench/history.jsonl`, la comparación con la anterior y los topes del
//! presupuesto de rendimiento. Aquí no se lanza nada.
//!
//! La historia lleva una línea de JSON por ejecución ([`Entry`]) y va a git,
//! que es público: ni el nombre del equipo, ni la cuenta, ni ninguna ruta. De la
//! máquina solo lleva el sistema, la arquitectura, el modelo de la CPU y sus
//! hilos, sin los que las cifras no se pueden comparar.

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::native;

/// Dónde está, contado desde la raíz del repositorio.
pub const FILE: &str = "bench/history.jsonl";

/// Lo que se usa de cada línea que escribe `tg-bench --json`.
#[derive(Debug, Clone, Deserialize)]
pub struct Record {
    pub name: String,
    unit: String,
    better: Better,
    measure: Option<Figures>,
    pub error: Option<String>,
}

/// Qué valor es mejor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Better {
    Higher,
    Lower,
}

/// Lo medido de un benchmark, en su unidad. En los de latencia, el valor de cada
/// pasada es su percentil 99.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Figures {
    median: f64,
    best: f64,
    /// Todas las pasadas, en el orden en que se hicieron.
    passes: Vec<f64>,
    /// En los de latencia, las medianas de los percentiles 50 y 90.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    p50: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    p90: Option<f64>,
}

/// Una línea de la historia.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// El día, en hora universal: `2026-12-24`.
    pub date: String,
    pub commit: String,
    /// Si no había ningún cambio sin guardar en git.
    pub clean: bool,
    /// Como los escribe `std::env::consts`.
    pub os: String,
    pub arch: String,
    pub cpu: String,
    pub threads: usize,
    pub rustc: String,
    pub benches: BTreeMap<String, Measured>,
}

/// Lo que se guarda de un benchmark.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Measured {
    unit: String,
    #[serde(flatten)]
    figures: Figures,
}

impl Record {
    /// Lo medido, o por qué no hay nada.
    fn figures(&self) -> Result<&Figures, String> {
        match (&self.error, &self.measure) {
            (None, Some(figures)) => Ok(figures),
            (error, _) => Err(format!(
                "{}: {}",
                self.name,
                error.as_deref().unwrap_or("no trae ninguna medida")
            )),
        }
    }

    /// Una línea para quien espera.
    pub fn progress(&self) -> String {
        match self.figures() {
            Ok(figures) => {
                let percentiles = match (figures.p50, figures.p90) {
                    (Some(p50), Some(p90)) => {
                        format!(" (percentil 99; el 50, {p50:.2}; el 90, {p90:.2})")
                    }
                    _ => String::new(),
                };
                format!(
                    "  {:<26}{:>10.2} {:<5} mejor {:.2}{percentiles}",
                    self.name, figures.median, self.unit, figures.best
                )
            }
            Err(error) => format!("  FALLA {error}"),
        }
    }
}

/// Lo que se guarda de todos. Si uno solo falló, nada.
pub fn measured(records: &[Record]) -> Result<BTreeMap<String, Measured>, String> {
    if records.is_empty() {
        return Err("`tg-bench` no midió ninguno".to_owned());
    }
    let (good, bad): (Vec<_>, Vec<_>) = records
        .iter()
        .map(|record| (record, record.figures()))
        .partition(|(_, figures)| figures.is_ok());
    if !bad.is_empty() {
        let errors: Vec<String> = bad
            .into_iter()
            .filter_map(|(_, error)| error.err())
            .collect();
        return Err(errors.join("; "));
    }
    // Con tres decimales: los demás no dicen nada, y son la mitad de la línea.
    let round = |value: f64| (value * 1000.0).round() / 1000.0;
    let measured = good.into_iter().filter_map(|(record, figures)| {
        let figures = figures.ok()?;
        let measured = Measured {
            unit: record.unit.clone(),
            figures: Figures {
                median: round(figures.median),
                best: round(figures.best),
                passes: figures.passes.iter().copied().map(round).collect(),
                p50: figures.p50.map(round),
                p90: figures.p90.map(round),
            },
        };
        Some((record.name.clone(), measured))
    });
    Ok(measured.collect())
}

/// Lee la historia. Que no exista es que está vacía; una línea que no se
/// entiende es un error, y se mira antes de medir.
pub fn read(path: &Path) -> Result<Vec<Entry>, String> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => String::new(),
        Err(error) => return Err(format!("no se pudo leer {FILE}: {error}")),
    };
    text.lines()
        .zip(1..)
        .map(|(line, number)| {
            serde_json::from_str(line)
                .map_err(|error| format!("{FILE}, línea {number}: no se entiende: {error}"))
        })
        .collect()
}

/// Añade `entry` al final, en una sola línea. Se escribe el archivo entero al
/// lado y se cambia de golpe: o queda la línea completa o queda como estaba.
pub fn append(path: &Path, entry: &Entry) -> Result<(), String> {
    let failed = |error: String| format!("no se pudo escribir {FILE}: {error}");
    let line = serde_json::to_string(entry).map_err(|error| failed(error.to_string()))?;
    let mut text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => String::new(),
        Err(error) => return Err(failed(error.to_string())),
    };
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text = text + &line + "\n";
    let new = path.with_extension("jsonl.tmp");
    path.parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fs::write(&new, text))
        .map_err(|error| error.to_string())
        .and_then(|()| native::rename(&new, path))
        .map_err(|error| {
            let _ = fs::remove_file(&new);
            failed(error)
        })
}

/// La última línea del mismo sistema y la misma CPU que `entry`: con otra, la
/// diferencia no diría nada del programa.
pub fn previous<'a>(history: &'a [Entry], entry: &Entry) -> Option<&'a Entry> {
    let machine = |entry: &Entry| (entry.os.clone(), entry.arch.clone(), entry.cpu.clone());
    history
        .iter()
        .rev()
        .find(|before| machine(before) == machine(entry))
}

/// La tabla con las medianas de ahora y las de `before`, en el orden en que se
/// midieron.
pub fn comparison(
    records: &[Record],
    now: &BTreeMap<String, Measured>,
    before: Option<&Entry>,
) -> String {
    let mut lines = vec![match before {
        Some(before) => format!(
            "Comparado con la última línea de este sistema y esta CPU: {}, {}{}, {}.",
            before.date,
            before.commit.get(..10).unwrap_or(&before.commit),
            if before.clean { "" } else { " con cambios" },
            before.rustc,
        ),
        None => format!("En {FILE} no hay ninguna línea de este sistema y esta CPU."),
    }];
    lines.push(format!(
        "  {:<26}{:>6}{:>10}{:>10}{:>16}",
        "benchmark", "", "antes", "ahora", "diferencia"
    ));
    let before = before.map(|before| &before.benches);
    for record in records {
        let Some(now) = now.get(&record.name) else {
            continue;
        };
        // Con otra unidad es otra medida.
        let old = before
            .and_then(|before| before.get(&record.name))
            .filter(|old| old.unit == now.unit)
            .map(|old| old.figures.median);
        let median = now.figures.median;
        let (old_text, change) = match old {
            Some(old) => (
                format!("{old:.2}"),
                describe_change(old, median, record.better),
            ),
            None => ("-".to_owned(), "-".to_owned()),
        };
        lines.push(format!(
            "  {:<26}{:>6}{old_text:>10}{median:>10.2}{change:>16}",
            record.name, now.unit
        ));
    }
    if let Some(before) = before {
        let gone: Vec<&str> = before
            .keys()
            .filter(|name| !now.contains_key(*name))
            .map(String::as_str)
            .collect();
        if !gone.is_empty() {
            lines.push(format!("Estaban y ya no existen: {}.", gone.join(", ")));
        }
    }
    lines.join("\n")
}

/// Cuánto cambia, y si es a mejor o a peor: en unas unidades es bueno subir y
/// en otras, bajar.
fn describe_change(old: f64, now: f64, better: Better) -> String {
    // Con los decimales que se enseñan. El `+ 0.0` quita el signo al cero.
    let change = ((now - old) * 1000.0 / old).round() / 10.0 + 0.0;
    let sense = match (change > 0.0, change < 0.0, better) {
        (true, _, Better::Higher) | (_, true, Better::Lower) => " mejor",
        (true, _, Better::Lower) | (_, true, Better::Higher) => " peor",
        _ => "",
    };
    format!("{change:+.1} %{sense}")
}

/// Un tope del presupuesto (`docs/plan.md`, «Presupuesto de rendimiento») que se
/// mira en la mediana de un benchmark.
struct Cap {
    bench: &'static str,
    unit: &'static str,
    /// Lo mínimo si es mejor subir, y lo máximo si es mejor bajar.
    limit: f64,
    /// Si lo que se mide es solo una parte de lo que limita: no pasarse no es
    /// cumplirlo.
    partial: bool,
    /// De dónde sale.
    why: &'static str,
}

/// Lo que da alacritty con escáner de OSC en la carga mezclada (nota 0004,
/// «Caudal sin interfaz»), en MB/s. Se midió en una sola máquina, un Intel de 24
/// hilos con Windows x64, y en otra no es la misma referencia.
const ALACRITTY: f64 = 136.7;

/// 15 MB, que son 15 millones de bytes, en MiB.
const TERMINAL_MIB: f64 = 15e6 / (1 << 20) as f64;

/// Dos refrescos de una pantalla de 240 Hz, la más rápida de las que nombra el
/// presupuesto, en microsegundos. En una de 60 Hz son cuatro veces más.
const TWO_REFRESHES: f64 = 2e6 / 240.0;

/// El de «de bytes del PTY leídos a fotograma enviado».
const fn latency(bench: &'static str, why: &'static str) -> Cap {
    Cap {
        bench,
        unit: "us",
        limit: TWO_REFRESHES,
        partial: true,
        why,
    }
}

const QUIET: &str = "dos refrescos a 240 Hz, contados hasta el fotograma pintado: falta pintar";

/// Quien mira ahí pide el siguiente fotograma sin tardar nada, y una vista tiene
/// que pintar antes el que ya tiene (nota 0004, «Decisiones (2026-12-25), paquete
/// P19, segundo cambio», punto 3).
const FLOODED: &str = "dos refrescos a 240 Hz, contados hasta el fotograma pintado: falta pintar, \
                       que aquí cuenta hasta dos veces, y con eso no cabrá";

const CAPS: [Cap; 8] = [
    Cap {
        bench: "feed-mixed",
        unit: "MB/s",
        limit: 0.9 * ALACRITTY,
        partial: false,
        why: "0,9 veces los 136,7 MB/s de alacritty en S3",
    },
    Cap {
        bench: "memory-10k-ascii",
        unit: "MiB",
        limit: TERMINAL_MIB,
        partial: false,
        why: "15 MB por terminal",
    },
    Cap {
        bench: "memory-10k-mixed",
        unit: "MiB",
        limit: TERMINAL_MIB,
        partial: false,
        why: "15 MB por terminal",
    },
    latency("latency-echo", QUIET),
    latency("latency-screen-120x40", QUIET),
    latency("latency-screen-200x60", QUIET),
    latency("latency-echo-other-flood", QUIET),
    latency("latency-echo-own-flood", FLOODED),
];

/// Lo que el presupuesto pide y todavía no se mide, porque hay que hacerlo en la app.
pub const NOT_MEASURED: &str = "«cabe» no es «bien»: es que la parte medida, sin pintar nada, no se \
                                pasa del tope, que así todavía no está cumplido.\nSin medir, porque \
                                se hace en la app, y todavía no está: pintar el fotograma, que \
                                es lo que falta de bytes del PTY a fotograma; de tecla a píxel, la \
                                inundación de 100 MB, el arranque en frío, la memoria de la app y \
                                la CPU en reposo.";

/// Los topes que ya se pueden mirar, uno por línea, y los avisos: los que no se
/// cumplen y los que no se han podido mirar.
///
/// Pasarse es un aviso y no un fallo. La cifra se guarda igual, porque es la
/// que hace falta para decidir en una nota, que es lo que pide
/// `docs/plan-hito-1.md` (criterio 14); la referencia del caudal es de una sola
/// máquina; y con la máquina ocupada el caudal se hunde sin que el programa haya
/// cambiado (nota 0004, paquete P20, punto 7).
pub fn budget(records: &[Record], now: &BTreeMap<String, Measured>) -> (String, Vec<String>) {
    let mut lines = Vec::new();
    let mut warnings = Vec::new();
    for cap in CAPS {
        let record = records.iter().find(|record| record.name == cap.bench);
        let measured = now.get(cap.bench).filter(|now| now.unit == cap.unit);
        let (Some(record), Some(measured)) = (record, measured) else {
            warnings.push(format!(
                "no se pudo mirar un tope: ningún benchmark «{}» mide en {}",
                cap.bench, cap.unit
            ));
            continue;
        };
        let median = measured.figures.median;
        let (kept, bound) = match record.better {
            Better::Higher => (median >= cap.limit, "como poco"),
            Better::Lower => (median <= cap.limit, "como mucho"),
        };
        let line = format!(
            "{}: {median:.2} {}, y tiene que ser {bound} {:.2} ({})",
            cap.bench, cap.unit, cap.limit, cap.why
        );
        let verdict = match (kept, cap.partial) {
            (true, false) => "bien ",
            (true, true) => "cabe ",
            (false, _) => "FUERA",
        };
        lines.push(format!("  {verdict} {line}"));
        if !kept {
            warnings.push(line);
        }
    }
    (lines.join("\n"), warnings)
}

/// El día, en hora universal, de un momento en segundos desde 1970.
pub fn date(seconds: u64) -> String {
    let leap =
        |year: u64| year.is_multiple_of(4) && !year.is_multiple_of(100) || year.is_multiple_of(400);
    let (mut days, mut year) = (seconds / 86_400, 1970);
    loop {
        let length = if leap(year) { 366 } else { 365 };
        if days < length {
            break;
        }
        days -= length;
        year += 1;
    }
    let february = if leap(year) { 29 } else { 28 };
    let mut month = 1;
    for length in [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        if days < length {
            break;
        }
        days -= length;
        month += 1;
    }
    format!("{year:04}-{month:02}-{:02}", days + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempFolder;

    /// Una línea de `tg-bench --json`.
    fn record(name: &str, unit: &str, median: f64) -> Record {
        let better = if unit == "MB/s" { "higher" } else { "lower" };
        serde_json::from_value(serde_json::json!({
            "name": name,
            "mode": "measure",
            "unit": unit,
            "better": better,
            "work": {"bytes": 1},
            "measure": {"median": median, "best": median, "passes": [median, median]},
        }))
        .unwrap()
    }

    fn entry(records: &[Record], cpu: &str, date: &str) -> Entry {
        Entry {
            date: date.to_owned(),
            commit: "0123456789abcdef".to_owned(),
            clean: true,
            os: "windows".to_owned(),
            arch: "x86_64".to_owned(),
            cpu: cpu.to_owned(),
            threads: 24,
            rustc: "rustc 1.100.1".to_owned(),
            benches: measured(records).unwrap(),
        }
    }

    #[test]
    fn la_fecha_sale_de_los_segundos_desde_1970() {
        const DAY: u64 = 86_400;
        for (seconds, expected) in [
            (0, "1970-01-01"),
            (DAY - 1, "1970-01-01"),
            (DAY, "1970-01-02"),
            (59 * DAY, "1970-03-01"),
            (951_782_400, "2000-02-29"),
            (951_868_800, "2000-03-01"),
            (1_709_164_800, "2024-02-29"),
            (1_735_603_200, "2024-12-31"),
            (1_735_689_600, "2025-01-01"),
            (1_798_070_400, "2026-12-24"),
            (4_107_542_400, "2100-03-01"),
        ] {
            assert_eq!(date(seconds), expected, "{seconds}");
        }
    }

    #[test]
    fn cada_linea_lleva_lo_justo_y_se_anade_entera_al_final() {
        let folder = TempFolder::new("bench-historia");
        let path = folder.path().join("bench").join("history.jsonl");
        assert_eq!(read(&path), Ok(Vec::new()));

        let mut records = vec![record("feed-mixed", "MB/s", 237.123_456)];
        let first = entry(&records, "Una CPU", "2026-12-24");
        append(&path, &first).unwrap();
        // La línea entera, escrita otra vez: nada más de la máquina.
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            concat!(
                r#"{"date":"2026-12-24","commit":"0123456789abcdef","clean":true,"#,
                r#""os":"windows","arch":"x86_64","cpu":"Una CPU","threads":24,"#,
                r#""rustc":"rustc 1.100.1","benches":{"feed-mixed":{"unit":"MB/s","#,
                r#""median":237.123,"best":237.123,"passes":[237.123,237.123]}}}"#,
                "\n"
            )
        );

        // La segunda no toca la primera, aunque le falte el salto final.
        let text = fs::read_to_string(&path).unwrap();
        fs::write(&path, text.trim_end()).unwrap();
        records.push(record("memory-empty", "MiB", 2.0));
        let second = entry(&records, "Una CPU", "2026-12-25");
        append(&path, &second).unwrap();
        let after = fs::read_to_string(&path).unwrap();
        assert!(after.starts_with(&text) && after.ends_with("}\n"));
        assert_eq!(read(&path), Ok(vec![first, second]));
        // Ni rastro del archivo de paso.
        let files = fs::read_dir(path.parent().unwrap()).unwrap().count();
        assert_eq!(files, 1);

        // Una línea cortada se dice, con su número.
        fs::write(&path, after.trim_end().trim_end_matches('}')).unwrap();
        let error = read(&path).unwrap_err();
        assert!(
            error.starts_with("bench/history.jsonl, línea 2: "),
            "{error}"
        );
    }

    #[test]
    fn de_los_de_latencia_se_guardan_y_se_ensenan_los_tres_percentiles() {
        let mut echo = record("latency-echo", "us", 190.0);
        let old = entry(&[echo.clone()], "Una CPU", "2026-12-25");
        let figures = echo.measure.as_mut().unwrap();
        (figures.p50, figures.p90) = (Some(76.123_456), Some(91.9));
        assert_eq!(
            echo.progress(),
            "  latency-echo                  190.00 us    mejor 190.00 (percentil 99; el 50, 76.12; el 90, 91.90)"
        );
        let new = entry(&[echo], "Una CPU", "2026-12-25");
        let json = |entry: &Entry| serde_json::to_string(&entry.benches["latency-echo"]).unwrap();
        let common = r#"{"unit":"us","median":190.0,"best":190.0,"passes":[190.0,190.0]"#;
        assert_eq!(json(&old), format!("{common}}}"));
        assert_eq!(
            json(&new),
            format!("{common},\"p50\":76.123,\"p90\":91.9}}")
        );
        for entry in [old, new] {
            let line = serde_json::to_string(&entry).unwrap();
            assert_eq!(serde_json::from_str::<Entry>(&line).unwrap(), entry);
        }
    }

    #[test]
    fn si_no_se_puede_escribir_no_queda_nada_a_medias() {
        let folder = TempFolder::new("bench-historia-sin-escribir");
        // En el sitio del archivo hay una carpeta con algo dentro.
        let path = folder.path().join("history.jsonl");
        fs::create_dir_all(path.join("dentro")).unwrap();
        let entry = entry(&[record("a", "us", 1.0)], "x", "2026-12-24");
        let error = append(&path, &entry).unwrap_err();
        assert!(error.starts_with("no se pudo escribir bench/history.jsonl"));
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);

        // Si lo que no se puede escribir es el archivo de paso, la historia no
        // se toca: nunca se escribe directamente sobre ella.
        let path = folder.path().join("bench").join("history.jsonl");
        append(&path, &entry).unwrap();
        let before = fs::read_to_string(&path).unwrap();
        fs::create_dir(path.with_extension("jsonl.tmp")).unwrap();
        let error = append(&path, &entry).unwrap_err();
        assert!(error.starts_with("no se pudo escribir bench/history.jsonl"));
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
    }

    #[test]
    fn si_uno_falla_no_hay_nada_que_guardar() {
        let mut records = vec![record("a", "us", 1.0), record("b", "us", 1.0)];
        assert_eq!(measured(&records).unwrap().len(), 2);
        records[1].error = Some("no va".to_owned());
        assert_eq!(measured(&records), Err("b: no va".to_owned()));
        assert_eq!(records[1].progress(), "  FALLA b: no va");
        records[1].error = None;
        records[1].measure = None;
        assert_eq!(
            measured(&records),
            Err("b: no trae ninguna medida".to_owned())
        );
        assert!(measured(&[]).is_err());
    }

    #[test]
    fn se_compara_con_la_ultima_del_mismo_sistema_y_la_misma_cpu() {
        let records = [
            record("feed-mixed", "MB/s", 110.0),
            record("snapshot", "us", 11.0),
            record("igual", "us", 5.0),
            record("nuevo", "us", 1.0),
            record("otra-unidad", "us", 1.0),
        ];
        let old = [
            record("feed-mixed", "MB/s", 100.0),
            record("snapshot", "us", 10.0),
            record("igual", "us", 5.002),
            record("quitado", "us", 1.0),
            record("otra-unidad", "MiB", 1.0),
        ];
        let now = entry(&records, "A", "2026-12-24");
        let mut other_system = entry(&old, "A", "2026-12-04");
        other_system.os = "linux".to_owned();
        let mut other_arch = entry(&old, "A", "2026-12-05");
        other_arch.arch = "aarch64".to_owned();
        let history = [
            entry(&records, "A", "2026-12-01"),
            entry(&old, "A", "2026-12-02"),
            entry(&records, "B", "2026-12-03"),
            other_system,
            other_arch,
        ];
        let before = previous(&history, &now);
        assert_eq!(before, Some(&history[1]));
        assert_eq!(
            comparison(&records, &now.benches, before),
            "Comparado con la última línea de este sistema y esta CPU: 2026-12-02, 0123456789, rustc 1.100.1.
  benchmark                            antes     ahora      diferencia
  feed-mixed                  MB/s    100.00    110.00   +10.0 % mejor
  snapshot                      us     10.00     11.00    +10.0 % peor
  igual                         us      5.00      5.00          +0.0 %
  nuevo                         us         -      1.00               -
  otra-unidad                   us         -      1.00               -
Estaban y ya no existen: quitado."
        );
        assert_eq!(previous(&history[2..], &now), None);
        let alone = comparison(&records, &now.benches, None);
        assert!(alone.starts_with("En bench/history.jsonl no hay ninguna línea de este sistema"));
        assert_eq!(alone.lines().count(), 7);
    }

    #[test]
    fn los_topes_del_presupuesto_avisan_si_no_se_cumplen() {
        let budget = |mixed: f64, memory: f64, latency: f64| {
            let records = [
                record("feed-mixed", "MB/s", mixed),
                record("memory-10k-ascii", "MiB", memory),
                record("memory-10k-mixed", "MiB", 1.0),
                record("latency-echo", "us", 1.0),
                record("latency-screen-120x40", "us", 1.0),
                record("latency-screen-200x60", "us", 1.0),
                record("latency-echo-other-flood", "us", 1.0),
                record("latency-echo-own-flood", "us", latency),
            ];
            super::budget(&records, &measured(&records).unwrap())
        };
        // 0,9 veces 136,7 son 123,03; 15 MB son 14,305 MiB; y dos refrescos a
        // 240 Hz, 8333,3 us.
        let (text, warnings) = budget(123.04, 14.30, 8333.0);
        assert_eq!(warnings, Vec::<String>::new());
        assert_eq!(text.matches("bien ").count(), 3, "{text}");
        // Sin la parte de pintar, no pasarse no es cumplirlo.
        assert_eq!(text.matches("cabe ").count(), 5, "{text}");
        assert!(text.contains(
            "  cabe  latency-echo: 1.00 us, y tiene que ser como mucho 8333.33 (dos refrescos a 240 Hz, contados hasta el fotograma pintado: falta pintar)\n"
        ));
        // En su propia inundación, el fotograma espera también a que se pinte el
        // de antes.
        assert!(text.contains(
            "  cabe  latency-echo-own-flood: 8333.00 us, y tiene que ser como mucho 8333.33 (dos refrescos a 240 Hz, contados hasta el fotograma pintado: falta pintar, que aquí cuenta hasta dos veces, y con eso no cabrá)"
        ));
        assert!(text.contains("feed-mixed: 123.04 MB/s, y tiene que ser como poco 123.03 (0,9"));
        assert!(text.contains("memory-10k-ascii: 14.30 MiB, y tiene que ser como mucho 14.31 (15"));

        let (text, warnings) = budget(123.02, 14.31, 8334.0);
        assert_eq!(text.matches("FUERA").count(), 3, "{text}");
        assert_eq!(warnings.len(), 3);
        assert!(warnings[2].starts_with("latency-echo-own-flood: 8334.00"));
        assert!(
            warnings[0].starts_with("feed-mixed: 123.02"),
            "{warnings:?}"
        );
        assert!(
            warnings[1].starts_with("memory-10k-ascii: 14.31"),
            "{warnings:?}"
        );

        // Si el benchmark cambia de nombre o de unidad, se dice.
        let records = [record("feed-mixed", "us", 1.0)];
        let (text, warnings) = super::budget(&records, &measured(&records).unwrap());
        assert_eq!((text.as_str(), warnings.len()), ("", CAPS.len()));
        assert!(warnings[0].contains("ningún benchmark «feed-mixed» mide en MB/s"));
    }
}
