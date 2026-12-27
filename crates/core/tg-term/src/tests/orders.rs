//! Las órdenes: en qué orden llama el actor a cada cosa, y que no esperan a
//! nadie.

use std::pin::pin;
use std::sync::atomic::Ordering;
use std::time::Duration;

use tg_vt::{
    CellPixels, CellPos, ColorScheme, InputEvent, Key, KeyAction, KeyEvent, LineRange, Modifiers,
    MouseButton, MouseEvent, MouseEventKind, Scroll, TextSpan,
};

use super::fake::Fake;
use super::support::{Viewer, cell_px, key, open_spec, paste, poll, size, theme, wait, wait_all};
use crate::inbox::{CHUNK, OUTPUT_LIMIT};
use crate::{OpenSpec, TerminalHost};

#[test]
fn al_abrir_el_nucleo_tiene_los_colores_antes_de_que_haya_programa() {
    let fake = Fake::new();
    let (_id, program) = fake.open();
    assert_eq!(
        fake.control.take_log(&[]),
        [
            "núcleo de 80x24",
            "colores 0x10",
            "tema Dark",
            "núcleo a 80x24",
            "lanza de 80x24",
        ]
    );
    // Lo primero que pregunta un programa tiene respuesta, y nadie mira todavía.
    // También el tamaño de una celda.
    program.write("\x1b]11;?\x07\x1b[16t");
    program.wait_input(r"ESC]11;rgb:1010/1010/1010\x07ESC[6;16;8t");
}

#[test]
fn lo_que_escribe_el_programa_no_hace_fotogramas_si_nadie_mira() {
    let fake = Fake::new();
    let (id, program) = fake.open();
    program.write("hola\x1b[c");
    // La respuesta sale después de procesarlo.
    program.wait_input(r"ESC[?62;22c");
    assert_eq!(fake.control.count("fotograma"), 0);
    // Y el texto se puede pedir igual.
    let text = wait(fake.host.scrollback_text(id, LineRange::new(0, 1))).unwrap();
    assert_eq!(text, "hola");
    let span = TextSpan::new(CellPos::new(0, 2), CellPos::new(0, 1));
    assert_eq!(wait(fake.host.text(id, span)).unwrap(), "ol");
    // Un fallo se dice, en vez de dar un texto vacío, y el terminal sigue.
    fake.control.fail_text.store(true, Ordering::Relaxed);
    let error = wait(fake.host.text(id, span)).unwrap_err();
    assert!(error.detail().contains("«sacar el texto»"), "{error}");
    assert!(!error.is_closed());
    assert_eq!(wait(fake.host.text(id, span)).unwrap(), "ol");
    assert_eq!(fake.control.count("fotograma"), 0);
}

#[test]
fn al_redimensionar_va_primero_el_nucleo_y_despues_el_programa() {
    let fake = Fake::new();
    let (id, program, mut viewer) = fake.open_viewed();
    fake.take_calls();
    wait(fake.host.resize(id, size(100, 30), cell_px())).unwrap();
    assert_eq!(fake.take_calls(), ["núcleo a 100x30", "pty a 100x30"]);
    viewer.until("el tamaño nuevo", |viewer| {
        viewer.screen.size == size(100, 30)
    });
    // Con el modo 2048, el aviso va detrás.
    program.write("\x1b[?2048h\x1b[c");
    program.wait_input(r"ESC[48;30;100;480;800tESC[?62;22c");
    fake.take_calls();
    wait(fake.host.resize(id, size(90, 20), cell_px())).unwrap();
    assert_eq!(
        fake.take_calls(),
        [
            "núcleo a 90x20",
            "pty a 90x20",
            r"escribe ESC[48;20;90;320;720t",
        ]
    );
    // El mismo tamaño no hace nada.
    wait(fake.host.resize(id, size(90, 20), cell_px())).unwrap();
    assert!(fake.take_calls().is_empty());
    // Si solo cambia la celda, el pseudoterminal no se entera.
    let bigger = CellPixels::new(10, 20).unwrap();
    wait(fake.host.resize(id, size(90, 20), bigger)).unwrap();
    assert_eq!(
        fake.take_calls(),
        ["núcleo a 90x20", r"escribe ESC[48;20;90;400;900t"]
    );
}

/// En Windows, el error de un cambio puede ser el del anterior, y entonces el
/// nuevo no se ha hecho.
#[test]
fn un_cambio_de_tamano_que_falla_una_vez_se_repite() {
    let mut fake = Fake::new();
    fake.host.timing.resize = Duration::ZERO;
    let (id, program) = fake.open();
    program.write("\x1b[?2048h\x1b[c");
    program.wait_input(r"ESC[48;24;80;384;640tESC[?62;22c");
    fake.take_calls();
    program.failed_resizes.store(1, Ordering::Relaxed);
    wait(fake.host.resize(id, size(70, 20), cell_px())).unwrap();
    assert_eq!(
        fake.take_calls(),
        [
            "núcleo a 70x20",
            "pty a 70x20",
            "pty a 70x20",
            r"escribe ESC[48;20;70;320;560t",
        ]
    );
    // Si tampoco se puede a la segunda, se dice, y al programa no se le cuenta un
    // tamaño que no tiene.
    program.failed_resizes.store(2, Ordering::Relaxed);
    let error = wait(fake.host.resize(id, size(60, 10), cell_px())).unwrap_err();
    assert_eq!(error.operation(), "redimensionar term-1");
    assert_eq!(
        error.detail(),
        "el pseudoterminal falló en «obedecer»: lo pide el test"
    );
    assert!(!error.is_closed());
    assert_eq!(program.take_input(), r"ESC[48;20;70;320;560t");
    fake.take_calls();
    // Y pedir otra vez el mismo tamaño hace lo que faltaba.
    wait(fake.host.resize(id, size(60, 10), cell_px())).unwrap();
    assert_eq!(
        fake.take_calls(),
        ["pty a 60x10", r"escribe ESC[48;10;60;160;480t"]
    );
}

/// Que el primero no espera a nada lo mira también
/// `cerrar_no_deja_a_nadie_esperando`, con un intervalo que no acaba nunca.
#[test]
fn una_rafaga_de_tamanos_se_agrupa_y_el_ultimo_llega_siempre() {
    let mut fake = Fake::new();
    fake.host.timing.resize = Duration::from_millis(200);
    let (id, _program) = fake.open();
    fake.take_calls();
    let burst = (10..60).map(|rows| fake.host.resize(id, size(80, rows), cell_px()));
    for result in wait_all(burst.collect()) {
        result.unwrap();
    }
    // Dos llamadas por cada cambio, así que son dos o tres, y no cincuenta.
    let calls = fake.take_calls();
    assert!((2..20).contains(&calls.len()), "{calls:?}");
    assert_eq!(calls[calls.len() - 2..], ["núcleo a 80x59", "pty a 80x59"]);
}

#[test]
fn al_cambiar_el_tema_van_los_colores_el_modo_y_por_ultimo_el_aviso() {
    let fake = Fake::new();
    let (_first, program) = fake.open();
    let (_second, quiet) = fake.open();
    // Uno pide el aviso y el otro no.
    program.write("\x1b[?2031h\x1b[c");
    program.wait_input(r"ESC[?62;22c");
    fake.take_calls();
    wait(fake.host.set_theme(theme(ColorScheme::Light, 0xf0))).unwrap();
    let calls = fake.take_calls();
    assert_eq!(
        calls.iter().filter(|call| *call == "colores 0xf0").count(),
        2
    );
    assert_eq!(calls.iter().filter(|call| *call == "tema Light").count(), 2);
    assert_eq!(program.take_input(), r"ESC[?997;2n");
    assert_eq!(quiet.take_input(), "");
    // Los dos contestan ya con lo nuevo.
    for program in [&program, &quiet] {
        program.write("\x1b]11;?\x07\x1b[?996n");
        program.wait_input(r"ESC]11;rgb:f0f0/f0f0/f0f0\x07ESC[?997;2n");
    }
    // El mismo tema otra vez no es un cambio.
    wait(fake.host.set_theme(theme(ColorScheme::Light, 0xf0))).unwrap();
    assert_eq!(program.take_input(), "");
}

/// Con uno solo, para ver el orden entero.
#[test]
fn el_aviso_del_tema_es_lo_ultimo() {
    let fake = Fake::new();
    let (_id, program) = fake.open();
    program.write("\x1b[?2031h\x1b[c");
    program.wait_input(r"ESC[?62;22c");
    fake.take_calls();
    wait(fake.host.set_theme(theme(ColorScheme::Light, 0xf0))).unwrap();
    assert_eq!(
        fake.take_calls(),
        ["colores 0xf0", "tema Light", r"escribe ESC[?997;2n"]
    );
}

#[test]
fn la_entrada_sigue_los_modos_de_ese_momento() {
    let fake = Fake::new();
    let (id, program) = fake.open();
    wait(fake.host.input(id, key(Key::ArrowUp, Modifiers::NONE))).unwrap();
    assert_eq!(program.take_input(), r"ESC[A");
    program.write("\x1b[?1h\x1b[?2004h\x1b[c");
    program.wait_input(r"ESC[?62;22c");
    wait(fake.host.input(id, key(Key::ArrowUp, Modifiers::NONE))).unwrap();
    wait(fake.host.input(id, paste("hola"))).unwrap();
    assert_eq!(program.take_input(), r"ESCOAESC[200~holaESC[201~");
    // Lo que no pidió no se le manda, y no es un error.
    wait(fake.host.input(id, InputEvent::Focus(true))).unwrap();
    assert_eq!(program.take_input(), "");
}

/// Cuarenta líneas, «línea 0» a «línea 39», y el cursor en la de debajo: la de
/// arriba de la pantalla es la 17.
fn forty_lines() -> String {
    (0..40).map(|line| format!("línea {line}\r\n")).collect()
}

#[test]
fn se_mueve_la_pantalla_por_el_historial_y_todos_los_que_miran_lo_ven() {
    let fake = Fake::new();
    let (id, program, mut viewer) = fake.open_viewed();
    let mut other = Viewer::attach(&fake.host, id);
    program.write(forty_lines());
    viewer.until_text("línea 39");
    fake.take_calls();
    wait(fake.host.scroll(id, Scroll::By(-10))).unwrap();
    for viewer in [&mut viewer, &mut other] {
        viewer.until("diez líneas más arriba", |viewer| {
            viewer.screen.lines_below() == 10
        });
        assert_eq!(viewer.rows()[0], "línea 7");
        assert!(!viewer.screen.cursor.visible);
    }
    // Lo que escribe el programa no la mueve, y se sabe que hay más debajo.
    program.write("otra\r\n");
    viewer.until("una línea más", |viewer| {
        viewer.screen.lines_below() == 11
    });
    assert_eq!(viewer.rows()[0], "línea 7");
    wait(fake.host.scroll(id, Scroll::To(3))).unwrap();
    viewer.until("la línea 3", |viewer| viewer.screen.top_line == 3);
    // Quien llega ve lo mismo que los demás.
    assert_eq!(Viewer::attach(&fake.host, id).screen, viewer.screen);
    wait(fake.host.scroll(id, Scroll::Bottom)).unwrap();
    viewer.until_text("otra");
    assert_eq!(viewer.screen.lines_below(), 0);
    assert_eq!(
        fake.take_calls(),
        ["mueve By(-10)", "mueve To(3)", "mueve Bottom"]
    );
    // Moverse a donde ya se está no cuenta nada a nadie.
    assert!(viewer.is_idle());
    wait(fake.host.scroll(id, Scroll::By(5))).unwrap();
    assert!(viewer.is_idle());
}

#[test]
fn escribir_vuelve_a_la_pantalla() {
    let fake = Fake::new();
    let (id, program, mut viewer) = fake.open_viewed();
    program.write(forty_lines());
    viewer.until_text("línea 39");
    // Sin haberse movido no se le pide nada al núcleo.
    wait(fake.host.input(id, key(Key::Char('a'), Modifiers::NONE))).unwrap();
    fake.take_calls();
    let InputEvent::Key(pressed) = key(Key::Char('c'), Modifiers::NONE) else {
        unreachable!()
    };
    let repeated = InputEvent::Key(KeyEvent {
        action: KeyAction::Repeat,
        ..pressed
    });
    for (event, written) in [
        (key(Key::Char('b'), Modifiers::NONE), "b"),
        (repeated, "c"),
        (key(Key::Enter, Modifiers::NONE), r"\r"),
        (key(Key::ArrowUp, Modifiers::NONE), "ESC[A"),
        (paste("pegado"), "pegado"),
    ] {
        wait(fake.host.scroll(id, Scroll::By(-4))).unwrap();
        viewer.until("cuatro líneas más arriba", |viewer| {
            viewer.screen.lines_below() == 4
        });
        for _ in 0..2 {
            wait(fake.host.input(id, event.clone())).unwrap();
        }
        viewer.until("la pantalla", |viewer| viewer.screen.lines_below() == 0);
        // Detrás de mandarlo, y una sola vez.
        assert_eq!(
            fake.take_calls(),
            [
                "mueve By(-4)",
                "entrada",
                &format!("escribe {written}"),
                "mueve Bottom",
                "entrada",
                &format!("escribe {written}"),
            ]
        );
    }
}

/// Un error ahí querría decir que la tecla no llegó, y quien la mandó podría
/// repetirla.
#[test]
fn si_no_se_puede_volver_abajo_la_tecla_se_ha_mandado_igual() {
    let fake = Fake::new();
    let (id, program) = fake.open();
    program.write(forty_lines() + "\x1b[c");
    program.wait_input(r"ESC[?62;22c");
    wait(fake.host.scroll(id, Scroll::By(-4))).unwrap();
    fake.control.fail_scroll.store(true, Ordering::Relaxed);
    wait(fake.host.input(id, paste("a"))).unwrap();
    assert_eq!(program.take_input(), "a");
    // Se vuelve a intentar con la siguiente.
    wait(fake.host.input(id, paste("b"))).unwrap();
    assert_eq!(fake.control.count("mueve Bottom"), 2);
    assert_eq!(Viewer::attach(&fake.host, id).screen.lines_below(), 0);
}

/// Vuelve quien escribe, no quien pulsa: soltar una tecla, el ratón, el foco o una
/// tecla que el programa no recibe la dejan donde está.
#[test]
fn lo_que_no_es_escribir_no_mueve_la_pantalla() {
    let fake = Fake::new();
    let (id, program, mut viewer) = fake.open_viewed();
    // Con esto, el programa recibe también el ratón, el foco y las teclas que se
    // sueltan.
    program.write(format!("\x1b[?1000h\x1b[?1004h\x1b[=3u{}", forty_lines()));
    viewer.until_text("línea 39");
    wait(fake.host.scroll(id, Scroll::By(-4))).unwrap();
    viewer.until("cuatro líneas más arriba", |viewer| {
        viewer.screen.lines_below() == 4
    });
    let InputEvent::Key(pressed) = key(Key::Char('a'), Modifiers::NONE) else {
        unreachable!()
    };
    let released = InputEvent::Key(KeyEvent {
        action: KeyAction::Release,
        ..pressed
    });
    let click = InputEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Press(MouseButton::Left),
        mods: Modifiers::NONE,
        col: 0,
        row: 0,
    });
    for event in [released, click, InputEvent::Focus(true)] {
        wait(fake.host.input(id, event.clone())).unwrap();
        assert_ne!(program.take_input(), "", "{event:?}");
    }
    // Y esta no manda nada.
    let nothing = key(Key::Unidentified, Modifiers::NONE);
    wait(fake.host.input(id, nothing)).unwrap();
    assert_eq!(program.take_input(), "");
    // Ni lo que no se ha podido mandar.
    program.full.store(true, Ordering::Relaxed);
    wait(fake.host.input(id, paste("no cabe"))).unwrap_err();
    assert!(viewer.is_idle());
    assert_eq!(fake.control.count("mueve"), 1);
    assert_eq!(Viewer::attach(&fake.host, id).screen.lines_below(), 4);
}

/// Con la cola de los bytes llena y el actor a medias con un trozo, lo que se
/// pide se hace antes que el trozo siguiente.
#[test]
fn las_ordenes_van_por_delante_de_los_datos() {
    let mut fake = Fake::new();
    fake.host.timing.resize = Duration::ZERO;
    let (id, program) = fake.open();
    let _gate = fake.control.shut_gate();
    for _ in 0..OUTPUT_LIMIT / CHUNK + 8 {
        program.write([b'x'; CHUNK]);
    }
    fake.control.wait_at_gate();
    fake.control.take_log(&[]);

    let mut input = pin!(fake.host.input(id, key(Key::Char('c'), Modifiers::CTRL)));
    let mut resize = pin!(fake.host.resize(id, size(70, 20), cell_px()));
    let mut close = pin!(fake.host.close(id));
    assert!(poll(input.as_mut()).is_pending());
    assert!(poll(resize.as_mut()).is_pending());
    fake.control.let_one_pass();
    wait(input).unwrap();
    wait(resize).unwrap();
    fake.control.wait_at_gate();
    assert_eq!(
        fake.control.take_log(&[]),
        [
            "bytes",
            "entrada",
            r"escribe \x03",
            "núcleo a 70x20",
            "pty a 70x20",
            "fotograma SinceLast",
        ]
    );
    // Y cerrar también.
    assert!(poll(close.as_mut()).is_pending());
    fake.control.let_one_pass();
    wait(close).unwrap();
    assert_eq!(fake.control.take_log(&[])[..2], ["bytes", "cierra"]);
}

#[test]
fn si_el_programa_no_lee_se_sabe_y_el_terminal_sigue() {
    let fake = Fake::new();
    let (id, program, mut viewer) = fake.open_viewed();
    program.full.store(true, Ordering::Relaxed);
    let error = wait(fake.host.input(id, paste("hola"))).unwrap_err();
    assert_eq!(
        error.to_string(),
        "el terminal falló en «escribir en term-1»: la cola está llena"
    );
    assert!(!error.is_closed());
    // Lo que no se le pudo contestar también se cuenta.
    program.write("\x1b[c");
    program.write("sigue\x1b[c");
    viewer.until_text("sigue");
    viewer.until("las dos respuestas perdidas", |viewer| {
        viewer.lost_replies >= 1
    });
    // Y cuando vuelve a leer, todo sigue igual.
    program.full.store(false, Ordering::Relaxed);
    wait(fake.host.input(id, paste("ya"))).unwrap();
    assert_eq!(program.take_input(), "ya");
    assert_eq!(fake.control.count("suelta el escritor"), 0);
}

#[test]
fn un_numero_que_no_es_de_ninguno_es_un_error() {
    let fake = Fake::new();
    for id in [0, 7].map(tg_types::TerminalId::new) {
        let error = wait(fake.host.input(id, paste("a"))).unwrap_err();
        assert_eq!(error.operation(), format!("escribir en {id}"));
        assert_eq!(error.detail(), "no existe ningún terminal con ese número");
        let error = wait(fake.host.scroll(id, Scroll::Bottom)).unwrap_err();
        assert_eq!(error.operation(), format!("mover la pantalla de {id}"));
        assert!(wait(fake.host.close(id)).is_err());
        assert!(wait(fake.host.attach(id)).is_err());
    }
}

/// En el hito 4, lo que hace falta para abrir un terminal va a otro proceso.
#[test]
fn lo_que_hace_falta_para_abrir_se_puede_mandar() {
    let mut spec = Fake::spec();
    spec.spawn.env = vec![("CLAVE".into(), "secreto ñ".into())];
    let line = open_spec(tg_pty::CommandSpec::Line {
        program: "cmd.exe".into(),
        line: "cmd.exe /d".into(),
    });
    for spec in [spec, line] {
        let json = serde_json::to_string(&spec).unwrap();
        assert_eq!(serde_json::from_str::<OpenSpec>(&json).unwrap(), spec);
        assert!(!format!("{spec:?}").contains("secreto"));
    }
}

/// También una ruta que no es texto.
#[test]
fn una_ruta_que_no_es_texto_tambien_se_puede_mandar() {
    #[cfg(windows)]
    let odd: std::ffi::OsString =
        std::os::windows::ffi::OsStringExt::from_wide(&[0x43, 0x3a, 0x5c, 0xd800]);
    #[cfg(unix)]
    let odd: std::ffi::OsString = std::os::unix::ffi::OsStringExt::from_vec(vec![b'/', 0xff]);
    let mut spec = Fake::spec();
    spec.spawn.cwd = odd.clone().into();
    spec.record_to = Some(odd.into());
    let json = serde_json::to_string(&spec).unwrap();
    assert_eq!(serde_json::from_str::<OpenSpec>(&json).unwrap(), spec);
}
