//! El registro de `--perf-log`: cuándo se pinta la ventana.
//!
//! Una línea por cosa que pasa, en ASCII, con la forma `qué clave=valor clave=valor`. Las
//! horas (`at_ms`) son los milisegundos desde que empezó `main`:
//!
//! | Línea | Cuándo | Qué lleva |
//! |---|---|---|
//! | `app` | Al empezar | La versión, el sistema, la arquitectura, si es la compilación de `release` y la hora, en segundos desde 1970 |
//! | `mark` | Una vez en cada paso del arranque y del cierre | `name`: cuál |
//! | `window` | En el primer render, y en cada uno en el que haya cambiado | El tamaño en píxeles lógicos, la escala y el refresco de la pantalla en Hz, o `?` si el sistema no lo dice |
//! | `render` | Cada vez que se pinta la ventana | `n`: cuántos van. `took_us`: lo que se ha tardado en hacer el fotograma, sin mandarlo a la pantalla |
//! | `key` | Con cada tecla | Solo la hora |
//! | `end` | Al cerrarse la ventana | `renders`: cuántos ha habido |
//!
//! GPUI pinta la ventana entera cuando cambia cualquiera de sus vistas, así que si no hay
//! líneas `render`, no se ha pintado ninguna. **No lleva nunca** texto, títulos, rutas ni qué
//! tecla era.
//!
//! Escribe otro hilo, y en reposo no hace nada.

use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use gpui::{
    AnyView, App, Context, IntoElement, ParentElement as _, Render, Styled as _, Subscription,
    Window, canvas, div,
};

use crate::crash::unix_time;

/// El registro, abierto. Al soltarlo se acaba de escribir lo que falte.
pub(crate) struct PerfLog {
    start: Instant,
    /// `None` solo mientras se suelta.
    lines: Option<Sender<String>>,
    writer: Option<JoinHandle<()>>,
}

impl PerfLog {
    /// Empieza uno en `file`, en lugar de lo que hubiera. `start` es cuando empezó `main`.
    pub(crate) fn create(file: &Path, start: Instant) -> io::Result<Self> {
        let file = File::create(file)?;
        let (lines, queue) = mpsc::channel();
        let writer = thread::Builder::new()
            .name("perf-log".to_owned())
            .spawn(move || write_all(&queue, BufWriter::new(file)))?;
        let log = Self {
            start,
            lines: Some(lines),
            writer: Some(writer),
        };
        log.write(format!(
            "app version={} os={} arch={} release={} time={}",
            crate::VERSION,
            std::env::consts::OS,
            std::env::consts::ARCH,
            !cfg!(debug_assertions),
            unix_time(),
        ));
        Ok(log)
    }

    /// Apunta que se ha llegado a `name`, un paso del arranque o del cierre.
    pub(crate) fn mark(&self, name: &'static str) {
        self.write(format!("mark name={name} at_ms={}", self.now()));
    }

    fn now(&self) -> String {
        format!("{:.3}", self.start.elapsed().as_secs_f64() * 1000.)
    }

    fn write(&self, line: String) {
        if let Some(lines) = &self.lines {
            // Si el disco ha fallado, el que escribe ya no está y se deja de apuntar.
            _ = lines.send(line);
        }
    }
}

impl Drop for PerfLog {
    fn drop(&mut self) {
        self.lines = None;
        if let Some(writer) = self.writer.take() {
            _ = writer.join();
        }
    }
}

/// Escribe lo que llegue hasta que se suelte el registro o falle el disco. Lo manda al
/// archivo cada vez que se pone al día.
fn write_all(queue: &Receiver<String>, mut file: impl Write) {
    while let Ok(first) = queue.recv() {
        let written = std::iter::once(first)
            .chain(queue.try_iter())
            .try_for_each(|line| writeln!(file, "{line}"))
            .and_then(|()| file.flush());
        if written.is_err() {
            return;
        }
    }
}

/// La vista de más arriba cuando se mide: enseña otra y apunta cada vez que se pinta.
pub(crate) struct Measured {
    content: AnyView,
    log: Rc<PerfLog>,
    renders: u64,
    /// La última línea `window`, para no repetirla.
    window: String,
    _keys: Subscription,
}

impl Measured {
    pub(crate) fn new(content: AnyView, log: Rc<PerfLog>, cx: &mut Context<Self>) -> Self {
        let keys = cx.intercept_keystrokes({
            let log = Rc::clone(&log);
            move |_, _, _| log.write(format!("key at_ms={}", log.now()))
        });
        Self {
            content,
            log,
            renders: 0,
            window: String::new(),
            _keys: keys,
        }
    }
}

impl Drop for Measured {
    fn drop(&mut self) {
        self.log.write(format!(
            "end at_ms={} renders={}",
            self.log.now(),
            self.renders
        ));
    }
}

impl Render for Measured {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let started = Instant::now();
        self.renders += 1;
        let line = describe(window, cx);
        if line != self.window {
            self.log.write(line.clone());
            self.window = line;
        }
        let at = self.log.now();
        let (log, n) = (Rc::clone(&self.log), self.renders);
        // Se pinta la última, así que cuando le toca ya está pintado todo lo demás, menos lo
        // que va encima de la ventana, como un menú abierto.
        let last = canvas(
            |_, _, _| (),
            move |_, (), _, _| {
                let took = started.elapsed().as_micros();
                log.write(format!("render n={n} at_ms={at} took_us={took}"));
            },
        );
        div()
            .size_full()
            .child(self.content.clone())
            .child(last.absolute().size_0())
    }
}

fn describe(window: &Window, cx: &App) -> String {
    let size = window.viewport_size();
    let refresh = window
        .refresh_interval(cx)
        .filter(|interval| !interval.is_zero())
        .map_or_else(
            || "?".to_owned(),
            |interval| format!("{:.2}", 1. / interval.as_secs_f64()),
        );
    format!(
        "window width={} height={} scale={} refresh_hz={refresh}",
        f32::from(size.width),
        f32::from(size.height),
        window.scale_factor(),
    )
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::fs;
    use std::time::Duration;

    use gpui::{AppContext as _, Empty, Entity, TestAppContext};

    use super::*;
    use crate::testing::Folder;

    /// Una vista que se puede volver a pintar, con un texto que no puede salir.
    struct Content(Rc<Cell<u32>>);

    impl Render for Content {
        fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            window.set_window_title("título secreto");
            self.0.set(self.0.get() + 1);
            "texto secreto"
        }
    }

    fn is_number(text: &str) -> bool {
        text.parse::<f64>().is_ok()
    }

    /// Las claves de una línea, y que lo que llevan es un número o una palabra sabida.
    fn keys(line: &str) -> Vec<&str> {
        let words = [
            "true",
            "false",
            "?",
            "uno",
            std::env::consts::OS,
            std::env::consts::ARCH,
            env!("TERMIGOD_VERSION"),
        ];
        let mut parts = line.split(' ');
        let kind = parts.next().unwrap();
        std::iter::once(kind)
            .chain(parts.map(|part| {
                let (key, value) = part.split_once('=').unwrap();
                assert!(is_number(value) || words.contains(&value), "{line}");
                key
            }))
            .collect()
    }

    #[gpui::test]
    fn una_linea_por_render_y_ninguna_lleva_lo_que_se_ve(cx: &mut TestAppContext) {
        let folder = Folder::new("renders");
        let file = folder.path().join("perf.log");
        let log = Rc::new(PerfLog::create(&file, Instant::now()).unwrap());
        log.mark("uno");
        let painted = Rc::new(Cell::new(0));
        let content: Entity<Content> = cx.new(|_| Content(Rc::clone(&painted)));
        let window = cx.add_window(|_, cx| Measured::new(content.clone().into(), log, cx));
        cx.run_until_parked();
        let before = painted.get();

        content.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!(painted.get(), before + 1);
        // En reposo, nada.
        cx.run_until_parked();
        cx.simulate_keystrokes(window.into(), "a");
        window
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();

        let text = fs::read_to_string(file).unwrap();
        assert!(text.is_ascii());
        let lines: Vec<_> = text.lines().map(keys).collect();
        assert_eq!(
            lines.first().unwrap(),
            &["app", "version", "os", "arch", "release", "time"]
        );
        assert_eq!(lines.get(1).unwrap(), &["mark", "name", "at_ms"]);
        let count = |kind: &str| {
            lines
                .iter()
                .filter(|line| line.first() == Some(&kind))
                .count()
        };
        assert_eq!(count("render"), painted.get() as usize);
        assert_eq!(count("window"), 1);
        assert_eq!(count("key"), 1);
        assert!(lines.contains(&vec!["render", "n", "at_ms", "took_us"]));
        assert!(lines.contains(&vec!["key", "at_ms"]));
        assert_eq!(lines.last().unwrap(), &["end", "at_ms", "renders"]);
        assert!(text.ends_with(&format!(" renders={}\n", painted.get())));
    }

    #[gpui::test]
    fn cada_render_dice_lo_que_ha_tardado(cx: &mut TestAppContext) {
        struct Slow;
        impl Render for Slow {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                thread::sleep(Duration::from_millis(3));
                Empty
            }
        }
        let folder = Folder::new("tardan");
        let file = folder.path().join("perf.log");
        let log = Rc::new(PerfLog::create(&file, Instant::now()).unwrap());
        let content = cx.new(|_| Slow);
        let window = cx.add_window(|_, cx| Measured::new(content.into(), log, cx));
        cx.run_until_parked();
        window
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();

        let text = fs::read_to_string(file).unwrap();
        let took: Vec<u64> = text
            .lines()
            .filter_map(|line| line.split_once(" took_us=")?.1.parse().ok())
            .collect();
        assert!(
            !took.is_empty() && took.iter().all(|took| *took >= 3000),
            "{took:?}"
        );
    }

    #[test]
    fn si_no_se_puede_crear_falla_y_si_falla_el_disco_se_calla() {
        struct Broken;
        impl Write for Broken {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::Error::other("lleno"))
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let folder = Folder::new("sin-registro");
        assert!(PerfLog::create(&folder.path().join("no").join("x"), Instant::now()).is_err());

        let (lines, queue) = mpsc::channel();
        lines.send("uno".to_owned()).unwrap();
        write_all(&queue, Broken);
        drop(queue);
        assert!(lines.send("dos".to_owned()).is_err());
    }
}
