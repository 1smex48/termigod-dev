//! La lista de benchmarks y cómo se elige de ella.

use serde::{Deserialize, Serialize};

use crate::latency::{Latency, Scene};
use crate::loads::Load;
use crate::memory::Fill;
use crate::terminal::{Feed, Frames, Shots};
use crate::{Error, Result};

/// Un benchmark de la lista.
#[derive(Debug, Clone, Copy)]
pub struct Bench {
    /// Su nombre. No cambia: con él se elige y con él se guardan sus medidas.
    pub name: &'static str,
    /// Qué mide, en una frase.
    pub what: &'static str,
    pub(crate) task: Task,
}

/// Lo que hace un benchmark.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Task {
    /// Dar bytes a un terminal nuevo.
    Feed(Feed),
    /// Sacar fotogramas de una pantalla llena.
    Snapshot(Shots),
    /// Lo que ocupa un terminal.
    Memory(Fill),
    /// De bytes del pseudoterminal a fotograma.
    Latency(Latency),
}

/// La unidad en la que mide un benchmark.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Unit {
    /// Megabytes, de 10^6 bytes, por segundo.
    #[serde(rename = "MB/s")]
    MegabytesPerSecond,
    /// Microsegundos: por fotograma o, en los de latencia, hasta tenerlo.
    #[serde(rename = "us")]
    Microseconds,
    /// Mebibytes, de 2^20 bytes.
    #[serde(rename = "MiB")]
    Mebibytes,
}

/// Qué valor es mejor en una unidad.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Better {
    /// El más alto.
    Higher,
    /// El más bajo.
    Lower,
}

impl Unit {
    /// Como se escribe, en el texto y en el JSON.
    pub const fn label(self) -> &'static str {
        match self {
            Self::MegabytesPerSecond => "MB/s",
            Self::Microseconds => "us",
            Self::Mebibytes => "MiB",
        }
    }

    /// Qué valor es mejor.
    pub const fn better(self) -> Better {
        match self {
            Self::MegabytesPerSecond => Better::Higher,
            Self::Microseconds | Self::Mebibytes => Better::Lower,
        }
    }
}

impl Bench {
    /// La unidad en la que mide.
    pub const fn unit(&self) -> Unit {
        match self.task {
            Task::Feed(_) => Unit::MegabytesPerSecond,
            Task::Snapshot(_) | Task::Latency(_) => Unit::Microseconds,
            Task::Memory(_) => Unit::Mebibytes,
        }
    }

    /// Si su pasada pequeña ejecuta siempre las mismas instrucciones, y se
    /// pueden contar y comparar con una base.
    ///
    /// Los de latencia no: llevan varios hilos, y lo que da vueltas cada uno
    /// depende del momento. Es el único sitio donde se dice: `cargo xtask bench
    /// --quick` lo lee en la lista (`--list --json`), los ejecuta sin contar y no
    /// les pide base.
    pub const fn counted(&self) -> bool {
        !matches!(self.task, Task::Latency(_))
    }
}

/// Las líneas de historial de casi todos: las que lleva Termigod de serie, y
/// las de S3.
const HISTORY: usize = 10_000;

/// Un benchmark de caudal. `mebibytes` son los de cada pasada al medir y los de
/// la pequeña.
const fn feed(
    name: &'static str,
    what: &'static str,
    load: Load,
    (cols, rows): (u16, u16),
    history: usize,
    mebibytes: (usize, usize),
) -> Bench {
    Bench {
        name,
        what,
        task: Task::Feed(Feed {
            load,
            cols,
            rows,
            history,
            total: mebibytes.0 << 20,
            quick_total: mebibytes.1 << 20,
        }),
    }
}

/// Un benchmark de `snapshot`.
const fn snapshot(
    name: &'static str,
    what: &'static str,
    frames: Frames,
    (cols, rows): (u16, u16),
) -> Bench {
    Bench {
        name,
        what,
        task: Task::Snapshot(Shots { frames, cols, rows }),
    }
}

/// Un benchmark de memoria.
const fn memory(
    name: &'static str,
    what: &'static str,
    load: Option<Load>,
    history: usize,
) -> Bench {
    Bench {
        name,
        what,
        task: Task::Memory(Fill { load, history }),
    }
}

/// Un benchmark de latencia, con el historial de serie.
const fn latency(
    name: &'static str,
    what: &'static str,
    scene: Scene,
    (cols, rows): (u16, u16),
) -> Bench {
    Bench {
        name,
        what,
        task: Task::Latency(Latency {
            scene,
            cols,
            rows,
            history: HISTORY,
        }),
    }
}

/// Lo que recibe el terminal con las cargas de S3: allí también eran 128 MiB.
const S3: (usize, usize) = (128, 1);
/// Con las de 2000x50. La pasada pequeña acaba leyendo la pantalla, para
/// comprobarla, y son 100.000 celdas: con 1 MiB sería la mitad del trabajo.
const WIDE: (usize, usize) = (32, 4);

/// Los benchmarks, en el orden en que se ejecutan.
///
/// Los tres primeros, los de `snapshot` y los de memoria repiten las medidas
/// de S3 (nota 0004, «Medidas»). `feed-clear`, `feed-backspace` y
/// `feed-repeat` vigilan lo que el arreglo de la numeración dejó más lento
/// (nota 0004, «Decisiones (2026-12-22), paquete P9, arreglo de la numeración y
/// del texto», punto 7).
const BENCHES: &[Bench] = &[
    feed(
        "feed-ascii",
        "caudal de `feed` con texto ASCII, como un registro, a 120x40 y con 10.000 líneas de historial",
        Load::Ascii,
        (120, 40),
        HISTORY,
        S3,
    ),
    feed(
        "feed-mixed",
        "caudal de `feed` con la salida mezclada de un compilador y un agente, a 120x40 y con 10.000 líneas de historial",
        Load::Mixed,
        (120, 40),
        HISTORY,
        S3,
    ),
    feed(
        "feed-tui",
        "caudal de `feed` con una interfaz a pantalla completa y bloques 2026, a 120x40",
        Load::Tui,
        (120, 40),
        HISTORY,
        S3,
    ),
    feed(
        "feed-clear",
        "caudal de `feed` borrando la pantalla con `CSI 2 J` cada dos líneas cortas, a 80x24 y con 10.000 líneas de historial",
        Load::Clear,
        (80, 24),
        HISTORY,
        (32, 1),
    ),
    feed(
        "feed-backspace",
        "caudal de `feed` con un indicador de progreso de cuatro letras y cuatro retrocesos, a 2000x50 y sin historial",
        Load::Backspace,
        (2000, 50),
        0,
        WIDE,
    ),
    feed(
        "feed-repeat",
        "caudal de `feed` con repeticiones cortas del último carácter (REP), a 2000x50 y sin historial",
        Load::Repeat,
        (2000, 50),
        0,
        WIDE,
    ),
    snapshot(
        "snapshot-full-120x40",
        "un fotograma completo de 120x40 en el que han cambiado todas las filas",
        Frames::Full,
        (120, 40),
    ),
    snapshot(
        "snapshot-full-200x60",
        "un fotograma completo de 200x60 en el que han cambiado todas las filas",
        Frames::Full,
        (200, 60),
    ),
    snapshot(
        "snapshot-partial-120x40",
        "un fotograma con lo cambiado, una fila, de una pantalla de 120x40",
        Frames::Partial,
        (120, 40),
    ),
    snapshot(
        "snapshot-partial-200x60",
        "un fotograma con lo cambiado, una fila, de una pantalla de 200x60",
        Frames::Partial,
        (200, 60),
    ),
    snapshot(
        "snapshot-fresh-120x40",
        "lo mismo que `snapshot-partial-120x40` con el modo 2027 apagado: la red contra el fotograma atrasado, que lee toda la pantalla de un estado de render nuevo",
        Frames::Fresh,
        (120, 40),
    ),
    snapshot(
        "snapshot-fresh-200x60",
        "lo mismo que `snapshot-partial-200x60` con el modo 2027 apagado: la red contra el fotograma atrasado, que lee toda la pantalla de un estado de render nuevo",
        Frames::Fresh,
        (200, 60),
    ),
    memory(
        "memory-empty",
        "memoria de un terminal de 120x40 recién creado",
        None,
        HISTORY,
    ),
    memory(
        "memory-10k-ascii",
        "memoria de un terminal de 120x40 con 10.000 líneas de historial de texto ASCII",
        Some(Load::Ascii),
        HISTORY,
    ),
    memory(
        "memory-10k-mixed",
        "memoria de un terminal de 120x40 con 10.000 líneas de historial de salida mezclada",
        Some(Load::Mixed),
        HISTORY,
    ),
    memory(
        "memory-100k-ascii",
        "memoria de un terminal de 120x40 con 100.000 líneas de historial de texto ASCII",
        Some(Load::Ascii),
        100_000,
    ),
    memory(
        "memory-100k-mixed",
        "memoria de un terminal de 120x40 con 100.000 líneas de historial de salida mezclada",
        Some(Load::Mixed),
        100_000,
    ),
    latency(
        "latency-echo",
        "de los bytes del pseudoterminal al fotograma, percentil 99: el eco de una tecla en un terminal quieto de 120x40",
        Scene::Echo,
        (120, 40),
    ),
    latency(
        "latency-screen-120x40",
        "de los bytes del pseudoterminal al fotograma, percentil 99: una pantalla entera de una interfaz de 120x40",
        Scene::Screen,
        (120, 40),
    ),
    latency(
        "latency-screen-200x60",
        "de los bytes del pseudoterminal al fotograma, percentil 99: una pantalla entera de una interfaz de 200x60",
        Scene::Screen,
        (200, 60),
    ),
    latency(
        "latency-echo-other-flood",
        "lo mismo que `latency-echo` mientras otro terminal, que alguien mira, escribe sin parar",
        Scene::OtherFlood,
        (120, 40),
    ),
    latency(
        "latency-echo-own-flood",
        "de los bytes del pseudoterminal al fotograma, percentil 99: un eco en medio de lo que escribe sin parar el mismo programa, a 120x40",
        Scene::OwnFlood,
        (120, 40),
    ),
];

/// Todos los benchmarks, en el orden en que se ejecutan.
pub fn benches() -> &'static [Bench] {
    BENCHES
}

/// Cómo se elige de la lista.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pick {
    /// El que se llama exactamente así.
    Name(String),
    /// Todos los que llevan este trozo en el nombre.
    Filter(String),
}

/// Los benchmarks que piden `picks`, cada uno una vez y en el orden de la
/// lista; todos, si no se pide ninguno.
///
/// Es un error que algo de lo pedido no exista, aunque lo demás sí: quien pide
/// un benchmark que ya no está tiene que enterarse. Y también un trozo vacío.
pub fn select(picks: &[Pick]) -> Result<Vec<&'static Bench>> {
    let matches = |pick: &Pick, bench: &Bench| match pick {
        Pick::Name(name) => bench.name == name,
        Pick::Filter(part) => bench.name.contains(part.as_str()),
    };
    for pick in picks {
        // Lo llevan todos: quien lo pide es un guion con la variable sin poner.
        if *pick == Pick::Filter(String::new()) {
            return Err(Error::new("un trozo vacío no elige ninguno"));
        }
        if !BENCHES.iter().any(|bench| matches(pick, bench)) {
            return Err(Error::new(match pick {
                Pick::Name(name) => format!("no hay ningún benchmark que se llame «{name}»"),
                Pick::Filter(part) => {
                    format!("ningún benchmark lleva «{part}» en el nombre")
                }
            }));
        }
    }
    let chosen = |bench: &&Bench| picks.is_empty() || picks.iter().any(|pick| matches(pick, bench));
    Ok(BENCHES.iter().filter(chosen).collect())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn names(picks: &[Pick]) -> Vec<&'static str> {
        let chosen = select(picks).unwrap();
        chosen.iter().map(|bench| bench.name).collect()
    }

    #[test]
    fn cada_benchmark_tiene_un_nombre_propio_y_dice_que_mide() {
        let names: BTreeSet<&str> = benches().iter().map(|bench| bench.name).collect();
        assert_eq!(names.len(), benches().len());
        for bench in benches() {
            // Vale como argumento en cualquier shell y como nombre de archivo.
            let plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
            assert!(bench.name.bytes().all(|byte| plain(byte) || byte == b'-'));
            assert!(bench.what.len() > 20, "{}", bench.name);
        }
    }

    /// Los nombres son la clave de lo que se guarde en `bench/`, y con ellos se
    /// compara lo que mide hoy cada uno con lo que midió. La lista está escrita
    /// otra vez, con todo lo que decide qué hace cada benchmark: cambiarlo corta
    /// su historia, así que tiene que ser a propósito.
    #[test]
    fn lo_que_mide_cada_nombre_no_cambia() {
        let list: Vec<String> = benches()
            .iter()
            .map(|bench| format!("{} [{}] {:?}", bench.name, bench.unit().label(), bench.task))
            .collect();
        assert_eq!(
            list,
            [
                "feed-ascii [MB/s] Feed(Feed { load: Ascii, cols: 120, rows: 40, history: 10000, total: 134217728, quick_total: 1048576 })",
                "feed-mixed [MB/s] Feed(Feed { load: Mixed, cols: 120, rows: 40, history: 10000, total: 134217728, quick_total: 1048576 })",
                "feed-tui [MB/s] Feed(Feed { load: Tui, cols: 120, rows: 40, history: 10000, total: 134217728, quick_total: 1048576 })",
                "feed-clear [MB/s] Feed(Feed { load: Clear, cols: 80, rows: 24, history: 10000, total: 33554432, quick_total: 1048576 })",
                "feed-backspace [MB/s] Feed(Feed { load: Backspace, cols: 2000, rows: 50, history: 0, total: 33554432, quick_total: 4194304 })",
                "feed-repeat [MB/s] Feed(Feed { load: Repeat, cols: 2000, rows: 50, history: 0, total: 33554432, quick_total: 4194304 })",
                "snapshot-full-120x40 [us] Snapshot(Shots { frames: Full, cols: 120, rows: 40 })",
                "snapshot-full-200x60 [us] Snapshot(Shots { frames: Full, cols: 200, rows: 60 })",
                "snapshot-partial-120x40 [us] Snapshot(Shots { frames: Partial, cols: 120, rows: 40 })",
                "snapshot-partial-200x60 [us] Snapshot(Shots { frames: Partial, cols: 200, rows: 60 })",
                "snapshot-fresh-120x40 [us] Snapshot(Shots { frames: Fresh, cols: 120, rows: 40 })",
                "snapshot-fresh-200x60 [us] Snapshot(Shots { frames: Fresh, cols: 200, rows: 60 })",
                "memory-empty [MiB] Memory(Fill { load: None, history: 10000 })",
                "memory-10k-ascii [MiB] Memory(Fill { load: Some(Ascii), history: 10000 })",
                "memory-10k-mixed [MiB] Memory(Fill { load: Some(Mixed), history: 10000 })",
                "memory-100k-ascii [MiB] Memory(Fill { load: Some(Ascii), history: 100000 })",
                "memory-100k-mixed [MiB] Memory(Fill { load: Some(Mixed), history: 100000 })",
                "latency-echo [us] Latency(Latency { scene: Echo, cols: 120, rows: 40, history: 10000 })",
                "latency-screen-120x40 [us] Latency(Latency { scene: Screen, cols: 120, rows: 40, history: 10000 })",
                "latency-screen-200x60 [us] Latency(Latency { scene: Screen, cols: 200, rows: 60, history: 10000 })",
                "latency-echo-other-flood [us] Latency(Latency { scene: OtherFlood, cols: 120, rows: 40, history: 10000 })",
                "latency-echo-own-flood [us] Latency(Latency { scene: OwnFlood, cols: 120, rows: 40, history: 10000 })",
            ]
        );
    }

    /// Los que llevan hilos, y solo esos: con uno de más, un cambio que lo haga
    /// más lento pasaría el CI; con uno de menos, el CI fallaría a veces.
    #[test]
    fn se_cuentan_todos_menos_los_de_latencia() {
        for bench in benches() {
            let threaded = bench.name.starts_with("latency-");
            assert_eq!(bench.counted(), !threaded, "{}", bench.name);
        }
    }

    #[test]
    fn se_elige_por_el_nombre_exacto_o_por_un_trozo() {
        let name = |text: &str| Pick::Name(text.to_owned());
        let filter = |text: &str| Pick::Filter(text.to_owned());
        assert_eq!(names(&[]).len(), benches().len());
        assert_eq!(names(&[name("feed-tui")]), ["feed-tui"]);
        assert_eq!(
            names(&[filter("partial")]),
            ["snapshot-partial-120x40", "snapshot-partial-200x60"]
        );
        // En el orden de la lista y sin repetir.
        assert_eq!(
            names(&[
                filter("feed-m"),
                name("memory-empty"),
                name("feed-ascii"),
                name("feed-mixed")
            ]),
            ["feed-ascii", "feed-mixed", "memory-empty"]
        );
    }

    #[test]
    fn pedir_uno_que_no_existe_es_un_error_aunque_los_demas_existan() {
        let error = |picks: &[Pick]| select(picks).unwrap_err().to_string();
        // Un trozo de un nombre no es un nombre.
        assert_eq!(
            error(&[
                Pick::Name("feed-ascii".to_owned()),
                Pick::Name("feed".to_owned())
            ]),
            "no hay ningún benchmark que se llame «feed»"
        );
        assert_eq!(
            error(&[Pick::Filter("nada".to_owned())]),
            "ningún benchmark lleva «nada» en el nombre"
        );
        assert_eq!(
            error(&[Pick::Filter(String::new())]),
            "un trozo vacío no elige ninguno"
        );
    }

    #[test]
    fn la_unidad_se_escribe_igual_en_el_texto_y_en_el_json() {
        for bench in benches() {
            let json = serde_json::to_value(bench.unit()).unwrap();
            assert_eq!(json, bench.unit().label());
        }
        assert_eq!(Unit::MegabytesPerSecond.better(), Better::Higher);
        assert_eq!(Unit::Microseconds.better(), Better::Lower);
        assert_eq!(Unit::Mebibytes.better(), Better::Lower);
    }
}
