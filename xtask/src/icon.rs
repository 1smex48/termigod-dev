//! `cargo xtask icon`: dibuja el icono de la app y lo guarda en `crates/bins/tg-app/assets/`, como
//! un `.ico` con todos sus tamaños. De ahí lo cogen `build.rs`, para el ejecutable, e
//! `installer.rs`, para el instalador. Un test falla si el guardado no es el que se dibuja aquí.
//!
//! **El dibujo**, sobre una rejilla de 64: un cuadrado de esquinas redondas y, encima, una T de dos
//! piezas separadas. El travesaño es el de una letra y la pata, el cursor de un terminal.
//!
//! En los tamaños pequeños la rejilla no cae en píxeles enteros, y los bordes saldrían borrosos:
//! cada uno lleva sus medidas, a mano y en píxeles ([`LAYOUTS`]). Lo único que se suaviza son las
//! esquinas.
//!
//! Todas las cuentas son con enteros: así sale lo mismo en todos los sistemas, y el test puede
//! comparar los bytes.

use std::ffi::OsString;
use std::fs;
use std::path::Path;

const USAGE: &str = "uso: cargo xtask icon, sin argumentos";

/// Dónde se guarda, desde la raíz del repositorio.
pub const FILE: &str = "crates/bins/tg-app/assets/termigod.ico";

/// El granate de relleno y el beige del texto que va encima (`docs/identidad-visual.md`).
const SQUARE: [u8; 3] = [0x43, 0x14, 0x1B];
const LETTER: [u8; 3] = [0xEF, 0xE7, 0xD8];

/// Un rectángulo: dónde empieza, a lo ancho y a lo alto, y lo que mide.
type Piece = [i64; 4];

/// Las medidas del dibujo en un tamaño, en píxeles.
struct Layout {
    size: i64,
    /// Lo que queda libre alrededor del cuadrado.
    margin: i64,
    /// El travesaño.
    bar: Piece,
    /// La pata.
    leg: Piece,
}

/// Los tamaños que lleva: los de 16, 24 y 32 con la pantalla al 100, 125, 150 y 200 %, que son los
/// de una ventana, la barra de tareas y el menú Inicio, y el de 256, del que Windows saca los demás.
/// Desde 64 son la rejilla tal cual.
const LAYOUTS: [Layout; 10] = [
    layout(16, 0, [3, 3, 10, 3], [6, 7, 4, 6]),
    layout(20, 1, [4, 5, 12, 3], [8, 9, 4, 6]),
    layout(24, 1, [5, 6, 14, 4], [10, 11, 4, 7]),
    layout(30, 1, [6, 7, 18, 5], [12, 14, 6, 9]),
    layout(32, 1, [6, 7, 20, 5], [13, 14, 6, 11]),
    layout(36, 1, [7, 8, 22, 6], [15, 16, 6, 12]),
    layout(40, 1, [8, 9, 24, 6], [16, 18, 8, 13]),
    layout(48, 2, [10, 11, 28, 8], [19, 22, 10, 15]),
    layout(64, 2, [13, 15, 38, 10], [26, 29, 12, 20]),
    layout(256, 8, [52, 60, 152, 40], [104, 116, 48, 80]),
];

const fn layout(size: i64, margin: i64, bar: Piece, leg: Piece) -> Layout {
    Layout {
        size,
        margin,
        bar,
        leg,
    }
}

/// En cuántas partes se divide un píxel para las esquinas. Las muestras van en las impares.
const UNIT: i64 = 32;
const SAMPLES: i64 = UNIT / 2;

pub fn run(root: &Path, args: &[OsString]) -> Result<(), String> {
    if !args.is_empty() {
        return Err(USAGE.to_owned());
    }
    let file = root.join(FILE);
    let bytes = draw();
    let folder = file.parent().unwrap_or(root);
    fs::create_dir_all(folder)
        .and_then(|()| fs::write(&file, &bytes))
        .map_err(|error| format!("no se pudo escribir {}: {error}", file.display()))?;
    println!("icon: {FILE}, {} bytes", bytes.len());
    Ok(())
}

/// El `.ico` entero: una cabecera, una ficha por imagen y las imágenes.
pub fn draw() -> Vec<u8> {
    let images: Vec<_> = LAYOUTS.iter().map(|one| (one.size, bitmap(one))).collect();
    let mut file = Vec::new();
    // Reservado, que es un icono y cuántas imágenes hay.
    for number in [0, 1, images.len()] {
        short(&mut file, number);
    }
    let mut offset = 6 + 16 * images.len();
    for (size, bytes) in &images {
        // El lado cabe en un byte: 256 se escribe como 0. Después, los colores de la paleta, que no
        // hay, y otro reservado.
        let side = u8::try_from(*size).unwrap_or(0);
        file.extend([side, side, 0, 0]);
        // Planos y bits por píxel.
        short(&mut file, 1);
        short(&mut file, 32);
        long(&mut file, bytes.len());
        long(&mut file, offset);
        offset += bytes.len();
    }
    file.extend(images.into_iter().flat_map(|(_, bytes)| bytes));
    file
}

/// Una imagen como la guarda un `.ico`: la cabecera de un BMP, los píxeles y la máscara que miran
/// los programas que no entienden la transparencia. Las filas van de abajo arriba.
fn bitmap(layout: &Layout) -> Vec<u8> {
    let size = usize::try_from(layout.size).unwrap_or_default();
    let mut file = Vec::new();
    long(&mut file, 40);
    long(&mut file, size);
    // Cuenta también la máscara.
    long(&mut file, size * 2);
    short(&mut file, 1);
    short(&mut file, 32);
    // Sin comprimir, y cinco datos que no hacen falta.
    file.extend([0; 24]);
    let mut mask = Vec::new();
    for y in (0..layout.size).rev() {
        let row: Vec<_> = (0..layout.size).map(|x| pixel(layout, x, y)).collect();
        for [red, green, blue, alpha] in &row {
            file.extend([blue, green, red, alpha]);
        }
        // Un bit por píxel, a uno donde no se ve nada, y cada fila hasta un múltiplo de 4 bytes.
        let start = mask.len();
        mask.extend(row.chunks(8).map(|eight| {
            let bits = eight.iter().enumerate();
            bits.fold(0_u8, |byte, (at, pixel)| {
                byte | u8::from(pixel[3] == 0) << (7 - at)
            })
        }));
        mask.resize(start + (mask.len() - start).next_multiple_of(4), 0);
    }
    file.extend(mask);
    file
}

fn short(file: &mut Vec<u8>, number: usize) {
    file.extend(number.to_le_bytes().iter().take(2));
}

fn long(file: &mut Vec<u8>, number: usize) {
    file.extend(number.to_le_bytes().iter().take(4));
}

/// El color de un píxel, con lo que tapa.
fn pixel(layout: &Layout, x: i64, y: i64) -> [u8; 4] {
    let Layout {
        size,
        margin,
        bar,
        leg,
    } = *layout;
    let side = size - margin * 2;
    // Un radio de 13 y otro de 1,5 sobre 64. El pequeño no se nota por debajo de medio píxel, y
    // solo ensuciaría las esquinas.
    let corner = if size < 30 { 0 } else { size * UNIT * 3 / 128 };
    let square = covered([margin, margin, side, side], size * UNIT * 13 / 64, x, y);
    // No se tocan, y las dos están dentro del cuadrado.
    let letter = covered(bar, corner, x, y) + covered(leg, corner, x, y);
    let all = SAMPLES * SAMPLES;
    let part = |value: i64, of: i64| u8::try_from((value + of / 2) / of).unwrap_or(u8::MAX);
    if square == 0 {
        return [0; 4];
    }
    let mix = |at: usize| {
        let (under, over) = (i64::from(SQUARE[at]), i64::from(LETTER[at]));
        part(under * (square - letter) + over * letter, square)
    };
    [mix(0), mix(1), mix(2), part(square * 255, all)]
}

/// Cuántas muestras de ese píxel caen dentro de un rectángulo con las esquinas redondas. El radio
/// va en partes de píxel.
fn covered([left, top, width, height]: Piece, radius: i64, x: i64, y: i64) -> i64 {
    if !(left..left + width).contains(&x) || !(top..top + height).contains(&y) {
        return 0;
    }
    // Lo que se sale del centro de la esquina, en cada sentido.
    let outside = |at: i64, start: i64, length: i64| {
        let (start, end) = (start * UNIT + radius, (start + length) * UNIT - radius);
        (start - at).max(at - end).max(0)
    };
    let is_inside = |i: i64, j: i64| {
        let across = outside(x * UNIT + i * 2 + 1, left, width);
        let down = outside(y * UNIT + j * 2 + 1, top, height);
        across * across + down * down <= radius * radius
    };
    let last = SAMPLES - 1;
    // Es convexo: con las cuatro de las puntas dentro, lo están todas.
    if [(0, 0), (last, 0), (0, last), (last, last)]
        .iter()
        .all(|(i, j)| is_inside(*i, *j))
    {
        return SAMPLES * SAMPLES;
    }
    let samples = (0..SAMPLES).flat_map(|i| (0..SAMPLES).map(move |j| (i, j)));
    let inside = samples.filter(|(i, j)| is_inside(*i, *j)).count();
    i64::try_from(inside).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIGHT: [u8; 4] = [0xEF, 0xE7, 0xD8, 255];
    const DARK: [u8; 4] = [0x43, 0x14, 0x1B, 255];

    fn root() -> &'static Path {
        Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
    }

    #[test]
    fn el_guardado_es_el_que_se_dibuja() {
        let saved = fs::read(root().join(FILE)).unwrap_or_default();
        assert!(
            saved == draw(),
            "{FILE} no es el que dibuja xtask/src/icon.rs: hazlo otra vez con `cargo xtask icon`"
        );
    }

    /// La rejilla de 64, tal como se decidió.
    #[test]
    fn el_dibujo_es_el_decidido() {
        let layout = &LAYOUTS[8];
        assert_eq!(layout.size, 64);
        let color = |x, y| pixel(layout, x, y);
        // El travesaño, de (13,15) y 38 por 10, y la pata, de (26,29) y 12 por 20. Sus puntas llevan
        // la esquina, y se miran las de al lado.
        for [left, top, width, height] in [[13, 15, 38, 10], [26, 29, 12, 20]] {
            let (right, bottom) = (left + width - 1, top + height - 1);
            for (x, y) in [
                (left, top + 2),
                (left + 2, top),
                (right, bottom - 2),
                (right - 2, bottom),
            ] {
                assert_eq!(color(x, y), LIGHT, "{x}, {y}");
            }
            for (x, y) in [
                (left - 1, top + 2),
                (left + 2, top - 1),
                (right + 1, bottom - 2),
                (right - 2, bottom + 1),
            ] {
                assert_eq!(color(x, y), DARK, "{x}, {y}");
            }
            let corner = color(left, top);
            assert!(corner != LIGHT && corner != DARK && corner[3] == 255);
        }
        // El cuadrado, de 60 con dos libres alrededor y esquinas de 13.
        for at in 0..64 {
            assert_eq!(color(at, 1), [0; 4]);
            assert_eq!(color(1, at), [0; 4]);
        }
        assert_eq!((color(15, 2), color(48, 61)), (DARK, DARK));
        // La punta: fuera, a medias y dentro.
        assert_eq!((color(4, 4), color(6, 6)), ([0; 4], DARK));
        assert!((1..255).contains(&color(5, 5)[3]));
        // En 256 es lo mismo, cuatro veces más grande.
        let big = &LAYOUTS[9];
        assert_eq!(big.size, 256);
        assert_eq!([big.margin / 4, big.margin % 4], [2, 0]);
        for (big, small) in [(big.bar, layout.bar), (big.leg, layout.leg)] {
            assert_eq!(big, small.map(|number| number * 4));
        }
    }

    /// Todos se parecen al de 64: ninguna medida se aparta más de un píxel de la suya. Y no están
    /// torcidos: la T está en el centro, a lo ancho y a lo alto.
    #[test]
    fn cada_tamano_es_el_mismo_dibujo() {
        let grid = &LAYOUTS[8];
        for layout in &LAYOUTS {
            let size = layout.size;
            let near = |mine: i64, its: i64, what: &str| {
                let gap = (mine * 64 - its * size).abs();
                assert!(gap <= 64, "{size}: {what} {mine}");
            };
            near(layout.margin, grid.margin, "margen");
            for at in 0..4 {
                near(layout.bar[at], grid.bar[at], "travesaño");
                near(layout.leg[at], grid.leg[at], "pata");
            }
            for [left, _, width, _] in [layout.bar, layout.leg] {
                assert_eq!(left * 2 + width, size, "{size}");
            }
            let [_, top, _, _] = layout.bar;
            let [_, foot, _, height] = layout.leg;
            assert_eq!(top + foot + height, size, "{size}");
            // Las dos piezas no se tocan.
            assert!(foot > top + layout.bar[3], "{size}");
        }
    }

    /// Los pequeños son nítidos: fuera de las esquinas del cuadrado solo hay los dos colores.
    #[test]
    fn los_pequenos_no_tienen_bordes_borrosos() {
        for layout in LAYOUTS.iter().filter(|layout| layout.size <= 48) {
            let size = layout.size;
            let radius = size * 13 / 64 + 1 + layout.margin;
            let is_middle = |at: i64| (radius..size - radius).contains(&at);
            let mut mixed = 0;
            for (x, y) in (0..size).flat_map(|x| (0..size).map(move |y| (x, y))) {
                let color = pixel(layout, x, y);
                match color[3] {
                    255 => mixed += u32::from(color != LIGHT && color != DARK),
                    0 => {}
                    _ => assert!(!is_middle(x) && !is_middle(y), "{size}: {x}, {y}"),
                }
            }
            // Desde 30, las ocho puntas de las dos piezas.
            let expected = if size < 30 { 0 } else { 8 };
            assert_eq!(mixed, expected, "{size}");
        }
    }

    /// Lo que lee Windows: las fichas, y que cada imagen esté donde dice la suya.
    #[test]
    fn el_archivo_esta_bien_hecho() {
        let file = draw();
        let short = |at: usize| usize::from(u16::from_le_bytes([file[at], file[at + 1]]));
        let long = |at: usize| short(at) + (short(at + 2) << 16);
        assert_eq!([0, 2, 4].map(short), [0, 1, LAYOUTS.len()]);
        let mut next = 6 + 16 * LAYOUTS.len();
        for (index, layout) in LAYOUTS.iter().enumerate() {
            let entry = 6 + 16 * index;
            let size = usize::try_from(layout.size).unwrap();
            let side = if size == 256 { 0 } else { size };
            let sides = [file[entry], file[entry + 1]].map(usize::from);
            assert_eq!(sides, [side, side]);
            assert_eq!([short(entry + 4), short(entry + 6)], [1, 32]);
            let (length, start) = (long(entry + 8), long(entry + 12));
            assert_eq!(start, next);
            let header = [0, 4, 8].map(|at| long(start + at));
            assert_eq!(header, [40, size, size * 2]);
            assert_eq!([short(start + 12), short(start + 14)], [1, 32]);
            let row = size.div_ceil(8).next_multiple_of(4);
            assert_eq!(length, 40 + size * size * 4 + row * size);
            // La primera fila que se guarda es la de abajo, y ahí, en el centro, no hay letra.
            let below = start + 40 + (layout.margin as usize * size + size / 2) * 4;
            assert_eq!(file[below..below + 4], [0x1B, 0x14, 0x43, 255]);
            // La máscara, donde no se ve nada.
            let mask = start + 40 + size * size * 4;
            for (y, x) in (0..size).flat_map(|y| (0..size).map(move |x| (y, x))) {
                let alpha = file[start + 40 + (y * size + x) * 4 + 3];
                let bit = file[mask + y * row + x / 8] >> (7 - x % 8) & 1;
                assert_eq!(bit == 1, alpha == 0, "{size}: {x}, {y}");
            }
            next = start + length;
        }
        assert_eq!(next, file.len());
    }

    #[test]
    fn se_guarda_en_su_sitio_y_sin_argumentos() {
        let folder = crate::testing::TempFolder::new("icono");
        assert_eq!(run(folder.path(), &["x".into()]), Err(USAGE.to_owned()));
        assert!(!folder.path().join(FILE).exists());
        assert_eq!(run(folder.path(), &[]), Ok(()));
        assert_eq!(fs::read(folder.path().join(FILE)).unwrap(), draw());
    }
}
