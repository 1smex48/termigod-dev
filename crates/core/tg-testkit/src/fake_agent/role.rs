//! Por quién se hace pasar `fake-agent`.

use std::env::consts::EXE_SUFFIX;
use std::path::Path;

/// Un agente del que `fake-agent` sabe hacer. Con cuáles argumentos y qué conversación
/// abre está en la ayuda, «Hacer de un agente».
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    /// Claude Code.
    ClaudeCode,
    /// Codex.
    Codex,
    /// opencode.
    OpenCode,
}

impl Role {
    /// Todos.
    pub const ALL: [Self; 3] = [Self::ClaudeCode, Self::Codex, Self::OpenCode];

    /// Con qué nombre lo guarda Termigod.
    pub fn id(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
        }
    }

    /// Cómo se llama, para personas.
    pub fn name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::OpenCode => "opencode",
        }
    }

    /// Cómo se llama su programa, sin la extensión que lleva en Windows.
    pub fn program(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
        }
    }

    /// Cómo se llama el archivo de su programa en este sistema.
    pub fn file(self) -> String {
        format!("{}{EXE_SUFFIX}", self.program())
    }

    /// Lo que contesta a `--version` si no se dice otra cosa: la versión publicada el
    /// 2026-12-26, a su manera.
    pub fn answer(self) -> &'static str {
        match self {
            Self::ClaudeCode => "2.1.358 (Claude Code)",
            Self::Codex => "codex-cli 0.180.0",
            Self::OpenCode => "opencode v2.6.7",
        }
    }

    /// De quién es un programa que se llama así, por el nombre de su archivo.
    pub fn of_program(program: &Path) -> Option<Self> {
        let name = program.file_stem()?;
        let mut all = Self::ALL.into_iter();
        all.find(|role| name.eq_ignore_ascii_case(role.program()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_sabe_de_quien_es_por_el_nombre_de_su_archivo() {
        for role in Role::ALL {
            let program = Path::new("una carpeta").join(role.file());
            assert_eq!(Role::of_program(&program), Some(role));
            assert_eq!(Role::of_program(Path::new(role.program())), Some(role));
            // En Windows da igual cómo se escriban las mayúsculas.
            let upper = role.program().to_uppercase();
            assert_eq!(Role::of_program(Path::new(&upper)), Some(role));
        }
        for other in [
            "",
            "fake-agent",
            "fake-agent.exe",
            "claude-code",
            "claude/x",
        ] {
            assert_eq!(Role::of_program(Path::new(other)), None, "{other}");
        }
    }
}
