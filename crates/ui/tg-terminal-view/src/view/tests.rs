use std::time::Duration;

use gpui::{Entity, Hsla, TestAppContext, px, size};
use gpui_component::input::CursorBlink;
use tg_settings::{AppearanceSettings, FontFamily, FontSize, Motion, ScrollbackLines};
use tg_vt::{Cell, Color, ColorScheme, CursorShape, FrameRow, Modes};

use super::*;
use crate::testing::{Bench, Fonts, INSTALLED, appearance, cells, partial, screen, settings};

const PHASE: Duration = motion::BLINK_INTERVAL;
const LONG: Duration = Duration::from_secs(600);

/// Lo que manda el núcleo.
fn update(frame: Option<Frame>) -> TermUpdate {
    TermUpdate {
        frame,
        ..TermUpdate::default()
    }
}

/// Una pantalla de 20 por 4 con dos filas escritas y el cursor, que no parpadea,
/// detrás de la segunda.
fn hello() -> Frame {
    let mut frame = screen(20, 4, &[cells("hola"), cells("mundo")]);
    frame.cursor.visible = true;
    (frame.cursor.x, frame.cursor.y) = (5, 1);
    frame
}

fn blinking() -> Frame {
    let mut frame = hello();
    frame.cursor.blinking = true;
    frame
}

/// Los caracteres que se pintan, sin el del cursor.
fn text(bench: &mut Bench) -> String {
    let (content, _) = bench.orders();
    let chars = content.iter().filter_map(|order| match order {
        Order::Glyph { glyph, .. } => char::from_u32(glyph.0),
        _ => None,
    });
    chars.collect()
}

/// Si se ve el cursor.
fn shows_cursor(bench: &mut Bench) -> bool {
    !bench.orders().1.is_empty()
}

fn cell(width: u16, height: u16) -> CellPixels {
    CellPixels::new(width, height).unwrap()
}

/// Los rectángulos del cursor que hay en la ventana: uno si es de bloque y cuatro si es
/// hueco. `Bench::orders` dice lo que la vista pintaría ahora, y esto, lo que pintó.
fn painted_cursor(bench: &mut Bench) -> usize {
    let color = Hsla::from(Theme::for_scheme(ColorScheme::Dark).terminal.cursor).into();
    let quads = bench.cx.update(|window, _| window.painted_quads());
    quads.iter().filter(|quad| quad.background == color).count()
}

#[gpui::test]
fn en_reposo_no_se_repinta(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, hello());
    assert!(!bench.has_clocks());
    assert_eq!(bench.renders_in(|bench| bench.wait(LONG)), 0);
    assert_eq!(text(&mut bench), "holamundo");
}

#[gpui::test]
fn lo_que_no_cambia_nada_de_lo_que_se_ve_no_se_repinta(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, hello());
    let mut title = partial(&hello(), &[]);
    title.title = "vim".to_owned();
    title.modes = Modes {
        bracketed_paste: true,
        ..Modes::default()
    };
    title.top_line = 40;
    title.lines.last = 43;
    let mut wrapped = hello();
    wrapped.rows[0].wrapped = true;

    for (what, frame) in [
        ("la misma pantalla", hello()),
        ("la misma fila", partial(&hello(), &[(1, cells("mundo"))])),
        ("ninguna fila", partial(&hello(), &[])),
        ("lo que no se ve", title.clone()),
        ("si la línea sigue", wrapped),
    ] {
        let renders = bench.renders_in(|bench| bench.show(frame));
        assert_eq!(renders, 0, "{what}");
    }
    let renders = bench.renders_in(|bench| {
        bench
            .update(|view, cx| view.apply(update(None), cx))
            .unwrap();
    });
    assert_eq!(renders, 0);

    // Pero se guarda.
    bench.show(title);
    bench.update(|view, _| {
        assert_eq!(view.frame().title, "vim");
        assert_eq!(view.frame().top_line, 40);
        assert!(view.frame().modes.bracketed_paste);
        assert_eq!(view.terminal(), TerminalId::new(7));
    });

    // De un cursor escondido, nada de lo demás se ve.
    let mut hidden = hello();
    hidden.cursor.visible = false;
    bench.show(hidden.clone());
    hidden.cursor.blinking = true;
    hidden.cursor.x = 9;
    hidden.cursor.shape = CursorShape::Bar;
    assert_eq!(bench.renders_in(|bench| bench.show(hidden)), 0);
}

#[gpui::test]
fn cada_cambio_se_pinta_y_una_sola_vez(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, hello());
    let renders = bench.renders_in(|bench| {
        bench.show(partial(&hello(), &[(0, cells("adiós"))]));
    });
    assert_eq!(renders, 1);
    assert_eq!(text(&mut bench), "adiósmundo");

    // Varios antes del fotograma siguiente.
    let renders = bench.renders_in(|bench| {
        bench.update(|view, cx| {
            for (y, line) in [(0, "a"), (1, "b"), (2, "c"), (0, "d")] {
                let frame = partial(&hello(), &[(y, cells(line))]);
                view.apply(update(Some(frame)), cx).unwrap();
            }
        });
    });
    assert_eq!(renders, 1);
    assert_eq!(text(&mut bench), "dbc");

    // Las mismas celdas, y otro acento en la que lleva uno.
    let accented = |accent: &str| {
        let mut frame = partial(&hello(), &[(0, cells("e"))]);
        frame.rows[0].cells[0].grapheme = 1;
        frame.rows[0].graphemes = vec![format!("e{accent}")];
        frame
    };
    bench.show(accented("\u{301}"));
    assert_eq!(text(&mut bench), "e\u{301}bc");
    let renders = bench.renders_in(|bench| bench.show(accented("\u{300}")));
    assert_eq!(renders, 1);
    assert_eq!(text(&mut bench), "e\u{300}bc");

    let mut cursor = partial(&hello(), &[]);
    type Change = fn(&mut Cursor);
    let changes: [(&str, Change); 4] = [
        ("la columna", |cursor| cursor.x = 0),
        ("la fila", |cursor| cursor.y = 3),
        ("la forma", |cursor| cursor.shape = CursorShape::Bar),
        ("si se ve", |cursor| cursor.visible = false),
    ];
    for (what, change) in changes {
        change(&mut cursor.cursor);
        let before = bench.orders().1;
        let renders = bench.renders_in(|bench| bench.show(cursor.clone()));
        assert_eq!(renders, 1, "{what}");
        assert_ne!(bench.orders().1, before, "{what}");
    }
}

/// Las filas que no han cambiado se quedan como se prepararon la otra vez.
#[gpui::test]
fn un_parcial_solo_rehace_sus_filas(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, hello());
    // Se borra lo preparado de las filas 0 y 1: la que se rehaga vuelve a salir.
    let forget = |bench: &mut Bench| {
        bench.update(|view, _| {
            let screen = view.screen.as_mut().unwrap();
            screen.rows[0] = Row::default();
            screen.rows[1] = Row::default();
        });
        assert_eq!(text(bench), "");
    };
    forget(&mut bench);
    bench.show(partial(&hello(), &[(1, cells("otro"))]));
    assert_eq!(text(&mut bench), "otro");

    // De una pantalla entera, tampoco las que son iguales.
    forget(&mut bench);
    bench.show(hello());
    assert_eq!(text(&mut bench), "mundo");

    // Ni al mover el cursor.
    forget(&mut bench);
    let mut moved = partial(&hello(), &[]);
    moved.cursor.x = 0;
    bench.show(moved);
    assert_eq!(text(&mut bench), "");
}

#[gpui::test]
fn con_menos_filas_las_que_sobran_se_van(cx: &mut TestAppContext) {
    let lines = ["una", "dos", "tres"].map(cells);
    let mut bench = Bench::new(cx, screen(20, 4, &lines));
    assert_eq!(text(&mut bench), "unadostres");
    // Las que quedan son iguales, y el cursor tampoco se ha movido.
    let shorter = screen(20, 2, &lines[..2]);
    assert_eq!(bench.renders_in(|bench| bench.show(shorter)), 1);
    assert_eq!(text(&mut bench), "unados");
}

#[gpui::test]
fn lo_retenido_no_se_pinta_hasta_que_se_suelta(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, hello());
    let before = bench.orders();
    let mut held = partial(&hello(), &[(0, cells("a medias"))]);
    (held.sync_held, held.modes.sync_output) = (true, true);
    held.cursor.x = 0;
    assert_eq!(bench.renders_in(|bench| bench.show(held.clone())), 0);

    // Aunque la ventana se repinte por otra cosa.
    bench.update(|_, cx| cx.notify());
    assert_eq!(bench.orders(), before);

    // Al soltarlo sale todo, aunque ese fotograma no traiga filas.
    let mut free = partial(&hello(), &[]);
    free.cursor.x = 0;
    assert_eq!(bench.renders_in(|bench| bench.show(free)), 1);
    assert_eq!(text(&mut bench), "amediasmundo");
    assert_ne!(bench.orders().1, before.1);

    // Si cambia la letra o el tema no se puede pintar lo de antes: sale lo que haya.
    held.rows = vec![FrameRow::blank(0, 20)];
    bench.show(held);
    assert_eq!(text(&mut bench), "amediasmundo");
    let mut bigger = settings();
    bigger.font.size = FontSize::new(20.).unwrap();
    bench.update(|view, cx| view.set_settings(&bigger, cx));
    assert_eq!(text(&mut bench), "mundo");
}

/// Lo primero que se ve de un terminal puede estar retenido, o no venir entero.
#[gpui::test]
fn la_primera_vez_se_pinta_lo_que_haya(cx: &mut TestAppContext) {
    let mut held = hello();
    (held.sync_held, held.modes.sync_output) = (true, true);
    let mut bench = Bench::new(cx, held);
    assert_eq!(text(&mut bench), "holamundo");

    let mut bench = Bench::new(cx, partial(&hello(), &[(2, cells("suelta"))]));
    assert_eq!(text(&mut bench), "suelta");
    bench.update(|view, _| {
        assert!(view.frame().full);
        assert_eq!(view.frame().validate(), Ok(()));
    });
    bench.show(partial(&hello(), &[(0, cells("una"))]));
    assert_eq!(text(&mut bench), "unasuelta");
}

#[gpui::test]
fn lo_que_no_se_puede_aplicar_no_rompe_nada(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, hello());
    let before = bench.orders();
    let other_size = partial(&screen(30, 4, &[]), &[(0, cells("no"))]);
    let mut outside = partial(&hello(), &[(0, cells("no"))]);
    outside.rows[0].y = 4;
    for frame in [other_size, outside] {
        let renders = bench.renders_in(|bench| {
            let result = bench.update(|view, cx| view.apply(update(Some(frame)), cx));
            assert!(result.is_err());
        });
        assert_eq!(renders, 0);
        assert_eq!(bench.orders(), before);
        bench.update(|view, _| assert_eq!(*view.frame(), hello()));
    }
    // Una entera lo arregla.
    bench.show(screen(30, 4, &[cells("sí")]));
    assert_eq!(text(&mut bench), "sí");
}

/// Mirando el historial, la pantalla es otra, y el cursor puede no estar en ella.
#[gpui::test]
fn el_historial_se_pinta_como_lo_demas(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, blinking());
    let mut above = screen(20, 4, &[cells("de"), cells("antes")]);
    (above.top_line, above.lines.last) = (10, 43);
    above.validate().unwrap();
    assert_eq!(bench.renders_in(|bench| bench.show(above)), 1);
    assert_eq!(text(&mut bench), "deantes");
    assert!(!shows_cursor(&mut bench));
    assert!(!bench.has_clocks());
    bench.update(|view, _| assert_eq!(view.frame().lines_below(), 30));

    bench.show(blinking());
    assert_eq!(text(&mut bench), "holamundo");
    assert!(shows_cursor(&mut bench));
}

#[gpui::test]
fn el_cursor_parpadea_y_se_para_a_la_vista(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, blinking());
    assert!(shows_cursor(&mut bench));
    let early = Duration::from_millis(1);
    for phase in 1..=10 {
        // Justo antes no ha pasado nada.
        assert_eq!(bench.renders_in(|bench| bench.wait(PHASE - early)), 0);
        assert_eq!(bench.renders_in(|bench| bench.wait(early)), 1, "{phase}");
        assert_eq!(shows_cursor(&mut bench), phase % 2 == 0, "{phase}");
    }
    // Ya son cinco segundos: a la vista y sin ningún reloj.
    assert_eq!(PHASE * 10, motion::BLINK_IDLE_TIMEOUT);
    assert!(!bench.has_clocks());
    assert_eq!(bench.renders_in(|bench| bench.wait(LONG)), 0);
    assert!(shows_cursor(&mut bench));

    // Al moverse vuelve a empezar.
    let mut moved = blinking();
    moved.cursor.x = 0;
    bench.show(moved.clone());
    assert!(shows_cursor(&mut bench));
    bench.wait(PHASE);
    assert!(!shows_cursor(&mut bench));
    // También a mitad, y siempre a la vista.
    moved.cursor.x = 1;
    assert_eq!(bench.renders_in(|bench| bench.show(moved.clone())), 1);
    assert!(shows_cursor(&mut bench));
    for phase in 1..=10 {
        bench.wait(PHASE);
        assert_eq!(shows_cursor(&mut bench), phase % 2 == 0, "{phase}");
    }
    assert!(!bench.has_clocks());
}

/// Se para a la vista aunque el tope no caiga al final de una fase, o caiga en una en la que
/// no se ve.
#[gpui::test]
fn el_cursor_se_para_a_la_vista_con_cualquier_tope(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, blinking());
    for halves in 1..=8 {
        let timeout = PHASE * halves / 2;
        bench.cx.update(|_, cx| {
            let blink = CursorBlink::blinking(PHASE).with_idle_timeout(timeout);
            gpui_component::Theme::global_mut(cx).cursor_blink = blink;
            cx.refresh_windows();
        });
        bench.cx.run_until_parked();
        assert!(bench.has_clocks());
        bench.wait(timeout - Duration::from_millis(1));
        assert_eq!(shows_cursor(&mut bench), (halves - 1) / 2 % 2 == 0);
        bench.wait(Duration::from_millis(1));
        assert!(shows_cursor(&mut bench), "{timeout:?}");
        assert!(!bench.has_clocks(), "{timeout:?}");
        assert_eq!(bench.renders_in(|bench| bench.wait(LONG)), 0);
    }
}

/// Lo que escribe el programa sin mover el cursor no cambia el ritmo.
#[gpui::test]
fn el_texto_no_cambia_el_parpadeo(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, blinking());
    bench.wait(PHASE);
    bench.wait(PHASE / 2);
    bench.show(partial(&blinking(), &[(3, cells("más"))]));
    assert!(!shows_cursor(&mut bench));
    bench.wait(PHASE / 2);
    assert!(shows_cursor(&mut bench));
}

#[gpui::test]
fn cuando_no_parpadea(cx: &mut TestAppContext) {
    let steady = |bench: &mut Bench, what: &str| {
        assert!(!bench.has_clocks(), "{what}");
        assert_eq!(bench.renders_in(|bench| bench.wait(LONG)), 0, "{what}");
    };
    let set = |bench: &mut Bench, change: fn(&mut AppearanceSettings)| {
        let mut appearance = appearance();
        change(&mut appearance);
        bench
            .cx
            .update(|_, cx| tg_ui::set_appearance(appearance, cx));
        bench.cx.run_until_parked();
    };

    // Lo pide el programa.
    let mut bench = Bench::new(cx, blinking());
    bench.wait(PHASE);
    assert!(!shows_cursor(&mut bench));
    assert_eq!(bench.renders_in(|bench| bench.show(hello())), 1);
    assert!(shows_cursor(&mut bench));
    steady(&mut bench, "fijo");
    bench.show(blinking());
    assert!(bench.has_clocks());

    // Lo pide el usuario, con su ajuste o con el del movimiento.
    set(&mut bench, |appearance| appearance.cursor_blink = false);
    assert!(shows_cursor(&mut bench));
    steady(&mut bench, "apagado");
    set(&mut bench, |_| {});
    assert!(bench.has_clocks());
    set(&mut bench, |appearance| appearance.motion = Motion::Reduced);
    steady(&mut bench, "movimiento reducido");
    set(&mut bench, |_| {});
    assert!(bench.has_clocks());

    // No se ve.
    let mut hidden = blinking();
    hidden.cursor.visible = false;
    bench.show(hidden);
    steady(&mut bench, "escondido");
}

#[gpui::test]
fn sin_el_foco_se_queda_hueco_y_quieto(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, blinking());
    bench.wait(PHASE);
    assert!(!shows_cursor(&mut bench));

    // La ventana deja de estar delante. Hueco son cuatro lados.
    let renders = bench.renders_in(|bench| {
        bench.cx.deactivate_window();
        bench.cx.run_until_parked();
    });
    assert_eq!(painted_cursor(&mut bench), 4);
    assert_eq!(renders, 1);
    assert_eq!(bench.orders().1.len(), 4);
    assert!(!bench.has_clocks());
    assert_eq!(bench.renders_in(|bench| bench.wait(LONG)), 0);
    bench.focus();
    assert_eq!(painted_cursor(&mut bench), 1);
    assert_eq!(bench.orders().1.len(), 1);
    assert!(bench.update(|view, _| view.blink.is_ticking()));

    // El foco se va a otro sitio de la misma ventana.
    let blur = |bench: &mut Bench| {
        bench.cx.update(|window, cx| window.blur(cx));
        bench.cx.run_until_parked();
    };
    blur(&mut bench);
    assert_eq!(painted_cursor(&mut bench), 4);
    assert_eq!(bench.orders().1.len(), 4);
    assert!(!bench.has_clocks());

    // Sin cursor a la vista no hay nada que poner hueco.
    let mut hidden = hello();
    hidden.cursor.visible = false;
    bench.focus();
    bench.show(hidden);
    assert!(!shows_cursor(&mut bench));
    bench.cx.deactivate_window();
    bench.cx.run_until_parked();
    assert!(!shows_cursor(&mut bench));
}

#[gpui::test]
fn al_cerrar_la_vista_no_queda_ningun_reloj(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, blinking());
    bench.cx.simulate_resize(Bench::room_for(30, 4));
    bench.cx.run_until_parked();
    bench.update(|view, _| {
        assert!(view.resize_pause.is_some());
        assert!(view.blink.is_ticking());
    });
    let weak = bench.view.downgrade();
    let Bench { view, mut cx, .. } = bench;
    drop(view);
    cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
    weak.assert_released();
    // GPUI todavía cuenta los dos que había, pero al llegar su hora nadie pone otro.
    let mut timers = 0;
    while cx.dispatcher.advance_clock_to_next_timer() && timers < 9 {
        cx.run_until_parked();
        timers += 1;
    }
    assert_eq!(timers, 2);
}

/// Al abrirse dice cuánto mide, aunque ya mida lo que el terminal: el tamaño de la celda
/// no lo sabe nadie más.
#[gpui::test]
fn el_primer_tamano_se_manda_siempre(cx: &mut TestAppContext) {
    let mut bench = Bench::open(cx, hello());
    // A 200 %: la celda es de 17 por 34, y caben 160 por 68 píxeles de GPUI.
    assert_eq!(bench.sizes(), [(18, 4, cell(17, 34))]);
    bench.wait(Duration::from_secs(1));
    assert!(!bench.has_clocks());

    // Al llegar la pantalla de ese tamaño no se vuelve a mandar.
    bench.show(screen(18, 4, &[]));
    bench.wait(Duration::from_secs(1));
    assert_eq!(bench.sizes(), []);

    // Cambia la escala: caben otras, y miden otra cosa.
    bench.cx.simulate_scale_factor_change(1.);
    bench.wait(Duration::from_secs(1));
    assert_eq!(bench.sizes(), [(20, 4, cell(8, 17))]);
}

#[gpui::test]
fn solo_se_manda_el_tamano_si_cambia(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, hello());
    let mut resize = |width: f32, height: f32| {
        bench.cx.simulate_resize(size(px(width), px(height)));
        bench.wait(Duration::from_secs(1));
        bench.sizes()
    };
    let cell = cell(8, 17);
    // Los márgenes son 8 a los lados y 4 arriba y abajo.
    assert_eq!(resize(176., 76.), []);
    // Caben las mismas y sobra sitio.
    assert_eq!(resize(183., 92.), []);
    assert_eq!(resize(184., 92.), [(21, 4, cell)]);
    assert_eq!(resize(184., 93.), [(21, 5, cell)]);
    assert_eq!(resize(24., 25.), [(1, 1, cell)]);
    // Menos que una celda no es un tamaño: el terminal se queda con el que tenía.
    assert_eq!(resize(23., 25.), []);
    assert_eq!(resize(24., 24.), []);
    assert_eq!(resize(0., 0.), []);
    assert_eq!(resize(24., 25.), []);
    assert_eq!(resize(176., 76.), [(20, 4, cell)]);

    // Repintarse no es cambiar de tamaño.
    bench.show(screen(20, 4, &[cells("x")]));
    bench.cx.deactivate_window();
    bench.wait(Duration::from_secs(1));
    assert_eq!(bench.sizes(), []);
}

/// Arrastrando el borde de la ventana cambia en cada fotograma.
#[gpui::test]
fn un_cambio_seguido_no_manda_uno_por_fotograma(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, hello());
    let cell = cell(8, 17);
    let last = 20 + 60;
    for cols in 21..=last {
        bench.cx.simulate_resize(Bench::room_for(cols, 4));
        bench.wait(Duration::from_millis(16));
    }
    bench.wait(motion::DURATION_FAST);
    let sent = bench.sizes();
    // El primero en el acto, y el último siempre.
    assert_eq!(sent.first(), Some(&(21, 4, cell)));
    assert_eq!(sent.last(), Some(&(last, 4, cell)));
    // Son 960 ms: uno cada 120, más el primero y el último.
    assert!((8..=10).contains(&sent.len()), "{sent:?}");
    assert!(
        sent.windows(2).all(|pair| pair[0].0 < pair[1].0),
        "{sent:?}"
    );
    bench.wait(Duration::from_secs(1));
    assert_eq!(bench.sizes(), []);
    assert!(!bench.has_clocks());

    // Si vuelve al que tenía antes de que acabe la pausa, no hay nada que mandar.
    for cols in [30, 40, 30] {
        bench.cx.simulate_resize(Bench::room_for(cols, 4));
        bench.cx.run_until_parked();
    }
    bench.wait(Duration::from_secs(1));
    assert_eq!(bench.sizes(), [(30, 4, cell)]);
}

/// Lo que llega después de cambiar de tamaño puede ser aún de antes.
#[gpui::test]
fn un_fotograma_de_otro_tamano_se_pinta_igual(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, hello());
    bench.cx.simulate_resize(Bench::room_for(5, 1));
    bench.wait(Duration::from_secs(1));
    assert_eq!(bench.sizes().len(), 1);
    bench.show(partial(&hello(), &[(3, cells("tarde"))]));
    assert_eq!(text(&mut bench), "holamundotarde");
    // Lo nuevo, más pequeño, y otra vez más grande.
    bench.show(screen(5, 1, &[cells("nuevo")]));
    assert_eq!(text(&mut bench), "nuevo");
    bench.show(hello());
    assert_eq!(text(&mut bench), "holamundo");
    assert_eq!(bench.sizes(), []);
}

/// Al encoger la vista, la pantalla que hay es más grande que ella hasta que llega la nueva.
/// No se pinta encima de lo que tiene al lado.
#[gpui::test]
fn nada_se_sale_de_la_vista(cx: &mut TestAppContext) {
    struct Beside(Entity<TerminalView>);
    impl Render for Beside {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let room = Bench::room_for(10, 2);
            div()
                .size_full()
                .child(div().w(room.width).h(room.height).child(self.0.clone()))
        }
    }
    let blue = Cell {
        bg: Color::Indexed(4),
        ..Cell::BLANK
    };
    let mut bench = Bench::new(cx, screen(40, 4, &vec![vec![blue; 40]; 4]));
    let terminal = bench.view.clone();
    bench.cx.update(|window, cx| {
        window.replace_root(cx, |_, _| Beside(terminal));
    });
    bench.cx.run_until_parked();

    let color = Hsla::from(Theme::for_scheme(ColorScheme::Dark).terminal.ansi[4]);
    let quads = bench.cx.update(|window, _| window.painted_quads());
    let rows: Vec<_> = quads
        .iter()
        .filter(|quad| quad.background == color.into())
        .collect();
    assert!(rows.len() >= 2, "{}", rows.len());
    let room = Bench::room_for(10, 2);
    for quad in rows {
        assert_eq!(quad.bounds.size.width.0, 320.);
        let end = quad.content_mask.bounds.bottom_right();
        assert!(end.x.0 <= f32::from(room.width), "{end:?}");
        assert!(end.y.0 <= f32::from(room.height), "{end:?}");
    }
}

#[gpui::test]
fn los_ajustes(cx: &mut TestAppContext) {
    let mut dim = hello();
    dim.rows[0].cells[0] = Cell {
        fg: Color::Rgb(0x20, 0x20, 0x20),
        ..Cell::narrow('x')
    };
    let mut bench = Bench::new(cx, dim);
    let first = |bench: &mut Bench| match bench.orders().0[0] {
        Order::Glyph {
            color, font, size, ..
        } => (color, Fonts::face(font).0, size),
        ref other => panic!("{other:?}"),
    };
    let set = |bench: &mut Bench, settings: &Settings| {
        bench.renders_in(|bench| bench.update(|view, cx| view.set_settings(settings, cx)))
    };
    let mut wanted = settings();
    let (dark, font, _) = first(&mut bench);
    assert_eq!(font, 0);
    assert_eq!(set(&mut bench, &wanted), 0);
    // Lo que no es de la vista.
    wanted.terminal.scrollback_lines = ScrollbackLines::new(5).unwrap();
    assert_eq!(set(&mut bench, &wanted), 0);

    // El contraste mínimo aclara el texto.
    wanted.terminal.min_contrast = MinContrast::new(4.5).unwrap();
    assert_eq!(set(&mut bench, &wanted), 1);
    assert!(first(&mut bench).0.l > dark.l + 0.1);
    assert_eq!(bench.sizes(), []);

    // La letra cambia la rejilla.
    wanted.font.size = FontSize::new(28.).unwrap();
    assert_eq!(set(&mut bench, &wanted), 1);
    assert_eq!(first(&mut bench).2, px(28.));
    assert_eq!(bench.sizes(), [(9, 2, cell(17, 34))]);

    // Una que no está es la de monoespacio de la interfaz.
    bench.cx.update(|_, cx| {
        gpui_component::Theme::global_mut(cx).mono_font_family = INSTALLED[1].into();
    });
    wanted.font.family = FontFamily::new("No está").unwrap();
    assert_eq!(set(&mut bench, &wanted), 1);
    assert_eq!(first(&mut bench).1, 10);
}

#[gpui::test]
fn el_tema_cambia_todos_los_colores(cx: &mut TestAppContext) {
    let mut frame = hello();
    frame.rows[0].cells[0].fg = Color::Indexed(1);
    frame.rows[0].cells[0].bg = Color::Indexed(4);
    let mut bench = Bench::new(cx, frame);
    for (theme, scheme) in [
        (tg_settings::Theme::Light, ColorScheme::Light),
        (tg_settings::Theme::Dark, ColorScheme::Dark),
    ] {
        bench.cx.update(|_, cx| {
            let mut appearance = appearance();
            appearance.theme = theme;
            tg_ui::set_appearance(appearance, cx);
        });
        bench.cx.run_until_parked();
        let colors = Theme::for_scheme(scheme).terminal;
        let (content, cursor) = bench.orders();
        let used = |tone: tg_ui::Tone| {
            content.iter().any(|order| match order {
                Order::Quad { color, .. } | Order::Glyph { color, .. } => {
                    *color == Hsla::from(tone)
                }
                _ => false,
            })
        };
        assert!(used(colors.text) && used(colors.ansi[1]) && used(colors.ansi[4]));
        let block = Hsla::from(colors.cursor);
        assert!(matches!(cursor[0], Order::Quad { color, .. } if color == block));
        let back = bench
            .cx
            .update(|window, _| window.painted_quads()[0].background);
        assert_eq!(back, Hsla::from(colors.background).into());
    }
}

/// Otra vista que tiene dentro la del terminal, y la puede quitar.
struct Tabs {
    terminal: Entity<TerminalView>,
    shown: bool,
}

impl Render for Tabs {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .children(self.shown.then(|| self.terminal.clone()))
    }
}

/// En una pestaña que no se ve, el terminal sigue recibiendo lo que pasa.
#[gpui::test]
fn fuera_de_la_ventana_no_se_pinta_ni_parpadea(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, blinking());
    let terminal = bench.view.clone();
    let tabs = bench.cx.update(|window, cx| {
        let shown = true;
        window.replace_root(cx, |_, _| Tabs { terminal, shown })
    });
    bench.focus();
    assert!(bench.has_clocks() && shows_cursor(&mut bench));

    tabs.update(&mut bench.cx, |tabs, cx| {
        tabs.shown = false;
        cx.notify();
    });
    bench.cx.run_until_parked();
    assert!(!bench.has_clocks());
    let mut moved = partial(&blinking(), &[(0, cells("nuevo"))]);
    moved.cursor.x = 0;
    let renders = bench.renders_in(|bench| {
        bench.show(moved);
        bench.wait(LONG);
    });
    assert_eq!(renders, 0);
    assert!(!bench.has_clocks());

    tabs.update(&mut bench.cx, |tabs, cx| {
        tabs.shown = true;
        cx.notify();
    });
    bench.cx.run_until_parked();
    assert_eq!(text(&mut bench), "nuevomundo");
    bench.focus();
    assert!(bench.has_clocks());
}

/// La vista puede empezar en cualquier sitio y con cualquier escala: la rejilla, siempre en
/// un píxel entero, y en el suyo.
#[gpui::test]
fn la_rejilla_empieza_en_un_pixel_entero(cx: &mut TestAppContext) {
    struct Shifted(Entity<TerminalView>);
    impl Render for Shifted {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .pt(px(0.7))
                .pl(px(3.4))
                .child(self.0.clone())
        }
    }
    let mut frame = hello();
    frame.rows[0].cells[0].bg = Color::Indexed(4);
    let mut bench = Bench::new(cx, frame);
    let terminal = bench.view.clone();
    let blue = Hsla::from(Theme::for_scheme(ColorScheme::Dark).terminal.ansi[4]);
    bench.cx.update(|window, cx| {
        window.replace_root(cx, |_, _| Shifted(terminal));
    });
    bench.cx.run_until_parked();
    for (scale, corner) in [(1., (11., 5.)), (1.1, (13., 5.)), (1.7, (20., 8.))] {
        bench.cx.simulate_scale_factor_change(scale);
        bench.cx.run_until_parked();
        let quads = bench.cx.update(|window, _| window.painted_quads());
        let quad = quads.iter().find(|quad| quad.background == blue.into());
        let origin = quad.unwrap().bounds.origin;
        assert_eq!((origin.x.0, origin.y.0), corner, "{scale}");
    }
}
