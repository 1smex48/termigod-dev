//! Las letras que vienen con la app, con el sistema de texto de verdad de cada sistema y sin
//! abrir ninguna ventana.
//!
//! Va sin el arnés de tests de Rust (`harness = false`): GPUI solo deja preparar macOS en el
//! hilo principal, y el arnés lanza cada test en otro. Por eso contesta aquí a lo que pregunta
//! nextest, que es cómo se llaman los tests.
//!
//! Con `--mide` no comprueba nada: dice lo que tardan en cargarse y la memoria que ocupan, que es
//! de donde salen las cifras de la nota 0011.
//!
//! ```text
//! cargo test --release -p tg-ui --test letras -- --mide
//! ```

fn main() {
    let is_asked = |flag: &str| std::env::args().any(|arg| arg == flag);
    if is_asked("--mide") {
        tests::measure();
    } else if !is_asked("--list") {
        tests::run();
    } else if !is_asked("--ignored") {
        println!("letras: test");
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use gpui::{
        Font, FontFeatures, FontRun, FontStyle, FontWeight, LineLayout, PlatformTextSystem,
        TestAppContext, TestDispatcher, font, px,
    };
    use gpui_component::ActiveTheme;

    const NORMAL: (FontWeight, FontStyle) = (FontWeight::NORMAL, FontStyle::Normal);
    const ITALIC: (FontWeight, FontStyle) = (FontWeight::NORMAL, FontStyle::Italic);
    const TITLE: (FontWeight, FontStyle) = (FontWeight::SEMIBOLD, FontStyle::Normal);
    const TITLE_ITALIC: (FontWeight, FontStyle) = (FontWeight::SEMIBOLD, FontStyle::Italic);
    const BOLD: (FontWeight, FontStyle) = (FontWeight::BOLD, FontStyle::Normal);
    const BOLD_ITALIC: (FontWeight, FontStyle) = (FontWeight::BOLD, FontStyle::Italic);

    fn assets() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/fonts")
    }

    fn prepare() -> (Arc<dyn PlatformTextSystem>, TestAppContext) {
        // En Windows, con `true` da uno que no tiene letras.
        let system = gpui_platform::current_platform(!cfg!(windows)).text_system();
        let dispatcher = TestDispatcher::new(0);
        let cx = TestAppContext::build_with_text_system(dispatcher, None, system.clone());
        (system, cx)
    }

    pub fn run() {
        let (system, cx) = prepare();
        let problems = cx.update(|cx| tg_ui::init_with_fonts(&assets(), cx));
        assert_eq!(problems, []);
        // El kit acaba de elegir las suyas después.
        cx.run_until_parked();
        cx.update(|cx| {
            assert_eq!(cx.theme().font_family, "IBM Plex Sans");
            assert_eq!(cx.theme().mono_font_family, "Lilex");
        });

        cada_letra_sale_de_su_archivo(&system);
        sin_ligaduras_cada_caracter_es_el_suyo(&system);
        lo_que_tiene_lilex_sale_de_ella(&system);
    }

    /// Lo que se tarda en arrancar la interfaz sin las letras y con ellas, cada vez con un sistema
    /// de texto nuevo, y lo que crece el proceso al cargarlas y al usarlas.
    pub fn measure() {
        const TIMES: usize = 21;
        let mut kept = Vec::new();
        let mut start = |with_fonts: bool| -> Duration {
            let (system, cx) = prepare();
            let start = Instant::now();
            cx.update(|cx| {
                if with_fonts {
                    assert_eq!(tg_ui::init_with_fonts(&assets(), cx), []);
                } else {
                    tg_ui::init(cx);
                }
            });
            let took = start.elapsed();
            kept.push((system, cx));
            took
        };
        let ms = |time: Duration| time.as_secs_f64() * 1000.;
        for (what, with_fonts) in [("sin ellas", false), ("con ellas", true)] {
            let first = start(with_fonts);
            let mut rest: Vec<_> = (0..TIMES).map(|_| start(with_fonts)).collect();
            rest.sort();
            println!(
                "{what}: {:.2} ms la primera vez; después, {:.2} de mediana y {:.2} como mucho",
                ms(first),
                ms(rest[TIMES / 2]),
                ms(rest[TIMES - 1]),
            );
        }
        let (system, cx) = prepare();
        cx.update(tg_ui::init);
        let before = memory();
        cx.update(|cx| assert_eq!(tg_ui::init_with_fonts(&assets(), cx), []));
        let loaded = memory();
        for (family, style) in [
            ("IBM Plex Sans", NORMAL),
            ("IBM Plex Sans", TITLE),
            ("Lilex", NORMAL),
            ("Lilex", BOLD),
            ("Lilex", ITALIC),
            ("Lilex", BOLD_ITALIC),
        ] {
            layout(&system, &styled(family, style), "Termigod, 0123 -> áéíóúñ");
        }
        println!(
            "memoria: {} KiB más al cargarlas y {} más al usarlas",
            loaded - before,
            memory() - loaded
        );
    }

    /// La memoria de este proceso, en KiB: en Windows la privada, y en los demás la que tiene en
    /// uso.
    fn memory() -> i64 {
        let id = std::process::id();
        let output = if cfg!(windows) {
            let script = format!("(Get-Process -Id {id}).PrivateMemorySize64 / 1KB");
            Command::new("pwsh")
                .args(["-NoProfile", "-Command", &script])
                .output()
        } else {
            Command::new("ps")
                .args(["-o", "rss=", "-p", &id.to_string()])
                .output()
        };
        let text = String::from_utf8(output.unwrap().stdout).unwrap();
        text.trim().parse().unwrap()
    }

    fn styled(family: &'static str, (weight, style): (FontWeight, FontStyle)) -> Font {
        Font {
            weight,
            style,
            ..font(family)
        }
    }

    /// La del terminal: sin ligaduras y con las suyas detrás.
    fn terminal(style: (FontWeight, FontStyle)) -> Font {
        Font {
            features: FontFeatures::disable_ligatures(),
            fallbacks: tg_ui::terminal_fallbacks(false),
            ..styled("Lilex", style)
        }
    }

    /// A 1000 píxeles, que son las unidades en las que están dibujadas las dos.
    fn layout(system: &Arc<dyn PlatformTextSystem>, font: &Font, text: &str) -> LineLayout {
        let run = FontRun {
            len: text.len(),
            font_id: system.font_id(font).unwrap(),
        };
        system.layout_line(text, px(1000.), &[run])
    }

    /// Lo que avanza la «m» en cada archivo, leído de su tabla `hmtx`. En Plex es distinto en
    /// los cuatro: con una seminegrita inventada saldría el de la normal.
    fn cada_letra_sale_de_su_archivo(system: &Arc<dyn PlatformTextSystem>) {
        for (family, style, expected) in [
            ("IBM Plex Sans", NORMAL, 873.),
            ("IBM Plex Sans", ITALIC, 848.),
            ("IBM Plex Sans", TITLE, 888.),
            ("IBM Plex Sans", TITLE_ITALIC, 869.),
            ("Lilex", NORMAL, 600.),
            ("Lilex", ITALIC, 600.),
            ("Lilex", BOLD, 600.),
            ("Lilex", BOLD_ITALIC, 600.),
        ] {
            let width = f32::from(layout(system, &styled(family, style), "m").width);
            assert!(
                (width - expected).abs() < 0.5,
                "la «m» de {family} {style:?} mide {width} y no {expected}"
            );
        }
        // Las de Lilex miden lo mismo: se distinguen por el dibujo. GPUI no lo da en Linux.
        if cfg!(not(target_os = "linux")) {
            let drawn = [NORMAL, ITALIC, BOLD, BOLD_ITALIC].map(|style| {
                let id = system.font_id(&styled("Lilex", style)).unwrap();
                let glyph = system.glyph_for_char(id, 'm').unwrap();
                system.typographic_bounds(id, glyph).unwrap()
            });
            for (at, bounds) in drawn.iter().enumerate() {
                assert!(!drawn[..at].contains(bounds), "{drawn:?}");
            }
        }
    }

    fn sin_ligaduras_cada_caracter_es_el_suyo(system: &Arc<dyn PlatformTextSystem>) {
        let glyphs = |font: &Font, text: &str| -> Vec<_> {
            let layout = layout(system, font, text);
            let glyphs = layout.runs.iter().flat_map(|run| run.glyphs.iter());
            glyphs.map(|glyph| glyph.id).collect()
        };
        for style in [NORMAL, ITALIC, BOLD, BOLD_ITALIC] {
            let font = terminal(style);
            let id = system.font_id(&font).unwrap();
            for text in ["->", "!=", "=>", "www", "===", "<=", "fi", "0x1F", "&&"] {
                let own: Vec<_> = text
                    .chars()
                    .map(|letter| system.glyph_for_char(id, letter).unwrap())
                    .collect();
                assert_eq!(glyphs(&font, text), own, "«{text}», {style:?}");
            }
            // Y Lilex las tiene: con ellas puestas, estas tres salen con otro dibujo.
            for text in ["->", "!=", "=>"] {
                let with = glyphs(&styled("Lilex", style), text);
                assert_ne!(with, glyphs(&font, text), "«{text}», {style:?}");
            }
        }
    }

    fn lo_que_tiene_lilex_sale_de_ella(system: &Arc<dyn PlatformTextSystem>) {
        for style in [NORMAL, ITALIC, BOLD, BOLD_ITALIC] {
            let source = |text: &str| {
                let layout = layout(system, &terminal(style), text);
                let [run] = &layout.runs[..] else {
                    panic!("«{text}» sale de {} fuentes", layout.runs.len());
                };
                (run.font_id, run.glyphs[0].is_emoji, f32::from(layout.width))
            };
            let letter = source("a");
            for text in ["ñ", "€", "●", "→", "✓", "·", "•", "─", "█", "╱", "\u{e0b0}"]
            {
                assert_eq!(source(text), letter, "«{text}», {style:?}");
            }
        }
    }
}
