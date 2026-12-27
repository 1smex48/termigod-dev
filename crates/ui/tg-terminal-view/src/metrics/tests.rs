use std::sync::Arc;

use gpui::{px, size};

use super::*;
use crate::testing::{Fonts, INSTALLED};

/// Las medidas con una letra de mentira, que mide 0,6 veces su tamaño.
fn metrics(family: &str, font_size: f32, scale: f32) -> Metrics {
    let system = TextSystem::new(Arc::new(Fonts::default()));
    let text = WindowTextSystem::new(Arc::new(system));
    Metrics::new(&text, family, INSTALLED[1].into(), px(font_size), scale)
}

#[test]
fn la_celda_mide_pixeles_enteros() {
    // 14 × 0,6 = 8,4 de ancho y 14 × 1,2 = 16,8 de alto, por lo que aumente la pantalla.
    for (font_size, scale, cell, stroke) in [
        (14., 1., (8, 17), 1),
        (14., 1.25, (11, 21), 1),
        (14., 1.5, (13, 25), 2),
        (14., 2., (17, 34), 2),
        (28., 1., (17, 34), 2),
        (6., 1., (4, 7), 1),
        (72., 3., (130, 259), 15),
    ] {
        let metrics = metrics(INSTALLED[0], font_size, scale);
        let tile = metrics.tile;
        let measured = ((tile.width, tile.height), tile.stroke);
        assert_eq!(measured, (cell, stroke), "{font_size} a {scale}");

        // Las líneas no se salen de la celda ni se pisan.
        assert!(metrics.underline + stroke <= tile.height, "{metrics:?}");
        assert!(metrics.underline >= metrics.baseline, "{metrics:?}");
        assert!(0 < metrics.strike && metrics.strike + stroke < metrics.baseline);
    }
    let metrics = metrics(INSTALLED[0], 14., 1.5);
    assert_eq!((metrics.cursor, metrics.cursor_border), (3, 2));
    assert_eq!(metrics.pixels(3), px(2.));
}

#[test]
fn cuantas_celdas_caben() {
    let fits = |metrics: &Metrics, width: f32, height: f32| {
        let (grid, cell) = metrics.grid(size(px(width), px(height)))?;
        Some((grid.cols(), grid.rows(), cell.width(), cell.height()))
    };
    let one = metrics(INSTALLED[0], 14., 1.);
    assert_eq!(fits(&one, 640., 408.), Some((80, 24, 8, 17)));
    // Un píxel menos es una menos, y lo que falta por un redondeo, no.
    assert_eq!(fits(&one, 639., 407.), Some((79, 23, 8, 17)));
    assert_eq!(fits(&one, 639.999, 407.999), Some((80, 24, 8, 17)));
    assert_eq!(fits(&one, 8., 17.), Some((1, 1, 8, 17)));
    for (width, height) in [(7., 400.), (400., 16.), (0., 0.), (-10., -10.)] {
        assert_eq!(fits(&one, width, height), None, "{width} por {height}");
    }
    assert_eq!(fits(&one, 1e9, 17.), Some((u16::MAX, 1, 8, 17)));

    // La celda se cuenta en píxeles de la pantalla.
    let bigger = metrics(INSTALLED[0], 14., 1.5);
    assert_eq!(fits(&bigger, 640., 408.), Some((73, 24, 13, 25)));
}

#[test]
fn si_la_letra_no_esta_se_usa_la_otra() {
    for (family, expected) in [
        (INSTALLED[0], INSTALLED[0]),
        ("Lilex", INSTALLED[1]),
        // GPUI la tiene en su lista para cuando falta otra.
        ("Arial", "Arial"),
    ] {
        let metrics = metrics(family, 14., 1.);
        for (bold, italic) in [(false, false), (true, false), (false, true), (true, true)] {
            for wide in [false, true] {
                let font = metrics.font(bold, italic, wide);
                assert_eq!(font.family, expected, "{family}");
                assert_eq!(font.weight == FontWeight::BOLD, bold);
                assert_eq!(font.style == FontStyle::Italic, italic);
                assert_eq!(font.features.is_calt_enabled(), Some(false));
                assert_eq!(font.fallbacks, tg_ui::terminal_fallbacks(wide));
            }
        }
    }
}
