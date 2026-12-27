//! La vista que se sube por el historial (`TerminalBackend::scroll`), en lo
//! que la sexta regla del contrato no mira: los estilos y los enlaces de lo
//! que sale de la pantalla, las líneas partidas al cambiar de columnas, los
//! cambios de tamaño con la alternativa activa y la entrada aleatoria (nota
//! 0004, «Decisiones (2026-12-25), paquete P22, cambio previo»).

use std::time::{Duration, Instant};

use tg_testkit::{CELL_PX, CORPUS_INPUT, CORPUS_OPTIONS, Op, Rng, script};
use tg_vt::{
    CellWidth, Frame, FrameRow, InputEvent, LineRange, Modifiers, MouseButton, MouseEvent,
    MouseEventKind, Scroll, SnapshotKind, TerminalBackend, TerminalOptions,
};

use crate::support::{backend_with, feed, full, ready, row_text, size};

/// Lo que enseña `backend` en su siguiente fotograma parcial, sobre `seen`,
/// comprobado con uno completo.
fn refresh(backend: &mut dyn TerminalBackend, seen: &mut Frame) {
    let update = backend.snapshot(SnapshotKind::SinceLast).unwrap();
    update.validate().unwrap();
    seen.apply(update).unwrap();
    assert_eq!(
        *seen,
        full(backend),
        "el parcial no deja lo que el completo"
    );
}

#[test]
fn las_lineas_que_salen_de_la_pantalla_se_ven_con_sus_estilos_y_sus_enlaces() {
    let mut backend = ready(20, 5);
    let screen = "\x1b[1;4;31mrojo\x1b[0m\r\n\
                  \x1b]8;;https://example.com/a\x1b\\enlace\x1b]8;;\x1b\\ y más\r\n\
                  \x1b[48;2;1;2;3mfondo\x1b[K\x1b[0m\r\n\
                  漢字 e\u{301} 👩\u{200d}👩\u{200d}👧\r\n\
                  una fila que sigue en la otra";
    feed(&mut backend, screen.as_bytes());
    let before = full(&mut backend);
    assert_eq!(before.top_line, 1, "la última ocupa dos filas");
    feed(&mut backend, "\r\nmás".repeat(20).as_bytes());
    let mut seen = full(&mut backend);

    backend.scroll(Scroll::To(1)).unwrap();
    refresh(&mut backend, &mut seen);
    assert_eq!(seen.rows, before.rows);
    assert_eq!(seen.top_line, 1);
    assert_eq!(seen.lines.last, 25);
    assert_eq!(seen.lines_below(), 20);
    // El cursor está abajo, en la columna que sigue a «más».
    assert!(!seen.cursor.visible);
    assert_eq!((seen.cursor.x, seen.cursor.y), (3, 4));

    // Una línea más arriba está la que ya no cabía.
    backend.scroll(Scroll::By(-1)).unwrap();
    refresh(&mut backend, &mut seen);
    assert_eq!(row_text(&seen, 0), "rojo");
    assert_eq!(seen.rows[1].cells, before.rows[0].cells);
}

#[test]
fn moverse_solo_entrega_lo_que_cambia_y_sin_moverse_no_entrega_nada() {
    let mut backend = ready(20, 5);
    feed(&mut backend, "igual\r\n".repeat(20).as_bytes());
    full(&mut backend);
    let partial = |backend: &mut dyn TerminalBackend| {
        let frame = backend.snapshot(SnapshotKind::SinceLast).unwrap();
        assert!(!frame.full);
        frame.rows.iter().map(|row| row.y).collect::<Vec<u16>>()
    };
    // La fila de abajo es la del cursor, que está vacía.
    backend.scroll(Scroll::By(-3)).unwrap();
    assert_eq!(partial(&mut backend), [4]);
    assert!(partial(&mut backend).is_empty(), "ya está entregado");
    backend.scroll(Scroll::By(-3)).unwrap();
    assert!(partial(&mut backend).is_empty(), "se ve lo mismo");
    // Lo que llega por debajo no cambia nada de lo que se ve.
    feed(&mut backend, b"otra\r\n");
    assert!(partial(&mut backend).is_empty());
    backend.scroll(Scroll::Bottom).unwrap();
    assert_eq!(partial(&mut backend), [3, 4]);
}

#[test]
fn el_hueco_del_final_se_quita_aunque_la_fila_que_cambia_quede_por_debajo() {
    // Al pisar un carácter ancho que pasó a la fila siguiente, la biblioteca
    // quita el hueco que dejó en la de arriba sin marcarla como cambiada (ver
    // `take_snapshot`). Aquí la de arriba es la última que se ve, y la que
    // cambia no se ve. Lo encontró la entrada aleatoria.
    let mut backend = ready(10, 3);
    feed(&mut backend, "\r\n".repeat(5).as_bytes());
    feed(&mut backend, "\x1b[H123456789漢".as_bytes());
    backend.scroll(Scroll::By(-2)).unwrap();
    let mut seen = full(&mut backend);
    assert_eq!(row_text(&seen, 2), "123456789");
    let last = |frame: &Frame| frame.rows[2].cells[9].width;
    assert_eq!(last(&seen), CellWidth::SpacerHead);
    feed(&mut backend, b"\rx");
    refresh(&mut backend, &mut seen);
    assert_eq!(last(&seen), CellWidth::Narrow);
}

#[test]
fn una_fila_que_deja_de_seguir_abajo_se_nota_tambien_con_la_vista_subida() {
    // `CSI ? 1 J` deja `aa` en blanco y siguiendo en la de abajo, y `CSI 1 J` se lo
    // quita sin marcarla. Con la vista dos filas más arriba es la tercera que se ve, y
    // la tercera de la pantalla, `cc`, sigue en la de abajo todo el rato: no es esa la
    // que hay que mirar.
    let mut backend = ready(2, 4);
    feed(&mut backend, b"1\r\n2\r\naab\r\nccd\x1b[2;2H\x1b[?1J");
    backend.scroll(Scroll::By(-2)).unwrap();
    let mut seen = full(&mut backend);
    let wrapped = |frame: &Frame| frame.rows.iter().map(|row| row.wrapped).collect::<Vec<_>>();
    assert_eq!(wrapped(&seen), [false, false, true, false]);
    feed(&mut backend, b"\x1b[1J");
    refresh(&mut backend, &mut seen);
    assert_eq!(wrapped(&seen), [false; 4]);
}

/// Las 90 letras de una línea que a 20 columnas ocupa cinco filas, cada una
/// distinta de las que tiene cerca.
fn long_line() -> String {
    (0..90u8).map(|i| char::from(b'!' + i)).collect()
}

/// Cinco líneas cortas, una larga y ocho cortas.
fn with_a_long_line() -> String {
    let short = |from: u8, to: u8| (from..to).map(|n| format!("L{n}\r\n")).collect::<String>();
    format!("{}{}\r\n{}", short(0, 5), long_line(), short(5, 13))
}

#[test]
fn al_cambiar_de_columnas_sigue_arriba_la_misma_fila_de_una_linea_partida() {
    let text = long_line();
    for alternate in [false, true] {
        for pull in [false, true] {
            let options = TerminalOptions {
                resize_pulls_scrollback: pull,
                ..CORPUS_OPTIONS
            };
            let mut backend = backend_with(size(20, 5), options, CORPUS_INPUT).unwrap();
            backend.resize(size(20, 5), CELL_PX).unwrap();
            feed(backend.as_mut(), with_a_long_line().as_bytes());
            // La tercera fila de la larga: del carácter 40 al 59.
            backend.scroll(Scroll::To(7)).unwrap();
            let mut seen = full(backend.as_mut());
            assert_eq!(row_text(&seen, 0), text[40..60]);
            for (cols, first) in [(10, 40), (20, 40), (15, 30), (90, 0), (20, 0), (7, 0)] {
                if alternate {
                    // La alternativa no se rehace: la principal, al volver.
                    feed(backend.as_mut(), b"\x1b[?1049hfuera");
                }
                backend.resize(size(cols, 5), CELL_PX).unwrap();
                if alternate {
                    assert_eq!(full(backend.as_mut()).lines_below(), 0);
                    feed(backend.as_mut(), b"\x1b[?1049l");
                }
                seen = full(backend.as_mut());
                let end = (first + usize::from(cols)).min(text.len());
                assert_eq!(
                    row_text(&seen, 0),
                    text[first..end],
                    "a {cols} columnas, alternativa: {alternate}, trae historial: {pull}"
                );
                assert!(seen.lines_below() > 0);
                assert!(!seen.cursor.visible);
            }
            // Y lo que llega después no la mueve.
            let top = seen.top_line;
            feed(backend.as_mut(), "x\r\n".repeat(30).as_bytes());
            refresh(backend.as_mut(), &mut seen);
            assert_eq!(seen.top_line, top);
            assert_eq!(row_text(&seen, 0), text[..7]);
        }
    }
}

/// El texto de cada línea de `backend`, una a una.
fn each_line(backend: &dyn TerminalBackend) -> Vec<String> {
    let bounds = backend.line_bounds();
    (bounds.first..=bounds.last)
        .map(|line| backend.scrollback_text(LineRange::new(line, line + 1)))
        .collect()
}

#[test]
fn solo_quien_mira_una_fila_en_blanco_tras_otra_partida_la_conserva() {
    // No es lo que se quiere, es lo que hace la biblioteca (nota 0004, misma
    // sección, punto 10): no quita la fila si la señala una referencia, y la de
    // la vista es una. Está aquí para que se note si otra versión lo cambia:
    // entonces hay que revisar ese punto, el comentario de `scroll` en
    // `src/backend.rs` y la salida antes de tiempo de `wander`.
    let half = "x".repeat(10);
    let half = half.as_str();
    let wrapped = half.repeat(2);
    let text = format!("a\r\n{wrapped}xx\r\x1b[K\r\nb\r\n{}", "c\r\n".repeat(6));
    // La línea que se pone arriba y lo que dice a 10 columnas.
    for (top, first) in [(1, half), (2, ""), (3, "b")] {
        for back in [false, true] {
            let context = format!("arriba la línea {top}, de vuelta abajo: {back}");
            let mut backend = ready(20, 5);
            feed(&mut backend, text.as_bytes());
            assert_eq!(each_line(&backend)[..4], ["a", &wrapped, "", "b"]);
            backend.scroll(Scroll::To(top)).unwrap();
            assert_eq!(full(&mut backend).top_line, top);
            if back {
                backend.scroll(Scroll::Bottom).unwrap();
            }
            backend.resize(size(10, 5), CELL_PX).unwrap();
            let expected = if first.is_empty() && !back {
                ["a", half, half, "", "b"]
            } else {
                ["a", half, half, "b", "c"]
            };
            assert_eq!(each_line(&backend)[..5], expected, "{context}");
            let seen = full(&mut backend);
            if back {
                assert_eq!(seen.lines_below(), 0, "{context}");
            } else {
                assert_eq!(row_text(&seen, 0), first, "{context}");
            }
        }
    }
}

#[test]
fn borrar_el_historial_y_seguir_escribiendo_en_el_mismo_trozo_deja_la_vista_abajo() {
    for erase in [
        "\x1b[3J",
        "\x1bc",
        "\x1b[H\x1b[2J\x1b[3J",
        "\x1b[?1049h\x1bc",
    ] {
        let mut backend = ready(20, 5);
        feed(&mut backend, "antes\r\n".repeat(30).as_bytes());
        backend.scroll(Scroll::By(-10)).unwrap();
        let mut seen = full(&mut backend);
        assert_eq!(seen.lines_below(), 10);
        // El historial vuelve a tener más líneas que antes.
        let text = format!("{erase}{}", "después\r\n".repeat(100));
        feed(&mut backend, text.as_bytes());
        refresh(&mut backend, &mut seen);
        assert_eq!(seen.lines_below(), 0, "{erase:?}");
        assert!(seen.cursor.visible, "{erase:?}");
        // Y sigue lo que llega.
        feed(&mut backend, b"la de abajo");
        refresh(&mut backend, &mut seen);
        assert_eq!(row_text(&seen, 4), "la de abajo", "{erase:?}");
    }
}

#[test]
fn con_la_vista_subida_el_raton_y_las_consultas_cuentan_desde_la_pantalla() {
    // La vista de la biblioteca vuelve abajo tras cada fotograma: lo que mide
    // desde ella es lo mismo con la vista subida que sin subir.
    let mut still = ready(20, 5);
    let mut moved = ready(20, 5);
    let text = format!("\x1b[?1000h\x1b[?1006h{}", "línea\r\n".repeat(20));
    for backend in [&mut still, &mut moved] {
        feed(backend, text.as_bytes());
    }
    moved.scroll(Scroll::By(-7)).unwrap();
    assert_eq!(full(&mut moved).lines_below(), 7);
    for row in 0..5 {
        let event = InputEvent::Mouse(MouseEvent {
            kind: MouseEventKind::Press(MouseButton::Left),
            mods: Modifiers::NONE,
            col: 3,
            row,
        });
        let mut expected = Vec::new();
        still.encode_input(&event, &mut expected).unwrap();
        let mut out = Vec::new();
        moved.encode_input(&event, &mut out).unwrap();
        assert_eq!(out, expected, "{event:?}");
        assert_eq!(out, format!("\x1b[<0;4;{}M", row + 1).as_bytes());
    }
    for query in ["\x1b[6n", "\x1b[?6n", "\x1b[18t", "\x1b[14t", "\x1b[1$r"] {
        assert_eq!(
            feed(&mut moved, query.as_bytes()),
            feed(&mut still, query.as_bytes()),
            "{query:?}"
        );
    }
}

/// El texto de `row` como lo da `scrollback_text`: sin lo que se junta a un
/// espacio, que el fotograma lleva y ese texto no (medido con U+200D y U+034F).
fn as_history(row: &FrameRow) -> String {
    let mut row = row.clone();
    for cell in &mut row.cells {
        if cell.ch == ' ' {
            cell.grapheme = 0;
        }
    }
    row.text()
}

/// Dos backends con lo mismo: en uno se mueve la vista y en el otro no.
struct Pair {
    moved: Box<dyn TerminalBackend>,
    still: Box<dyn TerminalBackend>,
    /// Lo que suman los fotogramas parciales de `moved`.
    seen: Frame,
    /// La línea en la que tiene que estar arriba la vista; `None`, abajo.
    top: Option<u64>,
    /// Han cambiado las columnas: los números también, y no se sabe cuál es.
    unknown: bool,
}

impl Pair {
    fn new(cols: u16, rows: u16, options: TerminalOptions) -> Self {
        let grid = size(cols, rows);
        let new = || {
            let mut backend = backend_with(grid, options, CORPUS_INPUT).unwrap();
            backend.resize(grid, CELL_PX).unwrap();
            backend
        };
        let mut moved = new();
        let seen = full(moved.as_mut());
        Self {
            moved,
            still: new(),
            seen,
            top: None,
            unknown: false,
        }
    }

    /// Mueve la vista de uno.
    fn scroll(&mut self, to: Scroll) {
        self.moved.scroll(to).unwrap();
        let still = full(self.still.as_mut());
        if still.modes.alt_screen {
            if to == Scroll::Bottom {
                (self.top, self.unknown) = (None, false);
            }
        } else if self.unknown {
            // Solo se sabe dónde queda si no depende de dónde estaba.
            if !matches!(to, Scroll::By(_)) {
                let bounds = self.still.line_bounds();
                let screen = bounds.last + 1 - u64::from(still.size.rows());
                self.top = to.target(screen, bounds.first, screen);
                self.unknown = false;
            }
        } else {
            let bounds = self.still.line_bounds();
            let screen = bounds.last + 1 - u64::from(still.size.rows());
            let top = self.top.unwrap_or(screen);
            self.top = to.target(top, bounds.first, screen);
        }
    }

    /// Da lo mismo a los dos.
    fn feed(&mut self, bytes: &[u8]) {
        let expected = feed(self.still.as_mut(), bytes);
        assert_eq!(feed(self.moved.as_mut(), bytes), expected, "las respuestas");
    }

    /// Compara los dos. `lossless` dice si el historial no se poda: una línea
    /// que falta es que se borró.
    fn check(&mut self, lossless: bool) -> Result<(), String> {
        let bounds = self.still.line_bounds();
        if self.moved.line_bounds() != bounds {
            return Err("otras líneas".to_owned());
        }
        if self.moved.drain_events() != self.still.drain_events() {
            return Err("otros eventos".to_owned());
        }
        let update = self
            .moved
            .snapshot(SnapshotKind::SinceLast)
            .map_err(|error| error.to_string())?;
        update.validate().map_err(|error| error.to_string())?;
        self.seen.apply(update).map_err(|error| error.to_string())?;
        if self.seen != full(self.moved.as_mut()) {
            return Err("el parcial no deja lo que el completo".to_owned());
        }
        let still = full(self.still.as_mut());
        let seen = &self.seen;
        if seen.sync_held != still.sync_held {
            return Err("otra retención".to_owned());
        }
        if still.modes.alt_screen {
            if !still.sync_held && *seen != still {
                return Err("en la alternativa se ve otra cosa".to_owned());
            }
            return Ok(());
        }
        let screen = bounds.last + 1 - u64::from(still.size.rows());
        let candidates = match self.top {
            _ if self.unknown => (bounds.first..=screen).collect(),
            Some(top) if top >= screen => vec![screen],
            Some(top) if top >= bounds.first => vec![top],
            Some(_) if lossless => vec![screen],
            // Se podó o se borró: se ve desde la más antigua o la pantalla.
            Some(_) => vec![bounds.first, screen],
            None => vec![screen],
        };
        if still.sync_held {
            // Lo que se ve es de antes. Lo que cuenta es dónde está ahora.
            if let [only] = candidates[..] {
                self.top = (only < screen).then_some(only);
            } else {
                self.unknown = true;
            }
            return Ok(());
        }
        if !candidates.contains(&seen.top_line) {
            return Err(format!(
                "arriba está la línea {} y tenía que estar una de {candidates:?}, con {bounds:?}",
                seen.top_line
            ));
        }
        self.top = (seen.top_line < screen).then_some(seen.top_line);
        self.unknown = false;
        self.check_rows(&still, screen)
    }

    /// Lo que se ve de la pantalla es lo que tiene el otro, y lo del
    /// historial, el texto que dice el otro.
    fn check_rows(&self, still: &Frame, screen: u64) -> Result<(), String> {
        let seen = &self.seen;
        for row in &seen.rows {
            let line = seen.top_line + u64::from(row.y);
            if let Some(below) = line.checked_sub(screen) {
                let mut expected = still.rows[usize::try_from(below).unwrap()].clone();
                expected.y = row.y;
                if *row != expected {
                    return Err(format!("la línea {line} de la pantalla es otra"));
                }
            } else {
                let text = self.still.scrollback_text(LineRange::new(line, line + 1));
                let row = as_history(row);
                if row.trim_end() != text.trim_end() {
                    return Err(format!(
                        "la línea {line} dice {row:?} y tenía que decir {text:?}"
                    ));
                }
            }
        }
        let cursor = still.cursor;
        let y = screen + u64::from(cursor.y) - seen.top_line;
        let last = still.size.rows() - 1;
        let expected = match u16::try_from(y) {
            Ok(y) if y <= last => tg_vt::Cursor { y, ..cursor },
            _ => tg_vt::Cursor {
                y: last,
                visible: false,
                ..cursor
            },
        };
        if seen.cursor != expected {
            return Err(format!("el cursor es {:?} y no {expected:?}", seen.cursor));
        }
        if seen.modes != still.modes || seen.title != still.title || seen.lines != still.lines {
            return Err("otros modos, otro título u otras líneas".to_owned());
        }
        Ok(())
    }
}

/// Un guion al azar con la vista subiendo y bajando entre medias. Devuelve
/// cuántas operaciones se compararon.
fn wander(seed: u64, ops: usize, options: TerminalOptions) -> Result<usize, String> {
    let script = script(seed, ops);
    let mut rng = Rng::new(!seed);
    let mut pair = Pair::new(script.size.0, script.size.1, options);
    let lossless = options.scrollback_lines == usize::MAX;
    let mut now = Instant::now();
    for (index, op) in script.ops.into_iter().enumerate() {
        let context = |error: String| format!("semilla {seed}, operación {index}: {error}");
        match rng.below(12) {
            0 => pair.feed(b"\x1b[3J"),
            1 => pair.feed("una línea más\r\n".repeat(7).as_bytes()),
            2 => pair.feed(b"\x1b[?1049l"),
            _ => {}
        }
        match &op {
            Op::Feed(bytes) => pair.feed(bytes),
            Op::Resize { cols, rows } => {
                let grid = size(*cols, *rows);
                let before = pair.seen.size.cols();
                pair.unknown |= before != *cols && pair.top.is_some();
                pair.still.resize(grid, CELL_PX).unwrap();
                pair.moved.resize(grid, CELL_PX).unwrap();
                if before != *cols && pair.moved.line_bounds() != pair.still.line_bounds() {
                    // Al rehacer las columnas, la biblioteca quita una fila en
                    // blanco que sigue a una partida, salvo si la señala una
                    // referencia, y la vista subida tiene una (medido). Los
                    // dos ya no tienen las mismas filas: se acaba aquí. Con las
                    // semillas de este test no pasa; con muchas más, sí. El
                    // caso lo fija
                    // `solo_quien_mira_una_fila_en_blanco_tras_otra_partida_la_conserva`.
                    let last = pair.moved.line_bounds().last;
                    assert!(last.abs_diff(pair.still.line_bounds().last) <= 1);
                    refresh(pair.moved.as_mut(), &mut pair.seen);
                    return Ok(index);
                }
            }
            Op::Tick(ms) => {
                now += Duration::from_millis(*ms);
                pair.still.tick(now);
                pair.moved.tick(now);
            }
            Op::Input(event) => {
                let (mut out, mut expected) = (Vec::new(), Vec::new());
                pair.still.encode_input(event, &mut expected).unwrap();
                pair.moved.encode_input(event, &mut out).unwrap();
                assert_eq!(out, expected, "{event:?}");
            }
            Op::Checkpoint => {}
        }
        pair.check(lossless).map_err(context)?;
        let by = i64::try_from(rng.below(30)).unwrap() - 18;
        match rng.below(8) {
            0..=3 => pair.scroll(Scroll::By(by)),
            4 => {
                let bounds = pair.still.line_bounds();
                pair.scroll(Scroll::To(rng.below(bounds.last + 3)));
            }
            5 => pair.scroll(Scroll::Bottom),
            _ => continue,
        }
        pair.check(lossless)
            .map_err(|error| context(format!("tras moverse, {error}")))?;
    }
    Ok(ops)
}

#[test]
fn moverse_no_cambia_nada_mas_con_entrada_aleatoria() {
    let mut compared = 0;
    for lines in [usize::MAX, 40, 3] {
        for pull in [false, true] {
            let options = TerminalOptions {
                scrollback_lines: lines,
                resize_pulls_scrollback: pull,
                ..CORPUS_OPTIONS
            };
            for seed in 0..40 {
                compared += wander(seed, 60, options).unwrap_or_else(|error| {
                    panic!("{lines} líneas, trae historial: {pull}; {error}");
                });
            }
        }
    }
    assert!(compared > 13_000, "se compararon {compared} operaciones");
}
