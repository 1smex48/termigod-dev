//! Qué enseña Claude Code, dicho sin nada de lo que pone. De los demás agentes no se
//! conoce ninguna pantalla: de ellos solo se mira si hay algo pintado, y si lleva el pie de
//! un diálogo ([`asks`]).
//!
//! Se busca en el texto de la pantalla, y de aquí solo salen los valores de estos
//! tipos: ninguno lleva una palabra de ella. Las frases son las de la versión 2.1.346
//! (nota 0003, «Decisiones (2026-12-25), paquete P25»). Si otra las cambia, un
//! diálogo sale como «algo que no se reconoce», que también es un fallo.
//!
//! De Codex y de opencode se conoce, además, la primera pantalla sin sesión, y solo se mira con
//! `--first-screen` ([`first_look`]).

use std::fmt;

use tg_types::WaitReason;
use tg_vt::Frame;

/// Lo que hay en la pantalla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// Nada todavía.
    Blank,
    /// La pantalla principal: el cuadro de entrada vacío, y nada que contestar.
    Main,
    /// Algo que tiene que decidir el usuario.
    Dialog(Dialog),
    /// Otra cosa.
    Unknown,
}

/// De qué va un diálogo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialog {
    /// Si el usuario confía en la carpeta.
    Trust,
    /// Iniciar sesión, o que no la hay.
    Login,
    /// Aceptar unos términos.
    Terms,
    /// Leer archivos de fuera del repositorio que pide un `CLAUDE.md`.
    Imports,
    /// Usar una clave de API que hay en el entorno.
    ApiKey,
    /// Usar los servidores MCP del proyecto.
    McpServers,
    /// Seguir con unos ajustes que están mal.
    Settings,
    /// La primera configuración: el tema, las notas de seguridad.
    FirstRun,
    /// Las novedades de una versión.
    News,
    /// Cualquier otro que espere una respuesta.
    Other,
    /// Lo que cuenta él con OSC 7501 que espera, se reconozca o no lo que pone.
    Told(Option<WaitReason>),
}

impl Dialog {
    /// Si es de los que enseña un agente recién instalado, sin ninguna cuenta.
    pub fn is_first_screen(self) -> bool {
        let auth = Self::Told(Some(WaitReason::Auth));
        matches!(self, Self::FirstRun | Self::Trust | Self::Login) || self == auth
    }
}

impl fmt::Display for Dialog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Trust => "la confianza en la carpeta",
            Self::Login => "el inicio de sesión",
            Self::Terms => "los términos de uso",
            Self::Imports => "los archivos de fuera que pide un CLAUDE.md",
            Self::ApiKey => "una clave de API del entorno",
            Self::McpServers => "los servidores MCP del proyecto",
            Self::Settings => "unos ajustes con errores",
            Self::FirstRun => "la primera configuración",
            Self::News => "las novedades",
            Self::Other => "algo que no se reconoce",
            Self::Told(Some(WaitReason::Permission)) => "cuenta que espera un permiso",
            Self::Told(Some(WaitReason::Question)) => "cuenta que espera una respuesta",
            Self::Told(Some(WaitReason::Auth)) => "cuenta que espera el inicio de sesión",
            Self::Told(None) => "cuenta que espera algo, sin decir qué",
        })
    }
}

/// Lo que solo dice un diálogo de cada clase, en minúsculas. Manda el primero que
/// esté. Las novedades van las últimas, porque las lleva también la pantalla principal.
const DIALOGS: [(Dialog, &[&str]); 9] = [
    (
        Dialog::Trust,
        &[
            "trust this folder",
            "do you trust the files",
            "one you trust",
        ],
    ),
    (Dialog::Imports, &["external claude.md", "external imports"]),
    (
        Dialog::Terms,
        &["consumer terms", "terms of service", "accept terms"],
    ),
    (Dialog::ApiKey, &["custom api key", "invalid api key"]),
    (
        Dialog::McpServers,
        &["new mcp server", "mcp server found", "mcp servers found"],
    ),
    (
        Dialog::Settings,
        &["settings error", "continue without these settings"],
    ),
    (
        Dialog::Login,
        &[
            "not logged in",
            "login expired",
            "select login method",
            "run /login",
            "browser didn't open",
            "paste code here",
        ],
    ),
    (
        Dialog::FirstRun,
        &["choose the text style", "security notes"],
    ),
    (Dialog::News, &["what's new", "new in claude code"]),
];

/// Lo que lleva al pie un diálogo que espera una respuesta, y nunca la pantalla
/// principal. También en Codex: lo llevan sus permisos y no su cuadro, en las pantallas de la
/// 0.160.0 que guarda `reference/paneflow` (`runtimes/codex/fixtures/screens`).
const FOOTERS: [&str; 4] = [
    "enter to confirm",
    "enter to continue",
    "esc to cancel",
    "esc to exit",
];

/// Qué enseña esa pantalla, que tiene que estar entera.
pub fn look(screen: &Frame) -> Look {
    let rows = rows(screen);
    if rows.iter().all(String::is_empty) {
        return Look::Blank;
    }
    let text = words(&rows);
    let says = |phrase: &&str| text.contains(*phrase);
    let asks = has_question(&rows, &text);
    let kind = DIALOGS
        .iter()
        .find(|(_, phrases)| phrases.iter().any(says))
        .map(|(kind, _)| *kind);
    match kind {
        // Un diálogo manda sobre el cuadro, aunque se vean a la vez: es peor dar por
        // buena una pantalla que no lo es que fallar porque unas novedades digan una de
        // esas frases.
        Some(kind) if asks || kind != Dialog::News => Look::Dialog(kind),
        None if asks => Look::Dialog(Dialog::Other),
        _ if has_empty_input_box(&rows) => Look::Main,
        // También la principal a medio pintar, que lleva las novedades arriba.
        _ => Look::Unknown,
    }
}

/// Lo que solo dice cada uno de los diálogos que pueden enseñar al empezar, en minúsculas: el
/// inicio de sesión de Codex y su confianza en la carpeta, de la etiqueta `rust-v0.180.0`
/// (`auth.rs` y `trust_directory.rs`, en `codex-rs/tui/src/onboarding/`), y las novedades de
/// opencode, de la `v2.6.7` (`packages/tui/src/component/dialog-highlights.tsx`), que son lo
/// único que se ha visto que abra solo, y no llevan ninguno de los [`FOOTERS`].
const FIRST_DIALOGS: [(&str, Dialog); 3] = [
    ("sign in with chatgpt", Dialog::Login),
    ("trust this folder", Dialog::Trust),
    ("what's new in", Dialog::News),
];

/// Lo que pone opencode donde se escribe, de la etiqueta `v2.6.7`
/// (`packages/tui/src/component/prompt/index.tsx`). Sin sesión empieza ahí.
const OPENCODE_INPUT: &str = "ask anything";

/// Qué enseña un agente que no es Claude Code recién instalado, si cuenta o no que está en
/// reposo. La principal es solo la de opencode: Codex no llega a la suya sin sesión.
///
/// Un diálogo de opencode que no sea el de las novedades no se reconoce: van en una capa encima de
/// lo demás, y si se sigue viendo dónde se escribe sale como la principal. En la versión que se
/// ha leído no se ha visto que abra solo ningún otro.
pub fn first_look(screen: &Frame, is_idle: bool) -> Look {
    let rows = rows(screen);
    if rows.iter().all(String::is_empty) {
        return Look::Blank;
    }
    let text = words(&rows);
    let mut dialogs = FIRST_DIALOGS.iter();
    match dialogs.find(|(phrase, _)| text.contains(phrase)) {
        Some((_, dialog)) => Look::Dialog(*dialog),
        None if has_question(&rows, &text) => Look::Dialog(Dialog::Other),
        None if is_idle && text.contains(OPENCODE_INPUT) => Look::Main,
        None => Look::Unknown,
    }
}

/// Si lleva el pie de un diálogo o la opción elegida de una lista, sea del agente que sea.
pub fn asks(screen: &Frame) -> bool {
    let rows = rows(screen);
    has_question(&rows, &words(&rows))
}

/// Lo mismo, con las filas de una pantalla y su texto seguido.
fn has_question(rows: &[String], text: &str) -> bool {
    FOOTERS.iter().any(|footer| text.contains(footer))
        || rows.iter().any(|row| is_chosen_option(row))
}

/// Si no hay nada escrito.
pub fn is_blank(screen: &Frame) -> bool {
    rows(screen).iter().all(String::is_empty)
}

/// Cuántas veces se ve ese texto. Es lo único de lo que pone una pantalla que se le puede
/// preguntar, y solo se pregunta por lo que ha mandado este programa.
pub fn count(screen: &Frame, text: &str) -> usize {
    words(&rows(screen)).matches(&plain(text)).count()
}

/// Lo mismo en un texto, con sus filas.
pub fn is_in(text: &str, wanted: &str) -> bool {
    let rows: Vec<String> = text.lines().map(|row| row.trim().to_owned()).collect();
    words(&rows).contains(&plain(wanted))
}

fn plain(text: &str) -> String {
    words(&[text.to_owned()])
}

/// El bulto de una pantalla que no se reconoce, para saber por dónde buscar.
pub fn outline(screen: &Frame) -> String {
    let rows = rows(screen);
    let written = rows.iter().filter(|row| !row.is_empty()).count();
    let rules = rows.iter().filter(|row| is_rule(row)).count();
    let marks = rows.iter().filter(|row| after_mark(row).is_some()).count();
    format!("filas escritas: {written}, rayas: {rules}, marcas de entrada: {marks}")
}

/// El texto de cada fila, sin los espacios de los extremos.
fn rows(screen: &Frame) -> Vec<String> {
    let rows = screen.rows.iter();
    rows.map(|row| row.text().trim().to_owned()).collect()
}

/// Todo el texto seguido y en minúsculas, para encontrar una frase aunque esté
/// partida entre dos filas o dentro de un marco.
fn words(rows: &[String]) -> String {
    let is_gap = |c: char| c.is_whitespace() || ('\u{2500}'..='\u{259f}').contains(&c);
    let words = rows.iter().flat_map(|row| row.split(is_gap));
    let words: Vec<&str> = words.filter(|word| !word.is_empty()).collect();
    words.join(" ").to_lowercase().replace('’', "'")
}

/// Una raya de lado a lado, que puede llevar algo escrito.
fn is_rule(row: &str) -> bool {
    let line = row.chars().filter(|&c| c == '─').count();
    row.starts_with('─') && line * 2 > row.chars().count() && line >= 20
}

/// Lo que va detrás de la marca con la que Claude Code señala dónde se escribe y
/// qué opción de una lista está elegida.
fn after_mark(row: &str) -> Option<&str> {
    let rest = row.strip_prefix(['>', '❯'])?;
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then(|| rest.trim_start())
}

/// La opción elegida de una lista: `❯ 1. Yes`.
fn is_chosen_option(row: &str) -> bool {
    after_mark(row).is_some_and(|option| {
        let rest = option.trim_start_matches(|c: char| c.is_ascii_digit());
        rest.len() < option.len() && rest.starts_with('.')
    })
}

/// Si está el cuadro donde se escribe: una raya, una sola fila con la marca y otra
/// raya. Una lista de opciones tiene más filas.
fn has_empty_input_box(rows: &[String]) -> bool {
    rows.windows(3)
        .any(|rows| is_rule(&rows[0]) && after_mark(&rows[1]).is_some() && is_rule(&rows[2]))
}

#[cfg(test)]
pub mod tests {
    use tg_vt::Cell;

    use super::*;
    use crate::visit::SIZE;

    /// Una pantalla con esos textos, cada uno en su fila, contando desde 1.
    pub fn screen(texts: &[(usize, &str)]) -> Frame {
        let mut screen = Frame::blank(SIZE);
        for (row, text) in texts {
            let cells = &mut screen.rows[row - 1].cells;
            for (cell, ch) in cells.iter_mut().zip(text.chars()) {
                *cell = Cell {
                    ch,
                    ..Cell::default()
                };
            }
        }
        screen
    }

    fn rule() -> String {
        "─".repeat(SIZE.cols().into())
    }

    #[track_caller]
    fn looks(texts: &[(usize, &str)], expected: Look) {
        assert_eq!(look(&screen(texts)), expected, "{texts:?}");
    }

    #[test]
    fn la_principal_es_el_cuadro_donde_se_escribe() {
        let rule = rule();
        looks(&[], Look::Blank);
        for input in [">", "> ", "❯", "❯\u{a0}Try \"algo\"", "> Try \"algo\""] {
            looks(&[(5, &rule), (6, input), (7, &rule)], Look::Main);
        }
        // Con sus novedades arriba, el modo a la derecha de la raya y el pie.
        let named = format!("{} plan ──", "─".repeat(100));
        looks(
            &[
                (1, "       Claude Code v2.1.346"),
                (3, "What's new"),
                (8, &named),
                (9, "> Try \"algo\""),
                (10, &rule),
                (11, "  ? for shortcuts"),
            ],
            Look::Main,
        );
    }

    /// Nada que no lo sea puede salir como la principal.
    #[test]
    fn nada_mas_vale_como_principal() {
        let rule = rule();
        // A medio pintar.
        looks(&[(5, &rule)], Look::Unknown);
        looks(&[(5, &rule), (6, "> ")], Look::Unknown);
        looks(&[(6, "> "), (7, &rule)], Look::Unknown);
        looks(&[(5, &rule), (7, &rule)], Look::Unknown);
        looks(&[(5, "───"), (6, "> "), (7, "───")], Look::Unknown);
        looks(&[(5, &rule), (6, "  > "), (8, &rule)], Look::Unknown);
        looks(&[(5, &rule), (6, "texto"), (7, &rule)], Look::Unknown);
        looks(&[(5, &rule), (6, ">texto"), (7, &rule)], Look::Unknown);
        // Un error y un shell.
        looks(&[(1, "Error: algo ha ido mal")], Look::Unknown);
        looks(&[(1, "PS C:\\> claude"), (2, "> ")], Look::Unknown);
        // Una lista de opciones entre dos rayas, que espera una respuesta.
        looks(
            &[(5, &rule), (6, "❯ 1. Sí"), (7, &rule)],
            Look::Dialog(Dialog::Other),
        );
    }

    /// Aunque se vea el cuadro, y el diálogo no lleve ni pie ni opciones con número.
    #[test]
    fn con_un_dialogo_a_la_vista_el_cuadro_no_vale() {
        let rule = rule();
        for (text, kind) in [
            ("Esc to cancel", Dialog::Other),
            ("Do you trust the files in this folder?", Dialog::Trust),
            ("Allow external CLAUDE.md file imports?", Dialog::Imports),
            ("Updates to Consumer Terms and Policies", Dialog::Terms),
            ("Detected a custom API key", Dialog::ApiKey),
            ("Invalid API key · Fix external API key", Dialog::ApiKey),
            ("New MCP server found in .mcp.json: x", Dialog::McpServers),
            ("Settings Error", Dialog::Settings),
            ("Not logged in · Run /login", Dialog::Login),
            ("Login expired · Please run /login", Dialog::Login),
            ("Login expired", Dialog::Login),
            ("Select login method:", Dialog::Login),
            ("Paste code here if prompted >", Dialog::Login),
            ("Choose the text style that looks best", Dialog::FirstRun),
        ] {
            for input in ["> ", "❯ Yes"] {
                looks(
                    &[(1, text), (5, &rule), (6, input), (7, &rule)],
                    Look::Dialog(kind),
                );
            }
        }
    }

    #[test]
    fn cada_dialogo_se_dice_por_su_clase() {
        let confirm = "Enter to confirm · Esc to cancel";
        for (text, kind) in [
            ("❯ 1. Yes, I trust this folder", Dialog::Trust),
            ("Do you trust the files in this folder?", Dialog::Trust),
            ("Allow external CLAUDE.md file imports?", Dialog::Imports),
            ("Updates to Consumer Terms and Policies", Dialog::Terms),
            ("Detected a custom API key", Dialog::ApiKey),
            ("New MCP server found in .mcp.json: x", Dialog::McpServers),
            ("3 new MCP servers found in .mcp.json", Dialog::McpServers),
            ("Settings Error", Dialog::Settings),
            ("Select login method:", Dialog::Login),
            ("Choose the text style that looks best", Dialog::FirstRun),
            ("Security notes:", Dialog::FirstRun),
            ("What’s new", Dialog::News),
            ("Otra cosa", Dialog::Other),
        ] {
            looks(&[(2, text), (9, confirm)], Look::Dialog(kind));
        }
        // Sin el pie: puede no llevarlo, o estar a medio pintar.
        looks(
            &[(2, "Browser didn't open? Use the url below")],
            Look::Dialog(Dialog::Login),
        );
        // Las novedades las lleva también la principal, que se pinta a trozos.
        looks(&[(2, "What's new")], Look::Unknown);
    }

    /// Las dos de Codex, como las pinta la 0.160.0.
    #[test]
    fn el_pie_de_un_dialogo_vale_para_cualquier_agente() {
        assert!(asks(&screen(&[
            (2, "Would you like to run the following command?"),
            (4, "› 1. Yes, proceed (y)"),
            (6, "Press enter to confirm or esc to cancel"),
        ])));
        assert!(!asks(&screen(&[
            (1, ">_ OpenAI Codex (v0.160.0)"),
            (3, "• Working (11s • esc to interrupt)"),
            (5, "› Ask Codex to do anything"),
            (7, "? for shortcuts"),
        ])));
    }

    /// Sin sesión: las dos de Codex, las dos de opencode y lo que no es ninguna.
    #[test]
    fn las_primeras_pantallas_de_los_demas_se_reconocen() {
        let look = |texts: &[(usize, &str)], is_idle| first_look(&screen(texts), is_idle);
        let login = [
            (1, "  Sign in with"),
            (2, "  ChatGPT to use Codex"),
            (4, "> 1. x"),
        ];
        let trust = [(1, "  Trust this folder? Codex can"), (3, "› 1. Trust")];
        let input = [(9, "┃ Ask anything… \"Fix broken tests\"")];
        for is_idle in [false, true] {
            assert_eq!(look(&[], is_idle), Look::Blank);
            assert_eq!(look(&login, is_idle), Look::Dialog(Dialog::Login));
            assert_eq!(look(&trust, is_idle), Look::Dialog(Dialog::Trust));
            let other = [(1, "x"), (3, "Press enter to continue")];
            assert_eq!(look(&other, is_idle), Look::Dialog(Dialog::Other));
            // Un diálogo manda sobre el sitio donde se escribe.
            let both = [(1, "Esc to cancel"), input[0]];
            assert_eq!(look(&both, is_idle), Look::Dialog(Dialog::Other));
            let news = [(1, "│ What’s new in 2.6.7  esc │"), input[0]];
            assert_eq!(look(&news, is_idle), Look::Dialog(Dialog::News));
            let codex = [(1, "› Ask Codex to do anything")];
            assert_eq!(look(&codex, is_idle), Look::Unknown);
        }
        assert_eq!(look(&input, true), Look::Main);
        assert_eq!(look(&input, false), Look::Unknown);
    }

    #[test]
    fn de_los_dialogos_solo_valen_los_de_un_agente_sin_cuenta() {
        let told = |reason| Dialog::Told(Some(reason));
        for dialog in [
            Dialog::FirstRun,
            Dialog::Trust,
            Dialog::Login,
            told(WaitReason::Auth),
        ] {
            assert!(dialog.is_first_screen(), "{dialog}");
        }
        for dialog in [
            Dialog::Terms,
            Dialog::Imports,
            Dialog::ApiKey,
            Dialog::McpServers,
            Dialog::Settings,
            Dialog::News,
            Dialog::Other,
            told(WaitReason::Permission),
            told(WaitReason::Question),
            Dialog::Told(None),
        ] {
            assert!(!dialog.is_first_screen(), "{dialog}");
        }
    }

    /// La frase puede ir en un marco, y partida.
    #[test]
    fn se_lee_dentro_de_un_marco_y_entre_dos_filas() {
        looks(
            &[
                (2, "╭──────────────────────────╮"),
                (3, "│ Is this a project you    │"),
                (4, "│ created or one you trust?│"),
                (5, "╰──────────────────────────╯"),
            ],
            Look::Dialog(Dialog::Trust),
        );
    }

    /// Aunque esté partido entre dos filas, y sin mirar las mayúsculas.
    #[test]
    fn se_cuenta_cuantas_veces_se_ve_lo_que_se_ha_mandado() {
        let twice = screen(&[(1, "❯ Di hola"), (3, "│ di"), (4, "hola │"), (5, "di otra")]);
        assert_eq!(count(&twice, "di hola"), 2);
        assert_eq!(count(&twice, "di adiós"), 0);
        assert!(is_in("a\n  > di  hola \nb", "di hola"));
        assert!(!is_in("a\n", "di hola"));
        assert!(is_blank(&screen(&[])) && !is_blank(&twice));
    }

    #[test]
    fn el_bulto_solo_lleva_cuentas() {
        let rule = rule();
        let screen = screen(&[(1, "SECRETO"), (3, &rule), (4, "> SECRETO")]);
        assert_eq!(
            outline(&screen),
            "filas escritas: 3, rayas: 1, marcas de entrada: 1"
        );
    }
}
