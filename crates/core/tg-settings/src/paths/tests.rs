use super::*;

/// Un entorno inventado: los tests no leen el de verdad.
fn env<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
    move |name| {
        vars.iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| OsString::from(value))
    }
}

/// Une carpetas con el separador del sistema en el que corre el test.
fn joined(base: &str, rest: &[&str]) -> PathBuf {
    let mut path = PathBuf::from(base);
    path.extend(rest);
    path
}

#[test]
fn en_windows_sale_de_appdata() {
    let vars = env(&[
        ("APPDATA", r"C:\Users\yo\AppData\Roaming"),
        ("LOCALAPPDATA", r"C:\Users\yo\AppData\Local"),
        ("HOME", "/c/Users/yo"),
        ("XDG_CONFIG_HOME", "/c/otra"),
    ]);
    assert_eq!(
        settings_file(Os::Windows, &vars),
        Ok(joined(
            r"C:\Users\yo\AppData\Roaming",
            &["Termigod", "settings.toml"]
        ))
    );
    assert_eq!(
        recordings_dir(Os::Windows, &vars),
        Ok(joined(
            r"C:\Users\yo\AppData\Local",
            &["Termigod", "recordings"]
        ))
    );
    // Una carpeta de usuario en la red, y una con las barras de Unix.
    for folder in [r"\\servidor\yo", "C:/datos"] {
        assert!(settings_file(Os::Windows, env(&[("APPDATA", folder)])).is_ok());
    }
}

#[test]
fn en_linux_manda_xdg_y_si_no_home() {
    let home = ("HOME", "/home/yo");
    let xdg = [
        home,
        ("XDG_CONFIG_HOME", "/home/yo/conf"),
        ("XDG_STATE_HOME", "/home/yo/estado"),
    ];
    assert_eq!(
        settings_file(Os::Linux, env(&xdg)),
        Ok(joined("/home/yo/conf", &["termigod", "settings.toml"]))
    );
    assert_eq!(
        recordings_dir(Os::Linux, env(&xdg)),
        Ok(joined("/home/yo/estado", &["termigod", "recordings"]))
    );
    // La norma de XDG manda no hacer caso de una ruta relativa.
    for vars in [
        vec![home],
        vec![home, ("XDG_CONFIG_HOME", ""), ("XDG_STATE_HOME", "")],
        vec![home, ("XDG_CONFIG_HOME", "conf"), ("XDG_STATE_HOME", "./e")],
    ] {
        assert_eq!(
            settings_file(Os::Linux, env(&vars)),
            Ok(joined(
                "/home/yo",
                &[".config", "termigod", "settings.toml"]
            )),
            "{vars:?}"
        );
        assert_eq!(
            recordings_dir(Os::Linux, env(&vars)),
            Ok(joined(
                "/home/yo",
                &[".local", "state", "termigod", "recordings"]
            )),
            "{vars:?}"
        );
    }
}

/// En macOS no se mira XDG: una app abierta desde el Finder no recibe las
/// variables del shell, y la ruta dependería de cómo se abre.
#[test]
fn en_macos_la_configuracion_va_en_config_y_no_mira_xdg() {
    let vars = env(&[
        ("HOME", "/Users/yo"),
        ("XDG_CONFIG_HOME", "/Users/yo/conf"),
        ("XDG_STATE_HOME", "/Users/yo/estado"),
    ]);
    assert_eq!(
        settings_file(Os::MacOs, &vars),
        Ok(joined(
            "/Users/yo",
            &[".config", "termigod", "settings.toml"]
        ))
    );
    assert_eq!(
        recordings_dir(Os::MacOs, &vars),
        Ok(joined(
            "/Users/yo",
            &["Library", "Application Support", "Termigod", "recordings"]
        ))
    );
}

/// Sin variables, o con una ruta que no es absoluta, un error que dice cuál
/// falta: nunca la carpeta actual.
#[test]
fn sin_variables_es_un_error_que_dice_cual_falta() {
    type Finder = fn(Os, &[(&str, &str)]) -> Result<PathBuf, MissingFolder>;
    let settings: Finder = |os, vars| settings_file(os, env(vars));
    let recordings: Finder = |os, vars| recordings_dir(os, env(vars));
    for (os, find, vars, name) in [
        (Os::Windows, settings, &[][..], "APPDATA"),
        (Os::Windows, settings, &[("APPDATA", "")], "APPDATA"),
        (Os::Windows, settings, &[("APPDATA", "datos")], "APPDATA"),
        (Os::Windows, settings, &[("APPDATA", "/datos")], "APPDATA"),
        (Os::Windows, settings, &[("APPDATA", r"\datos")], "APPDATA"),
        (Os::Windows, settings, &[("APPDATA", "C:datos")], "APPDATA"),
        (
            Os::Windows,
            settings,
            &[("APPDATA", r"1:\datos")],
            "APPDATA",
        ),
        (
            Os::Windows,
            recordings,
            &[("APPDATA", r"C:\a")],
            "LOCALAPPDATA",
        ),
        (Os::Linux, settings, &[], "HOME"),
        (Os::Linux, settings, &[("HOME", "yo")], "HOME"),
        (Os::Linux, recordings, &[("XDG_STATE_HOME", "e")], "HOME"),
        (Os::MacOs, settings, &[("XDG_CONFIG_HOME", "/a")], "HOME"),
        (Os::MacOs, recordings, &[("HOME", "")], "HOME"),
    ] {
        let error = find(os, vars).unwrap_err();
        assert_eq!(error.variable(), name, "{os:?} {vars:?}");
        assert!(error.to_string().contains(&format!("`{name}`")), "{error}");
    }
}

#[test]
fn el_sistema_actual_es_el_de_la_compilacion() {
    let expected = if cfg!(windows) {
        Os::Windows
    } else if cfg!(target_os = "macos") {
        Os::MacOs
    } else {
        Os::Linux
    };
    assert_eq!(Os::current(), expected);
}
