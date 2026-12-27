use tg_settings::MinContrast;
use tg_ui::contrast;
use tg_vt::{Cell, ColorScheme};

use super::*;

fn colors() -> Colors {
    Colors::new(Theme::for_scheme(ColorScheme::Dark))
}

/// Sin contraste mínimo, para que cada color salga como se pidió.
fn untouched() -> CellText {
    CellText::new(MinContrast::new(1.).unwrap())
}

fn spans(cells: Vec<Cell>) -> Spans {
    Spans::new(&row(cells), &colors(), &mut untouched())
}

fn row(cells: Vec<Cell>) -> FrameRow {
    FrameRow {
        cells,
        ..FrameRow::blank(0, 0)
    }
}

fn cells(text: &str, style: Cell) -> Vec<Cell> {
    text.chars().map(|ch| Cell { ch, ..style }).collect()
}

fn attrs(attrs: CellAttrs) -> Cell {
    Cell {
        attrs,
        ..Cell::BLANK
    }
}

/// Los tramos de texto, como «columna de cada celda» y texto.
fn texts(spans: &Spans) -> Vec<(Vec<u16>, &str)> {
    let columns = |text: &Text| text.cells.iter().map(|cell| cell.cols.start).collect();
    let texts = spans.texts.iter();
    texts.map(|text| (columns(text), &*text.text)).collect()
}

#[test]
fn una_fila_vacia_no_pinta_nada() {
    assert_eq!(spans(vec![Cell::BLANK; 80]), Spans::default());
}

#[test]
fn el_texto_igual_va_junto_y_los_espacios_no_cuentan() {
    let mut row = cells("ab   c", Cell::BLANK);
    row.extend(cells("de", attrs(CellAttrs::BOLD)));
    row.extend(cells("f", attrs(CellAttrs::ITALIC)));
    row.extend(cells("g", attrs(CellAttrs::BOLD | CellAttrs::ITALIC)));
    row.extend(cells(
        " h ",
        Cell {
            fg: Color::Indexed(1),
            ..Cell::BLANK
        },
    ));
    let spans = spans(row);

    assert_eq!(
        texts(&spans),
        [
            (vec![0, 1, 5], "abc"),
            (vec![6, 7], "de"),
            (vec![8], "f"),
            (vec![9], "g"),
            (vec![11], "h"),
        ]
    );
    let styles: Vec<_> = spans.texts.iter().map(|t| (t.bold, t.italic)).collect();
    assert_eq!(
        styles,
        [
            (false, false),
            (true, false),
            (false, true),
            (true, true),
            (false, false)
        ]
    );
    assert_eq!(spans.texts[4].color, colors().palette[1]);
    assert_eq!(spans.texts[0].cells[2].bytes, 2..3);
    assert_eq!(
        (spans.backgrounds, spans.lines, spans.shapes),
        Default::default()
    );
}

#[test]
fn cada_color_sale_de_donde_dice() {
    let colors = colors();
    let theme = Theme::for_scheme(ColorScheme::Dark);
    for (color, expected) in [
        (Color::Default, theme.terminal.text.into()),
        (Color::Indexed(1), theme.terminal.ansi[1].into()),
        (Color::Indexed(196), Rgb::new(255, 0, 0)),
        (Color::Rgb(1, 2, 3), Rgb::new(1, 2, 3)),
    ] {
        let cell = Cell {
            fg: color,
            ..Cell::narrow('x')
        };
        assert_eq!(spans(vec![cell]).texts[0].color, expected, "{color:?}");
    }
    for (color, expected) in [
        (Color::Indexed(4), theme.terminal.ansi[4].into()),
        (Color::Indexed(231), Rgb::new(255, 255, 255)),
        (Color::Rgb(9, 8, 7), Rgb::new(9, 8, 7)),
    ] {
        let cell = Cell {
            bg: color,
            ..Cell::BLANK
        };
        let [background] = &*spans(vec![cell]).backgrounds else {
            panic!("{color:?}");
        };
        assert_eq!(background.color, expected, "{color:?}");
    }
    // El del terminal ya está pintado debajo, lo pida como lo pida.
    let Rgb { r, g, b } = colors.background;
    for bg in [Color::Default, Color::Rgb(r, g, b)] {
        let cell = Cell { bg, ..Cell::BLANK };
        assert_eq!(spans(vec![cell]), Spans::default());
    }
}

#[test]
fn los_fondos_iguales_van_juntos() {
    let on = |bg| Cell { bg, ..Cell::BLANK };
    let (red, blue) = (on(Color::Indexed(1)), on(Color::Indexed(4)));
    let spans = spans(vec![red, red, blue, Cell::BLANK, blue, blue]);
    let cols: Vec<_> = spans.backgrounds.iter().map(|b| b.cols.clone()).collect();
    assert_eq!(cols, [0..2, 2..3, 4..6]);
}

#[test]
fn el_inverso_cambia_el_texto_por_el_fondo() {
    let colors = colors();
    let inverse = |fg, bg| Cell {
        fg,
        bg,
        attrs: CellAttrs::INVERSE,
        ..Cell::narrow('x')
    };
    let spans = spans(vec![
        inverse(Color::Default, Color::Default),
        inverse(Color::Indexed(1), Color::Indexed(2)),
    ]);
    let backgrounds: Vec<_> = spans.backgrounds.iter().map(|b| b.color).collect();
    assert_eq!(backgrounds, [colors.text, colors.palette[1]]);
    let texts: Vec<_> = spans.texts.iter().map(|t| t.color).collect();
    assert_eq!(texts, [colors.background, colors.palette[2]]);
}

#[test]
fn lo_oculto_solo_deja_su_fondo() {
    let hidden = Cell {
        bg: Color::Indexed(4),
        attrs: CellAttrs::INVISIBLE | CellAttrs::STRIKETHROUGH | CellAttrs::OVERLINE,
        underline: Underline::Single,
        ..Cell::narrow('x')
    };
    let spans = spans(vec![
        hidden,
        Cell {
            ch: '█', ..hidden
        },
    ]);
    assert_eq!(spans.backgrounds.len(), 1);
    assert_eq!(spans.backgrounds[0].cols, 0..2);
    assert_eq!((spans.texts, spans.lines, spans.shapes), Default::default());
}

/// Con el ajuste de serie: el texto normal llega a 4,5 y el atenuado a 3, los dos contra
/// el fondo de su celda y con el inverso ya hecho.
#[test]
fn el_texto_llega_al_contraste_minimo() {
    let colors = colors();
    let dark = |attrs| Cell {
        fg: Color::Rgb(60, 60, 60),
        attrs,
        ..Cell::narrow('x')
    };
    let color = |cell: Cell| {
        let mut contrast = CellText::new(MinContrast::default());
        Spans::new(&row(vec![cell]), &colors, &mut contrast).texts[0].color
    };
    let gray = Rgb::new(60, 60, 60);
    assert!(contrast(gray, colors.background) < 3.);

    let normal = contrast(color(dark(CellAttrs::NONE)), colors.background);
    assert!((4.5..5.).contains(&normal), "{normal}");
    let faint = contrast(color(dark(CellAttrs::FAINT)), colors.background);
    assert!((3. ..3.5).contains(&faint), "{faint}");
    let inverse = contrast(color(dark(CellAttrs::INVERSE)), gray);
    assert!(inverse >= 4.5, "{inverse}");

    // Atenuado y sin mínimo, se mezcla con el fondo.
    let faint = Cell {
        attrs: CellAttrs::FAINT,
        ..Cell::narrow('x')
    };
    let blended = spans(vec![faint]).texts[0].color;
    assert!(blended.r < colors.text.r && blended.r > colors.background.r);
    // También una forma.
    let shape = Cell { ch: '█', ..faint };
    assert_eq!(spans(vec![shape]).shapes[0].color, blended);

    // Y en inverso, con el fondo que se ve, que es el color del texto.
    let (light, dark) = (Rgb::new(200, 100, 50), Rgb::new(10, 20, 30));
    let both = Cell {
        fg: Color::Rgb(200, 100, 50),
        bg: Color::Rgb(10, 20, 30),
        attrs: CellAttrs::FAINT | CellAttrs::INVERSE,
        ..Cell::narrow('x')
    };
    let blended = spans(vec![both]).texts[0].color;
    assert_eq!(blended, untouched().color('x', dark, light, true));
    assert_ne!(blended, dark);
}

/// Una línea sin color propio lleva el del texto tal como se ve: con su contraste mínimo y
/// atenuado con él.
#[test]
fn las_lineas_van_del_color_que_se_ve() {
    let gray = Rgb::new(60, 60, 60);
    let red = Rgb::new(70, 0, 0);
    for faint in [CellAttrs::NONE, CellAttrs::FAINT] {
        let cell = Cell {
            fg: Color::Rgb(60, 60, 60),
            attrs: faint | CellAttrs::STRIKETHROUGH | CellAttrs::OVERLINE,
            underline: Underline::Single,
            ..Cell::narrow('x')
        };
        let own = Cell {
            underline_color: Color::Rgb(70, 0, 0),
            ..cell
        };
        let mut contrast = CellText::new(MinContrast::default());
        let spans = Spans::new(&row(vec![cell, own]), &colors(), &mut contrast);
        let text = spans.texts[0].color;
        assert_ne!(text, gray);
        let lines: Vec<_> = spans.lines.iter().map(|l| (l.kind, l.color)).collect();
        assert_eq!(
            lines,
            [
                (LineKind::Under(Underline::Single), text),
                (LineKind::Strike, text),
                (LineKind::Over, text),
                // El suyo, como lo pide el programa.
                (LineKind::Under(Underline::Single), red),
            ]
        );
    }
}

#[test]
fn las_lineas_con_su_color() {
    let colors = colors();
    let under = |underline, underline_color| Cell {
        fg: Color::Indexed(2),
        underline,
        underline_color,
        ..Cell::narrow('x')
    };
    for kind in [
        Underline::Single,
        Underline::Double,
        Underline::Curly,
        Underline::Dotted,
        Underline::Dashed,
    ] {
        let row = vec![
            under(kind, Color::Default),
            Cell {
                ch: ' ',
                ..under(kind, Color::Default)
            },
            under(kind, Color::Indexed(1)),
            Cell::narrow('x'),
        ];
        let line = |cols, color| Line {
            cols,
            kind: LineKind::Under(kind),
            color,
        };
        // Los espacios también van subrayados.
        assert_eq!(
            spans(row).lines,
            [line(0..2, colors.palette[2]), line(2..3, colors.palette[1])]
        );
    }

    let all = Cell {
        attrs: CellAttrs::STRIKETHROUGH | CellAttrs::OVERLINE,
        ..under(Underline::Single, Color::Indexed(1))
    };
    let (text, red) = (colors.palette[2], colors.palette[1]);
    let line = |kind, color| Line {
        cols: 0..3,
        kind,
        color,
    };
    assert_eq!(
        spans(vec![all; 3]).lines,
        [
            line(LineKind::Under(Underline::Single), red),
            line(LineKind::Strike, text),
            line(LineKind::Over, text),
        ]
    );
    // Dos seguidas de otra clase, aunque sean del mismo color, tampoco.
    let row = [Underline::Single, Underline::Dashed].map(|kind| under(kind, Color::Default));
    assert_eq!(spans(row.to_vec()).lines.len(), 2);
    // Dos celdas iguales con otra en medio no se juntan.
    assert_eq!(spans(vec![all, Cell::BLANK, all]).lines.len(), 6);
}

#[test]
fn los_anchos_ocupan_dos_columnas_y_su_segunda_mitad_no_se_pinta() {
    let wide = Cell {
        width: CellWidth::Wide,
        bg: Color::Indexed(4),
        underline: Underline::Single,
        ..Cell::narrow('漢')
    };
    // Aunque la segunda mitad diga otra cosa.
    let tail = Cell {
        width: CellWidth::SpacerTail,
        bg: Color::Indexed(1),
        ..Cell::narrow('?')
    };
    let spans = spans(vec![wide, tail, Cell::narrow('x')]);
    assert_eq!(spans.backgrounds.len(), 1);
    assert_eq!(spans.backgrounds[0].cols, 0..2);
    assert_eq!(spans.lines[0].cols, 0..2);
    let cols: Vec<_> = spans.texts[0]
        .cells
        .iter()
        .map(|c| c.cols.clone())
        .collect();
    assert_eq!((&*spans.texts[0].text, cols), ("漢x", vec![0..2, 2..3]));
}

/// Como un espacio: con su fondo y sus líneas.
#[test]
fn el_hueco_de_un_ancho_que_no_cabia_es_una_celda_vacia() {
    let head = Cell {
        width: CellWidth::SpacerHead,
        bg: Color::Indexed(1),
        attrs: CellAttrs::STRIKETHROUGH | CellAttrs::OVERLINE,
        underline: Underline::Single,
        ..Cell::narrow('?')
    };
    let spans = spans(vec![head, Cell::narrow('x')]);
    assert_eq!(spans.backgrounds[0].cols, 0..1);
    let lines: Vec<_> = spans
        .lines
        .iter()
        .map(|l| (l.cols.clone(), l.kind))
        .collect();
    let kinds = [
        LineKind::Under(Underline::Single),
        LineKind::Strike,
        LineKind::Over,
    ];
    assert_eq!(lines, kinds.map(|kind| (0..1, kind)));
    assert_eq!(texts(&spans), [(vec![1], "x")]);
}

#[test]
fn un_grafema_va_entero_en_su_celda() {
    let joined = Cell {
        grapheme: 1,
        width: CellWidth::Wide,
        ..Cell::narrow('👩')
    };
    let tail = Cell {
        width: CellWidth::SpacerTail,
        ..Cell::BLANK
    };
    let accent = Cell {
        grapheme: 2,
        ..Cell::narrow('e')
    };
    // Un cuadro con algo encima ya no es solo el cuadro.
    let boxed = Cell {
        grapheme: 3,
        ..Cell::narrow('─')
    };
    let graphemes = ["👩\u{200D}💻", "e\u{301}", "─\u{301}"].map(str::to_owned);
    let row = FrameRow {
        graphemes: graphemes.to_vec(),
        ..row(vec![joined, tail, accent, boxed, Cell::narrow('x')])
    };
    let spans = Spans::new(&row, &colors(), &mut untouched());
    let [text] = &*spans.texts else {
        panic!("{spans:?}");
    };
    let parts: Vec<_> = text
        .cells
        .iter()
        .map(|cell| (cell.cols.clone(), &text.text[cell.bytes.clone()]))
        .collect();
    assert_eq!(
        parts,
        [
            (0..2, &*graphemes[0]),
            (2..3, &*graphemes[1]),
            (3..4, &*graphemes[2]),
            (4..5, "x"),
        ]
    );
    assert_eq!(spans.shapes, []);
}

#[test]
fn las_cajas_y_los_bloques_son_formas_y_no_texto() {
    let red = Cell {
        fg: Color::Indexed(1),
        ..Cell::BLANK
    };
    let mut row = cells("╭──╮", Cell::BLANK);
    row.extend(cells("─╱▒", red));
    let spans = spans(row);
    let shapes: Vec<_> = spans
        .shapes
        .iter()
        .map(|s| (s.cols.clone(), s.ch))
        .collect();
    assert_eq!(
        shapes,
        [
            (0..1, '╭'),
            (1..3, '─'),
            (3..4, '╮'),
            (4..5, '─'),
            (6..7, '▒')
        ]
    );
    assert_eq!(spans.shapes[3].color, colors().palette[1]);
    // Las diagonales van con la letra.
    assert_eq!(texts(&spans), [(vec![5], "╱")]);
}

#[test]
fn un_caracter_de_control_no_llega_a_la_letra() {
    let row = ['\0', '\n', '\r', '\t', '\u{7F}', '\u{85}', 'x'].map(Cell::narrow);
    assert_eq!(texts(&spans(row.to_vec())), [(vec![6], "x")]);
}
