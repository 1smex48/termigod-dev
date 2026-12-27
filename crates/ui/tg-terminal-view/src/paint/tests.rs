use gpui::{Background, ScaledPixels, TestAppContext, px};
use tg_settings::{FontFamily, FontSize};
use tg_vt::{Cell, CellAttrs, CellWidth, Color, Frame};

use super::*;
use crate::testing::{Bench, FALLBACK, Fonts, INSTALLED, cells, screen, settings};

/// Lo que se pinta de una pantalla con esas filas, sin el cursor.
fn paint(cx: &mut TestAppContext, lines: &[Vec<Cell>]) -> Vec<Order> {
    let mut bench = Bench::new(cx, screen(20, 3, lines));
    let (content, cursor) = bench.orders();
    assert_eq!(cursor, []);
    content
}

/// Los rectángulos, en píxeles: izquierda, arriba, ancho y alto.
fn quads(orders: &[Order]) -> Vec<[f32; 4]> {
    let quads = orders.iter().filter_map(|order| match order {
        Order::Quad { bounds, .. } => Some(rect(bounds)),
        _ => None,
    });
    quads.collect()
}

fn rect(bounds: &Bounds<Pixels>) -> [f32; 4] {
    let (origin, size) = (bounds.origin, bounds.size);
    [origin.x, origin.y, size.width, size.height].map(f32::from)
}

/// Las letras: cuál, de qué fuente y dónde se apoya.
fn glyphs(orders: &[Order]) -> Vec<(char, FontId, f32, f32)> {
    let glyphs = orders.iter().filter_map(|order| match order {
        Order::Glyph {
            origin,
            font,
            glyph,
            ..
        } => Some((
            char::from_u32(glyph.0).unwrap(),
            Fonts::face(*font),
            f32::from(origin.x),
            f32::from(origin.y),
        )),
        _ => None,
    });
    glyphs.collect()
}

fn colors(orders: &[Order]) -> Vec<Hsla> {
    let colors = orders.iter().map(|order| match order {
        Order::Quad { color, .. }
        | Order::Corner { color, .. }
        | Order::Wave { color, .. }
        | Order::Glyph { color, .. } => *color,
    });
    colors.collect()
}

fn styled(text: &str, style: Cell) -> Vec<Cell> {
    let mut cells = cells(text);
    for cell in &mut cells {
        let (ch, width) = (cell.ch, cell.width);
        *cell = Cell { ch, width, ..style };
    }
    cells
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

/// Un ancho, dos caracteres que la fuente uniría, una letra más ancha o más estrecha que su sitio, un acento
/// suelto y un emoji de varias piezas: lo que va detrás no se mueve ni un píxel.
#[gpui::test]
fn cada_letra_va_en_su_celda(cx: &mut TestAppContext) {
    let mut row = cells("a漢→→⏺·");
    row.push(Cell {
        grapheme: 1,
        ..Cell::narrow('e')
    });
    row.push(Cell {
        grapheme: 2,
        width: CellWidth::Wide,
        ..Cell::narrow('👩')
    });
    row.push(Cell {
        width: CellWidth::SpacerTail,
        ..Cell::BLANK
    });
    row.extend(cells("z"));
    let mut frame = screen(20, 3, &[]);
    frame.rows[1].graphemes = vec!["e\u{301}".to_owned(), "👩\u{200D}💻".to_owned()];
    frame.rows[1].cells[..row.len()].copy_from_slice(&row);
    frame.validate().unwrap();
    let mut bench = Bench::new(cx, frame);

    let (orders, _) = bench.orders();
    let glyphs = glyphs(&orders);
    // La celda mide 8 píxeles. Lo que es más estrecho que su sitio va en el centro: el
    // ideograma mide 14 de 16, y el punto, 4,2 de 8. Lo que es más ancho empieza en él.
    let expected = [
        ('a', FontId(0), 0.),
        ('漢', FALLBACK, 8. + 1.),
        ('→', FontId(0), 24.),
        ('→', FontId(0), 32.),
        ('⏺', FALLBACK, 40.),
        ('·', FALLBACK, 48. + 1.9),
        ('e', FontId(0), 56.),
        // Va con la suya, lo que diga la fuente: avanza 8,4 y vuelve 7.
        ('\u{301}', FontId(0), 56. + 1.4),
        ('👩', FALLBACK, 64.),
        ('z', FontId(0), 80.),
    ];
    assert_eq!(glyphs.len(), expected.len(), "{glyphs:?}");
    // Se apoyan en la misma línea: a 13 de la esquina de su fila, que es la segunda.
    let baseline = 17. + 13.;
    for ((ch, font, x, y), (expected, from, at)) in glyphs.into_iter().zip(expected) {
        assert_eq!((ch, font), (expected, from));
        assert!(close(x, at), "{ch}: {x} y no {at}");
        let y_expected = if ch == '\u{301}' {
            baseline - 2.
        } else {
            baseline
        };
        assert!(close(y, y_expected), "{ch}: {y}");
    }
    let emoji = orders
        .iter()
        .filter(|order| matches!(order, Order::Glyph { emoji: true, .. }));
    assert_eq!(emoji.count(), 1);
}

#[gpui::test]
fn cada_tramo_con_su_letra_y_su_color(cx: &mut TestAppContext) {
    let style = |attrs, color| Cell {
        attrs,
        fg: Color::Indexed(color),
        ..Cell::BLANK
    };
    let mut row = styled("a", style(CellAttrs::NONE, 1));
    row.extend(styled("b", style(CellAttrs::BOLD, 2)));
    row.extend(styled("c", style(CellAttrs::ITALIC, 3)));
    row.extend(styled("d", style(CellAttrs::BOLD | CellAttrs::ITALIC, 3)));
    let orders = paint(cx, &[row]);
    let fonts: Vec<_> = glyphs(&orders).iter().map(|glyph| glyph.1).collect();
    assert_eq!(fonts, [FontId(0), FontId(1), FontId(2), FontId(3)]);
    let ansi = Theme::for_scheme(tg_vt::ColorScheme::Dark).terminal.ansi;
    // La negrita no aclara el color.
    let expected = [1, 2, 3, 3].map(|index| painted(ansi[index].into()));
    assert_eq!(colors(&orders), expected);
    let sizes = orders.iter().map(|order| match order {
        Order::Glyph { size, .. } => *size,
        _ => panic!("{order:?}"),
    });
    assert!(sizes.into_iter().all(|size| size == px(14.)));
}

#[gpui::test]
fn los_fondos_y_las_formas_llenan_su_sitio(cx: &mut TestAppContext) {
    let blue = Cell {
        bg: Color::Indexed(4),
        ..Cell::BLANK
    };
    let mut row = cells("x");
    row.extend(styled("ab", blue));
    let mut row2 = cells("  ────█▌▌");
    row2.extend(cells("▒▒"));
    let orders = paint(cx, &[row, row2]);
    assert_eq!(
        quads(&orders),
        [
            [8., 0., 16., 17.],
            // Lo que se repite de lado a lado es una pieza.
            [16., 17. + 8., 32., 1.],
            [48., 17., 8., 17.],
            [56., 17., 4., 17.],
            [64., 17., 4., 17.],
            [72., 17., 16., 17.],
        ]
    );
    let shade = orders.last().unwrap();
    assert!(matches!(shade, Order::Quad { color, .. } if color.a == 0.5));
}

#[gpui::test]
fn las_esquinas_redondeadas_van_del_trazo_al_borde(cx: &mut TestAppContext) {
    let orders = paint(cx, &[cells(" ╭╮"), cells(" ╰╯")]);
    let corners: Vec<_> = orders
        .iter()
        .map(|order| match order {
            Order::Corner {
                cell,
                bounds,
                corner,
                stroke,
                ..
            } => {
                assert_eq!(*stroke, px(1.));
                (rect(cell), rect(bounds), (corner.right, corner.down))
            }
            other => panic!("{other:?}"),
        })
        .collect();
    // El trazo vertical va en el píxel 3 de los 8, y el horizontal, en el 8 de los 17:
    // los mismos que `│` y `─`. El rectángulo mide el doble de lo que se ve.
    assert_eq!(
        corners,
        [
            ([8., 0., 8., 17.], [11., 8., 10., 18.], (true, true)),
            ([16., 0., 8., 17.], [12., 8., 8., 18.], (false, true)),
            ([8., 17., 8., 17.], [11., 17. - 9., 10., 18.], (true, false)),
            (
                [16., 17., 8., 17.],
                [12., 17. - 9., 8., 18.],
                (false, false)
            ),
        ]
    );
}

#[gpui::test]
fn cada_linea_en_su_sitio(cx: &mut TestAppContext) {
    let line = |underline, attrs| Cell {
        underline,
        attrs,
        ..Cell::BLANK
    };
    let none = CellAttrs::NONE;
    let mut painted = |style: Cell| quads(&paint(cx, &[vec![Cell::BLANK, style, style]]));
    let single = painted(line(Underline::Single, none));
    let [[x, y, width, height]] = single[..] else {
        panic!("{single:?}");
    };
    assert_eq!((x, width, height), (8., 16., 1.));
    // Debajo de donde se apoya el texto y dentro de la celda.
    assert!((14. ..=16.).contains(&y), "{y}");

    assert_eq!(
        painted(line(Underline::Double, none)),
        [[8., 14., 16., 1.], [8., 16., 16., 1.]]
    );
    assert_eq!(
        painted(line(Underline::Dotted, none)),
        (4..12)
            .map(|dot| [dot as f32 * 2., y, 1., 1.])
            .collect::<Vec<_>>()
    );
    assert_eq!(
        painted(line(Underline::Dashed, none)),
        [[8., y, 4., 1.], [16., y, 4., 1.]]
    );
    assert_eq!(
        painted(line(Underline::None, CellAttrs::OVERLINE)),
        [[8., 0., 16., 1.]]
    );
    let strike = painted(line(Underline::None, CellAttrs::STRIKETHROUGH));
    let [[8., y, 16., 1.]] = strike[..] else {
        panic!("{strike:?}");
    };
    assert!((8. ..12.).contains(&y), "{y}");

    let orders = paint(cx, &[vec![Cell::BLANK, line(Underline::Curly, none)]]);
    let [
        Order::Wave {
            origin,
            width,
            stroke,
            ..
        },
    ] = orders[..]
    else {
        panic!("{orders:?}");
    };
    assert_eq!((origin.x, width, stroke), (px(8.), px(8.), px(1.)));
    // Mide tres grosores y cabe en la celda.
    assert!(origin.y > px(12.) && origin.y + stroke * 3. <= px(17.));
}

/// Con la letra más pequeña que se puede pedir, y con una más alta que su celda.
#[gpui::test]
fn las_lineas_no_se_salen_de_la_celda(cx: &mut TestAppContext) {
    let kinds = [
        Underline::Single,
        Underline::Double,
        Underline::Curly,
        Underline::Dotted,
        Underline::Dashed,
    ];
    // Una clase por fila, y las dos que no son subrayados, en la primera.
    let lines = kinds.map(|underline| {
        let attrs = CellAttrs::STRIKETHROUGH | CellAttrs::OVERLINE;
        let first = underline == Underline::Single;
        let attrs = if first { attrs } else { CellAttrs::NONE };
        let cell = Cell {
            underline,
            attrs,
            ..Cell::BLANK
        };
        vec![cell; 3]
    });
    let mut bench = Bench::new(cx, screen(20, 5, &lines));
    for family in INSTALLED {
        for font_size in [6., 7., 14., 40.] {
            let mut settings = settings();
            settings.font.family = FontFamily::new(family).unwrap();
            settings.font.size = FontSize::new(font_size).unwrap();
            bench.update(|view, cx| view.set_settings(&settings, cx));
            let view = bench.view.clone();
            let tile = view.read_with(&bench.cx, |view, _| view.screen().metrics.tile);
            let (orders, _) = bench.orders();
            // De arriba abajo, lo que ocupa cada una dentro de su fila.
            let mut seen = [const { Vec::new() }; 5];
            for order in &orders {
                let (y, height) = match order {
                    Order::Quad { bounds, .. } => (bounds.origin.y, bounds.size.height),
                    Order::Wave { origin, stroke, .. } => (origin.y, *stroke * 3.),
                    other => panic!("{other:?}"),
                };
                let (y, height) = (f32::from(y) as i32, f32::from(height) as i32);
                seen[(y / tile.height) as usize].push((y % tile.height, height));
            }
            for (kind, seen) in kinds.iter().zip(seen) {
                let what = format!("{kind:?}, {family} a {font_size}: {seen:?}");
                let pieces = match kind {
                    Underline::Curly => 1,
                    Underline::Double => 2,
                    // La primera lleva las tres líneas, y las otras, una pieza por celda.
                    _ => 3,
                };
                assert!(seen.len() >= pieces, "{what}");
                for (y, height) in seen {
                    assert!(y + height <= tile.height, "{what}");
                }
            }
        }
    }
}

/// Con la pantalla al 150 %, todo cae en píxeles enteros y las celdas se tocan.
#[gpui::test]
fn a_otra_escala_tampoco_hay_rendijas(cx: &mut TestAppContext) {
    let mut row = Vec::new();
    for color in [1, 2, 1, 2] {
        row.push(Cell {
            bg: Color::Indexed(color),
            ..Cell::narrow('│')
        });
    }
    let mut bench = Bench::new(cx, screen(20, 3, &[row.clone(), row]));
    bench.cx.simulate_scale_factor_change(1.5);
    bench.cx.run_until_parked();
    let (orders, _) = bench.orders();
    let device = |value: f32| {
        let value = value * 1.5;
        assert!(close(value, value.round()), "{value} no es un píxel entero");
        value.round() as i32
    };
    let quads: Vec<_> = quads(&orders)
        .into_iter()
        .map(|quad| quad.map(device))
        .collect();
    // La celda es de 13 por 25, y el trazo, de 2.
    let expected: Vec<_> = [0, 25]
        .into_iter()
        .flat_map(|y| {
            let backgrounds = (0..4).map(move |col| [col * 13, y, 13, 25]);
            backgrounds.chain((0..4).map(move |col| [col * 13 + 5, y, 2, 25]))
        })
        .collect();
    assert_eq!(quads, expected);
}

/// Una pantalla con ese texto y el cursor en `x`.
fn with_cursor(text: Vec<Cell>, x: u16, shape: CursorShape) -> Frame {
    let mut frame = screen(20, 3, &[vec![], text]);
    frame.cursor = Cursor {
        x,
        y: 1,
        visible: true,
        shape,
        blinking: false,
    };
    frame
}

#[gpui::test]
fn el_cursor_de_bloque_vuelve_a_pintar_su_caracter(cx: &mut TestAppContext) {
    let theme = Theme::for_scheme(tg_vt::ColorScheme::Dark).terminal;
    let (block, under) = (Hsla::from(theme.cursor), Hsla::from(theme.cursor_text));
    let red = Cell {
        fg: Color::Indexed(1),
        bg: Color::Indexed(4),
        underline: Underline::Single,
        ..Cell::BLANK
    };
    let mut bench = Bench::new(cx, with_cursor(styled("abc", red), 1, CursorShape::Block));
    let (content, cursor) = bench.orders();
    // Debajo se pinta todo, como si no hubiera cursor.
    assert_eq!(glyphs(&content).len(), 3);

    // El bloque, el subrayado de esa celda y la letra, sin el fondo.
    assert_eq!(quads(&cursor), [[8., 17., 8., 17.], [8., 32., 8., 1.]]);
    assert_eq!(
        glyphs(&cursor)
            .iter()
            .map(|glyph| (glyph.0, glyph.2))
            .collect::<Vec<_>>(),
        [('b', 8.)]
    );
    assert_eq!(colors(&cursor), [block, under, under]);
}

#[gpui::test]
fn el_cursor_sobre_formas_y_anchos(cx: &mut TestAppContext) {
    let mut paint = |text: &str, x| {
        let mut bench = Bench::new(cx, with_cursor(cells(text), x, CursorShape::Block));
        bench.orders().1
    };
    // De una línea de varias celdas, solo la suya.
    assert_eq!(
        quads(&paint("─────", 2)),
        [[16., 17., 8., 17.], [16., 25., 8., 1.]]
    );
    // Un sombreado conserva su opacidad.
    let shade = paint("▒", 0);
    assert_eq!(colors(&shade)[1].a, 0.5);
    let corner = paint("╭╮", 1);
    assert!(matches!(&corner[1], Order::Corner { cell, .. } if cell.origin.x == px(8.)));
    assert_eq!(corner.len(), 2);

    // En las dos mitades de un ancho, el ancho entero.
    for x in [1, 2] {
        let wide = paint("a漢b", x);
        assert_eq!(quads(&wide), [[8., 17., 16., 17.]], "columna {x}");
        assert_eq!(glyphs(&wide)[0].0, '漢');
        assert_eq!(glyphs(&wide).len(), 1);
    }
}

#[gpui::test]
fn las_demas_formas_del_cursor(cx: &mut TestAppContext) {
    let mut paint = |shape| {
        let mut bench = Bench::new(cx, with_cursor(cells("ab"), 1, shape));
        let solid = bench.orders().1;
        bench.cx.deactivate_window();
        let hollow = bench.orders().1;
        (solid, hollow)
    };
    let (bar, hollow) = paint(CursorShape::Bar);
    assert_eq!(quads(&bar), [[8., 17., 2., 17.]]);
    let (underline, same) = paint(CursorShape::Underline);
    assert_eq!(quads(&underline), [[8., 32., 8., 2.]]);

    // Sin el foco, solo el borde, tenga la forma que tenga, y la letra se queda igual.
    assert_eq!(
        quads(&hollow),
        [
            [8., 17., 8., 1.],
            [8., 33., 8., 1.],
            [8., 18., 1., 15.],
            [15., 18., 1., 15.],
        ]
    );
    assert_eq!(hollow.len(), 4);
    assert_eq!(same, hollow);
    let (_, block) = paint(CursorShape::Block);
    assert_eq!(block, hollow);
}

/// Por muy gruesas que sean sus líneas, el cursor no se sale de su celda.
#[gpui::test]
fn el_cursor_no_se_sale_de_su_celda(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, with_cursor(cells("ab"), 1, CursorShape::Bar));
    let view = bench.view.clone();
    let mut screen = view.read_with(&bench.cx, |view, _| view.screen().clone());
    (screen.metrics.cursor, screen.metrics.cursor_border) = (30, 30);
    for (look, pieces) in [
        (CursorLook::Solid(CursorShape::Bar), 1),
        (CursorLook::Solid(CursorShape::Underline), 1),
        (CursorLook::Hollow, 2),
    ] {
        let mut orders = Vec::new();
        screen.cursor_orders(Point::default(), look, &mut |order| orders.push(order));
        assert_eq!(quads(&orders), vec![[8., 17., 8., 17.]; pieces], "{look:?}");
    }
    // La del ajuste.
    assert_eq!(quads(&bench.orders().1), [[8., 17., 2., 17.]]);
}

#[gpui::test]
fn un_cursor_escondido_no_se_pinta(cx: &mut TestAppContext) {
    let mut frame = with_cursor(cells("ab"), 1, CursorShape::Block);
    frame.cursor.visible = false;
    let mut bench = Bench::new(cx, frame);
    assert_eq!(bench.orders().1, []);
    bench.cx.deactivate_window();
    assert_eq!(bench.orders().1, []);
}

/// Lo que le llega a GPUI es lo que dicen las órdenes, corrido por los márgenes.
#[gpui::test]
fn las_ordenes_llegan_a_gpui(cx: &mut TestAppContext) {
    let blue = Cell {
        bg: Color::Indexed(4),
        ..Cell::BLANK
    };
    let curly = Cell {
        underline: Underline::Curly,
        ..Cell::BLANK
    };
    let mut row = styled("a", blue);
    row.extend(cells("╭👩"));
    row.extend(styled("b", curly));
    let mut frame = with_cursor(row, 0, CursorShape::Block);
    frame.rows[0].cells[0].bg = Color::Indexed(1);
    let mut bench = Bench::new(cx, frame);

    let theme = Theme::for_scheme(tg_vt::ColorScheme::Dark).terminal;
    let scaled = |bounds: &Bounds<ScaledPixels>| {
        let (origin, size) = (bounds.origin, bounds.size);
        [origin.x, origin.y, size.width, size.height].map(|value| value.0)
    };
    let (quads, waves) = bench
        .cx
        .update(|window, _| (window.painted_quads(), window.painted_underlines()));
    // El cursor tapa lo que hay en su celda: va en una capa encima de todo.
    let (cursor, below) = quads.split_last().unwrap();
    assert_eq!(cursor.background, Hsla::from(theme.cursor).into());
    assert!(below.iter().all(|quad| quad.order < cursor.order));
    let filled: Vec<_> = quads
        .iter()
        .filter(|quad| !quad.background.is_transparent())
        .map(|quad| (scaled(&quad.bounds), quad.background))
        .collect();
    let back = |color: tg_ui::Tone| Background::from(Hsla::from(color));
    assert_eq!(
        filled,
        [
            ([0., 0., 176., 59.], back(theme.background)),
            ([8., 4., 8., 17.], back(theme.ansi[1])),
            ([8., 21., 8., 17.], back(theme.ansi[4])),
            ([8., 21., 8., 17.], back(theme.cursor)),
        ]
    );
    // La esquina: el borde en sus dos lados, la curva entre los dos y solo en su celda.
    let corners: Vec<_> = quads
        .iter()
        .filter(|quad| quad.background.is_transparent())
        .collect();
    assert!(!corners.is_empty());
    for quad in corners {
        assert_eq!(scaled(&quad.bounds), [19., 29., 10., 18.]);
        let widths = &quad.border_widths;
        let widths = [&widths.left, &widths.top, &widths.right, &widths.bottom];
        assert_eq!(widths.map(|width| width.0), [1., 1., 0., 0.]);
        let radii = &quad.corner_radii;
        let radii = [
            &radii.top_left,
            &radii.top_right,
            &radii.bottom_left,
            &radii.bottom_right,
        ];
        assert_eq!(radii.map(|radius| radius.0), [5., 0., 0., 0.]);
        assert_eq!(quad.border_color, Hsla::from(theme.text));
        let [x, y, width, height] = scaled(&quad.content_mask.bounds);
        assert!(x >= 16. && x + width <= 24. && y >= 21. && y + height <= 38.);
    }
    let [wave] = &waves[..] else {
        panic!("{waves:?}");
    };
    assert!(wave.wavy.as_bool());
    assert_eq!(scaled(&wave.bounds), [40., 35., 8., 3.]);
    assert_eq!(wave.color, Hsla::from(theme.text));

    // Las letras, con la del cursor otra vez.
    let mut glyphs = std::mem::take(&mut *bench.fonts.painted.lock().unwrap());
    for glyph in &mut glyphs {
        glyph.0 = Fonts::face(glyph.0);
    }
    glyphs.sort_by_key(|glyph| glyph.1.0);
    let glyph = |font, ch: char, emoji| (font, GlyphId(u32::from(ch)), emoji);
    let regular = FontId(0);
    glyphs.dedup();
    assert_eq!(
        glyphs,
        [
            glyph(regular, 'a', false),
            glyph(regular, 'b', false),
            glyph(FALLBACK, '👩', true),
        ]
    );
}

/// Una celda de 13 píxeles no es un número entero de puntos, que van cada 4: el dibujo se
/// cuenta desde el principio de la fila, para que dos tramos seguidos lo continúen.
#[gpui::test]
fn los_puntos_siguen_de_un_tramo_a_otro(cx: &mut TestAppContext) {
    let dotted = |color| Cell {
        underline: Underline::Dotted,
        underline_color: Color::Indexed(color),
        ..Cell::BLANK
    };
    let mut bench = Bench::new(cx, screen(20, 3, &[vec![dotted(1), dotted(2)]]));
    bench.cx.simulate_scale_factor_change(1.5);
    bench.cx.run_until_parked();
    let (orders, _) = bench.orders();
    let dots = quads(&orders).into_iter().map(|[x, _, width, _]| {
        let [x, width] = [x, width].map(|value| (value * 1.5).round() as i32);
        (x, width)
    });
    let expected = [
        (0, 2),
        (4, 2),
        (8, 2),
        // El que cae entre los dos va a medias, con el color de cada uno.
        (12, 1),
        (13, 1),
        (16, 2),
        (20, 2),
        (24, 2),
    ];
    assert_eq!(dots.collect::<Vec<_>>(), expected);
}
