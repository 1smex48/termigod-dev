//! La barra con el núcleo de verdad, montada como la monta la app: con dos funciones y nada más.

// Los sistemas en los que `tg-vt-ghostty` no está vacío.
#![cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64"),
))]

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::pin::pin;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::task::{Context, Poll, Wake, Waker};
    use std::thread::{self, Thread};

    use gpui::{AppContext as _, Focusable as _, TestAppContext, VisualTestContext};
    use tg_agents_view::{AgentsView, Outside};
    use tg_core::session::Access;
    use tg_core::{Command, CoreConfig, CoreHandle, Event, Events, Theme, WorktreesRoot};
    use tg_types::SessionId;
    use tg_vt::{ColorScheme, Palette, Rgb, TerminalColors};

    /// Una carpeta propia, que se borra al acabar.
    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            let name = format!("tg-agents-view-{}", std::process::id());
            Self(std::env::temp_dir().join(name))
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            // Si no se puede, se queda en la carpeta temporal del sistema.
            _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn config(home: &Path) -> CoreConfig {
        let gray = Rgb::new(0x10, 0x10, 0x10);
        CoreConfig {
            conpty_dir: home.join("conpty"),
            settings_file: home.join("settings.toml"),
            layouts_dir: home.join("layouts"),
            recordings_dir: home.join("recordings"),
            sessions_dir: home.join("sessions"),
            worktrees_root: WorktreesRoot::Always(home.join("wt")),
            env: Vec::new(),
            theme: Theme {
                scheme: ColorScheme::Dark,
                colors: TerminalColors {
                    foreground: gray,
                    background: gray,
                    cursor: gray,
                    palette: Palette::xterm([gray; 16]),
                },
            },
        }
    }

    struct Unpark(Thread);

    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }

    /// Lee hasta que llegue algo que cumpla `is_it`, bloqueando este hilo.
    fn wait_for(events: &mut Events, is_it: impl Fn(&Event) -> bool) {
        let waker = Waker::from(Arc::new(Unpark(thread::current())));
        let mut context = Context::from_waker(&waker);
        loop {
            let mut next = pin!(events.next());
            let event = loop {
                match next.as_mut().poll(&mut context) {
                    Poll::Ready(event) => break event.expect("se ha parado antes"),
                    Poll::Pending => thread::park(),
                }
            };
            if is_it(&event) {
                return;
            }
        }
    }

    #[gpui::test]
    fn pide_las_sesiones_y_ensena_la_primera_pantalla(cx: &mut TestAppContext) {
        let folder = Folder::new();
        cx.update(tg_ui::init);
        let core = Arc::new(CoreHandle::start(config(&folder.0)).unwrap());
        let mut events = core.subscribe();
        let outside = Outside {
            go_to: Rc::new(|_: SessionId, _, _| {}),
            new_session: Rc::new(|_, _| {}),
        };
        let window = cx.update(|cx| {
            let core = Arc::clone(&core);
            cx.open_window(Default::default(), |window, cx| {
                let view = cx.new(|cx| AgentsView::new(core, outside, window, cx));
                view.focus_handle(cx).focus(window, cx);
                view
            })
            .unwrap()
        });
        // Sin que se las pida nadie, el núcleo no las lleva.
        wait_for(
            &mut events,
            |event| matches!(event, Event::Sessions(photo) if photo.access == Access::Own),
        );
        // El planificador de los tests de GPUI no admite que lo despierte otro hilo, así que la
        // vista escucha cuando el núcleo ya ha acabado.
        core.send(Command::Quit);
        wait_for(&mut events, |event| *event == Event::Stopped);
        let mut visual = VisualTestContext::from_window(window.into(), cx);
        visual.run_until_parked();
        assert!(visual.debug_bounds("start").is_some());

        // Al soltar la vista no queda nadie más con el núcleo.
        window
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();
        assert_eq!(Arc::strong_count(&core), 1);
    }
}
