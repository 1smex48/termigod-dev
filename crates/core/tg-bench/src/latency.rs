//! De bytes del pseudoterminal a fotograma, a través de `tg-term`.
//!
//! El programa es de mentira ([`Program`]) y apunta la hora justo antes de que
//! vuelva la lectura que lleva los bytes que se miden. Al otro lado, quien mira
//! el terminal espera en [`Updates::next`], y el reloj se para en cuanto vuelve
//! con **el primer fotograma que enseña esos bytes**. Dentro queda todo lo de
//! Termigod: el hilo que lee, su cola, el actor, el núcleo, el fotograma y
//! despertar a quien espera. Fuera, lo que tarda el programa, la consola del
//! sistema y **pintar**, que es de la vista.
//!
//! **Quien mira pide el siguiente fotograma nada más tener uno**, y una vista lo
//! pide cuando ya lo ha pintado. Con el terminal quieto da igual: cuando llega el
//! eco, ya está esperando. En medio de una inundación no: el eco espera a que se
//! acabe de pintar el fotograma de antes, y lo que falta no es pintar una vez,
//! sino hasta dos. La cifra de [`Scene::OwnFlood`] es lo menos que puede tardar.
//!
//! **Cómo se sabe que es ese fotograma.** Antes de abrir nada, otro núcleo
//! recibe los mismos bytes y apunta qué se tiene que ver tras cada paso
//! ([`Latency::rehearse`]). Con el terminal quieto, el reloj se para cuando la
//! pantalla entera es la apuntada, que nunca es igual que la de antes. En medio
//! de una inundación no se puede pedir eso, porque detrás del eco ya viene más:
//! se para cuando la numeración de las líneas llega a la que añade el eco.
//!
//! Hay varios hilos por terminal, y cuántas vueltas da cada uno depende del
//! momento: contar sus instrucciones no da siempre lo mismo, y por eso
//! `cargo xtask bench --quick` no las cuenta
//! ([`Bench::counted`](crate::Bench::counted)). Lo que queda en la pantalla sí es
//! siempre lo mismo, y es lo que va en [`Work`].

use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tg_pty::{ClosePolicy, CommandSpec, GlyphWidth, SpawnSpec};
use tg_term::{HiddenQueries, InProcHost, InProcUpdates, OpenSpec, TerminalHost, Theme, Updates};
use tg_vt::{
    CellPixels, ColorScheme, Frame, GridSize, InputConfig, Palette, Rgb, SnapshotKind,
    TerminalBackend, TerminalColors, TerminalOptions,
};

use crate::loads::{Load, Screens};
use crate::program::{Now, Program, Programs, Step};
use crate::record::Work;
use crate::terminal::{digest, new_terminal, options, work_of};
use crate::{Error, Result};

/// Un benchmark de latencia.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Latency {
    pub(crate) scene: Scene,
    pub(crate) cols: u16,
    pub(crate) rows: u16,
    /// Líneas de historial.
    pub(crate) history: usize,
}

/// Qué escribe el programa, y con qué alrededor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scene {
    /// El eco de una tecla, con el terminal quieto.
    Echo,
    /// Una pantalla entera de una interfaz, con el terminal quieto.
    Screen,
    /// Como [`Echo`](Self::Echo), mientras otro terminal escribe sin parar y
    /// alguien lo mira.
    OtherFlood,
    /// Un eco en medio de lo que escribe sin parar el mismo programa, más deprisa
    /// de lo que se procesa: delante tiene siempre llena la cola de `tg-term`.
    OwnFlood,
}

/// Cuánto hace una pasada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Plan {
    /// Las veces que no se miden, al empezar, y las que sí.
    pub(crate) warm_up: usize,
    pub(crate) count: usize,
    /// Lo que está callado el programa antes de cada una, para que los hilos se
    /// duerman como entre dos teclas. En su propia inundación no se calla.
    pub(crate) pause: Duration,
    /// Los bytes de inundación que hay entre un eco y el siguiente, o los que
    /// repite el otro terminal.
    pub(crate) flood: usize,
}

/// Los percentiles de una pasada, en microsegundos.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(crate) struct Percentiles {
    pub(crate) p50: f64,
    pub(crate) p90: f64,
    pub(crate) p99: f64,
}

/// Lo que hay en la pantalla al empezar: la salida mezclada de un compilador y
/// un agente, y detrás, el prompt o lo que abre la interfaz.
const START: usize = 64 << 10;
const PROMPT: &[u8] = b"\r\n> ";
/// Las letras que se escriben, y se borran una a una, en la misma línea.
const LETTERS: usize = 60;
/// El eco en medio de la inundación. Acaba la línea: así se sabe cuándo llega.
const ECHO_LINE: &[u8] = b"x\r\n";
/// Lo que da el otro terminal antes de empezar a medir. Más de lo que `tg-term`
/// guarda sin procesar, 1 MiB: así ya está procesando.
const FLOOD_LEAD: u64 = 2 << 20;
/// Lo que se espera a algo que tiene que pasar antes de darlo por perdido. Es
/// largo para que una máquina cargada no haga fallar nada.
const LIMIT: Duration = Duration::from_secs(20);

/// Lo que se mira de una pantalla para saber qué paso enseña.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Seen {
    /// Su huella.
    digest: u64,
    /// La última línea que hay, con su numeración, que no vuelve atrás.
    last_line: u64,
}

impl Seen {
    fn of(screen: &Frame) -> Self {
        Self {
            digest: digest(screen),
            last_line: screen.lines.last,
        }
    }
}

/// Por dónde se habla con el programa que se mide.
struct Talk {
    program: Sender<Step>,
    /// Cuándo dio cada paso.
    given: Receiver<Instant>,
}

impl Percentiles {
    /// Los de `latencies`. `None` si no hay ninguna.
    pub(crate) fn of(mut latencies: Vec<Duration>) -> Option<Self> {
        latencies.sort();
        // La más baja a la que no pasan al menos tantas de cada cien.
        let percentile = |percent: usize| {
            let rank = (latencies.len() * percent).div_ceil(100);
            let latency = latencies.get(rank.checked_sub(1)?)?;
            Some(latency.as_secs_f64() * 1e6)
        };
        Some(Self {
            p50: percentile(50)?,
            p90: percentile(90)?,
            p99: percentile(99)?,
        })
    }
}

impl Latency {
    /// Una pasada: abre el terminal, deja que el programa escriba y da lo que
    /// tarda en verse cada uno de los pasos que cuentan. Sin `now` no apunta la
    /// hora ni da ninguna latencia.
    ///
    /// `new_backend` crea los núcleos, para que un test ponga uno más lento.
    pub(crate) fn pass(
        self,
        plan: Plan,
        now: Option<Now>,
        new_backend: impl Fn(
            GridSize,
            TerminalOptions,
            InputConfig,
        ) -> tg_vt::Result<Box<dyn TerminalBackend>>
        + Send
        + Sync
        + 'static,
    ) -> Result<(Work, Vec<Duration>)> {
        let steps = self.steps(plan);
        let (expected, mut work) = self.rehearse(&steps)?;

        let (program, receiver) = mpsc::channel();
        let (sender, given) = mpsc::channel();
        let clock = now.map(|now| (now, sender));
        let pause = match self.scene {
            // Callado, la cola se vaciaría entre un eco y el siguiente.
            Scene::OwnFlood => Duration::ZERO,
            Scene::Echo | Scene::Screen | Scene::OtherFlood => plan.pause,
        };
        let mut programs = vec![Program::script(receiver, pause, clock)];
        let flooded = Arc::new(AtomicU64::new(0));
        if self.scene == Scene::OtherFlood {
            let block = Load::Mixed.bytes(plan.flood).into();
            programs.push(Program::flood(block, Arc::clone(&flooded)));
        }
        let host = InProcHost::new(Programs::new(programs), new_backend);
        // Detrás de `host`, para que se suelte antes: así, también si algo falla,
        // el programa ha acabado cuando se cierra el terminal.
        let talk = Talk { program, given };
        let mut viewer = self.view(&host, now)?;
        let watcher = if self.scene == Scene::OtherFlood {
            let mut other = self.view(&host, None)?;
            let watcher = thread::Builder::new()
                .spawn(move || while other.look().is_ok() {})
                .map_err(|error| Error::new(format!("no se pudo crear un hilo: {error}")))?;
            wait_for_flood(&flooded, FLOOD_LEAD)?;
            Some(watcher)
        } else {
            None
        };

        let (rows, latencies) = self.watch(plan, steps, &expected, talk, &mut viewer)?;
        if watcher.is_some() {
            // Sigue: entonces no ha parado mientras se medía.
            wait_for_flood(&flooded, 1)?;
        }
        // Cierra los terminales, y con ellos acaba quien miraba el otro.
        drop(host);
        if watcher.is_some_and(|watcher| watcher.join().is_err()) {
            return Err(Error::new("ha fallado quien miraba el otro terminal"));
        }
        work.frames = plan.count as u64;
        work.rows = rows;
        Ok((work, latencies))
    }

    /// Lo que va a escribir el programa: la pantalla de partida y un paso por
    /// cada vez.
    fn steps(self, plan: Plan) -> Vec<Step> {
        let nothing: Arc<[u8]> = Arc::default();
        let screens = Screens::new(self.cols, self.rows);
        let first = Step {
            before: Load::Mixed.bytes(START).into(),
            timed: match self.scene {
                Scene::Screen => screens.start().to_vec(),
                Scene::Echo | Scene::OtherFlood => PROMPT.to_vec(),
                Scene::OwnFlood => ECHO_LINE.to_vec(),
            },
        };
        let before = match self.scene {
            Scene::OwnFlood => Load::Mixed.bytes(plan.flood).into(),
            Scene::Echo | Scene::Screen | Scene::OtherFlood => nothing,
        };
        let step = |index| Step {
            before: Arc::clone(&before),
            timed: match self.scene {
                Scene::Echo | Scene::OtherFlood => echo(index),
                Scene::Screen => screens.turn(index).to_vec(),
                Scene::OwnFlood => ECHO_LINE.to_vec(),
            },
        };
        let rest = (0..plan.warm_up + plan.count).map(step);
        std::iter::once(first).chain(rest).collect()
    }

    /// Le da los pasos a un núcleo aparte y apunta qué se ve tras cada uno. Con
    /// ello, el trabajo de la pasada, menos los fotogramas.
    ///
    /// Es un error que un paso no se note: no se sabría cuándo llega.
    fn rehearse(self, steps: &[Step]) -> Result<(Vec<Seen>, Work)> {
        let mut terminal = new_terminal(self.cols, self.rows, self.history)?;
        let mut replies = Vec::new();
        let mut expected = Vec::with_capacity(steps.len());
        let mut work = Work::default();
        let mut bytes = 0;
        for step in steps {
            terminal.feed(&step.before, &mut replies)?;
            let before = Seen::of(&terminal.snapshot(SnapshotKind::Full)?);
            terminal.feed(&step.timed, &mut replies)?;
            // Los títulos de la carga, que si no se acumulan.
            terminal.drain_events();
            bytes += step.before.len() + step.timed.len();
            let frame = terminal.snapshot(SnapshotKind::Full)?;
            let after = Seen::of(&frame);
            if self.shows(before, after) {
                return Err(Error::new("un paso no cambia nada de lo que se ve"));
            }
            expected.push(after);
            work = work_of(&frame);
        }
        if !replies.is_empty() {
            return Err(Error::new("el terminal ha contestado, y nadie pregunta"));
        }
        work.bytes = bytes as u64;
        Ok((expected, work))
    }

    /// Si con `seen` en la pantalla se ve ya el paso tras el que hay `expected`.
    fn shows(self, seen: Seen, expected: Seen) -> bool {
        match self.scene {
            Scene::OwnFlood => seen.last_line >= expected.last_line,
            Scene::Echo | Scene::Screen | Scene::OtherFlood => seen.digest == expected.digest,
        }
    }

    /// Le da los pasos al programa y mira cuándo se ve cada uno. Devuelve las
    /// filas que trajeron los fotogramas que cuentan y sus latencias. Al volver,
    /// el programa se acaba.
    fn watch(
        self,
        plan: Plan,
        steps: Vec<Step>,
        expected: &[Seen],
        talk: Talk,
        viewer: &mut Viewer,
    ) -> Result<(u64, Vec<Duration>)> {
        let write = |step| {
            let sent = talk.program.send(step);
            sent.map_err(|_| Error::new("el programa ya no escribe"))
        };
        let mut steps = steps.into_iter();
        // En su inundación el programa no espera a nadie: se le da todo ya.
        if self.scene == Scene::OwnFlood {
            steps.by_ref().try_for_each(write)?;
        }
        let mut rows = 0;
        let mut latencies = Vec::with_capacity(plan.count);
        for (index, expected) in expected.iter().enumerate() {
            steps.next().map_or(Ok(()), write)?;
            while !self.shows(Seen::of(&viewer.screen), *expected) {
                viewer.look()?;
            }
            // La hora se apunta antes de dar los bytes: si se ven, ya está.
            let given = talk.given.try_recv().ok();
            // El primero es la pantalla de partida.
            if index <= plan.warm_up {
                continue;
            }
            // En su inundación, lo que trae cada fotograma depende de cuándo se
            // pidió.
            if self.scene != Scene::OwnFlood {
                rows += viewer.rows;
            }
            if let Some(seen) = viewer.seen {
                let latency = given.and_then(|given| seen.checked_duration_since(given));
                latencies.push(latency.ok_or_else(|| {
                    Error::new("se ha visto algo que el programa no había escrito")
                })?);
            }
        }
        if expected.last() != Some(&Seen::of(&viewer.screen)) {
            return Err(Error::new(
                "la pantalla no ha acabado como tenía que acabar",
            ));
        }
        Ok((rows, latencies))
    }

    /// Abre el siguiente de los programas y se pone a mirarlo.
    fn view(self, host: &InProcHost, now: Option<Now>) -> Result<Viewer> {
        let failed = |error: tg_term::Error| Error::new(error.to_string());
        let id = block_on(host.open(self.spec()?))?.map_err(failed)?;
        let (screen, updates) = block_on(host.attach(id))?.map_err(failed)?;
        Ok(Viewer {
            screen,
            updates,
            now,
            seen: None,
            rows: 0,
        })
    }

    /// Con qué se abre cada terminal. Del programa da igual todo: es de mentira.
    fn spec(self) -> Result<OpenSpec> {
        let size = GridSize::new(self.cols, self.rows);
        let cell_px = CellPixels::new(8, 16);
        let gray = Rgb::new(0x80, 0x80, 0x80);
        Ok(OpenSpec {
            spawn: SpawnSpec {
                command: CommandSpec::Args {
                    program: "programa".into(),
                    args: Vec::new(),
                },
                cwd: "carpeta".into(),
                env: Vec::new(),
                size: size.map_err(|error| Error::new(error.to_string()))?,
                glyph_width: GlyphWidth::Grapheme,
                on_close: ClosePolicy::KillTree,
            },
            cell_px: cell_px.map_err(|error| Error::new(error.to_string()))?,
            options: options(self.history),
            input: InputConfig::ALL,
            theme: Theme {
                scheme: ColorScheme::Dark,
                colors: TerminalColors {
                    foreground: gray,
                    background: gray,
                    cursor: gray,
                    palette: Palette::xterm([gray; 16]),
                },
            },
            record_to: None,
            hidden_queries: HiddenQueries::default(),
        })
    }
}

/// El eco de la tecla número `index`: letras hasta llenar un trozo de línea y
/// después retrocesos hasta vaciarlo, como en S1 (nota 0002, «De tecla a
/// fotograma»). Cambia siempre una sola fila.
fn echo(index: usize) -> Vec<u8> {
    let place = index % (2 * LETTERS);
    if place < LETTERS {
        vec![b"abcdefghijklmnopqrstuvwxyz"[place % 26]]
    } else {
        b"\x08 \x08".to_vec()
    }
}

/// Quien mira un terminal: pide un fotograma, lo pone en su pantalla y pide el
/// siguiente sin tardar nada. Una vista de verdad lo pinta antes de pedir otro,
/// y en una inundación eso retrasa también al siguiente (arriba, en el módulo).
struct Viewer {
    screen: Frame,
    updates: InProcUpdates,
    now: Option<Now>,
    /// Cuándo llegó el último fotograma, y cuántas filas traía.
    seen: Option<Instant>,
    rows: u64,
}

impl Viewer {
    /// Espera a que pase algo en el terminal. Es un error que se acabe o falle.
    fn look(&mut self) -> Result<()> {
        let update = block_on(self.updates.next())?;
        // Lo primero, antes de mirar qué trae.
        let seen = self.now.map(|now| now());
        let update = update.ok_or_else(|| Error::new("el terminal se ha acabado"))?;
        if let Some(failure) = update.failure {
            return Err(Error::new(format!("el terminal ha fallado: {failure}")));
        }
        if let Some(frame) = update.frame {
            self.seen = seen;
            self.rows = frame.rows.len() as u64;
            let applied = self.screen.apply(frame);
            applied.map_err(|error| Error::new(error.to_string()))?;
        }
        Ok(())
    }
}

/// Espera a que la inundación dé `more` bytes más.
fn wait_for_flood(given: &AtomicU64, more: u64) -> Result<()> {
    let target = given.load(Ordering::Relaxed) + more;
    let deadline = Instant::now() + LIMIT;
    while given.load(Ordering::Relaxed) < target {
        if Instant::now() > deadline {
            return Err(Error::new("el otro terminal no escribe sin parar"));
        }
        thread::sleep(Duration::from_millis(1));
    }
    Ok(())
}

/// Ejecuta `future` en este hilo, que duerme mientras no avanza. Es todo el
/// ejecutor que hace falta: los hilos de `tg-term` son del sistema. Es un error
/// que no acabe en [`LIMIT`].
fn block_on<T>(future: impl Future<Output = T>) -> Result<T> {
    struct Unpark(Thread);
    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = pin!(future);
    let deadline = Instant::now() + LIMIT;
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut context) {
            return Ok(value);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Error::new(format!("el terminal no contesta en {LIMIT:?}")));
        }
        thread::park_timeout(left);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::{Mutex, OnceLock};

    use tg_vt::{InputEvent, LineBounds, LineRange, TermEvent};

    use super::*;
    use crate::terminal::new_backend;

    const SCENES: [Scene; 4] = [
        Scene::Echo,
        Scene::Screen,
        Scene::OtherFlood,
        Scene::OwnFlood,
    ];

    /// Lo que tarda de más lo que se hace lento a propósito.
    const DELAY: Duration = Duration::from_millis(20);

    fn latency(scene: Scene) -> Latency {
        Latency {
            scene,
            cols: 80,
            rows: 24,
            history: 100,
        }
    }

    fn plan() -> Plan {
        Plan {
            warm_up: 1,
            count: 3,
            pause: Duration::ZERO,
            flood: 100 << 10,
        }
    }

    pub(crate) fn spec() -> OpenSpec {
        latency(Scene::Echo).spec().unwrap()
    }

    /// Lo que tarda de más un núcleo en cada llamada.
    #[derive(Clone, Copy, Default)]
    struct Slow {
        feed: Duration,
        snapshot: Duration,
        /// Los bytes que recibe antes de empezar a tardar en `feed`.
        after: u64,
    }

    /// Un núcleo de verdad que tarda de más, y que cuenta las llamadas.
    struct Slowed {
        core: Box<dyn TerminalBackend>,
        slow: Slow,
        done: Arc<Done>,
    }

    /// Lo que se le ha pedido a un núcleo.
    #[derive(Default)]
    struct Done {
        bytes: AtomicU64,
        frames: AtomicU64,
        /// Cuándo le llegó lo primero, y cuándo llevaba ya [`LEAD`].
        first: OnceLock<Instant>,
        led: OnceLock<Instant>,
    }

    /// Lo que como poco ha procesado el otro terminal cuando ha dado
    /// [`FLOOD_LEAD`]: eso, menos lo que cabe en la cola y unos trozos, los que
    /// lleven en la mano el lector y el actor.
    const LEAD: u64 = FLOOD_LEAD - (1 << 20) - 4 * (64 << 10);

    impl TerminalBackend for Slowed {
        fn feed(&mut self, bytes: &[u8], replies: &mut Vec<u8>) -> tg_vt::Result<()> {
            if self.done.bytes.load(Ordering::Relaxed) >= self.slow.after {
                thread::sleep(self.slow.feed);
            }
            let count = bytes.len() as u64;
            let bytes_so_far = self.done.bytes.fetch_add(count, Ordering::Relaxed) + count;
            self.done.first.get_or_init(Instant::now);
            if bytes_so_far >= LEAD {
                self.done.led.get_or_init(Instant::now);
            }
            self.core.feed(bytes, replies)
        }

        fn snapshot(&mut self, kind: SnapshotKind) -> tg_vt::Result<Frame> {
            thread::sleep(self.slow.snapshot);
            self.done.frames.fetch_add(1, Ordering::Relaxed);
            self.core.snapshot(kind)
        }

        fn resize(&mut self, size: GridSize, cell_px: CellPixels) -> tg_vt::Result<()> {
            self.core.resize(size, cell_px)
        }

        fn encode_input(&mut self, event: &InputEvent, out: &mut Vec<u8>) -> tg_vt::Result<()> {
            self.core.encode_input(event, out)
        }

        fn drain_events(&mut self) -> Vec<TermEvent> {
            self.core.drain_events()
        }

        fn next_deadline(&self) -> Option<Instant> {
            self.core.next_deadline()
        }

        fn tick(&mut self, now: Instant) {
            self.core.tick(now);
        }

        fn set_color_scheme(&mut self, scheme: ColorScheme) -> tg_vt::Result<()> {
            self.core.set_color_scheme(scheme)
        }

        fn set_default_colors(&mut self, colors: &TerminalColors) -> tg_vt::Result<()> {
            self.core.set_default_colors(colors)
        }

        fn line_bounds(&self) -> LineBounds {
            self.core.line_bounds()
        }

        fn scrollback_text(&self, range: LineRange) -> String {
            self.core.scrollback_text(range)
        }
    }

    /// Las latencias de una pasada con un núcleo así de lento.
    fn slowed(scene: Scene, plan: Plan, now: Now, slow: Slow) -> Vec<Duration> {
        let new_backend = move |size, options, input| {
            Ok(Box::new(Slowed {
                core: new_backend(size, options, input)?,
                slow,
                done: Arc::default(),
            }) as Box<dyn TerminalBackend>)
        };
        let (_, latencies) = latency(scene).pass(plan, Some(now), new_backend).unwrap();
        assert_eq!(latencies.len(), plan.count);
        latencies
    }

    /// Si pregunta la hora el hilo que lee del pseudoterminal.
    fn is_reader() -> bool {
        let thread = thread::current();
        thread.name().is_some_and(|name| name.ends_with("-lector"))
    }

    /// La hora, si el lector se duerme después de apuntarla y antes de dar los
    /// bytes.
    fn late_reader() -> Instant {
        let now = Instant::now();
        if is_reader() {
            thread::sleep(DELAY);
        }
        now
    }

    /// La hora, si quien espera tarda en despertarse.
    fn late_viewer() -> Instant {
        if !is_reader() {
            thread::sleep(DELAY);
        }
        Instant::now()
    }

    #[test]
    fn un_retraso_en_cada_sitio_de_dentro_sale_entero_en_todas_las_latencias() {
        let none = Slow::default();
        let feed = Slow {
            feed: DELAY,
            ..none
        };
        let snapshot = Slow {
            snapshot: DELAY,
            ..none
        };
        for (what, now, slow) in [
            ("el lector", late_reader as Now, none),
            ("el núcleo", Instant::now, feed),
            ("el fotograma", Instant::now, snapshot),
            ("quien espera", late_viewer, none),
        ] {
            for scene in [Scene::Echo, Scene::Screen] {
                let latencies = slowed(scene, plan(), now, slow);
                assert!(
                    latencies.iter().all(|latency| *latency >= DELAY),
                    "{what}, {scene:?}: {latencies:?}"
                );
            }
        }
    }

    /// Y cada latencia se cuenta desde su paso: desde el de antes, la pausa
    /// saldría entera.
    #[test]
    fn el_programa_calla_antes_de_cada_paso_y_eso_no_cuenta() {
        let pause = Duration::from_millis(150);
        let plan = Plan { pause, ..plan() };
        for scene in [Scene::Echo, Scene::Screen, Scene::OtherFlood] {
            let start = Instant::now();
            let latencies = slowed(scene, plan, Instant::now, Slow::default());
            let spent = start.elapsed();
            // Sin callar, los hilos no se dormirían, y la cifra saldría varias
            // veces mejor de lo que es sin que lo notara nada más. Y si una
            // latencia llevara dentro su silencio, se contaría dos veces y no
            // cabrían en lo que ha tardado todo. No se compara ninguna con la
            // pausa: en una máquina cargada, una buena puede durar más.
            let silences = 1 + plan.warm_up + plan.count;
            let least = pause * silences as u32 + latencies.iter().sum::<Duration>();
            assert!(spent >= least, "{scene:?}: {spent:?}, {latencies:?}");
        }
    }

    /// Ni se cuentan los últimos de menos: aquí las veces de calentar son las
    /// únicas en las que el núcleo no tarda de más.
    #[test]
    fn las_veces_de_calentar_no_cuentan() {
        let plan = Plan {
            warm_up: 2,
            ..plan()
        };
        for scene in [Scene::Echo, Scene::Screen] {
            let steps = latency(scene).steps(plan);
            let warm_up = steps[..=plan.warm_up].iter();
            let after = warm_up.map(|step| (step.before.len() + step.timed.len()) as u64);
            let slow = Slow {
                feed: DELAY,
                after: after.sum(),
                ..Slow::default()
            };
            let latencies = slowed(scene, plan, Instant::now, slow);
            assert!(
                latencies.iter().all(|latency| *latency >= DELAY),
                "{scene:?}: {latencies:?}"
            );
        }
    }

    /// En su inundación, el eco espera a que se procese lo que tiene delante. El
    /// reloj no se para con los fotogramas que llegan antes, uno por trozo.
    #[test]
    fn el_eco_de_una_inundacion_espera_a_lo_que_tiene_delante() {
        // Todo cabe en la cola de `tg-term`: mientras se procesa el primer trozo,
        // al lector le da tiempo a dar el resto. Si se callara entre un eco y
        // otro, cada uno tendría delante solo lo suyo.
        let feed = 3 * DELAY;
        let plan = Plan {
            flood: 3 * (64 << 10),
            pause: 10 * feed,
            ..plan()
        };
        let slow = Slow {
            feed,
            ..Slow::default()
        };
        let latencies = slowed(Scene::OwnFlood, plan, Instant::now, slow);
        // Cada eco lleva delante tres trozos más que el anterior, y el primero
        // que cuenta, seis. Se piden tres menos, por si el lector va despacio.
        for (latency, chunks) in latencies.iter().zip([3, 6, 9]) {
            assert!(*latency >= chunks * feed, "{latencies:?}");
        }
    }

    /// Lo que se ve antes de cada paso no vale para parar el reloj, y lo que se
    /// ve después, sí.
    #[test]
    fn el_reloj_solo_se_para_con_el_fotograma_que_ensena_el_paso() {
        for scene in SCENES {
            let latency = latency(scene);
            let steps = latency.steps(plan());
            assert_eq!(steps.len(), 1 + 1 + 3, "{scene:?}");
            let (expected, _) = latency.rehearse(&steps).unwrap();
            let mut terminal = new_terminal(80, 24, 100).unwrap();
            // Sin haberle dado nunca la hora, un núcleo no retiene nada.
            terminal.tick(Instant::now());
            let mut shown = |bytes: &[u8], expected| {
                terminal.feed(bytes, &mut Vec::new()).unwrap();
                let screen = terminal.snapshot(SnapshotKind::Full).unwrap();
                // Con la salida retenida no sale ningún fotograma: una interfaz
                // la suelta con el último byte de cada pantalla.
                !screen.sync_held && latency.shows(Seen::of(&screen), expected)
            };
            for (index, (step, expected)) in steps.iter().zip(expected).enumerate() {
                // Ni antes, ni con lo de delante, ni con todo menos un byte.
                let (last, rest) = step.timed.split_last().unwrap();
                for bytes in [&[], &*step.before, rest] {
                    assert!(!shown(bytes, expected), "{scene:?} {index}");
                }
                assert!(shown(&[*last], expected), "{scene:?} {index}");
            }
        }
    }

    #[test]
    fn un_paso_que_no_se_nota_es_un_error() {
        let step = |timed: &[u8]| Step {
            before: Arc::default(),
            timed: timed.to_vec(),
        };
        for (scene, bytes) in [(Scene::Echo, &b"\x1b[m"[..]), (Scene::OwnFlood, b"x")] {
            let lines = "\r\n".repeat(30);
            let error = latency(scene).rehearse(&[step(lines.as_bytes()), step(bytes)]);
            assert_eq!(
                error.unwrap_err().to_string(),
                "un paso no cambia nada de lo que se ve"
            );
        }
        let asks = latency(Scene::Echo).rehearse(&[step(b"a\x1b[6n")]);
        assert_eq!(
            asks.unwrap_err().to_string(),
            "el terminal ha contestado, y nadie pregunta"
        );
    }

    #[test]
    fn con_reloj_y_sin_el_se_hace_el_mismo_trabajo() {
        for scene in SCENES {
            let latency = latency(scene);
            let (timed, latencies) = latency
                .pass(plan(), Some(Instant::now), new_backend)
                .unwrap();
            assert_eq!(latencies.len(), 3, "{scene:?}");
            let (work, latencies) = latency.pass(plan(), None, new_backend).unwrap();
            assert_eq!((work.clone(), latencies), (timed, Vec::new()), "{scene:?}");
            // Una fila por eco, y la pantalla entera cuando se repinta.
            let rows = match scene {
                Scene::Echo | Scene::OtherFlood => 3,
                Scene::Screen => 3 * 24,
                Scene::OwnFlood => 0,
            };
            assert_eq!((work.frames, work.rows), (3, rows), "{scene:?}");
            let steps = latency.steps(plan());
            let bytes = steps
                .iter()
                .map(|step| step.before.len() + step.timed.len());
            assert_eq!(work.bytes, bytes.sum::<usize>() as u64, "{scene:?}");
        }
    }

    /// Sin el otro terminal, o sin que nadie lo mire, el trabajo sería el mismo:
    /// solo se nota aquí.
    #[test]
    fn el_otro_terminal_no_para_de_escribir_y_alguien_lo_mira() {
        for scene in SCENES {
            let all: Arc<Mutex<Vec<Arc<Done>>>> = Arc::default();
            let created = Arc::clone(&all);
            let new_backend = move |size, options, input| {
                let done = Arc::<Done>::default();
                created.lock().unwrap().push(Arc::clone(&done));
                Ok(Box::new(Slowed {
                    core: new_backend(size, options, input)?,
                    slow: Slow::default(),
                    done,
                }) as Box<dyn TerminalBackend>)
            };
            let (work, _) = latency(scene).pass(plan(), None, new_backend).unwrap();
            let all = all.lock().unwrap();
            let of = |index: usize| {
                let done = &all[index];
                let load = |count: &AtomicU64| count.load(Ordering::Relaxed);
                (load(&done.bytes), load(&done.frames))
            };
            assert_eq!(of(0).0, work.bytes, "{scene:?}");
            if scene != Scene::OtherFlood {
                assert_eq!(all.len(), 1, "{scene:?}");
                continue;
            }
            assert_eq!(all.len(), 2);
            // Ya inundaba cuando al que se mide le llegó lo primero. Y se le pide
            // un fotograma por trozo, más o menos: al menos, varios.
            let led = all[1].led.get();
            assert!(led.is_some() && led <= all[0].first.get());
            let frames = of(1).1;
            assert!(frames >= 5, "{frames}");
        }
    }

    #[test]
    fn es_un_error_ver_algo_antes_de_que_el_programa_lo_escriba() {
        let ahead: Now = || {
            let hour = Duration::from_secs(3600);
            Instant::now() + if is_reader() { hour } else { Duration::ZERO }
        };
        for scene in SCENES {
            let error = latency(scene).pass(plan(), Some(ahead), new_backend);
            assert_eq!(
                error.unwrap_err().to_string(),
                "se ha visto algo que el programa no había escrito",
                "{scene:?}"
            );
        }
    }

    /// En su inundación el reloj se para por la numeración de las líneas. Que lo
    /// demás de la pantalla sea lo que toca se mira al acabar: aquí no lo es,
    /// porque este núcleo guarda más historial que el que ensaya.
    #[test]
    fn es_un_error_que_la_pantalla_no_acabe_como_en_el_ensayo() {
        let other = |size, _, input| new_backend(size, options(10_000), input);
        let error = latency(Scene::OwnFlood).pass(plan(), None, other);
        assert_eq!(
            error.unwrap_err().to_string(),
            "la pantalla no ha acabado como tenía que acabar"
        );
    }

    #[test]
    fn si_el_terminal_falla_se_dice_y_no_se_queda_esperando() {
        let broken = |_, _, _| Err(tg_vt::Error::new("crear", "no va"));
        let error = latency(Scene::Echo).pass(plan(), None, broken);
        assert!(error.unwrap_err().to_string().contains("no va"));
    }

    #[test]
    fn el_percentil_es_la_latencia_que_no_superan_esas_de_cada_cien() {
        let of = |count: u64| {
            // Desordenadas: 7 y 1000 no tienen divisores comunes.
            let latencies = (0..count).map(|index| Duration::from_micros(index * 7 % count + 1));
            let percentiles = Percentiles::of(latencies.collect())?;
            Some((percentiles.p50, percentiles.p90, percentiles.p99))
        };
        assert_eq!(of(1000), Some((500.0, 900.0, 990.0)));
        assert_eq!(of(300), Some((150.0, 270.0, 297.0)));
        assert_eq!(of(3), Some((2.0, 3.0, 3.0)));
        assert_eq!(of(1), Some((1.0, 1.0, 1.0)));
        assert_eq!(of(0), None);
    }

    #[test]
    fn las_teclas_escriben_una_linea_y_la_borran() {
        let keys: Vec<Vec<u8>> = (0..121).map(echo).collect();
        assert_eq!(keys[..3].concat(), b"abc");
        assert_eq!(keys[26], b"a");
        assert!(keys[..60].iter().all(|key| key.len() == 1));
        assert!(keys[60..120].iter().all(|key| key == b"\x08 \x08"));
        assert_eq!(keys[120], b"a");
    }

    #[test]
    fn el_ejecutor_duerme_hasta_que_lo_despiertan_desde_otro_hilo() {
        let start = Instant::now();
        let mut waker = None;
        let value = block_on(std::future::poll_fn(|context| {
            if waker.is_some() {
                return Poll::Ready(7);
            }
            let other = context.waker().clone();
            waker = Some(thread::spawn(move || {
                thread::sleep(DELAY);
                other.wake();
            }));
            Poll::Pending
        }));
        assert_eq!(value.unwrap(), 7);
        assert!(start.elapsed() >= DELAY);
    }

    #[test]
    fn el_terminal_se_abre_con_las_opciones_de_los_demas_benchmarks() {
        let spec = Latency {
            history: 10_000,
            ..latency(Scene::Echo)
        }
        .spec()
        .unwrap();
        assert_eq!(spec.options, options(10_000));
        assert_eq!((spec.spawn.size.cols(), spec.spawn.size.rows()), (80, 24));
        assert_eq!(spec.record_to, None);
        assert_eq!(spec.hidden_queries, HiddenQueries::default());
    }
}
