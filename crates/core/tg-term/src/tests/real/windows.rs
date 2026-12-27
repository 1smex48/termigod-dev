//! Lo que solo pasa en Windows: la consola tiene su propia copia de la pantalla,
//! y su cursor tiene que estar donde está el del núcleo. Si no, lo que escriba un
//! programa que pregunte por él sale en otro sitio.
//!
//! Son las secciones A y E de `spikes/s3c-nucleo-conpty`, ahora con el actor en
//! medio y con las opciones de la app.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use tg_testkit::fake_agent::{Order, Script};
use tg_testkit::show;
use tg_types::GridSize;

use super::super::support::{LIMIT, cell_px, size, wait, wait_all};
use super::{Session, new_host, set_env, spec_of, system_program};
use crate::TerminalHost;

/// Un programa que dice dónde tiene el cursor la consola: Windows PowerShell, que
/// viene con Windows y puede preguntarlo, con `sonda.ps1`.
struct Probe {
    session: Session,
    folder: PathBuf,
    /// Cuántas veces ha contestado.
    steps: usize,
    /// Cuántas veces había preguntado la consola por el cursor en el último
    /// [`settled`](Self::settled).
    asked: usize,
}

/// Lo que se ve en un momento dado. Los cursores van con la columna delante.
#[derive(Debug, PartialEq, Eq)]
struct Seen {
    console: (u16, u16),
    core: (u16, u16),
    /// El tamaño que tiene la consola.
    size: GridSize,
}

impl Probe {
    /// Escribirá esos textos. En ellos, `{n}` es un salto de línea.
    #[track_caller]
    fn open(size: GridSize, texts: &[&str]) -> Self {
        let folder = Script::default().save_temp().unwrap();
        std::fs::write(folder.dir().join("textos.txt"), texts.join("\n")).unwrap();
        let shell = system_program("WindowsPowerShell/v1.0/powershell.exe");
        let program = include_str!("sonda.ps1");
        let mut spec = spec_of(shell, &["-NoLogo", "-NoProfile", "-Command", program]);
        // Para que sus cachés no sean las del usuario.
        set_env(&mut spec, "USERPROFILE", folder.dir());
        let cache = folder.dir().join("modulos");
        set_env(&mut spec, "PSModuleAnalysisCachePath", cache);
        spec.spawn.size = size;
        let mut probe = Self {
            folder: folder.dir().to_owned(),
            session: Session::open(new_host(), folder, spec),
            steps: 0,
            asked: 0,
        };
        probe.answer();
        probe
    }

    #[track_caller]
    fn ask(&mut self, order: char) -> Seen {
        self.session.type_text(&order.to_string());
        self.answer()
    }

    #[track_caller]
    fn answer(&mut self) -> Seen {
        self.steps += 1;
        let start = format!("{} ", self.steps);
        self.session.viewer.until("lo que dice la sonda", |viewer| {
            viewer.screen.title.starts_with(&start)
        });
        let screen = &self.session.viewer.screen;
        let numbers: Vec<u16> = screen.title[start.len()..]
            .split(' ')
            .map(|number| number.parse().unwrap())
            .collect();
        Seen {
            console: (numbers[0], numbers[1]),
            core: (screen.cursor.x, screen.cursor.y),
            size: size(numbers[2], numbers[3]),
        }
    }

    /// Pide una cosa, y comprueba dónde han quedado los dos cursores.
    #[track_caller]
    fn expect(&mut self, order: char, size: GridSize, cursor: (u16, u16)) {
        let expected = Seen {
            console: cursor,
            core: cursor,
            size,
        };
        assert_eq!(
            self.ask(order),
            expected,
            "{}",
            self.session.viewer.describe()
        );
    }

    #[track_caller]
    fn resize(&mut self, size: GridSize) {
        let Session { host, id, .. } = &self.session;
        wait(host.resize(*id, size, cell_px())).unwrap();
    }

    /// Después de un cambio de tamaño, espera a que la consola lo haya hecho y
    /// tenga el cursor donde el núcleo, y dice dónde.
    ///
    /// Lo hace por su cuenta: lo cambia, pregunta por el cursor y lo mueve cuando
    /// le llega la respuesta. Un programa que lo mira entre medias ve el de antes,
    /// así que se espera a verlo bien varias veces seguidas.
    #[track_caller]
    fn settled(&mut self, size: GridSize) -> (u16, u16) {
        let start = Instant::now();
        let mut in_a_row = 0;
        loop {
            let seen = self.ask('m');
            let (asked, answered) = self.questions();
            let good = seen.size == size && seen.console == seen.core;
            in_a_row = if good && asked > self.asked && asked == answered {
                in_a_row + 1
            } else {
                0
            };
            if in_a_row == 3 {
                self.asked = asked;
                return seen.core;
            }
            assert!(
                start.elapsed() < LIMIT,
                "{seen:?}\n{}",
                self.session.viewer.describe()
            );
        }
    }

    /// Las filas que tiene la consola.
    #[track_caller]
    fn console_rows(&mut self) -> Vec<String> {
        self.ask('r');
        let text = std::fs::read_to_string(self.folder.join("filas.txt")).unwrap();
        text.lines().map(str::to_owned).collect()
    }

    /// La consola y el núcleo tienen las mismas filas.
    #[track_caller]
    fn expect_the_same_rows(&mut self) {
        // Lo demás no se puede leer celda a celda: los emojis salen partidos.
        let ascii = |rows: &[String]| -> Vec<String> {
            let row = |row: &String| row.chars().filter(char::is_ascii).collect();
            rows.iter().map(row).collect()
        };
        let console = ascii(&self.console_rows());
        assert_eq!(console, ascii(&self.session.viewer.rows()));
    }

    /// Cuántas veces ha preguntado la consola por el cursor, y cuántas se le ha
    /// contestado.
    fn questions(&self) -> (usize, usize) {
        let control = &self.session.control;
        let asked = show(&control.output()).matches("ESC[6n").count();
        let answered = show(&control.replied.lock().unwrap()).matches('R').count();
        (asked, answered)
    }
}

/// Los textos de la sección A de S3c, con las columnas que ocupa cada uno en el
/// núcleo.
const TEXTS: [(&str, u16); 36] = [
    ("a", 1),
    ("é", 1),
    ("e\u{301}", 1),
    ("a\u{300}\u{301}\u{302}", 1),
    ("漢", 2),
    ("あ", 2),
    ("한", 2),
    ("\u{1112}\u{1161}\u{11ab}", 2),
    ("\u{ff21}", 2),
    ("\u{ff71}", 1),
    ("\u{1f600}", 2),
    ("\u{1f44d}\u{1f3fd}", 2),
    ("\u{1f469}\u{200d}\u{1f4bb}", 2),
    (FAMILY, 2),
    ("\u{1f1ea}\u{1f1f8}", 2),
    ("\u{2764}", 1),
    ("\u{2764}\u{fe0f}", 2),
    ("\u{1f600}\u{fe0e}", 2),
    ("\u{261d}\u{1f3fb}", 2),
    ("1\u{fe0f}\u{20e3}", 2),
    ("\u{2705}", 2),
    ("\u{a7}", 1),
    ("\u{b1}", 1),
    ("\u{2026}", 1),
    ("\u{2192}", 1),
    ("\u{2500}", 1),
    ("\u{2588}", 1),
    ("\u{28ff}", 1),
    ("\u{e0b0}", 1),
    ("\u{f115}", 1),
    ("\u{915}\u{94d}\u{937}", 2),
    ("\u{e17}\u{e35}\u{e48}", 1),
    ("\u{645}", 1),
    ("\u{200b}", 0),
    ("\u{ad}", 1),
    ("\u{200d}", 0),
];

/// Una familia de cuatro, que es un solo grafema.
const FAMILY: &str = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}\u{200d}\u{1f466}";

/// La consola y el núcleo miden igual 34 de los 36 textos (nota 0004, «Decisiones
/// (2026-12-17)», punto 1), se escriban como se escriban.
#[test]
fn la_consola_y_el_nucleo_miden_igual_los_textos() {
    let size = size(120, 30);
    let mut probe = Probe::open(size, &TEXTS.map(|(text, _)| text));
    for way in ['w', 'f'] {
        for (text, width) in TEXTS {
            // Los dos que no: un carácter sin anchura que va solo.
            let console = width.max(1);
            assert_eq!(
                probe.ask(way),
                Seen {
                    console: (console, 0),
                    core: (width, 0),
                    size,
                },
                "{}",
                text.escape_unicode()
            );
        }
    }
    let equal = TEXTS.iter().filter(|(_, width)| *width > 0).count();
    assert_eq!(equal, 34);
}

/// E/filas de S3c: cambia el alto, con historial.
#[test]
fn al_cambiar_el_alto_la_consola_y_el_nucleo_quedan_iguales() {
    let start = size(40, 6);
    let mut probe = Probe::open(start, &["l0{n}l1{n}l2{n}l3{n}l4{n}l5{n}l6{n}l7{n}l8{n}l9"]);
    probe.expect('w', start, (2, 5));
    for new in [size(40, 4), size(40, 10)] {
        probe.resize(new);
        assert_eq!(probe.settled(new), (2, 3));
        assert_eq!(probe.console_rows(), probe.session.viewer.rows());
    }
    probe.expect('#', size(40, 10), (3, 3));
    let rows = probe.session.viewer.rows();
    assert_eq!(rows[..5], ["l6", "l7", "l8", "l9#", ""]);
    assert_eq!(probe.console_rows(), rows);
}

/// Con la pantalla a medio llenar, al quitar filas se van las que están en blanco
/// debajo, y el texto no se mueve.
#[test]
fn al_quitar_filas_con_la_pantalla_a_medias_la_consola_y_el_nucleo_quedan_iguales() {
    let start = size(40, 12);
    let mut probe = Probe::open(start, &["uno{n}dos{n}tres"]);
    probe.expect('w', start, (4, 2));
    for (new, cursor) in [
        (size(40, 8), (4, 2)),
        (size(30, 4), (4, 2)),
        (size(40, 10), (4, 2)),
    ] {
        probe.resize(new);
        assert_eq!(probe.settled(new), cursor);
        let rows = probe.session.viewer.rows();
        assert_eq!(rows[..4], ["uno", "dos", "tres", ""]);
        assert_eq!(probe.console_rows(), rows);
    }
}

/// E/redimensionar de S3c: cambia el ancho, y hay que partir líneas.
///
/// Al partirse la segunda línea, los dos bajan las de debajo, porque hay sitio. Hasta
/// el 2026-12-25 el núcleo mandaba la primera al historial, por un fallo de
/// `tg-vt-ghostty` (nota 0009, «Encoger la pantalla (2026-12-25)»).
#[test]
fn al_cambiar_el_ancho_la_consola_y_el_nucleo_quedan_iguales() {
    let start = size(40, 10);
    let text =
        format!("abc{FAMILY}|\u{1f1ea}\u{1f1f8}|漢|{{n}}012345678901234567890123456789😀|{{n}}fin");
    let mut probe = Probe::open(start, &[&text]);
    probe.expect('w', start, (3, 2));
    probe.resize(size(20, 10));
    assert_eq!(probe.settled(size(20, 10)), (3, 3));
    let first = format!("abc{FAMILY}|\u{1f1ea}\u{1f1f8}|漢|");
    assert_eq!(
        probe.session.viewer.rows()[..5],
        [&first, "01234567890123456789", "0123456789😀|", "fin", ""]
    );
    probe.expect_the_same_rows();
    probe.resize(size(60, 10));
    assert_eq!(probe.settled(size(60, 10)), (3, 2));
    probe.expect_the_same_rows();
    // Lo que se escribe después sale en el mismo sitio en los dos.
    probe.expect('#', size(60, 10), (4, 2));
    assert_eq!(
        probe.session.viewer.rows()[..4],
        [&first, "012345678901234567890123456789😀|", "fin#", ""]
    );
    probe.expect_the_same_rows();
}

/// Arrastrar un separador mientras el programa escribe.
#[test]
fn una_rafaga_de_tamanos_no_separa_los_cursores() {
    let mut probe = Probe::open(size(100, 30), &["{n}{n}$ "]);
    probe.ask('w');
    for (order, last) in [('m', size(41, 13)), ('l', size(87, 21)), ('l', size(33, 9))] {
        probe.session.type_text(&order.to_string());
        let Session { host, id, .. } = &probe.session;
        let burst = (0..40)
            .map(|step| size(120 - 2 * step, 40 - step / 2))
            .chain([last])
            .map(|size| host.resize(*id, size, cell_px()));
        for result in wait_all(burst.collect()) {
            result.unwrap();
        }
        // La respuesta a lo que se le pidió antes de la ráfaga.
        probe.answer();
        let (x, y) = probe.settled(last);
        // Y lo que se escribe después sigue en el mismo sitio.
        probe.expect('#', last, (x + 1, y));
    }
}

/// El par de la app pregunta `ESC[c` al arrancar, y se le contesta sin que nadie
/// mire todavía. Con las opciones de hoy no espera la respuesta; con otras, o con
/// otra versión, espera tres segundos (nota 0003, trampa 2, y «Decisiones
/// (2026-12-24)»).
///
/// Cuenta la mejor de cinco: una máquina cargada puede tardar más en cualquiera,
/// pero esperando tardarían todas.
#[test]
fn la_primera_salida_no_espera_tres_segundos() {
    let first_output = || {
        let start = Instant::now();
        let mut session = Session::start([Order::Write("hola".into()), Order::Hang]);
        session.viewer.until_text("hola");
        start.elapsed()
    };
    let mut times = Vec::new();
    while times.len() < 5 && times.iter().all(|time| *time >= Duration::from_secs(1)) {
        times.push(first_output());
    }
    assert!(
        times.iter().any(|time| *time < Duration::from_secs(1)),
        "{times:?}"
    );
}
