use gpui::{point, px};

use super::*;

const SCALES: [f32; 6] = [1., 1.25, 1.5, 1.75, 2., 3.];

fn area(scale: f32) -> Area {
    Area {
        origin: point(13, 7),
        width: 11,
        height: 21,
        size: GridSize::new(80, 24).unwrap(),
        scale,
    }
}

/// Un punto que está en ese píxel del dispositivo, como lo da GPUI.
fn device(scale: f32, x: i32, y: i32) -> Point<Pixels> {
    point(px(x as f32 / scale), px(y as f32 / scale))
}

#[test]
fn cada_pixel_cae_en_su_celda() {
    // Con estas escalas, una celda no mide un número entero de píxeles de GPUI.
    for scale in SCALES {
        let area = area(scale);
        for x in 0..80 * 11 {
            let spot = area.spot(device(scale, 13 + x, 7));
            assert_eq!(i32::from(spot.col), x / 11, "x {x} a {scale}");
            // El borde cambia en la mitad de la celda: con 11 píxeles, del 6 en adelante.
            assert_eq!(i32::from(spot.edge), (2 * x + 11) / 22, "x {x} a {scale}");
            assert!(spot.inside, "x {x} a {scale}");
        }
        for y in 0..24 * 21 {
            let spot = area.spot(device(scale, 13, 7 + y));
            assert_eq!(i32::from(spot.row), y / 21, "y {y} a {scale}");
            assert_eq!(spot.beyond, 0, "y {y} a {scale}");
            assert!(spot.inside, "y {y} a {scale}");
        }
    }
}

#[test]
fn por_fuera_es_la_celda_mas_cercana() {
    for scale in SCALES {
        let area = area(scale);
        let (right, bottom) = (13 + 80 * 11, 7 + 24 * 21);
        // El punto; la celda, el borde y las filas que se ha pasado.
        for ((x, y), cell, edge, beyond) in [
            ((12, 7), (0, 0), 0, 0),
            ((0, 7), (0, 0), 0, 0),
            ((-500, 7), (0, 0), 0, 0),
            ((right, 7), (79, 0), 80, 0),
            ((right + 9000, 7), (79, 0), 80, 0),
            ((13, 6), (0, 0), 0, -1),
            ((13, 7 - 21), (0, 0), 0, -1),
            ((13, 7 - 22), (0, 0), 0, -2),
            ((13, bottom), (0, 23), 0, 1),
            ((13, bottom + 20), (0, 23), 0, 1),
            ((13, bottom + 21), (0, 23), 0, 2),
            ((-5, bottom + 210), (0, 23), 0, 11),
        ] {
            let spot = area.spot(device(scale, x, y));
            assert_eq!((spot.col, spot.row), cell, "{x}, {y} a {scale}");
            assert_eq!(spot.edge, edge, "{x}, {y} a {scale}");
            assert_eq!(spot.beyond, beyond, "{x}, {y} a {scale}");
            assert!(!spot.inside, "{x}, {y} a {scale}");
        }
    }
    let far = area(1.).spot(point(px(f32::MAX), px(f32::MIN)));
    assert_eq!((far.col, far.row, far.edge), (79, 0, 80));
}

#[test]
fn un_punto_entre_dos_pixeles_es_del_que_lo_contiene() {
    let area = area(1.);
    for (x, col) in [(13.4, 0), (23.98, 0), (24., 1), (24.5, 1), (34.9, 1)] {
        assert_eq!(area.spot(point(px(x), px(7.))).col, col, "{x}");
    }
}

const LINE: Pixels = px(16.8);

fn lines(x: f32, y: f32) -> ScrollDelta {
    ScrollDelta::Lines(point(x, y))
}

fn pixels(y: f32) -> ScrollDelta {
    ScrollDelta::Pixels(point(px(0.), px(y)))
}

fn turn(wheel: &mut Wheel, whose: Turned, delta: ScrollDelta) -> i64 {
    wheel.turn(whose, delta, false, LINE, 24).y
}

#[test]
fn los_pixeles_se_suman_hasta_una_linea() {
    // En cualquier número de trozos salen las mismas líneas, ni una más ni una menos.
    for whose in [Turned::Program, Turned::Arrows, Turned::History] {
        for pieces in [1, 2, 3, 7, 16, 17, 100, 333, 1000] {
            for up in [1., -1.] {
                let mut wheel = Wheel::default();
                let piece = pixels(up * 16.8 * 10. / pieces as f32);
                let turned: i64 = (0..pieces).map(|_| turn(&mut wheel, whose, piece)).sum();
                assert_eq!(turned, -10 * up as i64, "{whose:?} en {pieces}");
            }
        }
    }
}

#[test]
fn lo_que_sobra_no_se_pierde_al_cambiar_de_sentido() {
    let mut wheel = Wheel::default();
    // Las líneas que llegan, y las que salen en cada paso.
    for (given, expected) in [
        (0.9, 0),
        (0.2, 1),
        (-0.2, 0),
        (-0.8, 0),
        (-0.1, -1),
        (2.5, 2),
        (0.5, 1),
    ] {
        let turned = turn(&mut wheel, Turned::History, lines(0., -given));
        assert_eq!(turned, expected, "{given}");
    }
}

#[test]
fn una_muesca_son_tres_lineas_y_un_solo_aviso() {
    // Lo que da la rueda; las líneas del historial, y los avisos al programa.
    for (given, history, program) in [
        (3., -3, -1),
        (-3., 3, 1),
        // Dos muescas que el sistema ha juntado.
        (6., -6, -2),
        // Con otro ajuste de Windows, nunca menos de uno.
        (1., -1, -1),
        (-1., 1, 1),
        (10., -10, -3),
        // Muchas de golpe son todas esas, aunque no quepan en la pantalla.
        (90., -90, -30),
        // Y con el de una página por muesca.
        (u32::MAX as f32, -24, -1),
        (u32::MAX as f32 * -2., 48, 2),
    ] {
        let wheel = || Wheel::default();
        let turned = turn(&mut wheel(), Turned::History, lines(0., given));
        assert_eq!(turned, history, "{given}");
        let turned = turn(&mut wheel(), Turned::Arrows, lines(0., given));
        assert_eq!(turned, history, "{given}");
        let turned = turn(&mut wheel(), Turned::Program, lines(0., given));
        assert_eq!(turned, program, "{given}");
    }
}

/// Una rueda fina da trozos de muesca, también con ese ajuste.
#[test]
fn una_pagina_a_trozos_es_una_pagina() {
    for (whose, expected) in [(Turned::History, -24), (Turned::Program, -1)] {
        let mut wheel = Wheel::default();
        let piece = lines(0., u32::MAX as f32 / 120.);
        let turned: i64 = (0..120).map(|_| turn(&mut wheel, whose, piece)).sum();
        assert_eq!(turned, expected, "{whose:?}");
    }
}

/// En trozos también es una muesca: las mismas líneas y un solo aviso.
#[test]
fn una_muesca_a_trozos_es_una_muesca() {
    for (pieces, program) in [
        (1, 2),
        (2, 2),
        (4, 2),
        (5, 2),
        (8, 2),
        (16, 2),
        (24, 2),
        (120, 2),
        // Una línea justa puede ser una muesca entera, con otro ajuste.
        (3, 6),
    ] {
        for up in [1., -1.] {
            for (whose, expected) in [(Turned::History, 6), (Turned::Program, program)] {
                let mut wheel = Wheel::default();
                let piece = lines(0., up * 3. / pieces as f32);
                let turns = (0..2 * pieces).map(|_| turn(&mut wheel, whose, piece));
                let turned: i64 = turns.sum();
                assert_eq!(turned, -expected * up as i64, "{whose:?} en {pieces}");
            }
        }
    }
}

#[test]
fn con_mayus_la_rueda_llega_de_lado() {
    let mut wheel = Wheel::default();
    let mut turned = |x, y, shift| {
        let turned = wheel.turn(Turned::History, lines(x, y), shift, LINE, 24);
        (turned.x, turned.y)
    };
    assert_eq!(turned(3., 0., true), (0, -3));
    assert_eq!(turned(-3., 0., true), (0, 3));
    // macOS y Wayland la dan como siempre.
    assert_eq!(turned(0., 3., true), (0, -3));
    assert_eq!(turned(3., 0., false), (-3, 0));
}

#[test]
fn lo_que_faltaba_no_pasa_a_otro() {
    let mut wheel = Wheel::default();
    assert_eq!(turn(&mut wheel, Turned::History, lines(0., -0.9)), 0);
    assert_eq!(turn(&mut wheel, Turned::Arrows, lines(0., -0.9)), 0);
    assert_eq!(turn(&mut wheel, Turned::Arrows, lines(0., -0.1)), 1);
}

#[test]
fn cada_programa_recibe_lo_que_pide() {
    use MouseButton::Left;
    use MouseEventKind::{Move, Press, Release, Wheel};
    use tg_vt::WheelDirection::Up;
    let all = [
        Press(Left),
        Release(Left),
        Wheel(Up),
        Move(Some(Left)),
        Move(None),
    ];
    for (tracking, expected) in [
        (MouseTracking::Off, [false; 5]),
        (MouseTracking::X10, [true, false, false, false, false]),
        (MouseTracking::Normal, [true, true, true, false, false]),
        (MouseTracking::Button, [true, true, true, true, false]),
        (MouseTracking::Any, [true; 5]),
    ] {
        let wanted = all.map(|kind| wants(tracking, kind));
        assert_eq!(wanted, expected, "{tracking:?}");
    }
}
