use gpui::Modifiers;
use tg_vt::{KeyAction, PhysicalKey};

use super::*;
use crate::keys::tests::{down, stroke, windows};

/// Lo que manda una tecla de Windows con el teclado español, y si se la queda la vista.
fn press(typing: &mut Typing, keys: &str, typed: &str) -> (Vec<KeyEvent>, bool) {
    let mut sent = Vec::new();
    let press = windows().press(&down(keys, typed), false, true);
    let handled = typing.press(press, |event| sent.push(event));
    (sent, handled)
}

/// Lo que se manda cuando el sistema da ese texto.
fn give(typing: &mut Typing, text: &str) -> Vec<KeyEvent> {
    let mut sent = Vec::new();
    typing.text(text, |event| sent.push(event));
    sent
}

fn release(typing: &mut Typing, keys: &str) -> (Vec<KeyEvent>, bool) {
    let mut sent = Vec::new();
    let stroke = stroke(keys, "");
    let key = windows().key(&stroke);
    let handled = typing.release(key, stroke.modifiers, |event| sent.push(event));
    (sent, handled)
}

/// La tecla y lo que escribe cada evento.
fn typed(events: &[KeyEvent]) -> Vec<(Key, &str)> {
    let typed = events
        .iter()
        .map(|event| (event.key, event.text.as_deref().unwrap_or_default()));
    typed.collect()
}

use Key::{Char, Unidentified};

#[test]
fn una_tecla_que_escribe_se_manda_cuando_llega_su_texto() {
    let mut typing = Typing::default();
    assert_eq!(press(&mut typing, "ñ", "ñ"), (vec![], false));
    let sent = give(&mut typing, "ñ");
    assert_eq!(typed(&sent), [(Char('ñ'), "ñ")]);
    let physical = Some(PhysicalKey { vk: 0xC0, scan: 0 });
    assert_eq!(sent[0].physical, physical);
    // Una sola vez: lo que llegue después no es de ella.
    assert_eq!(typed(&give(&mut typing, "ñ")), [(Unidentified, "ñ")]);
}

#[test]
fn una_que_no_escribe_se_manda_ya_y_no_la_ve_nadie_mas() {
    let mut typing = Typing::default();
    let (sent, handled) = press(&mut typing, "enter", "");
    assert_eq!((typed(&sent), handled), (vec![(Key::Enter, "")], true));
    let (sent, handled) = press(&mut typing, "ctrl-c", "");
    assert_eq!((typed(&sent), handled), (vec![(Char('c'), "")], true));
    // Lo que no es para el programa sigue su camino.
    assert_eq!(press(&mut typing, "cmd-a", "a"), (vec![], false));
}

#[test]
fn una_tecla_muerta_no_se_manda_hasta_que_hay_letra() {
    let mut typing = Typing::default();
    // La muerta no da ningún texto.
    assert_eq!(press(&mut typing, "´", "´"), (vec![], false));
    assert_eq!(press(&mut typing, "a", "á"), (vec![], false));
    assert_eq!(typed(&give(&mut typing, "á")), [(Char('a'), "á")]);
}

/// Windows da el acento y la letra por separado.
#[test]
fn una_muerta_con_una_letra_que_no_combina_da_los_dos() {
    let mut typing = Typing::default();
    press(&mut typing, "´", "´");
    assert_eq!(press(&mut typing, "x", "´x"), (vec![], false));
    assert_eq!(typed(&give(&mut typing, "´")), [(Unidentified, "´")]);
    assert_eq!(typed(&give(&mut typing, "x")), [(Char('x'), "x")]);

    // Dos muertas seguidas son dos acentos.
    press(&mut typing, "´", "´");
    assert_eq!(press(&mut typing, "´", "´´"), (vec![], false));
    assert_eq!(typed(&give(&mut typing, "´")), [(Unidentified, "´")]);
    assert_eq!(typed(&give(&mut typing, "´")), [(Char('´'), "´")]);

    // Otro sistema da los dos juntos.
    press(&mut typing, "x", "´x");
    assert_eq!(typed(&give(&mut typing, "´x")), [(Char('x'), "´x")]);
}

/// La tecla de detrás sale después del acento, y el que da Windows después no se manda
/// otra vez.
#[test]
fn una_muerta_con_una_tecla_que_no_escribe_da_el_acento_y_la_tecla() {
    let mut typing = Typing::default();
    press(&mut typing, "´", "´");
    let (sent, handled) = press(&mut typing, "enter", "´\r");
    let expected = [(Unidentified, "´"), (Key::Enter, "")];
    assert_eq!((&*typed(&sent), handled), (&expected[..], false));
    assert_eq!(give(&mut typing, "´"), []);
    // Lo siguiente ya es otra cosa.
    assert_eq!(typed(&give(&mut typing, "´")), [(Unidentified, "´")]);
    // GPUI puede darlo con el carácter de control detrás.
    press(&mut typing, "enter", "´\r");
    assert_eq!(give(&mut typing, "´\r"), []);
}

#[test]
fn lo_que_no_es_de_ninguna_tecla_va_suelto() {
    let mut typing = Typing::default();
    let expected = KeyEvent {
        key: Unidentified,
        mods: tg_vt::Modifiers::NONE,
        consumed_mods: tg_vt::Modifiers::NONE,
        text: Some("日本".into()),
        unshifted: None,
        action: KeyAction::Press,
        physical: Some(PhysicalKey { vk: 0, scan: 0 }),
    };
    assert_eq!(give(&mut typing, "日本"), [expected]);
    // Un método de entrada que se queda la tecla y escribe otra cosa.
    press(&mut typing, "a", "a");
    assert_eq!(typed(&give(&mut typing, "あ")), [(Unidentified, "あ")]);
    // Lo que esperaba la tecla se ha perdido, y no vuelve.
    assert_eq!(typed(&give(&mut typing, "a")), [(Unidentified, "a")]);
    // Lo mismo si la deja a medias, o si mientras tanto se manda otra tecla.
    press(&mut typing, "´", "´");
    typing.compose(Composition::new("´", None));
    assert_eq!(typed(&give(&mut typing, "´")), [(Unidentified, "´")]);
    press(&mut typing, "´", "´");
    press(&mut typing, "up", "");
    assert_eq!(typed(&give(&mut typing, "´")), [(Unidentified, "´")]);
    // Un carácter de control nunca viene por aquí.
    assert_eq!(give(&mut typing, "\r"), []);
}

#[test]
fn el_texto_definitivo_acaba_la_composicion() {
    let compose = |typing: &mut Typing| {
        let (text, caret) = ("にほん".to_owned(), 3);
        typing.composition = Some(Composition { text, caret });
    };
    let mut typing = Typing::default();
    compose(&mut typing);
    assert_eq!(typed(&give(&mut typing, "日本")), [(Unidentified, "日本")]);
    assert_eq!(typing.composition, None);
    // Vacío es que se ha cancelado.
    compose(&mut typing);
    assert_eq!(give(&mut typing, ""), []);
    assert_eq!(typing.composition, None);
}

#[test]
fn solo_se_sueltan_las_que_se_han_mandado() {
    let mut typing = Typing::default();
    press(&mut typing, "a", "a");
    give(&mut typing, "a");
    press(&mut typing, "up", "");
    let (sent, handled) = release(&mut typing, "a");
    assert_eq!((typed(&sent), handled), (vec![(Char('a'), "a")], true));
    assert_eq!(sent[0].action, KeyAction::Release);
    assert_eq!(release(&mut typing, "a"), (vec![], false));
    let (sent, _) = release(&mut typing, "up");
    assert_eq!(typed(&sent), [(Key::ArrowUp, "")]);

    // Ni la muerta, ni lo que se dejó pasar, ni el texto suelto.
    press(&mut typing, "´", "´");
    assert_eq!(release(&mut typing, "´"), (vec![], false));
    press(&mut typing, "cmd-a", "a");
    assert_eq!(release(&mut typing, "a"), (vec![], false));
    give(&mut typing, "日");
    let mut sent = Vec::new();
    assert!(!typing.release(None, Modifiers::default(), |event| sent.push(event)));
    assert!(
        !typing.release(Some(Unidentified), Modifiers::default(), |event| sent
            .push(event))
    );
    assert_eq!(sent, []);
}

/// Mayús, y con ella el nombre de la tecla, puede soltarse antes que la tecla.
#[test]
fn se_suelta_la_misma_que_se_pulso() {
    let mut typing = Typing::default();
    press(&mut typing, "\"", "\"");
    give(&mut typing, "\"");
    let (sent, _) = release(&mut typing, "2");
    assert_eq!(typed(&sent), [(Char('2'), "\"")]);
    assert_eq!(sent[0].mods, tg_vt::Modifiers::NONE);
}

#[test]
fn una_repetida_se_suelta_una_vez() {
    let mut typing = Typing::default();
    for _ in 0..3 {
        press(&mut typing, "up", "");
    }
    assert_eq!(release(&mut typing, "up").0.len(), 1);
    assert_eq!(release(&mut typing, "up").0.len(), 0);
}

#[test]
fn al_perder_el_foco_se_sueltan_todas() {
    let mut typing = Typing::default();
    press(&mut typing, "ctrl-up", "");
    press(&mut typing, "a", "a");
    give(&mut typing, "a");
    press(&mut typing, "b", "b");
    let mut sent = Vec::new();
    typing.release_all(|event| sent.push(event));
    assert_eq!(typed(&sent), [(Key::ArrowUp, ""), (Char('a'), "a")]);
    for event in &sent {
        assert_eq!(event.action, KeyAction::Release);
        assert_eq!(event.mods, tg_vt::Modifiers::NONE);
    }
    typing.release_all(|_| panic!("ya estaban sueltas"));
    // Lo que esperaba la «b» ya no se sabe de quién es.
    assert_eq!(typed(&give(&mut typing, "b")), [(Unidentified, "b")]);
}
