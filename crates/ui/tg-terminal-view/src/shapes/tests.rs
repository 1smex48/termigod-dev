use super::*;

/// 11 por 17, con trazos de 1: lo bastante grande para que se vea cada parte.
const TILE: Tile = Tile {
    width: 11,
    height: 17,
    stroke: 1,
};

fn rects(ch: char, tile: Tile) -> Vec<Rect> {
    match draw(ch, tile) {
        Some(Drawing::Rects { rects, .. }) => rects,
        other => panic!("{ch}: {other:?}"),
    }
}

/// La celda como texto, con una `#` en cada píxel pintado.
fn picture(ch: char, tile: Tile) -> Vec<String> {
    let mut pixels = vec![vec![' '; tile.width as usize]; tile.height as usize];
    for Rect { x, y } in rects(ch, tile) {
        assert!(x.start >= 0 && x.end <= tile.width, "{ch}: {x:?}");
        assert!(y.start >= 0 && y.end <= tile.height, "{ch}: {y:?}");
        assert!(
            x.start < x.end && y.start < y.end,
            "{ch}: vacío {x:?} {y:?}"
        );
        for row in &mut pixels[y.start as usize..y.end as usize] {
            row[x.start as usize..x.end as usize].fill('#');
        }
    }
    pixels.into_iter().map(String::from_iter).collect()
}

/// Solo el centro, que es donde se distinguen los cruces.
fn crossing(ch: char) -> Vec<String> {
    picture(ch, TILE)[5..12]
        .iter()
        .map(|row| row[2..9].to_owned())
        .collect()
}

#[test]
fn los_cruces() {
    let expected = [
        (
            '┼',
            [
                "   #   ", "   #   ", "   #   ", "#######", "   #   ", "   #   ", "   #   ",
            ],
        ),
        (
            '┌',
            [
                "       ", "       ", "       ", "   ####", "   #   ", "   #   ", "   #   ",
            ],
        ),
        (
            '╴',
            [
                "       ", "       ", "       ", "####   ", "       ", "       ", "       ",
            ],
        ),
        // Grueso y fino.
        (
            '┏',
            [
                "       ", "       ", "       ", "   ####", "   ####", "   ##  ", "   ##  ",
            ],
        ),
        (
            '┡',
            [
                "   ##  ", "   ##  ", "   ##  ", "   ####", "   ####", "   #   ", "   #   ",
            ],
        ),
        (
            '╼',
            [
                "       ", "       ", "       ", "#######", "   ####", "       ", "       ",
            ],
        ),
        // Doble con doble: los trazos se abren para dejar pasar cada brazo.
        (
            '╔',
            [
                "       ", "       ", "  #####", "  #    ", "  # ###", "  # #  ", "  # #  ",
            ],
        ),
        (
            '╝',
            [
                "  # #  ", "  # #  ", "### #  ", "    #  ", "#####  ", "       ", "       ",
            ],
        ),
        (
            '╠',
            [
                "  # #  ", "  # #  ", "  # ###", "  #    ", "  # ###", "  # #  ", "  # #  ",
            ],
        ),
        (
            '╦',
            [
                "       ", "       ", "#######", "       ", "### ###", "  # #  ", "  # #  ",
            ],
        ),
        (
            '╬',
            [
                "  # #  ", "  # #  ", "### ###", "       ", "### ###", "  # #  ", "  # #  ",
            ],
        ),
        // Doble con sencillo: el sencillo se queda en el borde, o pasa de lado a lado.
        (
            '╟',
            [
                "  # #  ", "  # #  ", "  # #  ", "  # ###", "  # #  ", "  # #  ", "  # #  ",
            ],
        ),
        (
            '╢',
            [
                "  # #  ", "  # #  ", "  # #  ", "### #  ", "  # #  ", "  # #  ", "  # #  ",
            ],
        ),
        (
            '╫',
            [
                "  # #  ", "  # #  ", "  # #  ", "#######", "  # #  ", "  # #  ", "  # #  ",
            ],
        ),
        (
            '╤',
            [
                "       ", "       ", "#######", "       ", "#######", "   #   ", "   #   ",
            ],
        ),
        (
            '╧',
            [
                "   #   ", "   #   ", "#######", "       ", "#######", "       ", "       ",
            ],
        ),
        (
            '╪',
            [
                "   #   ", "   #   ", "#######", "   #   ", "#######", "   #   ", "   #   ",
            ],
        ),
        (
            '╞',
            [
                "   #   ", "   #   ", "   ####", "   #   ", "   ####", "   #   ", "   #   ",
            ],
        ),
        (
            '╒',
            [
                "       ", "       ", "   ####", "   #   ", "   ####", "   #   ", "   #   ",
            ],
        ),
        (
            '╖',
            [
                "       ", "       ", "       ", "#####  ", "  # #  ", "  # #  ", "  # #  ",
            ],
        ),
        (
            '╙',
            [
                "  # #  ", "  # #  ", "  # #  ", "  #####", "       ", "       ", "       ",
            ],
        ),
    ];
    for (ch, picture) in expected {
        let drawn = crossing(ch);
        assert_eq!(drawn, picture, "{ch}\n{}", drawn.join("\n"));
    }
}

/// Una celda pegada a otra no deja rendija: el brazo llega al borde, y el que sale de la
/// de al lado con el mismo peso empieza en los mismos píxeles.
#[test]
fn los_brazos_llegan_al_borde_y_encajan() {
    for tile in [
        TILE,
        Tile {
            width: 8,
            height: 17,
            stroke: 1,
        },
        Tile {
            width: 13,
            height: 25,
            stroke: 2,
        },
        Tile {
            width: 16,
            height: 34,
            stroke: 2,
        },
        Tile {
            width: 25,
            height: 50,
            stroke: 3,
        },
    ] {
        let edge = |ch: char, side: usize| -> String {
            let picture = picture(ch, tile);
            match side {
                0 => picture[0].clone(),
                1 => picture.iter().map(|row| &row[row.len() - 1..]).collect(),
                2 => picture[picture.len() - 1].clone(),
                _ => picture.iter().map(|row| &row[..1]).collect(),
            }
        };
        // Las rectas enteras dicen qué píxeles toca cada peso.
        let straight = [[' ', '│', '┃', '║'], [' ', '─', '━', '═']];
        for code in 0x2500..=0x257F_u32 {
            let ch = char::from_u32(code).unwrap();
            let arms = ARMS[code as usize - 0x2500];
            for side in 0..4 {
                let weight = usize::from(arms >> (12 - 4 * side) & 0xF);
                if arms == 0 {
                    continue;
                }
                let touches = edge(ch, side);
                if weight == 0 {
                    assert!(touches.trim().is_empty(), "{ch} toca el lado {side}");
                } else {
                    let same = straight[side % 2][weight];
                    assert_eq!(touches, edge(same, side), "{ch}, lado {side}, {tile:?}");
                }
            }
        }
    }
}

/// Las celdas más pequeñas que salen de un ajuste: 6 y 7 puntos de letra al 100 %, con
/// Consolas y con Cascadia Mono.
fn smallest() -> impl Iterator<Item = Tile> {
    [(3, 7), (4, 7), (4, 8)].into_iter().map(|cell| Tile {
        width: cell.0,
        height: cell.1,
        stroke: 1,
    })
}

#[test]
fn todos_los_que_se_dibujan_dibujan_algo_y_los_demas_van_con_la_letra() {
    for code in 0x24F0..0x25B0_u32 {
        let ch = char::from_u32(code).unwrap();
        for tile in [TILE].into_iter().chain(smallest()) {
            let drawn = draw(ch, tile);
            assert_eq!(drawn.is_some(), is_drawn(ch), "U+{code:04X}");
            if let Some(Drawing::Rects { rects, .. }) = drawn {
                let area: usize = rects.iter().map(|Rect { x, y }| x.len() * y.len()).sum();
                assert!(area > 0, "U+{code:04X} no dibuja nada en {tile:?}");
            }
        }
    }
    assert!(!is_drawn('╱') && !is_drawn('╲') && !is_drawn('╳'));
}

#[test]
fn los_bloques() {
    let tile = Tile {
        width: 8,
        height: 16,
        stroke: 1,
    };
    let area = |ch| picture(ch, tile).concat().matches('#').count();
    let rows = |ch| -> Vec<usize> {
        let picture = picture(ch, tile);
        let painted = (0..16).filter(|&y| picture[y].contains('#'));
        painted.collect()
    };
    assert_eq!(area('█'), 128);
    assert_eq!(rows('▀'), (0..8).collect::<Vec<_>>());
    assert_eq!(rows('▄'), (8..16).collect::<Vec<_>>());
    assert_eq!(rows('▁'), [14, 15]);
    assert_eq!(rows('▔'), [0, 1]);
    assert_eq!(picture('▏', tile)[0], "#       ");
    assert_eq!(picture('▉', tile)[0], "####### ");
    assert_eq!(picture('▌', tile)[0], "####    ");
    assert_eq!(picture('▐', tile)[0], "    ####");
    assert_eq!(picture('▕', tile)[0], "       #");

    // Los cuadrantes: qué se pinta arriba y qué abajo.
    for (ch, upper, lower) in [
        ('▖', "        ", "####    "),
        ('▗', "        ", "    ####"),
        ('▘', "####    ", "        "),
        ('▙', "####    ", "########"),
        ('▚', "####    ", "    ####"),
        ('▛', "########", "####    "),
        ('▜', "########", "    ####"),
        ('▝', "    ####", "        "),
        ('▞', "    ####", "####    "),
        ('▟', "    ####", "########"),
    ] {
        let picture = picture(ch, tile);
        assert_eq!((&*picture[3], &*picture[12]), (upper, lower), "{ch}");
    }

    // Dos que se reparten la celda no se pisan ni dejan hueco, tampoco si no es par.
    for (one, other) in [('▀', '▄'), ('▌', '▐'), ('▚', '▞')] {
        let both: usize = [one, other]
            .map(|ch| picture(ch, TILE).concat().matches('#').count())
            .iter()
            .sum();
        assert_eq!(both, 11 * 17, "{one} y {other}");
    }
}

#[test]
fn los_sombreados_y_las_esquinas() {
    for (ch, expected) in [('░', 0.25), ('▒', 0.5), ('▓', 0.75), ('█', 1.)] {
        let Some(Drawing::Rects { rects, opacity }) = draw(ch, TILE) else {
            panic!("{ch}");
        };
        assert_eq!((rects.len(), opacity), (1, expected), "{ch}");
        assert_eq!((&rects[0].x, &rects[0].y), (&(0..11), &(0..17)), "{ch}");
    }
    for (ch, right, down) in [
        ('╭', true, true),
        ('╮', false, true),
        ('╯', false, false),
        ('╰', true, false),
    ] {
        assert_eq!(
            draw(ch, TILE),
            Some(Drawing::Corner(Corner { right, down }))
        );
    }
}

#[test]
fn las_rayas_repiten_el_mismo_hueco() {
    let tile = Tile {
        width: 12,
        height: 24,
        stroke: 1,
    };
    for (ch, row) in [
        ('╌', "####  ####  "),
        ('┄', "### ### ### "),
        ('┈', "## ## ## ## "),
    ] {
        assert_eq!(picture(ch, tile)[11], row, "{ch}");
    }
    for (ch, dashes) in [('╎', 2), ('┆', 3), ('┊', 4)] {
        let column: String = picture(ch, tile).iter().map(|row| &row[5..6]).collect();
        assert_eq!(column.split_whitespace().count(), dashes, "{ch}");
    }
    // Las gruesas, el doble de anchas.
    for (light, heavy) in [
        ('╌', '╍'),
        ('┄', '┅'),
        ('┈', '┉'),
        ('╎', '╏'),
        ('┆', '┇'),
        ('┊', '┋'),
    ] {
        let area = |ch| picture(ch, tile).concat().matches('#').count();
        assert_eq!(area(heavy), area(light) * 2, "{heavy}");
    }
}

/// Un octavo de menos de medio píxel se ve igual, en el lado de la celda que toca.
#[test]
fn ningun_bloque_se_queda_en_nada() {
    for tile in smallest() {
        for code in 0x2580..=0x259F_u32 {
            let ch = char::from_u32(code).unwrap();
            // Comprueba que cada pieza tiene algo y no se sale.
            picture(ch, tile);
        }
        let row = |ch| picture(ch, tile)[0].clone();
        let width = tile.width as usize;
        assert_eq!(row('▏'), format!("{:<width$}", '#'), "{tile:?}");
        assert_eq!(row('▕'), format!("{:>width$}", '#'), "{tile:?}");
    }
}

/// Cada octavo, en el píxel más cercano.
#[test]
fn los_octavos_se_redondean() {
    let tops: Vec<_> = ('▁'..='█').map(|ch| rects(ch, TILE)[0].y.start).collect();
    // 14,875; 12,75; 10,625; 8,5; 6,375; 4,25; 2,125 y 0.
    assert_eq!(tops, [15, 13, 11, 9, 6, 4, 2, 0]);
}
