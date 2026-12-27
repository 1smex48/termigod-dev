//! Los atajos de teclado: combinaciones, nombres de acción y su fusión.
//!
//! Este crate no sabe qué acciones hay ni cuáles son los atajos de serie: los
//! pone la interfaz, que da los suyos a [`Keybindings::over_defaults`]. Aquí se
//! comprueba solo la forma.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use crate::problem::{excerpt, is_invisible};

#[cfg(test)]
mod tests;

/// Una tecla de una combinación. Son las de `tg_vt::Key`, con los mismos
/// nombres, menos la que no se sabe cuál es.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ComboKey {
    /// La tecla de un carácter, sin modificadores y en minúscula; la barra
    /// espaciadora es `Char(' ')`.
    Char(char),
    /// Intro.
    Enter,
    /// Tabulador.
    Tab,
    /// Retroceso.
    Backspace,
    /// Escape.
    Escape,
    /// Insertar.
    Insert,
    /// Suprimir.
    Delete,
    /// Inicio.
    Home,
    /// Fin.
    End,
    /// Página anterior.
    PageUp,
    /// Página siguiente.
    PageDown,
    /// Flecha arriba.
    ArrowUp,
    /// Flecha abajo.
    ArrowDown,
    /// Flecha izquierda.
    ArrowLeft,
    /// Flecha derecha.
    ArrowRight,
    /// Tecla de función, de la 1 a la 24.
    F(u8),
}

/// Las teclas que se escriben con un nombre, el que les da `Display`. Las de
/// función van aparte.
const NAMED_KEYS: &[ComboKey] = &[
    ComboKey::Char(' '),
    ComboKey::Char('+'),
    ComboKey::Enter,
    ComboKey::Tab,
    ComboKey::Backspace,
    ComboKey::Escape,
    ComboKey::Insert,
    ComboKey::Delete,
    ComboKey::Home,
    ComboKey::End,
    ComboKey::PageUp,
    ComboKey::PageDown,
    ComboKey::ArrowUp,
    ComboKey::ArrowDown,
    ComboKey::ArrowLeft,
    ComboKey::ArrowRight,
];

/// Otras formas de escribir una tecla, que se leen y no se escriben.
const KEY_ALIASES: &[(&str, ComboKey)] = &[
    ("esc", ComboKey::Escape),
    ("ins", ComboKey::Insert),
    ("del", ComboKey::Delete),
];

impl ComboKey {
    fn from_name(name: &str) -> Option<Self> {
        if let Some(&(_, key)) = KEY_ALIASES.iter().find(|(alias, _)| *alias == name) {
            return Some(key);
        }
        if let Some(&key) = NAMED_KEYS.iter().find(|key| key.to_string() == name) {
            return Some(key);
        }
        let number = name.strip_prefix('f')?.parse().ok()?;
        // La vuelta descarta `f01` y `f+1`, que también son un número.
        let key = Self::F(number);
        ((1..=24).contains(&number) && key.to_string() == name).then_some(key)
    }
}

/// Como se escribe en una combinación.
impl fmt::Display for ComboKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Char(' ') => "space",
            Self::Char('+') => "plus",
            Self::Char(c) => return write!(f, "{c}"),
            Self::Enter => "enter",
            Self::Tab => "tab",
            Self::Backspace => "backspace",
            Self::Escape => "escape",
            Self::Insert => "insert",
            Self::Delete => "delete",
            Self::Home => "home",
            Self::End => "end",
            Self::PageUp => "pageup",
            Self::PageDown => "pagedown",
            Self::ArrowUp => "up",
            Self::ArrowDown => "down",
            Self::ArrowLeft => "left",
            Self::ArrowRight => "right",
            Self::F(number) => return write!(f, "f{number}"),
        })
    }
}

/// Los modificadores de una combinación.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, PartialOrd, Ord)]
pub struct ComboModifiers {
    /// Control.
    pub ctrl: bool,
    /// Alt, u opción en macOS.
    pub alt: bool,
    /// Mayúsculas.
    pub shift: bool,
    /// La tecla de Windows, la de comando de macOS o la súper de Linux.
    pub super_key: bool,
}

impl ComboModifiers {
    /// El nombre canónico y el campo del modificador que se escribe `name`.
    fn slot(&mut self, name: &str) -> Option<(&'static str, &mut bool)> {
        Some(match name {
            "ctrl" => ("ctrl", &mut self.ctrl),
            "alt" => ("alt", &mut self.alt),
            "shift" => ("shift", &mut self.shift),
            "super" | "win" | "cmd" => ("super", &mut self.super_key),
            _ => return None,
        })
    }
}

/// Una combinación de teclas: modificadores y una tecla.
///
/// Se escribe con `+` en medio, los modificadores delante y en cualquier orden:
/// `ctrl+shift+t`. No distingue mayúsculas (`Ctrl+T` es `ctrl+t`, y Mayús se
/// dice con `shift`), y admite espacios alrededor de cada `+`. Los
/// modificadores son `ctrl`, `alt`, `shift` y `super`, que también se puede
/// escribir `win` o `cmd`. La tecla es un carácter o un nombre: `space`,
/// `plus`, `enter`, `tab`, `backspace`, `escape` (o `esc`), `insert` (`ins`),
/// `delete` (`del`), `home`, `end`, `pageup`, `pagedown`, `up`, `down`,
/// `left`, `right` y de `f1` a `f24`.
///
/// `Display` da la forma única, con los modificadores en ese orden. Dos
/// combinaciones son la misma si lo es su forma única.
///
/// Una tecla de carácter necesita `ctrl`, `alt` o `super`: sin ellos no se
/// podría escribir en el terminal. Las demás, algún modificador, porque solas
/// las usan los programas; las de función pueden ir solas.
///
/// La tecla es la que da la distribución del teclado, no su posición, y aquí no
/// se sabe cuál es: `ctrl+shift+1` y `ctrl+!` son dos combinaciones distintas.
///
/// ```
/// use tg_settings::KeyCombo;
///
/// let combo: KeyCombo = "Shift+Ctrl+T".parse()?;
/// assert_eq!(combo.to_string(), "ctrl+shift+t");
/// # Ok::<(), tg_settings::KeyComboError>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct KeyCombo {
    modifiers: ComboModifiers,
    key: ComboKey,
}

impl KeyCombo {
    /// Crea una combinación, con las mismas reglas que al leerla.
    pub fn new(modifiers: ComboModifiers, key: ComboKey) -> Result<Self, KeyComboError> {
        let unknown = || KeyComboError::UnknownKey(excerpt(&key.to_string()));
        let ComboModifiers {
            ctrl,
            alt,
            shift,
            super_key,
        } = modifiers;
        let strong = ctrl || alt || super_key;
        let key = match key {
            ComboKey::Char(c) => {
                let mut lower = c.to_lowercase();
                let (Some(single), None) = (lower.next(), lower.next()) else {
                    return Err(unknown());
                };
                if c.is_control() || (c.is_whitespace() && c != ' ') {
                    return Err(unknown());
                }
                // Ni los que no se ven, ni un acento suelto, que se pinta sobre
                // el `+` de al lado: el atajo no funcionaría y en el archivo no
                // se notaría. Se dice el código, que es lo que se puede buscar.
                if is_invisible(c) || matches!(c, '\u{300}'..='\u{36f}') {
                    let code = format!("U+{:04X}", u32::from(c));
                    return Err(KeyComboError::UnknownKey(code));
                }
                if !strong {
                    return Err(KeyComboError::CharNeedsModifier);
                }
                ComboKey::Char(single)
            }
            ComboKey::F(1..=24) => key,
            ComboKey::F(_) => return Err(unknown()),
            _ if strong || shift => key,
            _ => return Err(KeyComboError::KeyNeedsModifier),
        };
        Ok(Self { modifiers, key })
    }

    /// Los modificadores.
    pub fn modifiers(self) -> ComboModifiers {
        self.modifiers
    }

    /// La tecla.
    pub fn key(self) -> ComboKey {
        self.key
    }
}

impl FromStr for KeyCombo {
    type Err = KeyComboError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if text.trim().is_empty() {
            return Err(KeyComboError::MissingKey);
        }
        let parts: Vec<&str> = text.split('+').map(str::trim).collect();
        if parts.contains(&"") {
            return Err(KeyComboError::PlusSign);
        }
        let mut modifiers = ComboModifiers::default();
        let mut key = None;
        for (index, part) in parts.iter().enumerate() {
            let name = part.to_lowercase();
            match modifiers.slot(&name) {
                Some((canonical, slot)) => {
                    if *slot {
                        return Err(KeyComboError::RepeatedModifier(canonical));
                    }
                    *slot = true;
                }
                None if index + 1 < parts.len() => {
                    return Err(KeyComboError::UnknownModifier(excerpt(part)));
                }
                None => {
                    let mut chars = part.chars();
                    key = match (chars.next(), chars.next()) {
                        (Some(c), None) => Some(ComboKey::Char(c)),
                        _ => ComboKey::from_name(&name),
                    };
                    if key.is_none() {
                        return Err(KeyComboError::UnknownKey(excerpt(part)));
                    }
                }
            }
        }
        Self::new(modifiers, key.ok_or(KeyComboError::MissingKey)?)
    }
}

/// La forma única de la combinación.
impl fmt::Display for KeyCombo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ComboModifiers {
            ctrl,
            alt,
            shift,
            super_key,
        } = self.modifiers;
        for (name, pressed) in [
            ("ctrl", ctrl),
            ("alt", alt),
            ("shift", shift),
            ("super", super_key),
        ] {
            if pressed {
                write!(f, "{name}+")?;
            }
        }
        self.key.fmt(f)
    }
}

/// Por qué no vale una combinación. El mensaje dice cómo se escribe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyComboError {
    /// No hay tecla: está vacía o solo tiene modificadores.
    MissingKey,
    /// Hay un `+` sin nada a un lado.
    PlusSign,
    /// Lo que va delante de la tecla no es un modificador. Lleva lo escrito,
    /// recortado.
    UnknownModifier(String),
    /// El mismo modificador dos veces. Lleva su nombre canónico.
    RepeatedModifier(&'static str),
    /// La tecla no es un carácter ni un nombre que se conozca. Lleva lo
    /// escrito, recortado, o el código de un carácter que no se ve, como
    /// `U+200B`.
    UnknownKey(String),
    /// Un carácter sin `ctrl`, `alt` ni `super`.
    CharNeedsModifier,
    /// Una tecla con nombre sin ningún modificador.
    KeyNeedsModifier,
}

impl fmt::Display for KeyComboError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingKey => f.write_str("falta la tecla, como la t de `ctrl+t`"),
            Self::PlusSign => {
                f.write_str("la tecla + se escribe `plus`, y un + suelto solo separa teclas")
            }
            Self::UnknownModifier(name) => write!(
                f,
                "no se conoce el modificador `{name}`; valen ctrl, alt, shift y super"
            ),
            Self::RepeatedModifier(name) => write!(f, "el modificador `{name}` está repetido"),
            Self::UnknownKey(name) => write!(
                f,
                "no se conoce la tecla `{name}`; vale un carácter o un nombre, como enter, \
                 space, pageup o f5"
            ),
            Self::CharNeedsModifier => {
                f.write_str("sin ctrl, alt o super no se podría escribir ese carácter")
            }
            Self::KeyNeedsModifier => {
                f.write_str("esa tecla necesita un modificador: sola la usan los programas")
            }
        }
    }
}

impl std::error::Error for KeyComboError {}

/// El nombre de una acción de la interfaz, como `grupo.accion`.
///
/// Son dos o más partes separadas por puntos, cada una con letras minúsculas
/// sin tilde, números y guiones bajos, y que empieza por letra. Aquí se mira
/// solo esa forma: si la acción existe lo sabe la interfaz, que es quien avisa
/// de una que no conoce.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ActionName(String);

impl ActionName {
    /// Lo más largo que puede ser, en bytes.
    pub const MAX_LEN: usize = 64;

    /// El nombre.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for ActionName {
    type Err = InvalidActionName;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        let part = |part: &str| {
            part.starts_with(|c: char| c.is_ascii_lowercase())
                && part
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        };
        if name.len() <= Self::MAX_LEN && name.contains('.') && name.split('.').all(part) {
            Ok(Self(name.to_owned()))
        } else {
            Err(InvalidActionName)
        }
    }
}

impl fmt::Display for ActionName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Un texto que no tiene la forma de un [`ActionName`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidActionName;

impl fmt::Display for InvalidActionName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("no tiene la forma del nombre de una acción, como `grupo.accion`")
    }
}

impl std::error::Error for InvalidActionName {}

/// Qué hace una combinación en el archivo del usuario.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Binding {
    /// Lanza esta acción.
    Action(ActionName),
    /// Nada: quita el atajo de serie, y la combinación llega al terminal. En el
    /// archivo es `false`.
    Unbound,
}

/// Los atajos que escribió el usuario, sin los de serie.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Keybindings(BTreeMap<KeyCombo, Binding>);

impl Keybindings {
    /// Qué escribió el usuario para una combinación.
    pub fn get(&self, combo: KeyCombo) -> Option<&Binding> {
        self.0.get(&combo)
    }

    /// Todos, en un orden fijo que no es el del archivo.
    pub fn iter(&self) -> impl Iterator<Item = (KeyCombo, &Binding)> {
        self.0.iter().map(|(combo, binding)| (*combo, binding))
    }

    /// `true` si el usuario no escribió ninguno.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Los atajos en vigor: los de serie que da la interfaz, con los del
    /// usuario por encima. Uno del usuario sustituye al de serie de la misma
    /// combinación, [`Binding::Unbound`] lo quita, y los demás se añaden. Una
    /// acción puede tener varias combinaciones: darle una nueva no quita la de
    /// serie.
    pub fn over_defaults(
        &self,
        defaults: impl IntoIterator<Item = (KeyCombo, ActionName)>,
    ) -> BTreeMap<KeyCombo, ActionName> {
        let mut merged: BTreeMap<_, _> = defaults.into_iter().collect();
        for (combo, binding) in self.iter() {
            match binding {
                Binding::Action(action) => merged.insert(combo, action.clone()),
                Binding::Unbound => merged.remove(&combo),
            };
        }
        merged
    }
}

impl FromIterator<(KeyCombo, Binding)> for Keybindings {
    fn from_iter<I: IntoIterator<Item = (KeyCombo, Binding)>>(entries: I) -> Self {
        Self(entries.into_iter().collect())
    }
}
