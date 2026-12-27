//! El pseudoterminal y el núcleo de terminal de este sistema, juntos en un anfitrión:
//! los mismos que empaqueta `tg-core`.

use std::sync::Arc;

use tg_pty::PtySystem;
use tg_term::InProcHost;

use crate::asked::{Asked, Listening};

pub use backend::RESIZE_PULLS_SCROLLBACK;

/// Un anfitrión que apunta en `asked` lo que pregunten sus programas. El error es para
/// enseñárselo a una persona.
pub fn new_host(asked: &Arc<Asked>) -> Result<InProcHost, String> {
    Ok(host_on(ptys()?, asked))
}

/// Lo mismo, con esos pseudoterminales.
pub fn host_on(ptys: impl PtySystem + Send + Sync + 'static, asked: &Arc<Asked>) -> InProcHost {
    let asked = Arc::clone(asked);
    InProcHost::new(Listening { ptys, asked }, backend::new)
}

#[cfg(windows)]
fn ptys() -> Result<tg_pty::ConptySystem, String> {
    /// Donde lo deja `cargo xtask fetch-native`.
    const PAIR: &str = "target/native/conpty-1.25.261109001";
    let dir = crate::program::root().join(PAIR);
    if !dir.is_dir() {
        return Err(format!(
            "falta el par de ConPTY, en {PAIR}: lo trae `cargo xtask fetch-native`"
        ));
    }
    tg_pty::ConptySystem::load(&dir).map_err(|error| error.to_string())
}

#[cfg(unix)]
fn ptys() -> Result<tg_pty::UnixPtySystem, String> {
    Ok(tg_pty::UnixPtySystem)
}

// Los sistemas en los que `tg-vt-ghostty` no está vacío.
#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64"),
))]
mod backend {
    use tg_vt::{GridSize, InputConfig, Result, TerminalBackend, TerminalOptions};
    use tg_vt_ghostty::GhosttyBackend;
    pub use tg_vt_ghostty::RESIZE_PULLS_SCROLLBACK;

    pub fn new(
        size: GridSize,
        options: TerminalOptions,
        input: InputConfig,
    ) -> Result<Box<dyn TerminalBackend>> {
        Ok(Box::new(GhosttyBackend::new(size, options, input)?))
    }
}

#[cfg(not(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64"),
)))]
mod backend {
    use tg_vt::{Error, GridSize, InputConfig, Result, TerminalBackend, TerminalOptions};

    pub const RESIZE_PULLS_SCROLLBACK: bool = false;

    pub fn new(
        _: GridSize,
        _: TerminalOptions,
        _: InputConfig,
    ) -> Result<Box<dyn TerminalBackend>> {
        Err(Error::new("crearlo", "este sistema no tiene ninguno"))
    }
}
