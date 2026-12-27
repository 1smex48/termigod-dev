//! Lo que se le hace a un terminal en cada pasada: darle bytes y sacarle
//! fotogramas.

use std::borrow::Cow;
use std::hint::black_box;
use std::time::{Duration, Instant};

use tg_vt::{Color, Frame, GridSize, InputConfig, SnapshotKind, TerminalBackend, TerminalOptions};

use crate::loads::{Load, Screens};
use crate::record::Work;
use crate::{Error, Result};

/// Lo que se le da al terminal de una vez: como una lectura grande del
/// pseudoterminal, y lo mismo que en S3.
const CHUNK: usize = 64 * 1024;
/// Cada cuántos trozos se recogen los eventos, como en S3. Si no, se acumulan.
const CHUNKS_PER_DRAIN: usize = 16;
/// Apaga el modo 2027, con el que un fotograma de libghostty puede salir
/// atrasado (nota 0004, «Decisiones (2026-12-17)», punto 2).
const GRAPHEMES_OFF: &[u8] = b"\x1b[?2027l";
/// Cuántos fotogramas no se sueltan todavía, los últimos: como en la app, donde
/// la vista tiene uno mientras se saca el siguiente.
///
/// Si no queda ninguno, el montón de Windows devuelve al sistema la memoria de
/// cada fotograma que se suelta y el siguiente la vuelve a pedir página a
/// página: medido, hasta una cuarta parte más de tiempo.
const HELD: usize = 2;

/// Cuenta el tiempo de lo que se mide. Parado, ni siquiera mira la hora: la
/// pasada pequeña no usa el reloj.
#[derive(Debug)]
pub(crate) struct Clock {
    /// De dónde sale la hora. `None`: está parado.
    now: Option<fn() -> Instant>,
    spent: Duration,
}

impl Clock {
    pub(crate) fn running() -> Self {
        Self {
            now: Some(Instant::now),
            spent: Duration::ZERO,
        }
    }

    pub(crate) const fn stopped() -> Self {
        Self {
            now: None,
            spent: Duration::ZERO,
        }
    }

    /// Ejecuta `work` y suma lo que tarda.
    fn time<R>(&mut self, work: impl FnOnce() -> R) -> R {
        let Some(now) = self.now else {
            return work();
        };
        let start = now();
        let result = work();
        self.spent += now().duration_since(start);
        result
    }

    /// Lo que ha sumado.
    pub(crate) const fn spent(&self) -> Duration {
        self.spent
    }
}

/// Un terminal nuevo con el backend de este sistema y las opciones de la app:
/// el modo 2027 encendido y sin imágenes. Nunca se le da la hora con `tick`,
/// así que no retiene la salida sincronizada.
pub(crate) fn new_terminal(
    cols: u16,
    rows: u16,
    history: usize,
) -> Result<Box<dyn TerminalBackend>> {
    let size = GridSize::new(cols, rows).map_err(|error| Error::new(error.to_string()))?;
    Ok(new_backend(size, options(history), InputConfig::ALL)?)
}

/// Las opciones de la app, con `history` líneas de historial.
pub(crate) const fn options(history: usize) -> TerminalOptions {
    TerminalOptions {
        scrollback_lines: history,
        scrollback_max_bytes: None,
        grapheme_clustering: true,
        // No se cambia el tamaño en ningún benchmark.
        resize_pulls_scrollback: false,
        kitty_image_storage_limit: 0,
    }
}

// Los sistemas en los que el `build.rs` de `tg-vt-ghostty` enlaza la
// biblioteca; en los demás, ese crate está vacío y todo benchmark falla.
#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64"),
))]
pub(crate) fn new_backend(
    size: GridSize,
    options: TerminalOptions,
    input: InputConfig,
) -> tg_vt::Result<Box<dyn TerminalBackend>> {
    let backend = tg_vt_ghostty::GhosttyBackend::new(size, options, input)?;
    Ok(Box::new(backend))
}

#[cfg(not(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64"),
)))]
pub(crate) fn new_backend(
    _size: GridSize,
    _options: TerminalOptions,
    _input: InputConfig,
) -> tg_vt::Result<Box<dyn TerminalBackend>> {
    Err(tg_vt::Error::new(
        "crear el terminal",
        "este sistema no tiene ningún backend",
    ))
}

/// Da `block` una y otra vez, en trozos, hasta pasar de `total` bytes, siempre
/// con bloques enteros. Devuelve cuántos dio y cuántos eventos salieron.
pub(crate) fn feed_blocks(
    terminal: &mut dyn TerminalBackend,
    block: &[u8],
    total: usize,
) -> Result<(usize, usize)> {
    let mut replies = Vec::new();
    let (mut fed, mut events) = (0, 0);
    while fed < total {
        for (index, chunk) in block.chunks(CHUNK).enumerate() {
            terminal.feed(black_box(chunk), &mut replies)?;
            fed += chunk.len();
            if index % CHUNKS_PER_DRAIN == CHUNKS_PER_DRAIN - 1 {
                events += terminal.drain_events().len();
            }
        }
        events += terminal.drain_events().len();
    }
    if !replies.is_empty() {
        return Err(Error::new(
            "el terminal ha contestado, y ninguna carga le pregunta nada",
        ));
    }
    Ok((fed, events))
}

/// Un benchmark de caudal.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Feed {
    pub(crate) load: Load,
    pub(crate) cols: u16,
    pub(crate) rows: u16,
    /// Líneas de historial.
    pub(crate) history: usize,
    /// Bytes de cada pasada al medir.
    pub(crate) total: usize,
    /// Bytes de la pasada pequeña.
    pub(crate) quick_total: usize,
}

impl Feed {
    /// El terminal de una pasada.
    pub(crate) fn terminal(self) -> Result<Box<dyn TerminalBackend>> {
        new_terminal(self.cols, self.rows, self.history)
    }

    /// Da a `terminal`, recién creado, `block` una y otra vez hasta llegar a
    /// `total` bytes. Se mide todo lo que tarda en recibirlos, y nada más: ni
    /// crearlo ni generar la carga, que ya llegan hechos, ni comprobar lo que
    /// queda.
    ///
    /// La carga se genera una vez y se repite para que generarla, que no es lo
    /// que se mide, pese poco en las instrucciones de la pasada pequeña.
    pub(crate) fn pass(
        self,
        terminal: &mut dyn TerminalBackend,
        block: &[u8],
        total: usize,
        clock: &mut Clock,
    ) -> Result<Work> {
        let (bytes, events) = clock.time(|| feed_blocks(terminal, block, total))?;
        let mut work = finish(terminal)?;
        let expected = self.lines_kept();
        if work.lines != expected {
            return Err(Error::new(format!(
                "el terminal conserva {} líneas y tenían que ser {expected}",
                work.lines
            )));
        }
        work.bytes = bytes as u64;
        work.events = events as u64;
        Ok(work)
    }

    /// Las líneas que quedan al acabar, pantalla incluida.
    fn lines_kept(self) -> u64 {
        let history = match self.load {
            // Dan de sobra para llenar el historial, también en la pasada
            // pequeña.
            Load::Ascii | Load::Mixed => self.history,
            // La pantalla alternativa no tiene historial, y las demás no pasan
            // nunca de la última fila.
            Load::Tui | Load::Clear | Load::Backspace | Load::Repeat => 0,
        };
        (history + usize::from(self.rows)) as u64
    }
}

/// Qué fotogramas saca un benchmark de `snapshot`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Frames {
    /// Completos, con otra pantalla entera escrita antes de cada uno.
    ///
    /// S3 pedía el mismo una y otra vez sin que cambiara nada. Aquí eso no
    /// mediría la lectura: `tg-vt-ghostty` guarda lo entregado y solo lee de la
    /// biblioteca las filas que cambian.
    Full,
    /// Con lo cambiado, tras cambiar una fila.
    Partial,
    /// Como [`Partial`](Self::Partial), con el modo 2027 apagado.
    Fresh,
}

/// Un benchmark de `snapshot`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Shots {
    pub(crate) frames: Frames,
    pub(crate) cols: u16,
    pub(crate) rows: u16,
}

impl Shots {
    /// El terminal de una pasada.
    pub(crate) fn terminal(self) -> Result<Box<dyn TerminalBackend>> {
        new_terminal(self.cols, self.rows, 0)
    }

    /// Saca de `terminal`, recién creado, `warm_up` fotogramas que no se miden
    /// y después `count` que sí. Se mide cada llamada a `snapshot`, y no lo que
    /// se escribe entre una y otra ni soltar el fotograma.
    pub(crate) fn pass(
        self,
        terminal: &mut dyn TerminalBackend,
        warm_up: usize,
        count: usize,
        clock: &mut Clock,
    ) -> Result<Work> {
        let screens = Screens::new(self.cols, self.rows);
        let mut replies = Vec::new();
        terminal.feed(screens.start(), &mut replies)?;
        let mut bytes = screens.start().len();
        if self.frames == Frames::Fresh {
            terminal.feed(GRAPHEMES_OFF, &mut replies)?;
            bytes += GRAPHEMES_OFF.len();
        }
        let first = terminal.snapshot(SnapshotKind::Full)?;
        // La pantalla está llena y el modo 2027, como toca: con otra cosa no se
        // mediría lo que dice el benchmark.
        let cells = usize::from(self.cols) * usize::from(self.rows);
        if cells_with_text(&first) * 2 < cells {
            return Err(Error::new("la pantalla está casi vacía"));
        }
        if first.modes.grapheme_cluster == (self.frames == Frames::Fresh) {
            return Err(Error::new("el modo 2027 no está como tenía que estar"));
        }

        let (kind, expected) = match self.frames {
            Frames::Full => (SnapshotKind::Full, usize::from(self.rows)),
            Frames::Partial | Frames::Fresh => (SnapshotKind::SinceLast, 1),
        };
        let mut unmeasured = Clock::stopped();
        let mut held = [const { None }; HELD];
        for index in 0..warm_up + count {
            let clock = if index < warm_up {
                &mut unmeasured
            } else {
                &mut *clock
            };
            let written = match self.frames {
                Frames::Full => Cow::Borrowed(screens.turn(index)),
                Frames::Partial | Frames::Fresh => Cow::Owned(change_one_row(index, self.rows)),
            };
            terminal.feed(&written, &mut replies)?;
            bytes += written.len();
            let frame = black_box(clock.time(|| terminal.snapshot(black_box(kind)))?);
            if frame.rows.len() != expected {
                return Err(Error::new(format!(
                    "un fotograma trae {} filas y tenía que traer {expected}",
                    frame.rows.len()
                )));
            }
            // Aquí se suelta el que ocupaba ese sitio.
            held[index % HELD] = Some(frame);
        }

        let mut work = finish(terminal)?;
        work.bytes = bytes as u64;
        work.frames = count as u64;
        work.rows = (count * expected) as u64;
        Ok(work)
    }
}

/// Cambia una fila, otra cada vez, como en S3.
fn change_one_row(index: usize, rows: u16) -> Vec<u8> {
    let row = 2 + index % usize::from(rows - 4);
    format!("\x1b[{row};3H\x1b[32mcambio {index:08}\x1b[0m").into_bytes()
}

/// Lo que queda en el terminal al acabar una pasada: sus líneas y la huella de
/// lo que se ve. Falla si no se ve nada.
pub(crate) fn finish(terminal: &mut dyn TerminalBackend) -> Result<Work> {
    let frame = terminal.snapshot(SnapshotKind::Full)?;
    if cells_with_text(&frame) == 0 {
        return Err(Error::new("la pantalla ha quedado vacía"));
    }
    Ok(work_of(&frame))
}

/// Las líneas y la huella de un fotograma completo.
pub(crate) fn work_of(frame: &Frame) -> Work {
    Work {
        lines: frame.lines.range().len(),
        digest: format!("{:016x}", digest(frame)),
        ..Work::default()
    }
}

/// Cuántas celdas llevan algo escrito.
fn cells_with_text(frame: &Frame) -> usize {
    let cells = frame.rows.iter().flat_map(|row| &row.cells);
    cells.filter(|cell| cell.ch != ' ').count()
}

/// Una huella de lo que pinta un fotograma: el texto, los colores y los
/// atributos de cada celda, el cursor, el título y las líneas. FNV-1a, y no el
/// hash de la biblioteca estándar, que puede cambiar con la versión de Rust.
pub(crate) fn digest(frame: &Frame) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mut add = |value: u64| hash = (hash ^ value).wrapping_mul(0x0000_0100_0000_01b3);
    let color = |color: Color| match color {
        Color::Default => 0,
        Color::Indexed(index) => 1 << 24 | u64::from(index),
        Color::Rgb(r, g, b) => 2 << 24 | u64::from(u32::from_be_bytes([0, r, g, b])),
    };
    for row in &frame.rows {
        for cell in &row.cells {
            add(u64::from(u32::from(cell.ch)));
            add(color(cell.fg));
            add(color(cell.bg));
            add(u64::from(cell.attrs.bits()));
        }
    }
    add(u64::from(frame.cursor.x));
    add(u64::from(frame.cursor.y));
    frame.title.bytes().for_each(|byte| add(u64::from(byte)));
    add(frame.lines.first);
    add(frame.lines.last);
    hash
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    /// La hora de mentira, que solo avanza cuando alguien la adelanta.
    fn fake_now() -> Instant {
        START.with(|start| *start) + ELAPSED.get()
    }

    fn pass_time(time: Duration) {
        ELAPSED.set(ELAPSED.get() + time);
    }

    thread_local! {
        static START: Instant = Instant::now();
        static ELAPSED: Cell<Duration> = const { Cell::new(Duration::ZERO) };
    }

    const FAKE_CLOCK: Clock = Clock {
        now: Some(fake_now),
        spent: Duration::ZERO,
    };

    #[test]
    fn el_reloj_parado_no_cuenta_nada_y_en_marcha_cuenta_solo_lo_que_mide() {
        let second = Duration::from_secs(1);
        let mut stopped = Clock::stopped();
        assert_eq!(stopped.time(|| 7), 7);
        assert_eq!(stopped.spent(), Duration::ZERO);

        let mut running = FAKE_CLOCK;
        pass_time(second);
        assert_eq!(running.spent(), Duration::ZERO);
        running.time(|| pass_time(second));
        pass_time(second);
        running.time(|| pass_time(second));
        assert_eq!(running.spent(), second * 2);

        // El de verdad mira la hora de verdad.
        let wait = Duration::from_millis(2);
        let mut real = Clock::running();
        real.time(|| std::thread::sleep(wait));
        assert!(real.spent() >= wait);
    }

    /// Lo que hace mal un [`FakeTerminal`].
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Flaw {
        None,
        /// Contesta algo.
        Reply,
        /// Su pantalla está vacía.
        Empty,
        /// Tiene texto, pero en menos de la mitad de las celdas.
        AlmostEmpty,
        /// Le falta una fila a cada fotograma que se mide.
        MissingRow,
        /// Le sobra una.
        ExtraRow,
        /// No hace caso del modo 2027.
        StuckMode,
    }

    /// Un terminal de mentira en el que cada llamada dura siempre lo mismo, en
    /// la hora de mentira. Lo que duran no se confunde al sumarlo: dice cuántas
    /// de cada una cayeron dentro del reloj.
    struct FakeTerminal {
        size: GridSize,
        /// Las líneas que dice que conserva.
        lines: u64,
        flaw: Flaw,
        graphemes: bool,
        snapshots: usize,
    }

    const FEED: Duration = Duration::from_secs(1);
    const DRAIN: Duration = Duration::from_millis(1);
    const SNAPSHOT: Duration = Duration::from_nanos(1);

    impl FakeTerminal {
        fn new(lines: u64, flaw: Flaw) -> Self {
            Self {
                size: GridSize::new(20, 10).unwrap(),
                lines,
                flaw,
                graphemes: true,
                snapshots: 0,
            }
        }
    }

    impl TerminalBackend for FakeTerminal {
        fn feed(&mut self, bytes: &[u8], replies: &mut Vec<u8>) -> tg_vt::Result<()> {
            pass_time(FEED);
            if bytes == GRAPHEMES_OFF && self.flaw != Flaw::StuckMode {
                self.graphemes = false;
            }
            if self.flaw == Flaw::Reply {
                replies.push(b'r');
            }
            Ok(())
        }

        fn snapshot(&mut self, kind: SnapshotKind) -> tg_vt::Result<Frame> {
            pass_time(SNAPSHOT);
            self.snapshots += 1;
            let mut frame = Frame::blank(self.size);
            frame.modes.grapheme_cluster = self.graphemes;
            frame.lines.last = self.lines - 1;
            let written = match self.flaw {
                Flaw::Empty => 0,
                Flaw::AlmostEmpty => 4,
                _ => 10,
            };
            for row in frame.rows.iter_mut().take(written) {
                row.cells.iter_mut().for_each(|cell| cell.ch = 'x');
            }
            if kind == SnapshotKind::SinceLast {
                frame.rows.drain(1..);
            }
            // El primero, con el que se mira la pantalla, sale bien.
            match self.flaw {
                Flaw::MissingRow if self.snapshots > 1 => drop(frame.rows.pop()),
                Flaw::ExtraRow if self.snapshots > 1 => frame.rows.push(frame.rows[0].clone()),
                _ => {}
            }
            Ok(frame)
        }

        fn drain_events(&mut self) -> Vec<tg_vt::TermEvent> {
            pass_time(DRAIN);
            vec![tg_vt::TermEvent::Bell]
        }

        // Lo que ningún benchmark con reloj llama.

        fn line_bounds(&self) -> tg_vt::LineBounds {
            unimplemented!()
        }

        fn resize(&mut self, _: GridSize, _: tg_vt::CellPixels) -> tg_vt::Result<()> {
            unimplemented!()
        }

        fn encode_input(&mut self, _: &tg_vt::InputEvent, _: &mut Vec<u8>) -> tg_vt::Result<()> {
            unimplemented!()
        }

        fn next_deadline(&self) -> Option<Instant> {
            unimplemented!()
        }

        fn tick(&mut self, _: Instant) {
            unimplemented!()
        }

        fn set_color_scheme(&mut self, _: tg_vt::ColorScheme) -> tg_vt::Result<()> {
            unimplemented!()
        }

        fn scrollback_text(&self, _: tg_vt::LineRange) -> String {
            unimplemented!()
        }
    }

    /// Una pasada de caudal con un terminal de mentira: dos bloques de 17
    /// trozos y pico. Con ella, lo que contó el reloj.
    fn fake_feed(load: Load, lines: u64, flaw: Flaw) -> (Result<Work>, Duration) {
        let feed = Feed {
            load,
            cols: 20,
            rows: 10,
            history: 100,
            total: 0,
            quick_total: 0,
        };
        let block = vec![b'x'; 17 * CHUNK + 1];
        let mut clock = FAKE_CLOCK;
        let mut terminal = FakeTerminal::new(lines, flaw);
        let work = feed.pass(&mut terminal, &block, block.len() + 1, &mut clock);
        (work, clock.spent())
    }

    #[test]
    fn el_caudal_mide_dar_la_carga_y_recoger_los_eventos_y_nada_mas() {
        let (work, spent) = fake_feed(Load::Ascii, 110, Flaw::None);
        let work = work.unwrap();
        // 18 trozos por bloque; los eventos, cada 16 y al acabar cada bloque.
        assert_eq!(spent, FEED * 36 + DRAIN * 4);
        assert_eq!(work.bytes as usize, 2 * (17 * CHUNK + 1));
        assert_eq!((work.events, work.lines), (4, 110));
    }

    #[test]
    fn una_pasada_de_caudal_falla_si_no_ha_hecho_lo_suyo() {
        let error = |load, lines, flaw| fake_feed(load, lines, flaw).0.unwrap_err().to_string();
        assert_eq!(
            error(Load::Ascii, 110, Flaw::Reply),
            "el terminal ha contestado, y ninguna carga le pregunta nada"
        );
        assert_eq!(
            error(Load::Ascii, 110, Flaw::Empty),
            "la pantalla ha quedado vacía"
        );
        // El historial queda lleno, o vacío si la carga no lo usa.
        for (load, expected) in [
            (Load::Ascii, 110),
            (Load::Mixed, 110),
            (Load::Tui, 10),
            (Load::Clear, 10),
            (Load::Backspace, 10),
            (Load::Repeat, 10),
        ] {
            assert!(fake_feed(load, expected, Flaw::None).0.is_ok(), "{load:?}");
            for lines in [expected - 1, expected + 1] {
                assert_eq!(
                    error(load, lines, Flaw::None),
                    format!("el terminal conserva {lines} líneas y tenían que ser {expected}")
                );
            }
        }
    }

    /// Una pasada de `snapshot` con `terminal`: 3 fotogramas de calentamiento y
    /// 5 que se miden. Con ella, lo que contó el reloj.
    fn fake_shots(frames: Frames, terminal: &mut FakeTerminal) -> (Result<Work>, Duration) {
        let shots = Shots {
            frames,
            cols: 20,
            rows: 10,
        };
        let mut clock = FAKE_CLOCK;
        let work = shots.pass(terminal, 3, 5, &mut clock);
        (work, clock.spent())
    }

    #[test]
    fn el_coste_de_snapshot_mide_solo_los_fotogramas_que_cuenta() {
        for (frames, rows) in [(Frames::Full, 10), (Frames::Partial, 1), (Frames::Fresh, 1)] {
            let mut terminal = FakeTerminal::new(10, Flaw::None);
            let (work, spent) = fake_shots(frames, &mut terminal);
            let work = work.unwrap();
            assert_eq!(spent, SNAPSHOT * 5, "{frames:?}");
            assert_eq!((work.frames, work.rows), (5, 5 * rows), "{frames:?}");
            // Más los de calentar, el que mira la pantalla y el del final.
            assert_eq!(terminal.snapshots, 5 + 3 + 2, "{frames:?}");
        }
    }

    #[test]
    fn una_pasada_de_snapshot_falla_si_no_mide_lo_que_dice() {
        let error = |frames, mut terminal: FakeTerminal| {
            let work = fake_shots(frames, &mut terminal).0;
            work.unwrap_err().to_string()
        };
        for (frames, rows) in [(Frames::Full, 10), (Frames::Partial, 1), (Frames::Fresh, 1)] {
            let error = |flaw| error(frames, FakeTerminal::new(10, flaw));
            assert_eq!(error(Flaw::Empty), "la pantalla está casi vacía");
            assert_eq!(error(Flaw::AlmostEmpty), "la pantalla está casi vacía");
            for (flaw, got) in [(Flaw::MissingRow, rows - 1), (Flaw::ExtraRow, rows + 1)] {
                assert_eq!(
                    error(flaw),
                    format!("un fotograma trae {got} filas y tenía que traer {rows}")
                );
            }
        }
        // El modo 2027, encendido o apagado cuando no toca.
        let wrong = "el modo 2027 no está como tenía que estar";
        let stuck = FakeTerminal::new(10, Flaw::StuckMode);
        assert_eq!(error(Frames::Fresh, stuck), wrong);
        let mut off = FakeTerminal::new(10, Flaw::None);
        off.graphemes = false;
        assert_eq!(error(Frames::Partial, off), wrong);
    }

    /// Lo que decide qué se mide, escrito otra vez: con otro valor las medidas
    /// no se comparan con las guardadas, así que cambiarlo es a propósito.
    #[test]
    fn como_se_da_la_carga_y_con_que_opciones_no_cambia() {
        assert_eq!((CHUNK, CHUNKS_PER_DRAIN, HELD), (65_536, 16, 2));
        for history in [0, 10_000] {
            let mut terminal = new_terminal(80, 24, history).unwrap();
            let frame = terminal.snapshot(SnapshotKind::Full).unwrap();
            assert!(frame.modes.grapheme_cluster, "{history}");
        }
        // Los de `snapshot` no tienen historial.
        let shots = Shots {
            frames: Frames::Full,
            cols: 80,
            rows: 24,
        };
        let mut terminal = shots.terminal().unwrap();
        let lines = b"a\r\n".repeat(100);
        terminal.feed(&lines, &mut Vec::new()).unwrap();
        assert_eq!(terminal.line_bounds().range().len(), 24);
    }

    /// Si se perdiera un trozo, el caudal saldría mejor de lo que es.
    #[test]
    fn al_terminal_le_llega_la_carga_entera_y_en_orden() {
        let feed = Feed {
            load: Load::Mixed,
            cols: 120,
            rows: 40,
            history: 500,
            total: 0,
            quick_total: 0,
        };
        // Cuatro trozos por bloque, y dos bloques.
        let block = feed.load.bytes(200 << 10);
        assert_eq!(block.chunks(CHUNK).len(), 4);
        let mut terminal = feed.terminal().unwrap();
        let work = feed
            .pass(
                terminal.as_mut(),
                &block,
                block.len() + 1,
                &mut Clock::stopped(),
            )
            .unwrap();
        assert_eq!(work.bytes as usize, 2 * block.len());

        let mut whole = new_terminal(120, 40, 500).unwrap();
        whole.feed(&block.repeat(2), &mut Vec::new()).unwrap();
        let whole = finish(whole.as_mut()).unwrap();
        assert_eq!((work.lines, work.digest), (whole.lines, whole.digest));
    }

    #[test]
    fn un_terminal_en_el_que_no_se_ve_nada_es_un_fallo() {
        let mut terminal = new_terminal(80, 24, 0).unwrap();
        assert!(finish(terminal.as_mut()).is_err());
        terminal.feed(b"a", &mut Vec::new()).unwrap();
        assert!(finish(terminal.as_mut()).is_ok());
    }

    /// Un fotograma completo que trajera filas ya entregadas costaría menos: el
    /// backend no las vuelve a leer.
    #[test]
    fn de_una_pantalla_a_otra_cambian_todas_las_filas() {
        for (cols, rows) in [(120, 40), (200, 60)] {
            let screens = Screens::new(cols, rows);
            let mut terminal = new_terminal(cols, rows, 0).unwrap();
            let mut replies = Vec::new();
            terminal.feed(screens.start(), &mut replies).unwrap();
            terminal.snapshot(SnapshotKind::Full).unwrap();
            for index in 0..4 {
                terminal.feed(screens.turn(index), &mut replies).unwrap();
                let frame = terminal.snapshot(SnapshotKind::SinceLast).unwrap();
                assert_eq!(frame.rows.len(), usize::from(rows), "vuelta {index}");
            }
        }
    }

    #[test]
    fn la_huella_cambia_con_todo_lo_que_se_pinta() {
        let size = GridSize::new(3, 2).unwrap();
        let blank = Frame::blank(size);
        type Change = fn(&mut Frame);
        let changes: [(&str, Change); 10] = [
            ("nada", |_| {}),
            ("texto", |frame| frame.rows[0].cells[1].ch = 'a'),
            ("texto en otra celda", |frame| {
                frame.rows[1].cells[1].ch = 'a';
            }),
            ("color del texto", |frame| {
                frame.rows[0].cells[0].fg = Color::Indexed(1);
            }),
            ("color del fondo", |frame| {
                frame.rows[0].cells[0].bg = Color::Indexed(1);
            }),
            ("color directo", |frame| {
                frame.rows[0].cells[0].fg = Color::Rgb(0, 0, 1);
            }),
            ("atributos", |frame| {
                frame.rows[0].cells[0].attrs = tg_vt::CellAttrs::BOLD;
            }),
            ("cursor", |frame| frame.cursor.x = 1),
            ("título", |frame| frame.title = "t".to_owned()),
            ("líneas", |frame| frame.lines.last += 1),
        ];
        let digests: std::collections::BTreeSet<u64> = changes
            .iter()
            .map(|(_, change)| {
                let mut frame = blank.clone();
                change(&mut frame);
                digest(&frame)
            })
            .collect();
        assert_eq!(digests.len(), changes.len());
        assert_eq!(digest(&blank), digest(&blank.clone()));
    }

    #[test]
    fn la_fila_que_cambia_nunca_es_de_las_primeras_ni_de_las_ultimas() {
        for index in 0..200 {
            let change = String::from_utf8(change_one_row(index, 40)).unwrap();
            let row: usize = change[2..].split(';').next().unwrap().parse().unwrap();
            assert!((2..=37).contains(&row), "{index}: {row}");
        }
        assert_eq!(
            change_one_row(37, 40),
            b"\x1b[3;3H\x1b[32mcambio 00000037\x1b[0m"
        );
    }
}
