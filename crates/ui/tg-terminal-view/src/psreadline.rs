//! De punta a punta: teclas de GPUI en la vista, el núcleo, ConPTY y el PSReadLine de
//! PowerShell 7, y lo que se lee en la pantalla. Sin ventana.
//!
//! **No lee ni escribe nada de quien ejecuta los tests**: ni su perfil, ni su historial,
//! ni sus cachés, ni sus módulos.

#![cfg(all(windows, target_arch = "x86_64"))]

use std::path::Path;

use gpui::{ClipboardItem, InputHandler, TestAppContext};
use tg_core::{CoreConfig, ProgramExit};

use crate::keys::tests::spanish_key;
use crate::live::{Home, Session};

/// PowerShell sin perfil ni historial, y con un prompt que no depende de la carpeta. Las
/// sugerencias escribirían detrás de lo que se teclea.
fn config(home: &Home) -> CoreConfig {
    const START: &str = "Set-PSReadLineOption -HistorySaveStyle SaveNothing \
                         -PredictionSource None; function prompt { 'listo> ' }";
    let path = std::env::var_os("PATH").unwrap();
    let mut found = std::env::split_paths(&path).map(|folder| folder.join("pwsh.exe"));
    let pwsh = found
        .find(|path| path.is_file())
        .expect("hace falta PowerShell 7: winget install Microsoft.PowerShell");
    let args = ["-NoLogo", "-NoProfile", "-NoExit", "-Command", START];
    let mut config = home.config(Path::new(&pwsh), &args);
    config.env.extend([
        (
            "PSModuleAnalysisCachePath".into(),
            home.dir().join("modulos").into(),
        ),
        // Ni avisa a nadie ni mira en la red si hay otra versión.
        ("POWERSHELL_TELEMETRY_OPTOUT".into(), "1".into()),
        ("POWERSHELL_UPDATECHECK".into(), "Off".into()),
    ]);
    config
}

/// Teclea un texto en un teclado español.
fn type_text(session: &mut Session, text: &str) {
    for ch in text.chars() {
        let typed = ch.to_string();
        session.press(&spanish_key(ch), &typed, &[&typed]);
    }
}

/// Todo en una sola sesión: arrancar PowerShell es lo que más tarda.
#[gpui::test]
fn lo_que_se_teclea_es_lo_que_lee_psreadline(cx: &mut TestAppContext) {
    let home = Home::new();
    let mut session = Session::open(cx, config(&home), home.dir(), (80, 24));
    session.bench.in_root();
    session.until_rows(&["listo>"]);
    // ConPTY pide las teclas como las da Windows.
    let view = &session.bench.view;
    let modes = view.read_with(&session.bench.cx, |view, _| view.frame().modes);
    assert!(modes.win32_input);

    // Letras, signos con Mayús y con AltGr, una tecla muerta y un método de entrada: cada
    // carácter sale una vez, y PowerShell devuelve los mismos.
    type_text(&mut session, "'ñÑç \"&%$ @#|[]{}\\€ ");
    session.press("´", "´", &[]);
    session.press("a", "á", &["á"]);
    // AltGr y 4 es muerta.
    session.press("ctrl-alt-4", "~", &[]);
    session.press("space", "~", &["~"]);
    session.press("ctrl-alt-4", "~", &[]);
    session.press("ctrl-alt-e", "~€", &["~", "€"]);
    session.bench.ime(|ime, window, cx| {
        ime.replace_and_mark_text_in_range(None, "にほん", None, window, cx);
        ime.replace_text_in_range(None, "日本", window, cx);
    });
    type_text(&mut session, "'");
    let written = "ñÑç \"&%$ @#|[]{}\\€ á~~€日本";
    let line = format!("listo> '{written}'");
    session.until_rows(&[&line]);
    session.press("enter", "", &[]);
    session.until_rows(&[&line, written, "listo>"]);

    // Mayús+Intro sigue en otra línea, sin ejecutar.
    type_text(&mut session, "1 +");
    session.press("shift-enter", "", &[]);
    session.until_rows(&["listo> 1 +", ">>"]);
    type_text(&mut session, "2");
    session.press("enter", "", &[]);
    session.until_rows(&["listo> 1 +", ">> 2", "3", "listo>"]);

    // Tab completa, y Escape borra la línea.
    type_text(&mut session, "$PSVersionT");
    session.press("tab", "", &[]);
    session.until_rows(&["3", "listo> $PSVersionTable"]);
    session.press("escape", "", &[]);
    session.until_rows(&["3", "listo>"]);

    // Ctrl+C deja la línea sin ejecutarla.
    type_text(&mut session, "abc");
    session.until_rows(&["3", "listo> abc"]);
    session.press("ctrl-c", "", &[]);
    session.until_rows(&["3", "listo> abc^C", "listo>"]);

    // PSReadLine no pide el pegado entre corchetes: varias líneas pegadas se ejecutan.
    let item = ClipboardItem::new_string("1 + 4\n2 + 4".to_owned());
    session.bench.cx.write_to_clipboard(item);
    session.press("ctrl-v", "", &[]);
    session.until_rows(&["listo> 1 + 4", "5", "listo> 2 + 4"]);
    session.press("enter", "", &[]);
    session.until_rows(&["listo> 2 + 4", "6", "listo>"]);

    type_text(&mut session, "exit 3");
    session.press("enter", "", &[]);
    session.until_ended();
    assert_eq!(session.exit, Some(ProgramExit::Code(3)));
    // Ya no hay a quién escribir.
    assert!(!session.bench.press("enter", "", &[]));
}
