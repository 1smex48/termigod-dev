//! Lo que contesta `vt-suite` a cada carpeta de sesiones.

use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use crate::recorded::{Folder, Recording, SECRET, output, record};

/// Las variables de las que sale la carpeta de serie de las grabaciones.
const HOME_VARS: [&str; 3] = ["LOCALAPPDATA", "XDG_STATE_HOME", "HOME"];

/// Lo que ha dicho `vt-suite`.
struct Ran {
    code: Option<i32>,
    /// Las líneas de las sesiones.
    sessions: Vec<String>,
    /// Lo de la salida de errores.
    errors: String,
}

/// Ejecuta `vt-suite` con esos argumentos y con `home` como carpeta del usuario: la
/// de verdad no la mira ningún test. Las capturas son una inventada, porque con las
/// de verdad no se podría enseñar lo que dice.
///
/// Comprueba siempre que no sale nada de ninguna sesión, ni nada que un terminal
/// obedezca.
#[track_caller]
fn run(home: Option<&Path>, args: &[&OsStr]) -> Ran {
    let captures = Folder::new("capturas");
    captures.write("una.bin", b"hola");
    let mut command = Command::new(env!("CARGO_BIN_EXE_vt-suite"));
    command.arg("--captures").arg(captures.path()).args(args);
    for name in HOME_VARS {
        match home {
            Some(home) => command.env(name, home),
            None => command.env_remove(name),
        };
    }
    let output = command.output().unwrap();
    let [report, errors] =
        [output.stdout, output.stderr].map(|bytes| String::from_utf8(bytes).unwrap());
    for text in [&report, &errors] {
        assert!(!text.to_lowercase().contains("secreto"), "{text}");
        assert!(!text.contains("ñandú"), "{text}");
        let obeyed = |c: char| c.is_control() && c != '\n';
        assert!(!text.contains(obeyed), "{text:?}");
    }
    let sessions = report
        .lines()
        .skip_while(|line| !line.starts_with("libghostty, sesiones: "))
        .take_while(|line| !line.starts_with("vt-suite: "))
        .map(str::to_owned)
        .collect();
    Ran {
        code: output.status.code(),
        sessions,
        errors,
    }
}

/// Lo mismo, pidiendo las sesiones de esa carpeta.
#[track_caller]
fn run_in(folder: &Folder) -> Ran {
    let ran = run(None, &["--sessions".as_ref(), folder.path().as_ref()]);
    assert_eq!(ran.errors, "");
    ran
}

/// Una sesión entera: el principio, lo que escribe el programa, el resumen y el
/// final, cada uno un segundo después del anterior. El sistema en el que se grabó
/// es un texto del archivo, y aquí lo ha puesto alguien con mala idea.
fn session() -> Recording {
    let mut recording = Recording::new(&record(&output()));
    // En una máquina muy cargada puede haber otro antes.
    let last = recording.last_summary();
    let mut at = 0;
    recording.records.retain(|record| {
        at += 1;
        !record.is_summary() || at == last + 1
    });
    assert_eq!(recording.records.len(), 4);
    recording.edit(0, |start| {
        start["Start"]["system"] = json!(format!("{SECRET}\x1b]0;{SECRET}\x07"));
    });
    recording.one_per_second();
    recording
}

/// La cabecera del informe, sin el «FALLA» que lleva si algo va mal.
fn header(folder: &Folder, counts: &str) -> String {
    format!(
        "libghostty, sesiones: {}",
        counts.replace("DIR", &folder.path().display().to_string())
    )
}

#[test]
fn las_que_dan_lo_mismo_pasan_y_lo_demas_de_la_carpeta_no_se_mira() {
    let folder = Folder::new("bien");
    let bytes = session().bytes();
    folder.write("una.tgrec", &bytes);
    folder.write("otra.tgrec", &bytes);
    folder.write("notas.txt", SECRET.as_bytes());
    folder.write("tgrec", SECRET.as_bytes());
    let inside = folder.path().join("dentro");
    fs::create_dir(&inside).unwrap();
    fs::write(inside.join("mala.tgrec"), "no es una grabación").unwrap();
    let ran = run_in(&folder);
    let counts = format!(
        "2 sesiones de DIR, 2 resúmenes, {} bytes, cortadas: 0, con fallos: 0",
        2 * output().len()
    );
    assert_eq!(ran.sessions, [header(&folder, &counts)]);
    assert_eq!(ran.code, Some(0));
}

#[test]
fn sin_la_carpeta_o_sin_ninguna_sesion_falla() {
    let folder = Folder::new("nada");
    folder.write("notas.txt", b"");
    let ran = run_in(&folder);
    let none = "FALLA. No hay ninguna sesión (`*.tgrec`) en DIR";
    assert_eq!(ran.sessions, [header(&folder, none)]);
    assert_eq!(ran.code, Some(1));

    fs::remove_dir_all(folder.path()).unwrap();
    let ran = run_in(&folder);
    assert_eq!(
        ran.sessions,
        [header(&folder, "FALLA. No está la carpeta DIR")]
    );
    assert_eq!(ran.code, Some(1));

    // Que esté y no se pueda leer se dice de otra forma. Un archivo en su sitio lo
    // provoca en los tres sistemas.
    fs::write(folder.path(), b"").unwrap();
    let ran = run_in(&folder);
    let unreadable = header(&folder, "FALLA. no se puede leer DIR: ");
    assert!(
        ran.sessions[0].starts_with(&unreadable),
        "{:?}",
        ran.sessions
    );
    assert_eq!(ran.code, Some(1));
    fs::remove_file(folder.path()).unwrap();
}

/// Dónde graba la app si nadie dice otra cosa, escrito aquí aparte.
fn default_folder(home: &Path) -> PathBuf {
    let parts: &[&str] = if cfg!(windows) {
        &["Termigod", "recordings"]
    } else if cfg!(target_os = "macos") {
        &["Library", "Application Support", "Termigod", "recordings"]
    } else {
        &["termigod", "recordings"]
    };
    home.join(parts.iter().collect::<PathBuf>())
}

#[test]
fn sin_decir_la_carpeta_es_la_de_serie_y_sin_pedirlas_no_se_miran() {
    let home = Folder::new("casa");
    let folder = default_folder(&home.path());
    let ask = |args: &[&str]| {
        let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
        run(Some(&home.path()), &args)
    };
    let ran = ask(&["--sessions"]);
    assert_eq!(
        ran.sessions,
        [format!(
            "libghostty, sesiones: FALLA. No está la carpeta {}",
            folder.display()
        )]
    );
    assert_eq!(ran.code, Some(1));

    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("una.tgrec"), session().bytes()).unwrap();
    let ran = ask(&["--sessions"]);
    assert_eq!(ran.code, Some(0), "{:?}", ran.sessions);
    let found = format!("1 sesiones de {}, 1 resúmenes, ", folder.display());
    assert!(ran.sessions[0].contains(&found), "{:?}", ran.sessions);

    // Lo que va detrás, si empieza por un guion, es otra opción y no la carpeta.
    let ran = ask(&["--sessions", "-n"]);
    assert_eq!(ran.code, Some(2));
    assert!(ran.errors.contains("no se entiende «-n»"), "{}", ran.errors);

    // Una que haría fallar, si se mirara.
    fs::write(folder.join("mala.tgrec"), "no es una grabación").unwrap();
    assert_eq!(ask(&["--sessions"]).code, Some(1));
    let ran = ask(&[]);
    assert_eq!(
        ran.sessions,
        ["libghostty, sesiones: no ejecutado: se piden con --sessions"]
    );
    assert_eq!(ran.code, Some(0));
}

#[test]
fn si_no_se_sabe_cual_es_la_carpeta_de_serie_hay_que_decirla() {
    let ran = run(None, &["--sessions".as_ref()]);
    assert_eq!(ran.code, Some(2));
    assert!(
        ran.errors
            .starts_with("vt-suite: a `--sessions` le falta la carpeta: no se sabe cuál es"),
        "{}",
        ran.errors
    );
}

#[test]
fn una_cortada_vale_hasta_donde_llega_y_se_dice() {
    let folder = Folder::new("cortadas");
    let recording = session();
    let bytes = recording.bytes();
    // Sin el final, que son 26 bytes, o a medias de lo que escribe el programa.
    let (whole, half) = (&bytes[..bytes.len() - 26], &bytes[..bytes.len() / 2]);
    folder.write("a.tgrec", whole);
    folder.write("b.tgrec", half);
    // La de un terminal que se acaba de abrir: no se ha escrito nada.
    folder.write("c.tgrec", b"");
    // Y una que la app está escribiendo ahora mismo.
    let mut options = OpenOptions::new();
    let options = options.write(true).create_new(true);
    let mut writing = options.open(folder.path().join("d.tgrec")).unwrap();
    writing.write_all(whole).unwrap();
    let ran = run_in(&folder);
    drop(writing);

    let len = output().len();
    let counts = format!(
        "4 sesiones de DIR, 2 resúmenes, {} bytes, cortadas: 4, con fallos: 0",
        2 * len
    );
    let line = |name: &str, reached: &str| {
        format!(
            "- sesión «{name}.tgrec»: vale hasta donde llega: la grabación está cortada ({reached})"
        )
    };
    let nothing = "hasta 0.000ns, con 0 bytes; coinciden 0 resúmenes, el último en 0.000ns";
    let checked =
        format!("hasta 2.000s, con {len} bytes; coinciden 1 resúmenes, el último en 2.000s");
    assert_eq!(
        ran.sessions,
        [
            header(&folder, &counts),
            line("a", &checked),
            line("b", nothing),
            line("c", nothing),
            line("d", &checked),
        ]
    );
    assert_eq!(ran.code, Some(0));

    // Si entre todas no hay un solo resumen, no se ha comprobado nada.
    for name in ["a.tgrec", "d.tgrec"] {
        fs::remove_file(folder.path().join(name)).unwrap();
    }
    let ran = run_in(&folder);
    let counts = "FALLA. 2 sesiones de DIR, 0 resúmenes, 0 bytes, cortadas: 2, con fallos: 0";
    assert_eq!(
        ran.sessions,
        [
            header(&folder, counts),
            line("b", nothing),
            line("c", nothing),
            "- ninguna llega a un resumen, así que no se ha comprobado nada".to_owned(),
        ]
    );
    assert_eq!(ran.code, Some(1));
}

#[test]
fn las_que_no_se_pueden_reproducir_fallan_y_las_demas_se_miran_igual() {
    let folder = Folder::new("malas");
    let good = session();
    let bytes = good.bytes();
    let mut damaged = bytes.clone();
    let inside = damaged.len() / 2;
    damaged[inside] ^= 1;
    let mut other = good.clone();
    other.version += 1;
    folder.write("a.tgrec", &damaged);
    folder.write("b.tgrec", &other.bytes());
    folder.write("c.tgrec", format!("{SECRET} {SECRET}").as_bytes());
    fs::create_dir(folder.path().join("d.tgrec")).unwrap();
    folder.write("f.tgrec", &bytes);
    // Lo que no se deja abrir: en Windows, lo que otro tiene para él solo; en los
    // demás, un enlace a algo que ya no está.
    let locked = folder.path().join("e.tgrec");
    #[cfg(windows)]
    let held = {
        folder.write("e.tgrec", &bytes);
        let mut options = OpenOptions::new();
        std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 0);
        options.read(true).open(locked).unwrap()
    };
    #[cfg(unix)]
    std::os::unix::fs::symlink(SECRET, locked).unwrap();
    let ran = run_in(&folder);
    #[cfg(windows)]
    drop(held);

    let counts = format!(
        "FALLA. 6 sesiones de DIR, 1 resúmenes, {} bytes, cortadas: 0, con fallos: 5",
        output().len()
    );
    let nothing = "(hasta 0.000ns, con 0 bytes; coinciden 0 resúmenes, el último en 0.000ns)";
    assert_eq!(
        ran.sessions[..5],
        [
            header(&folder, &counts),
            format!("- sesión «a.tgrec»: la grabación está dañada {nothing}"),
            format!(
                "- sesión «b.tgrec»: es una grabación de la versión {}, y aquí se lee la {} {nothing}",
                other.version, good.version
            ),
            format!("- sesión «c.tgrec»: no es una grabación {nothing}"),
            "- sesión «d.tgrec»: no es un archivo".to_owned(),
        ]
    );
    let [last] = &ran.sessions[5..] else {
        panic!("{:?}", ran.sessions);
    };
    assert!(
        last.starts_with("- sesión «e.tgrec»: no se puede abrir: "),
        "{last}"
    );
    assert_eq!(ran.code, Some(1));
}

#[test]
fn si_algo_no_coincide_se_dice_que_y_cuando() {
    let folder = Folder::new("distintas");
    // Dos resúmenes iguales, para que falle el segundo.
    let mut twice = session();
    let summary = twice.records[2].clone();
    twice.records.insert(2, summary);
    twice.one_per_second();
    let parts = [
        "la pantalla",
        "el cursor",
        "los modos",
        "el título",
        "la numeración de las líneas",
        "los eventos",
        "las respuestas",
    ];
    let change = |count: &mut Value| *count = json!(count.as_u64().unwrap() ^ 1);
    for index in 0..parts.len() {
        let mut changed = twice.clone();
        changed.edit(3, |summary| change(&mut summary["Summary"][index]));
        folder.write(&format!("{index}.tgrec"), &changed.bytes());
    }
    let mut all = twice.clone();
    all.edit(3, |summary| {
        let counts = summary["Summary"].as_array_mut().unwrap();
        counts.iter_mut().for_each(change);
    });
    folder.write("7.tgrec", &all.bytes());

    let ran = run_in(&folder);
    let len = output().len();
    let counts = format!(
        "FALLA. 8 sesiones de DIR, 8 resúmenes, {} bytes, cortadas: 0, con fallos: 8",
        8 * len
    );
    let mut expected = vec![header(&folder, &counts)];
    let all = parts.join(", ");
    for (index, what) in parts.iter().chain([&all.as_str()]).enumerate() {
        expected.push(format!(
            "- sesión «{index}.tgrec»: no coinciden: {what} (hasta 3.000s, con {len} bytes; \
             coinciden 1 resúmenes, el último en 2.000s)"
        ));
    }
    assert_eq!(ran.sessions, expected);
    assert_eq!(ran.code, Some(1));
}

/// Aquí el archivo es válido y sus resúmenes son los que se grabaron: lo distinto es
/// el núcleo, que se construye con lo que dice el principio.
#[test]
fn si_el_nucleo_no_hace_lo_mismo_falla() {
    let folder = Folder::new("otro-nucleo");
    let changes = [
        ("a", "/Start/options/grapheme_clustering", json!(false)),
        ("b", "/Start/options/scrollback_lines", json!(0)),
        ("c", "/Start/theme/colors/foreground/r", json!(200)),
    ];
    for (name, place, value) in changes {
        let mut changed = session();
        changed.edit(0, |start| *start.pointer_mut(place).unwrap() = value);
        folder.write(&format!("{name}.tgrec"), &changed.bytes());
    }
    let ran = run_in(&folder);
    let found: Vec<&str> = ran.sessions[1..]
        .iter()
        .map(|line| line.split(" (").next().unwrap())
        .collect();
    assert_eq!(
        found,
        [
            // La opción es también un modo, el 2027.
            "- sesión «a.tgrec»: no coinciden: la pantalla, los modos",
            "- sesión «b.tgrec»: no coinciden: la numeración de las líneas",
            "- sesión «c.tgrec»: no coinciden: las respuestas",
        ]
    );
    assert_eq!(ran.code, Some(1));
}

/// Lo que diga el nombre lo ha podido elegir otro. Que no salga ningún control lo
/// mira [`run`].
#[test]
fn el_nombre_de_un_archivo_no_le_manda_nada_al_terminal() {
    let folder = Folder::new("nombres");
    // Un control de 8 bits, que vale por `ESC [`, y uno que le da la vuelta al texto.
    folder.write("\u{9b}31m\u{202e}ñ.tgrec", b"");
    let mut expected = vec!["\\x9b31m\\u{202e}ñ.tgrec"];
    if cfg!(unix) {
        folder.write("\x1b]0;hola\x07\n.tgrec", b"");
        expected.insert(0, "ESC]0;hola\\x07\\n.tgrec");
    }
    let ran = run_in(&folder);
    let names: Vec<&str> = ran.sessions[1..=expected.len()]
        .iter()
        .map(|line| {
            let name = line.strip_prefix("- sesión «").unwrap();
            name.split_once('»').unwrap().0
        })
        .collect();
    assert_eq!(names, expected);
}

/// Lo mismo con el de la carpeta, en cada sitio en el que se dice cuál es.
#[test]
fn el_nombre_de_la_carpeta_no_le_manda_nada_al_terminal() {
    let folder = Folder::new("\u{9b}31m\u{202e}ñ");
    let path = folder.path().display().to_string();
    let shown = path
        .replace('\u{9b}', "\\x9b")
        .replace('\u{202e}', "\\u{202e}");
    let says = |before: &str| {
        let ran = run_in(&folder);
        let expected = format!("libghostty, sesiones: FALLA. {before}{shown}");
        assert!(ran.sessions[0].starts_with(&expected), "{:?}", ran.sessions);
        assert_eq!(ran.code, Some(1));
    };
    says("No hay ninguna sesión (`*.tgrec`) en ");
    folder.write("una.tgrec", b"");
    says("1 sesiones de ");
    fs::remove_dir_all(folder.path()).unwrap();
    says("No está la carpeta ");
    fs::write(folder.path(), b"").unwrap();
    says("no se puede leer ");
}
