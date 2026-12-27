//! Tests del fotograma: ida y vuelta por JSON, invariantes y parciales.

use super::*;

fn size(cols: u16, rows: u16) -> GridSize {
    GridSize::new(cols, rows).unwrap()
}

/// Un fotograma pequeño con un poco de todo: un grafema, un enlace, un
/// carácter ancho, colores de las tres clases, atributos, subrayado, modos,
/// título e historial.
fn small_frame() -> Frame {
    let accent = Cell {
        ch: 'e',
        grapheme: 1,
        width: CellWidth::Narrow,
        fg: Color::Indexed(1),
        bg: Color::Default,
        attrs: CellAttrs::BOLD | CellAttrs::ITALIC,
        underline: Underline::Curly,
        underline_color: Color::Rgb(255, 0, 0),
        link: 1,
    };
    let wide = Cell {
        ch: '世',
        width: CellWidth::Wide,
        bg: Color::Rgb(1, 2, 3),
        ..Cell::BLANK
    };
    let tail = Cell {
        width: CellWidth::SpacerTail,
        ..Cell::BLANK
    };
    Frame {
        size: size(3, 1),
        full: true,
        rows: vec![FrameRow {
            y: 0,
            wrapped: true,
            cells: vec![accent, wide, tail],
            graphemes: vec!["e\u{301}".to_owned()],
            links: vec!["https://example.com/".to_owned()],
        }],
        cursor: Cursor {
            x: 2,
            y: 0,
            visible: true,
            shape: CursorShape::Bar,
            blinking: true,
        },
        modes: Modes {
            alt_screen: false,
            app_cursor: true,
            bracketed_paste: true,
            focus_events: false,
            mouse_tracking: MouseTracking::Button,
            alternate_scroll: false,
            sync_output: true,
            grapheme_cluster: true,
            color_scheme_reports: false,
            in_band_size_reports: true,
            win32_input: true,
            kitty_keyboard: KittyKeyboardFlags::DISAMBIGUATE
                .union(KittyKeyboardFlags::REPORT_EVENTS),
        },
        sync_held: true,
        title: "título".to_owned(),
        top_line: 7,
        lines: LineBounds { first: 2, last: 7 },
    }
}

/// La forma exacta en JSON de [`small_frame`]. Si este texto cambia, cambia
/// lo que viaja entre el núcleo y la vista.
const SMALL_FRAME_JSON: &str = concat!(
    r#"{"size":{"cols":3,"rows":1},"full":true,"rows":[{"y":0,"wrapped":true,"cells":["#,
    r#"{"ch":"e","grapheme":1,"width":"Narrow","fg":{"Indexed":1},"bg":"Default","#,
    r#""attrs":3,"underline":"Curly","underline_color":{"Rgb":[255,0,0]},"link":1},"#,
    r#"{"ch":"世","grapheme":0,"width":"Wide","fg":"Default","bg":{"Rgb":[1,2,3]},"#,
    r#""attrs":0,"underline":"None","underline_color":"Default","link":0},"#,
    r#"{"ch":" ","grapheme":0,"width":"SpacerTail","fg":"Default","bg":"Default","#,
    r#""attrs":0,"underline":"None","underline_color":"Default","link":0}],"#,
    r#""graphemes":["e"#,
    "\u{301}",
    r#""],"links":["https://example.com/"]}],"#,
    r#""cursor":{"x":2,"y":0,"visible":true,"shape":"Bar","blinking":true},"#,
    r#""modes":{"alt_screen":false,"app_cursor":true,"bracketed_paste":true,"#,
    r#""focus_events":false,"mouse_tracking":"Button","alternate_scroll":false,"#,
    r#""sync_output":true,"grapheme_cluster":true,"color_scheme_reports":false,"#,
    r#""in_band_size_reports":true,"win32_input":true,"kitty_keyboard":3},"#,
    r#""sync_held":true,"title":"título","#,
    r#""top_line":7,"lines":{"first":2,"last":7}}"#,
);

/// Un fotograma completo de 200 columnas por 60 filas, con grafemas,
/// caracteres anchos, enlaces y estilos repartidos por todas las filas.
fn big_frame() -> Frame {
    let size = size(200, 60);
    let mut frame = Frame::blank(size);
    frame.title = "fotograma grande".to_owned();
    frame.top_line = 1_000_000;
    frame.lines = LineBounds {
        first: 990_000,
        last: 1_000_059,
    };
    frame.cursor = Cursor {
        x: 199,
        y: 59,
        visible: false,
        shape: CursorShape::Underline,
        blinking: false,
    };
    for row in &mut frame.rows {
        let y = usize::from(row.y);
        row.wrapped = y % 3 == 0;
        row.links = vec![
            format!("https://example.com/fila/{y}"),
            "file:///C:/proyecto/src/main.rs".to_owned(),
        ];
        let mut x = 0;
        while x < row.cells.len() {
            let letter = char::from(b'a' + u8::try_from((x + y) % 26).unwrap());
            let mut cell = Cell::narrow(letter);
            cell.fg = match x % 4 {
                0 => Color::Default,
                1 => Color::Indexed(u8::try_from((x * 7 + y) % 256).unwrap()),
                _ => Color::Rgb(
                    u8::try_from(x % 256).unwrap(),
                    u8::try_from(y).unwrap(),
                    0x80,
                ),
            };
            if x % 9 == 0 {
                cell.attrs = CellAttrs::BOLD | CellAttrs::STRIKETHROUGH;
                cell.underline = Underline::Dashed;
                cell.underline_color = Color::Indexed(4);
            }
            if (20..60).contains(&x) {
                cell.link = 1;
            } else if (100..110).contains(&x) {
                cell.link = 2;
            }
            if x % 25 == 10 && x + 1 < row.cells.len() {
                // Un carácter ancho y su segunda mitad.
                cell.ch = '世';
                cell.width = CellWidth::Wide;
                row.cells[x] = cell;
                row.cells[x + 1] = Cell {
                    width: CellWidth::SpacerTail,
                    link: cell.link,
                    ..Cell::BLANK
                };
                x += 2;
                continue;
            }
            if x % 7 == 3 {
                // Un grafema de varios puntos de código.
                let grapheme = match x % 3 {
                    0 => format!("{letter}\u{301}"),
                    1 => format!("{letter}\u{200d}\u{fe0f}"),
                    _ => format!("{letter}\u{0e35}\u{0e48}"),
                };
                row.graphemes.push(grapheme);
                cell.grapheme = u16::try_from(row.graphemes.len()).unwrap();
            }
            row.cells[x] = cell;
            x += 1;
        }
    }
    frame
}

// --- Ida y vuelta ----------------------------------------------------------

#[test]
fn un_fotograma_pequeno_tiene_en_json_la_forma_fijada() {
    let frame = small_frame();
    frame.validate().unwrap();
    assert_eq!(serde_json::to_string(&frame).unwrap(), SMALL_FRAME_JSON);
    assert_eq!(
        serde_json::from_str::<Frame>(SMALL_FRAME_JSON).unwrap(),
        frame
    );
}

#[test]
fn un_fotograma_de_200_por_60_con_grafemas_y_enlaces_va_y_vuelve() {
    let frame = big_frame();
    frame.validate().unwrap();
    assert_eq!(frame.rows.len(), 60);
    assert!(frame.rows.iter().all(|row| row.cells.len() == 200));
    // Tiene de verdad lo que dice el nombre del test.
    let graphemes: usize = frame.rows.iter().map(|row| row.graphemes.len()).sum();
    let linked = frame
        .rows
        .iter()
        .flat_map(|row| &row.cells)
        .filter(|cell| cell.link != 0)
        .count();
    let wide = frame
        .rows
        .iter()
        .flat_map(|row| &row.cells)
        .filter(|cell| cell.width == CellWidth::Wide)
        .count();
    assert_eq!(graphemes, 1560);
    assert_eq!(linked, 3000);
    assert_eq!(wide, 480);

    let json = serde_json::to_string(&frame).unwrap();
    // La cifra que da la nota 0004 («Decisiones (2026-12-19), paquete P7»,
    // punto 10) y `docs/plan-hito-1.md`. Si cambia el fotograma, cambia
    // también allí.
    assert_eq!(json.len(), 1_752_454, "fotograma de 200 por 60 en JSON");
    let back: Frame = serde_json::from_str(&json).unwrap();
    assert_eq!(back, frame);
    back.validate().unwrap();

    // Lo que no son cadenas ni números sueltos también vuelve: un grafema y
    // un enlace, leídos por donde los lee la vista.
    let row = &back.rows[5];
    assert_eq!(row.grapheme_of(&row.cells[3]), Some("i\u{301}"));
    assert_eq!(
        row.link_of(&row.cells[20]),
        Some("https://example.com/fila/5")
    );
    assert_eq!(
        row.link_of(&row.cells[105]),
        Some("file:///C:/proyecto/src/main.rs")
    );
    assert_eq!(row.link_of(&row.cells[0]), None);
}

#[test]
fn un_fotograma_parcial_va_y_vuelve() {
    let mut frame = big_frame();
    frame.full = false;
    frame.rows.retain(|row| row.y % 10 == 4);
    frame.validate().unwrap();
    assert_eq!(frame.rows.len(), 6);
    let json = serde_json::to_string(&frame).unwrap();
    assert_eq!(serde_json::from_str::<Frame>(&json).unwrap(), frame);

    // Sin ninguna fila: solo cambió el cursor, o nada.
    frame.rows.clear();
    frame.validate().unwrap();
    let json = serde_json::to_string(&frame).unwrap();
    assert_eq!(serde_json::from_str::<Frame>(&json).unwrap(), frame);
}

#[test]
fn deserializar_no_valida_y_validar_despues_si() {
    // El mismo fotograma pequeño, con el cursor fuera de la pantalla.
    let json = SMALL_FRAME_JSON.replace(r#""cursor":{"x":2,"#, r#""cursor":{"x":3,"#);
    assert_ne!(json, SMALL_FRAME_JSON);
    let frame: Frame = serde_json::from_str(&json).unwrap();
    assert_eq!(
        frame.validate(),
        Err(FrameError::CursorOutOfGrid {
            x: 3,
            y: 0,
            size: size(3, 1),
        })
    );
}

#[test]
fn al_deserializar_se_rechaza_lo_que_no_tiene_la_forma() {
    // Un tamaño de cero columnas lo rechaza `GridSize`.
    let zero = SMALL_FRAME_JSON.replace(r#"{"cols":3,"rows":1}"#, r#"{"cols":0,"rows":1}"#);
    assert_ne!(zero, SMALL_FRAME_JSON);
    assert!(serde_json::from_str::<Frame>(&zero).is_err());

    // Una variante que no existe.
    let shape = SMALL_FRAME_JSON.replace(r#""shape":"Bar""#, r#""shape":"Hollow""#);
    assert_ne!(shape, SMALL_FRAME_JSON);
    assert!(serde_json::from_str::<Frame>(&shape).is_err());

    // Un campo que falta.
    let missing = SMALL_FRAME_JSON.replace(r#""sync_held":true,"#, "");
    assert_ne!(missing, SMALL_FRAME_JSON);
    assert!(serde_json::from_str::<Frame>(&missing).is_err());

    // Un `ch` que no es un solo carácter.
    let two = SMALL_FRAME_JSON.replace(r#"{"ch":"e","#, r#"{"ch":"ee","#);
    assert_ne!(two, SMALL_FRAME_JSON);
    assert!(serde_json::from_str::<Frame>(&two).is_err());
}

// --- Piezas ----------------------------------------------------------------

#[test]
fn el_fotograma_en_blanco_es_el_de_un_terminal_recien_creado() {
    let frame = Frame::blank(size(80, 24));
    frame.validate().unwrap();
    assert!(frame.full);
    assert_eq!(frame.rows.len(), 24);
    for (index, row) in frame.rows.iter().enumerate() {
        assert_eq!(usize::from(row.y), index);
        assert_eq!(row.cells, vec![Cell::BLANK; 80]);
        assert!(!row.wrapped && row.graphemes.is_empty() && row.links.is_empty());
    }
    assert_eq!((frame.cursor.x, frame.cursor.y), (0, 0));
    assert!(frame.cursor.visible);
    assert_eq!(frame.modes, Modes::default());
    assert!(!frame.sync_held);
    assert_eq!(frame.title, "");
    assert_eq!(frame.top_line, 0);
    assert_eq!(frame.lines, LineBounds { first: 0, last: 23 });
    assert_eq!(frame.history_lines(), 0);

    // El más pequeño que existe.
    Frame::blank(size(1, 1)).validate().unwrap();
}

#[test]
fn las_lineas_de_historial_son_las_que_quedan_por_encima_de_la_pantalla() {
    assert_eq!(small_frame().history_lines(), 5);
    assert_eq!(big_frame().history_lines(), 10_000);
    // Un fotograma mal formado, con la pantalla por encima de lo conservado,
    // no tiene historial: la cuenta no da la vuelta.
    let mut broken = small_frame();
    broken.top_line = broken.lines.first;
    broken.lines.first += 1;
    assert_eq!(broken.history_lines(), 0);
}

#[test]
fn abajo_no_queda_ninguna_linea_por_debajo() {
    let mut frame = Frame::blank(size(80, 24));
    assert_eq!(frame.lines_below(), 0);
    // Con treinta líneas más, abajo del todo.
    frame.lines.last += 30;
    frame.top_line = 30;
    assert_eq!((frame.history_lines(), frame.lines_below()), (30, 0));
    // Doce más arriba.
    frame.top_line = 18;
    frame.validate().unwrap();
    assert_eq!((frame.history_lines(), frame.lines_below()), (18, 12));
    frame.top_line = 0;
    assert_eq!((frame.history_lines(), frame.lines_below()), (0, 30));
    // Mal formado, la cuenta no da la vuelta.
    frame.top_line = 31;
    assert_eq!(frame.lines_below(), 0);
    frame.top_line = u64::MAX;
    assert_eq!(frame.lines_below(), 0);
}

#[test]
fn la_celda_por_defecto_es_un_espacio_sin_estilo() {
    assert_eq!(Cell::default(), Cell::BLANK);
    assert_eq!(Cell::BLANK, Cell::narrow(' '));
    let cell = Cell::narrow('x');
    assert_eq!(cell.ch, 'x');
    assert_eq!(cell.grapheme, 0);
    assert_eq!(cell.width, CellWidth::Narrow);
    assert_eq!(cell.fg, Color::Default);
    assert_eq!(cell.bg, Color::Default);
    assert_eq!(cell.attrs, CellAttrs::NONE);
    assert_eq!(cell.underline, Underline::None);
    assert_eq!(cell.underline_color, Color::Default);
    assert_eq!(cell.link, 0);
}

#[test]
fn el_texto_de_una_fila_lleva_los_grafemas_enteros_y_salta_los_rellenos() {
    let frame = small_frame();
    let row = &frame.rows[0];
    assert_eq!(row.text(), "e\u{301}世");
    assert_eq!(row.grapheme_of(&row.cells[0]), Some("e\u{301}"));
    assert_eq!(row.grapheme_of(&row.cells[1]), None);
    assert_eq!(row.link_of(&row.cells[0]), Some("https://example.com/"));
    assert_eq!(row.link_of(&row.cells[1]), None);

    // Las celdas vacías cuentan: el final no se recorta.
    let mut row = FrameRow::blank(0, 5);
    row.cells[1] = Cell::narrow('a');
    assert_eq!(row.text(), " a   ");

    // Un hueco al final de la fila, por un carácter ancho que no cabía, no
    // añade nada.
    row.cells[4].width = CellWidth::SpacerHead;
    assert_eq!(row.text(), " a  ");

    // Un índice que no existe no rompe nada: se usa el `ch`.
    row.cells[1].grapheme = 9;
    row.cells[1].link = 9;
    assert_eq!(row.grapheme_of(&row.cells[1]), None);
    assert_eq!(row.link_of(&row.cells[1]), None);
    assert_eq!(row.text(), " a  ");
}

#[test]
fn los_atributos_de_una_celda_son_bits_y_viajan_como_un_numero() {
    let all = [
        (CellAttrs::BOLD, 1),
        (CellAttrs::ITALIC, 2),
        (CellAttrs::FAINT, 4),
        (CellAttrs::BLINK, 8),
        (CellAttrs::INVERSE, 16),
        (CellAttrs::INVISIBLE, 32),
        (CellAttrs::STRIKETHROUGH, 64),
        (CellAttrs::OVERLINE, 128),
    ];
    let mut together = CellAttrs::NONE;
    for (attr, bits) in all {
        assert_eq!(attr.bits(), bits);
        assert_eq!(CellAttrs::from_bits(bits), attr);
        assert_eq!(attr.unknown_bits(), 0);
        assert!(!together.contains(attr));
        together = together | attr;
        assert!(together.contains(attr));
    }
    assert_eq!(together.bits(), 255);
    assert_eq!(together.unknown_bits(), 0);
    assert_eq!(CellAttrs::default(), CellAttrs::NONE);
    assert!(together.contains(CellAttrs::NONE));
    assert!(!CellAttrs::BOLD.contains(CellAttrs::BOLD | CellAttrs::ITALIC));
    assert_eq!(
        CellAttrs::BOLD.union(CellAttrs::ITALIC),
        CellAttrs::from_bits(3)
    );
    // Juntar dos conjuntos que comparten un atributo no lo quita.
    assert_eq!(
        CellAttrs::BOLD.union(CellAttrs::BOLD | CellAttrs::ITALIC),
        CellAttrs::from_bits(3)
    );
    assert_eq!(
        CellAttrs::BOLD | (CellAttrs::BOLD | CellAttrs::ITALIC),
        CellAttrs::from_bits(3)
    );

    assert_eq!(serde_json::to_string(&together).unwrap(), "255");
    assert_eq!(serde_json::from_str::<CellAttrs>("65").unwrap().bits(), 65);
    // Un bit desconocido se conserva, y `unknown_bits` lo delata.
    let odd: CellAttrs = serde_json::from_str("257").unwrap();
    assert_eq!(odd.unknown_bits(), 256);
    assert!(odd.contains(CellAttrs::BOLD));
}

#[test]
fn los_flags_del_teclado_kitty_llevan_los_valores_de_su_especificacion() {
    let all = [
        (KittyKeyboardFlags::DISAMBIGUATE, 1),
        (KittyKeyboardFlags::REPORT_EVENTS, 2),
        (KittyKeyboardFlags::REPORT_ALTERNATES, 4),
        (KittyKeyboardFlags::REPORT_ALL, 8),
        (KittyKeyboardFlags::REPORT_ASSOCIATED, 16),
    ];
    let mut together = KittyKeyboardFlags::NONE;
    assert!(!together.is_active());
    for (flag, bits) in all {
        assert_eq!(flag.bits(), bits);
        assert_eq!(KittyKeyboardFlags::from_bits(bits), flag);
        assert!(flag.is_active());
        assert!(!together.contains(flag));
        together = together.union(flag);
        assert!(together.contains(flag));
    }
    assert_eq!(together.bits(), 31);
    assert_eq!(together.unknown_bits(), 0);
    assert_eq!(KittyKeyboardFlags::default(), KittyKeyboardFlags::NONE);
    assert_eq!(KittyKeyboardFlags::from_bits(32 | 1).unknown_bits(), 32);
    // `contains` pide todos los flags, no uno cualquiera.
    let two = KittyKeyboardFlags::DISAMBIGUATE.union(KittyKeyboardFlags::REPORT_EVENTS);
    assert!(two.contains(two));
    assert!(two.contains(KittyKeyboardFlags::NONE));
    assert!(!KittyKeyboardFlags::DISAMBIGUATE.contains(two));
    assert!(!KittyKeyboardFlags::REPORT_EVENTS.contains(two));
    // Juntar dos conjuntos que comparten un flag no lo quita.
    assert_eq!(KittyKeyboardFlags::DISAMBIGUATE.union(two), two);

    assert_eq!(serde_json::to_string(&together).unwrap(), "31");
    assert_eq!(
        serde_json::from_str::<KittyKeyboardFlags>("5").unwrap(),
        KittyKeyboardFlags::DISAMBIGUATE.union(KittyKeyboardFlags::REPORT_ALTERNATES)
    );
}

#[test]
fn las_enumeraciones_del_fotograma_van_y_vuelven_por_json() {
    for color in [
        Color::Default,
        Color::Indexed(0),
        Color::Indexed(255),
        Color::Rgb(0, 128, 255),
    ] {
        let json = serde_json::to_string(&color).unwrap();
        assert_eq!(serde_json::from_str::<Color>(&json).unwrap(), color);
    }
    for (width, json) in [
        (CellWidth::Narrow, r#""Narrow""#),
        (CellWidth::Wide, r#""Wide""#),
        (CellWidth::SpacerTail, r#""SpacerTail""#),
        (CellWidth::SpacerHead, r#""SpacerHead""#),
    ] {
        assert_eq!(serde_json::to_string(&width).unwrap(), json);
        assert_eq!(serde_json::from_str::<CellWidth>(json).unwrap(), width);
    }
    for (underline, json) in [
        (Underline::None, r#""None""#),
        (Underline::Single, r#""Single""#),
        (Underline::Double, r#""Double""#),
        (Underline::Curly, r#""Curly""#),
        (Underline::Dotted, r#""Dotted""#),
        (Underline::Dashed, r#""Dashed""#),
    ] {
        assert_eq!(serde_json::to_string(&underline).unwrap(), json);
        assert_eq!(serde_json::from_str::<Underline>(json).unwrap(), underline);
    }
    for (shape, json) in [
        (CursorShape::Block, r#""Block""#),
        (CursorShape::Bar, r#""Bar""#),
        (CursorShape::Underline, r#""Underline""#),
    ] {
        assert_eq!(serde_json::to_string(&shape).unwrap(), json);
        assert_eq!(serde_json::from_str::<CursorShape>(json).unwrap(), shape);
    }
    for (tracking, json) in [
        (MouseTracking::Off, r#""Off""#),
        (MouseTracking::X10, r#""X10""#),
        (MouseTracking::Normal, r#""Normal""#),
        (MouseTracking::Button, r#""Button""#),
        (MouseTracking::Any, r#""Any""#),
    ] {
        assert_eq!(serde_json::to_string(&tracking).unwrap(), json);
        assert_eq!(
            serde_json::from_str::<MouseTracking>(json).unwrap(),
            tracking
        );
    }
    assert_eq!(Color::default(), Color::Default);
    assert_eq!(CellWidth::default(), CellWidth::Narrow);
    assert_eq!(Underline::default(), Underline::None);
    assert_eq!(CursorShape::default(), CursorShape::Block);
    assert_eq!(MouseTracking::default(), MouseTracking::Off);
}

// --- Invariantes -----------------------------------------------------------

/// Un fotograma válido de 4 por 3, para romperlo de una manera cada vez.
fn valid() -> Frame {
    let mut frame = Frame::blank(size(4, 3));
    frame.rows[1].cells[0] = Cell {
        ch: '世',
        width: CellWidth::Wide,
        ..Cell::BLANK
    };
    frame.rows[1].cells[1].width = CellWidth::SpacerTail;
    frame.rows[1].cells[2] = Cell {
        ch: 'e',
        grapheme: 1,
        link: 1,
        ..Cell::BLANK
    };
    frame.rows[1].graphemes.push("e\u{301}".to_owned());
    frame.rows[1].links.push("https://example.com/".to_owned());
    frame.validate().unwrap();
    frame
}

/// Rompe un fotograma válido con `change` y devuelve lo que dice `validate`.
fn broken(change: impl FnOnce(&mut Frame)) -> FrameError {
    let mut frame = valid();
    change(&mut frame);
    frame.validate().unwrap_err()
}

#[test]
fn invariante_1_un_fotograma_completo_trae_todas_las_filas_y_en_orden() {
    assert_eq!(
        broken(|frame| {
            frame.rows.pop();
        }),
        FrameError::RowCount {
            expected: 3,
            found: 2
        }
    );
    assert_eq!(
        broken(|frame| frame.rows.push(FrameRow::blank(3, 4))),
        FrameError::RowCount {
            expected: 3,
            found: 4
        }
    );
    assert_eq!(
        broken(|frame| frame.rows.swap(0, 1)),
        FrameError::RowOrder { index: 0, y: 1 }
    );
    assert_eq!(
        broken(|frame| frame.rows[2].y = 1),
        FrameError::RowOrder { index: 2, y: 1 }
    );
    assert_eq!(
        broken(|frame| frame.rows[2].y = 3),
        FrameError::RowOutOfGrid { y: 3, rows: 3 }
    );
}

#[test]
fn invariante_1_un_fotograma_parcial_trae_filas_crecientes_y_de_la_pantalla() {
    let partial = |ys: &[u16]| {
        let mut frame = valid();
        frame.full = false;
        frame.rows = ys.iter().map(|y| FrameRow::blank(*y, 4)).collect();
        frame.validate()
    };
    assert_eq!(partial(&[]), Ok(()));
    assert_eq!(partial(&[2]), Ok(()));
    assert_eq!(partial(&[0, 2]), Ok(()));
    assert_eq!(partial(&[0, 1, 2]), Ok(()));
    assert_eq!(
        partial(&[1, 1]),
        Err(FrameError::RowOrder { index: 1, y: 1 })
    );
    assert_eq!(
        partial(&[2, 0]),
        Err(FrameError::RowOrder { index: 1, y: 0 })
    );
    assert_eq!(
        partial(&[0, 3]),
        Err(FrameError::RowOutOfGrid { y: 3, rows: 3 })
    );
}

#[test]
fn invariante_2_cada_fila_trae_tantas_celdas_como_columnas() {
    assert_eq!(
        broken(|frame| {
            frame.rows[2].cells.pop();
        }),
        FrameError::CellCount {
            y: 2,
            expected: 4,
            found: 3
        }
    );
    assert_eq!(
        broken(|frame| frame.rows[0].cells.push(Cell::BLANK)),
        FrameError::CellCount {
            y: 0,
            expected: 4,
            found: 5
        }
    );
    assert_eq!(
        broken(|frame| frame.rows[1].cells.clear()),
        FrameError::CellCount {
            y: 1,
            expected: 4,
            found: 0
        }
    );
}

#[test]
fn invariante_3_los_indices_de_una_celda_apuntan_a_su_fila() {
    assert_eq!(
        broken(|frame| frame.rows[1].cells[2].grapheme = 2),
        FrameError::GraphemeIndex {
            y: 1,
            x: 2,
            index: 2,
            len: 1
        }
    );
    // La tabla es de la fila: el índice de otra fila no vale.
    assert_eq!(
        broken(|frame| frame.rows[0].cells[3].grapheme = 1),
        FrameError::GraphemeIndex {
            y: 0,
            x: 3,
            index: 1,
            len: 0
        }
    );
    assert_eq!(
        broken(|frame| frame.rows[1].cells[2].ch = 'a'),
        FrameError::GraphemeMismatch { y: 1, x: 2 }
    );
    assert_eq!(
        broken(|frame| frame.rows[1].graphemes[0] = String::new()),
        FrameError::GraphemeMismatch { y: 1, x: 2 }
    );
    assert_eq!(
        broken(|frame| frame.rows[1].cells[3].link = 2),
        FrameError::LinkIndex {
            y: 1,
            x: 3,
            index: 2,
            len: 1
        }
    );
    assert_eq!(
        broken(|frame| frame.rows[2].cells[0].link = u16::MAX),
        FrameError::LinkIndex {
            y: 2,
            x: 0,
            index: u16::MAX,
            len: 0
        }
    );
    assert_eq!(
        broken(|frame| frame.rows[0].cells[1].attrs = CellAttrs::from_bits(0x0301)),
        FrameError::UnknownAttrs {
            y: 0,
            x: 1,
            bits: 0x0300
        }
    );
}

#[test]
fn invariante_4_las_dos_mitades_de_un_caracter_ancho_van_juntas() {
    assert_eq!(
        broken(|frame| frame.rows[1].cells[1].width = CellWidth::Narrow),
        FrameError::WideWithoutTail { y: 1, x: 0 }
    );
    assert_eq!(
        broken(|frame| frame.rows[1].cells[1].width = CellWidth::Wide),
        FrameError::WideWithoutTail { y: 1, x: 0 }
    );
    assert_eq!(
        broken(|frame| frame.rows[0].cells[3].width = CellWidth::Wide),
        FrameError::WideWithoutTail { y: 0, x: 3 }
    );
    assert_eq!(
        broken(|frame| frame.rows[1].cells[0].width = CellWidth::Narrow),
        FrameError::TailWithoutWide { y: 1, x: 1 }
    );
    assert_eq!(
        broken(|frame| frame.rows[2].cells[0].width = CellWidth::SpacerTail),
        FrameError::TailWithoutWide { y: 2, x: 0 }
    );
    assert_eq!(
        broken(|frame| frame.rows[1].cells[2].width = CellWidth::SpacerTail),
        FrameError::TailWithoutWide { y: 1, x: 2 }
    );

    // Dos anchos seguidos y un hueco al final de la fila sí valen.
    let mut frame = valid();
    frame.rows[1].cells[2] = frame.rows[1].cells[0];
    frame.rows[1].cells[3] = frame.rows[1].cells[1];
    frame.rows[0].cells[3].width = CellWidth::SpacerHead;
    assert_eq!(frame.validate(), Ok(()));

    // Dónde cae un hueco de esos no es una invariante: no se comprueba, ni
    // en la primera columna ni en medio de la fila.
    let mut frame = valid();
    frame.rows[0].cells[0].width = CellWidth::SpacerHead;
    frame.rows[2].cells[1].width = CellWidth::SpacerHead;
    assert_eq!(frame.validate(), Ok(()));
}

#[test]
fn invariante_5_el_cursor_esta_dentro_de_la_pantalla() {
    assert_eq!(
        broken(|frame| frame.cursor.x = 4),
        FrameError::CursorOutOfGrid {
            x: 4,
            y: 0,
            size: size(4, 3)
        }
    );
    assert_eq!(
        broken(|frame| frame.cursor.y = 3),
        FrameError::CursorOutOfGrid {
            x: 0,
            y: 3,
            size: size(4, 3)
        }
    );
    let mut frame = valid();
    frame.cursor.x = 3;
    frame.cursor.y = 2;
    assert_eq!(frame.validate(), Ok(()));
    // Un cursor oculto también tiene que estar dentro.
    frame.cursor.visible = false;
    frame.cursor.y = 3;
    assert!(frame.validate().is_err());
}

#[test]
fn invariante_6_los_flags_del_teclado_kitty_son_los_que_existen() {
    assert_eq!(
        broken(|frame| frame.modes.kitty_keyboard = KittyKeyboardFlags::from_bits(0b0110_0001)),
        FrameError::UnknownKittyFlags { bits: 0b0110_0000 }
    );
    let mut frame = valid();
    frame.modes.kitty_keyboard = KittyKeyboardFlags::from_bits(31);
    assert_eq!(frame.validate(), Ok(()));
}

#[test]
fn invariante_7_la_pantalla_cae_dentro_de_las_lineas_conservadas() {
    let lines = |top_line: u64, first: u64, last: u64| {
        let mut frame = valid();
        frame.top_line = top_line;
        frame.lines = LineBounds { first, last };
        frame.validate()
    };
    let error = |top_line: u64, first: u64, last: u64| {
        Err(FrameError::LineNumbers {
            top_line,
            lines: LineBounds { first, last },
            rows: 3,
        })
    };
    // Sin historial, con historial y con la pantalla subida por el historial.
    assert_eq!(lines(0, 0, 2), Ok(()));
    assert_eq!(lines(10, 4, 12), Ok(()));
    assert_eq!(lines(4, 4, 12), Ok(()));
    assert_eq!(lines(u64::MAX - 2, 0, u64::MAX), Ok(()));
    // La pantalla se sale por abajo, por arriba, o las cotas están al revés.
    assert_eq!(lines(0, 0, 1), error(0, 0, 1));
    assert_eq!(lines(11, 4, 12), error(11, 4, 12));
    assert_eq!(lines(3, 4, 12), error(3, 4, 12));
    assert_eq!(lines(5, 9, 7), error(5, 9, 7));
    // Un número tan alto que la cuenta desbordaría: error, no pánico.
    assert_eq!(lines(u64::MAX, 0, u64::MAX), error(u64::MAX, 0, u64::MAX));
}

#[test]
fn los_mensajes_dicen_que_invariante_falla_y_donde() {
    for (error, parts) in [
        (
            FrameError::RowCount {
                expected: 24,
                found: 23,
            },
            &["fotograma mal formado", "23 filas", "24"][..],
        ),
        (
            FrameError::RowOrder { index: 2, y: 1 },
            &["puesto 2", "`y` = 1"][..],
        ),
        (
            FrameError::RowOutOfGrid { y: 30, rows: 24 },
            &["fila 30", "24", "de la 0 a la 23"][..],
        ),
        (
            FrameError::CellCount {
                y: 3,
                expected: 80,
                found: 79,
            },
            &["fila 3", "79 celdas", "80 columnas"][..],
        ),
        (
            FrameError::GraphemeIndex {
                y: 1,
                x: 2,
                index: 5,
                len: 4,
            },
            &["fila 1, columna 2", "grafema 5", "tiene 4"][..],
        ),
        (
            FrameError::GraphemeMismatch { y: 1, x: 2 },
            &["fila 1, columna 2", "no empieza por"][..],
        ),
        (
            FrameError::LinkIndex {
                y: 1,
                x: 2,
                index: 5,
                len: 4,
            },
            &["fila 1, columna 2", "enlace 5", "tiene 4"][..],
        ),
        (
            FrameError::UnknownAttrs {
                y: 0,
                x: 9,
                bits: 0x300,
            },
            &["fila 0, columna 9", "0x0300"][..],
        ),
        (
            FrameError::WideWithoutTail { y: 4, x: 79 },
            &["fila 4, columna 79", "segunda mitad"][..],
        ),
        (
            FrameError::TailWithoutWide { y: 4, x: 0 },
            &["fila 4, columna 0", "segunda mitad"][..],
        ),
        (
            FrameError::CursorOutOfGrid {
                x: 80,
                y: 2,
                size: size(80, 24),
            },
            &["fila 2, columna 80", "80x24"][..],
        ),
        (
            FrameError::UnknownKittyFlags { bits: 0x60 },
            &["kitty", "0x60"][..],
        ),
        (
            FrameError::LineNumbers {
                top_line: 11,
                lines: LineBounds { first: 4, last: 12 },
                rows: 3,
            },
            &["3 filas", "línea 11", "de la 4 a la 12"][..],
        ),
        (
            FrameError::PartialBase,
            &["no se puede aplicar", "sobre uno completo"][..],
        ),
        (
            FrameError::SizeMismatch {
                base: size(80, 24),
                update: size(100, 30),
            },
            &["no se puede aplicar", "100x30", "80x24"][..],
        ),
    ] {
        let message = error.to_string();
        for part in parts {
            assert!(message.contains(part), "falta «{part}» en: {message}");
        }
    }
    // Es un error de los de la biblioteca estándar.
    let boxed: Box<dyn std::error::Error> = Box::new(FrameError::PartialBase);
    assert!(boxed.to_string().starts_with("no se puede aplicar"));
}

// --- Parciales -------------------------------------------------------------

#[test]
fn aplicar_un_fotograma_completo_lo_sustituye_todo() {
    let mut frame = Frame::blank(size(4, 3));
    frame.apply(small_frame()).unwrap();
    assert_eq!(frame, small_frame());

    // También sobre uno parcial, y aunque cambie el tamaño.
    let mut frame = valid();
    frame.full = false;
    frame.rows.clear();
    frame.apply(big_frame()).unwrap();
    assert_eq!(frame, big_frame());
}

#[test]
fn aplicar_un_parcial_cambia_sus_filas_y_todo_lo_que_no_son_filas() {
    let mut frame = valid();
    let before = frame.clone();

    let mut row = FrameRow::blank(2, 4);
    row.cells[0] = Cell::narrow('z');
    row.wrapped = true;
    let update = Frame {
        size: size(4, 3),
        full: false,
        rows: vec![row.clone()],
        cursor: Cursor {
            x: 1,
            y: 2,
            visible: false,
            shape: CursorShape::Underline,
            blinking: true,
        },
        modes: Modes {
            alt_screen: true,
            ..Modes::default()
        },
        sync_held: true,
        title: "otro".to_owned(),
        top_line: 9,
        lines: LineBounds { first: 1, last: 11 },
    };
    frame.apply(update.clone()).unwrap();

    assert!(frame.full, "el resultado sigue siendo completo");
    assert_eq!(frame.rows[0], before.rows[0]);
    assert_eq!(frame.rows[1], before.rows[1]);
    assert_eq!(frame.rows[2], row);
    assert_eq!(frame.cursor, update.cursor);
    assert_eq!(frame.modes, update.modes);
    assert!(frame.sync_held);
    assert_eq!(frame.title, "otro");
    assert_eq!(frame.top_line, 9);
    assert_eq!(frame.lines, update.lines);
    frame.validate().unwrap();

    // Un parcial sin filas solo cambia lo demás.
    let rows = frame.rows.clone();
    let mut empty = update;
    empty.rows.clear();
    empty.title = "tercero".to_owned();
    frame.apply(empty).unwrap();
    assert_eq!(frame.rows, rows);
    assert_eq!(frame.title, "tercero");
}

#[test]
fn un_parcial_que_no_encaja_se_rechaza_sin_cambiar_nada() {
    let partial = |size: GridSize, y: u16| {
        let mut update = Frame::blank(size);
        update.full = false;
        update.rows = vec![FrameRow::blank(y, size.cols())];
        update.title = "no debe quedar".to_owned();
        update
    };

    // Sobre uno que no es completo.
    let mut base = valid();
    base.full = false;
    base.rows.truncate(1);
    let before = base.clone();
    assert_eq!(
        base.apply(partial(size(4, 3), 0)),
        Err(FrameError::PartialBase)
    );
    assert_eq!(base, before);

    // De otro tamaño.
    let mut base = valid();
    let before = base.clone();
    assert_eq!(
        base.apply(partial(size(5, 3), 0)),
        Err(FrameError::SizeMismatch {
            base: size(4, 3),
            update: size(5, 3),
        })
    );
    assert_eq!(base, before);

    // Con una fila que cae fuera, aunque las demás quepan.
    let mut update = partial(size(4, 3), 1);
    update.rows.push(FrameRow::blank(3, 4));
    assert_eq!(
        base.apply(update),
        Err(FrameError::RowOutOfGrid { y: 3, rows: 3 })
    );
    assert_eq!(base, before);
}

#[test]
fn sumar_parciales_da_lo_mismo_que_el_fotograma_completo() {
    // De un fotograma grande a otro, fila a fila y en desorden de envío: lo
    // que hace la vista con lo que le llega.
    let target = big_frame();
    let mut screen = Frame::blank(target.size);
    for step in 0..3u16 {
        let mut update = target.clone();
        update.full = false;
        update.rows.retain(|row| row.y % 3 == step);
        update.validate().unwrap();
        screen.apply(update).unwrap();
    }
    assert_eq!(screen, target);
}
