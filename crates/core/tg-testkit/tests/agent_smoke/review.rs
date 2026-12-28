//! Los guiones de una revisión (`fake_agent::battery`, P57), cada uno en un terminal entero y
//! con lo que le llega a través de él: lo que hará la app en P59 y P60, sin la app.
//!
//! Los tres empiezan igual: una petición, unos cambios y el turno acabado.

use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use tg_agent::{ProcessExit, StatusTracker};
use tg_term::{InProcHost, InProcUpdates, ProgramExit, TerminalHost, Updates};
use tg_testkit::fake_agent::{Arrival, Cast, Order, Role, Script, arrivals, battery};
use tg_types::{SessionState, TerminalId, WaitReason};
use tg_vt::{Frame, InputEvent, Key, KeyEvent, Modifiers, TermEvent};

use crate::support::LIMIT;
use crate::terminal::{block_on, host, open_spec, press};

/// Lo que se le manda en un lote, en los dos trozos de `docs/plan-hito-3.md`, «Qué se escribe».
const INTRO: &str = "He revisado tus cambios. Aplica estos 2 comentarios y dime al final qué has hecho con cada uno.";
const BODY: &str = "\n1. src/a.rs, línea 1\n> \tuno, «dos» y ñ\nQue salga del tema 🎨\n\n\
                    2. b.txt, línea 1\n> - a\n¿Seguro?\n\nFin de los comentarios.";

const DONE: SessionState = SessionState::ReadyForReview { failed: false };

fn change(name: &str, text: &str) -> Order {
    let (name, bytes) = (name.to_owned(), text.into());
    Order::ChangeFile { name, bytes }
}

/// Un agente de mentira en su terminal, y quien lo mira.
struct Desk {
    role: Role,
    host: InProcHost,
    id: TerminalId,
    updates: InProcUpdates,
    screen: Frame,
    session: StatusTracker,
    /// Los estados por los que ha pasado, en orden.
    states: Vec<SessionState>,
    cast: Cast,
}

impl Desk {
    /// Lo lanza en una carpeta con `src/a.rs` y `b.txt`, y espera a que esté en reposo.
    fn open(role: Role, script: &Script) -> Self {
        let cast = Cast::new().unwrap();
        let program = cast.install(role, script).unwrap();
        let work = cast.dir().join("trabajo");
        fs::create_dir_all(work.join("src")).unwrap();
        fs::write(work.join("src/a.rs"), "uno\n").unwrap();
        fs::write(work.join("b.txt"), "a\n").unwrap();
        let host = host();
        let id = block_on(host.open(open_spec(&program, &[], &work, cast.env()))).unwrap();
        let (screen, updates) = block_on(host.attach(id)).unwrap();
        let mut desk = Self {
            role,
            host,
            id,
            updates,
            screen,
            session: StatusTracker::new(),
            states: Vec::new(),
            cast,
        };
        desk.until_state(SessionState::Idle);
        desk
    }

    /// Lee hasta que `ready` sea verdad.
    fn until(&mut self, ready: impl Fn(&Self) -> bool) {
        while !ready(self) {
            let update = block_on(self.updates.next()).unwrap();
            if let Some(frame) = update.frame {
                self.screen.apply(frame).unwrap();
            }
            for event in update.events {
                if let TermEvent::ProgramStatus(status) = event {
                    self.session.report(&status);
                    self.states.push(self.session.state());
                }
            }
            if let Some(ProgramExit::Code(code)) = update.exit {
                self.session.process_ended(ProcessExit::Code(code));
            }
        }
    }

    fn until_state(&mut self, state: SessionState) {
        self.until(|desk| desk.session.state() == state);
    }

    /// Cuántas veces está `text` en la pantalla, en una sola fila cada una.
    fn seen(&self, text: &str) -> usize {
        let rows = self.screen.rows.iter().map(|row| row.text());
        rows.map(|row| row.matches(text).count()).sum()
    }

    fn send(&self, event: InputEvent) {
        block_on(self.host.input(self.id, event)).unwrap();
    }

    fn press(&self, key: Key) {
        self.send(press(key, Modifiers::NONE));
    }

    fn type_text(&self, text: &str) {
        for char in text.chars() {
            let InputEvent::Key(key) = press(Key::Char(char), Modifiers::NONE) else {
                unreachable!()
            };
            let text = Some(char.to_string());
            self.send(InputEvent::Key(KeyEvent { text, ..key }));
        }
    }

    /// Le pega el lote, como la app: en dos trozos.
    fn paste_batch(&self) {
        for part in [INTRO, BODY] {
            self.send(InputEvent::Paste(part.to_owned()));
        }
    }

    /// Lo que ha dicho que le ha llegado.
    fn arrived(&self) -> Vec<Arrival> {
        arrivals(&self.cast.launches(self.role).unwrap()[0])
    }

    /// Espera a que haya dicho eso y nada más. No todo lo que le llega cambia su pantalla.
    #[track_caller]
    fn until_arrived(&self, expected: &[Arrival]) {
        let start = Instant::now();
        while self.arrived() != expected {
            assert!(start.elapsed() < LIMIT, "{:?}", self.arrived());
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.cast.dir().join("trabajo").join(name)
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.file(name)).unwrap()
    }

    /// Pulsa Intro y sale bien, que es lo último que hacen los tres.
    fn leave(mut self) {
        self.press(Key::Enter);
        self.until_state(SessionState::Ended { exit_code: Some(0) });
    }
}

fn typed(text: &str) -> Arrival {
    Arrival::Typed(text.into())
}

/// El lote, tal como tiene que llegar.
fn batch() -> [Arrival; 2] {
    [INTRO, BODY].map(|part| Arrival::Pasted(part.into()))
}

#[test]
fn una_revision_entera_va_y_vuelve_por_el_terminal() {
    let edits = [
        change("src/a.rs", "dos\n"),
        Order::DeleteFile("b.txt".to_owned()),
        Order::CreateFile {
            name: "nuevo.txt".to_owned(),
            bytes: "hola\n".into(),
        },
    ];
    let fixes = [change("src/a.rs", "tres\n")];
    for role in Role::ALL {
        let mut desk = Desk::open(role, &battery::review(role, &edits, &fixes));
        // Hasta que se lo piden no ha tocado nada.
        assert_eq!(desk.read("src/a.rs"), "uno\n");
        desk.type_text("hazlo");
        desk.press(Key::Enter);
        desk.until_state(DONE);
        assert_eq!(desk.session.has_worked(), Some(true));
        assert_eq!(desk.read("src/a.rs"), "dos\n");
        assert_eq!(desk.read("nuevo.txt"), "hola\n");
        assert!(!desk.file("b.txt").exists());

        // Pegarle el lote no lo manda, por muchos saltos de línea que lleve.
        desk.paste_batch();
        let sign = match role {
            Role::ClaudeCode => "[Pasted text #1 +10 lines]",
            // Es corto para él, y lo enseña entero.
            Role::Codex => "Fin de los comentarios.",
            Role::OpenCode => "[Pasted ~10 lines]",
        };
        desk.until(|desk| desk.seen(sign) == 1);
        let mut expected = vec![typed("hazlo"), Arrival::Sent];
        expected.extend(batch());
        desk.until_arrived(&expected);
        assert_eq!(desk.read("src/a.rs"), "dos\n");

        // Con Intro lo manda, una vez.
        desk.states.clear();
        desk.press(Key::Enter);
        expected.push(Arrival::Sent);
        desk.until_arrived(&expected);
        let is_fixed = |desk: &Desk| desk.read("src/a.rs") == "tres\n";
        desk.until(|desk| desk.states.last() == Some(&DONE) && is_fixed(desk));
        assert_eq!(desk.arrived(), expected);
        desk.leave();
    }
}

#[test]
fn el_que_pide_un_permiso_al_recibir_el_lote_lo_tiene_sin_mandar() {
    let role = Role::ClaudeCode;
    let script = battery::review_blocked(role, &[change("b.txt", "b\n")]);
    let mut desk = Desk::open(role, &script);
    desk.press(Key::Enter);
    desk.until_state(DONE);
    desk.paste_batch();
    let reason = Some(WaitReason::Permission);
    desk.until_state(SessionState::NeedsAnswer { reason });
    let mut expected = vec![Arrival::Sent];
    expected.extend(batch());
    desk.until_arrived(&expected);
    // Se ven las dos cosas, la señal y el permiso.
    desk.until(|desk| desk.seen("Opción 3") == 1);
    assert_eq!(desk.seen("[Pasted text #1"), 1);
    // Un Intro contesta al permiso, y no manda nada.
    desk.press(Key::ArrowDown);
    desk.press(Key::Enter);
    desk.until_state(DONE);
    expected.extend([typed("\x1b[B"), Arrival::Chosen(2)]);
    assert_eq!(desk.arrived(), expected);
    desk.leave();
}

/// El que más importa: si algo pulsara Intro porque está en reposo, elegiría una opción, y aquí
/// se vería cuál.
#[test]
fn el_que_tiene_un_menu_delante_no_ensena_el_lote_y_dice_que_se_elige() {
    for role in Role::ALL {
        let script = battery::review_menu(role, &[change("b.txt", "b\n")]);
        let mut desk = Desk::open(role, &script);
        desk.press(Key::Enter);
        desk.until(|desk| desk.seen("Opción 3") == 1);
        assert_eq!(desk.read("b.txt"), "b\n");
        desk.paste_batch();
        let mut expected = vec![Arrival::Sent];
        expected.extend(batch());
        desk.until_arrived(&expected);
        // La flecha sí cambia la pantalla: con ella se ha visto todo lo de antes.
        desk.press(Key::ArrowDown);
        desk.until(|desk| desk.seen("❯ 2") == 1);
        // Ni el lote ni el final de la señal: el principio lo taparía la marca del menú.
        for shown in ["He revisado", "línea 1", "lines]"] {
            assert_eq!(desk.seen(shown), 0, "{role:?}");
        }
        // Y por lo que cuenta parece que se le pueda hablar.
        assert_eq!(desk.session.state(), DONE);
        assert!(!desk.session.is_anything_working());
        assert!(
            !desk
                .states
                .iter()
                .any(|state| matches!(state, SessionState::NeedsAnswer { .. }))
        );
        desk.press(Key::Enter);
        expected.extend([typed("\x1b[B"), Arrival::Chosen(2)]);
        desk.until_arrived(&expected);
        desk.leave();
    }
}

/// Un lote del tope del plan, 16 KiB, y con letras de uno a cuatro bytes: llega igual, byte a
/// byte, y de una vez.
#[test]
fn un_lote_de_los_mas_largos_llega_igual() {
    let line = "\t> let ñ = \"漢字 👩‍👩‍👧 \\e[31m\"; // a'b`c\n";
    let text = line.repeat(16 * 1024 / line.len());
    let role = Role::Codex;
    let script = [
        Order::Paste(true),
        Order::Osc7501("state=idle".into()),
        Order::Prompt { deaf: false },
        Order::Prompt { deaf: false },
    ];
    let mut desk = Desk::open(role, &Script::from(script));
    desk.send(InputEvent::Paste(text.clone()));
    let sign = format!("[Pasted Content {} chars]", text.chars().count());
    desk.until(|desk| desk.seen(&sign) == 1);
    let mut expected = vec![Arrival::Pasted(text.into())];
    assert_eq!(desk.arrived(), expected);
    desk.press(Key::Enter);
    expected.push(Arrival::Sent);
    desk.until_arrived(&expected);
    desk.leave();
}
