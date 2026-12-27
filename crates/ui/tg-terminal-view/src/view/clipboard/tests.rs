use gpui::{
    Action, AppContext as _, ExternalPaths, Modifiers as Held, MouseButton, TestAppContext, Unbind,
};
use tg_vt::{CellPos, Frame, Key, Modes};

use super::*;
use crate::testing::{Bench, cells, near, screen, set_os};

const NONE: Held = Held {
    control: false,
    alt: false,
    shift: false,
    platform: false,
    function: false,
};

fn prompt() -> Frame {
    screen(20, 4, &[cells("uno dos"), cells("tres")])
}

/// La vista en la raíz de la app, en ese sistema.
fn open(cx: &mut TestAppContext, os: OperatingSystem) -> Bench {
    set_os(cx, os);
    let mut bench = Bench::new(cx, prompt());
    bench.in_root();
    if os == OperatingSystem::Windows {
        bench.use_spanish_keyboard();
    }
    bench
}

fn finish(bench: &mut Bench) {
    let ended = tg_core::TermUpdate {
        ended: true,
        ..tg_core::TermUpdate::default()
    };
    bench.update(|view, cx| view.apply(ended, cx)).unwrap();
}

/// Selecciona de una columna a otra de la primera fila.
fn select(bench: &mut Bench, from: f32, to: f32) -> TextSpan {
    bench.drag(near(from, 0.5), near(to, 0.5), NONE);
    bench.update(|view, _| view.selected()).unwrap()
}

fn has_selection(bench: &mut Bench) -> bool {
    bench.update(|view, _| view.has_selection())
}

/// Lo que se ha mandado: el trozo que se pide leer, lo que se pega o la tecla.
#[derive(Debug, PartialEq)]
enum Sent {
    Read(TextSpan),
    Paste(String),
    Key(Key),
}

fn sent(bench: &mut Bench) -> Vec<Sent> {
    let sent = bench.sent().into_iter().map(|command| match command {
        Command::ReadText { span, .. } => Sent::Read(span),
        Command::Input { event, .. } => match event {
            InputEvent::Paste(text) => Sent::Paste(text),
            InputEvent::Key(event) => Sent::Key(event.key),
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    });
    sent.collect()
}

fn copied(bench: &Bench) -> Option<String> {
    bench.cx.read_from_clipboard()?.text()
}

fn put(bench: &Bench, text: &str) {
    let item = ClipboardItem::new_string(text.to_owned());
    bench.cx.write_to_clipboard(item);
}

/// Pulsa una combinación que no escribe nada.
fn stroke(bench: &mut Bench, keys: &str) -> bool {
    bench.press(keys, "", &[])
}

fn span(from: u16, to: u16) -> TextSpan {
    TextSpan::new(CellPos::new(0, from), CellPos::new(0, to))
}

#[gpui::test]
fn ctrl_c_copia_o_interrumpe(cx: &mut TestAppContext) {
    for os in [OperatingSystem::Windows, OperatingSystem::Linux] {
        let mut bench = open(cx, os);
        put(&bench, "lo de antes");
        // Sin nada seleccionado, al programa.
        assert!(stroke(&mut bench, "ctrl-c"));
        bench.release("ctrl-c");
        let pressed = [(); 2].map(|()| Sent::Key(Key::Char('c')));
        assert_eq!(sent(&mut bench), pressed);

        // Con algo, se pide y se quita, y no le llega nada: ni al soltar la tecla.
        let first = select(&mut bench, 0., 3.);
        assert_eq!(first, span(0, 2));
        assert!(stroke(&mut bench, "ctrl-c"));
        bench.release("ctrl-c");
        assert_eq!(sent(&mut bench), [Sent::Read(first)]);
        assert!(!has_selection(&mut bench));
        // El siguiente ya interrumpe, haya llegado el texto o no.
        assert!(stroke(&mut bench, "ctrl-c"));
        assert_eq!(sent(&mut bench), [Sent::Key(Key::Char('c'))]);

        assert_eq!(copied(&bench).as_deref(), Some("lo de antes"));
        bench.update(|view, cx| view.text_read(first, "uno".into(), cx));
        assert_eq!(copied(&bench).as_deref(), Some("uno"));
    }
}

/// La tecla de copiar que se queda pulsada no copia y después interrumpe.
#[gpui::test]
fn la_tecla_que_copia_no_se_repite(cx: &mut TestAppContext) {
    use OperatingSystem::{Linux, Windows};
    let hold = |bench: &mut Bench, keys: &str, typed: &str, is_held: bool| {
        let mut event = crate::keys::tests::down(keys, typed);
        event.is_held = is_held;
        bench.press_event(event, &["c"][..typed.len()])
    };
    // Con X11 no se sabe que una tecla se repite.
    for (os, is_held) in [(Windows, true), (Linux, true), (Linux, false)] {
        for keys in ["ctrl-c", "ctrl-shift-c"] {
            let mut bench = open(cx, os);
            let span = select(&mut bench, 0., 3.);
            assert!(hold(&mut bench, keys, "", false));
            // También si se suelta antes Mayús, o las dos.
            for (keys, typed) in [(keys, ""), ("ctrl-c", ""), ("c", "c")] {
                assert!(hold(&mut bench, keys, typed, is_held), "{keys} en {os:?}");
            }
            assert_eq!(sent(&mut bench), [Sent::Read(span)], "{keys} en {os:?}");
            // Al soltarla y volver a pulsarla, sí.
            bench.release("c");
            assert!(hold(&mut bench, "ctrl-c", "", false));
            assert_eq!(sent(&mut bench), [Sent::Key(Key::Char('c'))]);
        }

        // Lo que se pulsa después no es una repetición, y desde entonces ella tampoco.
        let mut bench = open(cx, os);
        select(&mut bench, 0., 3.);
        hold(&mut bench, "ctrl-c", "", false);
        hold(&mut bench, "up", "", false);
        hold(&mut bench, "ctrl-c", "", false);
        let pressed = [Key::ArrowUp, Key::Char('c')].map(Sent::Key);
        assert_eq!(sent(&mut bench)[1..], pressed);

        // Si se suelta donde no se ve, tampoco se queda sin interrumpir.
        let mut bench = open(cx, os);
        select(&mut bench, 0., 3.);
        hold(&mut bench, "ctrl-c", "", false);
        bench.cx.deactivate_window();
        bench.focus();
        hold(&mut bench, "ctrl-c", "", false);
        assert_eq!(sent(&mut bench)[1..], [Sent::Key(Key::Char('c'))]);
    }

    // macOS no dice que se suelta una tecla con Cmd: la siguiente se nota en que no se
    // repite.
    let mut bench = open(cx, OperatingSystem::Mac);
    select(&mut bench, 0., 3.);
    hold(&mut bench, "cmd-c", "", false);
    hold(&mut bench, "c", "c", false);
    assert_eq!(sent(&mut bench)[1..], [Sent::Key(Key::Char('c'))]);

    // Copiar sin el teclado, como desde un menú, no se queda con ninguna tecla.
    let mut bench = open(cx, Windows);
    select(&mut bench, 0., 3.);
    bench.cx.dispatch_action(Copy);
    hold(&mut bench, "ctrl-c", "", false);
    assert_eq!(sent(&mut bench)[1..], [Sent::Key(Key::Char('c'))]);

    // Copiar de un terminal no es cosa de los demás. En X11 perderían la primera C que se
    // escribiera en ellos.
    let mut bench = open(cx, Linux);
    let other = bench.cx.update(|window, cx| {
        let settings = crate::testing::settings();
        let terminal = tg_types::TerminalId::new(8);
        let send = Box::new(|_| ());
        cx.new(|cx| TerminalView::with_sender(terminal, prompt(), send, &settings, window, cx))
    });
    select(&mut bench, 0., 3.);
    hold(&mut bench, "ctrl-c", "", false);
    let key = |bench: &mut Bench, view: &gpui::Entity<TerminalView>| {
        bench.cx.update(|_, cx| view.read(cx).copy_key.clone())
    };
    let own = bench.view.clone();
    assert_eq!(key(&mut bench, &own).as_deref(), Some("c"));
    assert_eq!(key(&mut bench, &other), None);
}

#[gpui::test]
fn ctrl_mayus_c_no_le_llega_nunca_al_programa(cx: &mut TestAppContext) {
    for os in [OperatingSystem::Windows, OperatingSystem::Linux] {
        let mut bench = open(cx, os);
        assert!(stroke(&mut bench, "ctrl-shift-c"));
        assert_eq!(sent(&mut bench), []);
        let span = select(&mut bench, 4., 7.);
        assert!(stroke(&mut bench, "ctrl-shift-c"));
        assert_eq!(sent(&mut bench), [Sent::Read(span)]);
        assert!(!has_selection(&mut bench));
    }
}

#[gpui::test]
fn en_macos_se_copia_y_se_pega_con_cmd(cx: &mut TestAppContext) {
    let mut bench = open(cx, OperatingSystem::Mac);
    put(&bench, "hola");
    let span = select(&mut bench, 0., 3.);
    // Ctrl+C es siempre del programa. Y quita la selección, como cualquier tecla.
    stroke(&mut bench, "ctrl-c");
    assert_eq!(sent(&mut bench), [Sent::Key(Key::Char('c'))]);
    assert!(!has_selection(&mut bench));
    select(&mut bench, 0., 3.);
    stroke(&mut bench, "cmd-c");
    stroke(&mut bench, "cmd-v");
    let expected = [Sent::Read(span), Sent::Paste("hola".into())];
    assert_eq!(sent(&mut bench), expected);
    stroke(&mut bench, "ctrl-v");
    assert_eq!(sent(&mut bench), [Sent::Key(Key::Char('v'))]);
}

#[gpui::test]
fn solo_llega_al_portapapeles_lo_que_se_ha_pedido(cx: &mut TestAppContext) {
    let mut bench = open(cx, OperatingSystem::Windows);
    let read = |bench: &mut Bench, span, text: &str| {
        bench.update(|view, cx| view.text_read(span, text.into(), cx));
        copied(bench)
    };
    let before = Some("lo de antes".to_owned());
    put(&bench, "lo de antes");
    // Lo que ha pedido otro.
    assert_eq!(read(&mut bench, span(0, 2), "ajeno"), before);

    // De dos seguidos vale el último, y el primero no lo pisa.
    let first = select(&mut bench, 0., 3.);
    stroke(&mut bench, "ctrl-c");
    let second = select(&mut bench, 4., 7.);
    stroke(&mut bench, "ctrl-c");
    assert_eq!(read(&mut bench, first, "uno"), before);
    assert_eq!(read(&mut bench, second, "dos").as_deref(), Some("dos"));
    // Una vez cada uno.
    assert_eq!(read(&mut bench, second, "otra vez").as_deref(), Some("dos"));

    // Si no se ha podido, o si ya no queda nada de eso, se queda lo que hubiera.
    put(&bench, "lo de antes");
    let span = select(&mut bench, 0., 3.);
    stroke(&mut bench, "ctrl-c");
    bench.update(|view, _| view.read_failed());
    assert_eq!(read(&mut bench, span, "tarde"), before);
    select(&mut bench, 0., 3.);
    stroke(&mut bench, "ctrl-c");
    assert_eq!(read(&mut bench, span, ""), before);
    assert_eq!(read(&mut bench, span, "tarde"), before);
}

/// Las respuestas de un terminal llegan en orden, así que un error es de la más antigua.
#[gpui::test]
fn un_error_solo_anula_la_copia_que_le_toca(cx: &mut TestAppContext) {
    let mut bench = open(cx, OperatingSystem::Windows);
    let read = |bench: &mut Bench, span, text: &str| {
        bench.update(|view, cx| view.text_read(span, text.into(), cx));
        copied(bench)
    };
    let copy = |bench: &mut Bench, from, to| {
        let span = select(bench, from, to);
        stroke(bench, "ctrl-c");
        bench.release("ctrl-c");
        span
    };
    let before = Some("lo de antes".to_owned());
    // Falla la primera.
    put(&bench, "lo de antes");
    copy(&mut bench, 0., 3.);
    let second = copy(&mut bench, 4., 7.);
    bench.update(|view, _| view.read_failed());
    assert_eq!(read(&mut bench, second, "dos").as_deref(), Some("dos"));

    // Falla la segunda: la primera no es la que se quería.
    put(&bench, "lo de antes");
    let first = copy(&mut bench, 0., 3.);
    let second = copy(&mut bench, 4., 7.);
    assert_eq!(read(&mut bench, first, "uno"), before);
    bench.update(|view, _| view.read_failed());
    assert_eq!(read(&mut bench, second, "tarde"), before);

    // Dos veces lo mismo: vale la segunda.
    let first = copy(&mut bench, 0., 3.);
    let second = copy(&mut bench, 0., 3.);
    assert_eq!(read(&mut bench, first, "uno"), before);
    assert_eq!(read(&mut bench, second, "otro").as_deref(), Some("otro"));

    // Una respuesta que no llega no estropea las siguientes.
    copy(&mut bench, 0., 3.);
    let second = copy(&mut bench, 4., 7.);
    assert_eq!(read(&mut bench, second, "dos").as_deref(), Some("dos"));
    // Ni un error de más, que es de otra vista.
    bench.update(|view, _| view.read_failed());
    let third = copy(&mut bench, 0., 3.);
    assert_eq!(read(&mut bench, third, "tres").as_deref(), Some("tres"));
}

#[gpui::test]
fn se_pega_entero_y_de_una_vez(cx: &mut TestAppContext) {
    use OperatingSystem::{Linux, Windows};
    for (os, keys, pastes) in [
        (Windows, "ctrl-shift-v", true),
        (Windows, "shift-insert", true),
        (Windows, "ctrl-v", true),
        (Linux, "ctrl-shift-v", true),
        (Linux, "shift-insert", true),
        // En Linux es del programa.
        (Linux, "ctrl-v", false),
    ] {
        let mut bench = open(cx, os);
        let text = "echo uno\n\techo dos\n\u{1b}[31m日本\n";
        // Los saltos de línea de Windows, como los da GPUI allí.
        put(&bench, &text.replacen('\n', "\r\n", 1));
        select(&mut bench, 0., 3.);
        assert!(stroke(&mut bench, keys));
        let expected = if pastes {
            Sent::Paste(text.to_owned())
        } else {
            Sent::Key(Key::Char('v'))
        };
        assert_eq!(sent(&mut bench), [expected], "{os:?} {keys}");
        assert!(!has_selection(&mut bench));
    }
}

#[gpui::test]
fn sin_texto_no_se_pega_nada(cx: &mut TestAppContext) {
    let mut bench = open(cx, OperatingSystem::Windows);
    let files = ExternalPaths(["C:/a", "C:/b"].map(Into::into).into_iter().collect());
    let files = ClipboardItem {
        entries: vec![ClipboardEntry::ExternalPaths(files)],
    };
    for item in [ClipboardItem::new_string(String::new()), files] {
        bench.cx.write_to_clipboard(item);
        select(&mut bench, 0., 3.);
        // La tecla tampoco pasa: sería otra cosa según lo que hubiera copiado.
        assert!(stroke(&mut bench, "ctrl-v"));
        assert_eq!(sent(&mut bench), []);
        assert!(has_selection(&mut bench));
    }
}

#[gpui::test]
fn con_el_programa_acabado_se_copia_y_no_se_pega(cx: &mut TestAppContext) {
    let mut bench = open(cx, OperatingSystem::Windows);
    put(&bench, "hola");
    finish(&mut bench);
    for keys in ["ctrl-v", "ctrl-shift-v", "shift-insert"] {
        stroke(&mut bench, keys);
    }
    assert_eq!(sent(&mut bench), []);
    for keys in ["ctrl-c", "ctrl-shift-c"] {
        let span = select(&mut bench, 0., 3.);
        stroke(&mut bench, keys);
        assert_eq!(sent(&mut bench), [Sent::Read(span)]);
        bench.update(|view, cx| view.text_read(span, keys.into(), cx));
        assert_eq!(copied(&bench).as_deref(), Some(keys));
    }
    // Sin nada seleccionado, nada de nada.
    stroke(&mut bench, "ctrl-c");
    assert_eq!(sent(&mut bench), []);
    assert_eq!(copied(&bench).as_deref(), Some("ctrl-shift-c"));
}

/// Cerrar la vista antes de que llegue el texto no deja nada a medias: no hay a quién
/// dárselo.
#[gpui::test]
fn cerrarla_antes_no_toca_el_portapapeles(cx: &mut TestAppContext) {
    let mut bench = open(cx, OperatingSystem::Windows);
    put(&bench, "lo de antes");
    select(&mut bench, 0., 3.);
    stroke(&mut bench, "ctrl-c");
    let view = bench.view.downgrade();
    let mut cx = bench.cx;
    drop(bench.view);
    cx.update(|window, cx| {
        window.replace_root(cx, |_, _| gpui::Empty);
    });
    cx.run_until_parked();
    assert!(view.upgrade().is_none());
    let text = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(text.as_deref(), Some("lo de antes"));
}

gpui::actions!(prueba_copiar, [Mine]);

/// Los atajos de la app ganan, los ponga donde los ponga, y puede quitar los de aquí.
#[gpui::test]
fn los_atajos_son_de_quien_monta_la_app(cx: &mut TestAppContext) {
    for context in [None, Some("Root"), Some("Workspace"), Some("Terminal")] {
        for keys in ["ctrl-c", "ctrl-shift-c", "ctrl-v", "shift-insert"] {
            let mut bench = open(cx, OperatingSystem::Windows);
            put(&bench, "hola");
            let count = std::rc::Rc::new(std::cell::Cell::new(0));
            bench.cx.update(|_, cx| {
                cx.bind_keys([KeyBinding::new(keys, Mine, context)]);
                let count = count.clone();
                cx.on_action(move |_: &Mine, _| count.set(count.get() + 1));
            });
            select(&mut bench, 0., 3.);
            stroke(&mut bench, keys);
            assert_eq!(count.get(), 1, "{keys} en {context:?}");
            assert_eq!(sent(&mut bench), [], "{keys} en {context:?}");
        }
    }

    let mut bench = open(cx, OperatingSystem::Windows);
    put(&bench, "hola");
    bench.cx.update(|_, cx| {
        let without = |keys, action: &dyn Action| {
            KeyBinding::new(keys, Unbind(action.name().into()), Some("Terminal"))
        };
        cx.bind_keys([
            without("ctrl-v", &Paste),
            without("ctrl-c", &CopyIfSelected),
            KeyBinding::new("ctrl-shift-x", Copy, Some("Workspace")),
        ]);
    });
    // Sin ellos, las dos son del programa.
    stroke(&mut bench, "ctrl-v");
    select(&mut bench, 0., 3.);
    stroke(&mut bench, "ctrl-c");
    let expected = [Sent::Key(Key::Char('v')), Sent::Key(Key::Char('c'))];
    assert_eq!(sent(&mut bench), expected);
    let span = select(&mut bench, 0., 3.);
    stroke(&mut bench, "ctrl-shift-x");
    assert_eq!(sent(&mut bench), [Sent::Read(span)]);
}

/// Copiar a mitad de un arrastre lo acaba: lo que queda hasta soltar no selecciona nada.
#[gpui::test]
fn copiar_mientras_se_arrastra(cx: &mut TestAppContext) {
    let mut bench = open(cx, OperatingSystem::Windows);
    bench.mouse_down(near(0., 0.5), MouseButton::Left, NONE, 1);
    bench.mouse_move(near(3., 0.5), Some(MouseButton::Left), NONE);
    stroke(&mut bench, "ctrl-c");
    assert_eq!(sent(&mut bench), [Sent::Read(span(0, 2))]);
    bench.mouse_move(near(7., 1.5), Some(MouseButton::Left), NONE);
    bench.mouse_up(near(7., 1.5), MouseButton::Left, NONE);
    assert!(!has_selection(&mut bench));
}

/// Con el ratón en el programa, copiar no le pasa nada de más.
#[gpui::test]
fn se_copia_lo_seleccionado_con_mayus(cx: &mut TestAppContext) {
    let mut bench = open(cx, OperatingSystem::Windows);
    let mut frame = prompt();
    frame.modes = Modes {
        mouse_tracking: tg_vt::MouseTracking::Any,
        ..Modes::default()
    };
    bench.show(frame);
    let shift = Held {
        shift: true,
        ..NONE
    };
    bench.drag(near(0., 0.5), near(3., 0.5), shift);
    stroke(&mut bench, "ctrl-c");
    assert_eq!(sent(&mut bench), [Sent::Read(span(0, 2))]);
}
