//! Los casos añadidos en el paquete P8.
//!
//! Son los que pedía la nota 0004: el apartado «Lo que queda» (un bloque
//! 2026 que no se cierra, las siete teclas sin protocolo, una sonda de
//! modifyOtherKeys que distinga el modo y la consulta de imágenes de kitty),
//! los tests de `ESC c` de los puntos 1 y 4 de «Decisiones (2026-12-17)», la
//! sesión que llena el historial del punto 6 de «Decisiones (2026-12-19),
//! paquete P7», y el texto guardado con espacios al final y filas partidas
//! que dejaba al corpus su punto 13.

use tg_vt::{InputEvent, Key, KeyAction, KeyEvent, Modifiers};

use super::{
    Builder, CORPUS_OPTIONS, SMALL, check, contains, deadline_after, feed, frame_check, mode,
    reply_where, row_text, s3_key_event, step_reply,
};
use crate::case::{InputExpect, InputProbe, Step};
use crate::outcome::row_text as frame_row_text;

pub(super) fn add(b: &mut Builder) {
    sync_block_that_never_closes(b);
    keys_without_protocol(b);
    modify_other_keys(b);
    kitty_images(b);
    full_reset(b);
    full_history(b);
    saved_text(b);
}

/// Un bloque 2026 que el programa no cierra nunca: vence a los 150 ms de la
/// última hora que recibió el backend.
fn sync_block_that_never_closes(b: &mut Builder) {
    b.group("salida sincronizada (2026)");
    b.case(
        "sync-sin-cerrar-vence",
        SMALL,
        vec![
            Step::Tick(0),
            feed("antes"),
            Step::Frame,
            feed("\x1b[?2026hDENTRO"),
            Step::Frame,
            Step::Tick(149),
            Step::Frame,
            Step::Tick(1),
            Step::Frame,
            feed("X"),
        ],
        vec![
            frame_check(0, "antes del bloque se ve «antes», sin retención", |f| {
                frame_row_text(f, 0) == "antes" && !f.sync_held
            }),
            deadline_after(3, Some(150)),
            frame_check(
                1,
                "con el bloque abierto, se ve lo de antes y está retenido",
                |f| frame_row_text(f, 0) == "antes" && f.sync_held && f.modes.sync_output,
            ),
            deadline_after(5, Some(150)),
            frame_check(2, "a t0 + 149ms sigue retenido", |f| {
                frame_row_text(f, 0) == "antes" && f.sync_held
            }),
            deadline_after(7, None),
            frame_check(
                3,
                "a t0 + 150ms vence: sale todo, sin retención y con el modo 2026 puesto",
                |f| frame_row_text(f, 0) == "antesDENTRO" && !f.sync_held && f.modes.sync_output,
            ),
            frame_check(4, "lo que llega después de vencer no se retiene", |f| {
                frame_row_text(f, 0) == "antesDENTROX" && !f.sync_held
            }),
            deadline_after(9, None),
        ],
    );
}

/// Una tecla con su evento completo, que manda lo de libghostty y no lo de
/// xterm.
fn known(label: &str, event: KeyEvent, libghostty: &str, xterm: &str) -> Step {
    Step::Input(InputProbe {
        label: label.to_owned(),
        event: InputEvent::Key(event),
        expect: InputExpect::KnownDifference {
            expected: libghostty.as_bytes().to_vec(),
            xterm: xterm.as_bytes().to_vec(),
        },
    })
}

fn key_event(
    key: Key,
    mods: Modifiers,
    consumed_mods: Modifiers,
    text: Option<&str>,
    unshifted: Option<char>,
) -> KeyEvent {
    KeyEvent {
        key,
        mods,
        consumed_mods,
        text: text.map(str::to_owned),
        unshifted,
        action: KeyAction::Press,
        physical: None,
    }
}

/// Las siete teclas en las que libghostty, sin ningún protocolo activo, se
/// aparta de xterm (nota 0004, «Lo que le falta a cada núcleo», y punto 5 de
/// «Decisiones (2026-12-17)»). Se espera lo de libghostty y se anota lo de
/// xterm, para que cualquier cambio salte. Ctrl+I, Ctrl+M y Ctrl+Mayús+A
/// llevan texto y punto de código sin mayúsculas, como el envoltorio de S3
/// con el que se midieron; sin ellos libghostty no manda nada.
fn keys_without_protocol(b: &mut Builder) {
    let none = Modifiers::NONE;
    let ctrl_shift = Modifiers::CTRL.union(Modifiers::SHIFT);
    b.group("teclas sin protocolo");
    b.case(
        "teclas-sin-protocolo",
        SMALL,
        vec![
            known(
                "Ctrl+I",
                key_event(Key::Char('i'), Modifiers::CTRL, none, Some("i"), Some('i')),
                "\x1b[105;5u",
                "\t",
            ),
            known(
                "Ctrl+M",
                key_event(Key::Char('m'), Modifiers::CTRL, none, Some("m"), Some('m')),
                "\x1b[109;5u",
                "\r",
            ),
            known(
                "Ctrl+Shift+A",
                key_event(
                    Key::Char('a'),
                    ctrl_shift,
                    Modifiers::SHIFT,
                    Some("A"),
                    Some('a'),
                ),
                "\x1b[97;6u",
                "\x01",
            ),
            known(
                "Shift+Intro",
                key_event(Key::Enter, Modifiers::SHIFT, none, None, None),
                "\x1b[27;2;13~",
                "\r",
            ),
            known(
                "Ctrl+Intro",
                key_event(Key::Enter, Modifiers::CTRL, none, None, None),
                "\x1b[27;5;13~",
                "\r",
            ),
            known(
                "Shift+Esc",
                key_event(Key::Escape, Modifiers::SHIFT, none, None, None),
                "\x1b[27;2;27~",
                "\x1b",
            ),
            known(
                "Ctrl+Tab",
                key_event(Key::Tab, Modifiers::CTRL, none, None, None),
                "\x1b[27;5;9~",
                "\t",
            ),
        ],
        vec![mode("sin teclado kitty ni win32-input-mode", |m| {
            !m.kitty_keyboard.is_active() && !m.win32_input
        })],
    );
}

/// Una sonda de modifyOtherKeys que sí distingue el modo: Ctrl+a pasa de
/// `\x01` a `ESC[27;5;97~` (nota 0004, «Cómo leer esta tabla»). La de S3,
/// Shift+Intro, sale igual con el modo y sin él.
fn modify_other_keys(b: &mut Builder) {
    let ctrl_a = |label: &str, bytes: &str| {
        Step::Input(InputProbe {
            label: label.to_owned(),
            event: InputEvent::Key(s3_key_event(Key::Char('a'), Modifiers::CTRL)),
            expect: InputExpect::Bytes(bytes.as_bytes().to_vec()),
        })
    };
    b.group("teclado kitty");
    b.case(
        "modify-other-keys-2-distingue",
        SMALL,
        vec![
            ctrl_a("Ctrl+a sin el modo", "\x01"),
            feed("\x1b[>4;2m"),
            ctrl_a("Ctrl+a con el modo 2", "\x1b[27;5;97~"),
        ],
        vec![],
    );
}

/// La consulta de imágenes de kitty, con un píxel RGB.
const KITTY_IMAGE_QUERY: &str = "\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\";

/// Con las imágenes apagadas (`kitty_image_storage_limit` a 0), nadie
/// contesta que sí (punto 4 de «Decisiones (2026-12-17)»).
fn kitty_images(b: &mut Builder) {
    b.group("imágenes de kitty");
    b.case(
        "consulta-de-imagenes-kitty",
        SMALL,
        vec![feed(KITTY_IMAGE_QUERY)],
        vec![reply_where(
            "ninguna respuesta afirmativa (sin «;OK»)",
            |r| !contains(r, b";OK"),
        )],
    );
}

/// `ESC c` no enciende las imágenes ni apaga el agrupamiento de grafemas
/// (puntos 1 y 4 de «Decisiones (2026-12-17)»).
fn full_reset(b: &mut Builder) {
    b.group("reinicio completo (ESC c)");
    b.case(
        "reinicio-conserva-2027",
        SMALL,
        vec![feed("\x1b[?2027$p"), feed("\x1bc"), feed("\x1b[?2027$p")],
        vec![
            step_reply(
                0,
                "recién creado, el modo 2027 está encendido",
                b"\x1b[?2027;1$y",
            ),
            step_reply(
                2,
                "tras ESC c, el modo 2027 sigue encendido",
                b"\x1b[?2027;1$y",
            ),
            mode("agrupamiento de grafemas (2027) encendido", |m| {
                m.grapheme_cluster
            }),
        ],
    );
    b.case(
        "reinicio-sin-imagenes",
        SMALL,
        vec![
            feed(KITTY_IMAGE_QUERY),
            feed("\x1bc"),
            feed(KITTY_IMAGE_QUERY),
        ],
        vec![reply_where(
            "ni antes ni después de ESC c hay respuesta afirmativa (sin «;OK»)",
            |r| !contains(r, b";OK"),
        )],
    );
}

/// Una sesión que llena el historial y lo hace soltar líneas, para el backend
/// cuyo núcleo no admita un historial corto (punto 6 de «Decisiones
/// (2026-12-19), paquete P7»). Escribe 2 000 líneas más de las que caben en
/// el historial de [`CORPUS_OPTIONS`], cada una con su número, y comprueba
/// que cada número de línea absoluta sigue dando su texto.
fn full_history(b: &mut Builder) {
    let rows: u16 = 4;
    let total = u64::try_from(CORPUS_OPTIONS.scrollback_lines)
        .unwrap_or(u64::MAX / 2)
        .saturating_add(2_000);
    let text = (1..=total)
        .map(|n| format!("L{n}"))
        .collect::<Vec<_>>()
        .join("\r\n");
    // La línea absoluta `n` lleva el texto `L{n + 1}`.
    let line_text = |o: &crate::Outcome, line: u64| -> Option<String> {
        let index = usize::try_from(line.checked_sub(o.line_bounds.first)?).ok()?;
        o.text
            .split('\n')
            .nth(index)
            .map(|text| text.trim_end().to_owned())
    };
    let top = total - u64::from(rows);
    b.group("historial");
    b.case(
        "historial-lleno",
        (20, rows),
        vec![Step::Feed(text.into_bytes())],
        vec![
            check(
                "el historial soltó líneas: la primera conservada no es la 0",
                |o| o.frame.lines.first > 0 && o.line_bounds.first > 0,
                |o| format!("fotograma {:?}, line_bounds {:?}", o.frame.lines, o.line_bounds),
            ),
            check(
                format!("la fila 0 es la línea {top} y la última conservada, la {}", total - 1),
                move |o| o.frame.top_line == top && o.frame.lines.last == total - 1,
                |o| format!("top_line {}, lines {:?}", o.frame.top_line, o.frame.lines),
            ),
            check(
                format!("la fila 3 dice «L{total}»"),
                move |o| o.row_text(3) == format!("L{total}"),
                |o| format!("{:?}", o.row_text(3)),
            ),
            check(
                "line_bounds dice lo mismo que el fotograma",
                |o| o.line_bounds == o.frame.lines,
                |o| format!("line_bounds {:?}, fotograma {:?}", o.line_bounds, o.frame.lines),
            ),
            check(
                "cada línea conservada da su texto por su número: la primera, la segunda, la de la fila 0 y la última",
                move |o| {
                    let first = o.line_bounds.first;
                    [first, first + 1, o.frame.top_line, o.line_bounds.last]
                        .into_iter()
                        .all(|line| line_text(o, line) == Some(format!("L{}", line + 1)))
                },
                move |o| {
                    let first = o.line_bounds.first;
                    format!(
                        "línea {first}: {:?}; línea {}: {:?}",
                        line_text(o, first),
                        o.line_bounds.last,
                        line_text(o, o.line_bounds.last)
                    )
                },
            ),
        ],
    );
}

/// El texto guardado de una línea con espacios al final y de otra que no
/// cabe en una fila. Cómo salen los espacios no tiene norma, y lo fija el
/// archivo esperado; lo que se comprueba es lo que ya daban por hecho las
/// comprobaciones de S3: la línea partida sale entera.
fn saved_text(b: &mut Builder) {
    let long: String = "0123456789".repeat(4) + "abcde";
    let expected = format!("ab\n{long}\nfin");
    b.group("texto guardado");
    b.case(
        "texto-guardado-espacios-y-ajuste",
        SMALL,
        vec![feed(&format!("ab   \r\n{long}\r\nfin"))],
        vec![
            row_text(1, "0123456789012345678901234567890123456789"),
            check(
                "sin espacios al final, el texto son las tres líneas, con la larga entera",
                move |o| o.normalized_text() == expected,
                |o| format!("{:?}", o.normalized_text()),
            ),
        ],
    );
}
