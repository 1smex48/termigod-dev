//! La entrada aleatoria larga, la de `vt-fuzz`, con el juguete.
//!
//! Quien vigila lanza el trabajo en otro proceso. Aquí ese otro proceso es este
//! mismo ejecutable, con el test [`trabajo`] y con lo que tiene que hacer en una
//! variable de entorno.

use std::cell::Cell;
use std::env;
use std::ffi::OsString;
use std::io;
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tg_testkit::{LongOp, LongRun, LongScript, Op, Until, long_script, watch_long, work_long};
use tg_vt::{GridSize, InputConfig, Scroll, TerminalBackend, TerminalOptions};

use crate::toy::{Flaw, toy_with_options};

/// Con ella, [`trabajo`] hace su parte: el nombre del núcleo y los argumentos de
/// la pasada.
const WORK_VAR: &str = "TG_TESTKIT_LONG_WORK";

type Backend = tg_vt::Result<Box<dyn TerminalBackend>>;

/// Los núcleos que usan estos tests, por su nombre.
fn backends(name: &str) -> impl FnMut(GridSize, TerminalOptions, InputConfig) -> Backend + use<> {
    let flaw = match name {
        "sano" | "aplazado" | "al-salir" => None,
        "pánico" | "cambiante" => Some(Flaw::PanicsOnStrayByte),
        "muerte" => Some(Flaw::DiesOnStrayByte),
        "cuelgue" => Some(Flaw::HangsOnStrayByte),
        _ => panic!("no hay ningún núcleo «{name}»"),
    };
    let (late, changes) = (name == "aplazado", name == "cambiante");
    let mut created = 0u64;
    move |size, options, input| {
        created += 1;
        // Como una corrupción de memoria: no depende de la semilla con la que
        // salta, sino de todo lo que hizo el proceso antes.
        if late && created > 40 {
            std::process::exit(86);
        }
        // Solo la primera vuelta del proceso, con sus tres primeros núcleos, dice qué le pasa.
        let flaw = if changes && created > 3 {
            Some(Flaw::DiesOnStrayByte)
        } else {
            flaw
        };
        toy_with_options(size, options, input, flaw)
    }
}

/// Lo que hace el otro proceso. Sin la variable, nada.
#[test]
fn trabajo() {
    let Some(work) = env::var_os(WORK_VAR) else {
        return;
    };
    let words: Vec<&str> = work.to_str().unwrap().split(' ').collect();
    let args: Vec<OsString> = words[1..].iter().map(OsString::from).collect();
    let run = LongRun::parse(&args).unwrap();
    work_long(&run, &mut backends(words[0]), &mut io::stdout()).unwrap();
    if words[0] == "al-salir" {
        std::process::exit(86);
    }
}

/// Vigila `run` con el núcleo `name`: si pasa, y lo que dice.
fn watch(name: &str, run: &LongRun) -> (bool, String) {
    let mut said = Vec::new();
    let mut command = |run: &LongRun| {
        let args: Vec<String> = run.args();
        let mut command = Command::new(env::current_exe().unwrap());
        command
            .args(["--exact", "long::trabajo", "--nocapture"])
            .env(WORK_VAR, format!("{name} {}", args.join(" ")));
        command
    };
    // Solo se espera de verdad con el que se cuelga: con los demás, un segundo podría
    // no bastar en una máquina cargada.
    let silence = Duration::from_secs(if name == "cuelgue" { 1 } else { 60 });
    let passed = watch_long(run, &mut command, silence, &mut said).unwrap();
    (passed, String::from_utf8(said).unwrap())
}

fn rounds(first_seed: u64, rounds: u64) -> LongRun {
    LongRun {
        first_seed,
        until: Until::Rounds(rounds),
    }
}

/// La pasada que pide la orden que hay en `said`, leída como la lee `vt-fuzz`.
fn command_in(said: &str) -> LongRun {
    let lines: Vec<&str> = said
        .lines()
        .filter_map(|line| line.trim().strip_prefix("cargo xtask vt-fuzz "))
        .collect();
    assert_eq!(lines.len(), 1, "{said}");
    let args: Vec<OsString> = lines[0].split(' ').map(OsString::from).collect();
    LongRun::parse(&args).unwrap()
}

/// Trabaja en este proceso, con el fallo `flaw` en uno de cada `every` núcleos, y
/// devuelve lo que se escribe.
fn work_here(run: &LongRun, flaw: Option<Flaw>, every: u64) -> (bool, String) {
    let mut created = 0u64;
    let mut new_backend = move |size, options, input| {
        created += 1;
        let flaw = flaw.filter(|_| created.is_multiple_of(every));
        toy_with_options(size, options, input, flaw)
    };
    let mut said = Vec::new();
    let passed = work_long(run, &mut new_backend, &mut said).unwrap();
    (passed, String::from_utf8(said).unwrap())
}

/// FNV-1a de 64 bits.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// Un fallo del CI de Linux se repite en Windows solo si la semilla da el mismo
/// guion en los dos.
#[test]
fn la_misma_semilla_da_el_mismo_guion_largo_en_todos_los_sistemas() {
    assert_eq!(long_script(7), long_script(7));
    assert_ne!(long_script(7), long_script(8));
    let scripts: Vec<LongScript> = (1_000..1_020).map(long_script).collect();
    let hash = fnv1a(&serde_json::to_vec(&scripts).unwrap());
    assert_eq!(hash, FINGERPRINT, "huella nueva: {hash:#018x}");
}

const FINGERPRINT: u64 = 0x9677_8ac1_6a98_ae86;

#[test]
fn los_guiones_largos_llevan_de_todo() {
    let mut counts = [0usize; 9];
    let mut histories = Vec::new();
    let mut pulls = [0usize; 2];
    for seed in 0..200 {
        let script = long_script(seed);
        histories.push(script.options.scrollback_lines);
        pulls[usize::from(script.options.resize_pulls_scrollback)] += 1;
        let mut before_was_feed = false;
        for op in &script.ops {
            let is_feed = matches!(op, LongOp::Op(Op::Feed(_)));
            let kind = match op {
                LongOp::Op(Op::Feed(bytes)) => {
                    counts[6] += usize::from(std::str::from_utf8(bytes).is_err());
                    counts[7] += usize::from(before_was_feed);
                    counts[8] += usize::from(bytes.len() == 1);
                    0
                }
                LongOp::Op(Op::Resize { .. }) => 1,
                LongOp::Op(Op::Checkpoint) => 2,
                LongOp::Op(Op::Tick(_) | Op::Input(_)) => 3,
                LongOp::Scroll(Scroll::By(_) | Scroll::To(_) | Scroll::Bottom)
                | LongOp::ScrollTo(_) => 4,
                LongOp::Read { .. } => 5,
            };
            counts[kind] += 1;
            before_was_feed = is_feed;
        }
    }
    for (what, count) in [
        "feed",
        "resize",
        "punto de comparación",
        "tick o entrada",
        "movimiento por el historial",
        "lectura de texto",
        "feed que no es UTF-8",
        "feed detrás de otro",
        "feed de un solo byte",
    ]
    .iter()
    .zip(counts)
    {
        assert!(count >= 500, "solo {count} de «{what}»");
    }
    histories.sort_unstable();
    histories.dedup();
    assert!(histories.len() >= 4, "{histories:?}");
    assert!(histories.contains(&0) && histories.contains(&10_000));
    assert!(pulls.iter().all(|count| *count > 50), "{pulls:?}");
}

#[test]
fn con_un_nucleo_sano_no_encuentra_nada_y_da_las_vueltas_que_se_piden() {
    let started = Instant::now();
    let (passed, said) = work_here(&rounds(500, 40), None, 1);
    assert!(passed, "{said}");
    for seed in 500..540 {
        assert_eq!(said.matches(&format!("@vuelta {seed}\n")).count(), 1);
    }
    assert!(!said.contains("@vuelta 540"), "{said}");
    eprintln!("40 vueltas con el juguete en {:?}", started.elapsed());
}

#[test]
fn con_un_tiempo_para_al_pasar_y_da_al_menos_una_vuelta() {
    for (time, most) in [(Duration::ZERO, 1), (Duration::from_millis(200), u64::MAX)] {
        let run = LongRun {
            first_seed: 9,
            until: Until::Time(time),
        };
        let started = Instant::now();
        let (passed, said) = work_here(&run, None, 1);
        assert!(passed, "{said}");
        assert!(started.elapsed() >= time);
        let rounds = said.matches("@vuelta ").count() as u64;
        assert!((1..=most).contains(&rounds), "{rounds} con {time:?}");
    }
}

/// Cada cosa que mira una vuelta larga y la corta no.
#[test]
fn lo_que_no_se_mueve_o_no_se_lee_igual_se_encuentra() {
    for (flaw, every, parts) in [
        (
            Flaw::ScrollIgnored,
            2,
            &["no pinta lo mismo que «paso a paso»"][..],
        ),
        (
            Flaw::ScrollByIgnored,
            2,
            &["no pinta lo mismo que «paso a paso»"],
        ),
        (
            Flaw::SpanLosesLastCell,
            2,
            &["el texto entre dos celdas de «"],
        ),
        (
            Flaw::TextLosesFirstLine,
            2,
            &["el texto de esas líneas de «", "el texto guardado de «"],
        ),
        // Los tres núcleos lo hacen igual de mal: lo ve el que junta los trozos.
        (Flaw::SplitUtf8Lost, 1, &["«juntando»"]),
        (Flaw::PanicsOnStrayByte, 1, &["entró en pánico"]),
    ] {
        let (passed, said) = work_here(&rounds(0, 300), Some(flaw), every);
        assert!(!passed, "{flaw:?} no se encuentra");
        let failure = said.lines().last().unwrap();
        assert!(failure.starts_with("@fallo \""), "{failure}");
        assert!(
            parts.iter().any(|part| failure.contains(part)),
            "{flaw:?}: {failure}"
        );
    }
}

/// Los tres núcleos de una vuelta se crean los primeros. Con el fallo solo en los de
/// después, lo ve quien pasa los primeros `feed` por el contrato.
#[test]
fn los_primeros_feed_de_cada_guion_pasan_tambien_por_el_contrato() {
    let mut found = 0;
    for seed in 0..20 {
        let mut created = 0u64;
        let mut new_backend = move |size, options, input| {
            created += 1;
            let flaw = (created > 3).then_some(Flaw::PartialOnlyLastFeed);
            toy_with_options(size, options, input, flaw)
        };
        let mut said = Vec::new();
        if !work_long(&rounds(seed, 1), &mut new_backend, &mut said).unwrap() {
            let said = String::from_utf8(said).unwrap();
            assert!(said.contains("@fallo \"con los primeros 12 feed"), "{said}");
            found += 1;
        }
    }
    assert!(found >= 10, "solo {found} de 20");
}

#[test]
fn si_todo_va_bien_dice_las_semillas_y_las_cuentas() {
    let (passed, said) = watch("sano", &rounds(77, 5));
    assert!(passed, "{said}");
    assert!(said.contains("desde la semilla 77"), "{said}");
    assert!(said.contains("vt-fuzz: pasa: 5 vueltas"), "{said}");
    assert!(!said.contains("cargo xtask"), "{said}");
}

/// Una memoria corrompida puede notarse solo al soltarla: haber dado todas las vueltas no
/// basta.
#[test]
fn acabar_mal_despues_de_todas_las_vueltas_es_un_fallo() {
    let (passed, said) = watch("al-salir", &rounds(40, 1));
    assert!(!passed, "{said}");
    assert!(said.contains("falla con la semilla 40,"), "{said}");
    assert!(said.contains("el proceso acabó"), "{said}");
}

/// Un fallo dice su semilla, y la orden que se da lo repite.
#[test]
fn la_orden_que_se_da_repite_el_fallo() {
    for (name, problem) in [
        ("pánico", "0x9c suelto"),
        // El proceso acaba sin decir nada, y se sabe por dónde iba.
        ("muerte", "el proceso acabó"),
    ] {
        let (passed, said) = watch(name, &rounds(0, 300));
        assert!(!passed, "{said}");
        assert!(said.contains("falla con la semilla "), "{said}");
        assert!(said.contains(problem), "{said}");
        assert!(said.contains("Repetida sola, falla igual"), "{said}");

        let run = command_in(&said);
        assert_eq!(run.until, Until::Rounds(1));
        let seed = format!("falla con la semilla {},", run.first_seed);
        assert!(said.contains(&seed), "{said}");
        let (passed, again) = watch(name, &run);
        assert!(!passed, "{again}");
        assert!(again.contains(&seed), "{again}");
        assert!(again.contains(problem), "{again}");
        // Ya es la vuelta sola: no hace falta repetirla otra vez.
        assert!(!again.contains("Repetida sola"), "{again}");
        assert_eq!(command_in(&again), run);
    }
}

/// Como con un error de memoria, que no siempre se nota igual.
#[test]
fn si_repetida_sola_falla_de_otra_forma_dice_las_dos() {
    let (passed, said) = watch("cambiante", &rounds(0, 300));
    assert!(!passed, "{said}");
    let (first, again) = said
        .split_once("Repetida sola, falla de otra forma:")
        .unwrap();
    assert!(first.contains("el proceso acabó"), "{said}");
    assert!(again.contains("0x9c suelto"), "{said}");
    assert_eq!(command_in(&said).until, Until::Rounds(1));
}

#[test]
fn si_el_fallo_viene_de_las_vueltas_de_antes_la_orden_las_repite_todas() {
    let (passed, said) = watch("aplazado", &rounds(300, 60));
    assert!(!passed, "{said}");
    assert!(said.contains("Repetida sola, no falla"), "{said}");
    let run = command_in(&said);
    assert_eq!(run.first_seed, 300);
    let Until::Rounds(count @ 2..) = run.until else {
        panic!("{said}");
    };
    let seed = format!("falla con la semilla {},", 299 + count);
    assert!(said.contains(&seed), "{said}");
    let (passed, again) = watch("aplazado", &run);
    assert!(!passed, "{again}");
    assert!(again.contains(&seed), "{again}");
}

#[test]
fn una_vuelta_que_no_acaba_se_para_y_se_dice_cual() {
    // La semilla se busca antes, con el mismo byte: así solo se espera una vez.
    let (_, said) = work_here(&rounds(0, 300), Some(Flaw::PanicsOnStrayByte), 1);
    let last = said.lines().rfind(|line| line.starts_with("@vuelta "));
    let seed: u64 = last.unwrap()["@vuelta ".len()..].parse().unwrap();
    let (passed, said) = watch("cuelgue", &rounds(seed, 1));
    assert!(!passed, "{said}");
    assert!(
        said.contains(&format!("falla con la semilla {seed},")),
        "{said}"
    );
    assert!(said.contains("sin acabar la vuelta"), "{said}");
    assert_eq!(command_in(&said), rounds(seed, 1));
}

#[test]
fn si_no_llega_a_empezar_no_se_inventa_una_semilla() {
    let asked = Cell::new(0);
    let mut said = Vec::new();
    let mut command = |_: &LongRun| {
        asked.set(asked.get() + 1);
        let mut command = Command::new(env::current_exe().unwrap());
        command.arg("--esto-no-existe");
        command
    };
    let run = rounds(5, 3);
    let passed = watch_long(&run, &mut command, Duration::from_secs(1), &mut said).unwrap();
    let said = String::from_utf8(said).unwrap();
    assert!(!passed, "{said}");
    assert!(said.contains("antes de la primera vuelta"), "{said}");
    assert!(!said.contains("falla con la semilla"), "{said}");
    assert_eq!(asked.get(), 1);
}

#[test]
fn los_argumentos_van_y_vuelven() {
    let parse = |line: &str| {
        let args: Vec<OsString> = line.split_whitespace().map(OsString::from).collect();
        LongRun::parse(&args)
    };
    for (line, first_seed, until) in [
        ("--seed 7", 7, Until::Rounds(1)),
        ("--seed 7 --rounds 20", 7, Until::Rounds(20)),
        ("--rounds 20 --seed 0", 0, Until::Rounds(20)),
        (
            "--seed 18446744073709551615 --minutes 30",
            u64::MAX,
            Until::Time(Duration::from_secs(1800)),
        ),
    ] {
        let run = parse(line).unwrap();
        assert_eq!(run, LongRun { first_seed, until }, "{line}");
        assert_eq!(parse(&run.args().join(" ")), Ok(run), "{line}");
    }
    // Sin semilla sale de la hora: ninguna noche repite las de otra.
    let now = || {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
    };
    let before = now();
    let first = parse("--minutes 1").unwrap().first_seed;
    assert!((before..=now()).contains(&(first / 1_000_000)), "{first}");

    for (line, problem) in [
        ("", "hace falta"),
        ("--seed", "a `--seed` le falta"),
        ("--rounds 0", "`--rounds` vale «0»"),
        ("--minutes 0", "`--minutes` vale «0»"),
        ("--minutes -1", "`--minutes` vale «-1»"),
        ("--seed uno", "`--seed` vale «uno»"),
        ("--rounds 1 --minutes 1", "o `--minutes` o `--rounds`"),
        ("--seed 1 --seed 2", "`--seed` va una sola vez"),
        ("--rounds 1 nada", "no se entiende «nada»"),
        // Más minutos de los que caben en un `Duration`.
        ("--minutes 18446744073709551615", "`--minutes` vale «"),
    ] {
        let error = parse(line).unwrap_err();
        assert!(error.contains(problem), "{line}: {error}");
    }
}
