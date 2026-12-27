//! Los 69 casos del corpus sintético del prototipo S3, con sus 141
//! comprobaciones.
//!
//! Vienen de `spikes/s3-vt/src/corpus.rs` (`cases`), en el mismo orden, con
//! los mismos nombres, grupos, tamaños, pasos y comprobaciones. Lo que
//! cambia es lo que dependía de los tipos del prototipo o de su envoltorio
//! de libghostty, y se dice junto a cada caso:
//!
//! - Las teclas eran una tecla y unos modificadores; ahora son eventos
//!   completos, construidos como los construía aquel envoltorio
//!   ([`s3_key_event`](super::s3_key_event)).
//! - Las marcas de OSC 133 llevaban la fila de la pantalla; ahora llevan la
//!   línea absoluta, que en estos casos, sin desplazamiento, es la misma.
//! - El aviso de OSC 7501 era un `AgentStatus` con cuatro textos; ahora es
//!   un `ProgramStatus`, y se comprueban los mismos cuatro datos.
//! - La anchura de una celda era un número (2 ancha, 0 relleno); ahora es
//!   `CellWidth`. El subrayado era un bit de los atributos; ahora es
//!   `Underline`. Los enlaces eran del fotograma; ahora son de cada fila.
//! - El título era opcional; ahora es un texto, vacío si no hay.
//! - El historial se contaba en filas del fotograma; ahora son las líneas
//!   de `Frame::history_lines`.
//! - La respuesta a `CSI 16 t` (`tamano-de-celda`) salía de una celda de 8
//!   por 16 fijada en el envoltorio; ahora sale del `resize` que da el
//!   arnés, con [`CELL_PX`](crate::CELL_PX).
//! - El texto guardado se normalizaba siempre; ahora el arnés guarda el que
//!   da el backend y las comprobaciones lo normalizan igual que S3.

use tg_vt::{
    CellAttrs, CellWidth, Color, Key, Modifiers, ProgramState, PromptMark, StatusKind, TermEvent,
    Underline,
};

use super::{
    Builder, SMALL, cell, check, cursor, event, event_where, feed, focus, history_lines,
    is_notification, key, link, mode, no_event_where, no_link, paste, reply, reply_where, row_text,
    title,
};
use crate::case::Step;

pub(super) fn add(b: &mut Builder) {
    synchronized_output(b);
    kitty_keyboard(b);
    bracketed_paste(b);
    focus_events(b);
    alternate_screen(b);
    notifications(b);
    startup_queries(b);
    resize_with_content(b);
    non_ascii(b);
    styles_and_editing(b);
}

fn synchronized_output(b: &mut Builder) {
    b.group("salida sincronizada (2026)");
    b.case(
        "sync-cerrado",
        SMALL,
        vec![feed("\x1b[?2026hHOLA\x1b[?2026l")],
        vec![
            row_text(0, "HOLA"),
            mode("sin bloque abierto", |m| !m.sync_output),
        ],
    );
    b.case(
        "sync-abierto",
        SMALL,
        vec![feed("antes\r\n\x1b[?2026hDENTRO")],
        vec![
            row_text(0, "antes"),
            mode("bloque abierto", |m| m.sync_output),
        ],
    );
    b.case(
        "sync-partido",
        SMALL,
        vec![feed("\x1b[?20"), feed("26hAB\x1b[?2"), feed("026lC")],
        vec![
            row_text(0, "ABC"),
            mode("sin bloque abierto", |m| !m.sync_output),
        ],
    );
    b.case(
        "sync-consulta",
        SMALL,
        vec![feed("\x1b[?2026$p")],
        vec![reply(b"\x1b[?2026;2$y")],
    );
}

fn kitty_keyboard(b: &mut Builder) {
    let ctrl_shift = Modifiers::CTRL.union(Modifiers::SHIFT);
    b.group("teclado kitty");
    b.case(
        "kitty-consulta",
        SMALL,
        vec![feed("\x1b[?u")],
        vec![reply(b"\x1b[?0u")],
    );
    b.case_with_input(
        "kitty-flags-5",
        vec![feed("\x1b[>5u\x1b[?u")],
        vec![
            key(
                "Shift+Intro",
                Key::Enter,
                Modifiers::SHIFT,
                Some("\x1b[13;2u"),
            ),
            key("Intro", Key::Enter, Modifiers::NONE, Some("\r")),
            key("Esc", Key::Escape, Modifiers::NONE, Some("\x1b[27u")),
            key(
                "Ctrl+C",
                Key::Char('c'),
                Modifiers::CTRL,
                Some("\x1b[99;5u"),
            ),
            key("a", Key::Char('a'), Modifiers::NONE, Some("a")),
            key("Shift+a", Key::Char('a'), Modifiers::SHIFT, Some("A")),
            key("Tab", Key::Tab, Modifiers::NONE, Some("\t")),
            key("Shift+Tab", Key::Tab, Modifiers::SHIFT, Some("\x1b[9;2u")),
            key("Retroceso", Key::Backspace, Modifiers::NONE, Some("\x7f")),
            key("Arriba", Key::ArrowUp, Modifiers::NONE, Some("\x1b[A")),
            key(
                "Ctrl+Arriba",
                Key::ArrowUp,
                Modifiers::CTRL,
                Some("\x1b[1;5A"),
            ),
            key("Alt+a", Key::Char('a'), Modifiers::ALT, Some("\x1b[97;3u")),
            key(
                "Ctrl+Shift+a",
                Key::Char('a'),
                ctrl_shift,
                Some("\x1b[97:65;6u"),
            ),
            key("Supr", Key::Delete, Modifiers::NONE, Some("\x1b[3~")),
        ],
        vec![
            reply(b"\x1b[?5u"),
            mode("flags kitty = 5", |m| m.kitty_keyboard.bits() == 5),
        ],
    );
    b.case_with_input(
        "kitty-apagado",
        vec![],
        vec![
            // Sin protocolo no hay norma: xterm manda `\r`, igual que Intro.
            // Lo que manda libghostty está en el caso `teclas-sin-protocolo`.
            key("Shift+Intro", Key::Enter, Modifiers::SHIFT, None),
            key("Esc", Key::Escape, Modifiers::NONE, Some("\x1b")),
            key("Ctrl+C", Key::Char('c'), Modifiers::CTRL, Some("\x03")),
            key("Shift+Tab", Key::Tab, Modifiers::SHIFT, Some("\x1b[Z")),
            key("Arriba", Key::ArrowUp, Modifiers::NONE, Some("\x1b[A")),
            key(
                "Ctrl+Arriba",
                Key::ArrowUp,
                Modifiers::CTRL,
                Some("\x1b[1;5A"),
            ),
            key("Alt+a", Key::Char('a'), Modifiers::ALT, Some("\x1ba")),
            key("Supr", Key::Delete, Modifiers::NONE, Some("\x1b[3~")),
            key("Inicio", Key::Home, Modifiers::NONE, Some("\x1b[H")),
            key("Fin", Key::End, Modifiers::NONE, Some("\x1b[F")),
            key("Re Pág", Key::PageUp, Modifiers::NONE, Some("\x1b[5~")),
            key("Av Pág", Key::PageDown, Modifiers::NONE, Some("\x1b[6~")),
            key("Ins", Key::Insert, Modifiers::NONE, Some("\x1b[2~")),
            key("Abajo", Key::ArrowDown, Modifiers::NONE, Some("\x1b[B")),
            key("Derecha", Key::ArrowRight, Modifiers::NONE, Some("\x1b[C")),
            key("Izquierda", Key::ArrowLeft, Modifiers::NONE, Some("\x1b[D")),
            key(
                "Shift+Izquierda",
                Key::ArrowLeft,
                Modifiers::SHIFT,
                Some("\x1b[1;2D"),
            ),
        ],
        vec![mode("flags kitty = 0", |m| m.kitty_keyboard.bits() == 0)],
    );
    b.case(
        "kitty-pila",
        SMALL,
        vec![feed("\x1b[>1u\x1b[>5u\x1b[<u")],
        vec![mode("tras apilar 1 y 5 y desapilar, flags = 1", |m| {
            m.kitty_keyboard.bits() == 1
        })],
    );
    b.case(
        "kitty-en-pantalla-alternativa",
        SMALL,
        vec![feed("\x1b[>1u\x1b[?1049h")],
        vec![mode(
            "la pantalla alternativa tiene su propia pila: flags = 0",
            |m| m.kitty_keyboard.bits() == 0,
        )],
    );
    b.case(
        "kitty-de-vuelta",
        SMALL,
        vec![feed("\x1b[>1u\x1b[?1049h\x1b[>5u\x1b[?1049l")],
        vec![mode("al volver, flags = 1", |m| {
            m.kitty_keyboard.bits() == 1
        })],
    );
    b.case_with_input(
        "cursor-de-aplicacion",
        vec![feed("\x1b[?1h")],
        vec![key("Arriba", Key::ArrowUp, Modifiers::NONE, Some("\x1bOA"))],
        vec![mode("cursor de aplicación", |m| m.app_cursor)],
    );
    b.case_with_input(
        "kitty-con-cursor-de-aplicacion",
        vec![feed("\x1b[>1u\x1b[?1h")],
        vec![key("Arriba", Key::ArrowUp, Modifiers::NONE, None)],
        vec![],
    );
    // La sonda no distingue el modo: libghostty manda lo mismo sin él (nota
    // 0004, «Cómo leer esta tabla»). La que sí lo distingue es el caso
    // `modify-other-keys-2-distingue`.
    b.case_with_input(
        "modify-other-keys-2",
        vec![feed("\x1b[>4;2m")],
        vec![key(
            "Shift+Intro",
            Key::Enter,
            Modifiers::SHIFT,
            Some("\x1b[27;2;13~"),
        )],
        vec![],
    );
}

fn bracketed_paste(b: &mut Builder) {
    b.group("pegado entre corchetes");
    b.case_with_input(
        "pegado-con-modo",
        vec![feed("\x1b[?2004h")],
        vec![paste(
            "hola\\nmundo",
            "hola\nmundo",
            Some("\x1b[200~hola\nmundo\x1b[201~"),
        )],
        vec![mode("pegado entre corchetes", |m| m.bracketed_paste)],
    );
    b.case_with_input(
        "pegado-sin-modo",
        vec![],
        vec![paste("a\\nb", "a\nb", Some("a\rb"))],
        vec![mode("sin pegado entre corchetes", |m| !m.bracketed_paste)],
    );
    b.case_with_input(
        "pegado-que-intenta-cerrar",
        vec![feed("\x1b[?2004h")],
        vec![paste("x ESC[201~ y", "x\x1b[201~y", None)],
        vec![check(
            "el texto pegado no puede cerrar el pegado desde dentro",
            |o| {
                let end = b"\x1b[201~";
                o.input("x ESC[201~ y").is_some_and(|bytes| {
                    bytes.starts_with(b"\x1b[200~")
                        && bytes
                            .windows(end.len())
                            .filter(|window| window == end)
                            .count()
                            == 1
                        && bytes.ends_with(end)
                })
            },
            |o| {
                o.input("x ESC[201~ y")
                    .map_or_else(|| "nada".to_owned(), crate::show)
            },
        )],
    );
    b.case(
        "pegado-apagar",
        SMALL,
        vec![feed("\x1b[?2004h\x1b[?2004l")],
        vec![mode("sin pegado entre corchetes", |m| !m.bracketed_paste)],
    );
}

fn focus_events(b: &mut Builder) {
    b.group("foco");
    b.case_with_input(
        "foco-con-modo",
        vec![feed("\x1b[?1004h")],
        vec![
            focus("gana foco", true, "\x1b[I"),
            focus("pierde foco", false, "\x1b[O"),
        ],
        vec![mode("avisos de foco", |m| m.focus_events)],
    );
    b.case_with_input(
        "foco-sin-modo",
        vec![],
        vec![focus("gana foco", true, "")],
        vec![],
    );
}

fn alternate_screen(b: &mut Builder) {
    b.group("pantalla alternativa");
    b.case(
        "alt-entrar",
        SMALL,
        vec![feed("principal\r\n\x1b[?1049h\x1b[2J\x1b[HALT")],
        vec![
            row_text(0, "ALT"),
            mode("pantalla alternativa", |m| m.alt_screen),
            cursor(3, 0),
        ],
    );
    b.case(
        "alt-salir",
        SMALL,
        vec![feed("principal\r\n\x1b[?1049h\x1b[2J\x1b[HALT\x1b[?1049l")],
        vec![
            row_text(0, "principal"),
            mode("pantalla principal", |m| !m.alt_screen),
            cursor(0, 1),
        ],
    );
    b.case(
        "alt-sin-historial",
        SMALL,
        vec![
            feed("\x1b[?1049h"),
            feed(&"linea\r\n".repeat(50)),
            feed("\x1b[?1049l"),
        ],
        vec![history_lines(0)],
    );

    b.group("enlaces (OSC 8)");
    b.case(
        "osc8",
        SMALL,
        vec![feed(
            "\x1b]8;;https://example.com/a\x1b\\enlace\x1b]8;;\x1b\\ fuera",
        )],
        vec![
            row_text(0, "enlace fuera"),
            link(0, 0, "https://example.com/a"),
            link(5, 0, "https://example.com/a"),
            no_link(6, 0),
            no_link(7, 0),
        ],
    );
    b.case(
        "osc8-con-id-y-bel",
        SMALL,
        vec![feed("\x1b]8;id=1;https://e.com\x07A\x1b]8;;\x07B")],
        vec![link(0, 0, "https://e.com"), no_link(1, 0)],
    );

    b.group("directorio (OSC 7)");
    b.case(
        "osc7",
        SMALL,
        vec![feed("\x1b]7;file://equipo/C:/Users/u/proyecto\x1b\\")],
        vec![event(TermEvent::Cwd(
            "file://equipo/C:/Users/u/proyecto".into(),
        ))],
    );
    b.case(
        "osc9-9-conemu",
        SMALL,
        vec![feed("\x1b]9;9;C:\\Users\\u\x07")],
        vec![
            event(TermEvent::Cwd("C:\\Users\\u".into())),
            no_event_where("aviso", is_notification),
        ],
    );

    // S3 decía la fila de la pantalla de cada marca; aquí es la línea
    // absoluta, que en una pantalla sin desplazar es el mismo número.
    b.group("marcas de prompt (OSC 133)");
    b.case(
        "osc133-ciclo",
        SMALL,
        vec![feed(
            "\x1b]133;A\x07$ \x1b]133;B\x07ls\r\n\x1b]133;C\x07salida\r\n\x1b]133;D;0\x07",
        )],
        vec![
            event(TermEvent::Prompt {
                mark: PromptMark::PromptStart,
                line: 0,
            }),
            event(TermEvent::Prompt {
                mark: PromptMark::InputStart,
                line: 0,
            }),
            event(TermEvent::Prompt {
                mark: PromptMark::OutputStart,
                line: 1,
            }),
            event(TermEvent::Prompt {
                mark: PromptMark::CommandEnd { exit_code: Some(0) },
                line: 2,
            }),
            row_text(0, "$ ls"),
            row_text(1, "salida"),
        ],
    );
    b.case(
        "osc133-a-media-linea",
        SMALL,
        vec![feed("sin salto\x1b]133;A\x07$ ")],
        vec![event_where("principio de prompt", |e| {
            matches!(
                e,
                TermEvent::Prompt {
                    mark: PromptMark::PromptStart,
                    ..
                }
            )
        })],
    );
    b.case(
        "osc133-codigo-de-error",
        SMALL,
        vec![feed("\x1b]133;D;127\x1b\\")],
        vec![event(TermEvent::Prompt {
            mark: PromptMark::CommandEnd {
                exit_code: Some(127),
            },
            line: 0,
        })],
    );
}

fn notifications(b: &mut Builder) {
    b.group("avisos y estado (OSC 9, 777, 99, 7501)");
    b.case(
        "osc9",
        SMALL,
        vec![feed("\x1b]9;Tarea terminada\x07")],
        vec![event(TermEvent::Notification {
            title: String::new(),
            body: "Tarea terminada".into(),
        })],
    );
    b.case(
        "osc777",
        SMALL,
        vec![feed("\x1b]777;notify;Claude Code;Necesita permiso\x07")],
        vec![event(TermEvent::Notification {
            title: "Claude Code".into(),
            body: "Necesita permiso".into(),
        })],
    );
    b.case(
        "osc99",
        SMALL,
        vec![feed("\x1b]99;;Hola\x1b\\")],
        vec![event(TermEvent::Notification {
            title: "Hola".into(),
            body: String::new(),
        })],
    );
    b.case(
        "osc9-4-progreso",
        SMALL,
        vec![feed("\x1b]9;4;1;50\x07")],
        vec![no_event_where("aviso", is_notification)],
    );
    // S3 esperaba un `AgentStatus` con cuatro textos (`state`, `kind`, `app` y
    // `message`); aquí se comprueban esos cuatro datos en el `ProgramStatus`,
    // sin mirar los campos que S3 no tenía.
    b.case(
        "osc7501",
        SMALL,
        vec![feed(
            "\x1b]7501;state=blocked:kind=permission:app=claude:msg=wr9QZXJtaXRpcj8=\x1b\\",
        )],
        vec![event_where(
            "estado del programa: bloqueado, pide permiso, app «claude», mensaje «¿Permitir?»",
            |e| {
                matches!(
                    e,
                    TermEvent::ProgramStatus(status)
                        if status.state == ProgramState::Blocked
                            && status.kind == Some(StatusKind::Permission)
                            && status.app == "claude"
                            && status.message == "¿Permitir?"
                )
            },
        )],
    );
    b.case(
        "osc7501-consulta",
        SMALL,
        vec![feed("\x1b]7501;?\x1b\\")],
        vec![reply_where("contesta a la consulta de soporte", |r| {
            r.starts_with(b"\x1b]7501;?")
        })],
    );
    b.case(
        "osc-desconocido",
        SMALL,
        vec![feed("antes\x1b]7400;estado=ocupado\x07despues")],
        vec![
            row_text(0, "antesdespues"),
            check(
                "no produce ningún evento",
                |o| o.events().is_empty(),
                |o| format!("{:?}", o.events()),
            ),
        ],
    );
    b.case(
        "campana",
        SMALL,
        vec![feed("\x07")],
        vec![event(TermEvent::Bell)],
    );
    b.case(
        "titulo",
        SMALL,
        vec![feed("\x1b]0;Mi título\x07")],
        vec![
            event(TermEvent::Title("Mi título".into())),
            title("Mi título"),
        ],
    );
    b.case(
        "titulo-osc2-st",
        SMALL,
        vec![feed("\x1b]0;uno\x07\x1b]2;dos\x1b\\")],
        vec![title("dos")],
    );
}

fn startup_queries(b: &mut Builder) {
    b.group("consultas que hace Claude Code al arrancar");
    b.case(
        "atributos-del-dispositivo",
        SMALL,
        vec![feed("\x1b[c")],
        vec![reply_where("contesta con CSI ? ... c", |r| {
            r.starts_with(b"\x1b[?") && r.ends_with(b"c")
        })],
    );
    b.case(
        "posicion-del-cursor",
        SMALL,
        vec![feed("abc\x1b[6n")],
        vec![reply(b"\x1b[1;4R")],
    );
    b.case(
        "nombre-y-version",
        SMALL,
        vec![feed("\x1b[>0q")],
        vec![reply_where("contesta con DCS > | ... ST", |r| {
            r.starts_with(b"\x1bP>|")
        })],
    );
    b.case(
        "consulta-2004",
        SMALL,
        vec![feed("\x1b[?2004$p")],
        vec![reply(b"\x1b[?2004;2$y")],
    );
    b.case(
        "consulta-1016",
        SMALL,
        vec![feed("\x1b[?1016$p")],
        vec![reply_where("contesta algo", |r| {
            r.starts_with(b"\x1b[?1016;")
        })],
    );
    b.case(
        "consulta-2031",
        SMALL,
        vec![feed("\x1b[?2031$p")],
        vec![reply_where("contesta algo", |r| {
            r.starts_with(b"\x1b[?2031;")
        })],
    );
    b.case(
        "consulta-2027",
        SMALL,
        vec![feed("\x1b[?2027$p")],
        vec![reply_where("contesta algo", |r| {
            r.starts_with(b"\x1b[?2027;")
        })],
    );
    // En S3, la celda de 8 por 16 la fijaba el envoltorio de libghostty;
    // aquí la da el `resize` del arnés (`CELL_PX`).
    b.case(
        "tamano-de-celda",
        SMALL,
        vec![feed("\x1b[16t")],
        vec![reply(b"\x1b[6;16;8t")],
    );
}

fn resize_with_content(b: &mut Builder) {
    b.group("redimensionar con contenido");
    // Sesenta caracteres en seis tramos distintos, para que se vea qué trozo
    // cae en cada fila. No hay norma que diga dónde queda cada fila tras
    // redimensionar, así que las comprobaciones propias miran solo lo que no
    // depende de eso: que la línea siga entera y que no se pierda nada. Dónde
    // cae cada cosa lo dice el archivo esperado.
    let long: String = "ABCDEF".chars().map(|c| c.to_string().repeat(10)).collect();
    let whole = |long: &str| {
        let expected = format!("{long}\nfin");
        check(
            "el texto guardado sigue siendo la línea entera y «fin»",
            move |o| o.normalized_text() == expected,
            |o| format!("{:?}", o.normalized_text()),
        )
    };
    let fin_visible = || {
        check(
            "«fin» sigue en pantalla",
            |o| (0..o.frame.size.rows()).any(|y| o.row_text(y) == "fin"),
            |o| super::summary(&o.frame),
        )
    };
    b.case(
        "estrechar",
        (40, 6),
        vec![
            feed(&format!("{long}\r\nfin")),
            Step::Resize { cols: 20, rows: 6 },
        ],
        vec![whole(&long), fin_visible()],
    );
    let whole_row = long.clone();
    b.case(
        "ensanchar",
        (20, 6),
        vec![
            feed(&format!("{long}\r\nfin")),
            Step::Resize { cols: 60, rows: 6 },
        ],
        vec![
            whole(&long),
            fin_visible(),
            check(
                "una fila lleva la línea entera, sin partir",
                move |o| (0..o.frame.size.rows()).any(|y| o.row_text(y) == whole_row),
                |o| super::summary(&o.frame),
            ),
        ],
    );
    let ten_lines: String = (1..=10)
        .map(|n| format!("L{n}"))
        .collect::<Vec<_>>()
        .join("\r\n");
    b.case(
        "menos-filas",
        (20, 10),
        vec![feed(&ten_lines), Step::Resize { cols: 20, rows: 4 }],
        vec![row_text(3, "L10"), row_text(0, "L7"), history_lines(6)],
    );
    b.case(
        "mas-filas",
        (20, 4),
        vec![feed(&ten_lines), Step::Resize { cols: 20, rows: 10 }],
        vec![],
    );
    b.case(
        "estrechar-y-volver",
        (40, 6),
        vec![
            feed(&format!("{long}\r\nfin")),
            Step::Resize { cols: 15, rows: 6 },
            Step::Resize { cols: 40, rows: 6 },
        ],
        vec![whole(&long), fin_visible()],
    );
    b.case(
        "en-pantalla-alternativa",
        (20, 6),
        vec![
            feed(&format!("\x1b[?1049h\x1b[H{long}")),
            Step::Resize { cols: 10, rows: 6 },
        ],
        vec![],
    );
    b.case(
        "ancho-al-borde",
        (10, 4),
        vec![feed("abcdef漢字漢"), Step::Resize { cols: 9, rows: 4 }],
        vec![],
    );
    b.case(
        "con-historial",
        (20, 5),
        vec![
            feed(&"línea larga que da la vuelta al llegar al borde\r\n".repeat(20)),
            Step::Resize { cols: 30, rows: 5 },
        ],
        vec![check(
            "el texto guardado son las veinte líneas, enteras",
            |o| {
                let text = o.normalized_text();
                text.lines().count() == 20
                    && text
                        .lines()
                        .all(|line| line == "línea larga que da la vuelta al llegar al borde")
            },
            |o| format!("{:?}", o.normalized_text()),
        )],
    );
}

fn non_ascii(b: &mut Builder) {
    b.group("texto no ASCII en la rejilla");
    b.case(
        "cjk",
        SMALL,
        vec![feed("漢字かなカナ한글")],
        vec![
            cursor(16, 0),
            cell("ancha", 0, 0, |c| {
                c.width == CellWidth::Wide && c.ch == '漢'
            }),
            cell("segunda mitad", 1, 0, |c| c.width == CellWidth::SpacerTail),
        ],
    );
    b.case(
        "combinantes",
        SMALL,
        vec![feed("e\u{301}a\u{308}n\u{303}")],
        vec![
            cursor(3, 0),
            check(
                "celda (0,0) lleva la e con su acento",
                |o| {
                    o.frame.rows.first().is_some_and(|row| {
                        row.cells.first().and_then(|cell| row.grapheme_of(cell)) == Some("e\u{301}")
                    })
                },
                |o| format!("{:?}", o.frame.rows.first().map(|row| row.text())),
            ),
        ],
    );
    b.case(
        "ancho-que-no-cabe",
        (10, 3),
        vec![feed("123456789漢")],
        vec![row_text(1, "漢"), cursor(2, 1)],
    );
    b.case(
        "pisar-media-celda",
        SMALL,
        vec![feed("漢\x1b[1;2HX")],
        vec![row_text(0, " X")],
    );
    b.case(
        "emoji-sencillo",
        SMALL,
        vec![feed("a😀b")],
        vec![cursor(4, 0), row_text(0, "a😀b")],
    );
    b.case("emoji-zwj", SMALL, vec![feed("👩\u{200d}💻x")], vec![]);
    b.case("emoji-vs16", SMALL, vec![feed("❤\u{fe0f}x")], vec![]);
}

fn styles_and_editing(b: &mut Builder) {
    b.group("estilos y edición");
    b.case(
        "sgr",
        SMALL,
        vec![feed(
            "\x1b[1;3;4;31mA\x1b[0m\x1b[38;5;200mB\x1b[38;2;10;20;30;48;2;1;2;3mC\x1b[0m\x1b[7;9;2mD\x1b[0mE",
        )],
        vec![
            cell("negrita, cursiva, subrayado, rojo", 0, 0, |c| {
                c.attrs == CellAttrs::BOLD.union(CellAttrs::ITALIC)
                    && c.underline == Underline::Single
                    && c.fg == Color::Indexed(1)
            }),
            cell("color 200 de la paleta", 1, 0, |c| c.fg == Color::Indexed(200)),
            cell("colores RGB", 2, 0, |c| {
                c.fg == Color::Rgb(10, 20, 30) && c.bg == Color::Rgb(1, 2, 3)
            }),
            cell("inverso, tachado, tenue", 3, 0, |c| {
                c.attrs
                    == CellAttrs::INVERSE
                        .union(CellAttrs::STRIKETHROUGH)
                        .union(CellAttrs::FAINT)
                    && c.underline == Underline::None
            }),
            cell("sin estilo", 4, 0, |c| {
                c.attrs == CellAttrs::NONE && c.underline == Underline::None && c.fg == Color::Default
            }),
        ],
    );
    b.case(
        "borrar-con-fondo",
        SMALL,
        vec![feed("\x1b[44m\x1b[2J\x1b[H")],
        vec![cell("fondo azul", 5, 2, |c| c.bg == Color::Indexed(4))],
    );
    b.case(
        "region-de-scroll",
        SMALL,
        vec![feed("1\r\n2\r\n3\r\n4\r\n5\x1b[2;4r\x1b[4;1H\r\nX\r\nY")],
        vec![row_text(0, "1"), row_text(4, "5")],
    );
    b.case(
        "insertar-y-borrar",
        SMALL,
        vec![feed(
            "a\tb\tc\r\n1234567890\x1b[2;3H\x1b[2@\x1b[3;1Hxyz\x1b[3;2H\x1b[P\x1b[1;1H\x1b[1L",
        )],
        vec![
            row_text(1, "a       b       c"),
            row_text(2, "12  34567890"),
            row_text(3, "xz"),
        ],
    );
    b.case(
        "sin-salto-automatico",
        (10, 3),
        vec![feed("\x1b[?7l0123456789ABC")],
        vec![row_text(0, "012345678C"), cursor(9, 0)],
    );
    b.case(
        "guardar-y-restaurar-cursor",
        SMALL,
        vec![feed("ab\x1b7\x1b[3;5Hxy\x1b8Z")],
        vec![row_text(0, "abZ"), cursor(3, 0)],
    );
    let ten_lines: String = (1..=10)
        .map(|n| format!("L{n}"))
        .collect::<Vec<_>>()
        .join("\r\n");
    b.case(
        "historial",
        (20, 4),
        vec![feed(&ten_lines)],
        vec![
            history_lines(6),
            row_text(3, "L10"),
            check(
                "el texto guardado empieza por L1",
                |o| o.normalized_text().starts_with("L1\nL2\n"),
                |o| {
                    format!(
                        "{:?}",
                        o.normalized_text().chars().take(40).collect::<String>()
                    )
                },
            ),
        ],
    );
}
