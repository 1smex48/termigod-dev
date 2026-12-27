//! `tg-bench`: ejecuta los benchmarks de la biblioteca `tg_bench` y escribe lo
//! que sale. Aquí solo están los argumentos y la salida.

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use tg_bench::{Bench, Better, Mode, Pick, Record, child, run, select};

const HELP: &str = "\
Uso: tg-bench [--list] [--quick | --passes N] [--json]
              [--name NOMBRE]... [--filter TROZO]...

Mide el núcleo de terminal y lo que tarda en verse lo que escribe un programa.
Compílalo con `--release`. Cada pasada de las que se miden es un proceso nuevo:
las cifras no dependen de cuáles se elijan. La cifra de los de latencia es el
percentil 99 de cada pasada.

  --list           Enseña los benchmarks elegidos y no ejecuta ninguno.
  --quick          Una sola pasada con una entrada pequeña, sin medir nada, que
                   hace siempre lo mismo. Sin esta opción, mide.
  --passes N       Cuántas pasadas al medir. Son 5 si no se dice.
  --json           Una línea de JSON por benchmark, para otros programas.
  --name NOMBRE    Solo el benchmark que se llama así.
  --filter TROZO   Solo los que llevan ese trozo en el nombre.
  --help           Esta ayuda.

`--name` y `--filter` se pueden repetir. Sin ninguno, van todos.

Código de salida:
  0  Todo ha ido bien.
  1  Algún benchmark ha fallado, o no se puede escribir el resultado.
  2  Los argumentos no valen, o piden un benchmark que no existe.
";

/// Las pasadas al medir, las de S3.
const PASSES: usize = 5;

/// Lo que se pide en la línea de órdenes.
#[derive(Default)]
struct Request {
    help: bool,
    list: bool,
    json: bool,
    quick: bool,
    passes: Option<usize>,
    picks: Vec<Pick>,
    /// Lo pone `tg-bench` al lanzarse a sí mismo para medir una pasada.
    child: Option<String>,
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Request, String> {
    let mut request = Request::default();
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("a `{arg}` le falta su valor"));
        match arg.as_str() {
            "--help" => request.help = true,
            "--list" => request.list = true,
            "--json" => request.json = true,
            "--quick" => request.quick = true,
            "--passes" => {
                let text = value()?;
                let passes = text.parse().ok().filter(|passes| *passes > 0);
                let passes = passes.ok_or(format!("«{text}» no es un número de pasadas"))?;
                request.passes = Some(passes);
            }
            "--name" => request.picks.push(Pick::Name(value()?)),
            "--filter" => request.picks.push(Pick::Filter(value()?)),
            "--child" => request.child = Some(value()?),
            _ => return Err(format!("no se entiende «{arg}»")),
        }
    }
    if request.quick && request.passes.is_some() {
        return Err("`--quick` es una sola pasada: no va con `--passes`".to_owned());
    }
    Ok(request)
}

/// Cómo se ejecuta lo que se pide.
fn mode(request: &Request) -> Mode {
    if request.quick {
        Mode::Quick
    } else {
        Mode::Measure {
            passes: request.passes.unwrap_or(PASSES),
        }
    }
}

/// Una línea de la lista en JSON: lo que un programa necesita para lanzar cada
/// benchmark por su nombre.
fn list_json(bench: &Bench) -> serde_json::Value {
    serde_json::json!({
        "name": bench.name,
        "what": bench.what,
        "unit": bench.unit(),
        "better": bench.unit().better(),
        "counted": bench.counted(),
    })
}

/// Un resultado, para una persona.
fn describe(record: &Record) -> String {
    let name = &record.name;
    if let Some(error) = &record.error {
        return format!("{name:<24} FALLA: {error}");
    }
    if let Some(measure) = &record.measure {
        let better = match record.better {
            Better::Higher => "más es mejor",
            Better::Lower => "menos es mejor",
        };
        let percentiles = match (measure.p50, measure.p90) {
            (Some(p50), Some(p90)) => format!("; percentil 99; el 50, {p50:.2}; el 90, {p90:.2}"),
            _ => String::new(),
        };
        return format!(
            "{name:<24} {:>9.2} {:<4}  mejor {:>9.2}  ({} pasadas; {better}{percentiles})",
            measure.median,
            record.unit.label(),
            measure.best,
            measure.passes.len()
        );
    }
    let work = record.work.clone().unwrap_or_default();
    format!(
        "{name:<24} bien: {} bytes, {} fotogramas, {} líneas, huella {}",
        work.bytes, work.frames, work.lines, work.digest
    )
}

/// Lista o ejecuta lo pedido, y devuelve si todo ha ido bien.
fn answer(request: &Request, chosen: &[&Bench], out: &mut impl Write) -> io::Result<bool> {
    if request.list {
        for bench in chosen {
            if request.json {
                writeln!(out, "{}", list_json(bench))?;
            } else {
                let unit = bench.unit().label();
                writeln!(out, "{:<24} {unit:<4}  {}", bench.name, bench.what)?;
            }
        }
        return Ok(true);
    }
    let mode = mode(request);
    // La pasada pequeña no lanza nada: ni siquiera pregunta dónde está.
    let mut exe = PathBuf::new();
    if mode != Mode::Quick {
        exe = std::env::current_exe()?;
        if cfg!(debug_assertions) {
            eprintln!("tg-bench: compilado sin optimizar; estas cifras no valen. Usa `--release`");
        }
    }
    let mut all_well = true;
    for bench in chosen {
        let record = run(bench, mode, &exe);
        all_well &= record.error.is_none();
        if request.json {
            writeln!(out, "{}", serde_json::to_string(&record)?)?;
        } else {
            writeln!(out, "{}", describe(&record))?;
        }
    }
    Ok(all_well)
}

/// Hace lo que piden `args` y devuelve el código de salida. Un error es que no
/// se puede escribir en `out`.
fn respond(args: impl Iterator<Item = String>, out: &mut impl Write) -> io::Result<u8> {
    let request = match parse(args) {
        Ok(request) => request,
        Err(problem) => return Ok(usage(&problem)),
    };
    if request.help {
        write!(out, "{HELP}")?;
        return Ok(0);
    }
    if let Some(name) = &request.child {
        // El fallo va por la salida, que es por donde escucha quien mide.
        return match child(name) {
            Ok(()) => Ok(0),
            Err(error) => writeln!(out, "{error}").map(|()| 1),
        };
    }
    match select(&request.picks) {
        Ok(chosen) => answer(&request, &chosen, out).map(|all_well| u8::from(!all_well)),
        Err(problem) => Ok(usage(&format!(
            "{problem}. `tg-bench --list` los enseña todos"
        ))),
    }
}

fn main() -> ExitCode {
    let args = std::env::args_os().skip(1);
    let args = args.map(|arg| arg.to_string_lossy().into_owned());
    match respond(args, &mut io::stdout()) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("tg-bench: no se puede escribir el resultado: {error}");
            ExitCode::from(1)
        }
    }
}

fn usage(problem: &str) -> u8 {
    eprint!("tg-bench: {problem}\n\n{HELP}");
    2
}

#[cfg(test)]
mod tests {
    use tg_bench::{Measure, Unit};

    use super::*;

    #[test]
    fn mide_cinco_pasadas_si_no_se_dice_otra_cosa() {
        let mode = |args: &[&str]| {
            let args = args.iter().map(|arg| (*arg).to_owned());
            mode(&parse(args).unwrap_or_default())
        };
        assert_eq!(mode(&[]), Mode::Measure { passes: 5 });
        assert_eq!(mode(&["--json"]), Mode::Measure { passes: 5 });
        assert_eq!(mode(&["--passes", "3"]), Mode::Measure { passes: 3 });
        assert_eq!(mode(&["--quick"]), Mode::Quick);
    }

    #[test]
    fn el_texto_dice_la_mediana_y_la_mejor_cada_una_en_su_sitio() {
        let mut record = Record {
            name: "feed-ascii".to_owned(),
            mode: "measure".to_owned(),
            unit: Unit::MegabytesPerSecond,
            better: Better::Higher,
            work: None,
            measure: Some(Measure {
                median: 2.0,
                best: 30.5,
                passes: vec![1.0, 2.0, 30.5],
                p50: None,
                p90: None,
            }),
            error: None,
        };
        assert_eq!(
            describe(&record),
            "feed-ascii                    2.00 MB/s  mejor     30.50  (3 pasadas; más es mejor)"
        );
        record.unit = Unit::Microseconds;
        record.better = Better::Lower;
        assert_eq!(
            describe(&record),
            "feed-ascii                    2.00 us    mejor     30.50  (3 pasadas; menos es mejor)"
        );
        if let Some(measure) = &mut record.measure {
            (measure.p50, measure.p90) = (Some(0.5), Some(1.25));
        }
        assert_eq!(
            describe(&record),
            "feed-ascii                    2.00 us    mejor     30.50  (3 pasadas; menos es mejor; percentil 99; el 50, 0.50; el 90, 1.25)"
        );
        record.error = Some("no va".to_owned());
        assert_eq!(describe(&record), "feed-ascii               FALLA: no va");
    }
}
