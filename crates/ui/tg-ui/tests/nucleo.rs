//! El puente con el núcleo de verdad.

// Los sistemas en los que `tg-vt-ghostty` no está vacío.
#![cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64"),
))]

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::task::{Context, Wake, Waker};
    use std::thread::{self, Thread};

    use gpui::TestAppContext;
    use tg_core::{Command, CoreConfig, CoreHandle, Event, Events, Theme, WorktreesRoot};
    use tg_types::Surface;
    use tg_vt::{ColorScheme, Palette, Rgb, TerminalColors};

    /// Una carpeta que no existe: el núcleo no encuentra nada en ella, y nada de lo
    /// que se le pide aquí escribe.
    fn config() -> CoreConfig {
        let home: PathBuf = std::env::temp_dir().join(format!("tg-ui-{}", std::process::id()));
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
        let mut context = Context::from_waker(&waker);
        while reading.as_mut().poll(&mut context).is_pending() {
            thread::park();
        }
        drop(reading);
        all
    }

    #[gpui::test]
    fn llega_todo_y_en_orden(cx: &mut TestAppContext) {
        let core = CoreHandle::start(config()).unwrap();
        let events = core.subscribe();
        let same = core.subscribe();
        core.send(Command::LoadLayout {
            surface: Surface::TerminalFirst,
        });

        // El planificador de los tests de GPUI no admite que lo despierte otro hilo,
        // así que se escucha cuando el núcleo ya ha acabado: `events` se suscribió
        // antes, y lo recibe todo antes que `same`.
        core.send(Command::Quit);
        let expected = read_all(same);
        let received = Rc::new(RefCell::new(Vec::new()));
        let task = cx.update(|cx| {
            let received = Rc::clone(&received);
            tg_ui::listen(events, cx, move |event, _| {
                received.borrow_mut().push(event)
            })
        });
        cx.run_until_parked();

        assert_eq!(*received.borrow(), expected);
        assert!(matches!(expected[0], Event::Settings(_)), "{expected:?}");
        assert_eq!(expected.last(), Some(&Event::Stopped));
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
        assert!(task.is_ready(), "la tarea no acaba");
    }
}
