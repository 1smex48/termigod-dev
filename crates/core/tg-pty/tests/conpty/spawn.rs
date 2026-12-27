//! Qué se lanza: la línea, el entorno, la carpeta y lo que no se puede lanzar.

use std::ffi::OsString;
use std::fs;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use tg_pty::{CommandSpec, GridSize, PtySystem};
use tg_testkit::fake_agent::{self, LIFETIME_VAR, Order, Report};
use windows_sys::Win32::System::Environment::GetCommandLineW;

use crate::support::{
    LIMIT, Session, in_own_process, is_part, part_spec, processes, say, spec, spec_of, system,
};

/// Un texto de Windows en ASCII, para que quepa cualquiera en un aviso.
fn units(text: impl AsRef<std::ffi::OsStr>) -> String {
    let units: Vec<_> = text.as_ref().encode_wide().collect();
    format!("{units:04x?}").replace(", ", "")
}

fn own_line() -> OsString {
    // SAFETY: Windows da la línea de este proceso, acabada en cero, que vive
    // tanto como él.
    unsafe {
        let line = GetCommandLineW();
        let len = (0..).take_while(|&index| *line.add(index) != 0).count();
        OsString::from_wide(std::slice::from_raw_parts(line, len))
    }
}

#[test]
fn cada_argumento_llega_igual() {
    const TEST: &str = "spawn::cada_argumento_llega_igual";
    const ARGS: [&str; 12] = [
        "llano",
        "",
        "con espacio",
        "\tcon\ttabuladores\t",
        "dos\nlíneas",
        r#"di "hola""#,
        r#"""#,
        r"C:\con espacio\",
        r#"C:\con "comillas\"#,
        r#"\\"\\\""#,
        "%PATH% ^& | < > !",
        "ñandú 🙂",
    ];
    if is_part(TEST, "dentro") {
        let args = std::env::args_os().skip_while(|arg| arg != "--").skip(1);
        args.enumerate()
            .for_each(|(index, arg)| say(&index.to_string(), units(arg)));
        return say("fin", "");
    }
    let session = Session::open(part_spec(TEST, "dentro", &ARGS)).unwrap();
    for (index, arg) in ARGS.iter().enumerate() {
        let got = String::from_utf8(session.said(&index.to_string())).unwrap();
        assert_eq!(got, units(arg), "{arg}");
    }
}

#[test]
fn una_linea_ya_montada_llega_igual() {
    const TEST: &str = "spawn::una_linea_ya_montada_llega_igual";
    if is_part(TEST, "dentro") {
        return say("línea", units(own_line()));
    }
    let mut spec = part_spec(TEST, "dentro", &[]);
    let line = format!(
        r#"otro-nombre   {TEST} --exact "--nocapture" --test-threads=1 -- /d /c ""C:\a b\x" "y"" \"#
    );
    spec.command = CommandSpec::Line {
        program: std::env::current_exe().unwrap(),
        line: line.clone().into(),
    };
    let session = Session::open(spec).unwrap();
    let got = String::from_utf8(session.said("línea")).unwrap();
    assert_eq!(got, units(line));
}

/// Lo que dice `fake-agent` de cada variable de `names`.
fn variables(names: &[&str], env: &[(&str, &str)]) -> Vec<Option<String>> {
    let orders: Vec<_> = names
        .iter()
        .map(|name| Order::Env((*name).to_owned()))
        .collect();
    let mut session = Session::start_with(orders, |spec| {
        spec.env = env
            .iter()
            .map(|(name, value)| (name.into(), value.into()))
            .collect();
    });
    assert_eq!(session.finish(), Some(0));
    let reports = session.reports().into_iter();
    let found: Vec<_> = reports
        .map(|report| match report {
            Report::Env { value, .. } => value.map(|value| String::from_utf8(value).unwrap()),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(found.len(), names.len());
    found
}

#[test]
fn el_entorno_es_el_que_se_da_y_nada_mas() {
    // Este proceso tiene `Path`, y `TEMP` y `OS` están en el registro: con el
    // entorno mezclado se verían.
    assert!(std::env::var_os("PATH").is_some());
    let names = ["TG_UNA", "TG_VACIA", "PATH", "TEMP", "OS", "ComSpec"];
    let env = [
        ("TG_VACIA", ""),
        ("tg_una", "la de antes"),
        ("TG_UNA", r"a=b; ñ 🙂 C:\x y\"),
        (LIFETIME_VAR, "60000"),
    ];
    let expected = [Some(r"a=b; ñ 🙂 C:\x y\"), Some(""), None, None, None, None];
    assert_eq!(
        variables(&names, &env),
        expected.map(|value| value.map(str::to_owned))
    );
    // Uno vacío no es «el de este proceso».
    assert_eq!(variables(&["PATH", "TEMP"], &[]), [None, None]);
}

#[test]
fn el_programa_y_su_carpeta_pueden_llevar_espacios_y_tildes() {
    let (mut spec, file) = spec_of([Order::Cwd, Order::Exit(4)]);
    let dir = file.dir().join("mi carpeta (ñandú) & más");
    fs::create_dir(&dir).unwrap();
    let CommandSpec::Args { program, args } = &mut spec.command else {
        panic!();
    };
    let copy = dir.join("un programa.exe");
    fs::copy(&*program, &copy).unwrap();
    program.clone_from(&copy);
    args[0] = file.path().into();
    spec.cwd.clone_from(&dir);
    spec.size = GridSize::new(400, 24).unwrap();
    let mut session = Session::open(spec).unwrap();
    session.file = Some(file);
    assert_eq!(session.finish(), Some(4));
    let expected = Report::Cwd(dir.as_os_str().as_encoded_bytes().into());
    assert_eq!(session.reports(), [expected]);
}

#[test]
fn lo_que_no_se_puede_lanzar_es_un_error_y_no_deja_nada() {
    const TEST: &str = "spawn::lo_que_no_se_puede_lanzar_es_un_error_y_no_deja_nada";
    in_own_process(TEST, 0, |dir| {
        let agent = fake_agent::path().unwrap();
        let missing = dir.join("no-esta.exe");
        for (program, cwd, cols, what, code) in [
            (&*missing, dir, 80, "no se puede ejecutar «", Some(2)),
            // Una carpeta no es un programa.
            (dir, dir, 80, "no se puede ejecutar «", Some(5)),
            (&agent, &missing, 80, "usar la carpeta «", Some(267)),
            (&agent, dir, 32_768, "se piden 32768x24", None),
            (Path::new("a.exe"), dir, 80, "completa del programa", None),
            (&agent, Path::new("."), 80, "completa de la carpeta", None),
            (&dir.join("a.cmd"), dir, 80, "la línea ya montada", None),
        ] {
            let mut spec = spec(CommandSpec::Args {
                program: program.into(),
                args: vec!["--hang".into()],
            });
            spec.cwd = cwd.into();
            spec.size = GridSize::new(cols, 24).unwrap();
            let error = system().spawn(spec).err().unwrap();
            assert!(error.detail().contains(what), "{what}: {error}");
            assert_eq!(error.os_error(), code, "{error}");
            assert_eq!(error.operation(), "lanzar el programa");
        }
        // Los anfitriones que llegaron a abrirse tardan un momento en irse.
        let start = Instant::now();
        loop {
            let me = std::process::id();
            let left: Vec<_> = processes()
                .into_iter()
                .filter(|process| process.parent == me)
                .collect();
            if left.is_empty() {
                break;
            }
            assert!(start.elapsed() < LIMIT, "{left:?}");
            thread::sleep(Duration::from_millis(5));
        }
    });
}
