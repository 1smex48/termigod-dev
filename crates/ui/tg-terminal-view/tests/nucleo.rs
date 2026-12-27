//! La vista con el núcleo de verdad.

// Los sistemas en los que `tg-vt-ghostty` no está vacío.
#![cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64"),
))]

#[cfg(test)]
mod tests {
    use std::pin::pin;
    use std::sync::Arc;
    use std::task::{Context, Poll, Wake, Waker};
    use std::thread::{self, Thread};

    use gpui::{TestAppContext, px, size};
    use tg_core::{CoreConfig, CoreHandle, Event, Events, Request, WorktreesRoot};
    use tg_settings::Settings;
    use tg_terminal_view::TerminalView;
    use tg_types::TerminalId;
    use tg_vt::{ColorScheme, Frame, GridSize};

    /// Una carpeta que no existe: el núcleo no encuentra nada en ella, y nada de lo que
    /// se le pide aquí escribe.
    fn config() -> CoreConfig {
        let name = format!("tg-terminal-view-{}", std::process::id());
        let home = std::env::temp_dir().join(name);
        CoreConfig {
            conpty_dir: home.join("conpty"),
            settings_file: home.join("settings.toml"),
            layouts_dir: home.join("layouts"),
            recordings_dir: home.join("recordings"),
            sessions_dir: home.join("sessions"),
            worktrees_root: WorktreesRoot::Always(home.join("wt")),
            env: Vec::new(),
            theme: tg_ui::Theme::for_scheme(ColorScheme::Dark).for_core(),
        }
    }

    /// El evento siguiente, bloqueando este hilo.
    fn next(events: &mut Events) -> Option<Event> {
        struct Unpark(Thread);
        impl Wake for Unpark {
            fn wake(self: Arc<Self>) {
                self.0.unpark();
            }
        }
        let waker = Waker::from(Arc::new(Unpark(thread::current())));
        let mut context = Context::from_waker(&waker);
        let mut reading = pin!(events.next());
        loop {
            match reading.as_mut().poll(&mut context) {
                Poll::Ready(event) => return event,
                Poll::Pending => thread::park(),
            }
        }
    }

    /// Lo que la vista manda llega al núcleo, y para el terminal que es: como no existe,
    /// contesta que no puede.
    #[gpui::test]
    fn el_tamano_llega_al_nucleo(cx: &mut TestAppContext) {
        let core = Arc::new(CoreHandle::start(config()).unwrap());
        let mut events = core.subscribe();
        let terminal = TerminalId::new(41);
        cx.update(tg_ui::init);
        let window = cx.open_window(size(px(400.), px(300.)), |window, cx| {
            let screen = Frame::blank(GridSize::new(80, 24).unwrap());
            let core = Arc::clone(&core);
            TerminalView::new(terminal, screen, core, &Settings::default(), window, cx)
        });
        cx.run_until_parked();
        let view = window.root(cx).unwrap();
        assert!(view.read_with(cx, |view, _| view.renders()) >= 1);

        let error = loop {
            match next(&mut events) {
                Some(Event::Error(error)) => break error,
                Some(Event::Settings(_)) => {}
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(error.request, Request::Resize(terminal));
    }
}
