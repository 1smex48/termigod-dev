//! Del texto del archivo a los ajustes.
//!
//! El archivo se lee con `toml` y cada clave se convierte a mano, sin `serde`:
//! así, un valor que no vale no tira los demás, y cada aviso sabe su línea y su
//! columna y se escribe en español.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Display;
use std::path::{Path, PathBuf};

use toml::Spanned;
use toml::de::{DeString, DeTable, DeValue};

use crate::keys::{ActionName, Binding, KeyCombo, Keybindings};
use crate::problem::excerpt;
use crate::settings::AGENT_IDS;
use crate::value::PrepareCommand;
use crate::{
    AbsolutePath, AgentSettings, AgentsSettings, FontFamily, FontSize, InvalidValue,
    LoadedSettings, MinContrast, Motion, Notifications, Position, PrepareCommands, Problem,
    ProblemKind, ProgramName, ReviewComments, ScrollbackLines, Settings, ShellCommand, Theme,
};

#[cfg(test)]
mod tests;

/// Las secciones y sus claves. La de los atajos no tiene claves fijas, y la de los agentes
/// lleva una sección por cada uno.
const SECTIONS: &[(&str, &[&str])] = &[
    ("appearance", &["theme", "motion", "cursor_blink"]),
    ("font", &["family", "size"]),
    ("terminal", &["min_contrast", "scrollback_lines"]),
    ("shell", &["program", "args"]),
    ("input", &["kitty_keyboard", "win32_input"]),
    ("recording", &["enabled", "directory"]),
    ("sessions", &["resume_on_start", "notifications"]),
    ("worktrees", &["root", "prepare"]),
    (AGENTS, &[]),
    (KEYBINDINGS, &[]),
];

const KEYBINDINGS: &str = "keybindings";
const AGENTS: &str = "agents";

/// Las claves de cada agente.
const AGENT_KEYS: &[&str] = &["program", "args", "review_comments"];

/// Lo que se usa cuando no vale una carpeta.
const DATA_FOLDER: &str = "la carpeta de datos de Termigod";

/// Cómo empieza el aviso de una orden de preparación que no vale.
const UNUSED_COMMAND: &str = "la orden de esta carpeta no se usa";

/// Cuántos avisos se guardan de un archivo. Los demás se cuentan.
const MAX_PROBLEMS: usize = 50;

/// Lee el contenido de un archivo de configuración y lo pone sobre los valores
/// de serie.
///
/// - Una entrada que no vale (una clave desconocida, un valor de otro tipo o
///   fuera de rango, un atajo mal escrito) cuenta como si no estuviera escrita,
///   y sale en [`LoadedSettings::problems`]. Lo demás se usa.
/// - Si no es TOML, falla con un problema de clase
///   [`ProblemKind::FileRejected`], y quien llama sigue con lo que tenía.
///
/// Solo depende de `bytes`: el mismo archivo da siempre lo mismo.
///
/// ```
/// let loaded = tg_settings::parse(b"[font]\nsize = 16\nfamily = 3")?;
/// assert_eq!(loaded.settings.font.size.get(), 16.0);
/// assert_eq!(loaded.settings.font.family.as_str(), "Lilex");
/// assert_eq!(
///     loaded.problems[0].to_string(),
///     "línea 3, columna 10: `font.family` tiene que ser el nombre de una fuente; se usa \"Lilex\""
/// );
/// # Ok::<(), tg_settings::Problem>(())
/// ```
pub fn parse(bytes: &[u8]) -> Result<LoadedSettings, Problem> {
    let text = decode(bytes)?;
    let root = DeTable::parse(text).map_err(|error| {
        let span = error.span();
        let position = span.as_ref().map(|span| Position::of(text, span.start));
        let at_nothing = span.is_none_or(|span| span.is_empty());
        Problem::new(
            ProblemKind::FileRejected,
            position,
            explain_syntax(error.message(), at_nothing),
        )
    })?;
    let mut reader = Reader {
        text,
        found: Vec::new(),
    };
    let settings = reader.settings(root.get_ref());
    Ok(LoadedSettings {
        settings,
        problems: reader.into_problems(),
    })
}

/// Lo que hay escrito en un archivo, para saber si a otro que llega después le
/// falta algo. Sin archivo, nada.
#[derive(Debug, Default)]
pub(crate) struct Written {
    /// Cada clave, valga o no, con las secciones en las que está.
    keys: BTreeSet<Vec<String>>,
    /// La última línea está acabada.
    ends_line: bool,
}

impl Written {
    /// Lo lee. `None` si no es TOML, que es cuando falla [`parse`].
    pub(crate) fn of(bytes: &[u8]) -> Option<Self> {
        let text = decode(bytes).ok()?;
        let root = DeTable::parse(text).ok()?;
        let mut keys = BTreeSet::new();
        Self::collect(root.get_ref(), &[], &mut keys);
        Some(Self {
            keys,
            ends_line: text.ends_with('\n'),
        })
    }

    /// Las claves de una tabla que está en `sections`, y las de las que tenga dentro. No baja
    /// más de lo que `toml` admite.
    fn collect(table: &DeTable<'_>, sections: &[String], keys: &mut BTreeSet<Vec<String>>) {
        for (key, value) in table {
            let mut path = sections.to_vec();
            path.push(key.get_ref().to_string());
            match value.get_ref().as_table() {
                Some(inside) => Self::collect(inside, &path, keys),
                None => {
                    keys.insert(path);
                }
            }
        }
    }

    /// `true` si `new` puede ser un archivo cortado que quita algo de este: le
    /// falta una clave, o el final de la última línea, que podría ser el de un
    /// número. Cortado detrás de una línea entera y con todas las claves de
    /// antes, no quita nada.
    pub(crate) fn is_cut_in(&self, new: &Self) -> bool {
        !self.keys.is_subset(&new.keys) || (self.ends_line && !new.ends_line)
    }
}

/// El texto del archivo, sin la marca BOM que ponen algunos editores.
fn decode(bytes: &[u8]) -> Result<&str, Problem> {
    let rejected = |position, message| Problem::new(ProblemKind::FileRejected, position, message);
    if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        return Err(rejected(
            None,
            "el archivo está en UTF-16; guárdalo como UTF-8",
        ));
    }
    // Antes de nada: así no cuenta como una columna en ningún error.
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    std::str::from_utf8(bytes).map_err(|error| {
        let valid = &bytes[..error.valid_up_to()];
        let position = std::str::from_utf8(valid)
            .ok()
            .map(|valid| Position::of(valid, valid.len()));
        rejected(position, "el archivo no está en UTF-8; guárdalo como UTF-8")
    })
}

/// Qué le pasa a un texto que no es TOML, en español.
///
/// `toml` da el motivo solo como un texto en inglés. Aquí se reconocen los
/// errores habituales al editar a mano; de los demás se dice solo el sitio, que
/// también lo da. Si una versión nueva de `toml` cambia sus textos, un test
/// deja de encontrar el suyo.
fn explain_syntax(message: &str, at_nothing: bool) -> &'static str {
    // Donde falta un valor, `toml` dice lo mismo que donde hay uno sin
    // comillas, pero señala un sitio vacío.
    if at_nothing && message.starts_with("string values must be quoted") {
        return "falta el valor detrás del `=`";
    }
    KNOWN_SYNTAX_ERRORS
        .iter()
        .find(|(start, _)| message.starts_with(start))
        .map_or("esto no es TOML válido", |(_, explanation)| explanation)
}

/// Cómo empieza cada mensaje de `toml` y lo que se dice en su lugar.
const KNOWN_SYNTAX_ERRORS: &[(&str, &str)] = &[
    (
        "string values must be quoted",
        "esto no es un valor: un texto va entre comillas, y un número, sin unidades",
    ),
    ("invalid basic string, expected `\"`", UNCLOSED_STRING),
    ("invalid literal string, expected `'`", UNCLOSED_STRING),
    ("missing escaped value", BACKSLASH),
    ("too few unicode value digits", BACKSLASH),
    ("duplicate key", "esta clave o esta sección está repetida"),
    (
        "cannot extend value",
        "esta clave ya tiene un valor y no puede ser además una sección",
    ),
    ("key with no value", "falta el `=` detrás de la clave"),
    ("unquoted keys cannot be empty", "falta el nombre"),
    (
        "invalid unquoted key",
        "un nombre con algo más que letras sin tilde, números, `-` y `_` va entre comillas",
    ),
    ("unclosed table", UNCLOSED_SECTION),
    ("unclosed array table", UNCLOSED_SECTION),
    (
        "unexpected key or value",
        "aquí sobra algo: va una sola clave por línea, y los decimales llevan punto",
    ),
    ("missing comma", "falta una coma o el `]` de cierre"),
    ("extra comma", "sobra una coma"),
    ("unclosed array", "falta el `]` que cierra la lista"),
    ("unclosed inline table", "falta el `}` de cierre"),
    (
        "invalid boolean",
        "solo valen true y false, en minúsculas y sin comillas",
    ),
    (
        "unexpected leading zero",
        "un número no puede empezar por cero",
    ),
    (
        "carriage return must be followed by newline",
        "la línea acaba en un retorno de carro suelto: guarda el archivo con finales de línea LF \
         o CRLF",
    ),
];

const UNCLOSED_STRING: &str = "faltan las comillas de cierre";
const UNCLOSED_SECTION: &str = "falta el `]` que cierra el nombre de la sección";
const BACKSLASH: &str = "entre comillas dobles, una `\\` empieza un carácter especial: usa comillas \
                         simples, como en 'C:\\ruta'";

/// Un tipo de ajuste que se lee de un valor de TOML y que, como `Display`, se
/// escribe como en el archivo.
trait FromToml: Display + Sized {
    /// Lo lee. `None` si es de otro tipo o no vale.
    fn from_toml(value: &DeValue<'_>) -> Option<Self>;
    /// Qué vale.
    fn expected() -> InvalidValue;
}

impl FromToml for bool {
    fn from_toml(value: &DeValue<'_>) -> Option<Self> {
        value.as_bool()
    }

    fn expected() -> InvalidValue {
        InvalidValue {
            expected: "true o false".to_owned(),
        }
    }
}

/// Los enumerados se leen comparando con el texto de cada variante, que va en
/// minúsculas: `"Dark"` no vale.
macro_rules! from_toml_enum {
    ($type:ty) => {
        impl FromToml for $type {
            fn from_toml(value: &DeValue<'_>) -> Option<Self> {
                let text = value.as_str()?;
                Self::ALL.into_iter().find(|known| known.as_str() == text)
            }

            fn expected() -> InvalidValue {
                InvalidValue {
                    expected: listed(Self::ALL.iter().map(Self::to_string), "o"),
                }
            }
        }
    };
}

from_toml_enum!(Theme);
from_toml_enum!(Motion);
from_toml_enum!(Notifications);
from_toml_enum!(ReviewComments);

impl FromToml for FontFamily {
    fn from_toml(value: &DeValue<'_>) -> Option<Self> {
        Self::new(value.as_str()?).ok()
    }

    fn expected() -> InvalidValue {
        Self::expected()
    }
}

impl FromToml for FontSize {
    fn from_toml(value: &DeValue<'_>) -> Option<Self> {
        Self::new(number(value)?).ok()
    }

    fn expected() -> InvalidValue {
        Self::expected()
    }
}

impl FromToml for MinContrast {
    fn from_toml(value: &DeValue<'_>) -> Option<Self> {
        Self::new(number(value)?).ok()
    }

    fn expected() -> InvalidValue {
        Self::expected()
    }
}

impl FromToml for ScrollbackLines {
    fn from_toml(value: &DeValue<'_>) -> Option<Self> {
        Self::new(integer(value)?).ok()
    }

    fn expected() -> InvalidValue {
        Self::expected()
    }
}

/// Un entero de TOML, en cualquiera de sus bases. `None` si no lo es o no cabe.
fn integer(value: &DeValue<'_>) -> Option<i64> {
    let integer = value.as_integer()?;
    i64::from_str_radix(integer.as_str(), integer.radix()).ok()
}

/// Un número de TOML, entero o con decimales.
fn number(value: &DeValue<'_>) -> Option<f64> {
    match value.as_float() {
        Some(float) => float.as_str().parse().ok(),
        None => integer(value).map(|integer| integer as f64),
    }
}

/// Una lista de argumentos: textos sin nulos, que ningún sistema admite en ellos.
fn arguments(value: &DeValue<'_>) -> Option<Vec<String>> {
    let texts = value.as_array()?.iter().map(|item| item.get_ref().as_str());
    texts
        .map(|text| text.filter(|text| !text.contains('\0')).map(str::to_owned))
        .collect()
}

/// Lo que hay en una tabla, en el orden del archivo: la de `toml` va por orden alfabético.
fn in_file_order<'t, 'i>(
    table: &'t DeTable<'i>,
) -> Vec<(&'t Spanned<DeString<'i>>, &'t Spanned<DeValue<'i>>)> {
    let mut entries: Vec<_> = table.iter().collect();
    entries.sort_by_key(|(key, _)| key.span().start);
    entries
}

/// La línea de cada sitio de un texto, pidiéndolos en orden. Cuenta cada línea una vez:
/// [`Position::of`] las cuenta todas en cada llamada.
struct Lines<'a> {
    text: &'a str,
    counted: usize,
    line: usize,
}

impl<'a> Lines<'a> {
    fn of(text: &'a str) -> Self {
        Self {
            text,
            counted: 0,
            line: 1,
        }
    }

    fn at(&mut self, offset: usize) -> usize {
        self.line += self.text[self.counted..offset].matches('\n').count();
        self.counted = offset;
        self.line
    }
}

/// «a, b y c», con `last` delante del último.
fn listed(items: impl IntoIterator<Item = String>, last: &str) -> String {
    let mut items: Vec<String> = items.into_iter().collect();
    match items.pop() {
        Some(end) if items.is_empty() => end,
        Some(end) => format!("{} {last} {end}", items.join(", ")),
        None => String::new(),
    }
}

/// Lee los ajustes y apunta los problemas, cada uno con el byte en el que está.
struct Reader<'a> {
    text: &'a str,
    found: Vec<(usize, String)>,
}

impl Reader<'_> {
    fn report(&mut self, at: usize, message: String) {
        self.found.push((at, message));
    }

    fn settings(&mut self, root: &DeTable<'_>) -> Settings {
        self.report_unknown_keys(root);

        let mut settings = Settings::default();
        if let Some(table) = self.section(root, "appearance") {
            let appearance = &mut settings.appearance;
            self.read(table, "appearance", "theme", &mut appearance.theme);
            self.read(table, "appearance", "motion", &mut appearance.motion);
            let blink = &mut appearance.cursor_blink;
            self.read(table, "appearance", "cursor_blink", blink);
        }
        if let Some(table) = self.section(root, "font") {
            self.read(table, "font", "family", &mut settings.font.family);
            self.read(table, "font", "size", &mut settings.font.size);
        }
        if let Some(table) = self.section(root, "terminal") {
            let terminal = &mut settings.terminal;
            self.read(
                table,
                "terminal",
                "min_contrast",
                &mut terminal.min_contrast,
            );
            let lines = &mut terminal.scrollback_lines;
            self.read(table, "terminal", "scrollback_lines", lines);
        }
        if let Some(table) = self.section(root, "shell") {
            settings.shell = self.shell(table);
        }
        if let Some(table) = self.section(root, "input") {
            let input = &mut settings.input;
            self.read(table, "input", "kitty_keyboard", &mut input.kitty_keyboard);
            self.read(table, "input", "win32_input", &mut input.win32_input);
        }
        if let Some(table) = self.section(root, "recording") {
            let recording = &mut settings.recording;
            self.read(table, "recording", "enabled", &mut recording.enabled);
            recording.directory = self.optional(
                table,
                ("recording", "directory"),
                |value| AbsolutePath::new(value.as_str()?).ok(),
                &AbsolutePath::expected(),
                DATA_FOLDER,
            );
        }
        if let Some(table) = self.section(root, "sessions") {
            let sessions = &mut settings.sessions;
            let resume = &mut sessions.resume_on_start;
            self.read(table, "sessions", "resume_on_start", resume);
            let notifications = &mut sessions.notifications;
            self.read(table, "sessions", "notifications", notifications);
        }
        if let Some(table) = self.section(root, "worktrees") {
            settings.worktrees.root = self.optional(
                table,
                ("worktrees", "root"),
                |value| AbsolutePath::without_parents(value.as_str()?).ok(),
                &AbsolutePath::expected_without_parents(),
                DATA_FOLDER,
            );
            settings.worktrees.prepare = self.prepare(table);
        }
        if let Some(table) = self.section(root, AGENTS) {
            settings.agents = self.agents(table);
        }
        if let Some(table) = self.section(root, KEYBINDINGS) {
            settings.keybindings = self.keybindings(table);
        }
        settings
    }

    /// Avisa de las secciones y las claves que no se conocen.
    fn report_unknown_keys(&mut self, root: &DeTable<'_>) {
        for (key, value) in root {
            if self.report_folder(key) {
                continue;
            }
            let at = key.span().start;
            let name: &str = key.get_ref();
            let Some((_, known)) = SECTIONS.iter().find(|(section, _)| *section == name) else {
                let hint = belongs_elsewhere(name).unwrap_or_else(|| {
                    let sections = SECTIONS.iter().map(|(section, _)| format!("[{section}]"));
                    format!("las secciones son {}", listed(sections, "y"))
                });
                self.report(at, format!("no se conoce `{}`; {hint}", excerpt(name)));
                continue;
            };
            // En estas dos no hay claves fijas: las mira quien las lee.
            if name == KEYBINDINGS || name == AGENTS {
                continue;
            }
            let entries = value.get_ref().as_table().into_iter().flatten();
            for (key, _) in entries.filter(|(key, _)| !known.contains(&key.get_ref().as_ref())) {
                let hint = belongs_elsewhere(key.get_ref());
                let hint = hint.unwrap_or_else(|| valid_in(name, known));
                self.report_unknown(key, name, &hint);
            }
        }
    }

    /// Si la clave es una carpeta, dice dónde va, y no la repite: suele llevar el nombre de la
    /// cuenta del usuario. Solo puede ser la de una orden de preparación, fuera de su sección.
    fn report_folder(&mut self, key: &Spanned<DeString<'_>>) -> bool {
        let folder = Path::new(key.get_ref().as_ref());
        // Sin nombre es la raíz, que en Linux y macOS se escribe como la tecla `/`.
        let is_folder = folder.is_absolute() && folder.file_name().is_some();
        if is_folder {
            let message = format!("{UNUSED_COMMAND}: tiene que ir en [worktrees.prepare]");
            self.report(key.span().start, message);
        }
        is_folder
    }

    fn report_unknown(&mut self, key: &Spanned<DeString<'_>>, section: &str, hint: &str) {
        if self.report_folder(key) {
            return;
        }
        let cited = excerpt(key.get_ref());
        let message = format!("no se conoce `{section}.{cited}`; {hint}");
        self.report(key.span().start, message);
    }

    /// La tabla de una sección, si está.
    fn section<'t, 'i>(&mut self, root: &'t DeTable<'i>, name: &str) -> Option<&'t DeTable<'i>> {
        let value = root.get(name)?;
        let contents = match name {
            KEYBINDINGS => "los atajos".to_owned(),
            AGENTS => "una sección por agente, como [agents.codex],".to_owned(),
            _ => {
                let known = SECTIONS.iter().find(|(section, _)| *section == name);
                let keys = known.into_iter().flat_map(|(_, keys)| *keys);
                listed(keys.map(ToString::to_string), "y")
            }
        };
        self.table(value, name, &contents)
    }

    /// La tabla que hay en `value`. Si no lo es, dice qué tiene que haber.
    fn table<'t, 'i>(
        &mut self,
        value: &'t Spanned<DeValue<'i>>,
        name: &str,
        contents: &str,
    ) -> Option<&'t DeTable<'i>> {
        let table = value.get_ref().as_table();
        if table.is_none() {
            self.report(
                value.span().start,
                format!("`{name}` tiene que ser una sección, [{name}], con {contents} debajo"),
            );
        }
        table
    }

    /// Pone en `target`, que lleva el valor de serie, el de la clave si está y
    /// vale.
    fn read<T: FromToml>(&mut self, table: &DeTable<'_>, section: &str, key: &str, target: &mut T) {
        let Some(value) = table.get(key) else { return };
        match T::from_toml(value.get_ref()) {
            Some(read) => *target = read,
            None => self.report_invalid(value, section, key, &T::expected(), &target.to_string()),
        }
    }

    fn report_invalid(
        &mut self,
        value: &Spanned<DeValue<'_>>,
        section: &str,
        key: &str,
        InvalidValue { expected }: &InvalidValue,
        used: &str,
    ) {
        self.report(
            value.span().start,
            format!("`{section}.{key}` tiene que ser {expected}; se usa {used}"),
        );
    }

    fn shell(&mut self, table: &DeTable<'_>) -> Option<ShellCommand> {
        let shell = table.get("program").and_then(|value| {
            let program = value.get_ref().as_str();
            let shell = program.and_then(|program| ShellCommand::new(program, Vec::new()).ok());
            if shell.is_none() {
                let used = "el shell que elija Termigod";
                self.report_invalid(value, "shell", "program", &ProgramName::expected(), used);
            }
            shell
        });
        let Some(value) = table.get("args") else {
            return shell;
        };
        let Some(shell) = shell else {
            self.report(
                value.span().start,
                "`shell.args` no se usa: falta un `shell.program` que valga".to_owned(),
            );
            return None;
        };
        let with_args = arguments(value.get_ref())
            .and_then(|args| ShellCommand::new(shell.program(), args).ok());
        if with_args.is_none() {
            let used = "el programa sin argumentos";
            self.report_invalid(value, "shell", "args", &ShellCommand::expected_args(), used);
        }
        with_args.or(Some(shell))
    }

    /// Una clave que puede faltar. `read` da lo que vale, y si no hay nada se usa `used`.
    fn optional<T>(
        &mut self,
        table: &DeTable<'_>,
        (section, key): (&str, &str),
        read: impl FnOnce(&DeValue<'_>) -> Option<T>,
        expected: &InvalidValue,
        used: &str,
    ) -> Option<T> {
        let value = table.get(key)?;
        let found = read(value.get_ref());
        if found.is_none() {
            self.report_invalid(value, section, key, expected, used);
        }
        found
    }

    /// Las órdenes de preparación. Ningún aviso repite la carpeta, aunque sea una clave:
    /// lleva el nombre de la cuenta del usuario.
    fn prepare(&mut self, table: &DeTable<'_>) -> PrepareCommands {
        let contents = "la carpeta de cada repositorio y su orden";
        let table = table.get("prepare");
        let table = table.and_then(|value| self.table(value, "worktrees.prepare", contents));
        let Some(table) = table else {
            return PrepareCommands::default();
        };
        let mut commands = Vec::new();
        // Dos formas de escribir la misma ruta son la misma clave. Que dos rutas distintas
        // lleven a la misma carpeta solo lo sabe el disco, que aquí no se mira.
        let mut seen: BTreeMap<PathBuf, usize> = BTreeMap::new();
        let mut lines = Lines::of(self.text);
        for (key, value) in in_file_order(table) {
            let at = key.span().start;
            let line = lines.at(at);
            let Ok(folder) = AbsolutePath::without_parents(key.get_ref()) else {
                let InvalidValue { expected } = AbsolutePath::expected_without_parents();
                self.report(
                    at,
                    format!("{UNUSED_COMMAND}: la carpeta tiene que ser {expected}"),
                );
                continue;
            };
            let command = value.get_ref().as_str();
            let Some(command) = command.and_then(|text| PrepareCommand::new(text).ok()) else {
                let InvalidValue { expected } = PrepareCommand::expected();
                let message = format!("{UNUSED_COMMAND}: tiene que ser {expected}");
                self.report(value.span().start, message);
                continue;
            };
            if let Some(first) = seen.get(folder.as_path()) {
                let message =
                    format!("{UNUSED_COMMAND}: es la misma carpeta que la de la línea {first}");
                self.report(at, message);
                continue;
            }
            seen.insert(folder.as_path().to_owned(), line);
            commands.push((folder, command));
        }
        PrepareCommands(commands)
    }

    fn agents(&mut self, table: &DeTable<'_>) -> AgentsSettings {
        let mut agents = BTreeMap::new();
        for (key, value) in table {
            let id: &str = key.get_ref();
            if !AGENT_IDS.contains(&id) {
                let ids = listed(AGENT_IDS.map(str::to_owned), "y");
                let hint =
                    format!("los agentes son {ids}, cada uno en su sección, como [agents.codex]");
                self.report_unknown(key, AGENTS, &hint);
                continue;
            }
            let section = format!("{AGENTS}.{id}");
            let keys = listed(AGENT_KEYS.iter().map(ToString::to_string), "y");
            if let Some(table) = self.table(value, &section, &keys) {
                agents.insert(id.to_owned(), self.agent(table, &section));
            }
        }
        // Una sección sin nada que valga es como si no estuviera.
        agents.retain(|_, agent| *agent != AgentSettings::default());
        AgentsSettings(agents)
    }

    fn agent(&mut self, table: &DeTable<'_>, section: &str) -> AgentSettings {
        for (key, _) in table {
            if !AGENT_KEYS.contains(&key.get_ref().as_ref()) {
                self.report_unknown(key, section, &valid_in(section, AGENT_KEYS));
            }
        }
        let program = self.optional(
            table,
            (section, "program"),
            |value| ProgramName::new(value.as_str()?).ok(),
            &ProgramName::expected(),
            "el que encuentre Termigod",
        );
        let args = self.optional(
            table,
            (section, "args"),
            arguments,
            &ShellCommand::expected_args(),
            "ninguno",
        );
        let review_comments = self.optional(
            table,
            (section, "review_comments"),
            ReviewComments::from_toml,
            &ReviewComments::expected(),
            "lo de serie de ese agente",
        );
        AgentSettings {
            program,
            args: args.unwrap_or_default(),
            review_comments,
        }
    }

    fn keybindings(&mut self, table: &DeTable<'_>) -> Keybindings {
        let mut bindings: BTreeMap<KeyCombo, (usize, Binding)> = BTreeMap::new();
        let mut lines = Lines::of(self.text);
        for (key, value) in in_file_order(table) {
            let at = key.span().start;
            let line = lines.at(at);
            let cited = excerpt(key.get_ref());
            let combo = match key.get_ref().parse::<KeyCombo>() {
                Ok(combo) => combo,
                Err(_) if self.report_folder(key) => continue,
                Err(error) => {
                    self.report(at, format!("la combinación `{cited}` no vale: {error}"));
                    continue;
                }
            };
            let Some(binding) = binding(value.get_ref()) else {
                self.report(
                    value.span().start,
                    format!(
                        "el atajo `{cited}` no se usa: su valor tiene que ser el nombre de una \
                         acción, como \"grupo.accion\", o false para quitarlo"
                    ),
                );
                continue;
            };
            if let Some((first, _)) = bindings.get(&combo) {
                let message =
                    format!("el atajo `{cited}` no se usa: es el mismo que el de la línea {first}");
                self.report(at, message);
            } else {
                bindings.insert(combo, (line, binding));
            }
        }
        bindings
            .into_iter()
            .map(|(combo, (_, binding))| (combo, binding))
            .collect()
    }

    /// Los problemas por orden de aparición, con su línea y su columna. Con
    /// miles, los primeros y cuántos faltan.
    fn into_problems(mut self) -> Vec<Problem> {
        self.found.sort_by_key(|(at, _)| *at);
        let more = self.found.len().saturating_sub(MAX_PROBLEMS);
        let mut problems: Vec<Problem> = self
            .found
            .into_iter()
            .take(MAX_PROBLEMS)
            .map(|(at, message)| {
                Problem::new(
                    ProblemKind::EntryIgnored,
                    Some(Position::of(self.text, at)),
                    message,
                )
            })
            .collect();
        if more > 0 {
            let noun = if more == 1 { "aviso" } else { "avisos" };
            problems.push(Problem::new(
                ProblemKind::EntryIgnored,
                None,
                format!("y {more} {noun} más"),
            ));
        }
        problems
    }
}

/// Lo que hace un atajo. `None` si el valor no vale.
fn binding(value: &DeValue<'_>) -> Option<Binding> {
    match value {
        DeValue::Boolean(false) => Some(Binding::Unbound),
        DeValue::String(name) => name.parse::<ActionName>().ok().map(Binding::Action),
        _ => None,
    }
}

/// Qué claves tiene una sección.
fn valid_in(section: &str, known: &[&str]) -> String {
    let keys = known.iter().map(ToString::to_string);
    format!("en [{section}] valen {}", listed(keys, "y"))
}

/// Si una clave desconocida es la de otra sección, dice cuál.
fn belongs_elsewhere(key: &str) -> Option<String> {
    SECTIONS
        .iter()
        .find(|(_, keys)| keys.contains(&key))
        .map(|(section, _)| format!("esa clave va en [{section}]"))
}
