//! Pegar solo si el programa sabe que es un pegado, y pulsar Intro solo si se sigue viendo
//! y nadie ha tecleado.
//!
//! Las historias de lo que se teclea están en `src/typing.rs`, sin terminal. Aquí se
//! comprueba qué le llega al programa, y que el actor lo ve todo en su orden.

use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use tg_types::TerminalId;
use tg_vt::{
    CellPixels, InputEvent, Key, Modifiers, MouseButton, MouseEvent, MouseEventKind, Scroll,
};

use super::fake::{Fake, Program};
use super::status::says;
use super::support::{Viewer, cell_px, key, paste, poll, size, wait, wait_for};
use crate::inbox::CHUNK;
use crate::{PasteId, Pasted, Result, Since, Submitted, TerminalHost, TypedSince};

/// El programa pide el pegado entre corchetes.
const BRACKETS: &str = "\x1b[?2004h";
/// Lo que enseña cuando ha recibido un pegado largo.
const SIGN: &str = "[Pasted text";
/// Que no se puede confundir con nada de lo demás.
const BATCH: &str = "LO QUE SE PEGA";

const ENTER: &str = r"\r";

/// Un programa de mentira que pide los corchetes, en su terminal.
struct Desk {
    fake: Fake,
    id: TerminalId,
    program: Arc<Program>,
}

impl Desk {
    fn new() -> Self {
        let desk = Self::silent();
        desk.says(BRACKETS);
        desk
    }

    /// Uno que no pide nada.
    fn silent() -> Self {
        let fake = Fake::new();
        let (id, program) = fake.open();
        Self { fake, id, program }
    }

    /// El programa escribe eso, y se espera a que esté procesado.
    #[track_caller]
    fn says(&self, text: &str) {
        let before = self.program.take_input();
        assert_eq!(before, "", "había algo sin mirar");
        self.program.write(format!("{text}\x1b[c"));
        self.program.wait_input(r"ESC[?62;22c");
    }

    fn try_paste(&self, parts: &[&str], sign: &str) -> Result<Pasted> {
        let parts = parts.iter().map(|&part| part.to_owned()).collect();
        wait(self.fake.host.paste_framed(self.id, parts, sign.to_owned()))
    }

    /// Pega un lote. Da también si ya había algo tecleado.
    #[track_caller]
    fn paste(&self) -> (PasteId, bool) {
        let pasted = self.try_paste(&[BATCH], SIGN).unwrap();
        let Pasted::Done {
            paste,
            typed_before,
        } = pasted
        else {
            panic!("{pasted:?}");
        };
        let expected = format!("ESC[200~{BATCH}ESC[201~");
        assert_eq!(self.program.take_input(), expected);
        (paste, typed_before)
    }

    /// Lo mismo, y el programa lo enseña.
    #[track_caller]
    fn paste_seen(&self) -> PasteId {
        let (paste, typed_before) = self.paste();
        assert!(!typed_before);
        self.says("\r\n[Pasted text #1 +3 lines]");
        paste
    }

    #[track_caller]
    fn since(&self, paste: PasteId) -> Since {
        wait(self.fake.host.since(self.id, paste)).unwrap()
    }

    #[track_caller]
    fn is_seen(&self, paste: PasteId) -> bool {
        self.since(paste).seen
    }

    /// Pulsa Intro, y comprueba que al programa le llega solo si dice que sí.
    #[track_caller]
    fn submit(&self, paste: PasteId) -> Submitted {
        let submitted = wait(self.fake.host.submit(self.id, paste)).unwrap();
        let expected = match submitted {
            Submitted::Pressed => ENTER,
            _ => "",
        };
        assert_eq!(self.program.take_input(), expected, "{submitted:?}");
        submitted
    }

    /// Pide `order` con `late` ya leído y sin procesar.
    #[track_caller]
    fn before_reading<T>(&self, late: &str, order: impl Future<Output = T>) -> T {
        let gate = self.fake.control.shut_gate();
        // Con esto se para, y lo demás se queda en la cola.
        self.program.write("a");
        self.fake.control.wait_at_gate();
        self.program.write(late);
        self.program.wait_read();
        let mut order = pin!(order);
        assert!(poll(order.as_mut()).is_pending());
        drop(gate);
        wait(order)
    }

    /// El usuario hace eso, y el programa lo recibe.
    #[track_caller]
    fn input(&self, event: InputEvent) {
        wait(self.fake.host.input(self.id, event)).unwrap();
        assert_ne!(self.program.take_input(), "");
    }

    #[track_caller]
    fn enter(&self) {
        self.input(key(Key::Enter, Modifiers::NONE));
    }

    #[track_caller]
    fn scroll(&self, to: Scroll) {
        wait(self.fake.host.scroll(self.id, to)).unwrap();
    }

    #[track_caller]
    fn resize(&self, cols: u16, rows: u16) {
        wait(self.fake.host.resize(self.id, size(cols, rows), cell_px())).unwrap();
    }
}

fn seen(typed: TypedSince) -> Since {
    Since { seen: true, typed }
}

fn not_seen(typed: TypedSince) -> Since {
    Since { seen: false, typed }
}

// --- Pegar ---

#[test]
fn sin_los_corchetes_no_le_llega_ni_un_byte() {
    let desk = Desk::silent();
    let refuse = || {
        for parts in [&["hola"][..], &["una línea", "dos\nlíneas"]] {
            let pasted = desk.try_paste(parts, SIGN).unwrap();
            assert_eq!(pasted, Pasted::NoBrackets);
            assert_eq!(desk.program.take_input(), "");
        }
    };
    refuse();
    // Cuenta lo que tenga pedido en ese momento.
    desk.says(BRACKETS);
    let (first, _) = desk.paste();
    desk.says("\x1b[?2004l");
    refuse();
    // Lo que no se ha pegado no es algo tecleado, ni cambia nada del pegado de antes.
    assert_eq!(desk.since(first), not_seen(TypedSince::Nothing));
}

#[test]
fn cada_trozo_llega_entero_y_entre_sus_corchetes() {
    let desk = Desk::new();
    let parts = [
        "Aplica estos comentarios.",
        "1. ñ 漢 👨‍👩‍👧\n\tdos\n",
        "",
        "fin",
    ];
    let pasted = desk.try_paste(&parts, SIGN).unwrap();
    let Pasted::Done {
        typed_before: false,
        ..
    } = pasted
    else {
        panic!("{pasted:?}");
    };
    let written = desk.fake.control.take_log(&[]);
    let written: Vec<_> = written
        .iter()
        .filter(|call| call.starts_with("escribe ESC[200~"))
        .collect();
    // De una vez: o va todo, o no va nada.
    assert_eq!(written.len(), 1, "{written:?}");
    let expected = [parts[0], parts[1], parts[3]].map(|part| format!("\x1b[200~{part}\x1b[201~"));
    let expected = tg_testkit::show(expected.concat().as_bytes());
    assert_eq!(desk.program.take_input(), expected);
}

/// Nada de lo que lleve el texto cierra los corchetes ni hace de tecla. El núcleo solo
/// quita algunos: deja pasar un Intro y los de 8 bits, que también pueden abrir una
/// secuencia.
#[test]
fn los_caracteres_de_control_no_hacen_nada() {
    let desk = Desk::new();
    let controls: Vec<char> = ('\0'..='\u{ff}')
        .filter(|character| character.is_control() && !"\n\t".contains(*character))
        .collect();
    assert_eq!(controls.len(), 30 + 1 + 32);
    for control in controls {
        let text = format!("a{control}[201~{control}\n\tñ");
        let pasted = desk.try_paste(&[&text], SIGN).unwrap();
        assert!(matches!(pasted, Pasted::Done { .. }), "{pasted:?}");
        let expected = tg_testkit::show("\x1b[200~a [201~ \n\tñ\x1b[201~".as_bytes());
        assert_eq!(desk.program.take_input(), expected, "{control:?}");
    }
}

#[test]
fn sin_nada_que_pegar_es_un_error() {
    let desk = Desk::new();
    for parts in [&[][..], &["", ""]] {
        let error = desk.try_paste(parts, SIGN).unwrap_err();
        assert_eq!(error.operation(), "pegar en term-1");
        assert_eq!(error.detail(), "no hay nada que pegar");
        assert!(!error.is_closed());
        assert_eq!(desk.program.take_input(), "");
    }
    assert!(!desk.paste().1);
}

/// Hay programas que no enseñan nada que se pueda buscar. Se les pega, y nada más.
#[test]
fn sin_senal_se_pega_y_no_se_pulsa_nunca() {
    for sign in ["", " "] {
        let desk = Desk::new();
        let pasted = desk.try_paste(&[BATCH], sign).unwrap();
        let Pasted::Done { paste, .. } = pasted else {
            panic!("{pasted:?}");
        };
        assert_ne!(desk.program.take_input(), "");
        // Más espacios que antes, y más texto.
        desk.says("algo más  \r\n y más");
        assert_eq!(desk.since(paste), not_seen(TypedSince::Nothing));
        assert_eq!(desk.submit(paste), Submitted::NotSeen);
    }
}

#[test]
fn se_sabe_si_ya_habia_algo_tecleado() {
    let desk = Desk::new();
    let typed = |desk: &Desk| desk.paste().1;
    assert!(!typed(&desk));
    // El propio pegado sigue ahí, sin mandar.
    assert!(typed(&desk));
    desk.enter();
    assert!(typed(&desk));
    desk.enter();
    desk.says(&says("working", ""));
    assert!(!typed(&desk));
    // Lo que no le llega no cuenta: el ratón, si no lo pide.
    let desk = Desk::new();
    let click = InputEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Press(MouseButton::Left),
        mods: Modifiers::NONE,
        col: 0,
        row: 0,
    });
    wait(desk.fake.host.input(desk.id, click.clone())).unwrap();
    // Ni lo que no ha cabido.
    desk.program.full.store(true, Ordering::Relaxed);
    wait(desk.fake.host.input(desk.id, paste("a"))).unwrap_err();
    desk.program.full.store(false, Ordering::Relaxed);
    assert!(!typed(&desk));
    // Y si lo pide, sí.
    let desk = Desk::new();
    desk.says("\x1b[?1000h");
    desk.input(click);
    assert!(typed(&desk));
}

#[test]
fn una_mencion_es_algo_tecleado() {
    let desk = Desk::new();
    let paste = desk.paste_seen();
    wait(desk.fake.host.mark_typed(desk.id)).unwrap();
    assert_eq!(desk.program.take_input(), "");
    assert_eq!(desk.since(paste), seen(TypedSince::More));
    assert_eq!(desk.submit(paste), Submitted::Typed);
    let desk = Desk::new();
    wait(desk.fake.host.mark_typed(desk.id)).unwrap();
    assert!(desk.paste().1);
}

/// Como al teclear. La señal se cuenta en la pantalla, y no en lo que se esté mirando.
#[test]
fn pegar_vuelve_a_la_pantalla() {
    let desk = Desk::new();
    let mut viewer = Viewer::attach(&desk.fake.host, desk.id);
    desk.says(&format!("[Pasted text #0]{}", "\r\n".repeat(40)));
    desk.scroll(Scroll::To(0));
    viewer.until_text(SIGN);
    let paste = desk.paste_seen();
    viewer.until("la pantalla", |viewer| viewer.screen.lines_below() == 0);
    // La que se estaba mirando no contaba.
    assert!(desk.is_seen(paste));
    // Si no se pega, no se mueve.
    desk.says("\x1b[?2004l");
    desk.scroll(Scroll::To(0));
    let pasted = desk.try_paste(&["hola"], SIGN).unwrap();
    assert_eq!(pasted, Pasted::NoBrackets);
    let screen = Viewer::attach(&desk.fake.host, desk.id).screen;
    assert_eq!(screen.top_line, 0);
}

/// Si ya no se puede volver abajo, el pegado está hecho igual, y un error diría que no.
#[test]
fn si_no_se_puede_volver_abajo_el_pegado_vale() {
    let desk = Desk::new();
    desk.says(&"\r\n".repeat(40));
    desk.scroll(Scroll::To(0));
    desk.fake.control.fail_scroll.store(true, Ordering::Relaxed);
    let (paste, _) = desk.paste();
    desk.says("\r\n[Pasted text #1]");
    // Y sigue subido, así que no se ve.
    assert!(!desk.is_seen(paste));
    desk.scroll(Scroll::Bottom);
    assert!(desk.is_seen(paste));
}

// --- Pulsar Intro ---

#[test]
fn si_se_ve_y_nadie_ha_tecleado_pulsa_intro_una_sola_vez() {
    let next = paste("lo siguiente");
    let desk = Desk::new();
    let paste = desk.paste_seen();
    assert_eq!(desk.since(paste), seen(TypedSince::Nothing));
    // Preguntar no cambia nada.
    assert_eq!(desk.since(paste), seen(TypedSince::Nothing));
    assert_eq!(desk.submit(paste), Submitted::Pressed);
    assert_eq!(desk.since(paste), seen(TypedSince::Enter));
    assert_eq!(desk.submit(paste), Submitted::Typed);
    // Cuando el programa se pone a trabajar ya no queda nada en su cuadro, y lo que se
    // teclee después es otra cosa.
    desk.says(&says("working", ""));
    desk.input(next);
    assert_eq!(desk.since(paste), seen(TypedSince::Enter));
    assert_eq!(desk.submit(paste), Submitted::Typed);
}

#[test]
fn si_se_teclea_entre_pegar_y_pulsar_no_se_pulsa() {
    for (event, typed) in [
        (key(Key::Char('a'), Modifiers::NONE), TypedSince::More),
        (key(Key::Escape, Modifiers::NONE), TypedSince::More),
        (paste("más"), TypedSince::More),
        (key(Key::Enter, Modifiers::SHIFT), TypedSince::More),
        // Lo ha mandado el usuario.
        (key(Key::Enter, Modifiers::NONE), TypedSince::Enter),
    ] {
        let desk = Desk::new();
        let paste = desk.paste_seen();
        desk.input(event.clone());
        assert_eq!(desk.since(paste), seen(typed), "{event:?}");
        assert_eq!(desk.submit(paste), Submitted::Typed, "{event:?}");
    }
}

#[test]
fn si_ya_habia_algo_tecleado_no_se_pulsa() {
    let desk = Desk::new();
    desk.input(key(Key::Char('a'), Modifiers::NONE));
    let (paste, typed_before) = desk.paste();
    assert!(typed_before);
    desk.says("\r\n[Pasted text #1 +3 lines]");
    assert_eq!(desk.since(paste), seen(TypedSince::Nothing));
    assert_eq!(desk.submit(paste), Submitted::Typed);
}

/// Quien llama ya lo mira, pero entre que lo mira y que llega la orden puede cambiar.
#[test]
fn si_el_programa_trabaja_o_espera_algo_no_se_pulsa() {
    let desk = Desk::new();
    let paste = desk.paste_seen();
    for busy in ["working", "blocked"] {
        desk.says(&says(busy, ""));
        assert_eq!(desk.since(paste), seen(TypedSince::Nothing));
        assert_eq!(desk.submit(paste), Submitted::Busy, "{busy}");
    }
    desk.says(&says("idle", ""));
    assert_eq!(desk.submit(paste), Submitted::Pressed);
}

// --- La señal ---

#[test]
fn la_senal_tiene_que_estar_mas_veces_que_antes() {
    let desk = Desk::new();
    desk.says("[Pasted text #1] [Pasted text #2]");
    let (paste, _) = desk.paste();
    // Las de antes no valen.
    assert!(!desk.is_seen(paste));
    assert_eq!(desk.submit(paste), Submitted::NotSeen);
    desk.says("\r\n[Pasted tex");
    assert!(!desk.is_seen(paste));
    desk.says("t #3]");
    assert!(desk.is_seen(paste));
    // Si la pantalla se ha vuelto a pintar sin las de antes, no se sabe cuál es.
    desk.says("\x1b[2J\x1b[H[Pasted text #3]");
    assert!(!desk.is_seen(paste));
    assert_eq!(desk.submit(paste), Submitted::NotSeen);
}

#[test]
fn si_algo_tapa_la_senal_no_se_pulsa() {
    let desk = Desk::new();
    let paste = desk.paste_seen();
    assert!(desk.is_seen(paste));
    desk.says("\x1b[2J\x1b[H> 1. Volver a como estaba\r\n  2. Cancelar");
    assert_eq!(desk.submit(paste), Submitted::NotSeen);
    desk.says("\x1b[2J\x1b[H[Pasted text #1 +3 lines]");
    assert_eq!(desk.submit(paste), Submitted::Pressed);
}

/// Cuenta la pantalla, y ni una línea más: lo que se ha ido al historial ya no está en el
/// cuadro de nadie.
#[test]
fn la_que_se_va_al_historial_ya_no_se_ve() {
    let desk = Desk::new();
    let paste = desk.paste_seen();
    // Está en la segunda línea, que pasa a ser la de arriba.
    desk.says("\x1b[24;1H\r\n");
    assert!(desk.is_seen(paste));
    desk.says("\r\n");
    assert!(!desk.is_seen(paste));
    assert_eq!(desk.submit(paste), Submitted::NotSeen);
}

/// El menú ya ha llegado al terminal, y le falta su turno: las órdenes van por delante. Lo
/// que decide por lo que se ve lo procesa antes, aunque sea más de un trozo.
#[test]
fn se_mira_con_todo_lo_que_haya_llegado() {
    let menu = "\x1b[2J\x1b[H> 1. Volver a como estaba";
    // Lo de delante no cambia nada en la pantalla.
    for idle in [0, CHUNK] {
        let late = "\x1b[m".repeat(idle) + menu;
        let desk = Desk::new();
        let paste = desk.paste_seen();
        let since = desk.before_reading(&late, desk.fake.host.since(desk.id, paste));
        assert_eq!(since.unwrap(), not_seen(TypedSince::Nothing));
        let desk = Desk::new();
        let paste = desk.paste_seen();
        let submitted = desk.before_reading(&late, desk.fake.host.submit(desk.id, paste));
        assert_eq!(submitted.unwrap(), Submitted::NotSeen);
        assert_eq!(desk.program.take_input(), "");
    }
}

/// El programa ya había dicho que trabaja cuando se pulsa Intro, y le falta su turno: ese
/// Intro no es el que le ha hecho trabajar, y lo tecleado puede haberse quedado en cola.
#[test]
fn un_intro_no_adelanta_a_lo_que_el_programa_ya_habia_dicho() {
    let working = says("working", "");
    // Lo tecleado antes de pegar.
    let desk = Desk::new();
    desk.input(key(Key::Char('h'), Modifiers::NONE));
    let enter = key(Key::Enter, Modifiers::NONE);
    let pressed = desk.fake.host.input(desk.id, enter.clone());
    desk.before_reading(&working, pressed).unwrap();
    assert_eq!(desk.program.take_input(), ENTER);
    desk.says(&says("idle", ""));
    let (paste, typed_before) = desk.paste();
    assert!(typed_before);
    desk.says("\r\n[Pasted text #1]");
    assert_eq!(desk.submit(paste), Submitted::Typed);
    // Y lo de después: hay un Intro y algo más.
    let desk = Desk::new();
    let paste = desk.paste_seen();
    let pressed = desk.fake.host.input(desk.id, enter);
    desk.before_reading(&working, pressed).unwrap();
    assert_eq!(desk.program.take_input(), ENTER);
    assert_eq!(desk.since(paste), seen(TypedSince::Enter));
    desk.input(key(Key::Char('a'), Modifiers::NONE));
    assert_eq!(desk.since(paste), seen(TypedSince::More));
}

/// Lo mismo al pegar: puede que acabe de quitar los corchetes.
#[test]
fn se_pega_con_los_modos_de_todo_lo_que_haya_llegado() {
    let desk = Desk::new();
    let (parts, sign) = (vec![BATCH.to_owned()], SIGN.to_owned());
    let pasted = desk.fake.host.paste_framed(desk.id, parts, sign);
    let pasted = desk.before_reading("\x1b[?2004l", pasted);
    assert_eq!(pasted.unwrap(), Pasted::NoBrackets);
    assert_eq!(desk.program.take_input(), "");
}

#[test]
fn se_encuentra_si_la_ha_partido_el_ancho_y_no_si_la_ha_partido_el_programa() {
    let desk = Desk::new();
    let (paste, _) = desk.paste();
    // En la columna 76 de 80 caben cuatro letras.
    desk.says("\x1b[5;1H\x1b[2K\x1b[5;77H[Pas\x1b[6;1Hted text #1]");
    assert!(!desk.is_seen(paste));
    desk.says("\x1b[5;1H\x1b[2K\x1b[6;1H\x1b[2K\x1b[5;77H[Pasted text #1]");
    assert!(desk.is_seen(paste));
    // Y es una, no dos.
    let (paste, _) = desk.paste();
    assert!(!desk.is_seen(paste));
    desk.says("\r\n[Pasted text #2]");
    assert!(desk.is_seen(paste));
}

#[test]
fn si_se_sube_por_el_historial_no_se_ve_hasta_que_se_vuelve() {
    let desk = Desk::new();
    desk.says(&"\r\n".repeat(40));
    let paste = desk.paste_seen();
    for to in [Scroll::To(0), Scroll::By(-1)] {
        desk.scroll(to);
        assert_eq!(desk.since(paste), not_seen(TypedSince::Nothing));
        assert_eq!(desk.submit(paste), Submitted::NotSeen);
        desk.scroll(Scroll::Bottom);
        assert!(desk.is_seen(paste));
    }
    assert_eq!(desk.submit(paste), Submitted::Pressed);
}

#[test]
fn si_cambia_el_tamano_ya_no_se_sabe_cual_es() {
    // Al crecer puede asomar la de otra ronda, que no se había contado.
    let desk = Desk::new();
    desk.says(&format!("[Pasted text #0]{}", "\r\n".repeat(24)));
    let (paste, _) = desk.paste();
    assert!(!desk.is_seen(paste));
    desk.resize(80, 30);
    assert!(!desk.is_seen(paste));
    // Y no tiene vuelta, aunque se vea y se vuelva al tamaño de antes.
    desk.says("\r\n[Pasted text #1]\r\n[Pasted text #1]");
    desk.resize(80, 24);
    assert_eq!(desk.since(paste), not_seen(TypedSince::Nothing));
    assert_eq!(desk.submit(paste), Submitted::NotSeen);
    // El siguiente empieza de cero.
    let desk = Desk::new();
    desk.resize(100, 30);
    let paste = desk.paste_seen();
    // El mismo tamaño, o uno con las celdas más grandes, no recoloca nada.
    desk.resize(100, 30);
    let bigger = CellPixels::new(10, 20).unwrap();
    wait(desk.fake.host.resize(desk.id, size(100, 30), bigger)).unwrap();
    assert_eq!(desk.submit(paste), Submitted::Pressed);
}

#[test]
fn en_la_otra_pantalla_no_vale_la_cuenta() {
    let desk = Desk::new();
    let paste = desk.paste_seen();
    desk.says("\x1b[?1049h\x1b[H[Pasted text #1] [Pasted text #2]");
    assert!(!desk.is_seen(paste));
    assert_eq!(desk.submit(paste), Submitted::NotSeen);
    // La de siempre está como estaba.
    desk.says("\x1b[?1049l");
    assert_eq!(desk.submit(paste), Submitted::Pressed);
    // Y si se pega en la alternativa, al revés.
    let desk = Desk::new();
    desk.says("\x1b[?1049h\x1b[H");
    let paste = desk.paste_seen();
    assert!(desk.is_seen(paste));
    desk.says("\x1b[?1049l[Pasted text #1]");
    assert!(!desk.is_seen(paste));
}

/// Con la pantalla a medias, la cuenta puede salir de menos, y una señal vieja pasaría por
/// nueva; o puede faltar por pintar justo lo que la tapa.
#[test]
fn con_la_pantalla_a_medias_ni_se_pega_ni_se_pulsa() {
    let desk = Desk::new();
    desk.fake
        .control
        .endless_holds
        .store(true, Ordering::Relaxed);
    let paste = desk.paste_seen();
    desk.says("\x1b[?2026h");
    assert_eq!(desk.since(paste), not_seen(TypedSince::Nothing));
    assert_eq!(desk.submit(paste), Submitted::NotSeen);
    let pasted = desk.try_paste(&[BATCH], SIGN).unwrap();
    assert_eq!(pasted, Pasted::Repainting);
    assert_eq!(desk.program.take_input(), "");
    // No ha cambiado nada.
    desk.says("\x1b[?2026l");
    assert_eq!(desk.submit(paste), Submitted::Pressed);
}

/// Una retención que ya ha vencido no es una pantalla a medias, aunque nadie haya mirado la
/// hora desde entonces. Vence con el actor parado y el Intro ya pedido: si no, puede ser él
/// quien se despierte antes a vencerla.
#[test]
fn una_retencion_vencida_no_impide_nada() {
    let desk = Desk::new();
    let paste = desk.paste_seen();
    let gate = desk.fake.control.shut_gate();
    desk.program.write("\x1b[?2026h");
    // Ya se le ha dicho al núcleo la hora desde la que cuenta.
    desk.fake.control.wait_at_gate();
    let mut submit = pin!(desk.fake.host.submit(desk.id, paste));
    assert!(poll(submit.as_mut()).is_pending());
    let start = std::time::Instant::now();
    wait_for("que venza", String::new, || {
        start.elapsed() > tg_vt::SYNC_HOLD_TIMEOUT
    });
    drop(gate);
    assert_eq!(wait(submit).unwrap(), Submitted::Pressed);
    assert_eq!(desk.program.take_input(), ENTER);
}

#[test]
fn si_el_programa_quita_los_corchetes_no_se_pulsa() {
    let desk = Desk::new();
    let paste = desk.paste_seen();
    desk.says("\x1b[?2004l");
    assert_eq!(desk.since(paste), not_seen(TypedSince::Nothing));
    assert_eq!(desk.submit(paste), Submitted::NotSeen);
    desk.says(BRACKETS);
    assert_eq!(desk.submit(paste), Submitted::Pressed);
}

// --- Lo que acaba o falla ---

#[test]
fn a_un_programa_que_ha_acabado_ni_se_le_pega_ni_se_le_pulsa() {
    let ends: [fn(&Program); 2] = [|program| program.exit(0), |program| program.end_output()];
    for end in ends {
        let desk = Desk::new();
        let paste = desk.paste_seen();
        let mut viewer = Viewer::attach(&desk.fake.host, desk.id);
        end(&desk.program);
        viewer.until("que acabe", |viewer| {
            viewer.exit.is_some() || viewer.output_ended
        });
        assert_eq!(desk.since(paste), not_seen(TypedSince::Nothing));
        assert_eq!(desk.submit(paste), Submitted::NotSeen);
        let pasted = desk.try_paste(&[BATCH], SIGN).unwrap();
        assert_eq!(pasted, Pasted::Ended);
        assert_eq!(desk.program.take_input(), "");
    }
}

#[test]
fn si_no_cabe_no_ha_pasado_nada() {
    let desk = Desk::new();
    desk.program.full.store(true, Ordering::Relaxed);
    let error = desk.try_paste(&[BATCH], SIGN).unwrap_err();
    assert_eq!(error.detail(), "la cola está llena");
    assert!(!error.is_closed());
    desk.program.full.store(false, Ordering::Relaxed);
    // No hay nada sin mandar.
    let paste = desk.paste_seen();
    desk.program.full.store(true, Ordering::Relaxed);
    let error = wait(desk.fake.host.submit(desk.id, paste)).unwrap_err();
    assert_eq!(error.operation(), "pulsar Intro en term-1");
    // Uno que no cabe no quita de en medio al de antes.
    desk.try_paste(&[BATCH], SIGN).unwrap_err();
    desk.program.full.store(false, Ordering::Relaxed);
    assert_eq!(desk.since(paste), seen(TypedSince::Nothing));
    assert_eq!(desk.submit(paste), Submitted::Pressed);
}

#[test]
fn un_pegado_solo_vale_para_el_ultimo_de_su_terminal() {
    let desk = Desk::new();
    let host = &desk.fake.host;
    #[track_caller]
    fn check<T: std::fmt::Debug>(result: Result<T>, operation: &str) {
        let error = result.unwrap_err();
        assert_eq!(error.operation(), operation);
        assert_eq!(
            error.detail(),
            "ese pegado no es el último de este terminal"
        );
        assert!(!error.is_closed());
    }
    let refuse = |id: TerminalId, paste| {
        check(
            wait(host.since(id, paste)),
            &format!("mirar lo pegado en {id}"),
        );
        check(
            wait(host.submit(id, paste)),
            &format!("pulsar Intro en {id}"),
        );
    };
    // Sin ninguno.
    refuse(desk.id, PasteId::new(0));
    refuse(desk.id, PasteId::new(1));
    // El de otro terminal, también si es el primero de los dos.
    let old = desk.paste_seen();
    let (other, program) = desk.fake.open();
    program.write(format!("{BRACKETS}\x1b[c"));
    program.wait_input(r"ESC[?62;22c");
    let parts = vec![BATCH.to_owned()];
    let pasted = wait(host.paste_framed(other, parts, SIGN.to_owned())).unwrap();
    let Pasted::Done { paste: foreign, .. } = pasted else {
        panic!("{pasted:?}");
    };
    refuse(desk.id, foreign);
    refuse(other, old);
    // Y uno anterior, aunque el nuevo no se vea todavía.
    let (new, _) = desk.paste();
    refuse(desk.id, old);
    assert_eq!(desk.since(new), not_seen(TypedSince::Nothing));
    assert_eq!(desk.program.take_input(), "");
}

#[test]
fn con_el_terminal_cerrado_se_dice() {
    let desk = Desk::new();
    let paste = desk.paste_seen();
    desk.program.deaf.store(true, Ordering::Relaxed);
    wait(desk.fake.host.close(desk.id)).unwrap();
    let host = &desk.fake.host;
    let errors = [
        desk.try_paste(&[BATCH], SIGN).unwrap_err(),
        wait(host.since(desk.id, paste)).unwrap_err(),
        wait(host.submit(desk.id, paste)).unwrap_err(),
        wait(host.mark_typed(desk.id)).unwrap_err(),
    ];
    for error in errors {
        assert!(error.is_closed(), "{error}");
    }
    assert_eq!(desk.program.take_input(), "");
    // Para no esperar a que venza el plazo.
    desk.program.exit(0);
    desk.program.end_output();
}

/// Si no se puede leer la pantalla, no se escribe a ciegas. Y de ningún fallo sale lo que
/// se pega ni lo que hay en la pantalla.
#[test]
fn si_no_se_puede_mirar_no_se_escribe() {
    let desk = Desk::new();
    let fail = || desk.fake.control.fail_text.store(true, Ordering::Relaxed);
    let host = &desk.fake.host;
    fail();
    let mut errors = vec![desk.try_paste(&[BATCH], SIGN).unwrap_err()];
    let paste = desk.paste_seen();
    fail();
    errors.push(wait(host.since(desk.id, paste)).unwrap_err());
    fail();
    errors.push(wait(host.submit(desk.id, paste)).unwrap_err());
    assert_eq!(desk.program.take_input(), "");
    for error in &errors {
        assert!(!error.is_closed(), "{error}");
    }
    assert_eq!(desk.submit(paste), Submitted::Pressed);
    // El fotograma, en cambio, se lleva el terminal por delante.
    desk.says("\r\nsigue");
    desk.fake
        .control
        .fail_snapshot
        .store(true, Ordering::Relaxed);
    let error = desk.try_paste(&[BATCH], SIGN).unwrap_err();
    assert!(error.is_closed(), "{error}");
    assert_eq!(desk.program.take_input(), "");
    errors.push(error);
    for error in errors {
        for text in [format!("{error}"), format!("{error:?}")] {
            for hidden in [BATCH, SIGN, "sigue"] {
                assert!(!text.contains(hidden), "{text}");
            }
        }
    }
}

// --- Lo de siempre ---

/// Mirar lo que se ve pide un fotograma, y lo que traiga se le da a quien mira.
#[test]
fn quien_mira_el_terminal_no_se_pierde_nada() {
    let desk = Desk::new();
    let mut viewer = Viewer::attach(&desk.fake.host, desk.id);
    let paste = desk.paste_seen();
    assert!(desk.is_seen(paste));
    viewer.until_text("[Pasted text #1 +3 lines]");
    // Y sin nada nuevo no se hace ninguno.
    desk.fake.control.take_log(&[]);
    for _ in 0..5 {
        assert!(desk.is_seen(paste));
    }
    assert_eq!(desk.fake.control.count("fotograma"), 0);
    assert_eq!(viewer.rows()[1], "[Pasted text #1 +3 lines]");
}
