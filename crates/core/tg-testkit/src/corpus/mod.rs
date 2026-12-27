//! El corpus: los casos que se ejecutan en cada backend.
//!
//! Tiene dos partes. Los 69 casos del corpus sintético del prototipo S3
//! (`spikes/s3-vt/src/corpus.rs`), portados con sus comprobaciones, en
//! [`s3`]; y los que pedía la nota 0004 («Lo que queda», y los puntos 1, 4 y
//! 5 de «Decisiones (2026-12-17)»), en [`added`]. Aparte van las tablas de
//! entrada, en [`input_tables`](mod@input_tables).
//!
//! Las expectativas dan por hecho que la función que crea el backend lo crea
//! con [`CORPUS_OPTIONS`] y [`CORPUS_INPUT`], y que el arnés le da celdas de
//! [`CELL_PX`].

mod added;
mod input_tables;
mod s3;

pub use input_tables::{InputTable, input_tables};

use tg_vt::{
    Cell, CellPixels, Frame, InputConfig, InputEvent, Key, KeyAction, KeyEvent, Modes, Modifiers,
    TermEvent, TerminalOptions,
};

use crate::case::{Case, Check, InputExpect, InputProbe, Source, Step};
use crate::outcome::{Outcome, row_text as frame_row_text};
use crate::show::show;

/// El tamaño de una celda, en píxeles, que el arnés da en cada `resize`: 8
/// de ancho y 16 de alto, los que usaba el prototipo S3. De ahí sale la
/// respuesta a `CSI 16 t` del caso `tamano-de-celda`.
pub const CELL_PX: CellPixels = match CellPixels::new(8, 16) {
    Ok(cell) => cell,
    Err(_) => panic!("8x16 es un tamaño de celda válido"),
};

/// Las opciones con las que cada backend se crea para el corpus.
///
/// Son las de la app con ConPTY, en Windows (nota 0004, «Decisiones
/// (2026-12-17)», puntos 1, 3 y 4): 10 000 líneas de historial, sin límite
/// en bytes, el agrupamiento de grafemas (2027) encendido, sin traer filas
/// del historial al crecer, y sin imágenes de kitty. El caso
/// `historial-lleno` escribe más líneas de las que caben en este historial.
pub const CORPUS_OPTIONS: TerminalOptions = TerminalOptions {
    scrollback_lines: 10_000,
    scrollback_max_bytes: None,
    grapheme_clustering: true,
    resize_pulls_scrollback: false,
    kitty_image_storage_limit: 0,
};

/// La configuración de la regla de entrada con la que cada backend se crea
/// para el corpus: los dos formatos encendidos, la regla tal cual. Los
/// casos del teclado kitty (`kitty-flags-5` y los demás) necesitan el
/// teclado kitty, y los de win32-input-mode, ese modo.
pub const CORPUS_INPUT: InputConfig = InputConfig::ALL;

/// El tamaño de la mayoría de los casos, como en S3.
pub const SMALL: (u16, u16) = (40, 6);

/// Todos los casos del corpus: los 69 de S3 y después los añadidos.
pub fn cases() -> Vec<Case> {
    let mut builder = Builder::new(Source::S3);
    s3::add(&mut builder);
    builder.source = Source::P8;
    added::add(&mut builder);
    builder.cases
}

/// Va juntando casos con el grupo y el origen del momento. Es el `Builder`
/// de S3.
struct Builder {
    cases: Vec<Case>,
    group: &'static str,
    source: Source,
}

impl Builder {
    fn new(source: Source) -> Self {
        Self {
            cases: Vec::new(),
            group: "",
            source,
        }
    }

    fn group(&mut self, group: &'static str) {
        self.group = group;
    }

    fn case(&mut self, name: &'static str, size: (u16, u16), steps: Vec<Step>, checks: Vec<Check>) {
        self.cases.push(Case {
            name,
            group: self.group,
            source: self.source,
            size,
            steps,
            checks,
        });
    }

    /// Un caso de 40 por 6 cuyas entradas se codifican al final, con los
    /// modos que dejan los pasos, como en S3.
    fn case_with_input(
        &mut self,
        name: &'static str,
        mut steps: Vec<Step>,
        inputs: Vec<InputProbe>,
        checks: Vec<Check>,
    ) {
        steps.extend(inputs.into_iter().map(Step::Input));
        self.case(name, SMALL, steps, checks);
    }
}

// --- Pasos y entradas ------------------------------------------------------

fn feed(text: &str) -> Step {
    Step::Feed(text.as_bytes().to_vec())
}

fn expect(bytes: Option<&str>) -> InputExpect {
    bytes.map_or(InputExpect::Unchecked, |text| {
        InputExpect::Bytes(text.as_bytes().to_vec())
    })
}

/// El evento de tecla que construía el envoltorio de libghostty de S3
/// (`spikes/s3-vt/src/ghostty/mod.rs:947-962`) a partir de una tecla y sus
/// modificadores: con una tecla de carácter, el texto es el carácter (en
/// mayúscula y con Mayús gastado si va Mayús) y el punto de código sin
/// mayúsculas es el carácter en minúscula; las demás teclas no llevan texto.
fn s3_key_event(key: Key, mods: Modifiers) -> KeyEvent {
    let (text, unshifted, consumed_mods) = match key {
        Key::Char(ch) if mods.shift => (
            Some(ch.to_ascii_uppercase().to_string()),
            Some(ch.to_ascii_lowercase()),
            Modifiers::SHIFT,
        ),
        Key::Char(ch) => (
            Some(ch.to_string()),
            Some(ch.to_ascii_lowercase()),
            Modifiers::NONE,
        ),
        _ => (None, None, Modifiers::NONE),
    };
    KeyEvent {
        key,
        mods,
        consumed_mods,
        text,
        unshifted,
        action: KeyAction::Press,
        physical: None,
    }
}

/// Una tecla como las de S3.
fn key(label: &str, key: Key, mods: Modifiers, bytes: Option<&str>) -> InputProbe {
    InputProbe {
        label: label.to_owned(),
        event: InputEvent::Key(s3_key_event(key, mods)),
        expect: expect(bytes),
    }
}

fn paste(label: &str, text: &str, bytes: Option<&str>) -> InputProbe {
    InputProbe {
        label: label.to_owned(),
        event: InputEvent::Paste(text.to_owned()),
        expect: expect(bytes),
    }
}

fn focus(label: &str, gained: bool, bytes: &str) -> InputProbe {
    InputProbe {
        label: label.to_owned(),
        event: InputEvent::Focus(gained),
        expect: expect(Some(bytes)),
    }
}

// --- Comprobaciones --------------------------------------------------------
//
// Son las de S3 (`spikes/s3-vt/src/corpus.rs`, «Constructores de
// comprobaciones»), con los mismos nombres, y ahora dicen lo que encontraron
// cuando no se cumplen.

/// Una comprobación hecha de una condición y de lo que se enseña si falla.
fn check(
    what: impl Into<String>,
    test: impl Fn(&Outcome) -> bool + 'static,
    found: impl Fn(&Outcome) -> String + 'static,
) -> Check {
    Check::new(what, move |outcome| {
        if test(outcome) {
            Ok(())
        } else {
            Err(found(outcome))
        }
    })
}

fn row_text(y: u16, text: &'static str) -> Check {
    check(
        format!("fila {y} = {text:?}"),
        move |o| o.row_text(y) == text,
        move |o| format!("{:?}", o.row_text(y)),
    )
}

fn cursor(x: u16, y: u16) -> Check {
    check(
        format!("cursor en ({x},{y})"),
        move |o| (o.frame.cursor.x, o.frame.cursor.y) == (x, y),
        |o| format!("({},{})", o.frame.cursor.x, o.frame.cursor.y),
    )
}

fn mode(what: &'static str, test: fn(&Modes) -> bool) -> Check {
    check(
        format!("modo: {what}"),
        move |o| test(&o.frame.modes),
        |o| format!("{:?}", o.frame.modes),
    )
}

fn events_found(outcome: &Outcome) -> String {
    format!("{:?}", outcome.events())
}

fn event(expected: TermEvent) -> Check {
    let what = format!("evento {expected:?}");
    check(what, move |o| o.events().contains(&expected), events_found)
}

fn event_where(what: &'static str, test: fn(&TermEvent) -> bool) -> Check {
    check(
        format!("evento: {what}"),
        move |o| o.events().iter().any(test),
        events_found,
    )
}

fn no_event_where(what: &'static str, test: fn(&TermEvent) -> bool) -> Check {
    check(
        format!("sin evento: {what}"),
        move |o| !o.events().iter().any(test),
        events_found,
    )
}

fn replies_found(outcome: &Outcome) -> String {
    show(&outcome.replies())
}

fn reply(expected: &'static [u8]) -> Check {
    check(
        format!("responde {}", show(expected)),
        move |o| o.replies() == expected,
        replies_found,
    )
}

fn reply_where(what: &'static str, test: fn(&[u8]) -> bool) -> Check {
    check(
        format!("respuesta: {what}"),
        move |o| test(&o.replies()),
        replies_found,
    )
}

fn link(x: u16, y: u16, uri: &'static str) -> Check {
    check(
        format!("celda ({x},{y}) enlaza a {uri}"),
        move |o| o.link_at(x, y) == Some(uri),
        move |o| format!("{:?}", o.link_at(x, y)),
    )
}

fn no_link(x: u16, y: u16) -> Check {
    check(
        format!("celda ({x},{y}) sin enlace"),
        move |o| o.link_at(x, y).is_none(),
        move |o| format!("{:?}", o.link_at(x, y)),
    )
}

fn cell(what: &'static str, x: u16, y: u16, test: fn(&Cell) -> bool) -> Check {
    check(
        format!("celda ({x},{y}): {what}"),
        move |o| o.cell(x, y).is_some_and(test),
        move |o| format!("{:?}", o.cell(x, y)),
    )
}

fn title(expected: &'static str) -> Check {
    check(
        format!("título = {expected:?}"),
        move |o| o.frame.title == expected,
        |o| format!("{:?}", o.frame.title),
    )
}

/// S3 la llamaba `scrollback` y miraba `Frame::scrollback_rows`; aquí son
/// las líneas de historial de [`Frame::history_lines`].
fn history_lines(lines: u64) -> Check {
    check(
        format!("{lines} líneas de historial"),
        move |o| o.frame.history_lines() == lines,
        |o| format!("{}", o.frame.history_lines()),
    )
}

fn is_notification(event: &TermEvent) -> bool {
    matches!(event, TermEvent::Notification { .. })
}

/// Una comprobación sobre el fotograma número `index` de los que pide el
/// caso (contando desde 0, con el final al acabar).
fn frame_check(index: usize, what: &'static str, test: fn(&Frame) -> bool) -> Check {
    check(
        format!("fotograma {index}: {what}"),
        move |o| o.frames().get(index).is_some_and(|frame| test(frame)),
        move |o| {
            o.frames().get(index).map_or_else(
                || "ese fotograma no existe".to_owned(),
                |frame| summary(frame),
            )
        },
    )
}

/// Un fotograma en pocas palabras, para los mensajes.
fn summary(frame: &Frame) -> String {
    let rows: Vec<String> = (0..frame.size.rows())
        .map(|y| frame_row_text(frame, y))
        .filter(|text| !text.is_empty())
        .collect();
    format!(
        "filas con texto {rows:?}, cursor ({},{}), sync_held = {}, modo 2026 = {}",
        frame.cursor.x, frame.cursor.y, frame.sync_held, frame.modes.sync_output
    )
}

/// El plazo de `next_deadline` tras el paso `step`, en milisegundos desde
/// t0. Si el paso no existe, no se cumple.
fn deadline_after(step: usize, ms: Option<u64>) -> Check {
    let what = match ms {
        Some(ms) => format!("tras el paso {step}, el plazo es t0 + {ms}ms"),
        None => format!("tras el paso {step}, no hay plazo"),
    };
    // `None` si el paso no existe; `Some(None)` si no hay plazo.
    let millis = |o: &Outcome, step: usize| {
        o.steps.get(step).map(|step| {
            step.deadline
                .map(|deadline| u64::try_from(deadline.as_millis()).unwrap_or(u64::MAX))
        })
    };
    check(
        what,
        move |o| millis(o, step) == Some(ms),
        move |o| {
            millis(o, step).map_or_else(
                || "ese paso no existe".to_owned(),
                |found| format!("{found:?}"),
            )
        },
    )
}

/// Las respuestas de un solo paso.
fn step_reply(step: usize, what: &'static str, expected: &'static [u8]) -> Check {
    let replies = move |o: &Outcome| o.steps.get(step).map(|step| step.replies.clone());
    check(
        format!("paso {step}: {what}: responde {}", show(expected)),
        move |o| replies(o).as_deref() == Some(expected),
        move |o| replies(o).map_or_else(|| "ese paso no existe".to_owned(), |bytes| show(&bytes)),
    )
}

/// `true` si `needle` aparece en `haystack`.
fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tg_vt::{GridSize, LineBounds};

    use super::*;
    use crate::outcome::StepOutcome;

    fn outcome(steps: usize) -> Outcome {
        let mut steps = vec![StepOutcome::default(); steps];
        if let Some(step) = steps.get_mut(1) {
            step.deadline = Some(Duration::from_millis(150));
        }
        Outcome {
            steps,
            end: StepOutcome::default(),
            frame: Frame::blank(GridSize::new(4, 2).unwrap()),
            line_bounds: LineBounds { first: 0, last: 1 },
            text: String::new(),
        }
    }

    #[test]
    fn el_plazo_de_un_paso_que_no_existe_no_se_cumple() {
        let o = outcome(3);
        assert!(deadline_after(0, None).run(&o).is_ok());
        assert!(deadline_after(1, Some(150)).run(&o).is_ok());
        assert!(deadline_after(1, None).run(&o).is_err());
        for check in [deadline_after(3, None), deadline_after(9, Some(150))] {
            let found = check.run(&o).unwrap_err();
            assert!(found.contains("no existe"), "{}: {found}", check.what());
        }
    }
}
