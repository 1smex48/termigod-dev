//! El identificador de una foto.

use serde::{Deserialize, Serialize};

/// El de un árbol de git, que es como se guarda una foto: [`tg_git::Tree::id`].
///
/// Es solo su nombre. Que el árbol siga en el almacén se sabe al pedírselo a `tg_git`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct TreeId(String);

impl TreeId {
    /// Lo que se dice de uno que no vale. No lleva lo que ponía.
    pub(crate) const WRONG: &str = "no es el identificador de una foto";

    /// `None` si no es el identificador entero de un objeto de git.
    pub fn new(id: &str) -> Option<Self> {
        is_object(id.as_bytes()).then(|| Self(id.to_owned()))
    }

    /// Como lo escribe git.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Si es un identificador entero: 40 cifras, o 64 en un repositorio con SHA-256.
pub(crate) fn is_object(id: &[u8]) -> bool {
    matches!(id.len(), 40 | 64) && id.iter().all(u8::is_ascii_hexdigit)
}

impl From<&tg_git::Tree> for TreeId {
    fn from(tree: &tg_git::Tree) -> Self {
        Self(tree.id().to_owned())
    }
}

impl TryFrom<String> for TreeId {
    type Error = &'static str;

    fn try_from(id: String) -> Result<Self, Self::Error> {
        Self::new(&id).ok_or(Self::WRONG)
    }
}

impl From<TreeId> for String {
    fn from(id: TreeId) -> Self {
        id.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_vale_un_identificador_entero() {
        for (id, is_good) in [
            ("4b825dc642cb6eb9a060e54bf8d69288fbee4904", true),
            (&"a".repeat(64), true),
            (&"a".repeat(39), false),
            (&"a".repeat(41), false),
            (&"g".repeat(40), false),
            ("HEAD", false),
            ("", false),
        ] {
            assert_eq!(TreeId::new(id).is_some(), is_good, "{id}");
            let json = serde_json::to_string(id).unwrap();
            let read = serde_json::from_str::<TreeId>(&json);
            assert_eq!(read.is_ok(), is_good, "{id}");
        }
    }
}
