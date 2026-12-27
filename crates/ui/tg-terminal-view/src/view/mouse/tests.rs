use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    Entity, Hsla, InteractiveElement, IntoElement, Modifiers as Held, ParentElement, Render,
    ScrollDelta, Styled, TestAppContext, div, px,
};
use tg_ui::Theme;
use tg_vt::{Cell as Char, Color, ColorScheme, Key, KeyAction, LineBounds, Modes};

use super::*;
use crate::compose::Composition;
use crate::paint::Order;
use crate::testing::{Bench, at, cells, link, near, partial, screen, set_os};

const LEFT: Option<gpui::MouseButton> = Some(gpui::MouseButton::Left);
const TICK: Duration = motion::DURATION_FAST;
const LONG: Duration = Duration::from_secs(600);

const NONE: Held = Held {
    control: false,
    alt: false,
    shift: false,
    platform: false,
    function: false,
};
const SHIFT: Held = Held {
    shift: true,
    ..NONE
};
const CTRL: Held = Held {
    control: true,
    ..NONE
};

/// Seis filas de un terminal en el que cada línea dice su número, con la `top` arriba y la
/// `last` abajo del todo.
fn lines(top: u64, last: u64) -> Frame {
    let rows: Vec<_> = (top..top + 6)
        .map(|line| cells(&format!("linea {line}")))
        .collect();
    let mut frame = screen(20, 6, &rows);
    frame.top_line = top;
    frame.lines = LineBounds { first: 0, last };
    frame.validate().unwrap();
    frame
}

fn with(frame: Frame, modes: Modes) -> Frame {
    Frame { modes, ..frame }
}

fn tracking(mouse_tracking: MouseTracking) -> Modes {
    Modes {
        mouse_tracking,
        ..Modes::default()
    }
}

fn selected(bench: &mut Bench) -> Option<((u64, u16), (u64, u16))> {
    let span = bench.view.read_with(&bench.cx, |view, _| view.selected())?;
    let cell = |at: tg_vt::CellPos| (at.line, at.col);
    Some((cell(span.from), cell(span.to)))
}

/// Las celdas con el fondo de la selección: la fila, la primera columna y cuántas son.
fn painted(bench: &mut Bench) -> Vec<(u16, u16, u16)> {
    let color = Hsla::from(Theme::for_scheme(ColorScheme::Dark).terminal.selection);
    let (marks, _) = bench.highlights();
    let quads = marks.iter().filter_map(|order| match order {
        Order::Quad {
            bounds,
            color: quad,
        } if *quad == color => {
            let cell =
                |length: Pixels, start: f32, size: f32| ((f32::from(length) - start) / size) as u16;
            let (origin, size) = (bounds.origin, bounds.size);
            assert_eq!(size.height, px(17.));
            Some((
                cell(origin.y, 4., 17.),
                cell(origin.x, 8., 8.),
                cell(size.width, 0., 8.),
            ))
        }
        _ => None,
    });
    quads.collect()
}

fn scrolls(bench: &mut Bench) -> Vec<Scroll> {
    let sent = bench.sent().into_iter().map(|command| match command {
        Command::Scroll { to, .. } => to,
        other => panic!("no es un desplazamiento: {other:?}"),
    });
    sent.collect()
}

/// Lo que se le ha dicho al programa: qué, en qué columna y en qué fila.
fn told(bench: &mut Bench) -> Vec<(MouseEventKind, u16, u16)> {
    let sent = bench.sent().into_iter().map(|command| match command {
        Command::Input {
            event: InputEvent::Mouse(event),
            ..
        } => (event.kind, event.col, event.row),
        other => panic!("no es del ratón: {other:?}"),
    });
    sent.collect()
}

fn thumb(bench: &mut Bench) -> Option<Thumb> {
    bench
        .view
        .read_with(&bench.cx, |view, _| view.thumb.clone())
}

fn style(bench: &mut Bench) -> CursorStyle {
    bench.view.read_with(&bench.cx, |view, _| view.style())
}

// La selección.

#[gpui::test]
fn arrastrar_selecciona_y_se_lee(cx: &mut TestAppContext) {
    let frame = lines(0, 5);
    let mut bench = Bench::on_windows(cx, frame.clone());
    let before = bench.orders();
    bench.drag(near(2.1, 1.5), near(5.1, 3.5), NONE);
    assert_eq!(selected(&mut bench), Some(((1, 2), (3, 4))));
    assert_eq!(painted(&mut bench), [(1, 2, 18), (2, 0, 20), (3, 0, 5)]);

    // El texto va otra vez encima, con su color, y lo que hay debajo no cambia.
    let theme = Theme::for_scheme(ColorScheme::Dark).terminal;
    let glyphs = |orders: &[Order]| -> Vec<(char, Hsla)> {
        let glyphs = orders.iter().filter_map(|order| match order {
            Order::Glyph { glyph, color, .. } => Some((char::from_u32(glyph.0)?, *color)),
            _ => None,
        });
        glyphs.collect()
    };
    let (marks, _) = bench.highlights();
    let text: String = glyphs(&marks).iter().map(|(ch, _)| ch).collect();
    assert_eq!(text, "nea1linea2linea");
    let color = Hsla::from(theme.selection_text);
    assert!(glyphs(&marks).iter().all(|(_, painted)| *painted == color));
    assert_eq!(bench.orders(), before);
    bench.update(|view, _| assert_eq!(*view.frame(), frame));

    // Y se pinta de verdad: un rectángulo en cada fila.
    let quads = bench.cx.update(|window, _| window.painted_quads());
    let background = Hsla::from(theme.selection).into();
    let rows = quads.iter().filter(|quad| quad.background == background);
    assert_eq!(rows.count(), 3);
    // Seleccionar es cosa de la vista: el núcleo no se entera.
    assert_eq!(bench.sent(), []);
}

#[gpui::test]
fn un_clic_no_selecciona_y_quita_lo_que_hubiera(cx: &mut TestAppContext) {
    let mut bench = Bench::on_windows(cx, lines(0, 5));
    // Ni aunque tiemble la mano menos de media celda, también si cruza el medio de una.
    for (from, to) in [(3.5, 3.5), (3.4, 3.8), (3.1, 2.7), (3.55, 3.45)] {
        bench.drag(near(from, 1.5), near(to, 1.6), NONE);
        assert_eq!(selected(&mut bench), None, "{from} a {to}");
    }
    // Hacia los lados y hacia los dos sentidos.
    for (from, to, expected) in [
        (3.0, 3.6, (3, 3)),
        (3.9, 3.1, (3, 3)),
        (3.0, 7.0, (3, 6)),
        (7.0, 3.0, (3, 6)),
        (3.4, 6.6, (3, 6)),
        (3.6, 6.4, (4, 5)),
        (18.0, 99.0, (18, 19)),
    ] {
        bench.drag(near(from, 1.5), near(to, 1.5), NONE);
        let expected = Some(((1, expected.0), (1, expected.1)));
        assert_eq!(selected(&mut bench), expected, "{from} a {to}");
    }
    // Hacia abajo, media fila.
    bench.drag(near(3., 1.8), near(3., 2.2), NONE);
    assert_eq!(selected(&mut bench), None);
    bench.drag(near(3., 1.6), near(3., 2.2), NONE);
    assert_eq!(selected(&mut bench), Some(((1, 3), (2, 2))));
    let renders = bench.renders_in(|bench| {
        bench.mouse_down(at(9, 4), gpui::MouseButton::Left, NONE, 1);
    });
    assert_eq!((renders, selected(&mut bench)), (1, None));
    assert_eq!(painted(&mut bench), []);
    bench.mouse_up(at(9, 4), gpui::MouseButton::Left, NONE);
    assert_eq!(bench.sent(), []);
}

#[gpui::test]
fn con_dos_clics_una_palabra_y_con_tres_una_linea(cx: &mut TestAppContext) {
    let mut frame = screen(
        10,
        4,
        &[
            cells("uno dos"),
            cells("aaaaaaaabb"),
            cells("bb cc"),
            cells("fin"),
        ],
    );
    frame.rows[1].wrapped = true;
    let mut bench = Bench::on_windows(cx, frame.clone());
    let click = |bench: &mut Bench, col, row, count, held| {
        bench.mouse_down(at(col, row), gpui::MouseButton::Left, held, count);
        bench.mouse_up(at(col, row), gpui::MouseButton::Left, held);
        selected(bench)
    };
    // Con Mayús, que es la única forma si el programa pide el ratón, es lo mismo.
    for (mode, held) in [
        (MouseTracking::Off, NONE),
        (MouseTracking::Off, SHIFT),
        (MouseTracking::Any, SHIFT),
    ] {
        bench.show(with(frame.clone(), tracking(mode)));
        for (count, col, row, expected) in [
            (1, 5, 0, None),
            (2, 5, 0, Some(((0, 4), (0, 6)))),
            (3, 5, 0, Some(((0, 0), (0, 9)))),
            (4, 5, 0, None),
            (2, 9, 1, Some(((1, 0), (2, 1)))),
            // La línea entera, aunque esté en dos filas.
            (3, 4, 2, Some(((1, 0), (2, 9)))),
            (5, 4, 2, Some(((2, 3), (2, 4)))),
        ] {
            let clicked = click(&mut bench, col, row, count, held);
            assert_eq!(clicked, expected, "{count} en {col}, {row}, {held:?}");
        }
        assert_eq!(bench.sent(), []);
        bench.update(|view, cx| view.deselect(cx));
    }
    bench.show(frame);

    // Arrastrando sigue de palabra en palabra, y vuelve a la primera por el otro lado.
    bench.mouse_down(at(4, 0), gpui::MouseButton::Left, NONE, 2);
    for (col, row, expected) in [
        (5, 0, ((0, 4), (0, 6))),
        (0, 2, ((0, 4), (2, 1))),
        (4, 2, ((0, 4), (2, 4))),
        (1, 0, ((0, 0), (0, 6))),
    ] {
        bench.mouse_move(at(col, row), LEFT, NONE);
        assert_eq!(selected(&mut bench), Some(expected), "{col}, {row}");
    }
    bench.mouse_up(at(1, 0), gpui::MouseButton::Left, NONE);
    assert_eq!(selected(&mut bench), Some(((0, 0), (0, 6))));
}

#[gpui::test]
fn mayus_alarga_lo_seleccionado(cx: &mut TestAppContext) {
    let mut bench = Bench::on_windows(cx, lines(0, 5));
    bench.drag(near(2., 2.5), near(4., 2.5), NONE);
    for (col, row, expected) in [
        (8., 3.5, ((2, 2), (3, 7))),
        (1., 1.5, ((1, 1), (2, 1))),
        (4., 2.5, ((2, 2), (2, 3))),
    ] {
        bench.drag(near(col, row), near(col, row), SHIFT);
        assert_eq!(selected(&mut bench), Some(expected), "{col}, {row}");
    }
    // Y sigue mientras no se suelte.
    bench.drag(near(6., 2.5), near(9., 2.5), SHIFT);
    assert_eq!(selected(&mut bench), Some(((2, 2), (2, 8))));
    // Con una palabra, de palabra en palabra.
    bench.mouse_down(at(1, 1), gpui::MouseButton::Left, NONE, 2);
    bench.mouse_up(at(1, 1), gpui::MouseButton::Left, NONE);
    bench.drag(at(6, 2), at(6, 2), SHIFT);
    assert_eq!(selected(&mut bench), Some(((1, 0), (2, 6))));

    // Sin nada seleccionado, es un clic como los demás.
    bench.drag(at(0, 5), at(0, 5), NONE);
    bench.drag(at(3, 3), at(3, 3), SHIFT);
    assert_eq!(selected(&mut bench), None);
    bench.drag(near(3., 3.5), near(5., 3.5), SHIFT);
    assert_eq!(selected(&mut bench), Some(((3, 3), (3, 4))));
}

#[gpui::test]
fn por_fuera_sigue_y_mueve_el_historial(cx: &mut TestAppContext) {
    let mut bench = Bench::on_windows(cx, lines(50, 105));
    bench.mouse_down(near(4., 2.5), gpui::MouseButton::Left, NONE, 1);
    bench.mouse_move(near(4., 0.5), LEFT, NONE);
    assert_eq!(scrolls(&mut bench), []);
    assert!(!bench.has_clocks());

    // En cuanto sale, una línea; después, una cada poco, sin que se mueva el ratón.
    bench.mouse_move(near(2., -0.1), LEFT, NONE);
    assert_eq!(scrolls(&mut bench), [Scroll::By(-1)]);
    assert_eq!(selected(&mut bench), Some(((50, 2), (52, 3))));
    bench.mouse_move(near(2., -0.2), LEFT, NONE);
    assert_eq!(scrolls(&mut bench), []);
    bench.show(lines(49, 105));
    assert_eq!(selected(&mut bench), Some(((49, 2), (52, 3))));
    assert_eq!(painted(&mut bench).len(), 4);
    bench.wait(TICK);
    assert_eq!(scrolls(&mut bench), [Scroll::By(-1)]);
    // Cuanto más lejos, más, hasta una pantalla.
    for (row, expected) in [(-1.5, -2), (-3.5, -4), (-100., -6)] {
        bench.mouse_move(near(2., row), LEFT, NONE);
        bench.wait(TICK);
        assert_eq!(scrolls(&mut bench), [Scroll::By(expected)], "{row}");
    }
    // Dentro otra vez, se para.
    bench.mouse_move(near(2., 0.5), LEFT, NONE);
    bench.wait(LONG);
    assert_eq!(scrolls(&mut bench), []);
    // Por debajo, hacia abajo.
    bench.mouse_move(near(2., 6.1), LEFT, NONE);
    bench.wait(TICK);
    assert_eq!(scrolls(&mut bench), [Scroll::By(1), Scroll::By(1)]);
    // Al soltar se acaba.
    bench.mouse_up(near(2., 6.1), gpui::MouseButton::Left, NONE);
    assert!(!bench.has_clocks());
    let renders = bench.renders_in(|bench| bench.wait(LONG));
    assert_eq!((renders, scrolls(&mut bench)), (0, vec![]));

    // Donde no hay más no se pide nada.
    for (frame, row) in [
        (lines(0, 105), -1.),
        (lines(100, 105), 7.),
        (lines(0, 5), -1.),
    ] {
        bench.show(frame);
        bench.mouse_down(near(4., 2.5), gpui::MouseButton::Left, NONE, 1);
        bench.mouse_move(near(4., row), LEFT, NONE);
        bench.wait(LONG);
        assert_eq!(scrolls(&mut bench), [], "{row}");
        assert!(!bench.has_clocks());
        bench.mouse_up(near(4., 2.5), gpui::MouseButton::Left, NONE);
    }
}

#[gpui::test]
fn lo_que_escribe_el_programa_no_la_mueve(cx: &mut TestAppContext) {
    let mut bench = Bench::on_windows(cx, lines(0, 5));
    bench.drag(near(6., 3.5), near(7., 4.5), NONE);
    let span = Some(((3, 6), (4, 6)));
    assert_eq!(selected(&mut bench), span);
    assert_eq!(painted(&mut bench), [(3, 6, 14), (4, 0, 7)]);
    for (top, rows) in [
        (2, vec![(1, 6, 14), (2, 0, 7)]),
        (4, vec![(0, 0, 7)]),
        (20, vec![]),
        // Y al volver a subir, ahí está.
        (3, vec![(0, 6, 14), (1, 0, 7)]),
    ] {
        bench.show(lines(top, 25));
        assert_eq!(selected(&mut bench), span, "{top}");
        assert_eq!(painted(&mut bench), rows, "{top}");
    }

    // Tampoco mientras se arrastra: el puntero no se ha movido.
    bench.show(lines(20, 25));
    bench.mouse_down(near(0., 1.5), gpui::MouseButton::Left, NONE, 1);
    bench.mouse_move(near(4., 1.5), LEFT, NONE);
    let span = Some(((21, 0), (21, 3)));
    assert_eq!(selected(&mut bench), span);
    bench.show(lines(21, 26));
    assert_eq!(selected(&mut bench), span);
    // Aunque el sistema repita dónde está, o se suelte ahí mismo.
    bench.mouse_move(near(4., 1.5), LEFT, NONE);
    assert_eq!(selected(&mut bench), span);
    bench.mouse_up(near(4., 1.5), gpui::MouseButton::Left, NONE);
    assert_eq!(selected(&mut bench), span);

    // Pero si es la vista la que se mueve, va con ella.
    bench.mouse_down(near(0., 1.5), gpui::MouseButton::Left, NONE, 1);
    bench.mouse_move(near(4., 1.5), LEFT, NONE);
    assert_eq!(selected(&mut bench), Some(((22, 0), (22, 3))));
    bench.show(lines(18, 26));
    assert_eq!(selected(&mut bench), Some(((19, 4), (21, 19))));
}

#[gpui::test]
fn cuando_se_quita(cx: &mut TestAppContext) {
    let mut bench = Bench::on_windows(cx, lines(10, 15));
    let base = lines(10, 15);
    let written = |text: &str, y: u16| partial(&base, &[(y, cells(text))]);
    let mut colored = base.clone();
    for cell in &mut colored.rows[2].cells {
        cell.bg = Color::Indexed(4);
    }
    let mut alt = base.clone();
    alt.modes.alt_screen = true;
    let mut trimmed = base.clone();
    trimmed.lines.first = 13;
    trimmed.top_line = 13;
    trimmed.lines.last = 18;
    let mut narrower = base.clone();
    narrower.size = tg_vt::GridSize::new(19, 6).unwrap();
    for row in &mut narrower.rows {
        row.cells.pop();
    }
    narrower.validate().unwrap();
    let mut taller = screen(20, 7, &[]);
    for (row, before) in taller.rows.iter_mut().zip(&lines(9, 15).rows) {
        row.cells.clone_from(&before.cells);
    }
    taller.rows[6].cells[..8].copy_from_slice(&cells("linea 15"));
    (taller.top_line, taller.lines) = (9, base.lines);

    let mut shorter = screen(20, 4, &[]);
    for (row, before) in shorter.rows.iter_mut().zip(&lines(8, 15).rows) {
        row.cells.clone_from(&before.cells);
    }
    (shorter.top_line, shorter.lines) = (8, base.lines);

    // Se selecciona «ea 12» y llega esto. Si se queda.
    for (what, frame, stays) in [
        ("lo mismo", base.clone(), true),
        ("otra cosa debajo", written("linea XX", 2), false),
        ("lo mismo, escrito otra vez", written("linea 12", 2), true),
        ("otra cosa al lado", written("LINea 12  mas", 2), true),
        ("otra fila", written("otra", 3), true),
        ("otros colores", colored, true),
        ("la pantalla alternativa", alt, false),
        ("menos columnas", narrower, false),
        ("más filas", taller, true),
        ("menos filas, y no se ve", shorter, true),
        ("más líneas", lines(30, 35), true),
        ("se va del historial", trimmed, false),
        ("un terminal vacío", lines(0, 5), false),
    ] {
        bench.show(base.clone());
        bench.drag(near(3., 2.5), near(8., 2.5), NONE);
        let span = Some(((12, 3), (12, 7)));
        assert_eq!(selected(&mut bench), span, "{what}");
        bench.show(frame);
        let expected = span.filter(|_| stays);
        assert_eq!(selected(&mut bench), expected, "{what}");
        assert_eq!(bench.sent(), [], "{what}");
    }
}

/// Una fila que se ve igual puede ser ya otra línea.
#[gpui::test]
fn cuenta_lo_que_dice_cada_linea(cx: &mut TestAppContext) {
    let rows: Vec<_> = (0..6).map(|y| cells(["uno", "dos"][y % 2])).collect();
    let mut frame = screen(20, 6, &rows);
    (frame.top_line, frame.lines.last) = (10, 15);
    for (top, stays) in [(12, true), (11, false)] {
        let mut bench = Bench::on_windows(cx, frame.clone());
        bench.drag(near(0., 3.5), near(3., 3.5), NONE);
        assert_eq!(selected(&mut bench), Some(((13, 0), (13, 2))));
        let mut next = partial(&frame, &[]);
        (next.top_line, next.lines.last) = (top, top + 5);
        bench.show(next);
        assert_eq!(selected(&mut bench).is_some(), stays, "{top}");
    }
}

/// Aunque lo de debajo cambie, no se quita de las manos a quien arrastra.
#[gpui::test]
fn mientras_se_arrastra_se_queda(cx: &mut TestAppContext) {
    let base = lines(10, 15);
    let mut bench = Bench::on_windows(cx, base.clone());
    bench.mouse_down(near(3., 2.5), gpui::MouseButton::Left, NONE, 1);
    bench.mouse_move(near(6., 2.5), LEFT, NONE);
    bench.show(partial(&base, &[(2, cells("otra cosa"))]));
    assert_eq!(selected(&mut bench), Some(((12, 3), (12, 5))));
    bench.mouse_move(near(8., 2.5), LEFT, NONE);
    assert_eq!(selected(&mut bench), Some(((12, 3), (12, 7))));

    // Salvo si las líneas ya no son las mismas. Y no empieza otra hasta volver a pulsar.
    let mut alt = base.clone();
    alt.modes.alt_screen = true;
    bench.show(alt);
    bench.mouse_move(near(12., -1.5), LEFT, NONE);
    assert_eq!(bench.sent(), []);
    bench.mouse_move(near(12., 4.5), LEFT, NONE);
    assert_eq!(selected(&mut bench), None);
    bench.mouse_up(near(12., 4.5), gpui::MouseButton::Left, NONE);
    assert_eq!(selected(&mut bench), None);
    bench.drag(near(3., 2.5), near(6., 2.5), NONE);
    assert_eq!(selected(&mut bench), Some(((12, 3), (12, 5))));
}

/// Con la salida retenida se sigue viendo lo de antes: lo que se selecciona es eso.
#[gpui::test]
fn se_selecciona_lo_que_se_ve(cx: &mut TestAppContext) {
    let mut bench = Bench::on_windows(cx, lines(10, 15));
    let mut held = lines(12, 17);
    held.sync_held = true;
    held.modes.sync_output = true;
    bench.show(held);
    bench.drag(near(0., 0.5), near(8., 0.5), NONE);
    assert_eq!(selected(&mut bench), Some(((10, 0), (10, 7))));
    assert_eq!(painted(&mut bench), [(0, 0, 8)]);
    bench.show(lines(12, 17));
    assert_eq!(painted(&mut bench), []);
    assert_eq!(selected(&mut bench), Some(((10, 0), (10, 7))));
}

#[gpui::test]
fn escribir_la_quita(cx: &mut TestAppContext) {
    let mut bench = Bench::on_windows(cx, lines(0, 5));
    bench.use_spanish_keyboard();
    let select = |bench: &mut Bench| {
        bench.drag(near(0., 1.5), near(4., 1.5), NONE);
        assert!(selected(bench).is_some());
    };
    select(&mut bench);
    bench.press("a", "a", &["a"]);
    assert_eq!(selected(&mut bench), None);
    select(&mut bench);
    bench.press("up", "", &[]);
    assert_eq!(selected(&mut bench), None);
    select(&mut bench);
    bench.ime(|ime, window, cx| {
        gpui::InputHandler::replace_text_in_range(ime, None, "ñ", window, cx);
    });
    assert_eq!(selected(&mut bench), None);
    // Intro detrás de una tecla muerta, que manda las dos cosas.
    bench.press("´", "´", &[]);
    select(&mut bench);
    bench.press("enter", "", &["´"]);
    assert_eq!(selected(&mut bench), None);
    // Lo que no le llega a nadie, no. Un método de entrada que acaba sin escribir nada,
    // tampoco.
    select(&mut bench);
    bench.ime(|ime, window, cx| {
        gpui::InputHandler::replace_text_in_range(ime, None, "", window, cx);
    });
    assert!(selected(&mut bench).is_some());
    bench.cx.simulate_modifiers_change(SHIFT);
    bench.release("a");
    assert!(selected(&mut bench).is_some());
}

// A quién va.

#[gpui::test]
fn a_quien_va_un_clic(cx: &mut TestAppContext) {
    let mut bench = Bench::on_windows(cx, lines(10, 15));
    let normal = tracking(MouseTracking::Normal);
    let up = lines(9, 15);
    for (what, frame, held, to_program) in [
        ("nadie lo pide", lines(10, 15), NONE, false),
        ("lo pide", with(lines(10, 15), normal), NONE, true),
        ("con Ctrl", with(lines(10, 15), normal), CTRL, true),
        ("con Mayús", with(lines(10, 15), normal), SHIFT, false),
        ("con la vista subida", with(up, normal), NONE, false),
        (
            "en la alternativa",
            with(
                lines(0, 5),
                Modes {
                    alt_screen: true,
                    ..normal
                },
            ),
            NONE,
            true,
        ),
    ] {
        bench.show(frame);
        bench.drag(near(2., 1.5), near(5., 1.5), held);
        let sent = bench.sent();
        assert_eq!(!sent.is_empty(), to_program, "{what}: {sent:?}");
        assert_eq!(selected(&mut bench).is_some(), !to_program, "{what}");
        bench.update(|view, cx| view.deselect(cx));
    }

    // Con algo a medio componer selecciona, y lo que se compone sigue ahí.
    bench.show(with(lines(10, 15), normal));
    let composition = Composition::new("に", Some(1));
    bench.update(|view, _| view.typing.compose(composition.clone()));
    bench.drag(near(2., 1.5), near(5., 1.5), NONE);
    assert_eq!(bench.sent(), []);
    assert!(selected(&mut bench).is_some());
    bench.update(|view, _| {
        assert_eq!(view.typing.composition, composition);
        view.typing.compose(None);
    });

    // Lo que selecciona no le quita nada a la selección que ya hubiera, y lo que va al
    // programa sí.
    bench.drag(at(9, 4), at(9, 4), NONE);
    assert_eq!(selected(&mut bench), None);
    bench.sent();

    // Un programa que ha acabado no recibe nada, y en su terminal se puede seleccionar.
    let ended = tg_core::TermUpdate {
        ended: true,
        ..tg_core::TermUpdate::default()
    };
    bench.update(|view, cx| view.apply(ended, cx)).unwrap();
    bench.drag(near(2., 1.5), near(5., 1.5), NONE);
    bench.wheel(at(2, 2), ScrollDelta::Lines(point(0., 3.)), NONE);
    assert_eq!(scrolls(&mut bench), [Scroll::By(-3)]);
    assert_eq!(selected(&mut bench), Some(((11, 2), (11, 4))));
}

#[gpui::test]
fn el_programa_recibe_lo_que_pide(cx: &mut TestAppContext) {
    use MouseEventKind::{Move, Press, Release};
    let mut bench = Bench::on_windows(cx, lines(0, 5));
    let left = MouseButton::Left;
    let press = (Press(left), 2, 1);
    let release = (Release(left), 4, 1);
    let moves = [(Move(Some(left)), 3, 1), (Move(Some(left)), 4, 1)];
    let hover = [(Move(None), 2, 0), (Move(None), 2, 1)];
    for (mode, expected) in [
        (MouseTracking::Off, vec![]),
        (MouseTracking::X10, vec![press]),
        (MouseTracking::Normal, vec![press, release]),
        (
            MouseTracking::Button,
            vec![press, moves[0], moves[1], release],
        ),
        (
            MouseTracking::Any,
            vec![hover[0], hover[1], press, moves[0], moves[1], release],
        ),
    ] {
        bench.show(with(lines(0, 5), tracking(mode)));
        // Dentro de la misma celda no se repite nada.
        for (col, row) in [(2.1, 0.5), (2.9, 0.6), (2.5, 1.5)] {
            bench.mouse_move(near(col, row), None, NONE);
        }
        bench.mouse_down(near(2.5, 1.5), gpui::MouseButton::Left, NONE, 1);
        for col in [2.6, 3.1, 3.2, 3.9, 4.4] {
            bench.mouse_move(near(col, 1.5), LEFT, NONE);
        }
        bench.mouse_up(near(4.4, 1.5), gpui::MouseButton::Left, NONE);
        assert_eq!(told(&mut bench), expected, "{mode:?}");
        bench.mouse_move(near(50., 50.), None, NONE);
        bench.sent();
    }
}

#[gpui::test]
fn cada_boton_es_el_suyo_y_por_fuera_se_queda_en_el_borde(cx: &mut TestAppContext) {
    use MouseEventKind::{Move, Press, Release};
    let mut bench = Bench::on_windows(cx, with(lines(0, 5), tracking(MouseTracking::Button)));
    for (button, expected) in [
        (gpui::MouseButton::Left, MouseButton::Left),
        (gpui::MouseButton::Middle, MouseButton::Middle),
        (gpui::MouseButton::Right, MouseButton::Right),
    ] {
        bench.mouse_down(at(2, 1), button, CTRL, 1);
        bench.mouse_move(near(-3., 99.), Some(button), CTRL);
        bench.mouse_move(near(99., 1.5), Some(button), CTRL);
        bench.mouse_up(near(99., -5.), button, CTRL);
        let sent = bench.sent();
        let mods = sent.iter().map(|command| match command {
            Command::Input {
                event: InputEvent::Mouse(event),
                ..
            } => event.mods,
            other => panic!("{other:?}"),
        });
        assert!({ mods }.all(|mods| mods == tg_vt::Modifiers::CTRL));
        bench.sent.borrow_mut().extend(sent);
        let expected = [
            (Press(expected), 2, 1),
            (Move(Some(expected)), 0, 5),
            (Move(Some(expected)), 19, 1),
            (Release(expected), 19, 0),
        ];
        assert_eq!(told(&mut bench), expected);
    }
    // Los botones de atrás y adelante no son de un terminal.
    let back = gpui::MouseButton::Navigate(gpui::NavigationDirection::Back);
    bench.mouse_down(at(2, 1), back, NONE, 1);
    bench.mouse_up(at(2, 1), back, NONE);
    assert_eq!(bench.sent(), []);
}

#[gpui::test]
fn un_arrastre_acaba_como_empezo(cx: &mut TestAppContext) {
    use MouseEventKind::{Move, Press, Release, Wheel};
    let (free, asked) = (
        lines(10, 15),
        with(lines(10, 15), tracking(MouseTracking::Button)),
    );
    let left = MouseButton::Left;
    let mut bench = Bench::on_windows(cx, free.clone());

    // Empieza seleccionando, y el programa pide el ratón a mitad.
    bench.mouse_down(near(2., 1.5), gpui::MouseButton::Left, NONE, 1);
    bench.mouse_move(near(4., 1.5), LEFT, NONE);
    bench.show(asked.clone());
    assert_eq!(style(&mut bench), CursorStyle::IBeam);
    bench.mouse_move(near(6., 1.5), LEFT, NONE);
    // También el otro botón, y la rueda.
    bench.mouse_down(near(6., 1.5), gpui::MouseButton::Right, NONE, 1);
    bench.mouse_up(near(6., 1.5), gpui::MouseButton::Right, NONE);
    bench.wheel(at(6, 1), ScrollDelta::Lines(point(0., 3.)), NONE);
    assert_eq!(scrolls(&mut bench), [Scroll::By(-3)]);
    bench.mouse_up(near(7., 1.5), gpui::MouseButton::Left, NONE);
    assert_eq!(bench.sent(), []);
    assert_eq!(selected(&mut bench), Some(((11, 2), (11, 6))));

    // Empieza en el programa. Que se pulse Mayús, que se suba o que haya otro botón no lo
    // cambian.
    bench.mouse_down(at(2, 1), gpui::MouseButton::Left, NONE, 1);
    assert_eq!(selected(&mut bench), None);
    bench.mouse_move(at(3, 1), LEFT, SHIFT);
    bench.show(with(lines(8, 15), tracking(MouseTracking::Button)));
    assert_eq!(style(&mut bench), CursorStyle::Arrow);
    bench.mouse_move(at(4, 1), LEFT, NONE);
    bench.mouse_down(at(4, 1), gpui::MouseButton::Right, SHIFT, 1);
    bench.wheel(at(4, 1), ScrollDelta::Lines(point(3., 0.)), SHIFT);
    bench.mouse_up(at(4, 1), gpui::MouseButton::Left, SHIFT);
    bench.mouse_up(at(5, 1), gpui::MouseButton::Right, SHIFT);
    let expected = [
        (Press(left), 2, 1),
        (Move(Some(left)), 3, 1),
        (Move(Some(left)), 4, 1),
        (Press(MouseButton::Right), 4, 1),
        (Wheel(WheelDirection::Up), 4, 1),
        (Release(left), 4, 1),
        (Release(MouseButton::Right), 5, 1),
    ];
    assert_eq!(told(&mut bench), expected);

    // Y si el programa deja de pedirlo, lo que queda no es de nadie.
    bench.show(asked);
    bench.mouse_down(at(2, 1), gpui::MouseButton::Left, NONE, 1);
    // Pasar por encima de la barra no la enseña.
    bench.mouse_move(near(20.5, 1.5), LEFT, NONE);
    assert_eq!(thumb(&mut bench), None);
    bench.sent();
    bench.show(free);
    bench.mouse_move(at(5, 1), LEFT, NONE);
    bench.mouse_up(at(7, 1), gpui::MouseButton::Left, NONE);
    assert_eq!(bench.sent(), []);
    assert_eq!(selected(&mut bench), None);
}

/// Si el botón se suelta donde la ventana no se entera, se nota al volver.
#[gpui::test]
fn lo_que_se_solto_sin_verlo_se_da_por_soltado(cx: &mut TestAppContext) {
    use MouseEventKind::{Press, Release};
    let mut bench = Bench::on_windows(cx, with(lines(0, 5), tracking(MouseTracking::Button)));
    bench.mouse_down(at(2, 1), gpui::MouseButton::Left, NONE, 1);
    bench.mouse_move(at(4, 1), None, NONE);
    let left = MouseButton::Left;
    // Donde se vio por última vez.
    assert_eq!(
        told(&mut bench),
        [(Press(left), 2, 1), (Release(left), 2, 1)]
    );

    // Aunque sea fuera, si es donde se soltó otro.
    let right = MouseButton::Right;
    bench.mouse_down(at(2, 1), gpui::MouseButton::Left, NONE, 1);
    bench.mouse_down(at(2, 1), gpui::MouseButton::Right, NONE, 1);
    bench.mouse_up(near(99., 1.5), gpui::MouseButton::Right, NONE);
    bench.mouse_move(at(4, 1), None, NONE);
    let expected = [
        (Press(left), 2, 1),
        (Press(right), 2, 1),
        (Release(right), 19, 1),
        (Release(left), 19, 1),
    ];
    assert_eq!(told(&mut bench), expected);

    bench.show(lines(0, 5));
    bench.mouse_down(near(2., 1.5), gpui::MouseButton::Left, NONE, 1);
    bench.mouse_move(near(4., 1.5), LEFT, NONE);
    bench.mouse_move(near(9., 1.5), None, NONE);
    assert_eq!(selected(&mut bench), Some(((1, 2), (1, 3))));
    bench.mouse_move(near(9., 3.5), LEFT, NONE);
    assert_eq!(selected(&mut bench), Some(((1, 2), (1, 3))));
}

/// Al cambiar de pestaña con un botón pulsado, soltarlo ya no se ve.
#[gpui::test]
fn si_se_esconde_se_suelta_todo(cx: &mut TestAppContext) {
    use MouseEventKind::{Press, Release};
    let hide = |bench: &mut Bench| {
        bench.cx.update(|window, cx| {
            window.replace_root(cx, |_, _| gpui::Empty);
        });
        // En los tests, GPUI pinta al acabar un cambio, y lo que suelta el fotograma no lo
        // mira hasta el siguiente. En la app, pintar es ya uno.
        bench.cx.update(|_, _| ());
    };
    let move_focus = |bench: &mut Bench| {
        bench.cx.update(|window, cx| {
            let other = cx.focus_handle();
            other.focus(window, cx);
        });
        bench.cx.run_until_parked();
    };
    let (left, right) = (MouseButton::Left, MouseButton::Right);

    // Da igual que el foco se haya ido antes a otra parte de la app: por eso solo no se
    // suelta, porque la vista sigue ahí.
    for leaves_first in [false, true] {
        let asked = with(lines(0, 5), tracking(MouseTracking::Button));
        let mut bench = Bench::on_windows(cx, asked);
        bench.mouse_down(at(2, 1), gpui::MouseButton::Left, NONE, 1);
        bench.mouse_down(at(2, 1), gpui::MouseButton::Right, NONE, 1);
        if leaves_first {
            move_focus(&mut bench);
        }
        let pressed = [(Press(left), 2, 1), (Press(right), 2, 1)];
        assert_eq!(told(&mut bench), pressed);
        hide(&mut bench);
        let released = [(Release(left), 2, 1), (Release(right), 2, 1)];
        assert_eq!(told(&mut bench), released, "{leaves_first}");
        bench.mouse_up(at(2, 1), gpui::MouseButton::Left, NONE);
        assert_eq!(bench.sent(), []);
    }

    for leaves_first in [false, true] {
        let mut bench = Bench::on_windows(cx, lines(50, 105));
        bench.mouse_down(near(4., 2.5), gpui::MouseButton::Left, NONE, 1);
        bench.mouse_move(near(2., -0.1), LEFT, NONE);
        if leaves_first {
            move_focus(&mut bench);
            assert!(bench.has_clocks());
        }
        assert_eq!(scrolls(&mut bench), [Scroll::By(-1)]);
        hide(&mut bench);
        assert!(!bench.has_clocks(), "{leaves_first}");
        bench.wait(LONG);
        assert_eq!(scrolls(&mut bench), []);
        // Lo que ya estaba seleccionado se queda.
        assert_eq!(selected(&mut bench), Some(((50, 2), (52, 3))));
    }

    // Tampoco queda nada de lo que iba con el puntero, ni de las teclas: con Ctrl+Tab, por
    // ejemplo, se suelta Ctrl en la otra pestaña.
    let mut bench = Bench::on_windows(cx, linked());
    bench.mouse_move(at(8, 0), None, CTRL);
    assert!(address(&mut bench).is_some());
    hide(&mut bench);
    assert_eq!(address(&mut bench), None);
    bench.show(linked());
    assert_eq!(address(&mut bench), None);
}

/// Con otra ventana delante, puede que esta ni se vea.
#[gpui::test]
fn al_irse_la_ventana_se_para_el_historial(cx: &mut TestAppContext) {
    let mut bench = Bench::on_windows(cx, lines(50, 105));
    bench.mouse_down(near(4., 2.5), gpui::MouseButton::Left, NONE, 1);
    bench.mouse_move(near(2., -0.1), LEFT, NONE);
    bench.cx.deactivate_window();
    assert_eq!(scrolls(&mut bench), [Scroll::By(-1)]);
    bench.wait(LONG);
    assert_eq!(scrolls(&mut bench), []);
    // Si se sigue arrastrando, sigue.
    bench.mouse_move(near(2., -0.2), LEFT, NONE);
    assert_eq!(scrolls(&mut bench), [Scroll::By(-1)]);
    bench.mouse_up(near(2., -0.2), gpui::MouseButton::Left, NONE);
}

/// Un botón que se pulsa otra vez sin haber visto que se soltaba se suelta una sola.
#[gpui::test]
fn un_boton_pulsado_dos_veces_se_suelta_una(cx: &mut TestAppContext) {
    use MouseEventKind::{Press, Release};
    let mut bench = Bench::on_windows(cx, with(lines(0, 5), tracking(MouseTracking::Normal)));
    let left = MouseButton::Left;
    bench.mouse_down(at(2, 1), gpui::MouseButton::Left, NONE, 1);
    bench.mouse_down(at(4, 1), gpui::MouseButton::Left, NONE, 1);
    bench.mouse_up(at(4, 1), gpui::MouseButton::Left, NONE);
    bench.mouse_move(at(5, 1), None, NONE);
    let expected = [
        (Press(left), 2, 1),
        (Press(left), 4, 1),
        (Release(left), 4, 1),
    ];
    assert_eq!(told(&mut bench), expected);
}

/// Los tests no pueden decir que el puntero ha salido de la ventana: se le dice a la vista.
#[gpui::test]
fn al_salir_de_la_ventana_se_va_lo_del_puntero(cx: &mut TestAppContext) {
    let mut bench = Bench::on_windows(cx, linked());
    let leave = |bench: &mut Bench| {
        bench.update(|view, cx| {
            view.left_window();
            cx.notify();
        });
    };
    bench.mouse_move(at(8, 0), None, CTRL);
    assert!(address(&mut bench).is_some());
    leave(&mut bench);
    assert_eq!(address(&mut bench), None);
    bench.mouse_move(near(20.5, 3.), None, NONE);
    assert!(thumb(&mut bench).is_some());
    leave(&mut bench);
    assert_eq!(thumb(&mut bench), None);
    // Lo que se arrastra sigue.
    bench.mouse_down(near(2., 2.5), gpui::MouseButton::Left, NONE, 1);
    bench.mouse_move(near(4., 2.5), LEFT, NONE);
    leave(&mut bench);
    bench.show(lines(8, 15));
    assert_eq!(selected(&mut bench), Some(((10, 4), (12, 1))));
}

#[gpui::test]
fn si_acaba_con_un_boton_pulsado_no_se_le_dice_nada(cx: &mut TestAppContext) {
    let mut bench = Bench::on_windows(cx, with(lines(0, 5), tracking(MouseTracking::Any)));
    bench.mouse_down(at(2, 1), gpui::MouseButton::Left, NONE, 1);
    assert_eq!(told(&mut bench).len(), 1);
    bench.update(|view, cx| view.stop_program(cx));
    bench.mouse_move(at(4, 1), LEFT, NONE);
    bench.wheel(at(4, 1), ScrollDelta::Lines(point(0., 3.)), NONE);
    bench.mouse_up(at(4, 1), gpui::MouseButton::Left, NONE);
    assert_eq!(bench.sent(), []);
    bench.drag(near(2., 1.5), near(4., 1.5), NONE);
    assert_eq!(selected(&mut bench), Some(((1, 2), (1, 3))));
}

/// Algo que se arrastra por encima y se cogió en otro sitio no es para el programa.
#[gpui::test]
fn lo_que_pasa_por_encima_no_es_suyo(cx: &mut TestAppContext) {
    let mut bench = Bench::on_windows(cx, with(lines(10, 15), tracking(MouseTracking::Any)));
    bench.mouse_move(at(2, 1), LEFT, NONE);
    bench.mouse_move(near(20.5, 1.5), LEFT, NONE);
    bench.mouse_up(at(3, 1), gpui::MouseButton::Left, NONE);
    // Ni lo que se hace fuera.
    bench.drag(near(2., 90.), near(5., 90.), NONE);
    bench.wheel(near(2., 90.), ScrollDelta::Lines(point(0., 3.)), NONE);
    assert_eq!(bench.sent(), []);
    assert_eq!(thumb(&mut bench), None);
    // La barra tampoco: es de la vista.
    bench.mouse_move(near(20.5, 1.5), None, NONE);
    assert_eq!(bench.sent(), []);
    assert!(thumb(&mut bench).is_some());
    bench.mouse_move(near(20.5, 90.), None, NONE);
    assert_eq!(thumb(&mut bench), None);
    assert_eq!(selected(&mut bench), None);
}

// La rueda.

#[gpui::test]
fn la_rueda_mueve_el_historial(cx: &mut TestAppContext) {
    let mut bench = Bench::on_windows(cx, lines(10, 15));
    let notch = |lines| ScrollDelta::Lines(point(0., lines));
    let slide = |pixels| ScrollDelta::Pixels(point(px(0.), px(pixels)));
    bench.wheel(at(2, 2), notch(3.), NONE);
    bench.wheel(at(2, 2), notch(-3.), NONE);
    // Un panel táctil da píxeles, y una línea son 17.
    for _ in 0..34 {
        bench.wheel(at(2, 2), slide(1.), NONE);
    }
    bench.wheel(at(2, 2), slide(-17. * 4.), NONE);
    // Una página por muesca, como la cuenta GPUI en Windows.
    bench.wheel(at(2, 2), notch(u32::MAX as f32), NONE);
    let expected = [-3, 3, -1, -1, 4, -6].map(Scroll::By);
    assert_eq!(scrolls(&mut bench), expected);

    // Sin historial no hay nada que mover.
    bench.show(lines(0, 5));
    bench.wheel(at(2, 2), notch(3.), NONE);
    assert_eq!(bench.sent(), []);
}

#[gpui::test]
fn la_rueda_es_del_programa_si_la_pide(cx: &mut TestAppContext) {
    use MouseEventKind::Wheel;
    use WheelDirection::{Down, Left, Right, Up};
    let mut bench = Bench::on_windows(cx, with(lines(10, 15), tracking(MouseTracking::Normal)));
    let turn = |x, y| ScrollDelta::Lines(point(x, y));
    // Una muesca, un aviso.
    bench.wheel(at(3, 2), turn(0., 3.), NONE);
    bench.wheel(at(3, 2), turn(0., -3.), CTRL);
    bench.wheel(at(3, 2), turn(3., 0.), NONE);
    bench.wheel(at(3, 2), turn(-3., 0.), NONE);
    bench.wheel(at(4, 2), turn(0., 6.), NONE);
    let expected = [
        (Wheel(Up), 3, 2),
        (Wheel(Down), 3, 2),
        (Wheel(Left), 3, 2),
        (Wheel(Right), 3, 2),
        (Wheel(Up), 4, 2),
        (Wheel(Up), 4, 2),
    ];
    assert_eq!(told(&mut bench), expected);
    // Un panel táctil, una línea cada uno.
    for _ in 0..17 {
        let slide = ScrollDelta::Pixels(point(px(0.), px(2.)));
        bench.wheel(at(3, 2), slide, NONE);
    }
    assert_eq!(told(&mut bench), [(Wheel(Up), 3, 2), (Wheel(Up), 3, 2)]);

    // Con Mayús, que en Windows la da de lado, o con la vista subida, el historial.
    bench.wheel(at(3, 2), turn(3., 0.), SHIFT);
    assert_eq!(scrolls(&mut bench), [Scroll::By(-3)]);
    bench.show(with(lines(7, 15), tracking(MouseTracking::Normal)));
    bench.wheel(at(3, 2), turn(0., 3.), NONE);
    assert_eq!(scrolls(&mut bench), [Scroll::By(-3)]);
    // Con el modo más antiguo, el programa no sabe de ruedas.
    bench.show(with(lines(10, 15), tracking(MouseTracking::X10)));
    bench.wheel(at(3, 2), turn(0., 3.), NONE);
    assert_eq!(scrolls(&mut bench), [Scroll::By(-3)]);
}

/// Si la vista está dentro de algo que también se desplaza, solo se mueve ella.
#[gpui::test]
fn la_rueda_no_mueve_lo_de_fuera(cx: &mut TestAppContext) {
    struct Outside(Entity<TerminalView>, Rc<Cell<usize>>);
    impl Render for Outside {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let turns = self.1.clone();
            div()
                .size_full()
                .pb(px(17.))
                .on_scroll(move |_, _, _| turns.set(turns.get() + 1))
                .child(self.0.clone())
        }
    }
    let mut bench = Bench::on_windows(cx, lines(10, 15));
    let (view, turns) = (bench.view.clone(), Rc::new(Cell::new(0)));
    let outside = Outside(view, turns.clone());
    bench.cx.update(|window, cx| {
        window.replace_root(cx, |_, _| outside);
    });
    bench.cx.run_until_parked();
    bench.sent();
    let notch = ScrollDelta::Lines(point(0., 3.));
    bench.wheel(at(2, 2), notch, NONE);
    assert_eq!(
        (scrolls(&mut bench), turns.get()),
        (vec![Scroll::By(-3)], 0)
    );
    // Fuera de ella, es de quien la tiene dentro.
    bench.wheel(near(2., 5.8), notch, NONE);
    assert_eq!((bench.sent(), turns.get()), (vec![], 1));
}

#[gpui::test]
fn en_la_pantalla_alternativa_la_rueda_son_flechas(cx: &mut TestAppContext) {
    let alt = Modes {
        alt_screen: true,
        alternate_scroll: true,
        ..Modes::default()
    };
    let mut bench = Bench::on_windows(cx, with(lines(0, 5), alt));
    let turn = |lines| ScrollDelta::Lines(point(0., lines));
    let arrows = |bench: &mut Bench| -> Vec<(Key, KeyAction)> {
        let keys = bench.keys();
        // Con su tecla virtual, que es lo que lee un programa de Windows.
        assert!(keys.iter().all(|key| key.physical.is_some()));
        keys.iter().map(|key| (key.key, key.action)).collect()
    };
    bench.wheel(at(2, 2), turn(2.), NONE);
    let stroke = |key| [(key, KeyAction::Press), (key, KeyAction::Release)];
    assert_eq!(arrows(&mut bench), [stroke(Key::ArrowUp); 2].concat());
    bench.wheel(at(2, 2), turn(-1.), NONE);
    assert_eq!(arrows(&mut bench), stroke(Key::ArrowDown));

    // Con Mayús no: y como no tiene historial, no es para nadie. Igual si no quiere flechas,
    // si hay algo a medio componer o si el programa ha acabado.
    bench.wheel(at(2, 2), turn(3.), SHIFT);
    let mut plain = lines(0, 5);
    plain.modes.alt_screen = true;
    bench.show(plain);
    bench.wheel(at(2, 2), turn(3.), NONE);
    bench.show(with(lines(0, 5), alt));
    bench.update(|view, _| view.typing.compose(Composition::new("に", None)));
    bench.wheel(at(2, 2), turn(3.), NONE);
    bench.update(|view, cx| view.stop_program(cx));
    bench.wheel(at(2, 2), turn(3.), NONE);
    assert_eq!(bench.sent(), []);

    // Si pide el ratón, el ratón.
    let mut bench = Bench::on_windows(
        cx,
        with(
            lines(0, 5),
            Modes {
                mouse_tracking: MouseTracking::Normal,
                ..alt
            },
        ),
    );
    bench.wheel(at(2, 2), turn(3.), NONE);
    let up = MouseEventKind::Wheel(WheelDirection::Up);
    assert_eq!(told(&mut bench), [(up, 2, 2)]);
}

// La barra.

#[gpui::test]
fn la_barra_sale_con_la_vista_subida_o_el_puntero_encima(cx: &mut TestAppContext) {
    let mut bench = Bench::on_windows(cx, lines(10, 15));
    let on_bar = near(20.5, 3.);
    assert_eq!(thumb(&mut bench), None);
    // Vale con que gire la rueda: puede que la vista haya aparecido debajo del puntero.
    let nothing = ScrollDelta::Lines(point(0., 0.));
    let renders = bench.renders_in(|bench| bench.wheel(on_bar, nothing, NONE));
    assert_eq!(renders, 1);
    // 16 líneas en 110 píxeles, y se ven las seis de abajo. La vista mide 176 de ancho, y
    // los cuatro últimos son del borde del panel.
    let expected = Thumb {
        x: 166..172,
        y: 69..110,
        hot: true,
    };
    assert_eq!(thumb(&mut bench), Some(expected.clone()));
    let theme = Theme::for_scheme(ColorScheme::Dark);
    let painted = |bench: &mut Bench| {
        let (_, orders) = bench.highlights();
        let [Order::Quad { bounds, color }] = &orders[..] else {
            panic!("{orders:?}");
        };
        (f32::from(bounds.origin.y), *color)
    };
    let color = Hsla::from(theme.text.tertiary);
    assert_eq!(painted(&mut bench), (69., color));
    let quads = bench.cx.update(|window, _| window.painted_quads());
    let is_thumb = |quad: &&gpui::Quad| quad.background == color.into();
    assert_eq!(quads.iter().filter(is_thumb).count(), 1);

    // Se va con el puntero, y después no se repinta nada.
    let renders = bench.renders_in(|bench| {
        bench.mouse_move(near(10., 3.), None, NONE);
        bench.wait(LONG);
    });
    assert_eq!((renders, thumb(&mut bench)), (1, None));
    assert!(!bench.has_clocks());

    // Con la vista subida se queda, sin que tampoco cueste nada.
    bench.show(lines(5, 15));
    let up = thumb(&mut bench).unwrap();
    assert_eq!((up.y, up.hot), (35..76, false));
    assert_eq!(painted(&mut bench), (35., theme.border.control.into()));
    assert_eq!(bench.renders_in(|bench| bench.wait(LONG)), 0);
    bench.show(lines(10, 15));
    assert_eq!(thumb(&mut bench), None);

    // Ni sin historial ni en la pantalla alternativa.
    let mut alt = lines(10, 15);
    alt.modes.alt_screen = true;
    for frame in [lines(0, 5), alt] {
        bench.show(frame);
        bench.mouse_move(near(10., 3.), None, NONE);
        assert_eq!(
            bench.renders_in(|bench| bench.mouse_move(on_bar, None, NONE)),
            0
        );
        assert_eq!(thumb(&mut bench), None);
    }

    // Quien pide verlas siempre la ve también abajo.
    bench.show(lines(10, 15));
    bench.mouse_move(near(10., 3.), None, NONE);
    bench.cx.update(|_, cx| {
        gpui_component::Theme::set_scrollbar_mode(ScrollbarMode::Always, cx);
    });
    bench.cx.run_until_parked();
    let expected = Thumb {
        hot: false,
        ..expected
    };
    assert_eq!(thumb(&mut bench), Some(expected));
}

/// La barra se coge por todo el tirador y desde él hasta el borde, que es donde se acaba al
/// llevar el ratón a la derecha del todo. A su izquierda se selecciona.
#[gpui::test]
fn por_donde_se_coge_la_barra(cx: &mut TestAppContext) {
    let mut bench = Bench::on_windows(cx, lines(100, 105));
    for (x, is_bar) in [(165., false), (166., true), (171., true), (175., true)] {
        let on = |y: f32| gpui::point(px(x), px(y));
        bench.drag(on(100.), on(57.), NONE);
        let expected = is_bar.then_some(Scroll::To(50));
        assert_eq!(scrolls(&mut bench), Vec::from_iter(expected), "{x}");
        assert_eq!(selected(&mut bench).is_some(), !is_bar, "{x}");
        bench.update(|view, _| view.selection = None);
    }
}

#[gpui::test]
fn arrastrar_la_barra_lleva_a_su_linea(cx: &mut TestAppContext) {
    // 100 líneas de historial y seis filas: el tirador mide lo mínimo, 24 de 110 píxeles.
    let mut bench = Bench::on_windows(cx, lines(100, 105));
    let on = |y: f32| gpui::point(px(170.), px(y));
    // Cogerlo no mueve nada.
    bench.mouse_down(on(100.), gpui::MouseButton::Left, NONE, 1);
    assert_eq!(scrolls(&mut bench), []);
    bench.mouse_move(on(57.), LEFT, NONE);
    // Aunque el puntero se salga de la barra, y sin repetir.
    bench.mouse_move(near(3., 3.1), LEFT, NONE);
    bench.mouse_move(on(-50.), LEFT, NONE);
    bench.mouse_move(on(-60.), LEFT, NONE);
    let expected = [50, 0].map(Scroll::To);
    assert_eq!(scrolls(&mut bench), expected);
    assert_eq!(style(&mut bench), CursorStyle::IBeam);
    // Lo que se ve lo dice el núcleo.
    assert_eq!(thumb(&mut bench).unwrap().y, 86..110);
    bench.show(lines(0, 105));
    assert_eq!(thumb(&mut bench).unwrap().y, 0..24);
    // Abajo del todo se queda con lo que escriba el programa. Cuenta dónde se suelta.
    bench.mouse_up(on(500.), gpui::MouseButton::Left, NONE);
    assert_eq!(scrolls(&mut bench), [Scroll::Bottom]);
    bench.mouse_move(on(30.), None, NONE);
    assert_eq!(scrolls(&mut bench), []);
    assert_eq!(selected(&mut bench), None);

    // Fuera del tirador, va ahí. Y es de la vista aunque el programa pida el ratón.
    bench.show(with(lines(100, 105), tracking(MouseTracking::Any)));
    bench.mouse_down(on(12.), gpui::MouseButton::Left, NONE, 1);
    bench.mouse_up(on(12.), gpui::MouseButton::Left, NONE);
    assert_eq!(scrolls(&mut bench), [Scroll::To(0)]);
}

/// Lo que escribe el programa alarga el historial, y el mismo punto de la barra es ya otra
/// línea. Mientras no se mueva el ratón, lo que se está leyendo no se mueve.
#[gpui::test]
fn la_barra_no_se_mueve_sola(cx: &mut TestAppContext) {
    let mut bench = Bench::on_windows(cx, lines(100, 105));
    let on = |y: f32| gpui::point(px(170.), px(y));
    bench.mouse_down(on(100.), gpui::MouseButton::Left, NONE, 1);
    bench.mouse_move(on(57.), LEFT, NONE);
    assert_eq!(scrolls(&mut bench), [Scroll::To(50)]);
    bench.show(lines(50, 145));
    // Windows repite el movimiento cuando se repinta lo que hay debajo del puntero.
    bench.mouse_move(on(57.), LEFT, NONE);
    bench.mouse_up(on(57.), gpui::MouseButton::Left, NONE);
    assert_eq!(scrolls(&mut bench), []);

    // Ni con cogerlo y soltarlo.
    let y = thumb(&mut bench).unwrap().y.start as f32 + 5.;
    bench.mouse_down(on(y), gpui::MouseButton::Left, NONE, 1);
    bench.show(lines(50, 185));
    bench.mouse_up(on(y), gpui::MouseButton::Left, NONE);
    assert_eq!(scrolls(&mut bench), []);
    // Soltarlo en otro sitio sí cuenta, aunque no se haya visto el camino.
    let y = thumb(&mut bench).unwrap().y.start as f32 + 5.;
    bench.mouse_down(on(y), gpui::MouseButton::Left, NONE, 1);
    bench.mouse_up(on(-50.), gpui::MouseButton::Left, NONE);
    assert_eq!(scrolls(&mut bench), [Scroll::To(0)]);
}

// Los enlaces.

const URL: &str = "https://ejemplo.es/ruta";

/// Una pantalla con un enlace en las dos primeras filas y otro que no se puede abrir.
fn linked() -> Frame {
    let mut frame = lines(10, 15);
    link(&mut frame.rows[0], 6..20, URL);
    link(&mut frame.rows[1], 0..5, URL);
    link(&mut frame.rows[3], 0..5, "file:///C:/algo.exe");
    frame
}

/// Las filas subrayadas, con el principio y el ancho.
fn underlined(bench: &mut Bench) -> Vec<[f32; 3]> {
    let (marks, _) = bench.highlights();
    let color = Hsla::from(Theme::for_scheme(ColorScheme::Dark).terminal.text);
    let lines = marks.iter().filter_map(|order| match order {
        Order::Quad {
            bounds,
            color: line,
        } if *line == color => {
            assert_eq!(bounds.size.height, px(1.));
            Some([bounds.origin.y, bounds.origin.x, bounds.size.width].map(f32::from))
        }
        _ => None,
    });
    lines.collect()
}

fn address(bench: &mut Bench) -> Option<String> {
    let link = bench.view.read_with(&bench.cx, |view, _| view.link.clone());
    link.map(|link| link.address)
}

#[gpui::test]
fn con_ctrl_se_ve_a_donde_lleva_un_enlace(cx: &mut TestAppContext) {
    let mut bench = Bench::on_windows(cx, linked());
    // Sin Ctrl no es más que texto.
    bench.mouse_move(at(8, 0), None, NONE);
    assert_eq!(
        (address(&mut bench), style(&mut bench)),
        (None, CursorStyle::IBeam)
    );
    // Vale pulsarlo con el puntero ya encima.
    let renders = bench.renders_in(|bench| bench.cx.simulate_modifiers_change(CTRL));
    assert_eq!(renders, 1);
    assert_eq!(address(&mut bench).as_deref(), Some(URL));
    assert_eq!(style(&mut bench), CursorStyle::PointingHand);
    // Entero, con las dos filas.
    let marks = underlined(&mut bench);
    let widths: Vec<_> = marks.iter().map(|[_, x, width]| [*x, *width]).collect();
    assert_eq!(widths, [[56., 112.], [8., 40.]]);
    assert_eq!(marks[1][0] - marks[0][0], 17.);
    // Por dentro del mismo no cambia nada.
    let renders = bench.renders_in(|bench| {
        bench.mouse_move(at(9, 0), None, CTRL);
        bench.mouse_move(at(1, 1), None, CTRL);
    });
    assert_eq!(renders, 0);
    let renders = bench.renders_in(|bench| bench.cx.simulate_modifiers_change(NONE));
    assert_eq!((renders, address(&mut bench)), (1, None));
    assert_eq!(underlined(&mut bench), Vec::<[f32; 3]>::new());

    let alt_gr = Held { alt: true, ..CTRL };
    for (what, col, row, held) in [
        ("otro texto", 2, 0, CTRL),
        ("lo que no se puede abrir", 2, 3, CTRL),
        ("con AltGr", 8, 0, alt_gr),
        ("con Mayús", 8, 0, SHIFT),
    ] {
        bench.mouse_move(at(col, row), None, held);
        assert_eq!(address(&mut bench), None, "{what}");
        assert_eq!(style(&mut bench), CursorStyle::IBeam, "{what}");
    }

    // En el margen no hay ninguno.
    bench.mouse_move(near(-0.5, 1.5), None, CTRL);
    assert_eq!(address(&mut bench), None);
    // Ni pasando por encima mientras se selecciona.
    bench.mouse_down(at(8, 2), gpui::MouseButton::Left, NONE, 1);
    bench.mouse_move(at(8, 0), LEFT, CTRL);
    assert_eq!(address(&mut bench), None);
    bench.mouse_up(at(8, 2), gpui::MouseButton::Left, NONE);

    // Si lo de debajo cambia, o se mueve, o la ventana deja de estar delante, se va.
    for frame in [lines(10, 15), lines(9, 15)] {
        bench.show(linked());
        bench.mouse_move(at(8, 0), None, CTRL);
        assert!(address(&mut bench).is_some());
        bench.show(frame);
        assert_eq!(address(&mut bench), None);
    }
    bench.show(linked());
    bench.mouse_move(at(8, 0), None, CTRL);
    bench.cx.deactivate_window();
    assert_eq!(address(&mut bench), None);
}

#[gpui::test]
fn con_ctrl_y_un_clic_se_abre(cx: &mut TestAppContext) {
    let mut bench = Bench::on_windows(cx, linked());
    // Pulsar enseña a dónde lleva, aunque antes no se haya movido el ratón.
    bench.mouse_down(at(8, 0), gpui::MouseButton::Left, CTRL, 1);
    assert_eq!(address(&mut bench).as_deref(), Some(URL));
    bench.mouse_up(near(90., 90.), gpui::MouseButton::Left, CTRL);
    // Nada de esto abre nada.
    bench.drag(at(8, 0), at(8, 0), NONE);
    bench.drag(at(2, 3), at(2, 3), CTRL);
    // Se pulsa en uno y se suelta fuera, y al revés.
    bench.drag(at(8, 0), at(8, 2), CTRL);
    bench.drag(at(8, 2), at(8, 0), CTRL);
    bench.update(|view, cx| view.deselect(cx));
    // Se suelta Ctrl antes que el botón.
    bench.mouse_down(at(8, 0), gpui::MouseButton::Left, CTRL, 1);
    bench.mouse_up(at(8, 0), gpui::MouseButton::Left, NONE);
    // El botón derecho.
    bench.mouse_down(at(8, 0), gpui::MouseButton::Right, CTRL, 1);
    bench.mouse_up(at(8, 0), gpui::MouseButton::Right, CTRL);
    assert_eq!(bench.cx.opened_url(), None);

    // De una fila a la otra es el mismo.
    bench.mouse_down(at(8, 0), gpui::MouseButton::Left, CTRL, 1);
    assert_eq!(bench.cx.opened_url(), None);
    bench.mouse_move(at(9, 0), LEFT, CTRL);
    bench.mouse_up(at(1, 1), gpui::MouseButton::Left, CTRL);
    assert_eq!(bench.cx.opened_url().as_deref(), Some(URL));
    assert_eq!(selected(&mut bench), None);
    assert_eq!(bench.sent(), []);
}

#[gpui::test]
fn en_macos_un_enlace_se_ve_con_cmd(cx: &mut TestAppContext) {
    set_os(cx, OperatingSystem::Mac);
    let mut bench = Bench::new(cx, linked());
    let cmd = Held {
        platform: true,
        ..NONE
    };
    for (held, expected) in [(CTRL, None), (cmd, Some(URL))] {
        bench.mouse_move(at(8, 0), None, held);
        assert_eq!(address(&mut bench).as_deref(), expected);
    }
}

/// Si el programa pide el ratón, el clic es suyo, también con Ctrl. Con Mayús y Ctrl, no.
#[gpui::test]
fn el_enlace_de_un_programa_con_raton_pide_mayus(cx: &mut TestAppContext) {
    let mut bench = Bench::on_windows(cx, with(linked(), tracking(MouseTracking::Normal)));
    bench.drag(at(8, 0), at(8, 0), CTRL);
    assert_eq!(told(&mut bench).len(), 2);
    assert_eq!((address(&mut bench), bench.cx.opened_url()), (None, None));

    let both = Held {
        shift: true,
        ..CTRL
    };
    bench.mouse_down(at(2, 2), gpui::MouseButton::Left, NONE, 1);
    bench.mouse_move(at(8, 0), LEFT, both);
    assert_eq!(address(&mut bench), None);
    bench.mouse_up(at(8, 0), gpui::MouseButton::Left, both);
    bench.sent();
    bench.mouse_move(at(8, 0), None, both);
    assert_eq!(address(&mut bench).as_deref(), Some(URL));
    bench.drag(at(8, 0), at(8, 0), both);
    assert_eq!(bench.cx.opened_url().as_deref(), Some(URL));
    assert_eq!(bench.sent(), []);
}

/// La dirección se ve abajo, y arriba si abajo taparía el enlace.
#[gpui::test]
fn la_direccion_no_tapa_el_enlace(cx: &mut TestAppContext) {
    let mut rows = vec![Vec::<Char>::new(); 20];
    rows[2] = cells("arriba");
    for row in &mut rows[16..19] {
        *row = cells("abajo");
    }
    let mut frame = screen(40, 20, &rows);
    let target = "https://usuario@ejemplo.es/";
    link(&mut frame.rows[2], 0..6, target);
    for (y, target) in [(16, target), (17, "https://ejemplo.es/a"), (18, target)] {
        link(&mut frame.rows[y], 0..5, target);
    }
    let mut bench = Bench::on_windows(cx, frame);
    let panel = Hsla::from(Theme::for_scheme(ColorScheme::Dark).surface.panel);
    let label = |bench: &mut Bench| -> Vec<[f32; 2]> {
        let quads = bench.cx.update(|window, _| window.painted_quads());
        let label = quads.iter().filter(|quad| quad.background == panel.into());
        label
            .map(|quad| [quad.bounds.origin.y, quad.bounds.size.height].map(|y| y.0))
            .collect()
    };
    assert_eq!(label(&mut bench), Vec::<[f32; 2]>::new());
    bench.mouse_move(at(2, 2), None, CTRL);
    // Una línea de 16, con 4 de margen y uno de borde por cada lado. La ventana mide 348.
    assert_eq!(label(&mut bench), [[322., 26.]]);
    bench.mouse_move(at(2, 18), None, CTRL);
    assert_eq!(label(&mut bench), [[0., 26.]]);
    // Se cuenta con que ocupe dos: la segunda taparía la fila 17, y la 16 no.
    bench.mouse_move(at(2, 17), None, CTRL);
    assert_eq!(label(&mut bench), [[0., 26.]]);
    bench.mouse_move(at(2, 16), None, CTRL);
    assert_eq!(label(&mut bench), [[322., 26.]]);
    // Sin el usuario, que podría pasar por otro sitio.
    assert!(shows(&bench, "…") && !shows(&bench, "u"));

    // Una muy larga ocupa como mucho dos líneas.
    bench.mouse_move(at(20, 10), None, CTRL);
    let long = format!("https://ejemplo.es/{}", "a".repeat(2000));
    bench.update(|view, _| view.frame.rows[2].links[0] = long);
    bench.mouse_move(at(2, 2), None, CTRL);
    assert_eq!(label(&mut bench), [[306., 42.]]);
    bench.mouse_move(at(20, 10), None, CTRL);
    assert_eq!(label(&mut bench), Vec::<[f32; 2]>::new());
}

/// Si se han pintado todas esas letras.
fn shows(bench: &Bench, text: &str) -> bool {
    let glyphs = bench.fonts.painted.lock().unwrap();
    let mut chars = text.chars();
    chars.all(|ch| glyphs.iter().any(|(_, id, _)| id.0 == u32::from(ch)))
}

/// Lo que manda en un servidor es el final. Lo que se corta es el principio, y de lo que va
/// detrás de él, el final.
#[gpui::test]
fn del_servidor_se_ve_siempre_el_final(cx: &mut TestAppContext) {
    let label = "a".repeat(60);
    let host = format!("www.banco.es.{label}.{label}.{label}.zqjx.fm");
    let path = "k".repeat(2000);
    let theme = Theme::for_scheme(ColorScheme::Dark);
    let (text, border) = (Hsla::from(theme.text.primary), theme.border.separator);
    for cols in [20, 40, 60, 80, 120, 200] {
        for (target, cut) in [
            (format!("https://{host}/"), cols < 200),
            (format!("https://{host}/{path}"), true),
            (format!("https://usuario@{host}:8080?{path}"), true),
            (format!("mailto:{label}{label}{label}@zqjx.fm?{path}"), true),
        ] {
            let mut frame = screen(cols, 20, &[cells("ver")]);
            link(&mut frame.rows[0], 0..3, &target);
            let mut bench = Bench::on_windows(cx, frame);
            bench.fonts.inks.lock().unwrap().clear();
            bench.mouse_move(at(1, 0), None, CTRL);
            let start = &target[..20];
            assert!(shows(&bench, "zqjx.fm"), "{start} en {cols}");
            assert_eq!(shows(&bench, "…"), cut || target.contains("//usuario@"));
            assert_eq!(
                shows(&bench, "k"),
                target.contains('k'),
                "{start} en {cols}"
            );

            // Todo dentro de la ventana, y con los colores del tema.
            let room = f32::from(cols) * 8. + 16.;
            let quads = bench.cx.update(|window, _| window.painted_quads());
            let is_label =
                |quad: &&gpui::Quad| quad.background == Hsla::from(theme.surface.panel).into();
            let quad = quads.iter().find(is_label).unwrap();
            assert!(quad.bounds.size.width.0 <= room, "{start} en {cols}");
            // El borde es otro recuadro igual.
            let edge = |edge: &gpui::Quad| {
                edge.bounds == quad.bounds && edge.border_color == Hsla::from(border)
            };
            assert!(quads.iter().any(edge), "{start} en {cols}");
            let inks = bench.fonts.inks.lock().unwrap();
            let written = inks.iter().filter(|ink| **ink == text).count();
            assert!(written >= 8, "{written} letras de {start} en {cols}");
        }
    }
}

// El puntero, lo que cuesta y el foco.

#[gpui::test]
fn la_forma_del_puntero(cx: &mut TestAppContext) {
    let mut bench = Bench::on_windows(cx, lines(10, 15));
    bench.mouse_move(at(2, 2), None, NONE);
    assert_eq!(style(&mut bench), CursorStyle::IBeam);
    // Al pedir el programa el ratón cambia, aunque no cambie nada más.
    let asked = with(lines(10, 15), tracking(MouseTracking::Normal));
    let renders = bench.renders_in(|bench| bench.show(asked.clone()));
    assert_eq!((renders, style(&mut bench)), (1, CursorStyle::Arrow));
    // Con la salida retenida se sigue viendo lo de antes, y no se repinta hasta que llegue.
    let mut held = lines(10, 15);
    (held.sync_held, held.modes.sync_output) = (true, true);
    assert_eq!(bench.renders_in(|bench| bench.show(held)), 0);
    let renders = bench.renders_in(|bench| bench.show(asked.clone()));
    assert_eq!((renders, style(&mut bench)), (0, CursorStyle::Arrow));
    // Con Mayús no: se escribe con ella.
    let renders = bench.renders_in(|bench| bench.cx.simulate_modifiers_change(SHIFT));
    assert_eq!((renders, style(&mut bench)), (0, CursorStyle::Arrow));
    bench.show(with(lines(8, 15), tracking(MouseTracking::Normal)));
    assert_eq!(style(&mut bench), CursorStyle::IBeam);

    // Sin el puntero encima, no hay nada que repintar. Tampoco si se ha soltado fuera.
    let outside = near(90., 90.);
    for from in [None, LEFT] {
        bench.show(lines(10, 15));
        if from.is_some() {
            bench.mouse_down(at(2, 2), gpui::MouseButton::Left, NONE, 1);
            bench.mouse_up(outside, gpui::MouseButton::Left, NONE);
            bench.update(|view, cx| view.deselect(cx));
        } else {
            bench.mouse_move(outside, None, NONE);
        }
        let renders = bench.renders_in(|bench| bench.show(asked.clone()));
        assert_eq!(renders, 0, "{from:?}");
    }
}

#[gpui::test]
fn mover_el_raton_no_repinta_y_arrastrar_una_vez_por_fotograma(cx: &mut TestAppContext) {
    let mut bench = Bench::on_windows(cx, with(linked(), tracking(MouseTracking::Any)));
    bench.mouse_move(at(0, 5), None, NONE);
    let renders = bench.renders_in(|bench| {
        for col in 0..20 {
            for row in 0..6 {
                bench.mouse_move(at(col, row), None, NONE);
            }
        }
    });
    assert_eq!(renders, 0);
    bench.show(linked());
    let renders = bench.renders_in(|bench| {
        for col in 0..20 {
            bench.mouse_move(at(col, 0), None, NONE);
        }
        bench.wheel(at(0, 0), ScrollDelta::Lines(point(0., 3.)), NONE);
        // Un clic que no selecciona nada, tampoco.
        bench.drag(at(5, 2), at(5, 2), NONE);
    });
    assert_eq!(renders, 0);

    // Varios movimientos antes del fotograma siguiente.
    bench.mouse_down(near(0., 2.5), gpui::MouseButton::Left, NONE, 1);
    let renders = bench.renders_in(|bench| {
        bench.update(|view, cx| {
            for col in 1..20_u8 {
                let event = MouseMoveEvent {
                    position: near(f32::from(col), 2.5),
                    pressed_button: LEFT,
                    modifiers: NONE,
                };
                view.mouse_move(&event, true, cx);
            }
        });
    });
    assert_eq!(renders, 1);
    assert_eq!(selected(&mut bench), Some(((12, 0), (12, 18))));
    // Por dentro de la misma celda, ninguno.
    let renders = bench.renders_in(|bench| {
        bench.mouse_move(near(19.1, 2.4), LEFT, NONE);
        bench.mouse_move(near(18.9, 2.6), LEFT, NONE);
    });
    assert_eq!(renders, 0);
}

#[gpui::test]
fn el_programa_sabe_si_tiene_el_foco(cx: &mut TestAppContext) {
    let mut bench = Bench::on_windows(cx, lines(0, 5));
    let focus = |bench: &mut Bench| -> Vec<bool> {
        let sent = bench.sent().into_iter().map(|command| match command {
            Command::Input {
                event: InputEvent::Focus(focused),
                ..
            } => focused,
            other => panic!("no es del foco: {other:?}"),
        });
        sent.collect()
    };
    let other = bench.cx.update(|_, cx| cx.focus_handle());
    let blur = |bench: &mut Bench| {
        bench.cx.update(|window, cx| other.focus(window, cx));
        bench.cx.run_until_parked();
    };
    // Si no lo pide, nada.
    blur(&mut bench);
    bench.focus();
    bench.cx.deactivate_window();
    bench.focus();
    assert!(focus(&mut bench).is_empty());

    // Al pedirlo, cómo está. Después, solo lo que cambia.
    let asked = Modes {
        focus_events: true,
        ..Modes::default()
    };
    bench.show(with(lines(0, 5), asked));
    bench.show(with(lines(1, 6), asked));
    assert_eq!(focus(&mut bench), [true]);
    blur(&mut bench);
    bench.focus();
    blur(&mut bench);
    assert_eq!(focus(&mut bench), [false, true, false]);
    // Sin el foco, da igual qué ventana esté delante.
    bench.cx.deactivate_window();
    assert!(focus(&mut bench).is_empty());
    bench.focus();
    assert_eq!(focus(&mut bench), [true]);
    bench.cx.deactivate_window();
    assert_eq!(focus(&mut bench), [false]);
    blur(&mut bench);
    assert!(focus(&mut bench).is_empty());

    // Si deja de pedirlo y vuelve, se le dice otra vez. Acabado, no.
    bench.focus();
    bench.sent();
    bench.show(lines(0, 5));
    bench.show(with(lines(0, 5), asked));
    assert_eq!(focus(&mut bench), [true]);
    bench.update(|view, cx| view.stop_program(cx));
    blur(&mut bench);
    bench.focus();
    assert!(focus(&mut bench).is_empty());
}

/// Al cambiar de pestaña la vista ya no se pinta, y el programa se entera igual.
#[gpui::test]
fn escondida_tambien_dice_que_pierde_el_foco(cx: &mut TestAppContext) {
    let asked = Modes {
        focus_events: true,
        ..Modes::default()
    };
    let mut bench = Bench::on_windows(cx, with(lines(0, 5), asked));
    bench.sent();
    let renders = bench.renders_in(|bench| {
        let empty = |window: &mut gpui::Window, cx: &mut gpui::App| {
            window.replace_root(cx, |_, _| gpui::Empty);
        };
        bench.cx.update(empty);
        bench.cx.run_until_parked();
    });
    assert_eq!(renders, 0);
    let sent = bench.sent();
    let [Command::Input { event, .. }] = &sent[..] else {
        panic!("{sent:?}");
    };
    assert_eq!(*event, InputEvent::Focus(false));
}

/// Pulsar con el ratón da el foco, sea de quien sea el clic.
#[gpui::test]
fn un_clic_da_el_foco(cx: &mut TestAppContext) {
    for mode in [MouseTracking::Off, MouseTracking::Normal] {
        let mut bench = Bench::on_windows(cx, with(lines(0, 5), tracking(mode)));
        let other = bench.cx.update(|_, cx| cx.focus_handle());
        bench.cx.update(|window, cx| other.focus(window, cx));
        bench.cx.run_until_parked();
        assert!(!bench.view.read_with(&bench.cx, |view, _| view.focused));
        bench.drag(at(2, 2), at(2, 2), NONE);
        assert!(bench.view.read_with(&bench.cx, |view, _| view.focused));
    }
}
