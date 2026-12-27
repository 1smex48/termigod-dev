//! Las preguntas y el cierre de la ventana, con un núcleo de mentira.

use gpui::{Entity, Hsla, Role, TestAppContext, WindowVisibility, point, px, size};
use tg_core::Event;
use tg_core::session::{Access, Stopped};
use tg_types::{LayoutNode, LayoutSpec, SessionState};
use tg_ui::{Stopping, Theme, motion, sizes, stop_question};

use super::*;
use crate::terminal::tests::{Bench, ONE};
use crate::testing::{agent, info, keys, photo, row, session, spec, tabs};

const ONE_ID: SessionId = SessionId::new(7);
const PANEL: PanelSpec = session(5, 7);

impl Shell {
    pub(crate) fn open_question(&self) -> Option<Entity<Question>> {
        match &self.overlay.as_ref()?.view {
            Overlay::Question(view, _) => Some(view.clone()),
            Overlay::Palette(_) => None,
        }
    }
}

impl Bench<'_> {
    fn question(&mut self) -> Option<Entity<Question>> {
        self.update(|shell, _, _| shell.open_question())
    }

    /// Lo que se pregunta, si se pregunta algo.
    pub(crate) fn asks(&mut self) -> Option<String> {
        let question = self.question()?;
        self.cx
            .read(|cx| Some(question.read(cx).asked().title.to_string()))
    }

    /// Pulsa el botón que pone eso.
    fn choose(&mut self, label: &str) {
        let question = self.question().expect("no pregunta nada");
        let at = self.cx.read(|cx| {
            let answers = &question.read(cx).asked().answers;
            answers.iter().position(|(one, _)| *one == label)
        });
        let at = at.unwrap_or_else(|| panic!("no está «{label}»"));
        self.click_on(&format!("answer-{at}"));
    }

    /// El botón que tiene el foco.
    fn focused_answer(&mut self) -> Option<&'static str> {
        let question = self.question()?;
        self.cx.update(|window, cx| {
            let question = question.read(cx);
            question.focused(window)
        })
    }

    /// El usuario o el sistema piden cerrar la ventana. Dice si se cierra.
    fn ask_to_close(&mut self) -> bool {
        let closes = self.cx.simulate_close();
        self.cx.run_until_parked();
        closes
    }

    fn pass(&mut self, time: Duration) {
        self.cx.executor().advance_clock(time);
        self.cx.run_until_parked();
    }
}

fn layout() -> LayoutSpec {
    spec(row([
        (1, LayoutNode::tabs(0, [PANEL])),
        (1, tabs(0, [1])),
        (1, LayoutNode::tabs(0, [session(6, 8)])),
    ]))
}

/// Con la sesión 7 trabajando y con el foco, y la 8 en reposo.
fn working(cx: &mut TestAppContext) -> Bench<'_> {
    let mut bench = Bench::new(cx, layout());
    bench.cx.update(|window, _| window.activate_window());
    bench.open_one();
    bench.sessions([
        agent(7, SessionState::Working),
        agent(8, SessionState::Idle),
    ]);
    bench.opened(7, "siete");
    bench.opened(8, "ocho");
    bench.update(|shell, window, cx| shell.go_to_session(ONE_ID, window, cx));
    bench.assert_view_focused(PANEL);
    bench.asked();
    bench
}

const TITLE: &str = "«\u{2068}Tarea 7\u{2069}» está trabajando";

/// Lo que se pregunta antes de hacerle eso a la sesión 7, que es lo mismo que pregunta la barra de
/// sesiones.
fn stops(state: SessionState, stopping: Stopping) -> String {
    stop_question(&agent(7, state), stopping).unwrap()
}

// Las palabras.

/// Qué dice cada una, con qué botones y cuál se pulsa con Intro.
#[test]
fn lo_que_dice_cada_pregunta() {
    const WORKING: SessionState = SessionState::Working;
    let one = photo([agent(7, WORKING)]);
    let ask = |motive| asked(Some(&one), motive).unwrap();
    let words = |asked: &Asked| {
        let labels = asked.answers.iter().map(|(label, _)| *label);
        let labels: Vec<_> = labels.collect();
        let first = labels[asked.first];
        (asked.text.to_string(), labels, first)
    };
    for (motive, title, text, labels, first) in [
        (
            Motive::Close(PANEL, ONE_ID),
            TITLE.to_owned(),
            "Si cierras el panel, la sesión sigue en marcha. La encuentras en la barra de sesiones.",
            vec!["Cancelar", "Pararla y cerrar", "Cerrar el panel"],
            "Cerrar el panel",
        ),
        (
            Motive::Stop(ONE_ID),
            stops(WORKING, Stopping::Stop),
            "Si la paras, se corta lo que esté haciendo. Se puede reanudar después.",
            vec!["Cancelar", "Parar"],
            "Cancelar",
        ),
        (
            Motive::Archive(ONE_ID),
            stops(WORKING, Stopping::Archive),
            "Si la archivas, se para y se corta lo que esté haciendo. Su carpeta se queda.",
            vec!["Cancelar", "Parar y archivar"],
            "Cancelar",
        ),
    ] {
        let asked = ask(motive);
        assert_eq!(asked.title, title);
        assert_eq!(words(&asked), (text.to_owned(), labels, first));
    }
    // De una a medio crear no queda nada que reanudar.
    let creating = photo([info(7, Phase::Creating)]);
    let question = stop_question(&creating.list[0], Stopping::Stop).unwrap();
    let half = asked(Some(&creating), Motive::Stop(ONE_ID)).unwrap();
    assert_eq!(half.title, question);
    assert_eq!(half.text, "Si la paras, no se crea.");

    let cancel = ["Cancelar", "Cerrar Termigod"];
    let of = |working: usize, creating: usize| {
        let mut list = vec![agent(1, SessionState::Idle), info(2, Phase::Starting)];
        list.push(info(3, Phase::Stopped(Stopped::Closed)));
        let ids = 10_u64..;
        list.extend((ids.clone().take(working)).map(|id| agent(id, WORKING)));
        list.extend((ids.skip(50).take(creating)).map(|id| info(id, Phase::Creating)));
        asked(Some(&photo(list)), Motive::Window)
    };
    assert_eq!(of(0, 0), None);
    for (working, creating, title, text) in [
        (
            1,
            0,
            "Hay una sesión trabajando",
            "se corta lo que esté haciendo. Se puede reanudar después.",
        ),
        (
            3,
            0,
            "Hay 3 sesiones trabajando",
            "se corta lo que estén haciendo. Se pueden reanudar después.",
        ),
        (0, 1, "Se está preparando una sesión", "no se crea."),
        (0, 2, "Se están preparando 2 sesiones", "no se crean."),
        (
            1,
            1,
            "Hay una sesión trabajando",
            "se corta lo que esté haciendo. Se puede reanudar después. Otra se está preparando, y no se crea.",
        ),
        (
            2,
            2,
            "Hay 2 sesiones trabajando",
            "se corta lo que estén haciendo. Se pueden reanudar después. Otras 2 se están preparando, y no se crean.",
        ),
    ] {
        let asked = of(working, creating).unwrap();
        assert_eq!(asked.title, title);
        let text = format!("Si cierras Termigod, {text}");
        assert_eq!(words(&asked), (text, cancel.into(), "Cancelar"));
    }
}

/// Lo que corta algo, o puede cortarlo, pregunta cuando pregunta la barra de sesiones, y con sus
/// palabras: al parar, al archivar y al cerrar la ventana. Cerrar un panel no corta nada, y solo
/// pregunta si algo suyo trabaja, aunque su estado diga otra cosa.
#[test]
fn de_que_se_pregunta() {
    let close = Motive::Close(PANEL, ONE_ID);
    let stop = [
        (Motive::Stop(ONE_ID), Stopping::Stop),
        (Motive::Archive(ONE_ID), Stopping::Archive),
    ];
    for motive in [close, stop[0].0, stop[1].0, Motive::Window] {
        assert_eq!(asked(None, motive), None);
        assert_eq!(asked(Some(&photo([])), motive), None);
    }
    let phases = [
        Phase::Creating,
        Phase::Starting,
        Phase::Agent(SessionState::Unknown),
        Phase::Agent(SessionState::Working),
        Phase::Agent(SessionState::NeedsAnswer { reason: None }),
        Phase::Agent(SessionState::ReadyForReview { failed: false }),
        Phase::Agent(SessionState::Idle),
        Phase::Agent(SessionState::Ended { exit_code: None }),
        Phase::Stopped(Stopped::Closed),
    ];
    let mut count = 0;
    for phase in phases {
        for is_working in [false, true] {
            let mut one = info(7, phase.clone());
            one.is_working = is_working;
            let list = photo([one.clone()]);
            let title = |motive| Some(asked(Some(&list), motive)?.title.to_string());
            for (motive, stopping) in stop {
                assert_eq!(title(motive), stop_question(&one, stopping), "{phase:?}");
            }
            let is_cut = stop_question(&one, Stopping::Stop).is_some();
            assert_eq!(title(Motive::Window).is_some(), is_cut, "{phase:?}");
            assert_eq!(title(close).is_some(), is_working, "{phase:?}");
            count += usize::from(is_cut);
        }
    }
    // Las nueve si trabajan y, sin trabajar, tres.
    assert_eq!(count, 12);
    // Un nombre no le da la vuelta a la pregunta.
    let mut odd = agent(7, SessionState::Working);
    odd.name = "a\u{202E}b".to_owned();
    let asked = asked(Some(&photo([odd])), close).unwrap();
    assert_eq!(asked.title, "«\u{2068}ab\u{2069}» está trabajando");
}

/// Al cerrar la ventana se dice de las que se cortarían lo que se sabe de ellas, y nada más.
#[test]
fn lo_que_se_dice_de_las_que_se_cortan() {
    const WAITS: SessionState = SessionState::NeedsAnswer { reason: None };
    const WORKS: SessionState = SessionState::Working;
    const SILENT: SessionState = SessionState::Unknown;
    for (states, title) in [
        (&[WAITS][..], "Hay una sesión que espera tu respuesta"),
        (&[WAITS, WAITS], "Hay 2 sesiones que esperan tu respuesta"),
        (&[SILENT], "Hay una sesión que no dice si está trabajando"),
        (
            &[SILENT, SILENT, SILENT],
            "Hay 3 sesiones que no dicen si están trabajando",
        ),
        (&[WORKS, WAITS], "Hay 2 sesiones que pueden estar a medias"),
        (
            &[SILENT, WAITS, WORKS],
            "Hay 3 sesiones que pueden estar a medias",
        ),
    ] {
        let of = |states: &[SessionState]| {
            let list = (10_u64..).zip(states);
            let mut list: Vec<_> = list.map(|(id, state)| agent(id, *state)).collect();
            // Esta no se corta, y no se cuenta.
            list.push(agent(7, SessionState::Idle));
            list
        };
        let ask = |list: Vec<_>| asked(Some(&photo(list)), Motive::Window).unwrap();
        let asked = ask(of(states));
        assert_eq!(asked.title, title);
        let cut = match states {
            [_] => "se corta lo que esté haciendo. Se puede reanudar después.",
            _ => "se corta lo que estén haciendo. Se pueden reanudar después.",
        };
        assert_eq!(asked.text, format!("Si cierras Termigod, {cut}"));
        // Con algo suyo en marcha, trabajan, estén en lo que estén.
        let mut busy = of(states);
        for one in busy.iter_mut().filter(|one| one.id != ONE_ID) {
            one.is_working = true;
        }
        let asked = ask(busy);
        let title = asked.title.as_ref();
        assert!(
            title.ends_with("sesión trabajando") || title.ends_with("sesiones trabajando"),
            "{title}"
        );
    }
}

// Cerrar un panel, parar y archivar.

/// La cruz y el atajo preguntan si trabaja, y cada respuesta hace lo suyo. Si no trabaja, o es un
/// terminal, se cierra sin más.
#[gpui::test]
fn cerrar_el_panel_de_una_que_trabaja(cx: &mut TestAppContext) {
    let mut bench = working(cx);
    let stop = SessionCommand::Stop { session: ONE_ID };
    for (answer, closes, orders) in [
        ("Cancelar", false, vec![]),
        ("Cerrar el panel", true, vec![]),
        ("Pararla y cerrar", true, vec![stop]),
    ] {
        for by_cross in [true, false] {
            if by_cross {
                bench.click_on("close-5");
            } else {
                bench.press(&keys("panel.close"));
                bench.release("w");
            }
            assert_eq!(bench.asks().as_deref(), Some(TITLE));
            assert!(bench.panels().contains(&PANEL));
            assert_eq!(bench.asked(), []);
            bench.choose(answer);
            assert_eq!(bench.asks(), None);
            assert_eq!(bench.asked(), orders, "{answer}");
            assert_eq!(!bench.panels().contains(&PANEL), closes, "{answer}");
            if closes {
                let layout = layout();
                bench.update(|shell, window, cx| {
                    shell.layouts.change(layout);
                    shell.apply(window, cx);
                    shell.go_to_session(ONE_ID, window, cx);
                });
                bench.opened(7, "otra vez");
            }
            bench.assert_view_focused(PANEL);
        }
    }
    for cross in ["close-6", "close-1"] {
        bench.click_on(cross);
        assert_eq!(bench.asks(), None);
    }
    assert_eq!(bench.panels(), [PANEL]);
}

/// Parar y archivar preguntan si se corta algo o no se sabe, y si no, no.
#[gpui::test]
fn parar_y_archivar(cx: &mut TestAppContext) {
    let session = ONE_ID;
    for (action, answer, stopping, order) in [
        (
            "session.stop",
            "Parar",
            Stopping::Stop,
            SessionCommand::Stop { session },
        ),
        (
            "session.archive",
            "Parar y archivar",
            Stopping::Archive,
            SessionCommand::Archive { session },
        ),
    ] {
        let mut bench = working(cx);
        let choose = |bench: &mut Bench| {
            let entry = crate::actions::ACTIONS.iter();
            let entry = entry.clone().find(|entry| entry.name == action).unwrap();
            bench.update(|shell, window, cx| (entry.run)(shell, window, cx));
        };
        choose(&mut bench);
        let question = |state| Some(stops(state, stopping));
        assert_eq!(bench.asks(), question(SessionState::Working));
        assert_eq!(bench.focused_answer(), Some("Cancelar"));
        assert_eq!(bench.asked(), []);
        // Mientras no se conteste, lo que dice es lo de ahora.
        bench.sessions([agent(7, SessionState::Unknown)]);
        assert_eq!(bench.asks(), question(SessionState::Unknown));
        bench.choose(answer);
        assert_eq!(bench.asked(), std::slice::from_ref(&order));
        assert!(bench.panels().contains(&PANEL));

        bench.sessions([agent(7, SessionState::Idle)]);
        choose(&mut bench);
        assert_eq!(bench.asks(), None);
        assert_eq!(bench.asked(), [order]);
        bench.cx.update(|window, _| window.remove_window());
    }
}

/// Si mientras tanto deja de haber de qué preguntar, se quita sola y no hace nada. Si cambia
/// cuántas son, lo dice.
#[gpui::test]
fn la_pregunta_sigue_a_la_foto(cx: &mut TestAppContext) {
    let mut bench = working(cx);
    let three = || [7, 8, 9].map(|id| agent(id, SessionState::Working));
    bench.press(&keys("panel.close"));
    assert_eq!(bench.asks().as_deref(), Some(TITLE));
    let mut renamed = agent(7, SessionState::Working);
    renamed.name = "Con otro nombre".to_owned();
    bench.sessions([renamed]);
    let title = "«\u{2068}Con otro nombre\u{2069}» está trabajando";
    assert_eq!(bench.asks().as_deref(), Some(title));
    bench.sessions([agent(7, SessionState::Idle)]);
    assert_eq!(bench.asks(), None);
    assert!(bench.panels().contains(&PANEL));
    bench.assert_view_focused(PANEL);

    bench.sessions(three());
    assert!(!bench.ask_to_close());
    let title = |bench: &mut Bench| bench.asks().unwrap_or_default();
    assert_eq!(title(&mut bench), "Hay 3 sesiones trabajando");
    let question = bench.question().unwrap();
    let renders = |bench: &mut Bench| bench.cx.read(|cx| question.read(cx).renders());
    bench.pass(motion::DURATION_SLOW);
    let before = renders(&mut bench);
    bench.sessions([agent(7, SessionState::Working)]);
    assert_eq!(title(&mut bench), "Hay una sesión trabajando");
    // Y se ve, que está guardada pintada.
    assert!(renders(&mut bench) > before);
    bench.sessions([agent(7, SessionState::Idle)]);
    assert_eq!(title(&mut bench), "");
    assert_eq!(bench.asked(), []);

    // La sesión se quita, o se archiva desde la barra, con la pregunta puesta.
    bench.sessions(three());
    bench.press(&keys("panel.close"));
    let mut archived = agent(7, SessionState::Working);
    archived.archived = true;
    bench.sessions([archived]);
    assert_eq!(bench.asks(), None);
    assert!(!bench.panels().contains(&PANEL));
    assert!(bench.focused().is_some());
}

/// Un lector de pantalla oye que es algo que hay que contestar, lo que se pregunta y qué pasa si se
/// contesta. Si cambia con la foto, también lo que se oye.
#[gpui::test]
fn la_pregunta_en_voz_alta(cx: &mut TestAppContext) {
    let mut bench = working(cx);
    let heard = |bench: &mut Bench| {
        let question = bench.question().unwrap();
        (bench.cx).update(|_, cx| question.update(cx, |question, cx| question.heard(cx)))
    };
    let alert = |title: &str, text: &str| {
        let says = [title, text].map(|text| Some(text.to_owned()));
        (Some(Role::AlertDialog), says)
    };
    bench.press(&keys("panel.close"));
    let text =
        "Si cierras el panel, la sesión sigue en marcha. La encuentras en la barra de sesiones.";
    assert_eq!(heard(&mut bench), alert(TITLE, text));

    assert!(!bench.ask_to_close());
    bench.sessions([7, 8].map(|id| agent(id, SessionState::Working)));
    let text = "Si cierras Termigod, se corta lo que estén haciendo. Se pueden reanudar después.";
    let two = alert("Hay 2 sesiones trabajando", text);
    assert_eq!(heard(&mut bench), two);
}

// Con el teclado y con el ratón.

/// Intro pulsa el que tiene el foco, el tabulador da la vuelta sin salir, y Escape cancela sin
/// que le llegue al agente, que se interrumpiría.
#[gpui::test]
fn la_pregunta_con_el_teclado(cx: &mut TestAppContext) {
    let mut bench = working(cx);
    bench.press(&keys("panel.close"));
    bench.release("w");
    let [cancel, stop, close] = ["Cancelar", "Pararla y cerrar", "Cerrar el panel"];
    assert_eq!(bench.focused_answer(), Some(close));
    for (key, now) in [
        ("tab", cancel),
        ("tab", stop),
        ("tab", close),
        ("shift-tab", stop),
        ("shift-tab", cancel),
        ("shift-tab", close),
    ] {
        bench.press(key);
        assert_eq!(bench.focused_answer(), Some(now), "{key}");
    }
    bench.sent();
    bench.press("escape");
    bench.hold_on("escape");
    assert_eq!(bench.asks(), None);
    bench.assert_view_focused(PANEL);
    // De la vista no se ven las órdenes: que se la quede otro es que no le ha llegado.
    let held = bench.update(|shell, _, _| shell.held_key.clone());
    assert_eq!(held.as_deref(), Some("escape"));
    bench.release("escape");

    bench.press(&keys("panel.close"));
    bench.release("w");
    bench.press("enter");
    bench.release("enter");
    assert_eq!(bench.asks(), None);
    assert!(!bench.panels().contains(&PANEL));
    assert_eq!(bench.asked(), []);
}

/// El Intro con el que se elige en la paleta, si sigue apretado, no contesta la pregunta que se
/// abre después.
#[gpui::test]
fn un_intro_apretado_no_contesta(cx: &mut TestAppContext) {
    let mut bench = working(cx);
    bench.open_palette();
    bench.search("cerrar el panel");
    bench.press("enter");
    assert_eq!(bench.asks().as_deref(), Some(TITLE));
    bench.hold_on("enter");
    bench.release("enter");
    assert_eq!(bench.asks().as_deref(), Some(TITLE));
    assert!(bench.panels().contains(&PANEL));
    // Soltado y vuelto a pulsar, sí.
    bench.press("enter");
    bench.release("enter");
    assert!(!bench.panels().contains(&PANEL));
}

/// El segundo clic de un doble clic no contesta: ni dentro, donde caería en un botón, ni fuera,
/// que es cancelar. Uno solo fuera, sí.
#[gpui::test]
fn un_doble_clic_no_contesta(cx: &mut TestAppContext) {
    let mut bench = working(cx);
    let cross = bench.at("close-5");
    bench.click_at(cross, 1);
    bench.click_at(cross, 2);
    assert_eq!(bench.asks().as_deref(), Some(TITLE));
    for answer in ["answer-0", "answer-1", "answer-2", "question"] {
        let at = bench.at(answer);
        bench.click_at(at, 2);
        assert_eq!(bench.asks().as_deref(), Some(TITLE), "{answer}");
    }
    // Dentro, donde no hay botón, no hace nada.
    let inside = bench.bounds("question".to_owned()).unwrap();
    let corner = inside.origin + point(px(4.), px(4.));
    bench.click_at(corner, 1);
    assert!(bench.asks().is_some());
    bench.click_at(cross, 1);
    assert_eq!(bench.asks(), None);
    assert!(bench.panels().contains(&PANEL));
    assert_eq!(bench.asked(), []);
}

/// Otro atajo la deja sin contestar y hace lo suyo, y la paleta también. La rueda y los clics no
/// llegan a lo de debajo.
#[gpui::test]
fn un_atajo_con_la_pregunta_abierta(cx: &mut TestAppContext) {
    let mut bench = working(cx);
    bench.press(&keys("panel.close"));
    bench.press(&keys("panel.focus_right"));
    assert_eq!(bench.asks(), None);
    bench.assert_view_focused(ONE);
    bench.click_on("close-5");
    // El panel que tenía el foco lo sigue teniendo a todos los efectos.
    assert_eq!(bench.focused(), Some(ONE));
    bench.press(&keys("palette.open"));
    assert_eq!(bench.asks(), None);
    assert!(bench.palette().is_some());
    // En Linux, sin soltarla sería la misma tecla, que se repite.
    bench.release("p");
    bench.press(&keys("palette.open"));
    assert!(bench.palette().is_none());
    bench.assert_view_focused(ONE);
    assert!(bench.panels().contains(&PANEL));
}

// Cerrar la ventana.

/// Con algo trabajando pregunta una vez, y al contestar que sí se cierra sin volver a preguntar.
#[gpui::test]
fn cerrar_la_ventana(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx, layout());
    bench.cx.update(|window, _| window.activate_window());
    // Sin foto, sin sesiones y sin ninguna trabajando.
    assert!(bench.ask_to_close());
    for list in [vec![], vec![agent(7, SessionState::Idle)]] {
        bench.sessions(list);
        assert!(bench.ask_to_close());
    }
    // Las de otra ventana de Termigod no son cosa de esta: no se sabe que trabajen.
    let mut other = photo([info(7, Phase::Stopped(Stopped::Closed))]);
    other.access = Access::OtherApp;
    bench.event(Event::Sessions(other.into()));
    assert!(bench.ask_to_close());

    bench.sessions([agent(7, SessionState::Working), info(9, Phase::Creating)]);
    assert!(!bench.ask_to_close());
    assert_eq!(bench.asks().as_deref(), Some("Hay una sesión trabajando"));
    assert_eq!(bench.focused_answer(), Some("Cancelar"));
    bench.choose("Cancelar");
    assert_eq!(bench.cx.windows().len(), 1);
    bench.pass(AGAIN * 2);
    assert!(!bench.ask_to_close(), "cancelar es que no");
    bench.choose("Cerrar Termigod");
    assert_eq!(bench.cx.windows().len(), 0);
}

/// Pedirlo otra vez cierra, pasado un rato: si no se pudiera contestar, la app no se podría
/// cerrar. Con la tecla apretada no se llega nunca, tarde lo que tarde en empezar a repetirse.
#[gpui::test]
fn pedirlo_otra_vez_cierra(cx: &mut TestAppContext) {
    let mut bench = working(cx);
    for first in [250, 500, 1000] {
        assert!(!bench.ask_to_close());
        bench.pass(Duration::from_millis(first));
        for _ in 0..60 {
            assert!(!bench.ask_to_close(), "{first}");
            bench.pass(Duration::from_millis(33));
        }
        assert!(bench.asks().is_some());
        bench.press("escape");
        bench.release("escape");
    }
    // Un doble clic en la cruz tampoco.
    assert!(!bench.ask_to_close());
    bench.pass(Duration::from_millis(300));
    assert!(!bench.ask_to_close());
    bench.pass(AGAIN);
    assert!(bench.ask_to_close());
}

/// La pregunta de otra cosa no cuenta como la de cerrar: se cambia por ella.
#[gpui::test]
fn la_de_cerrar_la_ventana_quita_la_que_hubiera(cx: &mut TestAppContext) {
    let mut bench = working(cx);
    bench.press(&keys("panel.close"));
    bench.pass(AGAIN * 2);
    assert!(!bench.ask_to_close());
    assert_eq!(bench.asks().as_deref(), Some("Hay una sesión trabajando"));
    bench.press("escape");
    bench.assert_view_focused(PANEL);
}

/// Con el agente acabado mientras se pregunta, o el núcleo parado, se cierra sin más. Y la ventana
/// escondida o detrás pasa delante para que se vea la pregunta.
#[gpui::test]
fn cerrar_cuando_ya_no_hay_nada_que_perder(cx: &mut TestAppContext) {
    let mut bench = working(cx);
    let hidden = WindowVisibility::Hidden;
    bench.cx.deactivate_window();
    bench.cx.simulate_visibility_change(hidden);
    assert!(!bench.ask_to_close());
    assert!(bench.cx.update(|window, _| window.is_window_active()));
    bench
        .cx
        .simulate_visibility_change(WindowVisibility::Visible);
    assert!(bench.asks().is_some());
    bench.sessions([agent(7, SessionState::Idle)]);
    assert!(bench.ask_to_close());

    bench.sessions([agent(7, SessionState::Working)]);
    assert!(!bench.ask_to_close());
    bench.event(Event::Stopped);
    assert_eq!(bench.asks(), None);
    assert!(bench.ask_to_close());
}

// Cómo se ve.

/// Entra subiendo desde un poco más abajo y se va por donde vino, cada cosa con su curva y su
/// duración. Abierta y quieta no se pinta, tampoco con un agente escribiendo debajo.
#[gpui::test]
fn entra_y_se_va_con_su_curva(cx: &mut TestAppContext) {
    let mut bench = working(cx);
    let top = |bench: &mut Bench| Some(bench.bounds("question".to_owned())?.top());
    let rest = sizes::BAR_HEIGHT * 2.;
    let (enter, exit) = (motion::EASING_ENTER.curve(), motion::EASING_EXIT.curve());
    bench.press(&keys("panel.close"));
    for frame in 0..=20 {
        let time = (16. * frame as f32 / 280.).min(1.);
        let expected = rest + px(8.) * (1. - enter(time));
        let now = top(&mut bench).unwrap();
        assert!((now - expected).abs() <= px(0.5), "{frame}: {now:?}");
        bench.frames(1);
    }
    let whole = bench.bounds("question".to_owned()).unwrap();
    assert_eq!(whole.size.width, crate::palette::WIDTH);
    let theme = bench.cx.read(Theme::of);
    let painted = bench.painted(whole);
    // GPUI pinta el fondo y el borde por separado.
    let panel = theme.surface.panel.into();
    assert!(painted.iter().any(|quad| quad.background == panel));
    let border = Hsla::from(theme.border.separator);
    assert!(painted.iter().any(|quad| quad.border_color == border));
    for answer in ["answer-0", "answer-1", "answer-2"] {
        let button = bench.bounds(answer.to_owned()).unwrap();
        assert_eq!(button.size.height, sizes::CONTROL);
    }

    let question = bench.question().unwrap();
    let renders = |bench: &mut Bench| bench.cx.read(|cx| question.read(cx).renders());
    let before = renders(&mut bench);
    bench.opened(7, "escribe");
    bench.sessions([
        agent(7, SessionState::Working),
        agent(8, SessionState::Unknown),
    ]);
    assert_eq!(bench.frames(30), 0);
    assert_eq!(renders(&mut bench), before);

    bench.press("escape");
    for frame in 0..12 {
        let expected = rest + px(8.) * exit(16. * frame as f32 / 180.);
        let now = top(&mut bench).expect("se ha ido antes");
        assert!((now - expected).abs() <= px(0.5), "{frame}: {now:?}");
        bench.frames(1);
    }
    assert_eq!(top(&mut bench), None);
}

/// En una ventana estrecha cabe entera, y con el movimiento reducido está ya en su sitio.
#[gpui::test]
fn la_pregunta_en_una_ventana_estrecha(cx: &mut TestAppContext) {
    let mut bench = working(cx);
    bench.cx.update(|_, cx| cx.set_reduce_motion(true));
    bench.cx.simulate_resize(size(px(360.), px(480.)));
    bench.press(&keys("panel.close"));
    let whole = bench.bounds("question".to_owned()).unwrap();
    assert_eq!(whole.top(), sizes::BAR_HEIGHT * 2.);
    assert!(whole.left() >= px(0.) && whole.right() <= px(360.));
    for answer in ["answer-0", "answer-1", "answer-2"] {
        let button = bench.bounds(answer.to_owned()).unwrap();
        assert!(button.right() <= whole.right() && button.bottom() <= whole.bottom());
    }
    bench.press("escape");
    assert_eq!(bench.bounds("question".to_owned()), None);
}
