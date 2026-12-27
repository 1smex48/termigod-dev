//! Lo que se empaqueta: el pseudoterminal y el núcleo de terminal de este
//! sistema, juntos en un anfitrión. Es el único sitio que nombra los dos.

pub(crate) use native::{RESIZE_PULLS_SCROLLBACK, new_host};

// Los sistemas en los que `tg-vt-ghostty` no está vacío.
#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64"),
))]
mod native {
    use std::path::Path;

    use tg_term::InProcHost;
    use tg_vt_ghostty::GhosttyBackend;
    pub(crate) use tg_vt_ghostty::RESIZE_PULLS_SCROLLBACK;

    /// `conpty_dir` es la carpeta del par de ConPTY; en Linux y macOS no se mira.
    /// El error es para enseñárselo a una persona.
    pub(crate) fn new_host(conpty_dir: &Path) -> Result<InProcHost, String> {
        #[cfg(windows)]
        let ptys = tg_pty::ConptySystem::load(conpty_dir).map_err(|error| error.to_string())?;
        #[cfg(unix)]
        let (ptys, _) = (tg_pty::UnixPtySystem, conpty_dir);
        Ok(InProcHost::new(ptys, |size, options, input| {
            Ok(Box::new(GhosttyBackend::new(size, options, input)?))
        }))
    }
}

#[cfg(not(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64"),
)))]
mod native {
    use std::path::Path;

    use tg_term::InProcHost;

    pub(crate) const RESIZE_PULLS_SCROLLBACK: bool = false;

    pub(crate) fn new_host(_: &Path) -> Result<InProcHost, String> {
        Err("Termigod no tiene núcleo de terminal para este sistema".to_owned())
    }
}
