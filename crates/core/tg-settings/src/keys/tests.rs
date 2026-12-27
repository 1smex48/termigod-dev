use super::*;

fn combo(text: &str) -> KeyCombo {
    text.parse()
        .unwrap_or_else(|error| panic!("{text:?}: {error}"))
}

fn action(text: &str) -> ActionName {
    text.parse().unwrap()
}

#[test]
fn una_combinacion_se_normaliza() {
    for (written, canonical) in [
        ("ctrl+t", "ctrl+t"),
        ("Ctrl+Shift+T", "ctrl+shift+t"),
        ("shift+ctrl+t", "ctrl+shift+t"),
        ("super+shift+alt+ctrl+a", "ctrl+alt+shift+super+a"),
        (" ctrl + t ", "ctrl+t"),
        ("win+e", "super+e"),
        ("cmd+e", "super+e"),
        ("ctrl+Ñ", "ctrl+ñ"),
        ("ctrl+1", "ctrl+1"),
        ("ctrl+-", "ctrl+-"),
        ("ctrl+,", "ctrl+,"),
        ("ctrl+plus", "ctrl+plus"),
        ("alt+space", "alt+space"),
        ("f1", "f1"),
        ("F5", "f5"),
        ("shift+F24", "shift+f24"),
        ("shift+esc", "shift+escape"),
        ("shift+enter", "shift+enter"),
        ("shift+insert", "shift+insert"),
        ("ctrl+PageUp", "ctrl+pageup"),
        ("ctrl+del", "ctrl+delete"),
    ] {
        assert_eq!(combo(written).to_string(), canonical, "{written:?}");
        assert_eq!(combo(canonical), combo(written), "{written:?}");
    }
}

#[test]
fn la_tecla_y_los_modificadores_salen_por_separado() {
    let parsed = combo("Shift+Ctrl+T");
    assert_eq!(parsed.key(), ComboKey::Char('t'));
    assert_eq!(
        parsed.modifiers(),
        ComboModifiers {
            ctrl: true,
            shift: true,
            ..ComboModifiers::default()
        }
    );
    assert_eq!(combo("ctrl+plus").key(), ComboKey::Char('+'));
    assert_eq!(combo("ctrl+space").key(), ComboKey::Char(' '));
    assert_eq!(combo("f12").key(), ComboKey::F(12));
    assert_eq!(combo("ctrl+up").key(), ComboKey::ArrowUp);
}

/// Todas las teclas con nombre van y vuelven por su texto.
#[test]
fn toda_tecla_con_nombre_va_y_vuelve() {
    let ctrl = ComboModifiers {
        ctrl: true,
        ..ComboModifiers::default()
    };
    let named = NAMED_KEYS.iter().copied();
    let function = (1..=24).map(ComboKey::F);
    for key in named.chain(function) {
        let built = KeyCombo::new(ctrl, key).unwrap();
        assert_eq!(combo(&built.to_string()), built, "{key:?}");
    }
}

#[test]
fn una_combinacion_mal_escrita_dice_por_que() {
    for (text, message) in [
        ("", "falta la tecla"),
        ("ctrl", "falta la tecla"),
        ("ctrl+shift", "falta la tecla"),
        ("ctrl+", "la tecla + se escribe `plus`"),
        ("ctrl++", "la tecla + se escribe `plus`"),
        ("+", "la tecla + se escribe `plus`"),
        ("shft+ctrl+t", "no se conoce el modificador `shft`"),
        ("t+ctrl", "no se conoce el modificador `t`"),
        ("ctrl+ctrl+t", "el modificador `ctrl` está repetido"),
        ("win+cmd+t", "el modificador `super` está repetido"),
        ("ctrl+intro", "no se conoce la tecla `intro`"),
        ("ctrl+f0", "no se conoce la tecla `f0`"),
        ("ctrl+f25", "no se conoce la tecla `f25`"),
        ("ctrl+f01", "no se conoce la tecla `f01`"),
        ("ctrl+k ctrl+s", "no se conoce el modificador `k ctrl`"),
        ("t", "sin ctrl, alt o super no se podría escribir"),
        ("shift+t", "sin ctrl, alt o super no se podría escribir"),
        ("space", "sin ctrl, alt o super no se podría escribir"),
        ("enter", "necesita un modificador"),
        ("up", "necesita un modificador"),
    ] {
        let error = text.parse::<KeyCombo>().unwrap_err().to_string();
        assert!(error.contains(message), "{text:?}: {error}");
    }
}

/// Un carácter que no se ve, como los que llegan al pegar desde una web, o un
/// acento suelto: el atajo no funcionaría nunca y en el archivo no se notaría.
/// El error dice su código, porque enseñarlo no diría nada.
#[test]
fn un_caracter_invisible_no_es_una_tecla() {
    let ctrl = ComboModifiers {
        ctrl: true,
        ..ComboModifiers::default()
    };
    for c in [
        '\u{ad}',
        '\u{300}',
        '\u{301}',
        '\u{36f}',
        '\u{61c}',
        '\u{200b}',
        '\u{200d}',
        '\u{200f}',
        '\u{202a}',
        '\u{202e}',
        '\u{2060}',
        '\u{2066}',
        '\u{206f}',
        '\u{3164}',
        '\u{fe0f}',
        '\u{feff}',
        '\u{e0001}',
    ] {
        let error = KeyCombo::new(ctrl, ComboKey::Char(c)).unwrap_err();
        assert_eq!(format!("ctrl+{c}").parse::<KeyCombo>(), Err(error.clone()));
        let code = format!("no se conoce la tecla `U+{:04X}`", u32::from(c));
        assert!(error.to_string().contains(&code), "{error}");
    }
    // Pegado a una tecla que sí vale, se ve que sobra algo.
    let error = "ctrl+t\u{200b}".parse::<KeyCombo>().unwrap_err();
    assert_eq!(error, KeyComboError::UnknownKey("t\u{fffd}".to_owned()));
    // Lo que sí da una tecla: acentos con su propio carácter, y los signos que
    // en otros alfabetos tienen tecla.
    for c in [
        '´', '`', '¨', '^', '~', 'ñ', '€', 'я', 'ا', 'あ', '\u{e48}', '\u{941}',
    ] {
        assert!(KeyCombo::new(ctrl, ComboKey::Char(c)).is_ok(), "{c:?}");
    }
}

/// Un nombre larguísimo o con caracteres de control no sale entero.
#[test]
fn el_error_recorta_lo_que_cita() {
    let long = format!("ctrl+{}", "x".repeat(5_000));
    let error = long.parse::<KeyCombo>().unwrap_err().to_string();
    assert!(error.chars().count() < 250, "{error}");
    let error = "ctrl+a\nb".parse::<KeyCombo>().unwrap_err().to_string();
    assert!(!error.contains('\n'), "{error}");
}

#[test]
fn construir_una_combinacion_pasa_por_las_mismas_reglas() {
    let none = ComboModifiers::default();
    let ctrl = ComboModifiers { ctrl: true, ..none };
    assert!(KeyCombo::new(ctrl, ComboKey::F(0)).is_err());
    assert!(KeyCombo::new(ctrl, ComboKey::F(25)).is_err());
    assert!(KeyCombo::new(ctrl, ComboKey::Char('\n')).is_err());
    assert!(KeyCombo::new(ctrl, ComboKey::Char('\u{a0}')).is_err());
    assert!(KeyCombo::new(none, ComboKey::Char('a')).is_err());
    assert!(KeyCombo::new(none, ComboKey::Enter).is_err());
    assert!(KeyCombo::new(none, ComboKey::F(1)).is_ok());
    // La mayúscula se guarda en minúscula: Mayús se dice con `shift`.
    assert_eq!(
        KeyCombo::new(ctrl, ComboKey::Char('T')).unwrap(),
        combo("ctrl+t")
    );
    // Sin una minúscula de un solo carácter no hay forma única.
    assert!(KeyCombo::new(ctrl, ComboKey::Char('İ')).is_err());
}

#[test]
fn una_accion_es_un_nombre_con_puntos() {
    for name in ["terminal.new", "panel.split_right", "a.b2.c_d"] {
        assert_eq!(action(name).as_str(), name);
        assert_eq!(action(name).to_string(), name);
    }
    let long = format!("a.{}", "b".repeat(ActionName::MAX_LEN));
    for name in [
        "",
        ".",
        "nueva",
        "a.",
        ".a",
        "a..b",
        "A.b",
        "a.B",
        "a b.c",
        "a.b ",
        "1.a",
        "a.2",
        "_a.b",
        "acción.nueva",
        "a-b.c",
        &long,
    ] {
        assert!(name.parse::<ActionName>().is_err(), "{name:?}");
    }
}

#[test]
fn los_atajos_del_usuario_van_sobre_los_de_serie() {
    let defaults = || {
        [
            (combo("ctrl+shift+t"), action("grupo.uno")),
            (combo("ctrl+shift+w"), action("grupo.dos")),
            (combo("f11"), action("grupo.tres")),
        ]
    };
    let user: Keybindings = [
        // Cambia uno, quita otro, añade uno y quita uno que no existe.
        (combo("ctrl+shift+t"), Binding::Action(action("grupo.otra"))),
        (combo("ctrl+shift+w"), Binding::Unbound),
        (combo("alt+1"), Binding::Action(action("grupo.uno"))),
        (combo("alt+9"), Binding::Unbound),
    ]
    .into_iter()
    .collect();
    let merged = user.over_defaults(defaults());
    let expected: BTreeMap<_, _> = [
        (combo("ctrl+shift+t"), action("grupo.otra")),
        (combo("f11"), action("grupo.tres")),
        (combo("alt+1"), action("grupo.uno")),
    ]
    .into();
    assert_eq!(merged, expected);

    assert_eq!(
        Keybindings::default().over_defaults(defaults()),
        defaults().into()
    );
}
