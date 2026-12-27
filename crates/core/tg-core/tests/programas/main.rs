//! El núcleo entero, con programas de verdad: `fake-agent` en un pseudoterminal
//! de este sistema, visto solo a través de [`CoreHandle`](tg_core::CoreHandle).
//!
//! En Windows cargan el par de ConPTY que deja `cargo xtask fetch-native`. No se
//! lee ni se escribe nada del usuario: cada test pone sus carpetas y su entorno.
//!
//! Lo que cumple cada pieza lo miran los tests de su crate, y lo que hace falta
//! forzar, con un anfitrión de mentira, los de `src/tests.rs`.

// Los sistemas en los que `tg-vt-ghostty` no está vacío.
#![cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64"),
))]

#[cfg(test)]
mod support;

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::sync::atomic::AtomicU32;
    use std::time::{Duration, Instant};

    use tg_core::{Command, CoreHandle, Event, Request};
    use tg_term::{ProgramExit, recording};
    use tg_testkit::fake_agent::{self, CtrlC, LIFETIME_MS, Order, Report};
    use tg_types::{Surface, TerminalId, preset};
    use tg_vt::{CellPos, Color, ColorScheme, InputEvent, Scroll, TermEvent, TextSpan};
    use tg_vt_ghostty::GhosttyBackend;

    use crate::support::*;

    /// Windows repite los números de proceso, y al que matan deja su carpeta: con ella, un test
    /// de sesiones fallaba al empezar.
    #[test]
    fn la_carpeta_de_un_test_no_puede_ser_la_que_dejo_otro() {
        // Con una carpeta y una cuenta propias: `cargo test` ejecuta todos en un proceso, y en la
        // de todos el número siguiente puede ser ya el de otro.
        let base = Home::new();
        let new = || Home::new_in(base.dir(), &AtomicU32::new(0));
        let left = new();
        fs::write(left.dir().join("resto"), "").unwrap();
        let other = new();
        assert_ne!(other.dir(), left.dir());
        assert_eq!(fs::read_dir(other.dir()).unwrap().count(), 0);
    }

    #[test]
    fn se_abre_se_escribe_se_redimensiona_y_se_cierra() {
        let home = agent_home();
        let mut window = Window::open(home.config());
        let terminal = window.run([
            Order::OnCtrlC(CtrlC::Exit(7)),
            Order::Raw,
            Order::Pid,
            Order::Title("mi título".into()),
            Order::Read(Some(b"!".to_vec())),
            // Sin esto, Ctrl+C sería un byte más.
            Order::Cooked,
            // Mira su tamaño hasta que se le manda acabar: con un plazo, en una
            // máquina lenta acababa antes de ver el último.
            Order::WatchSize(LIFETIME_MS),
            Order::Exit(1),
        ]);
        window.until("los ajustes", |window| !window.others.is_empty());
        assert!(matches!(window.others[..], [Event::Settings(_)]));
        let pid = window.pid(terminal);
        assert_alive(pid);
        let title = TermEvent::Title("mi título".to_owned());
        window.until("el título", |window| {
            window.pane(terminal).events.contains(&title)
        });
        // Cada letra por su cuenta: llegan todas y en orden.
        for letter in "abcdefghijklmnopqrstuvwxyz!".chars() {
            window.paste(terminal, &letter.to_string());
        }
        window.until("lo que se escribe", |window| {
            window.pane(terminal).received() == b"abcdefghijklmnopqrstuvwxyz!"
        });
        window.report(terminal, "la marca", |report| {
            (*report == Report::MarkerSeen).then_some(())
        });
        // De varios seguidos, vale el último.
        for cols in [90, 80, 70, 60] {
            window.send(Command::Resize {
                terminal,
                size: size(cols, 30),
                cell_px: cell_px(),
            });
        }
        window.report(terminal, "el tamaño nuevo", |report| {
            (*report == Report::Size(Some((60, 30)))).then_some(())
        });
        let screen = window.pane(terminal).screen.as_ref().unwrap();
        assert_eq!(screen.size, size(60, 30));
        window.press_ctrl_c(terminal);
        window.until("que salga", |window| window.pane(terminal).exit.is_some());
        assert_eq!(window.pane(terminal).exit, Some(ProgramExit::Code(7)));
        // Que salga el programa no cierra el terminal.
        assert!(!window.pane(terminal).ended);
        window.send(Command::Close { terminal });
        window.until("que se cierre", |window| window.pane(terminal).ended);
        wait_gone(pid);
        assert_eq!(window.errors, []);
    }

    /// Lo que ya no cabe en la pantalla se vuelve a ver con sus colores, y lo que
    /// escribe el programa mientras tanto no lo mueve.
    #[test]
    fn se_sube_por_el_historial_y_escribir_vuelve_abajo() {
        let home = agent_home();
        let mut window = Window::open(home.config());
        let lines = |name: &str, count: usize| -> Order {
            let lines = (0..count).map(|line| format!("\x1b[31m{name} {line}\x1b[m\r\n"));
            Order::Write(lines.collect::<String>().into())
        };
        let terminal = window.run([
            Order::Raw,
            // Pide que le avisen del foco: así se le puede decir que siga sin
            // escribir, que volvería abajo.
            Order::Write(b"\x1b[?1004h".to_vec()),
            lines("primera", 100),
            Order::Read(Some(b"\x1b[I".to_vec())),
            lines("segunda", 50),
            Order::Read(None),
        ]);
        window.until_text(terminal, "primera 99");
        let screen = |window: &Window| window.pane(terminal).screen.clone().unwrap();
        let has_moved = |window: &Window| screen(window).lines_below() > 0;
        // Su salto de línea puede llegar después.
        window.until("la fila de debajo", |window| {
            screen(window).rows[39].text().trim_end().is_empty()
        });
        let bottom = screen(&window);
        assert_eq!(bottom.lines_below(), 0);
        let to = Scroll::To(bottom.top_line - 20);
        window.send(Command::Scroll { terminal, to });
        window.until("lo de antes", has_moved);
        let moved = screen(&window);
        assert_eq!(moved.lines_below(), 20);
        assert_eq!(moved.rows[20].cells, bottom.rows[0].cells);
        // La de arriba ya no estaba en la pantalla, y sigue siendo roja.
        let row = &moved.rows[0];
        let text = row.text();
        assert!(text.starts_with("primera "), "{text}");
        assert!(!window.pane(terminal).text().contains("primera 99"));
        assert_eq!(row.cells[0].fg, Color::Indexed(1));
        assert!(!moved.cursor.visible);

        let event = InputEvent::Focus(true);
        window.send(Command::Input { terminal, event });
        window.until("las que escribe después", |window| {
            screen(window).lines.last >= bottom.lines.last + 50
        });
        let later = screen(&window);
        assert_eq!(later.top_line, moved.top_line);
        assert_eq!(later.rows, moved.rows);

        // Lo que se copia: el final de una línea del historial y el principio de
        // la siguiente.
        let (from, to) = (moved.top_line + 1, moved.top_line);
        let span = TextSpan::new(CellPos::new(from, 6), CellPos::new(to, 8));
        window.send(Command::ReadText { terminal, span });
        window.until("el texto", |window| window.others.len() > 1);
        let number = text.trim_end().strip_prefix("primera ").unwrap();
        let text = format!("{number}\nprimera");
        let read = Event::TextRead {
            terminal,
            span,
            text,
        };
        assert_eq!(window.others[1..], [read]);
        // Pedirlo no mueve la pantalla.
        assert_eq!(screen(&window).top_line, moved.top_line);

        window.paste(terminal, "!");
        window.until("lo que se escribe", |window| {
            window.pane(terminal).received() == b"!"
        });
        assert!(!has_moved(&window));
        assert!(window.pane(terminal).text().contains("segunda 49"));
        assert_eq!(window.errors, []);
    }

    #[test]
    fn dos_a_la_vez_no_se_mezclan() {
        let home = agent_home();
        let mut window = Window::open(home.config());
        let script = |name: &str| {
            [
                Order::Raw,
                Order::Pid,
                Order::Write(format!("soy {name}\r\n").into()),
                Order::Read(None),
            ]
        };
        let (one, two) = (window.run(script("uno")), window.run(script("dos")));
        window.until_text(one, "soy uno");
        window.until_text(two, "soy dos");
        window.paste(one, "para uno");
        window.paste(two, "para dos");
        window.until("lo de cada uno", |window| {
            window.pane(one).received() == b"para uno" && window.pane(two).received() == b"para dos"
        });
        let (first, second) = (window.pid(one), window.pid(two));
        window.send(Command::Close { terminal: one });
        window.until("que se cierre el primero", |window| window.pane(one).ended);
        wait_gone(first);
        assert_alive(second);
        window.paste(two, "?");
        window.until("que el otro siga", |window| {
            window.pane(two).received() == b"para dos?"
        });
        // El que ya no está lo dice, y con su número.
        window.paste(one, "nada");
        window.until("el error", |window| !window.errors.is_empty());
        assert_eq!(window.errors[0].request, Request::Input(one));
        assert!(window.errors[0].gone);
        window.core = None;
        window.until_stopped();
        wait_gone(second);
    }

    /// Lo que pregunta un programa que quiere saber el color del fondo, y si el
    /// tema es claro u oscuro.
    fn ask_theme() -> [Order; 2] {
        [b"\x1b]11;?\x1b\\".to_vec(), b"\x1b[?996n".to_vec()].map(|bytes| Order::Query {
            timeout_ms: 20_000,
            bytes,
        })
    }

    /// Lo que le contestan.
    fn theme_answers(window: &mut Window, terminal: TerminalId, count: usize) -> Vec<String> {
        let answers = |window: &Window| -> Vec<String> {
            let Some(pane) = window.panes.get(&terminal) else {
                return Vec::new();
            };
            let replies = pane
                .reports()
                .into_iter()
                .filter_map(|report| match report {
                    Report::Reply { bytes, .. } => Some(String::from_utf8(bytes).unwrap()),
                    Report::NoReply { .. } => Some("nada".to_owned()),
                    _ => None,
                });
            replies.collect()
        };
        window.until("las respuestas", |window| answers(window).len() >= count);
        answers(window)
    }

    #[test]
    fn el_tema_llega_a_los_abiertos_y_a_los_que_se_abren() {
        const DARK: [&str; 2] = ["\x1b]11;rgb:1010/1010/1010\x1b\\", "\x1b[?997;1n"];
        const LIGHT: [&str; 2] = ["\x1b]11;rgb:e0e0/e0e0/e0e0\x1b\\", "\x1b[?997;2n"];
        let home = agent_home();
        let mut window = Window::open(home.config());
        let mut script = vec![Order::Raw];
        script.extend(ask_theme());
        // Que le avisen cuando cambie. La palabra dice que ya está pedido.
        script.push(Order::Write(b"\x1b[?2031hpedido\r\n".to_vec()));
        script.push(Order::Read(Some(b"n".to_vec())));
        script.extend(ask_theme());
        let first = window.run(script);
        assert_eq!(theme_answers(&mut window, first, 2), DARK);
        window.until_text(first, "pedido");
        window.send(Command::SetTheme(theme(ColorScheme::Light, 0xe0).into()));
        assert_eq!(theme_answers(&mut window, first, 4)[2..], LIGHT);
        assert_eq!(window.pane(first).received(), b"\x1b[?997;2n");
        let mut script = vec![Order::Raw];
        script.extend(ask_theme());
        let second = window.run(script);
        assert_eq!(theme_answers(&mut window, second, 2), LIGHT);
        assert_eq!(window.errors, []);
    }

    /// Nadie lee mientras el programa escribe 8 MiB: ni lo para, ni se acumula
    /// nada. Al volver llega lo que quedó sin leer y después cómo ha acabado todo.
    ///
    /// Al acabar el programa, el terminal todavía puede tener en cola 1 MiB sin
    /// procesar, y quien lee entonces recibe un fotograma por trozo. Por eso se
    /// espera antes a que otro que mira vea el final de la salida.
    #[test]
    fn a_quien_tarda_en_leer_le_llega_lo_ultimo() {
        let home = agent_home();
        let mut window = Window::open(home.config());
        let terminal = window.run([
            Order::Raw,
            Order::Pid,
            Order::Read(Some(b"!".to_vec())),
            Order::Flood(8),
            Order::Write("acabado\r\n".into()),
            Order::Exit(0),
        ]);
        let pid = window.pid(terminal);
        window.paste(terminal, "!");
        wait_gone(pid);
        let mut other = window.core.as_ref().unwrap().subscribe();
        let deadline = Instant::now() + LIMIT;
        loop {
            match next_event(&mut other, deadline) {
                Some(Some(Event::Updated { update, .. })) if update.output_ended => break,
                Some(Some(_)) => {}
                end => panic!("no acaba la salida: {end:?}"),
            }
        }
        let before = window.pane(terminal).frames;
        window.until("cómo acaba", |window| {
            window.pane(terminal).exit.is_some() && window.pane(terminal).text().contains("acabado")
        });
        let frames = window.pane(terminal).frames - before;
        assert!(frames <= 2, "{frames} fotogramas de 8 MiB sin leer");
    }

    #[test]
    fn un_shell_que_no_existe_se_dice() {
        let home = Home::new();
        home.write_shell(Path::new("no-existe-este-programa -NoLogo"), &[], "");
        let mut window = Window::open(home.config());
        let terminal = window.open_in(None);
        window.until("el error", |window| !window.errors.is_empty());
        let error = &window.errors[0];
        assert_eq!(error.request, Request::Open(terminal));
        assert!(error.gone);
        assert!(error.detail.contains("no-existe-este-programa -NoLogo"));
        assert!(error.detail.contains("`shell.args`"), "{error}");
        assert!(window.panes.is_empty());
    }

    #[test]
    fn un_ajuste_que_cambia_en_el_archivo_vale_para_el_siguiente() {
        let home = agent_home();
        let mut window = Window::open(home.config());
        let lines = |window: &Window| -> Vec<usize> {
            let settings = window.others.iter().map(|event| match event {
                Event::Settings(loaded) => {
                    assert_eq!(loaded.problems, []);
                    loaded.settings.terminal.scrollback_lines.get()
                }
                other => panic!("{other:?}"),
            });
            settings.collect()
        };
        // Una pantalla de 40 filas y 100 líneas: el historial que quede es el
        // que digan los ajustes.
        let script = || {
            let lines: String = (0..100).map(|line| format!("{line}\r\n")).collect();
            let done = Order::Write(b"acabado".to_vec());
            [
                Order::Raw,
                Order::Write(lines.into()),
                done,
                Order::Read(None),
            ]
        };
        let before = window.run(script());
        window.until_text(before, "acabado");
        assert_eq!(lines(&window), [10_000]);
        let program = fake_agent::path().unwrap();
        home.write_shell(&program, &["guion.txt"], "[terminal]\nscrollback_lines = 5");
        window.until("los ajustes nuevos", |window| lines(window).len() == 2);
        assert_eq!(lines(&window), [10_000, 5]);
        let after = window.run(script());
        window.until_text(after, "acabado");
        let history = |terminal| {
            let lines = window.pane(terminal).screen.as_ref().unwrap().lines;
            lines.last + 1 - lines.first - 40
        };
        assert_eq!((history(before), history(after)), (61, 5));
    }

    /// Con la grabación encendida, cada terminal deja en su carpeta un archivo que se
    /// reproduce igual. Al apagarla, los que se abren después no graban.
    #[test]
    fn se_graba_si_lo_dicen_los_ajustes() {
        let home = agent_home();
        let program = fake_agent::path().unwrap();
        let write = |more| home.write_shell(&program, &["guion.txt"], more);
        write("[recording]\nenabled = true");
        let config = home.config();
        let folder = config.recordings_dir.clone();
        let mut window = Window::open(config);
        let run = |window: &mut Window| {
            let script = [Order::Raw, Order::Write(b"acabado".to_vec()), Order::Hang];
            let terminal = window.run(script);
            window.until_text(terminal, "acabado");
            window.send(Command::Close { terminal });
            // Entonces ya está escrita entera.
            window.until("el cierre", |window| window.pane(terminal).ended);
        };
        run(&mut window);
        run(&mut window);
        write("");
        window.until("los ajustes nuevos", |window| window.others.len() == 2);
        run(&mut window);
        let files = fs::read_dir(folder).unwrap();
        let files: Vec<_> = files.map(|file| file.unwrap().path()).collect();
        assert_eq!(files.len(), 2, "{files:?}");
        for file in files {
            assert_eq!(file.extension().unwrap(), recording::EXTENSION);
            let file = fs::File::open(file).unwrap();
            let reached = recording::replay(file, |size, options, input| {
                Ok(Box::new(GhosttyBackend::new(size, options, input)?))
            });
            let reached = reached.unwrap();
            assert!(reached.summaries > 0 && reached.bytes > 0, "{reached}");
        }
    }

    #[test]
    fn el_programa_ve_un_terminal_y_la_carpeta_del_usuario() {
        let home = agent_home();
        // Con la carpeta del usuario, el guion tiene que estar en ella.
        let script = "env TERM\nenv COLORTERM\nenv WT_SESSION\ncwd\nread\n";
        fs::write(home.dir().join("guion.txt"), script).unwrap();
        let mut config = home.config();
        config.env.push(("WT_SESSION".into(), "de otro".into()));
        config.env.push(("TERM".into(), "dumb".into()));
        let mut window = Window::open(config);
        let terminal = window.open_in(None);
        let cwd = window.report(terminal, "la carpeta", |report| match report {
            Report::Cwd(bytes) => Some(String::from_utf8(bytes.clone()).unwrap()),
            _ => None,
        });
        assert_eq!(Path::new(&cwd), home.dir());
        let env = |name: &str, value: Option<&str>| Report::Env {
            name: name.to_owned(),
            value: value.map(|value| value.as_bytes().to_vec()),
        };
        let reports = window.pane(terminal).reports();
        assert_eq!(
            reports[..3],
            [
                env("TERM", Some("xterm-256color")),
                env("COLORTERM", Some("truecolor")),
                env("WT_SESSION", None),
            ]
        );
    }

    #[test]
    fn una_disposicion_se_guarda_y_se_lee() {
        let home = Home::new();
        let mut window = Window::open(home.config());
        let surface = Surface::TerminalFirst;
        // No es la de fábrica, para que se note.
        let layout = preset(Surface::AgentsFirst);
        window.send(Command::LoadLayout { surface });
        window.send(Command::SaveLayout {
            surface,
            layout: layout.clone(),
        });
        window.send(Command::LoadLayout { surface });
        window.until("las tres respuestas", |window| window.others.len() == 4);
        let loaded = |layout| Event::LayoutLoaded { surface, layout };
        assert_eq!(
            window.others[1..],
            [
                loaded(None),
                Event::LayoutSaved { surface },
                loaded(Some(layout.clone())),
            ]
        );
        // Lo que se guarda justo antes de cerrar también queda.
        let layout = preset(Surface::EditorFirst);
        window.send(Command::SaveLayout {
            surface,
            layout: layout.clone(),
        });
        window.core = None;
        window.until_stopped();
        let mut window = Window::open(home.config());
        window.send(Command::LoadLayout { surface });
        window.until("lo guardado", |window| window.others.len() == 2);
        assert_eq!(window.others[1], loaded(Some(layout)));
        assert_eq!(window.errors, []);
    }

    /// Soltar el núcleo no para a quien lo suelta, y lo cierra todo.
    #[test]
    fn al_soltarlo_no_queda_nada() {
        let home = agent_home();
        let mut window = Window::open(home.config());
        let script = [Order::Raw, Order::Pid, Order::Hang];
        let terminals = [(); 3].map(|()| window.run(script.clone()));
        let pids = terminals.map(|terminal| window.pid(terminal));
        let start = Instant::now();
        window.core = None;
        let took = start.elapsed();
        assert!(took < Duration::from_millis(500), "tarda {took:?}");
        window.until_stopped();
        for pid in pids {
            wait_gone(pid);
        }
        assert_eq!(window.errors, []);
    }

    /// Son terminales de usuario: lo que su dueño haya soltado sigue vivo.
    #[test]
    fn al_cerrar_no_se_mata_lo_que_se_solto() {
        let home = agent_home();
        let mut window = Window::open(home.config());
        let terminal = window.run([Order::Raw, Order::Child { detached: true }, Order::Hang]);
        let child = window.report(terminal, "el programa suelto", |report| match report {
            Report::Child(pid) => Some(*pid),
            _ => None,
        });
        window.core = None;
        window.until_stopped();
        let alive = is_alive(child);
        kill(child);
        assert!(alive, "se ha matado lo suelto");
        wait_gone(child);
    }

    /// Y a mitad de abrir, también.
    #[test]
    fn se_puede_soltar_a_mitad_de_abrir() {
        let home = Home::new();
        // Una copia solo de este test: no da tiempo a saber qué número tienen los
        // programas, pero sí se puede ver si alguien la usa.
        let agent = fake_agent::path().unwrap();
        let own = home.dir().join(agent.file_name().unwrap());
        fs::copy(agent, &own).unwrap();
        home.write_shell(&own, &["guion.txt"], "");
        let mut window = Window::open(home.config());
        for _ in 0..3 {
            window.run([Order::Raw, Order::Pid, Order::Hang]);
        }
        // Se abren de uno en uno: con el primero abierto, le toca al segundo.
        window.until("el primero", |window| !window.panes.is_empty());
        window.core = None;
        window.until_stopped();
        wait_for("que no quede ninguno", || !is_used(&own));
    }

    #[test]
    fn se_ven_los_shells_de_este_sistema() {
        let home = Home::new();
        let core = CoreHandle::start(home.config()).unwrap();
        let mut events = core.subscribe();
        core.send(Command::DetectShells);
        let deadline = Instant::now() + LIMIT;
        let shells = loop {
            match next_event(&mut events, deadline).unwrap().unwrap() {
                Event::Shells(shells) => break shells,
                Event::Settings(_) => {}
                other => panic!("{other:?}"),
            }
        };
        let names: Vec<_> = shells.iter().map(|shell| shell.name.as_str()).collect();
        for name in if cfg!(windows) {
            &["Windows PowerShell", "cmd"][..]
        } else {
            &["sh"]
        } {
            assert!(names.contains(name), "{names:?}");
        }
        for shell in &shells {
            assert!(shell.program.is_file(), "{shell:?}");
            assert_eq!(shell.version.is_some(), cfg!(windows), "{shell:?}");
        }
    }
}
