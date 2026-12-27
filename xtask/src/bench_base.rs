//! La base de `cargo xtask bench --quick` (ver `bench.rs`): leer lo que cuenta
//! cachegrind, leer y escribir `bench/base-quick.json` y comparar. Aquí no se
//! lanza nada, así que se prueba igual en los tres sistemas.
//!
//! El archivo lleva dos listas, ordenadas por nombre y con un dato por línea:
//! `instructions`, las instrucciones de la pasada pequeña de cada benchmark, y
//! `environment`, con qué se contaron. Lo escribe el comando y no se edita a
//! mano: otra forma de escribir lo mismo se rechaza.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// Dónde está, contado desde la raíz del repositorio.
pub const FILE: &str = "bench/base-quick.json";

/// Cuánto puede subir un benchmark sin que sea un fallo, en tanto por ciento.
/// La misma cifra decide qué bajada se avisa.
///
/// El recuento se repite casi igual de una vez a otra, así que el margen no es
/// para el ruido de medir, sino para lo que mueve un poco las instrucciones sin
/// que el programa sea más lento: otra glibc del runner, o que el compilador
/// decida distinto en una función que nadie ha tocado. Y no puede ser mayor:
/// en algún benchmark solo el 75 % del trabajo es lo que se vigila (nota 0004,
/// paquete P19, punto 9), y ahí un 2 % del total ya es un 2,7 % de lo vigilado.
/// Las subidas pequeñas no se pierden: se suman, porque la base no se mueve
/// sola. Se fijó antes de ver ningún recuento de Linux: si entre dos ejecuciones
/// del mismo commit se mueve más de unas décimas, hay que buscar por qué antes
/// de tocarla.
pub const THRESHOLD: u64 = 2;

/// El contenido de `bench/base-quick.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Base {
    /// Con qué se contó: versiones, CPU e hilos.
    pub environment: BTreeMap<String, String>,
    /// Las instrucciones de cada benchmark.
    pub instructions: BTreeMap<String, u64>,
}

impl Base {
    /// El archivo entero, con su salto final.
    pub fn render(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self)
            .map(|text| text + "\n")
            .map_err(|error| format!("no se pudo escribir la base: {error}"))
    }

    /// Lee el archivo, que tiene que estar tal como lo escribe [`Self::render`].
    /// Un nombre repetido, como el que deja una fusión de git mal resuelta, se
    /// leería sin aviso con el último valor.
    pub fn parse(text: &str) -> Result<Self, String> {
        let base: Self = serde_json::from_str(text)
            .map_err(|error| format!("{FILE} no se entiende: {error}"))?;
        if base.render()?.lines().eq(text.lines()) {
            Ok(base)
        } else {
            Err(format!(
                "{FILE} no está tal como lo escribe el comando (¿un nombre repetido?)"
            ))
        }
    }
}

/// Las instrucciones que dice un archivo de salida de cachegrind: la columna
/// `Ir` de su línea `summary:`. Con `--cache-sim=no` es la única que hay.
pub fn instructions(text: &str) -> Result<u64, String> {
    let line = |start: &str| text.lines().rev().find_map(|line| line.strip_prefix(start));
    let column = line("events:")
        .and_then(|events| events.split_whitespace().position(|event| event == "Ir"))
        .ok_or("la salida de cachegrind no dice que cuente instrucciones (`events: Ir`)")?;
    line("summary:")
        .and_then(|counts| counts.split_whitespace().nth(column)?.parse().ok())
        .filter(|count| *count > 0)
        .ok_or_else(|| "la salida de cachegrind no trae el total (`summary:`)".to_owned())
}

/// Cómo está un benchmark frente a la base.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Dentro del margen.
    Within,
    /// Sube más de [`THRESHOLD`]. Es un fallo.
    Up,
    /// Baja más de [`THRESHOLD`]. Se avisa.
    Down,
    /// No está en la base. Es un fallo.
    New,
    /// Está en la base y ya no existe. Es un fallo.
    Gone,
    /// No se pudo contar. El motivo lo dice quien lo ejecutó.
    Failed,
}

/// Un benchmark en la tabla.
#[derive(Debug, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    pub base: Option<u64>,
    pub now: Option<u64>,
    pub verdict: Verdict,
}

/// Compara lo contado, en su orden, con la base. Detrás van los que solo están
/// en ella.
pub fn compare(base: &BTreeMap<String, u64>, counts: &[(String, Option<u64>)]) -> Vec<Row> {
    let listed: BTreeSet<&String> = counts.iter().map(|(name, _)| name).collect();
    let now = counts.iter().map(|(name, now)| {
        let base = base.get(name).copied();
        let verdict = match (base, *now) {
            (_, None) => Verdict::Failed,
            (None, Some(_)) => Verdict::New,
            (Some(base), Some(now)) => verdict(base, now),
        };
        (name, base, *now, verdict)
    });
    let gone = base
        .iter()
        .filter(|(name, _)| !listed.contains(name))
        .map(|(name, base)| (name, Some(*base), None, Verdict::Gone));
    now.chain(gone)
        .map(|(name, base, now, verdict)| Row {
            name: name.clone(),
            base,
            now,
            verdict,
        })
        .collect()
}

/// Con enteros, para que justo en el borde no decida un redondeo: subir
/// exactamente [`THRESHOLD`] pasa.
fn verdict(base: u64, now: u64) -> Verdict {
    let (base, now, threshold) = (u128::from(base), u128::from(now), u128::from(THRESHOLD));
    if now * 100 > base * (100 + threshold) {
        Verdict::Up
    } else if now * 100 < base * (100 - threshold) {
        Verdict::Down
    } else {
        Verdict::Within
    }
}

impl Row {
    /// La diferencia con la base, si se puede calcular.
    fn change(&self) -> Option<String> {
        let (base, now) = (self.base? as f64, self.now? as f64);
        Some(format!("{:+.3} %", (now - base) * 100.0 / base))
    }

    fn line(&self) -> String {
        let number = |count: Option<u64>| count.map_or("-".to_owned(), |count| count.to_string());
        let note = match self.verdict {
            Verdict::Within => "",
            Verdict::Up => "SUBE",
            Verdict::Down => "baja",
            Verdict::New => "SIN BASE",
            Verdict::Gone => "YA NO EXISTE",
            Verdict::Failed => "FALLA",
        };
        let line = format!(
            "  {:<26}{:>14}{:>14}{:>13}  {note}",
            self.name,
            number(self.base),
            number(self.now),
            self.change().unwrap_or("-".to_owned()),
        );
        line.trim_end().to_owned()
    }
}

/// La tabla, una línea por benchmark.
pub fn table(rows: &[Row]) -> String {
    let head = format!(
        "  {:<26}{:>14}{:>14}{:>13}",
        "benchmark", "base", "ahora", "diferencia"
    );
    let lines = rows.iter().map(Row::line);
    std::iter::once(head)
        .chain(lines)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Los nombres de las filas con ese veredicto, cada uno con su diferencia si la
/// tiene. `None` si no hay ninguna.
fn named(rows: &[Row], verdict: Verdict) -> Option<String> {
    let names: Vec<String> = rows
        .iter()
        .filter(|row| row.verdict == verdict)
        .map(|row| match row.change() {
            Some(change) => format!("{} ({change})", row.name),
            None => row.name.clone(),
        })
        .collect();
    (!names.is_empty()).then(|| names.join(", "))
}

/// Lo que hace fallar la comparación, sin contar los que no se pudieron contar.
pub fn problems(rows: &[Row]) -> Vec<String> {
    [
        (Verdict::Up, format!("suben más de un {THRESHOLD} %")),
        (Verdict::New, "no están en la base".to_owned()),
        (Verdict::Gone, "están en la base y ya no existen".to_owned()),
    ]
    .into_iter()
    .filter_map(|(verdict, what)| Some(format!("{what}: {}", named(rows, verdict)?)))
    .collect()
}

/// El aviso de los que bajan mucho, si hay alguno.
pub fn improvements(rows: &[Row]) -> Option<String> {
    let names = named(rows, Verdict::Down)?;
    Some(format!(
        "Bajan más de un {THRESHOLD} %: {names}. No es un fallo, pero conviene actualizar la \
         base: si no, lo ganado se puede volver a perder sin que nada lo diga."
    ))
}

/// Con qué se ha contado, una cosa por línea, y qué decía la base si es otra.
/// `true` si algo no coincide: entonces una diferencia puede venir de ahí.
pub fn environment(
    base: &BTreeMap<String, String>,
    now: &BTreeMap<String, String>,
) -> (String, bool) {
    let names: BTreeSet<&String> = base.keys().chain(now.keys()).collect();
    let mut same = true;
    let lines: Vec<String> = names
        .into_iter()
        .map(|name| {
            let (was, is) = (base.get(name), now.get(name));
            let mut line = format!("  {name:<10}{}", is.map_or("-", String::as_str));
            if was != is {
                same = false;
                let was = was.map_or("no lo dice", String::as_str);
                line += &format!("   <- en la base: {was}");
            }
            line
        })
        .collect();
    (lines.join("\n"), !same)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La forma de lo que escribe la 3.22 con `--cache-sim=no`, recortado: sin
    /// líneas `desc:`, con las de cada archivo, función y línea, y el total.
    pub const OUTPUT: &str = "\
cmd: ./tg-bench --quick --json --name feed-ascii
events: Ir
fl=???
fn=(below main)
0 14
fn=memcpy
0 5120
fl=/rustc/0123/library/core/src/str/mod.rs
fn=core::str::from_utf8
1290 7
1301 1048576
summary: 1053717
";

    fn map(counts: &[(&str, u64)]) -> BTreeMap<String, u64> {
        let owned = |(name, count): &(&str, u64)| ((*name).to_owned(), *count);
        counts.iter().map(owned).collect()
    }

    fn counts(counts: &[(&str, Option<u64>)]) -> Vec<(String, Option<u64>)> {
        let owned = |(name, count): &(&str, Option<u64>)| ((*name).to_owned(), *count);
        counts.iter().map(owned).collect()
    }

    #[test]
    fn de_la_salida_de_cachegrind_sale_el_total_de_instrucciones() {
        assert_eq!(instructions(OUTPUT), Ok(1_053_717));
        // Con la simulación de caché, que en otras versiones viene encendida,
        // hay más columnas.
        let columns = "desc: I1 cache: 32768 B\ncmd: x\nevents: I1mr Ir ILmr\nsummary: 7 900 3\n";
        assert_eq!(instructions(columns), Ok(900));
        // Una salida cortada, vacía o que no cuenta instrucciones no vale.
        for text in [
            "",
            "events: Ir\nfn=a\n1 5\n",
            "events: Dr\nsummary: 5\n",
            "events: Ir\nsummary: 0\n",
            "events: Ir\nsummary:\n",
            "events: Ir\nsummary: -5\n",
            "summary: 5\n",
        ] {
            assert!(instructions(text).is_err(), "{text:?}");
        }
    }

    #[test]
    fn el_umbral_justo_pasa_y_una_instruccion_mas_no() {
        assert_eq!(THRESHOLD, 2);
        for (base, now, expected) in [
            (1000, 1000, Verdict::Within),
            (1000, 1020, Verdict::Within),
            (1000, 1021, Verdict::Up),
            (1000, 980, Verdict::Within),
            (1000, 979, Verdict::Down),
            // Sin redondeos con cifras como las de verdad: el 2 % de la
            // primera base no es entero.
            (123_456_789, 125_925_924, Verdict::Within),
            (123_456_789, 125_925_925, Verdict::Up),
            (u64::MAX, u64::MAX, Verdict::Within),
            (1, u64::MAX, Verdict::Up),
        ] {
            assert_eq!(verdict(base, now), expected, "{base} {now}");
        }
    }

    #[test]
    fn la_tabla_los_ensena_todos_y_dice_que_falla() {
        let base = map(&[
            ("igual", 1000),
            ("sube", 1000),
            ("baja", 1000),
            ("vieja", 5),
        ]);
        let rows = compare(
            &base,
            &counts(&[
                ("sube", Some(1100)),
                ("nueva", Some(7)),
                ("igual", Some(1001)),
                ("rota", None),
                ("baja", Some(500)),
            ]),
        );
        assert_eq!(
            table(&rows),
            "  benchmark                           base         ahora   diferencia
  sube                                1000          1100    +10.000 %  SUBE
  nueva                                  -             7            -  SIN BASE
  igual                               1000          1001     +0.100 %
  rota                                   -             -            -  FALLA
  baja                                1000           500    -50.000 %  baja
  vieja                                  5             -            -  YA NO EXISTE"
        );
        assert_eq!(
            problems(&rows),
            [
                "suben más de un 2 %: sube (+10.000 %)",
                "no están en la base: nueva",
                "están en la base y ya no existen: vieja",
            ]
        );
        let notice = improvements(&rows).unwrap();
        assert!(notice.starts_with("Bajan más de un 2 %: baja (-50.000 %). No es un fallo"));

        // Uno que está en la base y hoy no se pudo contar no es uno que sobra.
        let rows = compare(&map(&[("a", 1)]), &counts(&[("a", None)]));
        assert_eq!(rows[0].verdict, Verdict::Failed);
        assert_eq!((rows.len(), problems(&rows).len()), (1, 0));

        // Todo bien: sin fallos ni avisos.
        let rows = compare(&map(&[("a", 100)]), &counts(&[("a", Some(102))]));
        assert_eq!((problems(&rows), improvements(&rows)), (Vec::new(), None));
    }

    fn sample() -> Base {
        let text = |(name, value): (&str, &str)| (name.to_owned(), value.to_owned());
        Base {
            environment: [("valgrind", "valgrind-3.22.0"), ("glibc", "2.39")]
                .map(text)
                .into(),
            instructions: map(&[("b", 2), ("a", 1)]),
        }
    }

    #[test]
    fn el_archivo_se_escribe_con_un_dato_por_linea_y_se_vuelve_a_leer() {
        let text = sample().render().unwrap();
        assert_eq!(
            text,
            r#"{
  "environment": {
    "glibc": "2.39",
    "valgrind": "valgrind-3.22.0"
  },
  "instructions": {
    "a": 1,
    "b": 2
  }
}
"#
        );
        assert_eq!(Base::parse(&text), Ok(sample()));
        // Los finales de línea y el salto final no son contenido.
        assert_eq!(Base::parse(&text.replace('\n', "\r\n")), Ok(sample()));
        assert_eq!(Base::parse(text.trim_end()), Ok(sample()));
    }

    #[test]
    fn un_archivo_que_no_escribio_el_comando_se_rechaza() {
        let text = sample().render().unwrap();
        for (from, to) in [
            // Repetido, como en una fusión mal resuelta.
            ("\"a\": 1,", "\"a\": 9,\n    \"a\": 1,"),
            ("\"a\": 1,", "\"a\": \"1\","),
            ("\"a\": 1,", "\"a\": -1,"),
            // Con un hueco: tampoco lo escribió el comando.
            ("\"a\": 1,", ""),
            ("\"environment\"", "\"otra\""),
            ("}\n}", "},\n  \"otra\": 1\n}"),
        ] {
            assert!(text.contains(from), "{from}");
            let error = Base::parse(&text.replacen(from, to, 1)).unwrap_err();
            assert!(error.starts_with(FILE), "{from} -> {to}: {error}");
        }
    }

    /// Si el archivo no se entiende, que lo diga `check` en cualquier sistema,
    /// y no solo el paso de Linux. Que falte vale: aún no hay cifras.
    #[test]
    fn la_base_del_repositorio_se_entiende() {
        if let Ok(text) = std::fs::read_to_string(crate::workspace_root().join(FILE)) {
            assert!(!Base::parse(&text).unwrap().instructions.is_empty());
        }
    }

    #[test]
    fn se_dice_con_que_se_conto_y_que_ha_cambiado() {
        let was = sample().environment;
        assert_eq!(
            environment(&was, &was),
            (
                "  glibc     2.39\n  valgrind  valgrind-3.22.0".to_owned(),
                false
            )
        );
        let mut now = was.clone();
        now.insert("glibc".to_owned(), "2.41".to_owned());
        now.insert("rustc".to_owned(), "1.100.1".to_owned());
        now.remove("valgrind");
        let (text, differs) = environment(&was, &now);
        assert!(differs);
        assert_eq!(
            text,
            "  glibc     2.41   <- en la base: 2.39
  rustc     1.100.1   <- en la base: no lo dice
  valgrind  -   <- en la base: valgrind-3.22.0"
        );
    }
}
