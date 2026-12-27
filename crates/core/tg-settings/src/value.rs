//! Los valores con reglas. Solo se construyen pasando por ellas, así que quien
//! recibe unos [`Settings`](crate::Settings) no tiene que volver a mirarlas.
//!
//! `Display` los escribe como van en el archivo.

use std::fmt;
use std::path::{Component, Path, PathBuf, is_separator};

#[cfg(test)]
mod tests;

/// El error de construir un valor que no cumple sus reglas. Dice qué vale.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidValue {
    pub(crate) expected: String,
}

impl InvalidValue {
    fn new(expected: impl Into<String>) -> Self {
        Self {
            expected: expected.into(),
        }
    }
}

impl fmt::Display for InvalidValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "el valor tiene que ser {}", self.expected)
    }
}

impl std::error::Error for InvalidValue {}

/// `true` si el número está en el rango. Un `nan` no está en ninguno.
fn in_range(value: f64, min: f32, max: f32) -> bool {
    (f64::from(min)..=f64::from(max)).contains(&value)
}

/// La familia de la fuente del terminal.
///
/// Aquí solo se sabe que es un nombre: si no está instalada lo ve quien carga
/// las fuentes, que usa entonces las de reserva.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FontFamily(String);

impl FontFamily {
    /// Crea una familia. Quita los espacios de los lados; falla si no queda
    /// nada o si lleva caracteres de control.
    pub fn new(name: &str) -> Result<Self, InvalidValue> {
        let name = name.trim();
        if name.is_empty() || name.contains(char::is_control) {
            return Err(Self::expected());
        }
        Ok(Self(name.to_owned()))
    }

    pub(crate) fn expected() -> InvalidValue {
        InvalidValue::new("el nombre de una fuente")
    }

    /// El nombre.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Lilex, la que empaqueta Termigod (`docs/identidad-visual.md`, punto 3 de
/// «Decisiones (2026-12-18)»).
impl Default for FontFamily {
    fn default() -> Self {
        Self("Lilex".to_owned())
    }
}

impl fmt::Display for FontFamily {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "\"{}\"", self.0)
    }
}

/// El tamaño de la fuente del terminal, en píxeles sin escalar: el sistema los
/// multiplica por la escala del monitor.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct FontSize(f32);

impl FontSize {
    /// El menor: por debajo no se lee.
    pub const MIN: f32 = 6.0;
    /// El mayor.
    pub const MAX: f32 = 72.0;

    /// Crea un tamaño. Falla fuera de [`MIN`](Self::MIN) a
    /// [`MAX`](Self::MAX), y con `nan`.
    pub fn new(pixels: f64) -> Result<Self, InvalidValue> {
        if !in_range(pixels, Self::MIN, Self::MAX) {
            return Err(Self::expected());
        }
        Ok(Self(pixels as f32))
    }

    pub(crate) fn expected() -> InvalidValue {
        InvalidValue::new(format!("un número de {} a {}", Self::MIN, Self::MAX))
    }

    /// Los píxeles.
    pub fn get(self) -> f32 {
        self.0
    }
}

/// 14 píxeles (`docs/identidad-visual.md`, punto 8).
impl Default for FontSize {
    fn default() -> Self {
        Self(14.0)
    }
}

impl fmt::Display for FontSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// El contraste mínimo del texto del terminal con el fondo de su celda, como
/// lo mide WCAG: de 1, que son dos colores iguales, a 21, negro sobre blanco.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct MinContrast(f32);

impl MinContrast {
    /// El menor. Todo color lo cumple: con él, ninguno se corrige.
    pub const MIN: f32 = 1.0;
    /// El mayor que existe.
    pub const MAX: f32 = 21.0;

    /// Crea un contraste. Falla fuera de [`MIN`](Self::MIN) a
    /// [`MAX`](Self::MAX), y con `nan`.
    pub fn new(ratio: f64) -> Result<Self, InvalidValue> {
        if !in_range(ratio, Self::MIN, Self::MAX) {
            return Err(Self::expected());
        }
        Ok(Self(ratio as f32))
    }

    pub(crate) fn expected() -> InvalidValue {
        InvalidValue::new(format!("un número de {} a {}", Self::MIN, Self::MAX))
    }

    /// La proporción.
    pub fn get(self) -> f32 {
        self.0
    }

    /// `true` si no hay que corregir ningún color.
    pub fn is_off(self) -> bool {
        self.0 <= Self::MIN
    }
}

/// 4,5 (`docs/identidad-visual.md`, punto 4).
impl Default for MinContrast {
    fn default() -> Self {
        Self(4.5)
    }
}

impl fmt::Display for MinContrast {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Las líneas de historial de cada terminal, por encima de la pantalla.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ScrollbackLines(u32);

impl ScrollbackLines {
    /// El mayor. Es lo más que se ha medido: unos 100 MiB por terminal de 120
    /// columnas (nota 0004, «Memoria por terminal»).
    pub const MAX: u32 = 100_000;

    /// Crea una cantidad. Falla si es negativa o pasa de [`MAX`](Self::MAX).
    /// Con 0 no hay historial.
    pub fn new(lines: i64) -> Result<Self, InvalidValue> {
        match u32::try_from(lines) {
            Ok(lines) if lines <= Self::MAX => Ok(Self(lines)),
            _ => Err(Self::expected()),
        }
    }

    pub(crate) fn expected() -> InvalidValue {
        InvalidValue::new(format!("un número entero de 0 a {}", Self::MAX))
    }

    /// Las líneas, como las piden las opciones del núcleo.
    pub fn get(self) -> usize {
        self.0 as usize
    }
}

/// 10.000, con las que se han hecho las medidas de la nota 0004.
impl Default for ScrollbackLines {
    fn default() -> Self {
        Self(10_000)
    }
}

impl fmt::Display for ScrollbackLines {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Un programa: un nombre suelto, que se busca en el `PATH`, o una ruta absoluta.
///
/// Aquí solo se mira la forma. Que no esté, o que en Windows sea un `.cmd` que no se puede
/// lanzar, lo dice quien lo busca.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProgramName(String);

impl ProgramName {
    /// Crea un programa. Una ruta relativa no vale, porque dependería de la carpeta
    /// desde la que se abre la app. Se le quitan los espacios de los lados. Falla
    /// también con una ruta que acaba en una carpeta y si lleva caracteres que el
    /// sistema no admite.
    ///
    /// `"pwsh -NoLogo"` vale, porque un archivo se puede llamar así.
    pub fn new(program: &str) -> Result<Self, InvalidValue> {
        // Los controles, antes de quitar los espacios: un tabulador también lo
        // es, y es lo que queda de `"\tool"` entre comillas dobles.
        if program.contains(char::is_control) {
            return Err(Self::expected());
        }
        let program = program.trim();
        let is_folder = program.ends_with(is_separator) || Path::new(program).file_name().is_none();
        if is_folder || !(is_plain_name(program) || is_absolute(program)) {
            return Err(Self::expected());
        }
        Ok(Self(program.to_owned()))
    }

    pub(crate) fn expected() -> InvalidValue {
        InvalidValue::new("el nombre de un programa o su ruta absoluta")
    }

    /// El nombre o la ruta.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Lo mismo, como lo pide quien lo busca.
    pub fn as_path(&self) -> &Path {
        Path::new(&self.0)
    }
}

/// El programa que arranca un terminal nuevo, con sus argumentos.
///
/// Los argumentos van tal cual, sin pasar por ningún shell: ni variables de
/// entorno, ni `~`, ni comillas.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ShellCommand {
    program: ProgramName,
    args: Vec<String>,
}

impl ShellCommand {
    /// Crea una orden. Falla si `program` no vale como [`ProgramName`], o si un
    /// argumento lleva un nulo.
    pub fn new(program: &str, args: Vec<String>) -> Result<Self, InvalidValue> {
        let program = ProgramName::new(program)?;
        if args.iter().any(|arg| arg.contains('\0')) {
            return Err(Self::expected_args());
        }
        Ok(Self { program, args })
    }

    pub(crate) fn expected_args() -> InvalidValue {
        InvalidValue::new("una lista de textos, como [\"-l\"]")
    }

    /// El nombre o la ruta del programa.
    pub fn program(&self) -> &str {
        self.program.as_str()
    }

    /// Los argumentos.
    pub fn args(&self) -> &[String] {
        &self.args
    }
}

/// Una ruta absoluta en el sistema en el que corre la app.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AbsolutePath(PathBuf);

impl AbsolutePath {
    /// Crea una ruta. Falla si es relativa, si lleva caracteres de control, que
    /// es lo que queda de `"D:\temp"` escrito entre comillas dobles, o en
    /// Windows, si lleva uno que ningún nombre admite.
    pub fn new(path: &str) -> Result<Self, InvalidValue> {
        if !is_absolute(path) {
            return Err(Self::expected());
        }
        Ok(Self(PathBuf::from(path)))
    }

    pub(crate) fn expected() -> InvalidValue {
        InvalidValue::new(if cfg!(windows) {
            r"una ruta absoluta entre comillas simples, como 'D:\sesiones'"
        } else {
            "una ruta absoluta, como '/var/tmp/sesiones'"
        })
    }

    /// Una de las de `[worktrees]`: como [`new`](Self::new), pero falla también si sube con
    /// `..`. Detrás de un enlace no lleva a la carpeta de arriba, y `tg-worktree` no la admite.
    pub(crate) fn without_parents(path: &str) -> Result<Self, InvalidValue> {
        let mut parts = Path::new(path).components();
        if parts.any(|part| part == Component::ParentDir) {
            return Err(Self::expected_without_parents());
        }
        Self::new(path).map_err(|_| Self::expected_without_parents())
    }

    pub(crate) fn expected_without_parents() -> InvalidValue {
        InvalidValue::new(if cfg!(windows) {
            r"una ruta absoluta, sin `..` y entre comillas simples, como 'D:\carpeta'"
        } else {
            "una ruta absoluta, sin `..`, como '/var/tmp/carpeta'"
        })
    }

    /// La ruta.
    pub fn as_path(&self) -> &Path {
        &self.0
    }
}

/// La orden que prepara la carpeta de una tarea nueva, como `npm install`. La ejecuta el
/// shell del sistema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PrepareCommand(String);

impl PrepareCommand {
    /// Crea una orden. Le quita los espacios de los lados. Falla si no queda nada o si lleva
    /// caracteres de control: `cmd` no lee más allá de un salto de línea, y se ejecutaría
    /// media orden.
    pub(crate) fn new(command: &str) -> Result<Self, InvalidValue> {
        if command.contains(char::is_control) || command.trim().is_empty() {
            return Err(Self::expected());
        }
        Ok(Self(command.trim().to_owned()))
    }

    pub(crate) fn expected() -> InvalidValue {
        InvalidValue::new("un texto de una sola línea, como \"npm install\"")
    }

    /// La orden.
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

fn is_absolute(path: &str) -> bool {
    Path::new(path).is_absolute() && has_valid_names(path)
}

/// `true` si es un nombre suelto de archivo: sin carpetas, sin unidad y que no
/// es `.` ni `..`.
fn is_plain_name(name: &str) -> bool {
    let first = Path::new(name).components().next();
    matches!(first, Some(Component::Normal(_)))
        && !name.contains(['/', '\\'])
        && has_valid_names(name)
}

/// `true` si no hay caracteres de control y, en Windows, si ningún nombre de la
/// ruta lleva uno de los que el sistema no admite.
fn has_valid_names(path: &str) -> bool {
    const FORBIDDEN: [char; 7] = ['<', '>', '"', '|', '?', '*', ':'];
    let forbidden = |part: Component<'_>| match part {
        Component::Normal(name) => name.to_string_lossy().contains(FORBIDDEN),
        _ => false,
    };
    !path.contains(char::is_control)
        && !(cfg!(windows) && Path::new(path).components().any(forbidden))
}
