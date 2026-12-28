//! Con qué familias se escribe: las de `docs/identidad-visual.md`, punto 3.
//!
//! IBM Plex Sans y Lilex vienen con la app, en archivos aparte: [`load`] se las da a GPUI.
//! De la que falle no se carga nada, y sale entonces la primera de sus reservas que esté
//! instalada.

use std::borrow::Cow;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::LazyLock;

use gpui::{App, FontFallbacks, SharedString};
use sha2::{Digest as _, Sha256};

/// La de la interfaz y sus reservas, por orden. El documento dice «Segoe UI Variable»,
/// que en Windows son tres familias: esta es la de los tamaños de texto.
const INTERFACE: [&str; 3] = ["IBM Plex Sans", "Segoe UI Variable Text", "Segoe UI"];

/// La del terminal y el editor y sus reservas, por orden.
const MONO: [&str; 3] = ["Lilex", "Cascadia Mono", "Consolas"];

/// Las que vienen con la app, y cómo empieza el nombre de sus archivos en [`SUMS`].
const BUNDLED: [(&str, &str); 2] = [(INTERFACE[0], "ibm-plex-sans/"), (MONO[0], "lilex/")];

/// Una línea por archivo: su SHA-256, dos espacios y su nombre.
const SUMS: &str = include_str!("../assets/fonts/SHA256SUMS");

/// Un archivo por el que no se ha cargado una de las familias que vienen con la app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontProblem {
    /// Cuál, visto desde la carpeta de las fuentes: `lilex/Lilex-Bold.ttf`. Si es la familia
    /// entera, su carpeta.
    pub file: &'static str,
    /// Qué le pasa, en una palabra: `missing`, `unreadable`, `damaged` si no es el que viene
    /// con la app, o `rejected` si es el sistema quien no lo quiere.
    pub reason: &'static str,
}

/// Le da a GPUI las familias que vienen con la app, que están en `folder`. Devuelve las que
/// ha cargado y por qué faltan las demás.
///
/// Una familia se carga entera o no se carga: con una negrita de otra versión, o inventada por
/// el sistema, las columnas del terminal podrían no medir lo mismo. Y a GPUI solo le llegan los
/// archivos que son byte a byte los nuestros, porque lo que haga cada sistema con uno dañado no
/// está en nuestra mano.
pub(crate) fn load(folder: &Path, cx: &App) -> (Vec<&'static str>, Vec<FontProblem>) {
    let (mut loaded, mut problems) = (Vec::new(), Vec::new());
    for (family, start) in BUNDLED {
        let (mut fonts, before) = (Vec::new(), problems.len());
        for (file, sum) in files().filter(|(file, _)| file.starts_with(start)) {
            match read(&folder.join(file), sum) {
                Ok(font) => fonts.push(Cow::Owned(font)),
                Err(reason) => problems.push(FontProblem { file, reason }),
            }
        }
        if problems.len() > before {
            continue;
        }
        if cx.text_system().add_fonts(fonts).is_ok() {
            loaded.push(family);
        } else {
            problems.push(FontProblem {
                file: start,
                reason: "rejected",
            });
        }
    }
    (loaded, problems)
}

/// Los archivos de letra de [`SUMS`], sin las licencias, y el hash de cada uno.
fn files() -> impl Iterator<Item = (&'static str, &'static str)> {
    let pairs = SUMS.lines().filter_map(|line| line.split_once("  "));
    pairs
        .map(|(sum, file)| (file, sum))
        .filter(|(file, _)| file.ends_with(".ttf"))
}

fn read(file: &Path, sum: &str) -> Result<Vec<u8>, &'static str> {
    let bytes = fs::read(file).map_err(|error| match error.kind() {
        ErrorKind::NotFound => "missing",
        _ => "unreadable",
    })?;
    if hex(&bytes) == sum {
        Ok(bytes)
    } else {
        Err("damaged")
    }
}

/// El SHA-256 de `bytes`, como lo escribe `sha256sum`.
fn hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Pone en GPUI Kit las familias que haya: las que se han cargado o, si falta alguna, la
/// primera de sus reservas. Va después de preparar el kit.
///
/// Las reservas son solo de Windows, que es donde el documento dice cuáles son: en los demás
/// sistemas las elige el kit.
pub(crate) fn init(loaded: &[&'static str], cx: &mut App) {
    let mut available: Vec<String> = loaded.iter().map(|name| (*name).to_owned()).collect();
    if cfg!(windows) && loaded.len() < BUNDLED.len() {
        available.extend(cx.text_system().all_font_names());
    }
    gpui_component::Theme::update(cx, |kit| {
        if let Some(family) = first_installed(INTERFACE, &available) {
            kit.font_family = family;
        }
        if let Some(family) = first_installed(MONO, &available) {
            kit.mono_font_family = family;
        }
    });
}

fn first_installed(families: [&'static str; 3], installed: &[String]) -> Option<SharedString> {
    let is_installed = |family: &&str| installed.iter().any(|name| name == family);
    families.into_iter().find(is_installed).map(Into::into)
}

/// De qué fuentes salen los caracteres que no tiene la del terminal, según ocupen una
/// columna (`false`) o dos. `None` es que las elige el sistema.
///
/// Windows trae dos dibujos de muchos símbolos: el de Segoe UI Symbol, del color del
/// texto, y el de Segoe UI Emoji, de colores. Unicode dice cuál toca, y con eso mismo
/// reparte las columnas: `✔` y `⚠` son texto y ocupan una; `✅` y `😀`, emoji y ocupan dos.
/// Si elige Windows, `✔` sale de colores y encogido para que quepa en su columna.
pub fn terminal_fallbacks(wide: bool) -> Option<FontFallbacks> {
    const SYMBOL: &str = "Segoe UI Symbol";
    const EMOJI: &str = "Segoe UI Emoji";
    static ORDERS: LazyLock<[FontFallbacks; 2]> = LazyLock::new(|| {
        [[SYMBOL, EMOJI], [EMOJI, SYMBOL]]
            .map(|order| FontFallbacks::from_fonts(order.map(str::to_owned).to_vec()))
    });
    cfg!(windows).then(|| ORDERS[usize::from(wide)].clone())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use gpui::{
        Bounds, DevicePixels, Font, FontId, FontMetrics, FontRun, GlyphId, LineLayout,
        NoopTextSystem, Pixels, PlatformTextSystem, RenderGlyphParams, Size, TestAppContext,
        TextRenderingMode,
    };
    use gpui_component::ActiveTheme;

    use super::*;

    /// Las que están en el repositorio.
    fn assets() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/fonts")
    }

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn sale_la_primera_que_este_instalada() {
        let all = names(&["Consolas", "Lilex", "Cascadia Mono", "Arial"]);
        assert_eq!(first_installed(MONO, &all).unwrap(), "Lilex");
        let without = names(&["Consolas", "Cascadia Mono"]);
        assert_eq!(first_installed(MONO, &without).unwrap(), "Cascadia Mono");
        assert_eq!(
            first_installed(MONO, &names(&["Consolas"])).unwrap(),
            "Consolas"
        );
        assert_eq!(first_installed(MONO, &names(&["Lilex Nerd Font"])), None);
    }

    /// Una copia de [`assets`] en la carpeta temporal del sistema, que se borra al soltarla.
    struct Copy(PathBuf);

    impl Copy {
        fn new(name: &str) -> Self {
            let folder = format!("tg-ui-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(folder);
            for (file, _) in files() {
                let to = folder.join(file);
                fs::create_dir_all(to.parent().unwrap()).unwrap();
                fs::write(to, fs::read(assets().join(file)).unwrap()).unwrap();
            }
            Self(folder)
        }
    }

    impl Drop for Copy {
        fn drop(&mut self) {
            // Si no se puede, se queda en la carpeta temporal.
            _ = fs::remove_dir_all(&self.0);
        }
    }

    /// La de la interfaz y la del terminal que tiene el kit.
    fn families_of_kit(cx: &App) -> [SharedString; 2] {
        let kit = cx.theme();
        [kit.font_family.clone(), kit.mono_font_family.clone()]
    }

    /// Arranca con las letras de `folder`: las que quedan en el kit, y lo que ha ido mal.
    fn start(folder: &Path, cx: &mut TestAppContext) -> ([SharedString; 2], Vec<FontProblem>) {
        let problems = cx.update(|cx| crate::init_with_fonts(folder, cx));
        // Aparte: el kit acaba de elegir las suyas cuando acaba lo de antes.
        (cx.update(|cx| families_of_kit(cx)), problems)
    }

    /// El sistema de texto de los tests de GPUI, pero no quiere este archivo.
    struct Refuses(&'static str);

    impl PlatformTextSystem for Refuses {
        fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> gpui::Result<()> {
            let refused = fs::read(assets().join(self.0)).unwrap();
            if fonts.iter().any(|font| **font == *refused) {
                return Err(std::io::Error::other("no la quiere").into());
            }
            NoopTextSystem.add_fonts(fonts)
        }

        fn all_font_names(&self) -> Vec<String> {
            NoopTextSystem.all_font_names()
        }

        fn font_id(&self, font: &Font) -> gpui::Result<FontId> {
            NoopTextSystem.font_id(font)
        }

        fn font_metrics(&self, font: FontId) -> FontMetrics {
            NoopTextSystem.font_metrics(font)
        }

        fn typographic_bounds(&self, font: FontId, glyph: GlyphId) -> gpui::Result<Bounds<f32>> {
            NoopTextSystem.typographic_bounds(font, glyph)
        }

        fn advance(&self, font: FontId, glyph: GlyphId) -> gpui::Result<Size<f32>> {
            NoopTextSystem.advance(font, glyph)
        }

        fn glyph_for_char(&self, font: FontId, letter: char) -> Option<GlyphId> {
            NoopTextSystem.glyph_for_char(font, letter)
        }

        fn glyph_raster_bounds(
            &self,
            glyph: &RenderGlyphParams,
        ) -> gpui::Result<Bounds<DevicePixels>> {
            NoopTextSystem.glyph_raster_bounds(glyph)
        }

        fn rasterize_glyph(
            &self,
            glyph: &RenderGlyphParams,
            bounds: Bounds<DevicePixels>,
        ) -> gpui::Result<(Size<DevicePixels>, Vec<u8>)> {
            NoopTextSystem.rasterize_glyph(glyph, bounds)
        }

        fn layout_line(&self, text: &str, size: Pixels, runs: &[FontRun]) -> LineLayout {
            NoopTextSystem.layout_line(text, size, runs)
        }

        fn recommended_rendering_mode(&self, font: FontId, size: Pixels) -> TextRenderingMode {
            NoopTextSystem.recommended_rendering_mode(font, size)
        }
    }

    #[test]
    fn cada_archivo_es_el_apuntado_y_no_sobra_ninguno() {
        let mut expected = vec!["LEEME.md".to_owned(), "SHA256SUMS".to_owned()];
        for line in SUMS.lines() {
            let (sum, file) = line.split_once("  ").unwrap();
            assert_eq!(hex(&fs::read(assets().join(file)).unwrap()), sum, "{file}");
            expected.push(file.to_owned());
        }
        let mut found = Vec::new();
        for entry in fs::read_dir(assets()).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name().into_string().unwrap();
            if entry.path().is_file() {
                found.push(name);
                continue;
            }
            for file in fs::read_dir(entry.path()).unwrap() {
                let file = file.unwrap().file_name().into_string().unwrap();
                found.push(format!("{name}/{file}"));
            }
        }
        expected.sort();
        found.sort();
        assert_eq!(found, expected);
        // Cuatro letras de cada familia, y su licencia con ellas.
        for (_, start) in BUNDLED {
            let count = files().filter(|(file, _)| file.starts_with(start)).count();
            assert_eq!(count, 4, "{start}");
            let license = fs::read_to_string(assets().join(start).join("OFL.txt")).unwrap();
            assert!(license.starts_with("Copyright "), "{start}");
            assert!(license.contains("SIL OPEN FONT LICENSE Version 1.1"));
        }
    }

    #[gpui::test]
    fn salen_las_que_vienen_con_la_app(cx: &mut TestAppContext) {
        let (families, problems) = start(&assets(), cx);
        assert_eq!(families, ["IBM Plex Sans", "Lilex"]);
        assert_eq!(problems, []);
        // Cambiar de tema no las cambia.
        cx.update(|cx| {
            let theme = tg_settings::Theme::Dark;
            let settings = tg_settings::AppearanceSettings {
                theme,
                ..Default::default()
            };
            crate::set_appearance(settings, cx);
            assert_eq!(cx.theme().font_family, families[0]);
            assert_eq!(cx.theme().mono_font_family, families[1]);
        });
    }

    #[gpui::test]
    fn si_un_archivo_falta_o_esta_mal_no_se_carga_su_familia(cx: &mut TestAppContext) {
        const BOLD: &str = "lilex/Lilex-Bold.ttf";
        const TITLES: &str = "ibm-plex-sans/IBMPlexSans-SemiBold.ttf";
        cx.update(gpui_component::init);
        let of_kit = cx.update(|cx| families_of_kit(cx));
        type Spoil = fn(&Path);
        let cases: [(&str, Spoil, &str, &str); 6] = [
            (
                "falta",
                |file| fs::remove_file(file).unwrap(),
                BOLD,
                "missing",
            ),
            (
                "falta-otra",
                |file| fs::remove_file(file).unwrap(),
                TITLES,
                "missing",
            ),
            (
                "carpeta",
                |file| {
                    fs::remove_file(file).unwrap();
                    fs::create_dir(file).unwrap();
                },
                BOLD,
                "unreadable",
            ),
            (
                "vacio",
                |file| fs::write(file, "").unwrap(),
                TITLES,
                "damaged",
            ),
            (
                "cortado",
                |file| {
                    let bytes = fs::read(file).unwrap();
                    fs::write(file, &bytes[..bytes.len() / 2]).unwrap();
                },
                BOLD,
                "damaged",
            ),
            (
                "un-bit",
                |file| {
                    let mut bytes = fs::read(file).unwrap();
                    let middle = bytes.len() / 2;
                    bytes[middle] ^= 1;
                    fs::write(file, bytes).unwrap();
                },
                BOLD,
                "damaged",
            ),
        ];
        for (name, spoil, file, reason) in cases {
            let copy = Copy::new(name);
            spoil(&copy.0.join(file));
            // Cada vez con una aplicación nueva, que no recuerde las de antes.
            let mut cx = TestAppContext::build(cx.dispatcher.clone(), None);
            let (families, problems) = start(&copy.0, &mut cx);
            assert_eq!(problems, [FontProblem { file, reason }], "{name}");
            // La otra familia sale igual.
            let expected = if file == BOLD {
                ["IBM Plex Sans".into(), of_kit[1].clone()]
            } else {
                [of_kit[0].clone(), "Lilex".into()]
            };
            assert_eq!(families, expected, "{name}");
        }
    }

    #[gpui::test]
    fn si_el_sistema_no_quiere_un_archivo_no_se_carga_su_familia(cx: &mut TestAppContext) {
        cx.update(gpui_component::init);
        let [interface, mono] = cx.update(|cx| families_of_kit(cx));
        let cases: [(&str, &str, [SharedString; 2]); 2] = [
            (
                "ibm-plex-sans/IBMPlexSans-SemiBold.ttf",
                "ibm-plex-sans/",
                [interface, "Lilex".into()],
            ),
            (
                "lilex/Lilex-Bold.ttf",
                "lilex/",
                ["IBM Plex Sans".into(), mono],
            ),
        ];
        for (refused, file, expected) in cases {
            let mut cx = TestAppContext::build_with_text_system(
                cx.dispatcher.clone(),
                None,
                Arc::new(Refuses(refused)),
            );
            let (families, problems) = start(&assets(), &mut cx);
            let reason = "rejected";
            assert_eq!(problems, [FontProblem { file, reason }]);
            // La otra familia sale igual.
            assert_eq!(families, expected, "{file}");
        }
    }

    #[gpui::test]
    fn sin_la_carpeta_se_dice_de_cada_archivo_y_se_sigue(cx: &mut TestAppContext) {
        let (families, problems) = start("no-existe".as_ref(), cx);
        assert!(!families.contains(&"Lilex".into()), "{families:?}");
        assert!(problems.iter().all(|problem| problem.reason == "missing"));
        let named: Vec<_> = problems.iter().map(|problem| problem.file).collect();
        assert_eq!(named, files().map(|(file, _)| file).collect::<Vec<_>>());
        assert_eq!(named.len(), 8);
    }

    /// El sistema de texto de los tests de GPUI no tiene ninguna fuente.
    #[gpui::test]
    fn sin_ninguna_se_queda_la_del_kit(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            let of_kit = families_of_kit(cx);
            crate::init(cx);
            assert_eq!(families_of_kit(cx), of_kit);
        });
    }

    /// Con las letras de Windows de verdad.
    #[cfg(windows)]
    mod windows {
        use gpui::{FontWeight, font, px};

        use super::*;

        /// Con las que se mira de dónde sale cada carácter: una de Windows y la que viene con
        /// la app.
        const TERMINAL: [&str; 2] = ["Consolas", "Lilex"];

        fn system() -> Arc<dyn PlatformTextSystem> {
            // Con `true` da uno vacío. Este no abre ninguna ventana.
            gpui_platform::current_platform(false).text_system()
        }

        fn system_with_ours() -> Arc<dyn PlatformTextSystem> {
            let system = system();
            let ours = files().map(|(file, _)| fs::read(assets().join(file)).unwrap().into());
            system.add_fonts(ours.collect()).unwrap();
            system
        }

        /// Lo que mide `text` con `font` a 14 píxeles.
        fn width(system: &Arc<dyn PlatformTextSystem>, font: &Font, text: &str) -> f32 {
            let run = FontRun {
                len: text.len(),
                font_id: system.font_id(font).unwrap(),
            };
            system.layout_line(text, px(14.), &[run]).width.into()
        }

        /// La fuente de la que sale `text` si se pide con `family`, y si lleva colores.
        fn source(
            system: &Arc<dyn PlatformTextSystem>,
            family: &'static str,
            text: &str,
            wide: Option<bool>,
        ) -> (FontId, bool) {
            let font = Font {
                fallbacks: wide.and_then(terminal_fallbacks),
                ..font(family)
            };
            let run = FontRun {
                len: text.len(),
                font_id: system.font_id(&font).unwrap(),
            };
            let line = system.layout_line(text, px(14.), &[run]);
            let [run] = &line.runs[..] else {
                panic!("«{text}» sale de {} fuentes", line.runs.len());
            };
            (run.font_id, run.glyphs[0].is_emoji)
        }

        #[gpui::test]
        fn sin_las_de_la_app_el_kit_lleva_las_de_esta_maquina(cx: &mut TestAppContext) {
            let system = system();
            let cx = TestAppContext::build_with_text_system(
                cx.dispatcher.clone(),
                cx.test_function_name(),
                system.clone(),
            );
            cx.update(crate::init);
            cx.run_until_parked();
            let [interface, mono] = cx.update(|cx| families_of_kit(cx));
            // La primera de cada lista que esté, y no otra que también lo esté.
            let installed = system.all_font_names();
            let expected = first_installed(INTERFACE, &installed);
            assert_eq!(Some(&interface), expected.as_ref());
            let expected = first_installed(MONO, &installed);
            assert_eq!(Some(&mono), expected.as_ref());
            let width = |family: &SharedString, weight| {
                let font = Font {
                    weight,
                    ..font(family.clone())
                };
                width(&system, &font, "Termigod")
            };
            // Tiene el peso de los títulos, y no solo el normal y la negrita.
            let [normal, title, bold] =
                [FontWeight::NORMAL, FontWeight::SEMIBOLD, FontWeight::BOLD]
                    .map(|weight| width(&interface, weight));
            assert!(normal < title && title < bold, "{normal} {title} {bold}");
            assert_eq!(
                width(&mono, FontWeight::NORMAL),
                width(&mono, FontWeight::BOLD)
            );
        }

        /// Si el usuario tiene otra versión de una de las nuestras, sale la nuestra. Aquí la
        /// instalada es Arial, y la nuestra, una Lilex a la que se le cambia el nombre.
        #[test]
        fn la_que_se_carga_gana_a_la_instalada() {
            let utf16 = |text: &str| -> Vec<u8> {
                text.encode_utf16().flat_map(u16::to_be_bytes).collect()
            };
            let [old, new] = ["Lilex", "Arial"].map(utf16);
            let mut bytes = fs::read(assets().join("lilex/Lilex-Regular.ttf")).unwrap();
            for at in 0..bytes.len() - old.len() {
                if bytes[at..].starts_with(&old) {
                    bytes[at..at + new.len()].copy_from_slice(&new);
                }
            }
            let (without, with) = (system(), system());
            with.add_fonts(vec![bytes.into()]).unwrap();
            let [installed, ours] =
                [without, with].map(|system| width(&system, &font("Arial"), "i"));
            assert!(installed < 4., "{installed}");
            assert!((ours - 8.4).abs() < 0.01, "{ours}");
        }

        #[test]
        fn cada_simbolo_sale_de_la_suya() {
            let system = system_with_ours();
            let [symbol, emoji] = ["Segoe UI Symbol", "Segoe UI Emoji"]
                .map(|family| system.font_id(&font(family)).unwrap());
            for family in TERMINAL {
                let source = |text, wide| source(&system, family, text, wide);
                for text in ["✔", "⚠", "⏺", "✻", "✳", "⎿", "❯", "☐"] {
                    let found = source(text, Some(false));
                    assert_eq!(found, (symbol, false), "{text}, {family}");
                }
                for text in ["✅", "😀", "🚀"] {
                    let found = source(text, Some(true));
                    assert_eq!(found, (emoji, true), "{text}, {family}");
                }
                // Lo que se evita: que elija Windows.
                assert_eq!(source("✔", None), (emoji, true), "{family}");
            }
        }

        #[test]
        fn lo_que_no_tienen_esas_dos_lo_pone_windows() {
            let system = system_with_ours();
            for family in TERMINAL {
                let source = |wide| source(&system, family, "漢", wide);
                for wide in [false, true] {
                    assert_eq!(source(Some(wide)), source(None), "{family}");
                }
            }
        }

        #[test]
        fn lo_que_tiene_la_del_terminal_no_cambia() {
            let system = system_with_ours();
            for family in TERMINAL {
                for wide in [false, true] {
                    let source = |text| source(&system, family, text, Some(wide));
                    let letter = source("a");
                    for text in ["ñ", "─", "█", "→", "●"] {
                        assert_eq!(source(text), letter, "{text}, {family}");
                    }
                }
            }
        }
    }
}
