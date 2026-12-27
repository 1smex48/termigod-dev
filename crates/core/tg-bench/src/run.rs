//! Ejecutar un benchmark: la pasada pequeña y las de medir.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::latency::{Latency, Percentiles, Plan};
use crate::list::Task;
use crate::memory::Reader;
use crate::record::{Measure, Record, Work};
use crate::terminal::{Clock, Feed, Frames, new_backend};
use crate::{Bench, Error, Result, Unit, child, memory};

/// Cómo se ejecuta un benchmark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Una sola pasada con la entrada pequeña, sin medir. Hace siempre lo
    /// mismo: no mira la hora ni lanza hilos ni procesos. La de los de latencia
    /// lanza hilos y mira la hora, no para medir sino para no esperar sin fin, y
    /// por eso no se cuenta ([`Bench::counted`]).
    Quick,
    /// Con la entrada grande y midiendo.
    Measure {
        /// Cuántas pasadas. Con ninguna, el benchmark falla.
        passes: usize,
    },
}

impl Mode {
    /// Como se escribe en el JSON.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Quick => "quick",
            Self::Measure { .. } => "measure",
        }
    }
}

/// El bloque de la carga al medir: el de S3.
const BLOCK: usize = 8 << 20;
/// El de la pasada pequeña, que se repite al menos 16 veces: generar la carga
/// pesa poco al lado de darla.
const QUICK_BLOCK: usize = 64 << 10;

/// Los fotogramas que se sacan sin medir antes de los que se miden. La pasada
/// pequeña no los saca.
///
/// Con la red contra el fotograma atrasado, los 2000 primeros de un proceso
/// cuestan en Windows hasta la mitad más: la memoria del estado de render nuevo
/// se devuelve al sistema y se vuelve a pedir en cada uno, hasta que el montón
/// se la queda. Lo que se mide es lo que cuesta después.
const WARM_UP: usize = 3000;

/// Cuánto hace una pasada.
#[derive(Debug, Clone, Copy)]
enum Size {
    /// La pequeña.
    Quick,
    /// Las de medir.
    Full,
}

/// Los bytes del bloque de la carga y los que se le dan al terminal.
const fn feed_bytes(feed: Feed, size: Size) -> (usize, usize) {
    match size {
        Size::Quick => (QUICK_BLOCK, feed.quick_total),
        Size::Full => (BLOCK, feed.total),
    }
}

/// Los fotogramas que se sacan sin medir y los que cuentan. S3 sacaba 300 al
/// medir; aquí son más, para que dure más lo que se mide.
const fn frame_counts(frames: Frames, size: Size) -> (usize, usize) {
    match (size, frames) {
        (Size::Quick, Frames::Full | Frames::Fresh) => (0, 100),
        (Size::Full, Frames::Full | Frames::Fresh) => (WARM_UP, 1000),
        // Cuesta unas veinte veces menos que los otros dos.
        (Size::Quick, Frames::Partial) => (0, 2000),
        (Size::Full, Frames::Partial) => (WARM_UP, 10_000),
    }
}

/// Lo que hace una pasada de los de latencia, que al medir dura unos cinco
/// segundos, y uno la de la inundación propia. Por qué estos valores, en la nota
/// 0004 («Decisiones (2026-12-25), paquete P19, segundo cambio», punto 4).
const fn latency_plan(size: Size) -> Plan {
    match size {
        Size::Quick => Plan {
            warm_up: 0,
            count: 20,
            pause: Duration::ZERO,
            flood: QUICK_BLOCK,
        },
        Size::Full => Plan {
            warm_up: 20,
            count: 200,
            pause: Duration::from_millis(20),
            flood: 512 << 10,
        },
    }
}

/// Ejecuta `bench` como dice `mode`. Un fallo sale en [`Record::error`].
///
/// `exe` es el binario `tg-bench`, que al medir se lanza otra vez en cada
/// pasada. La pasada pequeña no lo usa.
pub fn run(bench: &Bench, mode: Mode, exe: &Path) -> Record {
    let result = match mode {
        Mode::Quick => quick(bench).map(|work| (work, None)),
        Mode::Measure { passes } => {
            measure(bench, passes, exe).map(|(work, measure)| (work, Some(measure)))
        }
    };
    Record::new(bench, mode, result)
}

/// Una pasada en este mismo proceso.
fn pass(bench: &Bench, size: Size, clock: &mut Clock) -> Result<Work> {
    match bench.task {
        Task::Feed(feed) => {
            let (block, total) = feed_bytes(feed, size);
            let block = feed.load.bytes(block);
            feed.pass(feed.terminal()?.as_mut(), &block, total, clock)
        }
        Task::Snapshot(shots) => {
            let (warm_up, count) = frame_counts(shots.frames, size);
            shots.pass(shots.terminal()?.as_mut(), warm_up, count, clock)
        }
        // Al medir va aparte, sin reloj: [`memory::pass`].
        Task::Memory(fill) => fill.quick(),
        // También, porque da los percentiles: [`percentiles`].
        Task::Latency(latency) => {
            let plan = latency_plan(size);
            latency.pass(plan, None, new_backend).map(|(work, _)| work)
        }
    }
}

fn quick(bench: &Bench) -> Result<Work> {
    let mut clock = Clock::stopped();
    let work = pass(bench, Size::Quick, &mut clock)?;
    if !clock.spent().is_zero() {
        return Err(Error::new("la pasada pequeña ha mirado la hora"));
    }
    Ok(work)
}

fn measure(bench: &Bench, passes: usize, exe: &Path) -> Result<(Work, Measure)> {
    let better = bench.unit().better();
    let (work, measure) = match bench.task {
        Task::Memory(_) => {
            let mut reader = Reader::start()?;
            let pass = || memory::pass(exe, bench.name, &mut reader);
            let (work, values) = repeat(passes, pass)?;
            (work, Measure::of(values, better))
        }
        Task::Feed(_) | Task::Snapshot(_) => {
            let (work, values) = repeat(passes, || child::timed(exe, bench.name))?;
            (work, Measure::of(values, better))
        }
        Task::Latency(_) => {
            let (work, values) = repeat(passes, || child::timed(exe, bench.name))?;
            (work, Measure::of_percentiles(&values, better))
        }
    };
    let measure = measure.ok_or_else(|| Error::new("hace falta al menos una pasada"))?;
    Ok((work, measure))
}

/// Hace `passes` veces `pass`, que da su trabajo y lo que midió. El trabajo
/// tiene que ser siempre el mismo: si no, se estarían comparando medidas de cosas
/// distintas.
fn repeat<T>(passes: usize, pass: impl FnMut() -> Result<(Work, T)>) -> Result<(Work, Vec<T>)> {
    let done: Vec<(Work, T)> = std::iter::repeat_with(pass)
        .take(passes)
        .collect::<Result<_>>()?;
    let (works, values): (Vec<Work>, Vec<T>) = done.into_iter().unzip();
    let mut works = works.into_iter();
    let first = works.next().unwrap_or_default();
    match works.find(|work| *work != first) {
        None => Ok((first, values)),
        Some(other) => Err(Error::new(format!(
            "dos pasadas no han hecho el mismo trabajo: {first:?} y {other:?}"
        ))),
    }
}

/// Una pasada de las que se miden con el reloj, en este mismo proceso, y su
/// valor. La hace el proceso que lanza [`child::timed`].
pub(crate) fn timed(bench: &Bench) -> Result<(Work, f64)> {
    let mut clock = Clock::running();
    let work = pass(bench, Size::Full, &mut clock)?;
    if clock.spent().is_zero() {
        return Err(Error::new("la pasada no ha durado nada"));
    }
    let value = value(bench.unit(), &work, clock.spent());
    Ok((work, value))
}

/// Una pasada de las que miden la latencia, en este mismo proceso.
pub(crate) fn percentiles(latency: Latency) -> Result<(Work, Percentiles)> {
    let plan = latency_plan(Size::Full);
    let (work, latencies) = latency.pass(plan, Some(Instant::now), new_backend)?;
    let percentiles = Percentiles::of(latencies);
    let percentiles = percentiles.ok_or_else(|| Error::new("la pasada no ha medido nada"))?;
    Ok((work, percentiles))
}

/// Lo que da en `unit` hacer `work` en `spent`: los megabytes por segundo o,
/// si no, los microsegundos por fotograma.
fn value(unit: Unit, work: &Work, spent: Duration) -> f64 {
    let micros = spent.as_secs_f64() * 1e6;
    match unit {
        // Un megabyte por segundo es un byte por microsegundo.
        Unit::MegabytesPerSecond => work.bytes as f64 / micros,
        _ => micros / work.frames as f64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::benches;

    /// Lo que hace la pasada pequeña de cada benchmark: bytes, eventos,
    /// fotogramas, filas, líneas que quedan y huella de la pantalla. Si algo de
    /// esto cambia, lo guardado en `bench/base-quick.json` (P20) ya no se puede
    /// comparar.
    const QUICK: [(&str, [u64; 5], &str); 22] = [
        (
            "feed-ascii",
            [1_049_216, 0, 0, 0, 10_040],
            "3a9df839c8928f8f",
        ),
        (
            "feed-mixed",
            [1_049_440, 176, 0, 0, 10_040],
            "07bec3d7255731d8",
        ),
        ("feed-tui", [1_084_224, 0, 0, 0, 40], "b1351e5009cfdfbf"),
        ("feed-clear", [1_048_608, 0, 0, 0, 24], "7804900ca6538e08"),
        (
            "feed-backspace",
            [4_194_304, 0, 0, 0, 50],
            "3e185dd636208879",
        ),
        ("feed-repeat", [4_194_816, 0, 0, 0, 50], "d0b6378c3bfedc88"),
        (
            "snapshot-full-120x40",
            [494_670, 0, 100, 4000, 40],
            "29422aef38e967c8",
        ),
        (
            "snapshot-full-200x60",
            [1_214_550, 0, 100, 6000, 60],
            "533ae20015ce868e",
        ),
        (
            "snapshot-partial-120x40",
            [66_422, 0, 2000, 2000, 40],
            "71a92e05ea045ec2",
        ),
        (
            "snapshot-partial-200x60",
            [73_712, 0, 2000, 2000, 60],
            "60ab72152dd34211",
        ),
        (
            "snapshot-fresh-120x40",
            [7954, 0, 100, 100, 40],
            "e1deb52341d491fe",
        ),
        (
            "snapshot-fresh-200x60",
            [15_092, 0, 100, 100, 60],
            "6d675e1fae18917d",
        ),
        ("memory-empty", [0, 0, 0, 0, 40], "457890cb00e3edb0"),
        (
            "memory-10k-ascii",
            [131_152, 0, 0, 0, 240],
            "eda46a398708afef",
        ),
        (
            "memory-10k-mixed",
            [131_180, 22, 0, 0, 240],
            "fe0879d71cfb1bbc",
        ),
        (
            "memory-100k-ascii",
            [262_304, 0, 0, 0, 2040],
            "ee2af439877f9457",
        ),
        (
            "memory-100k-mixed",
            [262_360, 44, 0, 0, 2040],
            "f4e26fd71537bd40",
        ),
        ("latency-echo", [65_614, 0, 20, 20, 765], "e070369701ec17f3"),
        (
            "latency-screen-120x40",
            [168_420, 0, 20, 800, 40],
            "234654e08ed20f5e",
        ),
        (
            "latency-screen-200x60",
            [318_100, 0, 20, 1200, 60],
            "8f1ed5de2018b758",
        ),
        // Lo mismo que sin el otro terminal.
        (
            "latency-echo-other-flood",
            [65_614, 0, 20, 20, 765],
            "e070369701ec17f3",
        ),
        (
            "latency-echo-own-flood",
            [1_377_453, 0, 20, 0, 10_040],
            "de2b7dabe4a544ca",
        ),
    ];

    #[test]
    fn la_pasada_pequena_de_cada_benchmark_hace_su_trabajo_de_siempre() {
        assert_eq!(benches().len(), QUICK.len());
        for (bench, (name, counts, digest)) in benches().iter().zip(QUICK) {
            // No lanza nada: el binario puede no existir.
            let record = run(bench, Mode::Quick, Path::new("no-existe"));
            assert_eq!((record.error, record.measure), (None, None), "{name}");
            assert_eq!((&*record.name, &*record.mode), (name, "quick"));
            let [bytes, events, frames, rows, lines] = counts;
            let expected = Work {
                bytes,
                events,
                frames,
                rows,
                lines,
                digest: digest.to_owned(),
            };
            assert_eq!(record.work, Some(expected), "{name}");
        }
    }

    /// Las del reloj hacen el mismo trabajo en todas las pasadas, o fallan. Las
    /// pequeñas llevan hilos en los de latencia, y también.
    #[test]
    fn la_pasada_pequena_de_los_de_latencia_se_repite() {
        for bench in benches().iter().filter(|bench| !bench.counted()) {
            let works = [(); 5].map(|()| run(bench, Mode::Quick, Path::new("no-existe")).work);
            assert!(works.iter().all(|work| *work == works[0]), "{works:?}");
        }
    }

    /// Lo que decide qué se mide, escrito otra vez: con otro valor las medidas
    /// no se comparan con las guardadas, así que cambiarlo es a propósito.
    #[test]
    fn los_bloques_y_los_fotogramas_no_cambian() {
        for bench in benches() {
            if let Task::Feed(feed) = bench.task {
                assert_eq!(feed_bytes(feed, Size::Quick), (65_536, feed.quick_total));
                assert_eq!(feed_bytes(feed, Size::Full), (8_388_608, feed.total));
            }
        }
        for (frames, quick, full) in [
            (Frames::Full, 100, 1000),
            (Frames::Fresh, 100, 1000),
            (Frames::Partial, 2000, 10_000),
        ] {
            assert_eq!(frame_counts(frames, Size::Quick), (0, quick));
            assert_eq!(frame_counts(frames, Size::Full), (3000, full));
        }
    }

    #[test]
    fn lo_que_hace_una_pasada_de_latencia_no_cambia() {
        let plan = |warm_up, count, pause, flood| Plan {
            warm_up,
            count,
            pause: Duration::from_millis(pause),
            flood,
        };
        assert_eq!(latency_plan(Size::Quick), plan(0, 20, 0, 65_536));
        assert_eq!(latency_plan(Size::Full), plan(20, 200, 20, 524_288));
    }

    /// Y no en este, donde lo que cuesta dependería de los que se hayan
    /// ejecutado antes. Las medidas de verdad se prueban con el binario.
    #[test]
    fn los_del_reloj_se_miden_en_un_proceso_nuevo() {
        // Los de memoria no tienen otra forma de medirse, y aquí lanzarían antes
        // el programa del sistema que la lee.
        let timed = benches()
            .iter()
            .filter(|bench| bench.unit() != Unit::Mebibytes);
        for bench in timed {
            let record = run(bench, Mode::Measure { passes: 1 }, Path::new("no-existe"));
            let error = record.error.unwrap();
            let expected = "no se pudo lanzar `no-existe`";
            assert!(error.starts_with(expected), "{}: {error}", bench.name);
            assert_eq!((record.work, record.measure), (None, None));
        }
    }

    #[test]
    fn se_hacen_las_pasadas_pedidas_y_todas_con_el_mismo_trabajo() {
        let work = |lines| Work {
            lines,
            ..Work::default()
        };
        // Cada pasada deja las líneas que siguen en `lines`, y vale una más que
        // la anterior.
        let passes = |lines: &[u64], passes| {
            let mut left = lines.iter().zip(1..);
            repeat(passes, || {
                let (lines, value) = left.next().unwrap();
                Ok((work(*lines), value))
            })
        };
        assert_eq!(passes(&[7, 7, 7, 8], 3), Ok((work(7), vec![1, 2, 3])));
        let error = passes(&[7, 7, 8], 3).unwrap_err().to_string();
        assert!(error.starts_with("dos pasadas no han hecho el mismo trabajo"));
    }

    #[test]
    fn sin_ninguna_pasada_no_hay_medida() {
        for name in ["feed-ascii", "latency-echo"] {
            let bench = benches().iter().find(|bench| bench.name == name).unwrap();
            let record = run(bench, Mode::Measure { passes: 0 }, Path::new("no-existe"));
            let error = record.error.unwrap();
            assert_eq!(error, "hace falta al menos una pasada", "{name}");
        }
    }

    #[test]
    fn el_valor_sale_en_la_unidad_del_benchmark() {
        let work = Work {
            bytes: 6_000_000,
            frames: 1000,
            ..Work::default()
        };
        let spent = Duration::from_millis(500);
        assert_eq!(value(Unit::MegabytesPerSecond, &work, spent), 12.0);
        assert_eq!(value(Unit::Microseconds, &work, spent), 500.0);
    }
}
