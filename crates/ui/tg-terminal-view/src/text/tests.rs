use std::sync::Arc;

use gpui::{TextSystem, px};

use super::*;
use crate::testing::{FALLBACK, Fonts, INSTALLED};

fn metrics(font_size: f32) -> (Metrics, WindowTextSystem) {
    let system = Arc::new(TextSystem::new(Arc::new(Fonts::default())));
    let text = WindowTextSystem::new(system);
    let metrics = Metrics::new(&text, INSTALLED[0], INSTALLED[1].into(), px(font_size), 1.);
    (metrics, text)
}

const PLAIN: Style = Style {
    bold: false,
    italic: false,
    wide: false,
};

#[test]
fn cada_celda_distinta_se_pide_una_vez() {
    let (metrics, text) = metrics(14.);
    let mut letters = Letters::default();
    for _ in 0..3 {
        let [glyph] = *letters.get("a", PLAIN, &metrics, &text) else {
            panic!("no es un glifo");
        };
        let font = Fonts::face(glyph.font);
        assert_eq!((glyph.id, font), (GlyphId(u32::from('a')), FontId(0)));
    }
    assert_eq!(letters.count, 1);

    // Con otro estilo es otra celda.
    let styles = [
        Style {
            bold: true,
            ..PLAIN
        },
        Style {
            italic: true,
            ..PLAIN
        },
        Style {
            wide: true,
            ..PLAIN
        },
    ];
    let glyphs = styles.map(|style| letters.get("a", style, &metrics, &text)[0]);
    assert_eq!(glyphs.map(|glyph| Fonts::face(glyph.font).0), [1, 2, 0]);
    // En dos columnas de 8 va en el centro.
    assert!((glyphs[2].x - px((16. - 8.4) / 2.)).abs() < px(0.01));
    assert_eq!(letters.count, 4);
}

#[test]
fn lo_guardado_tiene_un_tope() {
    let (metrics, text) = metrics(14.);
    let mut letters = Letters::default();
    for number in 0..Letters::LIMIT + 10 {
        let written = number.to_string();
        let glyphs = letters.get(&written, PLAIN, &metrics, &text);
        assert_eq!(glyphs.len(), written.len());
    }
    let known: usize = letters.known.iter().map(HashMap::len).sum();
    assert_eq!((known, letters.count), (10, 10));
}

/// Lo que sale de otra fuente y no cabe se encoge hasta que cabe; la letra propia, no.
#[test]
fn lo_ajeno_que_no_cabe_se_encoge() {
    let (metrics, text) = metrics(14.);
    let mut letters = Letters::default();
    let mut size = |written, style| {
        let [glyph] = *letters.get(written, style, &metrics, &text) else {
            panic!("no es un glifo");
        };
        assert!(glyph.x >= Pixels::ZERO);
        f32::from(glyph.size)
    };
    let close = |one: f32, other: f32| (one - other).abs() < 0.01;
    // `⏺` mide 1,5 veces su tamaño y tiene 8 píxeles; el emoji, 1,3 y tiene 16.
    assert!(close(size("⏺", PLAIN), 8. / 1.5));
    assert!(close(
        size(
            "👩",
            Style {
                wide: true,
                ..PLAIN
            }
        ),
        16. / 1.3
    ));
    // Mide 8,4 y su celda, 8.
    assert!(close(size("a", PLAIN), 14.));
    // Cabe.
    assert!(close(size("·", PLAIN), 14.));
}

/// Al encoger, las piezas de la celda se juntan lo mismo que menguan.
#[test]
fn lo_que_se_encoge_se_encoge_entero() {
    let (metrics, text) = metrics(14.);
    let mut letters = Letters::default();
    let glyphs = letters.get("⏺\u{301}", PLAIN, &metrics, &text);
    let [dot, accent] = glyphs else {
        panic!("{glyphs:?}");
    };
    // `⏺` avanza 21 y tiene 8. El acento vuelve 7 y sube 2.
    let scale = 8. / 21.;
    let baseline = metrics.baseline as f32;
    for (glyph, x, y) in [(dot, 0., 0.), (accent, 21. - 7., -2.)] {
        let at = [glyph.x, glyph.y, glyph.size].map(f32::from);
        let expected = [x * scale, baseline + y * scale, 14. * scale];
        let close = at.iter().zip(expected).all(|(a, b)| (a - b).abs() < 0.01);
        assert!(close, "{at:?} y no {expected:?}");
    }
}

/// Si otra parte de la app pide la misma familia, por ejemplo un editor, GPUI cambia el
/// número con el que salen sus letras. Siguen siendo las propias.
#[test]
fn la_letra_propia_no_se_encoge_aunque_otro_pida_su_familia() {
    let (metrics, text) = metrics(14.);
    let bold = Style {
        bold: true,
        ..PLAIN
    };
    let wide = Style { wide: true, ..bold };
    let upper = INSTALLED[0].to_uppercase();
    let mut letters = Letters::default();
    // En Windows la rejilla ya ha pedido la suya de dos formas.
    let first = letters.get("z", PLAIN, &metrics, &text)[0].font.0;
    // Cada vez con letras que no se han pedido, que las demás ya se saben.
    for (again, family, letter) in [
        (0, None, "a"),
        (1, Some(INSTALLED[0]), "b"),
        (2, Some(&*upper), "c"),
    ] {
        if let Some(family) = family {
            text.resolve_font(&gpui::font(family.to_owned()));
        }
        for (written, style) in [
            (letter.to_owned(), PLAIN),
            // Más ancha que su sitio también en la fuente.
            (format!("→→{letter}"), PLAIN),
            // GPUI no sabe de qué familia es una variante que nadie ha pedido así: se nota
            // que es la propia en que mide lo que ella.
            (letter.to_owned(), bold),
            (letter.repeat(2), wide),
        ] {
            let glyph = letters.get(&written, style, &metrics, &text)[0];
            let number = first + 1000 * again + usize::from(style.bold);
            assert_eq!(glyph.font, FontId(number), "{written}");
            assert_eq!(glyph.size, px(14.), "{written}, {again}, {style:?}");
        }
    }
}

/// Un acento que no está en la fuente no encoge la letra que lo lleva.
#[test]
fn un_acento_ajeno_no_encoge_su_letra() {
    let (metrics, text) = metrics(14.);
    let mut letters = Letters::default();
    let glyphs = letters.get("a\u{323}", PLAIN, &metrics, &text);
    let parts: Vec<_> = glyphs
        .iter()
        .map(|glyph| (Fonts::face(glyph.font), glyph.size))
        .collect();
    assert_eq!(parts, [(FontId(0), px(14.)), (FALLBACK, px(14.))]);
}

/// Un acento sobre un carácter que no está en la fuente: son dos fuentes en una celda.
#[test]
fn una_celda_puede_llevar_letras_de_dos_fuentes() {
    let (metrics, text) = metrics(14.);
    let mut letters = Letters::default();
    let glyphs = letters.get("·\u{301}", PLAIN, &metrics, &text);
    let fonts: Vec<_> = glyphs.iter().map(|glyph| Fonts::face(glyph.font)).collect();
    assert_eq!(fonts, [FALLBACK, FontId(0)]);
}

/// Con las letras de Windows de verdad y con la que viene con la app: un símbolo de una columna
/// sale del color del texto, y no el emoji de colores encogido.
#[cfg(windows)]
#[test]
fn un_simbolo_de_una_columna_no_es_un_emoji() {
    let text = crate::testing::text_with_lilex();
    for family in ["Consolas", "Lilex"] {
        let metrics = Metrics::new(&text, family, "no existe".into(), px(14.), 1.);
        let mut letters = Letters::default();
        let mut look = |written: &str, bold, wide| {
            let style = Style {
                bold,
                wide,
                ..PLAIN
            };
            let [glyph] = *letters.get(written, style, &metrics, &text) else {
                panic!("«{written}» no es un glifo");
            };
            (glyph.emoji, metrics.has_font(glyph.font, &text))
        };
        for bold in [false, true] {
            for written in ["✔", "⚠", "⏺", "✻", "⎿", "❯", "☐"] {
                let found = look(written, bold, false);
                assert_eq!(found, (false, false), "{written}, {family}");
            }
            for written in ["✅", "😀"] {
                let found = look(written, bold, true);
                assert_eq!(found, (true, false), "{written}, {family}");
            }
            // Lo que tiene la letra sigue saliendo de ella.
            for written in ["a", "ñ", "─", "●", "→"] {
                let found = look(written, bold, false);
                assert_eq!(found, (false, true), "{written}, {family}");
            }
        }
    }
}
