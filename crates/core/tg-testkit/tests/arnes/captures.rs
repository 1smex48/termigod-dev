//! Las capturas de sesiones reales, con capturas inventadas: qué pasa si no
//! están, qué fallos se encuentran y, sobre todo, que ningún fallo enseña nada
//! de lo que hay dentro. Las inventadas llevan [`SECRET`] en todo lo que dan:
//! el título, el texto, los eventos y, con los backends rotos de aquí, las
//! respuestas y los errores.

use std::fs;
use std::process::Command;
use std::time::Instant;

use tg_testkit::{CapturesSummary, default_captures_dir, verify_captures};
use tg_vt::{
    CellPixels, ColorScheme, Frame, GridSize, InputEvent, LineBounds, LineRange, SnapshotKind,
    TermEvent, TerminalBackend,
};

use crate::support::TempDir;
use crate::toy::{Flaw, flawed, toy};

/// Lo que no puede salir nunca.
const SECRET: &str = "SECRETO";

/// Una captura con título, texto con caracteres de varios bytes, un aviso,
/// una consulta y más de una pantalla.
fn invented() -> Vec<u8> {
    let mut text = format!("\x1b]0;{SECRET} título\x07\x1b]9;{SECRET} aviso\x07\x1b[6n");
    for line in 0..40 {
        text.push_str(&format!("{SECRET} ñandú 漢字 {line}\r\n"));
    }
    // Sin salto al final: la última fila no se queda en blanco.
    text.push_str(SECRET);
    text.into_bytes()
}

/// Una carpeta con una captura inventada, `inventada.bin`.
fn folder() -> TempDir {
    let dir = TempDir::new("capturas");
    fs::write(dir.path().join("inventada.bin"), invented()).unwrap();
    dir
}

/// De qué forma se rompe un [`Broken`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Break {
    /// `feed` da un error con los bytes que recibió.
    FeedError,
    /// `snapshot` da un error con el texto de la pantalla.
    SnapshotError,
    /// `feed` entra en pánico con los bytes que recibió.
    Panic,
    /// Contesta en cada `feed`, así que las respuestas dependen de los trozos.
    ReplyPerFeed,
    /// Contesta solo en el `feed` número 100: solo pasa byte a byte.
    ReplyAtFeed100,
    /// Avisa en cada `feed`, así que los eventos dependen de los trozos.
    EventPerFeed,
    /// El título es lo último que llegó.
    TitlePerFeed,
    /// Los fotogramas dejan el cursor fuera de la pantalla.
    InvalidFrame,
    /// Los parciales son de otro tamaño, y sin filas: cumplen sus invariantes
    /// y no se pueden aplicar.
    PartialOfOtherSize,
}

/// El juguete, roto de una forma que enseña el contenido.
struct Broken {
    toy: Box<dyn TerminalBackend>,
    how: Break,
    feeds: usize,
    last: String,
}

fn broken(how: Break) -> impl FnMut(GridSize) -> tg_vt::Result<Box<dyn TerminalBackend>> {
    move |size| -> tg_vt::Result<Box<dyn TerminalBackend>> {
        Ok(Box::new(Broken {
            toy: toy(size)?,
            how,
            feeds: 0,
            last: String::new(),
        }))
    }
}

impl TerminalBackend for Broken {
    fn feed(&mut self, bytes: &[u8], replies: &mut Vec<u8>) -> tg_vt::Result<()> {
        self.feeds += 1;
        self.last = String::from_utf8_lossy(bytes).into_owned();
        match self.how {
            Break::FeedError => return Err(tg_vt::Error::new(SECRET, self.last.clone())),
            Break::Panic => panic!("no sé qué hacer con {}", self.last),
            Break::ReplyPerFeed => replies.extend_from_slice(SECRET.as_bytes()),
            Break::ReplyAtFeed100 if self.feeds == 100 => {
                replies.extend_from_slice(SECRET.as_bytes());
            }
            _ => {}
        }
        self.toy.feed(bytes, replies)
    }

    fn resize(&mut self, size: GridSize, cell_px: CellPixels) -> tg_vt::Result<()> {
        self.toy.resize(size, cell_px)
    }

    fn snapshot(&mut self, kind: SnapshotKind) -> tg_vt::Result<Frame> {
        let mut frame = self.toy.snapshot(kind)?;
        match self.how {
            Break::SnapshotError => {
                let text = frame.rows.iter().map(|row| row.text()).collect::<String>();
                return Err(tg_vt::Error::new(SECRET, text));
            }
            Break::TitlePerFeed => frame.title.clone_from(&self.last),
            Break::InvalidFrame => frame.cursor.x = frame.size.cols(),
            Break::PartialOfOtherSize if !frame.full => {
                frame = Frame::blank(GridSize::new(60, 20).unwrap());
                frame.full = false;
                frame.rows.clear();
            }
            _ => {}
        }
        Ok(frame)
    }

    fn encode_input(&mut self, ev: &InputEvent, out: &mut Vec<u8>) -> tg_vt::Result<()> {
        self.toy.encode_input(ev, out)
    }

    fn drain_events(&mut self) -> Vec<TermEvent> {
        let mut events = self.toy.drain_events();
        if self.how == Break::EventPerFeed {
            events.push(TermEvent::Title(self.last.clone()));
        }
        events
    }

    fn next_deadline(&self) -> Option<Instant> {
        self.toy.next_deadline()
    }

    fn tick(&mut self, now: Instant) {
        self.toy.tick(now);
    }

    fn set_color_scheme(&mut self, scheme: ColorScheme) -> tg_vt::Result<()> {
        self.toy.set_color_scheme(scheme)
    }

    fn line_bounds(&self) -> LineBounds {
        self.toy.line_bounds()
    }

    fn scrollback_text(&self, range: LineRange) -> String {
        self.toy.scrollback_text(range)
    }
}

/// El único problema de la captura inventada en ese backend, sin el nombre.
fn problem<F>(mut new_backend: F) -> String
where
    F: FnMut(GridSize) -> tg_vt::Result<Box<dyn TerminalBackend>>,
{
    let dir = folder();
    let failure = verify_captures(dir.path(), &mut new_backend).unwrap_err();
    assert_eq!(failure.problems.len(), 1, "{failure}");
    for text in [failure.to_string(), format!("{failure:?}")] {
        assert!(!text.contains(SECRET), "{text}");
    }
    failure.problems[0]
        .strip_prefix("captura «inventada.bin»: ")
        .unwrap()
        .to_owned()
}

#[test]
fn una_captura_que_da_siempre_lo_mismo_pasa() {
    let dir = folder();
    // Lo que no acaba en `.bin` no es una captura.
    fs::write(dir.path().join("inventada.txt"), "notas").unwrap();
    let summary = verify_captures(dir.path(), &mut toy).unwrap();
    assert_eq!(
        summary,
        Some(CapturesSummary {
            files: 1,
            bytes: invented().len()
        })
    );
}

#[test]
fn sin_la_carpeta_o_sin_capturas_dentro_no_se_ejecuta() {
    let dir = TempDir::new("sin-capturas");
    for path in [dir.path().to_path_buf(), dir.path().join("no-existe")] {
        assert_eq!(verify_captures(&path, &mut toy), Ok(None));
    }
}

/// Que no se pueda leer no es que no esté: sería dar por bueno lo que no se ha
/// probado. Un archivo en el sitio de la carpeta es la forma de provocarlo que
/// vale en los tres sistemas.
#[test]
fn una_carpeta_que_esta_y_no_se_puede_leer_es_un_fallo() {
    let dir = folder();
    let file = dir.path().join("inventada.bin");
    let failure = verify_captures(&file, &mut toy).unwrap_err();
    assert_eq!(failure.problems.len(), 1, "{failure}");
    assert!(
        failure.problems[0].starts_with("no se puede leer "),
        "{failure}"
    );
}

/// Con la ruta equivocada, `vt-suite` diría «no ejecutado» y pasaría. Las
/// capturas no están en git, pero sí el `.gitignore` que las deja fuera, así
/// que esto vale también en CI.
#[test]
fn la_carpeta_de_las_capturas_es_la_que_s4_deja_fuera_de_git() {
    let dir = default_captures_dir();
    assert!(
        dir.ends_with("spikes/s4-conpty/capturas"),
        "{}",
        dir.display()
    );
    let ignored = fs::read_to_string(dir.with_file_name(".gitignore")).unwrap();
    assert!(
        ignored.lines().any(|line| line == "/capturas/"),
        "{ignored}"
    );
}

#[test]
fn cada_fallo_dice_que_difiere_sin_ensenar_nada_de_la_captura() {
    let table = [
        (Break::FeedError, "`feed` dio un error en el trozo 0"),
        (Break::SnapshotError, "`snapshot` dio un error al final"),
        (
            Break::InvalidFrame,
            "el fotograma al final no cumple sus invariantes",
        ),
        (
            Break::ReplyPerFeed,
            "en trozos desiguales salen otras respuestas",
        ),
        (Break::ReplyAtFeed100, "byte a byte salen otras respuestas"),
        (
            Break::EventPerFeed,
            "en trozos desiguales salen otros eventos",
        ),
        (
            Break::TitlePerFeed,
            "en trozos desiguales el fotograma es otro: el título",
        ),
        (
            Break::PartialOfOtherSize,
            "en trozos desiguales, el fotograma tras el trozo 1 no se puede aplicar sobre los de antes",
        ),
    ];
    for (how, expected) in table {
        assert_eq!(problem(broken(how)), expected, "{how:?}");
    }
    assert_eq!(
        problem(|_| Err(tg_vt::Error::new(SECRET, SECRET))),
        "no se pudo crear el backend"
    );
    // Con los defectos del juguete: un carácter partido entre dos `feed`, y
    // un parcial al que le falta una fila.
    let split = problem(flawed(Flaw::SplitUtf8Lost));
    assert!(
        split.starts_with("en trozos desiguales el fotograma es otro: la fila "),
        "{split}"
    );
    let partial = problem(flawed(Flaw::PartialMissesLastRow));
    assert!(
        partial.starts_with(
            "en trozos desiguales, los fotogramas parciales no suman el completo: la fila "
        ),
        "{partial}"
    );
    // Y uno que solo enseña la regla del contrato: con varios `feed` entre dos
    // fotogramas, el parcial solo trae lo del último.
    assert_eq!(
        problem(flawed(Flaw::PartialOnlyLastFeed)),
        "incumple «`snapshot` refleja todo lo alimentado»"
    );
}

#[test]
fn un_fallo_no_deja_sin_mirar_las_demas_capturas() {
    let dir = folder();
    // Con un control de 8 bits en el nombre, que no llega al terminal.
    fs::write(dir.path().join("a-vacia\u{9b}.bin"), "").unwrap();
    // Una carpeta con nombre de captura no se puede leer como archivo.
    fs::create_dir(dir.path().join("b-carpeta.bin")).unwrap();
    let failure = verify_captures(dir.path(), &mut flawed(Flaw::SplitUtf8Lost)).unwrap_err();
    assert_eq!(failure.problems.len(), 3, "{failure}");
    assert_eq!(
        failure.problems[0],
        "captura «a-vacia\\x9b.bin»: está vacía"
    );
    assert_eq!(
        failure.problems[1],
        "captura «b-carpeta.bin»: no se pudo leer"
    );
    assert!(failure.problems[2].starts_with("captura «inventada.bin»: "));
}

/// El mensaje de un pánico lo escribe Rust en la salida de errores antes de
/// que nadie lo recoja, así que se mira todo lo que escribe un proceso: este
/// mismo test, lanzado otra vez.
#[test]
fn un_panico_con_texto_de_la_captura_tampoco_lo_ensena_en_la_salida_de_errores() {
    const CHILD: &str = "TG_TESTKIT_PANIC_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let text = problem(broken(Break::Panic));
        println!("problema: {text}");
        // Después, los demás pánicos se ven como siempre.
        let outside = std::panic::catch_unwind(|| panic!("fuera de las capturas"));
        assert!(outside.is_err());
        return;
    }
    let name =
        "captures::un_panico_con_texto_de_la_captura_tampoco_lo_ensena_en_la_salida_de_errores";
    let output = Command::new(std::env::current_exe().unwrap())
        .args([name, "--exact", "--nocapture"])
        .env(CHILD, "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stdout}\n{stderr}");
    assert!(
        stdout.contains("problema: el backend entró en pánico en captures.rs:"),
        "{stdout}"
    );
    assert!(stderr.contains("fuera de las capturas"), "{stderr}");
    for text in [stdout, stderr] {
        assert!(!text.contains(SECRET), "{text}");
    }
}
