//! Un terminal entero, como el de la app, para lanzar algo dentro.

use std::env;
use std::ffi::OsString;
use std::path::Path;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use tg_pty::{ClosePolicy, CommandSpec, GlyphWidth, SpawnSpec};
use tg_term::{HiddenQueries, InProcHost, OpenSpec, Theme};
use tg_types::GridSize;
use tg_vt::{
    CellPixels, ColorScheme, InputConfig, InputEvent, Key, KeyAction, KeyEvent, Modifiers, Palette,
    Rgb, TerminalColors, TerminalOptions,
};
use tg_vt_ghostty::GhosttyBackend;

use crate::support::LIMIT;

pub fn host() -> InProcHost {
    #[cfg(windows)]
    let ptys = tg_pty::ConptySystem::load(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(3)
            .unwrap()
            .join("target/native/conpty-1.25.261109001"),
    )
    .unwrap();
    #[cfg(unix)]
    let ptys = tg_pty::UnixPtySystem;
    InProcHost::new(ptys, |size, options, input| {
        Ok(Box::new(GhosttyBackend::new(size, options, input)?))
    })
}

/// Ese programa en esa carpeta, con el entorno de este proceso y esas variables en lugar de
/// las suyas. Al cerrar se mata todo.
pub fn open_spec<const N: usize>(
    program: &Path,
    args: &[String],
    cwd: &Path,
    ours: [(&'static str, impl Into<OsString>); N],
) -> OpenSpec {
    let mut vars: Vec<_> = env::vars_os().collect();
    vars.retain(|(name, _)| {
        ours.iter()
            .all(|(ours, _)| !name.eq_ignore_ascii_case(ours))
    });
    vars.extend(ours.map(|(name, value)| (name.into(), value.into())));
    let gray = Rgb::new(200, 200, 200);
    OpenSpec {
        spawn: SpawnSpec {
            command: CommandSpec::Args {
                program: program.to_owned(),
                args: args.iter().map(Into::into).collect(),
            },
            cwd: cwd.to_owned(),
            env: vars,
            size: GridSize::new(100, 30).unwrap(),
            glyph_width: GlyphWidth::Grapheme,
            on_close: ClosePolicy::KillTree,
        },
        cell_px: CellPixels::new(8, 16).unwrap(),
        options: TerminalOptions {
            scrollback_lines: 100,
            scrollback_max_bytes: None,
            grapheme_clustering: true,
            resize_pulls_scrollback: tg_vt_ghostty::RESIZE_PULLS_SCROLLBACK,
            kitty_image_storage_limit: 0,
        },
        input: InputConfig::ALL,
        theme: Theme {
            scheme: ColorScheme::Dark,
            colors: TerminalColors {
                foreground: gray,
                background: Rgb::new(0, 0, 0),
                cursor: gray,
                palette: Palette::xterm([gray; 16]),
            },
        },
        record_to: None,
        hidden_queries: HiddenQueries::default(),
    }
}

/// Pulsar una tecla que no escribe nada.
pub fn press(key: Key, mods: Modifiers) -> InputEvent {
    InputEvent::Key(KeyEvent {
        key,
        mods,
        consumed_mods: Modifiers::NONE,
        text: None,
        unshifted: match key {
            Key::Char(char) => Some(char),
            _ => None,
        },
        action: KeyAction::Press,
        physical: None,
    })
}

struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// Lo que da `future`, que no puede tardar más de [`LIMIT`].
pub fn block_on<T>(future: impl Future<Output = T>) -> T {
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = pin!(future);
    let start = Instant::now();
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut context) {
            return value;
        }
        assert!(start.elapsed() < LIMIT, "no acaba");
        thread::park_timeout(Duration::from_millis(100));
    }
}
