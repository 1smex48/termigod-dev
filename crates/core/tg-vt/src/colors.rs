//! Los colores por defecto del terminal, los del tema de la app: lo que
//! recibe [`TerminalBackend::set_default_colors`](crate::TerminalBackend::set_default_colors).

use std::fmt;
use std::ops::Index;

use serde::de::{self, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::Color;

/// Un color directo: rojo, verde y azul.
///
/// No es [`Color`]: ese dice lo que pidió el programa para una celda, y puede
/// ser «el de por defecto» o un índice de la paleta. Un `Rgb` se convierte en
/// [`Color::Rgb`] con `into()`.
///
/// ```
/// use tg_vt::{Color, Rgb};
///
/// let red = Rgb { r: 0xcc, g: 0x66, b: 0x66 };
/// assert_eq!(Color::from(red), Color::Rgb(0xcc, 0x66, 0x66));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Rgb {
    /// Rojo.
    pub r: u8,
    /// Verde.
    pub g: u8,
    /// Azul.
    pub b: u8,
}

impl Rgb {
    /// El color con esos tres canales.
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }
}

impl From<Rgb> for Color {
    fn from(Rgb { r, g, b }: Rgb) -> Self {
        Self::Rgb(r, g, b)
    }
}

/// Los 256 colores de la paleta: los 16 de ANSI y los 240 del modo de 256.
///
/// Se indexa con un `u8`, así que no hay índice fuera de rango. Son 768
/// bytes: se pasa por referencia, y por eso no es `Copy`.
///
/// ```
/// use tg_vt::{Palette, Rgb};
///
/// let ansi = [Rgb::new(0x40, 0x40, 0x40); 16];
/// let palette = Palette::xterm(ansi);
/// assert_eq!(palette[7], ansi[7]);
/// assert_eq!(palette[196], Rgb::new(0xff, 0, 0));
/// ```
///
/// Se serializa como una lista de 256 [`Rgb`], en el orden de sus índices.
/// Deserializar una lista con otra cantidad es un error.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Palette([Rgb; Self::LEN]);

impl Palette {
    /// Cuántos colores tiene.
    pub const LEN: usize = 256;

    /// La paleta con esos colores, cada uno en su índice.
    pub const fn new(colors: [Rgb; Self::LEN]) -> Self {
        Self(colors)
    }

    /// La paleta con los 16 colores de ANSI que se le dan, en los índices del
    /// 0 al 15, y los otros 240 como los calcula xterm:
    ///
    /// - del 16 al 231, un cubo de 6×6×6: el índice es
    ///   `16 + 36 × r + 6 × g + b`, con cada canal de 0 a 5, y los seis
    ///   valores de un canal son 0, 95, 135, 175, 215 y 255;
    /// - del 232 al 255, una rampa de 24 grises: 8, 18, 28 y así hasta 238.
    ///
    /// Son los que esperan los programas que eligen un color de 256.
    pub fn xterm(ansi: [Rgb; 16]) -> Self {
        Self(std::array::from_fn(|index| match index {
            0..16 => ansi[index],
            16..232 => {
                let cube = index - 16;
                Rgb::new(
                    cube_channel(cube / 36),
                    cube_channel(cube / 6 % 6),
                    cube_channel(cube % 6),
                )
            }
            _ => {
                let gray = small(8 + 10 * (index - 232));
                Rgb::new(gray, gray, gray)
            }
        }))
    }

    /// Los 256 colores, en el orden de sus índices.
    pub const fn colors(&self) -> &[Rgb; Self::LEN] {
        &self.0
    }
}

/// El valor de un canal del cubo de xterm, de su paso de 0 a 5.
fn cube_channel(step: usize) -> u8 {
    if step == 0 { 0 } else { small(55 + 40 * step) }
}

/// Un valor de la fórmula de xterm, que no pasa nunca de 255.
fn small(value: usize) -> u8 {
    u8::try_from(value).unwrap_or(u8::MAX)
}

impl Index<u8> for Palette {
    type Output = Rgb;

    fn index(&self, index: u8) -> &Rgb {
        &self.0[usize::from(index)]
    }
}

// `serde` solo sabe leer y escribir arrays de hasta 32 elementos: la lista se
// escribe a mano.
impl Serialize for Palette {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.collect_seq(self.0.iter())
    }
}

impl<'de> Deserialize<'de> for Palette {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_seq(PaletteVisitor)
    }
}

/// Lee una lista de exactamente 256 colores. Con una más larga para en el
/// color 257, sin leer ni guardar los demás.
struct PaletteVisitor;

impl<'de> Visitor<'de> for PaletteVisitor {
    type Value = Palette;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("una paleta (una lista de 256 colores)")
    }

    fn visit_seq<A>(self, mut list: A) -> Result<Palette, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let mut colors = [Rgb::default(); Palette::LEN];
        for (index, color) in colors.iter_mut().enumerate() {
            *color = list.next_element()?.ok_or_else(|| {
                de::Error::custom(format!(
                    "la paleta lleva {index} colores y tiene que llevar 256"
                ))
            })?;
        }
        if list.next_element::<de::IgnoredAny>()?.is_some() {
            return Err(de::Error::custom(
                "la paleta lleva más de 256 colores y tiene que llevar 256",
            ));
        }
        Ok(Palette(colors))
    }
}

/// Los colores por defecto del terminal: los del tema de la app.
///
/// Los da quien lleva el tema, que pinta con ellos la vista, y llegan al
/// núcleo con
/// [`TerminalBackend::set_default_colors`](crate::TerminalBackend::set_default_colors)
/// para que conteste con los mismos a los programas que los pregunten. El
/// núcleo no los usa para el fotograma, y aquí no hay ningunos de serie: un
/// terminal sin colores no tiene tema.
///
/// No llevan los de la selección, ni el del carácter que hay bajo el cursor,
/// que son de la vista, ni si el tema es claro u oscuro, que va aparte
/// ([`ColorScheme`](crate::ColorScheme)).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TerminalColors {
    /// El del texto: el de `OSC 10`.
    pub foreground: Rgb,
    /// El del fondo: el de `OSC 11`.
    pub background: Rgb,
    /// El del cursor: el de `OSC 12`.
    pub cursor: Rgb,
    /// La paleta de 256: la de `OSC 4`.
    pub palette: Palette,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 256 colores distintos entre sí y con los tres canales distintos.
    fn numbered() -> [Rgb; 256] {
        std::array::from_fn(|index| {
            let index = u8::try_from(index).unwrap();
            Rgb::new(index, index ^ 0x55, index ^ 0xaa)
        })
    }

    /// El JSON de una lista de colores, escrito sin `serde`.
    fn json_list(colors: &[Rgb]) -> String {
        let items: Vec<String> = colors
            .iter()
            .map(|color| format!(r#"{{"r":{},"g":{},"b":{}}}"#, color.r, color.g, color.b))
            .collect();
        format!("[{}]", items.join(","))
    }

    #[test]
    fn un_rgb_va_y_vuelve_por_json_y_se_convierte_en_color() {
        let color = Rgb::new(1, 20, 255);
        assert_eq!(
            color,
            Rgb {
                r: 1,
                g: 20,
                b: 255
            }
        );
        let json = serde_json::to_string(&color).unwrap();
        assert_eq!(json, r#"{"r":1,"g":20,"b":255}"#);
        assert_eq!(serde_json::from_str::<Rgb>(&json).unwrap(), color);
        assert!(serde_json::from_str::<Rgb>(r#"{"r":1,"g":20,"b":256}"#).is_err());

        assert_eq!(Color::from(color), Color::Rgb(1, 20, 255));
    }

    #[test]
    fn la_paleta_va_y_vuelve_por_json_como_una_lista_de_256_colores() {
        let palette = Palette::new(numbered());
        let json = serde_json::to_string(&palette).unwrap();
        assert!(json.starts_with(r#"[{"r":0,"g":85,"b":170},{"r":1,"g":84,"b":171},"#));
        assert!(json.ends_with(r#",{"r":255,"g":170,"b":85}]"#));
        assert_eq!(json, json_list(&numbered()));
        assert_eq!(serde_json::from_str::<Palette>(&json).unwrap(), palette);
    }

    #[test]
    fn una_paleta_con_otra_cantidad_de_colores_no_se_deserializa() {
        let colors = numbered();
        for (json, expected) in [
            ("[]".to_owned(), "la paleta lleva 0 colores"),
            (json_list(&colors[..16]), "la paleta lleva 16 colores"),
            (json_list(&colors[..255]), "la paleta lleva 255 colores"),
            (
                json_list(&[&colors[..], &colors[..1]].concat()),
                "la paleta lleva más de 256 colores",
            ),
            (
                json_list(&[colors, colors].concat()),
                "la paleta lleva más de 256 colores",
            ),
            (
                r#"{"0":{"r":0,"g":0,"b":0}}"#.to_owned(),
                "una paleta (una lista de 256 colores)",
            ),
        ] {
            let error = serde_json::from_str::<Palette>(&json).unwrap_err();
            assert!(error.to_string().contains(expected), "{error}");
        }
    }

    #[test]
    fn los_colores_del_terminal_van_y_vuelven_por_json_con_sus_cuatro_campos() {
        let colors = TerminalColors {
            foreground: Rgb::new(1, 2, 3),
            background: Rgb::new(4, 5, 6),
            cursor: Rgb::new(7, 8, 9),
            palette: Palette::new(numbered()),
        };
        let json = serde_json::to_string(&colors).unwrap();
        assert_eq!(
            json,
            format!(
                concat!(
                    r#"{{"foreground":{{"r":1,"g":2,"b":3}},"#,
                    r#""background":{{"r":4,"g":5,"b":6}},"#,
                    r#""cursor":{{"r":7,"g":8,"b":9}},"palette":{}}}"#,
                ),
                json_list(&numbered())
            )
        );
        assert_eq!(
            serde_json::from_str::<TerminalColors>(&json).unwrap(),
            colors
        );
    }

    #[test]
    fn la_paleta_se_indexa_con_un_byte_y_da_sus_colores_en_orden() {
        let palette = Palette::new(numbered());
        for index in 0..=u8::MAX {
            assert_eq!(palette[index], numbered()[usize::from(index)], "{index}");
        }
        assert_eq!(palette.colors(), &numbered());
    }

    /// Los 240 índices, contra los valores escritos a mano y no contra la
    /// fórmula: los seis de un canal del cubo y los 24 grises.
    #[test]
    fn la_paleta_de_xterm_conserva_los_16_y_completa_el_cubo_y_los_grises() {
        let ansi: [Rgb; 16] = std::array::from_fn(|index| numbered()[200 + index]);
        let palette = Palette::xterm(ansi);
        assert_eq!(palette.colors()[..16], ansi);

        let levels = [0x00, 0x5f, 0x87, 0xaf, 0xd7, 0xff];
        let mut cube = Vec::new();
        for r in levels {
            for g in levels {
                for b in levels {
                    cube.push(Rgb::new(r, g, b));
                }
            }
        }
        assert_eq!(palette.colors()[16..232], cube);

        let grays = [
            0x08, 0x12, 0x1c, 0x26, 0x30, 0x3a, 0x44, 0x4e, 0x58, 0x62, 0x6c, 0x76, 0x80, 0x8a,
            0x94, 0x9e, 0xa8, 0xb2, 0xbc, 0xc6, 0xd0, 0xda, 0xe4, 0xee,
        ]
        .map(|gray| Rgb::new(gray, gray, gray));
        assert_eq!(palette.colors()[232..], grays);
    }

    /// Los que da libghostty-vt 1.0.2 sin colores puestos, medidos en la nota
    /// 0007 (M1).
    #[test]
    fn la_paleta_de_xterm_coincide_con_la_de_serie_medida_en_libghostty() {
        let palette = Palette::xterm([Rgb::default(); 16]);
        for (index, expected) in [
            (16, Rgb::new(0x00, 0x00, 0x00)),
            (17, Rgb::new(0x00, 0x00, 0x5f)),
            (231, Rgb::new(0xff, 0xff, 0xff)),
            (232, Rgb::new(0x08, 0x08, 0x08)),
            (255, Rgb::new(0xee, 0xee, 0xee)),
        ] {
            assert_eq!(palette[index], expected, "{index}");
        }
    }
}
