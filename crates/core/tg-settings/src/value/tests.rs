use super::*;

#[test]
fn el_tamano_de_fuente_va_de_6_a_72() {
    for size in [6.0, 6.5, 13.5, 14.0, 14.1, 72.0] {
        assert_eq!(FontSize::new(size).unwrap().get(), size as f32, "{size}");
    }
    for size in [
        0.0,
        -1.0,
        5.999,
        72.001,
        10_000.0,
        1e300,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
    ] {
        assert!(FontSize::new(size).is_err(), "{size}");
    }
    assert_eq!(
        FontSize::new(0.0).unwrap_err().to_string(),
        "el valor tiene que ser un número de 6 a 72"
    );
}

#[test]
fn el_contraste_minimo_va_de_1_a_21() {
    for ratio in [1.0, 3.0, 4.5, 7.0, 21.0] {
        assert_eq!(MinContrast::new(ratio).unwrap().get(), ratio as f32);
    }
    for ratio in [0.0, -4.5, 0.999, 21.001, f64::NAN, f64::INFINITY] {
        assert!(MinContrast::new(ratio).is_err(), "{ratio}");
    }
    assert!(MinContrast::new(1.0).unwrap().is_off());
    assert!(!MinContrast::default().is_off());
    assert!(!MinContrast::new(1.1).unwrap().is_off());
}

#[test]
fn las_lineas_de_historial_van_de_0_a_100_000() {
    for lines in [0, 1, 10_000, 100_000] {
        assert_eq!(
            ScrollbackLines::new(lines).unwrap().get(),
            usize::try_from(lines).unwrap()
        );
    }
    for lines in [-1, 100_001, i64::MIN, i64::MAX] {
        assert!(ScrollbackLines::new(lines).is_err(), "{lines}");
    }
}

#[test]
fn la_familia_de_la_fuente_no_puede_estar_vacia_ni_llevar_controles() {
    assert_eq!(FontFamily::new("Lilex").unwrap().as_str(), "Lilex");
    assert_eq!(
        FontFamily::new("  Cascadia Mono ").unwrap().as_str(),
        "Cascadia Mono"
    );
    for family in ["", "   ", "Li\nlex", "Li\u{0}lex"] {
        assert!(FontFamily::new(family).is_err(), "{family:?}");
    }
}

#[test]
fn el_shell_es_un_nombre_o_una_ruta_absoluta() {
    let absolute = if cfg!(windows) {
        r"C:\Program Files\PowerShell\7\pwsh.exe"
    } else {
        "/usr/bin/fish"
    };
    for program in ["pwsh", "pwsh.exe", "bash", absolute] {
        let shell = ShellCommand::new(program, vec!["-l".to_owned()]).unwrap();
        assert_eq!(shell.program(), program);
        assert_eq!(shell.args(), ["-l"]);
    }
    // Una ruta relativa dependería de la carpeta desde la que se abre la app.
    for program in [
        "",
        " ",
        ".",
        "..",
        "./pwsh",
        "bin/bash",
        "bash/",
        r"bin\pwsh.exe",
        // Lo que queda de "C:\temp\pwsh.exe" y de "\tool" entre comillas
        // dobles.
        "C:\temp\\pwsh.exe",
        "\tool",
        "pwsh\u{0}",
        // Carpetas: no acaban en el nombre de un programa.
        "/",
        "/usr/bin/",
        "/usr/bin/..",
        r"C:\",
        r"C:\bin\",
        r"C:\bin\..",
    ] {
        assert!(
            ShellCommand::new(program, Vec::new()).is_err(),
            "{program:?}"
        );
    }
    assert!(ShellCommand::new("bash", vec!["con\u{0}nulo".to_owned()]).is_err());
    // Un argumento puede llevar saltos de línea o estar vacío.
    assert!(ShellCommand::new("bash", vec!["a\nb".to_owned(), String::new()]).is_ok());
}

/// Un espacio de más a los lados no se ve en el archivo, y con él el programa
/// no se encontraría.
#[test]
fn al_shell_se_le_quitan_los_espacios_de_los_lados() {
    let shell = ShellCommand::new("  pwsh ", vec![" -l ".to_owned()]).unwrap();
    assert_eq!(shell.program(), "pwsh");
    // Los argumentos van tal cual.
    assert_eq!(shell.args(), [" -l "]);
}

/// Lo que ningún archivo de Windows puede llevar en su nombre. En los demás
/// sistemas sí puede.
#[test]
fn en_windows_un_nombre_no_lleva_caracteres_prohibidos() {
    for c in ['<', '>', '"', '|', '?', '*', ':'] {
        let name = format!("pw{c}sh");
        assert_eq!(
            ShellCommand::new(&name, Vec::new()).is_ok(),
            !cfg!(windows),
            "{name}"
        );
        let base = if cfg!(windows) { r"C:\" } else { "/" };
        for path in [format!("{base}{name}"), format!("{base}{name}/x")] {
            assert_eq!(ShellCommand::new(&path, Vec::new()).is_ok(), !cfg!(windows));
            assert_eq!(AbsolutePath::new(&path).is_ok(), !cfg!(windows), "{path}");
        }
    }
}

#[cfg(windows)]
#[test]
fn en_windows_una_ruta_sin_unidad_o_sin_raiz_no_es_absoluta() {
    for program in ["C:pwsh.exe", r"\pwsh.exe", "/usr/bin/bash"] {
        assert!(ShellCommand::new(program, Vec::new()).is_err(), "{program}");
        assert!(AbsolutePath::new(program).is_err(), "{program}");
    }
    // El `?` del principio no es de ningún nombre. Y una carpeta sí puede ser la
    // raíz de una unidad.
    for path in [r"\\servidor\sesiones", r"\\?\C:\sesiones", r"D:\"] {
        assert!(AbsolutePath::new(path).is_ok(), "{path}");
    }
    assert!(ShellCommand::new(r"\\?\C:\bin\pwsh.exe", Vec::new()).is_ok());
}

#[test]
fn la_carpeta_tiene_que_ser_una_ruta_absoluta() {
    let absolute = if cfg!(windows) {
        r"D:\sesiones"
    } else {
        "/var/tmp/sesiones"
    };
    assert_eq!(
        AbsolutePath::new(absolute).unwrap().as_path(),
        std::path::Path::new(absolute)
    );
    // Las de los tabuladores son lo que queda de "D:\temp" y de "D:\\a\temp"
    // entre comillas dobles; la última, lo mismo en Unix.
    for path in [
        "",
        "sesiones",
        "./sesiones",
        "~/sesiones",
        "D:\temp",
        "D:\\a\temp",
        "/a\temp",
    ] {
        assert!(AbsolutePath::new(path).is_err(), "{path:?}");
    }
}

/// Donde se crean carpetas de trabajo no vale subir: con un enlace por el camino, `..` no es la
/// carpeta de arriba. En lo demás, sí.
#[test]
fn solo_la_carpeta_de_las_tareas_no_puede_subir() {
    let absolute = if cfg!(windows) { r"D:\wt" } else { "/var/wt" };
    for up in ["/..", "/../otra", "/a/../b"] {
        let path = format!("{absolute}{up}");
        assert!(AbsolutePath::new(&path).is_ok(), "{path}");
        assert!(AbsolutePath::without_parents(&path).is_err(), "{path}");
    }
    for path in [absolute.to_owned(), format!("{absolute}/..a")] {
        let found = AbsolutePath::without_parents(&path).unwrap();
        assert_eq!(found, AbsolutePath::new(&path).unwrap());
    }
    assert!(AbsolutePath::without_parents("wt").is_err());
}

/// Entera y en una línea: `cmd` se queda con lo que haya hasta el salto de línea.
#[test]
fn una_orden_de_preparacion_es_una_linea() {
    let command = PrepareCommand::new("  npm ci && npm run build ").unwrap();
    assert_eq!(command.as_str(), "npm ci && npm run build");
    for wrong in ["", " ", "a\nb", "a\r\nb", "\u{0}", "C:\tools\\x.cmd", "a\n"] {
        assert!(PrepareCommand::new(wrong).is_err(), "{wrong:?}");
    }
}

#[test]
fn los_valores_de_serie() {
    assert_eq!(FontFamily::default().as_str(), "Lilex");
    assert_eq!(FontSize::default().get(), 14.0);
    assert_eq!(MinContrast::default().get(), 4.5);
    assert_eq!(ScrollbackLines::default().get(), 10_000);
    // Los de serie cumplen sus propias reglas.
    assert!(FontFamily::new(FontFamily::default().as_str()).is_ok());
    assert!(FontSize::new(f64::from(FontSize::default().get())).is_ok());
    assert!(MinContrast::new(f64::from(MinContrast::default().get())).is_ok());
}

#[test]
fn se_escriben_como_en_el_archivo() {
    assert_eq!(FontFamily::default().to_string(), "\"Lilex\"");
    assert_eq!(FontSize::default().to_string(), "14");
    assert_eq!(FontSize::new(13.5).unwrap().to_string(), "13.5");
    assert_eq!(MinContrast::default().to_string(), "4.5");
    assert_eq!(ScrollbackLines::default().to_string(), "10000");
}
