use tg_vt::{GridSize, LineBounds};

use super::*;

/// Un terminal de 24 filas con las líneas de `first` a `last` y `top` arriba.
fn frame(first: u64, last: u64, top: u64) -> Frame {
    let mut frame = Frame::blank(GridSize::new(80, 24).unwrap());
    frame.lines = LineBounds { first, last };
    frame.top_line = top;
    frame.validate().unwrap();
    frame
}

fn bar(first: u64, last: u64, top: u64) -> Scrollbar {
    Scrollbar::new(&frame(first, last, top), 400, 24).unwrap()
}

#[test]
fn sin_historial_no_hay_barra() {
    assert_eq!(Scrollbar::new(&frame(0, 23, 0), 400, 24), None);
    // Tampoco si ha empezado a contar en otro sitio.
    assert_eq!(Scrollbar::new(&frame(50, 73, 50), 400, 24), None);
    assert!(Scrollbar::new(&frame(0, 24, 1), 400, 24).is_some());
    assert!(Scrollbar::new(&frame(0, 24, 0), 400, 24).is_some());
    let mut alt = frame(0, 24, 1);
    alt.modes.alt_screen = true;
    assert_eq!(Scrollbar::new(&alt, 400, 24), None);
    assert_eq!(Scrollbar::new(&frame(0, 24, 1), 0, 24), None);
}

#[test]
fn el_tirador_dice_que_parte_se_ve_y_donde() {
    // Las líneas y la de arriba, y el tirador en una barra de 400 píxeles.
    for ((first, last, top), expected) in [
        // La mitad de las líneas: media barra.
        ((0, 47, 0), 0..200),
        ((0, 47, 24), 200..400),
        ((0, 47, 12), 100..300),
        ((1000, 1047, 1012), 100..300),
        // Con mucho historial no se queda en nada.
        ((0, 1_000_023, 0), 0..24),
        ((0, 1_000_023, 1_000_000), 376..400),
        ((0, 1_000_023, 500_000), 188..212),
        // Con una sola línea se nota.
        ((0, 24, 0), 0..384),
        ((0, 24, 1), 16..400),
    ] {
        let bar = bar(first, last, top);
        assert_eq!(bar.thumb(), expected, "{first} a {last}, en {top}");
    }
    // En una ventana más baja que el tirador más pequeño.
    let tiny = Scrollbar::new(&frame(0, 100, 0), 10, 24).unwrap();
    assert_eq!(tiny.thumb(), 0..10);
    assert_eq!(tiny.target(5, 5), Scroll::Bottom);
}

#[test]
fn arrastrar_lleva_a_la_linea_que_toca() {
    // 100 líneas de historial desde la 1000, y se ve la primera.
    let bar = bar(1000, 1123, 1000);
    assert_eq!(bar.thumb(), 0..77);
    let travel = 400 - 77;
    let grab = bar.grab(30);
    assert_eq!(grab, 30);
    for (y, expected) in [
        (30, Scroll::To(1000)),
        (i32::MIN, Scroll::To(1000)),
        (30 + travel / 2, Scroll::To(1050)),
        (30 + travel - 1, Scroll::To(1100)),
        // Solo al llegar abajo se queda con lo que escriba el programa.
        (30 + travel, Scroll::Bottom),
        (i32::MAX, Scroll::Bottom),
    ] {
        assert_eq!(bar.target(y, grab), expected, "{y}");
    }
}

#[test]
fn soltarla_donde_se_cogio_la_deja_donde_estaba() {
    for (last, height) in [(47, 400), (123, 400), (500, 317), (123, 30)] {
        for above in 0..last - 23 {
            let frame = frame(0, last, above);
            let bar = Scrollbar::new(&frame, height, 24).unwrap();
            let thumb = bar.thumb();
            let grab = bar.grab(thumb.start + 5);
            // Con más líneas que píxeles, varias caen en el mismo.
            let step = (last - 23).div_ceil(height as u64 - bar.thumb as u64);
            match bar.target(thumb.start + 5, grab) {
                Scroll::To(line) => assert!(line.abs_diff(above) <= step, "{above} {line}"),
                Scroll::Bottom => assert!(last - 23 - above <= step, "{above}"),
                other => panic!("{other:?}"),
            }
        }
    }
}

#[test]
fn pulsar_fuera_del_tirador_lo_pone_ahi_por_el_medio() {
    let bar = bar(0, 123, 0);
    let grab = bar.grab(200);
    assert_eq!(grab, 38);
    let Scroll::To(line) = bar.target(200, grab) else {
        panic!("no es una línea");
    };
    assert_eq!(line, 50);
}
