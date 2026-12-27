//! La vista con el núcleo de verdad.

// Los sistemas en los que `tg-vt-ghostty` no está vacío.
#![cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64"),
))]

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::sync::Arc;
    use std::task::{Context as TaskContext, Wake, Waker};
    use std::thread::{self, Thread};

    use gpui::{
        App, AppContext as _, Context, FocusHandle, Focusable, IntoElement, Render, SharedString,
        TestAppContext, Window, div,
    };
    use tg_core::{Command, CoreConfig, CoreHandle, Event, Events, Theme, WorktreesRoot};
    use tg_shell::{Panel, Panels, Shell};
    use tg_types::{Axis, LayoutNode, LayoutSpec, PanelId, PanelKind, Surface};
    use tg_vt::{ColorScheme, Palette, Rgb, TerminalColors};

    /// Una carpeta propia, que se borra al acabar.
    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            let name = format!("tg-shell-{}", std::process::id());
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

    /// Lee hasta el final, bloqueando este hilo.
    fn read_all(mut events: Events) -> Vec<Event> {
        struct Unpark(Thread);
        impl Wake for Unpark {
            fn wake(self: Arc<Self>) {
                self.0.unpark();
            }
        }
        let waker = Waker::from(Arc::new(Unpark(thread::current())));
        let mut all = Vec::new();
        let mut reading = Box::pin(async {
            while let Some(event) = events.next().await {
                all.push(event);
            }
        });
        let mut context = TaskContext::from_waker(&waker);
        while reading.as_mut().poll(&mut context).is_pending() {
            thread::park();
        }
        drop(reading);
        all
    }

    struct Plain(FocusHandle);

    impl Panel for Plain {
        fn title(&self, _: &App) -> SharedString {
            "Panel".into()
        }
    }

    impl Focusable for Plain {
        fn focus_handle(&self, _: &App) -> FocusHandle {
            self.0.clone()
        }
    }

    impl Render for Plain {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    #[gpui::test]
    fn se_ve_la_disposicion_que_se_guardo(cx: &mut TestAppContext) {
        let folder = Folder::new();
        let terminal = |id| LayoutNode::panel(PanelId::new(id), PanelKind::Terminal);
        let layout = LayoutNode::split(Axis::Vertical, [(3, terminal(40)), (1, terminal(41))]);
        let layout = LayoutSpec::new(layout).unwrap();
        let surface = Surface::AgentsFirst;

        let first = CoreHandle::start(config(&folder.0)).unwrap();
        let events = first.subscribe();
        first.send(Command::SaveLayout { surface, layout });
        first.send(Command::Quit);
        assert!(read_all(events).contains(&Event::LayoutSaved { surface }));

        cx.update(tg_ui::init);
        let core = Arc::new(CoreHandle::start(config(&folder.0)).unwrap());
        let events = core.subscribe();
        let made = Rc::new(RefCell::new(Vec::new()));
        let panels = Panels::new().with(PanelKind::Terminal, {
            let made = Rc::clone(&made);
            move |panel, _, cx| {
                made.borrow_mut().push(panel.id);
                cx.new(|cx| Plain(cx.focus_handle()))
            }
        });
        let window = cx.update(|cx| {
            let core = Arc::clone(&core);
            cx.open_window(Default::default(), |window, cx| {
                cx.new(|cx| Shell::new(core, surface, panels, window, cx))
            })
            .unwrap()
        });
        // El planificador de los tests de GPUI no admite que lo despierte otro hilo, así
        // que la vista escucha cuando el núcleo ya ha acabado.
        core.send(Command::Quit);
        assert_eq!(read_all(events).last(), Some(&Event::Stopped));
        assert!(made.borrow().is_empty());
        cx.run_until_parked();
        assert_eq!(*made.borrow(), [PanelId::new(40), PanelId::new(41)]);
        window
            .read_with(cx, |shell, _| assert_eq!(shell.surface(), surface))
            .unwrap();

        // Al soltar la vista no queda nadie más con el núcleo.
        window
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();
        assert_eq!(Arc::strong_count(&core), 1);
    }
}
