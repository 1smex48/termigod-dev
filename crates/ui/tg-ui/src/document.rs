//! Lo que comprueba que el código y `docs/identidad-visual.md` dicen lo mismo: cada
//! color, duración, curva, radio y medida de sus tablas, y cada cifra de contraste,
//! vuelta a calcular. También las tres medidas que solo están en el texto.
//!
//! Una tabla se busca por su cabecera, y cada test dice cuántas filas espera: si falta la
//! tabla, o le falta o le sobra una fila, falla.

use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

use gpui::{FontWeight, Pixels};
use tg_types::SessionState;
use tg_vt::{ColorScheme, Rgb};

use crate::motion::{self, Easing};
use crate::session::{self, ALL, session_label};
use crate::sizes::{self, TextSize};
use crate::{Theme, contrast};

/// Los dos modos, en el orden de las columnas del documento.
fn themes() -> [&'static Theme; 2] {
    [ColorScheme::Dark, ColorScheme::Light].map(Theme::for_scheme)
}

struct Table {
    header: &'static str,
    rows: Vec<Vec<String>>,
}

fn document() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/identidad-visual.md");
    std::fs::read_to_string(path).unwrap()
}

/// Los números de un párrafo que no está en ninguna tabla. Se busca por cómo empieza, y
/// tiene que estar una sola vez.
fn numbers_of_line(start: &str) -> Vec<f64> {
    let document = document();
    let lines = document.lines().filter(|line| line.starts_with(start));
    let lines = lines.collect::<Vec<_>>();
    assert_eq!(lines.len(), 1, "veces que está «{start}»");
    numbers(lines[0])
}

/// Un papel o un token del documento, con el color que le da el código.
type Named = (&'static str, fn(&Theme) -> Rgb);

impl Table {
    /// La tabla con esa cabecera, que tiene que estar una sola vez y tener `rows` filas.
    fn find(header: &'static str, rows: usize) -> Self {
        let document = document();
        let starts = document
            .lines()
            .enumerate()
            .filter_map(|(at, line)| (line == header).then_some(at))
            .collect::<Vec<_>>();
        assert_eq!(starts.len(), 1, "veces que está la tabla «{header}»");
        let cells = |line: &str| {
            line.trim_matches('|')
                .split('|')
                .map(|cell| cell.trim().to_owned())
                .collect::<Vec<_>>()
        };
        let found = document
            .lines()
            // La cabecera y la línea de guiones.
            .skip(starts[0] + 2)
            .take_while(|line| line.starts_with('|'))
            .map(cells)
            .collect::<Vec<_>>();
        assert_eq!(found.len(), rows, "filas de la tabla «{header}»");
        for row in &found {
            assert_eq!(row.len(), cells(header).len(), "«{header}»: {row:?}");
        }
        Self {
            header,
            rows: found,
        }
    }

    /// Las filas que se llaman como esos papeles, en su orden: son todas, y ninguna más.
    fn named<T: Copy>(&self, names: &[(&str, T)]) -> Vec<(&[String], T)> {
        let found = self
            .rows
            .iter()
            .map(|row| row[0].trim_matches('`'))
            .collect::<Vec<_>>();
        let expected = names.iter().map(|(name, _)| *name).collect::<Vec<_>>();
        assert_eq!(found, expected, "filas de la tabla «{}»", self.header);
        let values = names.iter().map(|(_, value)| *value);
        self.rows.iter().map(Vec::as_slice).zip(values).collect()
    }

    /// Comprueba dos columnas de color, la del modo oscuro y la del claro.
    fn check_colors(&self, columns: [usize; 2], names: &[Named]) {
        for (row, color) in self.named(names) {
            for (theme, column) in themes().into_iter().zip(columns) {
                let expected = vec![color(theme)];
                assert_eq!(colors(&row[column]), expected, "{} de {row:?}", row[column]);
            }
        }
    }
}

/// Los `#RRGGBB` de un texto.
fn colors(text: &str) -> Vec<Rgb> {
    text.split('#')
        .skip(1)
        .map(|rest| {
            let value = u32::from_str_radix(&rest[..6], 16).unwrap();
            let [_, r, g, b] = value.to_be_bytes();
            Rgb::new(r, g, b)
        })
        .collect()
}

/// Los números de un texto, con la coma de los decimales y el punto de los miles.
fn numbers(text: &str) -> Vec<f64> {
    text.replace('.', "")
        .replace(',', ".")
        .split(|ch: char| !ch.is_ascii_digit() && ch != '.')
        .filter_map(|number| number.trim_matches('.').parse().ok())
        .collect()
}

/// Comprueba que las cifras de una celda son los contrastes de esas parejas.
fn check_contrast(what: &str, cell: &str, pairs: &[(Rgb, Rgb)]) {
    let expected = pairs
        .iter()
        .map(|(a, b)| format!("{:.2}", contrast(*a, *b)).replace('.', ","))
        .collect::<Vec<_>>();
    let found = cell
        .split(['·', '/'])
        .map(|figure| figure.trim().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(found, expected, "el contraste de {what}");
}

/// Un color contra la base, el panel y la fila bajo el cursor.
fn on_surfaces(theme: &Theme, color: Rgb) -> [(Rgb, Rgb); 3] {
    let surface = theme.surface;
    [surface.base, surface.panel, surface.hover].map(|under| (color, under.into()))
}

fn px(value: Pixels) -> f64 {
    f64::from(f32::from(value))
}

#[test]
fn tonos() {
    Table::find("| Papel | Modo oscuro | Modo claro |", 7).check_colors(
        [1, 2],
        &[
            ("Base", |theme| theme.surface.base.into()),
            ("Panel", |theme| theme.surface.panel.into()),
            ("Fila bajo el cursor", |theme| theme.surface.hover.into()),
            ("Borde", |theme| theme.border.separator.into()),
            ("Texto", |theme| theme.text.primary.into()),
            ("Texto secundario", |theme| theme.text.secondary.into()),
            ("Texto terciario", |theme| theme.text.tertiary.into()),
        ],
    );

    let table = Table::find("| Texto | Modo oscuro | Modo claro |", 3);
    let texts: [Named; 3] = [
        ("Principal", |theme| theme.text.primary.into()),
        ("Secundario", |theme| theme.text.secondary.into()),
        ("Terciario", |theme| theme.text.tertiary.into()),
    ];
    for (row, color) in table.named(&texts) {
        for (theme, cell) in themes().into_iter().zip(&row[1..]) {
            check_contrast(&row[0], cell, &on_surfaces(theme, color(theme)));
        }
    }
}

/// Las tablas de lo que se probó antes de elegir: no están en el código, salvo lo
/// elegido, pero sus cifras también se calculan.
#[test]
fn candidatos_de_base_y_de_granate() {
    let garnet = Rgb::from(themes()[0].accent.fill);
    let primary = Rgb::from(themes()[1].text.primary);
    let bases = Table::find(
        "| Candidato | Brillo | Base | Panel | Fila bajo el cursor | Borde | Texto secundario | Texto terciario |",
        4,
    );
    for row in &bases.rows {
        let brightness = 100. * (contrast(colors(&row[2])[0], Rgb::new(0, 0, 0)) * 0.05 - 0.05);
        let brightness = format!("{brightness:.0} %");
        assert_eq!(row[1], brightness, "el brillo de {}", row[0]);
    }
    let chosen = &bases.rows[2];
    assert!(chosen[0].contains("el elegido"), "{chosen:?}");
    let light = themes()[1];
    let expected = [
        light.surface.base,
        light.surface.panel,
        light.surface.hover,
        light.border.separator,
        light.text.secondary,
        light.text.tertiary,
    ];
    let found = chosen[2..].iter().map(|cell| colors(cell)[0]);
    assert!(found.eq(expected.map(Rgb::from)), "{chosen:?}");

    let table = Table::find(
        "| Candidato | Principal | Secundario | Terciario | Granate `#43141B` |",
        3,
    );
    // La primera base, la blanca, no tiene cifras.
    for (row, base) in table.rows.iter().zip(&bases.rows[1..]) {
        assert!(base[0].contains(&row[0]), "{} no es {}", row[0], base[0]);
        let under = [2, 3, 4].map(|column| colors(&base[column])[0]);
        let texts = [primary, colors(&base[6])[0], colors(&base[7])[0], garnet];
        for (cell, text) in row[1..].iter().zip(texts) {
            check_contrast(&row[0], cell, &under.map(|under| (text, under)));
        }
    }

    let table = Table::find(
        "| Candidato | Tono | Contra la base negra | Contra el panel oscuro | Beige encima | Sobre blanco |",
        4,
    );
    let dark = themes()[0];
    let against = [
        dark.surface.base.into(),
        dark.surface.panel.into(),
        dark.text.primary.into(),
        Rgb::new(255, 255, 255),
    ];
    for row in &table.rows {
        let color = colors(&row[1])[0];
        for (cell, against) in row[2..].iter().zip(against) {
            check_contrast(&row[0], cell, &[(color, against)]);
        }
    }
    assert_eq!(colors(&table.rows[3][1]), [garnet], "el elegido");
}

#[test]
fn tokens_del_reparto() {
    Table::find("| Token | Papel | Oscuro | Claro |", 11).check_colors(
        [2, 3],
        &[
            ("accent.fill", |theme| theme.accent.fill.into()),
            ("accent.line", |theme| theme.accent.line.into()),
            ("text.on_accent", |theme| theme.text.on_accent.into()),
            ("text.on_accent.secondary", |theme| {
                theme.text.on_accent_secondary.into()
            }),
            ("selection.bar.unfocused", |theme| {
                theme.selection.bar_unfocused.into()
            }),
            ("focus.ring", |theme| theme.focus.ring.into()),
            ("border.control", |theme| theme.border.control.into()),
            ("status.success", |theme| theme.status.success.into()),
            ("status.warning", |theme| theme.status.warning.into()),
            ("status.error", |theme| theme.status.error.into()),
            ("status.info", |theme| theme.status.info.into()),
        ],
    );
}

#[test]
fn contraste_de_los_pares() {
    type Pairs = fn(&Theme) -> Vec<(Rgb, Rgb)>;
    let rows: [(&str, Pairs); 12] = [
        ("Texto principal sobre el relleno granate", |theme| {
            vec![(theme.text.on_accent.into(), theme.accent.fill.into())]
        }),
        ("Texto secundario sobre el relleno granate", |theme| {
            let text = theme.text.on_accent_secondary;
            vec![(text.into(), theme.accent.fill.into())]
        }),
        (
            "Texto terciario sobre el relleno granate (por eso no se usa)",
            |theme| vec![(theme.text.tertiary.into(), theme.accent.fill.into())],
        ),
        ("Relleno granate contra la base · el panel", |theme| {
            on_surfaces(theme, theme.accent.fill.into())[..2].to_vec()
        }),
        (
            "Barra de la selección con foco sobre la base · el panel",
            |theme| on_surfaces(theme, theme.accent.line.into())[..2].to_vec(),
        ),
        (
            "Barra de la selección sin foco sobre la fila bajo el cursor",
            |theme| on_surfaces(theme, theme.selection.bar_unfocused.into())[2..].to_vec(),
        ),
        ("Anillo de foco sobre base · panel · fila", |theme| {
            on_surfaces(theme, theme.focus.ring.into()).to_vec()
        }),
        ("Borde de un control sobre base · panel · fila", |theme| {
            on_surfaces(theme, theme.border.control.into()).to_vec()
        }),
        (
            "Éxito, texto e icono, sobre base · panel · fila",
            |theme| on_surfaces(theme, theme.status.success.into()).to_vec(),
        ),
        (
            "Aviso, texto e icono, sobre base · panel · fila",
            |theme| on_surfaces(theme, theme.status.warning.into()).to_vec(),
        ),
        (
            "Error, texto e icono, sobre base · panel · fila",
            |theme| on_surfaces(theme, theme.status.error.into()).to_vec(),
        ),
        (
            "Información, texto e icono, sobre base · panel · fila",
            |theme| on_surfaces(theme, theme.status.info.into()).to_vec(),
        ),
    ];
    // Lo que es texto pide 4,5; lo demás, 3.
    let mins = [4.5, 4.5, 4.5, 3., 3., 3., 3., 3., 4.5, 4.5, 4.5, 4.5];
    // Lo que el documento dice que no se usa en el modo claro no lleva cifra.
    let without_figure = [(2, "—"), (4, "sin barra")];

    let table = Table::find("| Par | Oscuro | Claro | Mínimo |", 12);
    for (at, (row, pairs)) in table.named(&rows).into_iter().enumerate() {
        let [dark, light] = themes();
        check_contrast(&row[0], &row[1], &pairs(dark));
        match without_figure.iter().find(|(row, _)| *row == at) {
            Some((_, text)) => assert_eq!(row[2], *text, "{}", row[0]),
            None => check_contrast(&row[0], &row[2], &pairs(light)),
        }
        // Lo aprobado llega a su mínimo sin redondear. Las dos que no, lo dicen.
        let approved: &[&Theme] = match at {
            2 => &[],
            3 => &[light],
            4 => &[dark],
            _ => &[dark, light],
        };
        let min = numbers(&row[3])[0];
        assert_eq!(min, mins[at], "el mínimo de {}", row[0]);
        for theme in approved {
            for (a, b) in pairs(theme) {
                assert!(contrast(a, b) >= min, "{} no llega a {min}", row[0]);
            }
        }
    }
}

/// Cada familia, con la versión que llevan dentro sus archivos y las letras que se reparten.
#[test]
fn tipografia() {
    let header =
        "| Papel | Familia | Versión | Archivos | Licencia | Descarga oficial | Si no está |";
    let table = Table::find(header, 2);
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/fonts");
    let folders = [
        ("Interfaz", "ibm-plex-sans"),
        ("Terminal y editor", "lilex"),
    ];
    for (row, folder) in table.named(&folders) {
        let mut found = Vec::new();
        for file in std::fs::read_dir(assets.join(folder)).unwrap() {
            let file = file.unwrap();
            let name = file.file_name().into_string().unwrap();
            let Some(name) = name.strip_suffix(".ttf") else {
                continue;
            };
            let bytes = std::fs::read(file.path()).unwrap();
            // Así van los nombres dentro del archivo: en UTF-16, con el byte alto delante.
            let has = |text: &str| {
                let text: Vec<_> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
                bytes.windows(text.len()).any(|part| part == text)
            };
            assert!(has(&row[1]), "{name} no es {}", row[1]);
            let version = format!("Version {}", row[2]);
            assert!(has(&version), "{name} no es la {version}");
            let (family, style) = name.split_once('-').unwrap();
            assert_eq!(family, row[1].replace(' ', ""));
            found.push(style.to_owned());
        }
        let expected = row[3]
            .replace(" y ", ", ")
            .replace("Bold Italic", "BoldItalic");
        let mut expected: Vec<_> = expected.split(", ").collect();
        found.sort();
        expected.sort();
        assert_eq!(found, expected, "{folder}");
    }
}

#[test]
fn terminal() {
    let table = Table::find(
        "| Papel | Oscuro | Claro | Contraste oscuro | Contraste claro |",
        5,
    );
    type Roles = fn(&Theme) -> Vec<Rgb>;
    let rows: [(&str, Roles); 5] = [
        ("Fondo", |theme| vec![theme.terminal.background.into()]),
        ("Texto por defecto", |theme| {
            vec![theme.terminal.text.into()]
        }),
        ("Cursor de bloque, y carácter bajo él", |theme| {
            let terminal = &theme.terminal;
            vec![terminal.cursor.into(), terminal.cursor_text.into()]
        }),
        ("Selección: fondo, y texto forzado", |theme| {
            let terminal = &theme.terminal;
            vec![terminal.selection.into(), terminal.selection_text.into()]
        }),
        (
            "Texto atenuado (SGR 2): 66 % del color y 34 % del fondo",
            |theme| {
                // Con el ajuste apagado, el color atenuado sale sin corregir.
                let mut cells = crate::CellText::new(tg_settings::MinContrast::new(1.).unwrap());
                let terminal = &theme.terminal;
                let (text, background) = (terminal.text.into(), terminal.background.into());
                vec![cells.color('a', text, background, true)]
            },
        ),
    ];
    for (row, roles) in table.named(&rows) {
        for (theme, column) in themes().into_iter().zip([1, 2]) {
            let roles = roles(theme);
            assert_eq!(colors(&row[column]), roles, "{}", row[0]);
            let background = Rgb::from(theme.terminal.background);
            let cell = &row[column + 2];
            match roles[..] {
                [color] if color == background => assert_eq!(cell, "—"),
                [color] => check_contrast(&row[0], cell, &[(color, background)]),
                [a, b] => check_contrast(&row[0], cell, &[(a, b)]),
                _ => unreachable!(),
            }
        }
    }

    let header = "| Índice | Color | Oscuro | Contraste | Claro | Contraste |";
    for (index, row) in Table::find(header, 16).rows.iter().enumerate() {
        assert_eq!(row[0], index.to_string(), "{row:?}");
        for (theme, column) in themes().into_iter().zip([2, 4]) {
            let color = Rgb::from(theme.terminal.ansi[index]);
            assert_eq!(colors(&row[column]), [color], "{row:?}");
            let pair = (color, theme.terminal.background.into());
            check_contrast(&row[1], &row[column + 1], &[pair]);
        }
    }
}

#[test]
fn resaltado_de_sintaxis() {
    let table = Table::find(
        "| Captura | Oscuro | Claro | Estilo | Oscuro: base / peor | Claro: base / peor |",
        41,
    );
    let captures = crate::theme::Syntax::CAPTURES.map(|capture| (capture, ()));
    for (row, ()) in table.named(&captures) {
        for (theme, column) in themes().into_iter().zip([1, 2]) {
            let style = theme.syntax.style(row[0].trim_matches('`')).unwrap();
            let color = Rgb::from(style.color);
            assert_eq!(colors(&row[column]), [color], "{row:?}");

            let flags = [
                (style.italic, "cursiva"),
                (style.bold, "negrita"),
                (style.underline, "subrayado"),
            ];
            let styles = flags.iter().filter(|flag| flag.0).map(|flag| flag.1);
            let styles = styles.collect::<Vec<_>>().join(" ");
            assert_eq!(row[3].trim_matches('—'), styles, "{row:?}");

            let worst = [
                theme.editor.active_line,
                theme.editor.selection,
                theme.diff.added_line,
                theme.diff.removed_line,
                theme.diff.added_word,
                theme.diff.removed_word,
            ]
            .map(Rgb::from)
            .into_iter()
            .min_by(|a, b| contrast(color, *a).total_cmp(&contrast(color, *b)))
            .unwrap();
            let base = Rgb::from(theme.surface.base);
            let pairs = [(color, base), (color, worst)];
            check_contrast(&row[0], &row[column + 3], &pairs);
        }
    }
}

#[test]
fn fondos_y_marcas_del_editor_y_del_diff() {
    let header =
        "| Token | Oscuro | Claro | Contraste del texto principal encima, oscuro · claro |";
    let names: [Named; 9] = [
        ("Línea activa", |theme| theme.editor.active_line.into()),
        ("Selección", |theme| theme.editor.selection.into()),
        ("Línea añadida", |theme| theme.diff.added_line.into()),
        ("Línea quitada", |theme| theme.diff.removed_line.into()),
        ("Palabra añadida", |theme| theme.diff.added_word.into()),
        ("Palabra quitada", |theme| theme.diff.removed_word.into()),
        ("Marca de añadido en el margen", |theme| {
            theme.diff.added_mark.into()
        }),
        ("Marca de quitado en el margen", |theme| {
            theme.diff.removed_mark.into()
        }),
        ("Marca de cambiado en el margen", |theme| {
            theme.diff.changed_mark.into()
        }),
    ];
    let table = Table::find(header, 9);
    table.check_colors([1, 2], &names);
    for (row, color) in table.named(&names) {
        let (cell, on_base) = match row[3].strip_prefix("sobre la base: ") {
            Some(figures) => (figures, true),
            None => (row[3].as_str(), false),
        };
        assert_eq!(on_base, row[0].starts_with("Marca"), "{row:?}");
        let pairs = themes().map(|theme| {
            let other = if on_base {
                theme.surface.base
            } else {
                theme.text.primary
            };
            (color(theme), other.into())
        });
        check_contrast(&row[0], cell, &pairs);
    }
}

#[test]
fn estados_de_una_sesion() {
    let table = Table::find(
        "| Estado | Icono | Texto | Color del icono, oscuro / claro | Contraste del icono sobre base · panel · fila, oscuro / claro | Movimiento |",
        6,
    );
    let ended = |exit_code| SessionState::Ended { exit_code };
    // Los estados de cada fila, en el orden en el que su celda da los nombres.
    let states: [(&str, &[SessionState]); 6] = [
        ("Trabajando", &[SessionState::Working]),
        (
            "Necesita respuesta",
            &[SessionState::NeedsAnswer { reason: None }],
        ),
        (
            "Lista para revisar",
            &[false, true].map(|failed| SessionState::ReadyForReview { failed }),
        ),
        ("Inactiva", &[SessionState::Idle]),
        (
            "Terminada",
            // El último es el de cerrar la consola en Windows, que es negativo.
            &[None, Some(1), Some(-1_073_741_510)].map(ended),
        ),
        (
            "Sin estado (propuesta del 2026-12-27)",
            &[SessionState::Unknown],
        ),
    ];
    for (row, states) in table.named(&states) {
        let icons = states.iter().map(|state| session::icon(*state));
        let icons = icons.collect::<HashSet<_>>();
        assert_eq!(icons.len(), 1, "un icono por fila: {row:?}");
        // El de «trabajando» son los tres puntos.
        if let Some(icon) = icons.into_iter().flatten().next() {
            let named = row[1].split('`').nth(1).unwrap();
            assert_eq!(icon.path(), format!("icons/{named}.svg"), "{row:?}");
        } else {
            assert!(row[1].starts_with("Tres puntos"), "{row:?}");
        }

        let names = row[2].split('"').skip(1).step_by(2).collect::<Vec<_>>();
        let labels = states.iter().map(|state| session_label(*state));
        let labels = labels.map(|label| label.replace("(código 1)", "(código N)"));
        assert_eq!(names, labels.collect::<Vec<_>>(), "{row:?}");
        let bold = states.iter().all(|state| session::is_bold(*state));
        assert_eq!(row[2].contains("seminegrita"), bold, "{row:?}");

        for state in states {
            let icon_color = |theme| Rgb::from(session::Colors::of(*state, theme, false).icon);
            if row[3] == "Texto terciario" {
                assert_eq!(row[4], "Los de inactiva", "{row:?}");
                let tertiary = themes().map(|theme| Rgb::from(theme.text.tertiary));
                assert_eq!(themes().map(icon_color), tertiary, "{state:?}: {row:?}");
                continue;
            }
            assert_eq!(colors(&row[3]), themes().map(icon_color), "{state:?}");
            let pairs = themes().map(|theme| on_surfaces(theme, icon_color(theme)));
            check_contrast(&row[0], &row[4], pairs.as_flattened());
        }
    }
    // Lo que el usuario todavía no ha visto lo dice.
    assert!(table.rows[2][2].contains("(propuesta del 2026-12-27)"));

    // Las medidas y los tiempos que hay en las demás columnas, y el punto del final de la
    // fila, que está debajo de la tabla.
    let [working, attention] = [&table.rows[0], &table.rows[1]];
    assert_eq!(numbers(&working[1]), [px(sizes::WORKING_DOT)]);
    let step = motion::STEP_WORKING.as_secs_f64() * 1000.;
    assert_eq!(numbers(&working[5])[0], step);
    let pulses = motion::DURATION_ATTENTION.as_secs_f64();
    assert_eq!(numbers(&attention[5]), [px(sizes::INDICATOR), pulses]);
    let dot = numbers_of_line("- **\"Necesita respuesta\" lleva tres señales");
    assert_eq!(dot, [px(sizes::ATTENTION_DOT)]);
}

/// Lo que se pinta del estado de una sesión llega a su mínimo en los dos modos: el texto, a
/// 4,5, y el icono y los tres puntos, a 3. También en una fila seleccionada.
#[test]
fn el_estado_de_una_sesion_se_ve() {
    for (theme, state) in themes()
        .into_iter()
        .flat_map(|theme| ALL.map(|state| (theme, state)))
    {
        let surface = theme.surface;
        let plain = [surface.base, surface.panel, surface.hover].map(|under| (under, false));
        for (under, on_accent) in plain.into_iter().chain([(theme.accent.fill, true)]) {
            let colors = session::Colors::of(state, theme, on_accent);
            for (what, color, min) in [
                ("el icono", colors.icon, 3.),
                ("un punto sin resaltar", colors.unlit, 3.),
                ("el nombre", colors.name, 4.5),
                ("lo que va detrás", colors.rest, 4.5),
            ] {
                let found = contrast(color, under);
                assert!(
                    found >= min,
                    "{what} de {state:?} en {:?}, sobre {under:?}: {found:.2}",
                    theme.scheme
                );
            }
            if state == SessionState::Working {
                // Cuánto se distinguen está en la nota 0011: el documento no fija un mínimo.
                assert_ne!(
                    colors.icon, colors.unlit,
                    "el punto resaltado es del mismo color que los otros dos"
                );
            }
        }
    }
}

/// Los colores de la línea de estado que el punto 7 no da en una columna de su tabla: el
/// nombre, la hora, los dos puntos sin resaltar y todo lo que va sobre el relleno granate.
#[test]
fn colores_de_la_linea_de_estado() {
    for (theme, state) in themes()
        .into_iter()
        .flat_map(|theme| ALL.map(|state| (theme, state)))
    {
        let text = theme.text;
        let words = match state {
            SessionState::Idle | SessionState::Ended { .. } | SessionState::Unknown => {
                text.tertiary
            }
            _ => text.secondary,
        };
        let what = format!("{state:?} en {:?}", theme.scheme);
        let colors = session::Colors::of(state, theme, false);
        assert_eq!(colors.name, words, "el nombre de {what}");
        assert_eq!(colors.rest, words, "lo que va detrás de {what}");
        assert_eq!(colors.unlit, text.tertiary, "un punto sin resaltar, {what}");

        let what = format!("{what}, sobre el granate");
        let colors = session::Colors::of(state, theme, true);
        let secondary = text.on_accent_secondary;
        assert_eq!(colors.icon, text.on_accent, "el icono de {what}");
        assert_eq!(colors.name, text.on_accent, "el nombre de {what}");
        assert_eq!(colors.rest, secondary, "lo que va detrás de {what}");
        assert_eq!(colors.unlit, secondary, "un punto sin resaltar, {what}");
    }
}

#[test]
fn colores_de_las_graficas() {
    let table = Table::find(
        "| Posición | Oscuro | Contraste sobre base · panel | Claro | Contraste sobre base · panel |",
        6,
    );
    for (at, row) in table.rows.iter().enumerate() {
        assert_eq!(row[0], (at + 1).to_string(), "{row:?}");
        for (theme, column) in themes().into_iter().zip([1, 3]) {
            let color = Rgb::from(theme.chart.series[at]);
            assert_eq!(colors(&row[column]), [color], "{row:?}");
            let pairs = &on_surfaces(theme, color)[..2];
            check_contrast(&row[0], &row[column + 1], pairs);
        }
    }

    let table = Table::find(
        "| Paso | Oscuro | Contraste sobre base | Claro | Contraste sobre base |",
        5,
    );
    for (at, row) in table.rows.iter().enumerate() {
        assert_eq!(row[0], (at + 1).to_string(), "{row:?}");
        for (theme, column) in themes().into_iter().zip([1, 3]) {
            let color = Rgb::from(theme.chart.heat[at]);
            assert_eq!(colors(&row[column]), [color], "{row:?}");
            let pairs = &on_surfaces(theme, color)[..1];
            check_contrast(&row[0], &row[column + 1], pairs);
        }
    }
    for theme in themes() {
        assert_eq!(theme.chart.heat_empty, theme.surface.hover);
    }
}

#[test]
fn duraciones_y_distancias() {
    let ms = |duration: Duration| duration.as_secs_f64() * 1000.;
    let pulse = motion::DURATION_ATTENTION / motion::ATTENTION_PULSES;
    let table = Table::find("| Token | Valor | Uso |", 11);
    let tokens: [(&str, &[f64]); 11] = [
        ("duration.instant", &[ms(motion::DURATION_INSTANT)]),
        ("duration.fast", &[ms(motion::DURATION_FAST)]),
        ("duration.normal", &[ms(motion::DURATION_NORMAL)]),
        ("duration.slow", &[ms(motion::DURATION_SLOW)]),
        (
            "duration.attention",
            &[ms(motion::DURATION_ATTENTION), ms(pulse)],
        ),
        ("step.working", &[ms(motion::STEP_WORKING)]),
        ("delay.tooltip", &[ms(motion::DELAY_TOOLTIP)]),
        ("blink.interval", &[ms(motion::BLINK_INTERVAL)]),
        ("blink.idle_timeout", &[ms(motion::BLINK_IDLE_TIMEOUT)]),
        ("distance.short", &[px(motion::DISTANCE_SHORT)]),
        ("distance.medium", &[px(motion::DISTANCE_MEDIUM)]),
    ];
    for (row, expected) in table.named(&tokens) {
        // Detrás del valor de `blink.interval` hay una frase, con sus fechas.
        let value = row[1].split(". ").next().unwrap();
        assert_eq!(numbers(value), expected, "{row:?}");
        let unit = if row[0].contains("distance") {
            " px"
        } else {
            " ms"
        };
        assert!(value.contains(unit), "{row:?}");
    }
    assert_eq!(motion::ATTENTION_PULSES, 2);
    assert!(table.rows[4][1].contains("dos pulsos"));
    assert_eq!(motion::WORKING_STEPS, 3);
    assert!(table.rows[5][1].contains("ciclos de tres pasos"));
}

#[test]
fn curvas() {
    let tokens: [(&str, Easing); 4] = [
        ("easing.enter", motion::EASING_ENTER),
        ("easing.exit", motion::EASING_EXIT),
        ("easing.move", motion::EASING_MOVE),
        ("easing.attention", motion::EASING_ATTENTION),
    ];
    let table = Table::find("| Token | Curva | Uso |", 4);
    for (row, easing) in table.named(&tokens) {
        let [x1, y1, x2, y2] = easing.points;
        let expected = format!("`cubic-bezier({x1}, {y1}, {x2}, {y2})`");
        assert_eq!(row[1], expected, "{}", row[0]);
    }
}

#[test]
fn radios() {
    let table = Table::find("| Token | Valor | Dónde |", 4);
    let expected = [
        ("radius.none", Some(sizes::RADIUS_NONE)),
        ("radius.control", Some(sizes::RADIUS_CONTROL)),
        ("radius.overlay", Some(sizes::RADIUS_OVERLAY)),
        ("radius.full", None),
    ];
    for (row, radius) in table.named(&expected) {
        match radius {
            Some(radius) => assert_eq!(row[1], format!("{} px", px(radius)), "{row:?}"),
            None => {
                assert_eq!(row[1], "Mitad del lado");
                assert_eq!(sizes::radius_full(gpui::px(6.)), gpui::px(3.));
            }
        }
    }
}

/// De cada fila, todos los números, en su orden.
#[test]
fn densidad() {
    let text = |text: TextSize| vec![px(text.size), px(text.line_height)];
    let all = |sizes: &[Pixels]| sizes.iter().copied().map(px).collect::<Vec<_>>();
    // Lo que medirían los tres controles del kit con el texto por tamaño base.
    let with_text_as_base = [sizes::CONTROL_TINY, sizes::CONTROL_SMALL, sizes::CONTROL]
        .map(|control| px(control) * px(sizes::TEXT.size) / px(sizes::REM));

    let rows: [(&str, Vec<f64>); 19] = [
        (
            "Tamaño base (`rem`)",
            [
                all(&[
                    sizes::REM,
                    sizes::CONTROL_TINY,
                    sizes::CONTROL_SMALL,
                    sizes::CONTROL,
                    sizes::REM,
                    sizes::TEXT.size,
                    sizes::TEXT.size,
                ]),
                with_text_as_base.to_vec(),
            ]
            .concat(),
        ),
        ("Texto de la interfaz", text(sizes::TEXT)),
        (
            "Texto pequeño: horas, etiquetas secundarias",
            text(sizes::TEXT_SMALL),
        ),
        ("Títulos de sección", text(sizes::TEXT_HEADING)),
        (
            "Cifras grandes del panel de consumo",
            text(sizes::TEXT_FIGURE),
        ),
        (
            "Terminal y editor",
            vec![
                px(sizes::TERMINAL_FONT_SIZE),
                px(sizes::TEXT_EDITOR.line_height),
                1.2,
            ],
        ),
        (
            "Barra de título, pestañas y cabeceras de panel",
            all(&[sizes::BAR_HEIGHT]),
        ),
        ("Barra de estado", all(&[sizes::STATUS_BAR_HEIGHT])),
        (
            "Fila de una línea en listas y menús",
            all(&[
                sizes::ROW_HEIGHT,
                sizes::ROW_PADDING_Y,
                sizes::ROW_PADDING_X,
            ]),
        ),
        (
            "Fila de sesión en la barra lateral, de dos líneas",
            all(&[
                sizes::SESSION_ROW_HEIGHT,
                sizes::SESSION_ROW_PADDING_Y,
                sizes::SESSION_TITLE_HEIGHT,
                sizes::SESSION_STATUS_HEIGHT,
            ]),
        ),
        (
            "Controles",
            all(&[sizes::CONTROL, sizes::CONTROL_SMALL, sizes::CONTROL_TINY]),
        ),
        ("Espacios", all(&sizes::SPACES)),
        ("Margen interior de un panel", all(&[sizes::PANEL_PADDING])),
        (
            "Margen interior del terminal",
            all(&[sizes::TERMINAL_PADDING_X, sizes::TERMINAL_PADDING_Y]),
        ),
        (
            "Barra lateral",
            all(&[
                sizes::SIDEBAR_WIDTH,
                sizes::SIDEBAR_MIN_WIDTH,
                sizes::SIDEBAR_MAX_WIDTH,
            ]),
        ),
        (
            "Separadores",
            all(&[sizes::SEPARATOR, sizes::SEPARATOR_GRIP]),
        ),
        (
            "Anillo de foco y barras de selección",
            all(&[sizes::INDICATOR]),
        ),
        ("Iconos", all(&[sizes::ICON, sizes::ICON_SMALL])),
        (
            "Zona mínima para pulsar",
            all(&[sizes::HIT_AREA, sizes::HIT_AREA]),
        ),
    ];
    let table = Table::find("| Elemento | Valor |", 19);
    let names = rows.each_ref().map(|(name, _)| (*name, ()));
    for ((row, ()), (_, expected)) in table.named(&names).into_iter().zip(&rows) {
        assert_eq!(numbers(&row[1]), *expected, "{row:?}");
    }

    // Lo que se separa el anillo de foco no está en la tabla.
    let ring = numbers_of_line("- **Foco del teclado:**");
    assert_eq!(ring, [px(sizes::INDICATOR), px(sizes::FOCUS_RING_GAP)]);
    assert_eq!(sizes::TERMINAL_CELL_HEIGHT, 1.2);
    assert_eq!(sizes::TEXT_EDITOR.size, sizes::TERMINAL_FONT_SIZE);
    for (row, text) in [
        (1, sizes::TEXT),
        (2, sizes::TEXT_SMALL),
        (3, sizes::TEXT_HEADING),
        (4, sizes::TEXT_FIGURE),
    ] {
        let semibold = table.rows[row][1].contains("seminegrita");
        assert_eq!(text.weight == FontWeight::SEMIBOLD, semibold, "{row}");
    }
    // Las filas suman lo que dicen.
    assert_eq!(
        sizes::ROW_HEIGHT,
        sizes::ROW_PADDING_Y * 2. + sizes::TEXT.line_height
    );
    assert_eq!(
        sizes::SESSION_ROW_HEIGHT,
        sizes::SESSION_ROW_PADDING_Y * 2.
            + sizes::SESSION_TITLE_HEIGHT
            + sizes::SESSION_STATUS_HEIGHT
    );
}

/// Fuera del tema, en ninguna vista hay un color escrito a mano.
#[test]
fn ningun_color_a_mano_en_las_vistas() {
    fn handwritten(code: &str) -> bool {
        let call = ["rgb(", "rgba(", "hsl(", "hsla("].iter().any(|call| {
            let mut arguments = code.split(call).skip(1);
            arguments.any(|rest| {
                rest.trim_start()
                    .starts_with(|ch: char| ch.is_ascii_digit())
            })
        });
        let hex = |rest: &str| {
            let digits = rest.bytes().take_while(u8::is_ascii_hexdigit).count();
            matches!(digits, 3 | 4 | 6 | 8) && rest[digits..].starts_with('"')
        };
        call || code.split("\"#").skip(1).any(hex)
    }
    for (start, end) in [
        ("rgb(", "0x43141B)"),
        ("hsla(\n", " 0.5,"),
        ("\"#", "43141B\""),
    ] {
        assert!(handwritten(&format!("{start}{end}")), "{start}{end}");
    }

    let views = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let theme = Path::new("tg-ui").join("src").join("theme");
    let (mut folders, mut read) = (vec![views.clone()], 0);
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(&views).unwrap();
            if name.starts_with(&theme) || name == theme.with_extension("rs") {
                continue;
            }
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let code = std::fs::read_to_string(&path).unwrap();
                assert!(
                    !handwritten(&code),
                    "{} lleva un color a mano",
                    name.display()
                );
                read += 1;
            }
        }
    }
    assert!(read >= 8, "solo se han leído {read} archivos");
}
