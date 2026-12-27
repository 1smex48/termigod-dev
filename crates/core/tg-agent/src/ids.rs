//! Los nombres que se guardan de un agente: el suyo y el de una conversación.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Con qué nombre se guarda un agente: `claude-code`.
///
/// Hasta 32 minúsculas ASCII, cifras y guiones, empezando por una letra. Se
/// serializa como texto, y al leerlo se comprueba.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct AgentId(String);

impl AgentId {
    /// Lo que puede medir, en bytes.
    pub const MAX_LEN: usize = 32;

    /// Crea un nombre, si vale.
    pub fn new(id: impl Into<String>) -> Result<Self, InvalidId> {
        let id = id.into();
        let is_valid = id.len() <= Self::MAX_LEN
            && id.starts_with(|c: char| c.is_ascii_lowercase())
            && id
                .bytes()
                .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-'));
        is_valid.then_some(Self(id)).ok_or(InvalidId::Agent)
    }

    /// El nombre.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// El identificador con el que un agente guarda una conversación.
///
/// Es suyo, y va en los argumentos con los que se le lanza después de haber estado
/// en un archivo. Por eso solo admite letras y cifras ASCII, `-` y `_`, hasta 128,
/// y **no puede empezar por un guion**: el agente lo leería como una opción, y las
/// hay que quitan los permisos. Valen un UUID y un `ses_…` de opencode.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ConversationId(String);

impl ConversationId {
    /// Lo que puede medir, en bytes.
    pub const MAX_LEN: usize = 128;

    /// Crea un identificador, si vale.
    pub fn new(id: impl Into<String>) -> Result<Self, InvalidId> {
        let id = id.into();
        let is_valid = id.len() <= Self::MAX_LEN
            && id.starts_with(|c: char| c.is_ascii_alphanumeric())
            && id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
        is_valid.then_some(Self(id)).ok_or(InvalidId::Conversation)
    }

    /// El identificador.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Un nombre que no vale. No lleva el texto: puede venir de un archivo estropeado, y
/// quien lo lee ya dice cuál.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InvalidId {
    /// No es un [`AgentId`].
    Agent,
    /// No es un [`ConversationId`].
    Conversation,
}

impl fmt::Display for InvalidId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Agent => write!(
                f,
                "el nombre de un agente lleva minúsculas, cifras y guiones, empieza por una \
                 letra y no pasa de {}",
                AgentId::MAX_LEN
            ),
            Self::Conversation => write!(
                f,
                "el identificador de una conversación lleva letras, cifras, guiones y guiones \
                 bajos, empieza por una letra o una cifra y no pasa de {}",
                ConversationId::MAX_LEN
            ),
        }
    }
}

impl std::error::Error for InvalidId {}

impl TryFrom<String> for AgentId {
    type Error = InvalidId;

    fn try_from(id: String) -> Result<Self, InvalidId> {
        Self::new(id)
    }
}

impl TryFrom<String> for ConversationId {
    type Error = InvalidId;

    fn try_from(id: String) -> Result<Self, InvalidId> {
        Self::new(id)
    }
}

impl From<AgentId> for String {
    fn from(id: AgentId) -> Self {
        id.0
    }
}

impl From<ConversationId> for String {
    fn from(id: ConversationId) -> Self {
        id.0
    }
}

impl fmt::Display for AgentId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for ConversationId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_nombre_de_un_agente() {
        for id in ["claude-code", "codex", "a", "a1-", &"a".repeat(32)] {
            assert_eq!(AgentId::new(id).unwrap().as_str(), id);
        }
        for id in [
            "",
            "-a",
            "1a",
            "Codex",
            "claude code",
            "claude_code",
            "../codex",
            "ñ",
            &"a".repeat(33),
        ] {
            assert_eq!(AgentId::new(id), Err(InvalidId::Agent), "se aceptó «{id}»");
        }
    }

    /// Lo que no pasa es lo que el agente podría leer como otra cosa.
    #[test]
    fn el_identificador_de_una_conversacion_no_puede_ser_una_opcion() {
        for id in [
            "0f8fad5b-d9cb-469f-a165-70867728950e",
            "ses_4f2A",
            "7",
            &"a".repeat(128),
        ] {
            assert_eq!(ConversationId::new(id).unwrap().as_str(), id);
        }
        for id in [
            "",
            "-",
            "--dangerously-skip-permissions",
            "-c",
            "_a",
            "a b",
            "a\n",
            "a\0",
            "a=b",
            "a/b",
            "a\\b",
            "a\"b",
            "a;b",
            "á",
            &"a".repeat(129),
        ] {
            let id = ConversationId::new(id);
            assert_eq!(id, Err(InvalidId::Conversation));
        }
    }

    #[test]
    fn van_y_vuelven_por_json_y_al_leerlos_se_comprueban() {
        let agent = AgentId::new("codex").unwrap();
        assert_eq!(serde_json::to_string(&agent).unwrap(), r#""codex""#);
        assert_eq!(
            serde_json::from_str::<AgentId>(r#""codex""#).unwrap(),
            agent
        );
        let conversation = ConversationId::new("ses_1").unwrap();
        assert_eq!(serde_json::to_string(&conversation).unwrap(), r#""ses_1""#);
        let read = serde_json::from_str::<ConversationId>(r#""ses_1""#);
        assert_eq!(read.unwrap(), conversation);

        let error = serde_json::from_str::<AgentId>(r#""Codex""#).unwrap_err();
        assert!(error.to_string().starts_with("el nombre de un agente"));
        let error = serde_json::from_str::<ConversationId>(r#""--resume""#).unwrap_err();
        let error = error.to_string();
        assert!(error.starts_with("el identificador de una conversación"));
        assert!(!error.contains("--resume"), "{error}");
        for json in ["null", "7", "[]"] {
            assert!(serde_json::from_str::<AgentId>(json).is_err());
            assert!(serde_json::from_str::<ConversationId>(json).is_err());
        }
    }
}
