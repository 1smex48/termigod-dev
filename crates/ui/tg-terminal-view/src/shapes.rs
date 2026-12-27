//! Los caracteres de cajas y bloques (U+2500 a U+259F), dibujados a la medida de la
//! celda.
//!
//! Con la letra saldrían rendijas: una celda mide 1,2 veces el tamaño de la letra, y
//! cada letra decide hasta dónde llegan sus trazos. Aquí llegan siempre al borde, y las
//! medidas son píxeles enteros del dispositivo, iguales en todas las celdas.
//!
//! Las tres diagonales (U+2571 a U+2573) se quedan con la letra.

use std::ops::Range;

/// La celda en la que se dibuja, en píxeles del dispositivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Tile {
    pub width: i32,
    pub height: i32,
    /// El grosor de un trazo fino. Uno grueso es el doble.
    pub stroke: i32,
}

/// Un rectángulo, contado desde la esquina de arriba a la izquierda de la celda.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rect {
    pub x: Range<i32>,
    pub y: Range<i32>,
}

/// Lo que dibuja un carácter.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Drawing {
    /// Rectángulos del color del texto, con esta opacidad: es menos de 1 en los tres
    /// sombreados.
    Rects { rects: Vec<Rect>, opacity: f32 },
    /// Una esquina redondeada de trazo fino.
    Corner(Corner),
}

/// Hacia dónde salen los dos brazos de una esquina redondeada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Corner {
    /// Hacia la derecha; si no, hacia la izquierda.
    pub right: bool,
    /// Hacia abajo; si no, hacia arriba.
    pub down: bool,
}

/// Si el carácter se dibuja aquí y no con la letra.
pub(crate) fn is_drawn(ch: char) -> bool {
    matches!(ch, '\u{2500}'..='\u{2570}' | '\u{2574}'..='\u{259F}')
}

/// Cómo se dibuja `ch`, o nada si va con la letra.
pub(crate) fn draw(ch: char, tile: Tile) -> Option<Drawing> {
    let solid = |rects| Some(Drawing::Rects { rects, opacity: 1. });
    let corner = |right, down| Some(Drawing::Corner(Corner { right, down }));
    let shade = |opacity| {
        let rects = vec![tile.eighths([0, 0, 8, 8])];
        Some(Drawing::Rects { rects, opacity })
    };
    match ch {
        '╭' => corner(true, true),
        '╮' => corner(false, true),
        '╯' => corner(false, false),
        '╰' => corner(true, false),
        '░' => shade(0.25),
        '▒' => shade(0.5),
        '▓' => shade(0.75),
        '┄' => solid(tile.dashes(3, LIGHT, true)),
        '┅' => solid(tile.dashes(3, HEAVY, true)),
        '┆' => solid(tile.dashes(3, LIGHT, false)),
        '┇' => solid(tile.dashes(3, HEAVY, false)),
        '┈' => solid(tile.dashes(4, LIGHT, true)),
        '┉' => solid(tile.dashes(4, HEAVY, true)),
        '┊' => solid(tile.dashes(4, LIGHT, false)),
        '┋' => solid(tile.dashes(4, HEAVY, false)),
        '╌' => solid(tile.dashes(2, LIGHT, true)),
        '╍' => solid(tile.dashes(2, HEAVY, true)),
        '╎' => solid(tile.dashes(2, LIGHT, false)),
        '╏' => solid(tile.dashes(2, HEAVY, false)),
        '\u{2500}'..='\u{257F}' => {
            let arms = ARMS[ch as usize - 0x2500];
            (arms != 0).then(|| tile.lines(arms)).and_then(solid)
        }
        '\u{2580}'..='\u{259F}' => solid(block(ch).map(|part| tile.eighths(part)).collect()),
        _ => None,
    }
}

const LIGHT: u16 = 1;
const HEAVY: u16 = 2;
const DOUBLE: u16 = 3;

/// Los brazos de cada carácter desde U+2500, en cuatro cifras: arriba, derecha, abajo e
/// izquierda. 0 es ninguno, 1 fino, 2 grueso y 3 doble, como dice su nombre en Unicode.
/// Los que son 0 enteros no son líneas rectas y se dibujan de otra forma.
#[rustfmt::skip]
const ARMS: [u16; 128] = [
    0x0101, 0x0202, 0x1010, 0x2020, 0, 0, 0, 0,
    0, 0, 0, 0, 0x0110, 0x0210, 0x0120, 0x0220,
    0x0011, 0x0012, 0x0021, 0x0022, 0x1100, 0x1200, 0x2100, 0x2200,
    0x1001, 0x1002, 0x2001, 0x2002, 0x1110, 0x1210, 0x2110, 0x1120,
    0x2120, 0x2210, 0x1220, 0x2220, 0x1011, 0x1012, 0x2011, 0x1021,
    0x2021, 0x2012, 0x1022, 0x2022, 0x0111, 0x0112, 0x0211, 0x0212,
    0x0121, 0x0122, 0x0221, 0x0222, 0x1101, 0x1102, 0x1201, 0x1202,
    0x2101, 0x2102, 0x2201, 0x2202, 0x1111, 0x1112, 0x1211, 0x1212,
    0x2111, 0x1121, 0x2121, 0x2112, 0x2211, 0x1122, 0x1221, 0x2212,
    0x1222, 0x2122, 0x2221, 0x2222, 0, 0, 0, 0,
    0x0303, 0x3030, 0x0310, 0x0130, 0x0330, 0x0013, 0x0031, 0x0033,
    0x1300, 0x3100, 0x3300, 0x1003, 0x3001, 0x3003, 0x1310, 0x3130,
    0x3330, 0x1013, 0x3031, 0x3033, 0x0313, 0x0131, 0x0333, 0x1303,
    0x3101, 0x3303, 0x1313, 0x3131, 0x3333, 0, 0, 0,
    0, 0, 0, 0, 0x0001, 0x1000, 0x0100, 0x0010,
    0x0002, 0x2000, 0x0200, 0x0020, 0x0201, 0x1020, 0x0102, 0x2010,
];

/// Las partes de un bloque: principio y final en x e y, en octavos de la celda y en el
/// orden izquierda, arriba, derecha y abajo.
fn block(ch: char) -> impl Iterator<Item = [i32; 4]> {
    const UPPER_LEFT: [i32; 4] = [0, 0, 4, 4];
    const UPPER_RIGHT: [i32; 4] = [4, 0, 8, 4];
    const LOWER_LEFT: [i32; 4] = [0, 4, 4, 8];
    const LOWER_RIGHT: [i32; 4] = [4, 4, 8, 8];
    let code = ch as i32;
    let parts = match ch {
        '▀' => vec![[0, 0, 8, 4]],
        // De un octavo por abajo hasta la celda entera.
        '▁'..='█' => vec![[0, 8 - (code - 0x2580), 8, 8]],
        // De siete octavos por la izquierda hasta uno.
        '▉'..='▏' => vec![[0, 0, 8 - (code - 0x2588), 8]],
        '▐' => vec![[4, 0, 8, 8]],
        '▔' => vec![[0, 0, 8, 1]],
        '▕' => vec![[7, 0, 8, 8]],
        '▖' => vec![LOWER_LEFT],
        '▗' => vec![LOWER_RIGHT],
        '▘' => vec![UPPER_LEFT],
        '▙' => vec![UPPER_LEFT, LOWER_LEFT, LOWER_RIGHT],
        '▚' => vec![UPPER_LEFT, LOWER_RIGHT],
        '▛' => vec![UPPER_LEFT, UPPER_RIGHT, LOWER_LEFT],
        '▜' => vec![UPPER_LEFT, UPPER_RIGHT, LOWER_RIGHT],
        '▝' => vec![UPPER_RIGHT],
        '▞' => vec![UPPER_RIGHT, LOWER_LEFT],
        '▟' => vec![UPPER_RIGHT, LOWER_LEFT, LOWER_RIGHT],
        _ => Vec::new(),
    };
    parts.into_iter()
}

impl Tile {
    /// El sitio de un trazo fino en un eje que mide `size`.
    fn center(self, size: i32) -> Range<i32> {
        let start = (size - self.stroke) / 2;
        start..start + self.stroke
    }

    /// El trazo fino vertical, en x.
    pub(crate) fn center_x(self) -> Range<i32> {
        self.center(self.width)
    }

    /// El trazo fino horizontal, en y.
    pub(crate) fn center_y(self) -> Range<i32> {
        self.center(self.height)
    }

    fn eighths(self, [left, top, right, bottom]: [i32; 4]) -> Rect {
        // Lo que acaba en un octavo y lo que empieza en él se redondean igual, así que
        // dos bloques que se tocan no dejan hueco.
        let at = |eighth: i32, size: i32| (eighth * size + 4) / 8;
        let part = |from: i32, to: i32, size: i32| {
            let (start, end) = (at(from, size), at(to, size));
            // Con una letra muy pequeña, un octavo es menos de medio píxel. Se le da uno, en
            // el lado de la celda que toca, para que el carácter no desaparezca.
            match (start < end, to) {
                (true, _) => start..end,
                (false, 8) => end - 1..end,
                (false, _) => start..start + 1,
            }
        };
        Rect {
            x: part(left, right, self.width),
            y: part(top, bottom, self.height),
        }
    }

    /// Una línea de `count` rayas, con un hueco al final de cada una.
    fn dashes(self, count: i32, weight: u16, horizontal: bool) -> Vec<Rect> {
        let (along, across) = if horizontal {
            (self.width, self.center_y())
        } else {
            (self.height, self.center_x())
        };
        let across = self.band(&across, weight);
        (0..count)
            .map(|dash| {
                let (start, next) = (along * dash / count, along * (dash + 1) / count);
                let gap = ((next - start) / 3).max(1);
                start..(next - gap).max(start + 1).min(next)
            })
            .map(|along| oriented(along, across.clone(), horizontal))
            .collect()
    }

    /// Lo que ocupa a lo ancho una línea de ese peso, con su trazo fino en `center`.
    fn band(self, center: &Range<i32>, weight: u16) -> Range<i32> {
        match weight {
            HEAVY => {
                let start = center.start - self.stroke / 2;
                start..start + self.stroke * 2
            }
            DOUBLE => center.start - self.stroke..center.end + self.stroke,
            _ => center.clone(),
        }
    }

    fn lines(self, arms: u16) -> Vec<Rect> {
        let [up, right, down, left] = [arms >> 12, arms >> 8 & 0xF, arms >> 4 & 0xF, arms & 0xF];
        let horizontal = self.axis(
            self.width,
            self.center_x(),
            [left, right],
            self.center_y(),
            [up, down],
        );
        let vertical = self.axis(
            self.height,
            self.center_y(),
            [up, down],
            self.center_x(),
            [left, right],
        );
        horizontal
            .into_iter()
            .map(|(along, across)| oriented(along, across, true))
            .chain(
                vertical
                    .into_iter()
                    .map(|(along, across)| oriented(along, across, false)),
            )
            .collect()
    }

    /// Los trazos de los dos brazos de un eje: dónde van a lo largo y a lo ancho.
    ///
    /// `size` y `center` son el largo del eje y el trazo fino del otro, contado en este.
    /// `arms` son el brazo que sale hacia el principio y el que sale hacia el final;
    /// `across` y `sides`, lo mismo del otro eje.
    ///
    /// Lo único que cambia de un carácter a otro es hasta dónde entra cada trazo en el
    /// cruce.
    fn axis(
        self,
        size: i32,
        center: Range<i32>,
        arms: [u16; 2],
        across: Range<i32>,
        sides: [u16; 2],
    ) -> Vec<(Range<i32>, Range<i32>)> {
        let [before, after] = arms;
        let crossed = sides[0].max(sides[1]);
        // El borde de dentro de un cruce doble: hasta el primer trazo que se encuentra.
        let inside = (center.end, center.start);
        let outside = self.band(&center, crossed);
        let outside = (outside.start, outside.end);

        let mut strokes = Vec::new();
        let mut stroke = |weight: u16, across: Range<i32>, side: Option<usize>| {
            // Dónde empieza el brazo del final y dónde acaba el del principio.
            let (start, end) = match (weight, crossed) {
                // Cada uno de los dos trazos rodea el brazo que sale por su lado.
                (DOUBLE, DOUBLE) if side.is_some_and(|side| sides[side] != 0) => inside,
                (DOUBLE, LIGHT) => (center.start, center.end),
                // Una línea sencilla cruza la doble entera o se queda en su borde.
                (LIGHT, DOUBLE) if sides[0] != 0 && sides[1] != 0 => {
                    if before != 0 && after != 0 {
                        (center.start, center.end)
                    } else {
                        inside
                    }
                }
                _ => outside,
            };
            if before == weight && after == weight && start <= end {
                strokes.push((0..size, across));
                return;
            }
            if before == weight {
                strokes.push((0..end, across.clone()));
            }
            if after == weight {
                strokes.push((start..size, across));
            }
        };
        for weight in [LIGHT, HEAVY] {
            stroke(weight, self.band(&across, weight), None);
        }
        stroke(DOUBLE, across.start - self.stroke..across.start, Some(0));
        stroke(DOUBLE, across.end..across.end + self.stroke, Some(1));
        strokes
    }
}

fn oriented(along: Range<i32>, across: Range<i32>, horizontal: bool) -> Rect {
    if horizontal {
        Rect {
            x: along,
            y: across,
        }
    } else {
        Rect {
            x: across,
            y: along,
        }
    }
}

#[cfg(test)]
mod tests;
