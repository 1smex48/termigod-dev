//! Las comprobaciones de la sexta regla,
//! [`scroll_moves_only_what_is_seen`](super::scroll_moves_only_what_is_seen).
//!
//! Lo que se tiene que ver sale de un backend tan alto que nunca se desplaza:
//! enseña a la vez todo lo que se ha escrito, con cada línea en la fila de su
//! número. Lo que ve uno de cinco filas, esté donde esté, son cinco filas
//! seguidas de aquel, y el cursor en la suya. Así se comparan también los
//! estilos, y con cualquier historial: hasta dónde se puede subir lo dice cada
//! backend con `line_bounds()`.

use std::time::Instant;

use tg_types::GridSize;

use super::{Checker, ContractViolation, Viewer, listed};
use crate::{Frame, FrameRow, LineBounds, LineRange, Scroll, SnapshotKind, TermEvent};

/// Columnas de todos los backends que no cambian de tamaño.
const COLS: u16 = 20;

/// Filas del backend que se mira.
const ROWS: u16 = 5;

/// Filas del que enseña todas las líneas a la vez.
const TALL: u16 = 30;

/// Cuántas líneas se escriben al empezar. La pantalla empieza entonces en la
/// línea 7.
const LINES: u64 = 12;

/// Todos los movimientos de una visita al historial, con los que se pasan de
/// sus dos extremos.
const VISIT: [Scroll; 16] = [
    Scroll::By(-1),
    Scroll::By(-2),
    Scroll::By(1),
    Scroll::To(0),
    Scroll::By(-5),
    Scroll::By(3),
    Scroll::To(u64::MAX),
    Scroll::By(1),
    Scroll::By(i64::MIN),
    Scroll::By(i64::MAX),
    Scroll::To(6),
    Scroll::By(0),
    Scroll::Bottom,
    Scroll::Bottom,
    Scroll::To(3),
    Scroll::To(7),
];

/// Las líneas de la `from` a la `to`, sin incluirla, cada una con su número y
/// de un color distinto del de sus vecinas.
fn numbered(from: u64, to: u64) -> String {
    let lines = (from..to).map(|line| format!("\x1b[3{}mL{line}\x1b[0m", line % 7 + 1));
    lines.collect::<Vec<_>>().join("\r\n")
}

/// El texto de la fila 0 si la ocupa la línea `line`.
fn name(line: u64) -> String {
    format!("L{line}")
}

/// Quien lee un backend de [`COLS`] por [`ROWS`], y lo que lleva hecho.
struct Reader {
    viewer: Viewer,
    /// Lo que ha recibido, tal como lo entiende el alto: las posiciones del
    /// cursor, con la fila de su línea.
    written: String,
    /// Lo que enseña el alto con eso, si ya se le ha pedido.
    tall: Option<Frame>,
    /// Cuántas líneas hay. La última es la fila de abajo de la pantalla.
    lines: u64,
    /// La línea que tiene que verse arriba, o `None` si se ve la pantalla.
    top: Option<u64>,
    /// Lo que se ha hecho, para los mensajes.
    steps: Vec<String>,
}

impl Reader {
    fn screen_top(&self) -> u64 {
        self.lines - u64::from(ROWS)
    }

    /// Las líneas que conserva: hasta dónde llega el historial lo dice él.
    fn kept(&self) -> LineBounds {
        LineBounds {
            first: self.viewer.backend.line_bounds().first,
            last: self.lines - 1,
        }
    }

    fn when(&self) -> String {
        format!(
            "en un backend de {COLS}x{ROWS}, tras {}",
            listed(&self.steps)
        )
    }
}

impl Checker<'_> {
    /// Uno que ha escrito [`LINES`] líneas y ha entregado su fotograma.
    fn reader(&mut self) -> Result<Reader, ContractViolation> {
        let mut reader = Reader {
            viewer: Viewer::new(self.backend_of(COLS, ROWS)?),
            written: String::new(),
            tall: None,
            lines: 0,
            top: None,
            steps: Vec::new(),
        };
        self.write_lines(&mut reader, LINES)?;
        self.read(&mut reader, SnapshotKind::SinceLast)?;
        Ok(reader)
    }

    /// Le da `text`, que en el alto es `tall`. No añade líneas.
    fn write(
        &self,
        reader: &mut Reader,
        text: &str,
        tall: &str,
        step: &str,
    ) -> Result<(), ContractViolation> {
        reader.written.push_str(tall);
        reader.tall = None;
        reader.steps.push(format!("un `feed` con {step}"));
        let mut replies = Vec::new();
        self.feed(
            reader.viewer.backend.as_mut(),
            text.as_bytes(),
            &mut replies,
        )?;
        self.expect_replies(&replies, b"", &reader.when())
    }

    /// Escribe `count` líneas más por abajo. Si la de arriba deja de
    /// conservarse, se ve desde la más antigua.
    fn write_lines(&self, reader: &mut Reader, count: u64) -> Result<(), ContractViolation> {
        let from = reader.lines;
        let mut text = numbered(from, from + count);
        let mut tall = text.clone();
        if from > 0 {
            // Desde la fila de abajo, esté donde esté el cursor.
            text = format!("\x1b[{ROWS};1H\r\n{text}");
            tall = format!("\x1b[{from};1H\r\n{tall}");
        }
        reader.lines += count;
        let to = reader.lines - 1;
        let step = if count == 1 {
            format!("la línea {to}")
        } else {
            format!("las líneas {from} a {to}")
        };
        self.write(reader, &text, &tall, &step)?;
        let (first, screen_top) = (reader.kept().first, reader.screen_top());
        reader.top = reader.top.map(|top| top.max(first));
        reader.top = reader.top.filter(|top| *top < screen_top);
        Ok(())
    }

    /// Mueve lo que se ve. Las líneas que se conservan siguen siendo las
    /// mismas.
    fn scroll(&self, reader: &mut Reader, to: Scroll) -> Result<(), ContractViolation> {
        let before = reader.viewer.backend.line_bounds();
        let screen_top = reader.screen_top();
        let top = reader.top.unwrap_or(screen_top);
        reader.top = to.target(top, before.first, screen_top);
        self.scroll_as_is(reader, to)?;
        let after = reader.viewer.backend.line_bounds();
        if after == before {
            return Ok(());
        }
        self.fail(format!(
            "{}, `line_bounds()` tiene que seguir diciendo que se conservan las líneas de la {} \
             a la {}, y dice que de la {} a la {}",
            reader.when(),
            before.first,
            before.last,
            after.first,
            after.last
        ))
    }

    /// Pide el movimiento, sin contar con que cambie lo que se ve.
    fn scroll_as_is(&self, reader: &mut Reader, to: Scroll) -> Result<(), ContractViolation> {
        reader.steps.push(format!("`scroll({to:?})`"));
        let result = reader.viewer.backend.scroll(to);
        result
            .map_err(|error| self.violation(format!("{}, `scroll` falló: {error}", reader.when())))
    }

    /// Lo que tiene que verse ahora.
    fn expected(&mut self, reader: &mut Reader) -> Result<Frame, ContractViolation> {
        let tall = match reader.tall.take() {
            Some(tall) => tall,
            None => {
                let size = self.grid(COLS, TALL)?;
                let written = reader.written.as_bytes();
                self.reference(size, written, false, false, &reader.when())?
            }
        };
        let top = reader.top.unwrap_or_else(|| reader.screen_top());
        let expected = window(&tall, self.grid(COLS, ROWS)?, top, reader.kept());
        reader.tall = Some(tall);
        Ok(expected)
    }

    /// Pide un fotograma, lo suma a lo que se veía y lo compara con lo que
    /// tiene que verse. Si es completo, trae todas las filas.
    fn read(&mut self, reader: &mut Reader, kind: SnapshotKind) -> Result<(), ContractViolation> {
        let expected = self.expected(reader)?;
        let what = "lo que suman los fotogramas tiene que ser lo que hay desde la línea de arriba, \
                    con su estilo y con el cursor en su línea";
        self.read_as(reader, kind, &expected, what)
    }

    fn read_as(
        &self,
        reader: &mut Reader,
        kind: SnapshotKind,
        expected: &Frame,
        what: &str,
    ) -> Result<(), ContractViolation> {
        let when = reader.when();
        reader.steps.push(format!("`snapshot({kind:?})`"));
        let screen = self.refresh(&mut reader.viewer, kind, &when)?;
        self.expect_same(expected, screen, what, &when)
    }

    /// Una visita al historial, con un fotograma tras cada movimiento o tras
    /// unos cuantos, que no cambia nada.
    pub(super) fn scroll_through_the_history(&mut self) -> Result<(), ContractViolation> {
        for kind in [SnapshotKind::SinceLast, SnapshotKind::Full] {
            let mut reader = self.reader()?;
            for to in VISIT {
                self.scroll(&mut reader, to)?;
                self.read(&mut reader, kind)?;
            }
        }
        let mut reader = self.reader()?;
        for moves in VISIT.chunks(3) {
            for to in moves {
                self.scroll(&mut reader, *to)?;
            }
            self.read(&mut reader, SnapshotKind::SinceLast)?;
        }
        Ok(())
    }

    /// El programa no se entera, y el texto sigue siendo todo el que hay.
    pub(super) fn scroll_is_not_seen_from_the_program(&mut self) -> Result<(), ContractViolation> {
        let mut reader = self.reader()?;
        let all = LineRange::new(0, LINES);
        let before = reader.viewer.backend.scrollback_text(all);
        reader.viewer.backend.drain_events();
        self.scroll(&mut reader, Scroll::By(-3))?;
        let when = reader.when();
        let after = reader.viewer.backend.scrollback_text(all);
        if after != before {
            return self.fail(format!(
                "{when}, `scrollback_text` tiene que seguir dando {before:?}, y da {after:?}"
            ));
        }
        let events: Vec<TermEvent> = reader.viewer.backend.drain_events();
        if !events.is_empty() {
            return self.fail(format!(
                "{when}, `drain_events` tiene que estar vacío, y da {events:?}"
            ));
        }
        let mut replies = Vec::new();
        self.feed(
            reader.viewer.backend.as_mut(),
            super::CURSOR_QUERY,
            &mut replies,
        )?;
        self.expect_replies(
            &replies,
            b"\x1b[5;4R",
            &format!(
                "{when}, la consulta de la posición del cursor se contesta con la que tiene en la \
                 pantalla"
            ),
        )
    }

    /// Con el historial a la vista, lo que se lee no se mueve, y lo que
    /// cambia en las filas de la pantalla que se ven sale.
    pub(super) fn output_does_not_move_what_is_read(&mut self) -> Result<(), ContractViolation> {
        for to in [Scroll::By(-1), Scroll::By(-3), Scroll::To(0)] {
            let mut reader = self.reader()?;
            self.scroll(&mut reader, to)?;
            self.read(&mut reader, SnapshotKind::SinceLast)?;
            // La fila 0 de la pantalla, que se ve más abajo o no se ve.
            let line = reader.screen_top() + 1;
            self.write(
                &mut reader,
                "\x1b[1;1Hcambiada",
                &format!("\x1b[{line};1Hcambiada"),
                "un cambio en la fila 0 de la pantalla",
            )?;
            self.read(&mut reader, SnapshotKind::SinceLast)?;
            self.write_lines(&mut reader, 1)?;
            self.read(&mut reader, SnapshotKind::SinceLast)?;
            // Sin fotogramas por el camino, y con un movimiento en medio.
            self.write_lines(&mut reader, 3)?;
            self.scroll(&mut reader, Scroll::By(1))?;
            self.write_lines(&mut reader, 2)?;
            self.read(&mut reader, SnapshotKind::SinceLast)?;
            self.read(&mut reader, SnapshotKind::Full)?;
            // Abajo, y otra vez se mueve con lo que llega.
            self.scroll(&mut reader, Scroll::Bottom)?;
            self.read(&mut reader, SnapshotKind::SinceLast)?;
            self.write_lines(&mut reader, 1)?;
            self.read(&mut reader, SnapshotKind::SinceLast)?;
        }
        Ok(())
    }

    /// Al borrar el historial se vuelve a la pantalla en ese momento, aunque
    /// en el mismo `feed` lleguen más líneas y haya otra vez historial.
    pub(super) fn cleared_history_returns_to_the_screen(
        &mut self,
    ) -> Result<(), ContractViolation> {
        let mut reader = self.reader()?;
        self.scroll(&mut reader, Scroll::By(-3))?;
        self.read(&mut reader, SnapshotKind::SinceLast)?;
        let more = format!("\r\n{}", numbered(LINES, LINES + 2));
        reader.lines += 2;
        reader.top = None;
        self.write(
            &mut reader,
            &format!("\x1b[3J{more}"),
            &more,
            "`ESC [ 3 J` y dos líneas más",
        )?;
        self.read(&mut reader, SnapshotKind::SinceLast)?;
        self.write_lines(&mut reader, 1)?;
        self.read(&mut reader, SnapshotKind::SinceLast)
    }

    /// Un cambio de tamaño conserva la línea de arriba.
    pub(super) fn resize_keeps_the_top_line(&mut self) -> Result<(), ContractViolation> {
        for (cols, rows) in [
            (20, 3),
            (20, 6),
            (20, 8),
            (20, 10),
            (31, 5),
            (12, 5),
            (12, 3),
            (31, 6),
        ] {
            let mut reader = self.reader()?;
            self.scroll(&mut reader, Scroll::By(-3))?;
            self.read(&mut reader, SnapshotKind::SinceLast)?;
            let Some(top) = reader.top else {
                // Sin historial, no hay nada que conservar.
                continue;
            };
            let size = self.grid(cols, rows)?;
            let change = format!("de {COLS}x{ROWS} a {cols}x{rows}");
            reader.steps.push(format!("un `resize` {change}"));
            let when = reader.when();
            let backend = reader.viewer.backend.as_mut();
            self.resize(backend, size, &change)?;
            let frame = self.full_after_resize(backend, &when)?;
            self.expect_bounds(backend, &frame, &when)?;
            self.expect_top(&frame, top, cols == COLS, &when)?;
            let (at_the_bottom, seen) = (frame.lines_below() == 0, frame.top_line);
            reader.viewer.screen = Some(frame);
            // Y sigue ahí con lo que llegue después.
            let step = "un salto de línea en la fila de abajo";
            reader.steps.push(format!("un `feed` con {step}"));
            let text = format!("\x1b[{rows};1H\r\n");
            self.feed(
                reader.viewer.backend.as_mut(),
                text.as_bytes(),
                &mut Vec::new(),
            )?;
            let when = reader.when();
            let kind = SnapshotKind::SinceLast;
            let screen = self.refresh(&mut reader.viewer, kind, &when)?.clone();
            let line = if at_the_bottom {
                screen.lines.last + 1 - u64::from(rows)
            } else {
                seen.max(screen.lines.first)
            };
            if screen.top_line != line {
                return self.fail(format!(
                    "{when}, arriba tiene que estar la línea {line}, y está la {}",
                    screen.top_line
                ));
            }
            let backend = reader.viewer.backend.as_mut();
            let full = self.snapshot(backend, SnapshotKind::Full, &when)?;
            self.expect_same(
                &full,
                &screen,
                "lo que suman los fotogramas de `snapshot(SinceLast)` tiene que ser lo mismo que \
                 da `snapshot(Full)`",
                &when,
            )?;
        }
        Ok(())
    }

    /// Arriba está la línea `top`, con el mismo número si `numbered`. Si ya
    /// está en la pantalla, porque al crecer han vuelto filas del historial,
    /// se ve la pantalla. Si ya no se conserva, porque el historial es corto y
    /// el cambio la ha soltado, se ve desde la más antigua.
    fn expect_top(
        &self,
        frame: &Frame,
        top: u64,
        numbered: bool,
        when: &str,
    ) -> Result<(), ContractViolation> {
        let rows = u64::from(frame.size.rows());
        let screen_top = frame.lines.last + 1 - rows;
        if numbered && top >= screen_top && frame.lines_below() == 0 {
            return Ok(());
        }
        let text = frame.rows.first().map(FrameRow::text).unwrap_or_default();
        let oldest = frame.lines.first;
        if numbered {
            let line = top.max(oldest);
            if text.trim_end() == name(line) && frame.top_line == line {
                return Ok(());
            }
        } else if text.trim_end() == name(top)
            // Si la más antigua es posterior, la de arriba ya no está.
            || frame.top_line == oldest
                && (top + 1..LINES).any(|line| text.trim_end() == name(line))
        {
            return Ok(());
        }
        self.fail(format!(
            "{when}, arriba tiene que seguir la línea {top}, que dice {:?}, y está la {}, que \
             dice {:?}",
            name(top),
            frame.top_line,
            text.trim_end()
        ))
    }

    /// La pantalla alternativa no tiene historial. Al salir de ella se vuelve
    /// a donde se estaba, salvo que se haya pedido lo de abajo.
    pub(super) fn alternate_screen_does_not_scroll(&mut self) -> Result<(), ContractViolation> {
        const ENTER: &str = "\x1b[?1049h\x1b[1;1H\x1b[31mfuera\x1b[0m";
        const LEAVE: &str = "\x1b[?1049l";
        const WHAT: &str = "en la pantalla alternativa tiene que verse lo mismo que si no se \
                            hubiera movido nunca";
        let kind = SnapshotKind::SinceLast;
        for leave_at_the_bottom in [false, true] {
            let mut reader = self.reader()?;
            self.scroll(&mut reader, Scroll::By(-3))?;
            self.read(&mut reader, kind)?;
            // Uno que no se ha movido nunca.
            let size = self.grid(COLS, ROWS)?;
            let bytes = format!("{}{ENTER}", numbered(0, LINES));
            let alternate = self.reference(size, bytes.as_bytes(), false, false, &reader.when())?;

            self.write(
                &mut reader,
                ENTER,
                "",
                "la entrada en la pantalla alternativa",
            )?;
            self.read_as(&mut reader, kind, &alternate, WHAT)?;
            for to in [Scroll::By(-2), Scroll::To(0), Scroll::By(1)] {
                self.scroll_as_is(&mut reader, to)?;
                self.read_as(&mut reader, kind, &alternate, WHAT)?;
            }
            if leave_at_the_bottom {
                reader.top = None;
                self.scroll_as_is(&mut reader, Scroll::Bottom)?;
                self.read_as(&mut reader, kind, &alternate, WHAT)?;
            }
            self.write(
                &mut reader,
                LEAVE,
                "",
                "la salida de la pantalla alternativa",
            )?;
            self.read(&mut reader, kind)?;
        }
        Ok(())
    }

    /// Moverse durante una retención se ve cuando acaba: al cerrarse y al
    /// vencer.
    pub(super) fn scroll_waits_for_the_hold(
        &mut self,
        t0: Instant,
    ) -> Result<(), ContractViolation> {
        for expires in [false, true] {
            let mut reader = self.reader()?;
            let kinds = [SnapshotKind::SinceLast, SnapshotKind::Full];
            // Hacia arriba con la primera retención, y abajo con la segunda.
            for (turn, to) in [Scroll::By(-3), Scroll::Bottom].into_iter().enumerate() {
                let ms = 1000 * turn as u64;
                self.tick(reader.viewer.backend.as_mut(), t0, ms)?;
                let mut held = self.expected(&mut reader)?;
                (held.sync_held, held.modes.sync_output) = (true, true);
                self.write(&mut reader, "\x1b[?2026h", "", "`ESC [ ? 2026 h`")?;
                self.scroll(&mut reader, to)?;
                for kind in kinds {
                    let what = "durante la retención tiene que verse lo del último fotograma de \
                                antes";
                    self.read_as(&mut reader, kind, &held, what)?;
                }
                if expires {
                    reader.steps.push("un `tick` con el plazo".to_owned());
                    self.tick(reader.viewer.backend.as_mut(), t0, ms + 150)?;
                } else {
                    self.write(&mut reader, "\x1b[?2026l", "", "`ESC [ ? 2026 l`")?;
                }
                let mut after = self.expected(&mut reader)?;
                after.modes.sync_output = expires;
                let what = "al acabar la retención tiene que verse el movimiento";
                self.read_as(&mut reader, SnapshotKind::SinceLast, &after, what)?;
            }
        }
        Ok(())
    }
}

/// Lo que ve un backend de `size` que tiene arriba la línea `top` y conserva
/// `lines`, si `tall` es lo que ve uno en el que cabe todo.
fn window(tall: &Frame, size: GridSize, top: u64, lines: LineBounds) -> Frame {
    let start = usize::try_from(top).unwrap_or(usize::MAX);
    let rows = tall.rows.iter().skip(start);
    let rows = (0..size.rows()).zip(rows);
    let mut cursor = tall.cursor;
    let line = u64::from(cursor.y).saturating_sub(top);
    let last = size.rows() - 1;
    cursor.visible &= line <= u64::from(last);
    cursor.y = u16::try_from(line).unwrap_or(last).min(last);
    Frame {
        size,
        full: true,
        rows: rows.map(|(y, row)| FrameRow { y, ..row.clone() }).collect(),
        cursor,
        modes: tall.modes,
        sync_held: tall.sync_held,
        title: tall.title.clone(),
        top_line: top,
        lines,
    }
}
