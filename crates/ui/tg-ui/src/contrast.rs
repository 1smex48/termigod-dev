//! El contraste de WCAG 2.x, y el mínimo al que se lleva el texto del terminal
//! (`docs/identidad-visual.md`, punto 4). Nada de esto usa GPUI.

use std::collections::HashMap;
use std::sync::LazyLock;

use tg_settings::MinContrast;
use tg_vt::Rgb;

/// El mínimo del texto atenuado, si el ajuste no pide menos.
const DIM_MIN: f64 = 3.;

/// Cuánto queda del color del texto atenuado; el resto es fondo.
const DIM_TEXT: f64 = 0.66;

/// Cuántas parejas de colores se recuerdan. Un programa usa decenas; un degradado de
/// 24 bits puede traer miles, y por eso hay un tope.
const MEMORY: usize = 4096;

/// En cuántos pasos se parte el camino hasta el blanco o el negro. Con estos, ningún
/// canal cambia en más de una unidad de un paso al siguiente.
const STEPS: u32 = 1024;

const WHITE: Rgb = Rgb::new(255, 255, 255);
const BLACK: Rgb = Rgb::new(0, 0, 0);

/// La razón de contraste de WCAG 2.x entre dos colores: de 1, si son iguales, a 21,
/// entre el blanco y el negro.
pub fn contrast(a: impl Into<Rgb>, b: impl Into<Rgb>) -> f64 {
    let (a, b) = (luminance(a.into()), luminance(b.into()));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// La luminancia relativa de sRGB, de 0 a 1.
fn luminance(color: Rgb) -> f64 {
    // Los 256 valores de un canal, ya lineales. El umbral que da WCAG 2.x, 0,03928, y
    // el de sRGB, 0,04045, separan los mismos.
    static LINEAR: LazyLock<[f64; 256]> = LazyLock::new(|| {
        std::array::from_fn(|value| {
            let value = value as f64 / 255.;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        })
    });
    let linear = |value: u8| LINEAR[usize::from(value)];
    0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
}

/// El color con el que se pinta el texto de cada celda del terminal.
///
/// Mezcla el texto atenuado con su fondo y sube el contraste de lo que no llega al
/// mínimo. Recuerda lo que ya ha calculado, así que se guarda entre fotogramas; si
/// cambia el ajuste, se hace otro.
#[derive(Debug)]
pub struct CellText {
    min: f64,
    memory: HashMap<(Rgb, Rgb, bool), Rgb>,
}

impl CellText {
    /// Con el mínimo del ajuste `terminal.min_contrast`. Con 1, el contraste no se
    /// toca.
    pub fn new(min: MinContrast) -> Self {
        Self {
            min: f64::from(min.get()),
            memory: HashMap::new(),
        }
    }

    /// El color del texto de una celda. `text` y `background` son los que se van a
    /// pintar, con el vídeo inverso ya aplicado; `dim` es el texto atenuado (SGR 2),
    /// que se queda en el 66 % de su color y el 34 % del fondo.
    ///
    /// Si el resultado no llega al mínimo contra el fondo (3 como mucho en el
    /// atenuado), cambia su luminosidad, sin tocar el tono, lo justo para llegar. No lo
    /// hace en las celdas con el texto del color del fondo, que esconden algo a
    /// propósito, ni en los caracteres que dibujan formas: los de cajas y bloques
    /// (U+2500 a U+259F) y los de powerline (U+E0A0 a U+E0D7).
    pub fn color(&mut self, ch: char, text: Rgb, background: Rgb, dim: bool) -> Rgb {
        let blended = if dim { blend(text, background) } else { text };
        let min = if dim { self.min.min(DIM_MIN) } else { self.min };
        if text == background
            || matches!(ch, '\u{2500}'..='\u{259F}' | '\u{E0A0}'..='\u{E0D7}')
            || contrast(blended, background) >= min
        {
            return blended;
        }
        let pair = (text, background, dim);
        if let Some(color) = self.memory.get(&pair) {
            return *color;
        }
        if self.memory.len() >= MEMORY {
            self.memory.clear();
        }
        let color = reach(blended, background, min);
        self.memory.insert(pair, color);
        color
    }
}

/// El texto atenuado.
fn blend(text: Rgb, background: Rgb) -> Rgb {
    let mix = |text: u8, background: u8| {
        (f64::from(text) * DIM_TEXT + f64::from(background) * (1. - DIM_TEXT)).round() as u8
    };
    Rgb::new(
        mix(text.r, background.r),
        mix(text.g, background.g),
        mix(text.b, background.b),
    )
}

/// El color con el tono y la saturación de `text` que llega a `min` contra `background`
/// cambiando lo menos posible la luminosidad. `text` no llega.
fn reach(text: Rgb, background: Rgb, min: f64) -> Rgb {
    // Hacia el lado en el que ya está: un texto claro sobre un fondo oscuro se aclara.
    // Si por ahí no se llega ni al final, hacia el otro. Uno de los dos da siempre 4,58
    // o más, la raíz de 21; por encima de eso puede no haber ninguno, y se queda en el
    // que más contrasta.
    let best = if contrast(WHITE, background) >= contrast(BLACK, background) {
        WHITE
    } else {
        BLACK
    };
    let lighter = luminance(text) - luminance(background);
    let near = if lighter > 0. {
        WHITE
    } else if lighter < 0. {
        BLACK
    } else {
        best
    };
    let end = if contrast(near, background) >= min {
        near
    } else if contrast(best, background) >= min {
        best
    } else {
        return best;
    };

    let hsl = Hsl::from(text);
    let target = if end == WHITE { 1. } else { 0. };
    let at = |step: u32| {
        let lightness =
            hsl.lightness + (target - hsl.lightness) * f64::from(step) / f64::from(STEPS);
        Hsl { lightness, ..hsl }.to_rgb()
    };
    // Con el tono y la saturación quietos, los tres canales suben o bajan a la vez, y
    // con ellos la luminancia. Si hay que cruzar el fondo, hasta él el contraste solo baja,
    // y ya no llegaba. Así que desde el primer paso que llega llegan todos los que siguen,
    // y ese se busca por la mitad.
    let (mut fails, mut works) = (0, STEPS);
    while works - fails > 1 {
        let middle = fails + (works - fails) / 2;
        if contrast(at(middle), background) >= min {
            works = middle;
        } else {
            fails = middle;
        }
    }
    at(works)
}

/// Un color por su tono, su saturación y su luminosidad.
#[derive(Clone, Copy)]
struct Hsl {
    /// Lo que pesa cada canal entre el menor, 0, y el mayor, 1. Es el tono, sin pasarlo
    /// a grados.
    hue: [f64; 3],
    saturation: f64,
    lightness: f64,
}

impl From<Rgb> for Hsl {
    fn from(color: Rgb) -> Self {
        let channels = [color.r, color.g, color.b].map(|value| f64::from(value) / 255.);
        let max = channels.into_iter().fold(0., f64::max);
        let min = channels.into_iter().fold(1., f64::min);
        let (chroma, lightness) = (max - min, (max + min) / 2.);
        if chroma == 0. {
            return Self {
                hue: [0.; 3],
                saturation: 0.,
                lightness,
            };
        }
        Self {
            hue: channels.map(|value| (value - min) / chroma),
            saturation: chroma / (1. - (2. * lightness - 1.).abs()),
            lightness,
        }
    }
}

impl Hsl {
    fn to_rgb(self) -> Rgb {
        let chroma = (1. - (2. * self.lightness - 1.).abs()) * self.saturation;
        let min = self.lightness - chroma / 2.;
        let [r, g, b] = self
            .hue
            .map(|weight| ((min + weight * chroma) * 255.).round() as u8);
        Rgb::new(r, g, b)
    }
}

#[cfg(test)]
mod tests {
    use tg_vt::ColorScheme;

    use super::*;
    use crate::Theme;

    /// Números al azar, siempre los mismos (xorshift, de Marsaglia).
    struct Random(u64);

    impl Random {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn color(&mut self) -> Rgb {
            let [r, g, b, ..] = self.next().to_be_bytes();
            Rgb::new(r, g, b)
        }

        /// Uno cualquiera, o uno parecido al otro, que es lo que más cuesta separar.
        fn near(&mut self, other: Rgb) -> Rgb {
            if self.next().is_multiple_of(2) {
                return self.color();
            }
            let [r, g, b] = [other.r, other.g, other.b].map(|value| {
                let by = (self.next() % 41) as i16 - 20;
                (i16::from(value) + by).clamp(0, 255) as u8
            });
            Rgb::new(r, g, b)
        }
    }

    fn cells(min: f64) -> CellText {
        CellText::new(MinContrast::new(min).unwrap())
    }

    fn gray(value: u8) -> Rgb {
        Rgb::new(value, value, value)
    }

    fn channels(color: Rgb) -> [u8; 3] {
        [color.r, color.g, color.b]
    }

    #[test]
    fn el_contraste_es_el_de_wcag() {
        assert_eq!(contrast(BLACK, WHITE), 21.);
        assert_eq!(contrast(WHITE, BLACK), 21.);
        assert_eq!(contrast(gray(0x77), gray(0x77)), 1.);
        // El gris más claro que llega a 4,5 sobre blanco, y el siguiente, que no.
        assert_eq!(format!("{:.2}", contrast(gray(0x76), WHITE)), "4.54");
        assert_eq!(format!("{:.2}", contrast(gray(0x77), WHITE)), "4.48");
        // Los tres primarios, que pesan distinto.
        let on_white = |color| format!("{:.2}", contrast(color, WHITE));
        assert_eq!(on_white(Rgb::new(255, 0, 0)), "4.00");
        assert_eq!(on_white(Rgb::new(0, 255, 0)), "1.37");
        assert_eq!(on_white(Rgb::new(0, 0, 255)), "8.59");
    }

    /// Contra cualquier fondo, el blanco o el negro llegan a la raíz de 21.
    #[test]
    fn siempre_hay_un_lado_que_llega() {
        let mut random = Random(0x7E12_0C0D);
        let grays = (0..=255).map(gray);
        for background in grays.chain((0..50_000).map(|_| random.color())) {
            let best = contrast(WHITE, background).max(contrast(BLACK, background));
            assert!(best > 4.58, "{background:?}: {best}");
        }
    }

    #[test]
    fn llega_al_minimo_con_lo_justo_y_sin_cambiar_el_tono() {
        let mut random = Random(0x7E12_60D0);
        let mut corrected = 0;
        for round in 0..40_000 {
            // La mitad, con el mínimo de serie; el resto, con cualquiera hasta el 4,58
            // al que siempre se llega.
            let min = if round % 2 == 0 {
                4.5
            } else {
                1. + (random.next() % 358) as f64 / 100.
            };
            let background = random.color();
            let text = random.near(background);
            let color = cells(min).color('a', text, background, false);
            let case = format!("{text:?} sobre {background:?} a {min}: {color:?}");

            // El ajuste guarda el mínimo con menos decimales.
            let min = f64::from(MinContrast::new(min).unwrap().get());
            if text == background || contrast(text, background) >= min {
                assert_eq!(color, text, "{case}");
                continue;
            }
            corrected += 1;
            assert!(contrast(color, background) >= min, "{case}");

            // Va hacia el lado en el que ya estaba, si por ahí se llega.
            let lighter = luminance(color) > luminance(background);
            let was_lighter = luminance(text) > luminance(background);
            let end = if was_lighter { WHITE } else { BLACK };
            if luminance(text) != luminance(background) && contrast(end, background) >= min {
                assert_eq!(lighter, was_lighter, "{case}");
            }

            // Un paso menos no llega: con cada canal una unidad más cerca del texto.
            let toward = |now: u8, before: u8| match now.cmp(&before) {
                std::cmp::Ordering::Less => now + 1,
                std::cmp::Ordering::Equal => now,
                std::cmp::Ordering::Greater => now - 1,
            };
            let less = Rgb::new(
                toward(color.r, text.r),
                toward(color.g, text.g),
                toward(color.b, text.b),
            );
            let crossed = (luminance(less) > luminance(background)) != lighter;
            assert!(crossed || contrast(less, background) < min, "{case}");

            // El tono es el mismo: cada canal queda igual de lejos, en proporción, del
            // menor y del mayor. Redondear mueve cada uno media unidad.
            let (before, after) = (channels(text), channels(color));
            let ends = |of: [u8; 3]| {
                let min = f64::from(of.into_iter().min().unwrap());
                (min, f64::from(of.into_iter().max().unwrap()) - min)
            };
            let ((from, chroma), (to, new_chroma)) = (ends(before), ends(after));
            for (before, after) in before.into_iter().zip(after) {
                let weight = if chroma == 0. {
                    0.
                } else {
                    (f64::from(before) - from) / chroma
                };
                let expected = to + weight * new_chroma;
                assert!((f64::from(after) - expected).abs() <= 1.01, "{case}");
            }
        }
        assert!(corrected > 10_000, "solo se han corregido {corrected}");
    }

    /// Por encima de 4,58 puede no llegar ninguno: se queda en el que más se lee.
    #[test]
    fn si_no_se_puede_llegar_se_queda_en_el_que_mas_contrasta() {
        let mut random = Random(0x7E12_2100);
        let mut unreachable = 0;
        for _ in 0..5_000 {
            let min = 4.6 + (random.next() % 1640) as f64 / 100.;
            let (text, background) = (random.color(), random.color());
            let color = cells(min).color('a', text, background, false);
            let best = contrast(WHITE, background).max(contrast(BLACK, background));
            if text != background && best < min {
                unreachable += 1;
                assert_eq!(contrast(color, background), best);
            }
        }
        assert!(unreachable > 1_000, "solo {unreachable}");
    }

    #[test]
    fn el_ajuste_lo_baja_o_lo_apaga() {
        let (text, background) = (gray(0x40), gray(0x30));
        for min in [4.5, 3., 2.] {
            let ratio = contrast(cells(min).color('a', text, background, false), background);
            assert!((min..min + 0.1).contains(&ratio), "{min}: {ratio}");
        }
        let mut off = cells(1.);
        let mut random = Random(0x7E12_0FF0);
        for _ in 0..1_000 {
            let (text, background) = (random.color(), random.color());
            assert_eq!(off.color('a', text, background, false), text);
            let dim = blend(text, background);
            assert_eq!(off.color('a', text, background, true), dim);
        }
        assert!(off.memory.is_empty());
    }

    #[test]
    fn no_toca_lo_escondido_ni_lo_que_dibuja() {
        let (text, background) = (gray(0x40), gray(0x30));
        let mut cells = cells(4.5);
        assert_eq!(cells.color('a', text, text, false), text);
        assert_eq!(cells.color('a', text, text, true), text);
        for ch in [
            '\u{2500}', '\u{2588}', '\u{259F}', '\u{E0A0}', '\u{E0B0}', '\u{E0D7}',
        ] {
            assert_eq!(cells.color(ch, text, background, false), text, "{ch:?}");
            let dim = blend(text, background);
            assert_eq!(cells.color(ch, text, background, true), dim, "{ch:?}");
        }
        for ch in ['a', '\u{24FF}', '\u{25A0}', '\u{E09F}', '\u{E0D8}'] {
            assert_ne!(cells.color(ch, text, background, false), text, "{ch:?}");
        }
    }

    /// Las cifras de la paleta son las que da el documento en «Texto atenuado».
    #[test]
    fn el_atenuado_llega_a_tres() {
        for (scheme, worst) in [(ColorScheme::Dark, "2.92"), (ColorScheme::Light, "2.58")] {
            let terminal = &Theme::for_scheme(scheme).terminal;
            let background = terminal.background.into();
            // El negro del modo oscuro se queda fuera: ya no se lee sin atenuar.
            let skip = usize::from(scheme == ColorScheme::Dark);
            let palette = terminal.ansi[skip..].iter().copied().map(Rgb::from);
            let dim = |text| contrast(blend(text, background), background);
            let lowest = palette.clone().map(dim).fold(f64::MAX, f64::min);
            assert_eq!(format!("{lowest:.2}"), worst, "{scheme:?}");

            for text in palette {
                let color = cells(4.5).color('a', text, background, true);
                let ratio = contrast(color, background);
                if dim(text) >= 3. {
                    assert_eq!(color, blend(text, background), "{text:?}");
                } else {
                    assert!((3.0..3.1).contains(&ratio), "{text:?}: {ratio}");
                }
            }
        }
        // Con un ajuste más bajo que 3, el atenuado baja con él.
        let (text, background) = (gray(0x40), gray(0x30));
        let color = cells(2.).color('a', text, background, true);
        assert!((2.0..2.1).contains(&contrast(color, background)));
    }

    /// En un terminal, el mismo color de texto va sobre la base, sobre una barra y sobre
    /// una selección.
    #[test]
    fn la_memoria_distingue_el_texto_y_el_fondo() {
        let mut remembering = cells(4.5);
        for text in [0x60, 0x58, 0x60] {
            for background in [0x50, 0x20, 0x70, 0x50] {
                let (text, background) = (gray(text), gray(background));
                let color = remembering.color('a', text, background, false);
                let fresh = cells(4.5).color('a', text, background, false);
                assert_eq!(color, fresh, "{text:?} sobre {background:?}");
                assert_ne!(color, text, "no se ha corregido");
            }
        }
        assert_eq!(remembering.memory.len(), 6);
    }

    #[test]
    fn la_memoria_acierta_y_tiene_tope() {
        let mut random = Random(0x7E12_CACE);
        let mut remembering = cells(4.5);
        let mut most = 0;
        for _ in 0..3 * MEMORY {
            let background = random.color();
            let text = random.near(background);
            for dim in [false, true, false] {
                let color = remembering.color('a', text, background, dim);
                assert_eq!(color, cells(4.5).color('a', text, background, dim));
            }
            most = most.max(remembering.memory.len());
        }
        assert_eq!(most, MEMORY);
    }
}
