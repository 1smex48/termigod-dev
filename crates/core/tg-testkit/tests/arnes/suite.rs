//! La batería de `vt-suite` con el juguete: qué escribe y cuándo da por malo
//! un backend. El juguete no sabe hacer todo el corpus, así que nunca pasa
//! entera; con libghostty la ejecuta el binario (`tests/vt_suite.rs`).

use std::cell::RefCell;
use std::collections::HashSet;
use std::fs;
use std::io;
use std::rc::Rc;

use tg_testkit::{
    CORPUS_INPUT, CORPUS_OPTIONS, Captures, ReplayEnd, Replayed, Sessions, SuiteBackend, cases,
    input_tables, run_suite,
};
use tg_vt::{GridSize, TerminalBackend};

use crate::support::TempDir;
use crate::toy::{Flaw, flawed, toy};

/// Pasa la batería a un backend y devuelve si pasó y lo que escribió.
fn run<F>(mut new_backend: F, captures: &Captures) -> (bool, String)
where
    F: FnMut(GridSize) -> tg_vt::Result<Box<dyn TerminalBackend>> + 'static,
{
    let backend = SuiteBackend {
        name: "juguete",
        new_backend: Box::new(move |size, _options, _input| new_backend(size)),
        known: &[],
    };
    run_all(&mut [backend], captures)
}

/// Una carpeta con una captura inventada, y la opción que pide pasarla.
fn one_capture() -> (TempDir, Captures) {
    let dir = TempDir::new("suite");
    fs::write(dir.path().join("inventada.bin"), "hola\r\n").unwrap();
    let captures = Captures::Required(dir.path().to_path_buf());
    (dir, captures)
}

fn run_all(backends: &mut [SuiteBackend], captures: &Captures) -> (bool, String) {
    run_with(backends, captures, None)
}

fn run_with(
    backends: &mut [SuiteBackend],
    captures: &Captures,
    sessions: Option<&mut Sessions>,
) -> (bool, String) {
    let mut out = Vec::new();
    let passed = run_suite(backends, captures, sessions, &mut out).unwrap();
    (passed, String::from_utf8(out).unwrap())
}

#[test]
fn un_backend_que_se_equivoca_falla_y_se_dice_en_que() {
    let dir = TempDir::new("suite");
    let captures = Captures::IfPresent(dir.path().to_path_buf());
    let (_, right) = run(toy, &captures);
    let right: HashSet<&str> = right.lines().collect();
    let (passed, wrong) = run(flawed(Flaw::MissingEvent), &captures);
    assert!(!passed);
    // Lo que dice de más frente al juguete sin ese fallo.
    let more: Vec<&str> = wrong
        .lines()
        .filter(|line| line.starts_with('-') && !right.contains(line))
        .collect();
    assert_eq!(more.len(), 2, "{more:#?}");
    assert_eq!(
        more[0],
        "- caso «campana»: no se cumple «evento Bell»; salió []"
    );
    assert!(
        more[1].starts_with("- caso «campana», comparado con ")
            && more[1].contains("paso «0: feed ")
            && more[1].ends_with("evento 0: se esperaba Bell y salió ninguno"),
        "{}",
        more[1]
    );
    assert!(
        wrong.ends_with("vt-suite: FALLA: juguete, corpus; juguete, teclas y ratón\n"),
        "{wrong}"
    );
}

#[test]
fn sin_capturas_se_dice_y_no_cuenta_como_fallo_salvo_que_se_pidan() {
    let dir = TempDir::new("suite");
    // Un control de 8 bits, que vale por `ESC [`, y uno que le da la vuelta al texto.
    // El nombre lo ha podido elegir otro, y no le tiene que mandar nada al terminal.
    let path = dir.path().join("no-\u{9b}31m\u{202e}existe");
    let shown = dir.path().join("no-\\x9b31m\\u{202e}existe");
    let shown = shown.display();
    let said = |text: &str| {
        let mut lines = text.lines();
        let line = lines.find(|line| line.starts_with("juguete, capturas: "));
        line.unwrap().to_owned()
    };
    let (_, text) = run(toy, &Captures::IfPresent(path.clone()));
    let line = format!("juguete, capturas: no ejecutado: no hay capturas en {shown}");
    assert_eq!(said(&text), line);
    assert!(!last_line(&text).contains("capturas"), "{text}");

    let (_, text) = run(toy, &Captures::Required(path));
    let line = format!("juguete, capturas: FALLA. No hay capturas en {shown}");
    assert_eq!(said(&text), line);
    assert!(last_line(&text).contains("capturas"), "{text}");
}

fn last_line(text: &str) -> &str {
    text.lines().last().unwrap()
}

#[test]
fn cada_parte_crea_sus_backends_con_su_tamano_sus_opciones_y_su_regla() {
    let created = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&created);
    let backend = SuiteBackend {
        name: "juguete",
        new_backend: Box::new(move |size, options, input| {
            seen.borrow_mut().push((size, options, input));
            toy(size)
        }),
        known: &[],
    };
    let (_dir, captures) = one_capture();
    run_all(&mut [backend], &captures);

    let grid = |(cols, rows)| GridSize::new(cols, rows).unwrap();
    // Un backend por caso del corpus y uno por tabla, en orden.
    let mut expected: Vec<_> = cases()
        .iter()
        .map(|case| (grid(case.size), CORPUS_OPTIONS, CORPUS_INPUT))
        .collect();
    for table in input_tables() {
        expected.push((grid(table.case.size), CORPUS_OPTIONS, table.config));
    }
    let created = created.borrow();
    let (before, captures) = created.split_at(expected.len());
    assert_eq!(before, expected);
    // Los demás son de la captura, con la rejilla en la que grabó S4. Una
    // captura solo se compara consigo misma: con otra pasaría igual, sin probar
    // lo que se grabó.
    assert!(!captures.is_empty());
    for found in captures {
        assert_eq!(*found, (grid((120, 30)), CORPUS_OPTIONS, CORPUS_INPUT));
    }
}

#[test]
fn pasa_por_todos_los_backends_y_dice_de_cual_es_cada_parte() {
    let mut backends = ["uno", "otro"].map(|name| SuiteBackend {
        name,
        new_backend: Box::new(|size, _options, _input| toy(size)),
        known: &[],
    });
    let (_dir, captures) = one_capture();
    let (passed, text) = run_all(&mut backends, &captures);
    assert!(!passed);
    let sections: Vec<&str> = text
        .lines()
        .filter(|line| line.starts_with("uno, ") || line.starts_with("otro, "))
        .filter_map(|line| line.split(':').next())
        .collect();
    assert_eq!(
        sections,
        [
            "uno, corpus",
            "uno, teclas y ratón",
            "uno, capturas",
            "uno, sesiones",
            "otro, corpus",
            "otro, teclas y ratón",
            "otro, capturas",
            "otro, sesiones",
        ]
    );
    assert_eq!(
        last_line(&text),
        "vt-suite: FALLA: uno, corpus; uno, teclas y ratón; otro, corpus; otro, teclas y ratón"
    );
}

/// Qué se dice de cada sesión lo miran los tests de `src/sessions.rs`, y con las de
/// verdad, los de `tests/sessions`.
#[test]
fn las_sesiones_que_se_piden_pasan_por_todos_los_backends() {
    let dir = TempDir::new("suite");
    fs::write(dir.path().join("inventada.tgrec"), "").unwrap();
    let created = Rc::new(RefCell::new(Vec::new()));
    let mut backends = ["uno", "otro"].map(|name| {
        let created = Rc::clone(&created);
        SuiteBackend {
            name,
            new_backend: Box::new(move |size, _options, _input| {
                created.borrow_mut().push((name, size));
                toy(size)
            }),
            known: &[],
        }
    });
    let size = GridSize::new(7, 3).unwrap();
    let mut turn = 0;
    let mut sessions = Sessions {
        dir: dir.path().to_path_buf(),
        extension: "tgrec",
        replay: Box::new(move |_, new_backend| {
            new_backend(size, CORPUS_OPTIONS, CORPUS_INPUT).unwrap();
            turn += 1;
            Replayed {
                summaries: 1,
                bytes: 0,
                end: match turn {
                    1 => ReplayEnd::Complete,
                    _ => ReplayEnd::Failed("no da lo mismo".to_owned()),
                },
            }
        }),
    };
    let (_dir, captures) = one_capture();
    let (_, text) = run_with(&mut backends, &captures, Some(&mut sessions));
    assert!(text.contains("\nuno, sesiones: 1 sesiones de "), "{text}");
    assert!(
        text.contains("\notro, sesiones: FALLA. 1 sesiones de "),
        "{text}"
    );
    assert!(
        last_line(&text).ends_with("otro, teclas y ratón; otro, sesiones"),
        "{text}"
    );
    let created = created.borrow();
    let in_sessions: Vec<_> = created.iter().filter(|(_, found)| *found == size).collect();
    assert_eq!(in_sessions, [&("uno", size), &("otro", size)]);
}

#[test]
fn sin_ningun_backend_se_dice_y_no_pasa() {
    let captures = Captures::IfPresent(tg_testkit::default_captures_dir());
    let (passed, text) = run_all(&mut [], &captures);
    assert!(!passed);
    assert!(
        text.starts_with("vt-suite: FALLA: no hay ningún backend de terminal para este sistema"),
        "{text}"
    );
    assert_eq!(text.lines().count(), 1, "{text}");
}

#[test]
fn si_no_se_puede_escribir_el_informe_es_un_error() {
    struct Closed;
    impl io::Write for Closed {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let captures = Captures::IfPresent(tg_testkit::default_captures_dir());
    assert!(run_suite(&mut [], &captures, None, &mut Closed).is_err());
}
