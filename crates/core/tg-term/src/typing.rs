//! Si puede haber algo tecleado y sin mandar en el cuadro donde se le escribe al programa.
//!
//! Lo que hay en ese cuadro solo lo sabe el programa. Aquí se deduce de lo que se le teclea
//! y de lo que él cuenta de su estado (OSC 7501), y **ante la duda, hay algo**. Lo que se
//! pierde entonces es que el Intro lo tenga que pulsar el usuario; al revés se mandaría su
//! frase a medias.
//!
//! - **Cualquier tecla o pegado que reciba es algo**, también una flecha, que puede traer un
//!   mensaje anterior, o Escape. Y un clic, si el programa pide el ratón.
//! - **Un Intro no lo quita**: puede haber metido un salto de línea o abierto un menú. Lo
//!   quita que el programa diga después que se pone a trabajar, y solo si lo último fue un
//!   Intro de los que mandan: sin Mayús, Ctrl ni Alt, y que no vaya detrás de una `\`.
//! - **Un Intro que contesta a una pregunta no manda lo que hubiera antes a medias.** Si no
//!   había nada, contestar no deja nada. Con una letra sola, sin Intro, queda que hay algo.
//!
//! Solo cuenta lo que diga la raíz, que es quien habla del turno: un programa que no cuente
//! nada, o que solo hable de sus hijos, no lo quita nunca.
//!
//! Vale si lo que se teclea y lo que él cuenta se apuntan en su orden: un «trabajo» que ya
//! se había dicho, apuntado detrás de un Intro, lo daría por mandado. Por eso el actor se
//! pone al día antes de apuntar uno ([`is_plain_enter`]); con las demás teclas, el orden
//! solo puede hacer que salga que hay algo. Hacia el otro lado se puede equivocar con lo
//! que el programa ha dicho y no ha llegado todavía al terminal, y en lo demás que está en
//! los límites de la nota 0009 (paquete P55).

use std::mem;

use tg_vt::{InputEvent, Key, KeyAction, KeyEvent, MouseEventKind, ProgramState, ProgramStatus};

use crate::TypedSince;

/// Lo que se sabe de lo que se ha tecleado en un terminal.
#[derive(Debug, Default)]
pub(crate) struct Typing {
    draft: Draft,
    backslash: Backslash,
    program: Program,
    /// Si el programa está preguntando algo y al empezar ya había una frase a medias: lo
    /// que se teclee contesta a la pregunta, y la frase sigue ahí.
    is_kept: bool,
    /// Desde el último pegado de [`paste_framed`](crate::TerminalHost::paste_framed).
    since: TypedSince,
    /// Si el programa ya se ha puesto a trabajar con ese pegado.
    is_taken: bool,
}

/// Lo que puede haber en el cuadro.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Draft {
    #[default]
    Empty,
    Something,
    /// Algo, y lo último ha sido un Intro de los que mandan.
    Entered,
}

/// Dónde puede haber una `\`: con una delante, el Intro es un salto de línea.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Backslash {
    #[default]
    None,
    /// En algún sitio, y no justo delante del cursor.
    Somewhere,
    /// Puede que justo delante.
    Before,
}

/// Lo último que ha dicho la raíz.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Program {
    /// Que está parada, o nada.
    #[default]
    Stopped,
    Working,
    Asking,
}

impl Typing {
    /// Al programa le ha llegado eso.
    pub(crate) fn input(&mut self, event: &InputEvent) {
        match event {
            enter if is_plain_enter(enter) => self.enter(),
            InputEvent::Key(key) if key.action == KeyAction::Release => {}
            InputEvent::Key(key) => match &key.text {
                Some(text) if !text.is_empty() && !is_shortcut(key) => self.write(text),
                _ => self.mark(),
            },
            // Uno vacío no escribe nada, y no aparta una `\` del cursor.
            InputEvent::Paste(text) if text.is_empty() => self.mark(),
            InputEvent::Paste(text) => self.write(text),
            InputEvent::Mouse(mouse) => match mouse.kind {
                // Pasar por encima no es tocar nada, y hay programas que lo piden siempre.
                MouseEventKind::Move(None) => {}
                // No escribe ni pulsa. Pero desde un pegado, ante la duda, cuenta: puede
                // haber movido lo que un Intro acepta. Los programas que quieren flechas en
                // vez de la rueda las reciben como teclas.
                MouseEventKind::Wheel(_) => self.touch(TypedSince::More),
                _ => self.mark(),
            },
            InputEvent::Focus(_) => {}
        }
    }

    /// Ha entrado en el cuadro algo que no se sabe qué es, o que no ha pasado por el
    /// terminal, o se ha movido el cursor.
    pub(crate) fn mark(&mut self) {
        if self.backslash == Backslash::Somewhere {
            self.backslash = Backslash::Before;
        }
        self.draft = Draft::Something;
        self.touch(TypedSince::More);
    }

    fn write(&mut self, text: &str) {
        self.mark();
        self.backslash = if text.ends_with('\\') {
            Backslash::Before
        } else if text.contains('\\') || self.backslash != Backslash::None {
            Backslash::Somewhere
        } else {
            Backslash::None
        };
    }

    fn enter(&mut self) {
        let is_newline = self.backslash == Backslash::Before;
        if is_newline || self.is_kept {
            self.mark();
        } else {
            self.draft = Draft::Entered;
            self.touch(TypedSince::Enter);
        }
        if is_newline {
            self.backslash = Backslash::Somewhere;
        }
    }

    fn touch(&mut self, typed: TypedSince) {
        if !self.is_taken {
            self.since = match self.since {
                TypedSince::Nothing => typed,
                TypedSince::Enter | TypedSince::More => TypedSince::More,
            };
        }
    }

    /// Lo que se acaba de escribir es el pegado desde el que se cuenta.
    pub(crate) fn restart(&mut self) {
        self.since = TypedSince::Nothing;
        self.is_taken = false;
    }

    /// El programa ha contado algo de su estado.
    pub(crate) fn report(&mut self, status: &ProgramStatus) {
        if !status.id.is_empty() {
            return;
        }
        let now = match status.state {
            ProgramState::Working => Program::Working,
            ProgramState::Blocked => Program::Asking,
            ProgramState::Idle | ProgramState::Done | ProgramState::Error | ProgramState::Clear => {
                Program::Stopped
            }
        };
        if mem::replace(&mut self.program, now) == now {
            return;
        }
        match now {
            Program::Working if self.draft == Draft::Entered => {
                self.draft = Draft::Empty;
                self.backslash = Backslash::None;
                self.is_taken = true;
            }
            // También si lo último fue un Intro: puede que la pregunta ya se viera, y que
            // fuera para ella.
            Program::Asking if self.draft != Draft::Empty => self.draft = Draft::Something,
            _ => {}
        }
        self.is_kept = now == Program::Asking && self.draft != Draft::Empty;
    }

    /// Si puede haber algo sin mandar.
    pub(crate) fn has_draft(&self) -> bool {
        self.draft != Draft::Empty
    }

    pub(crate) fn since(&self) -> TypedSince {
        self.since
    }

    /// Si lo último que ha dicho el programa es que trabaja o que espera algo.
    pub(crate) fn is_busy(&self) -> bool {
        self.program != Program::Stopped
    }
}

/// Si es pulsar un Intro sin Mayús, Ctrl ni Alt: lo único con lo que lo tecleado puede darse
/// después por mandado. Quien lo apunte tiene que haber apuntado antes todo lo que el
/// programa ya haya dicho.
pub(crate) fn is_plain_enter(event: &InputEvent) -> bool {
    let InputEvent::Key(key) = event else {
        return false;
    };
    key.action != KeyAction::Release && key.key == Key::Enter && key.mods.is_empty()
}

/// Si la tecla lleva Ctrl, Alt o la de Windows, y no para escribir su texto: es un atajo,
/// aunque lleve también la letra.
fn is_shortcut(key: &KeyEvent) -> bool {
    let (held, used) = (key.mods, key.consumed_mods);
    held.ctrl && !used.ctrl || held.alt && !used.alt || held.super_key && !used.super_key
}

#[cfg(test)]
mod tests {
    use tg_vt::{Modifiers, MouseButton, MouseEvent, WheelDirection};

    use super::*;
    use ProgramState::{Blocked, Clear, Done, Error, Idle, Working};

    /// Algo que pasa en el terminal.
    #[derive(Debug, Clone)]
    enum Step {
        Input(InputEvent),
        Mention,
        Says(ProgramState, &'static str),
        /// Se pega un lote.
        Paste,
    }

    fn event(key: Key, mods: Modifiers) -> KeyEvent {
        KeyEvent {
            key,
            mods,
            consumed_mods: Modifiers::NONE,
            text: None,
            unshifted: None,
            action: KeyAction::Press,
            physical: None,
        }
    }

    fn press(key: Key, mods: Modifiers) -> Step {
        Step::Input(InputEvent::Key(event(key, mods)))
    }

    fn key(key: Key) -> Step {
        press(key, Modifiers::NONE)
    }

    fn enter() -> Step {
        key(Key::Enter)
    }

    fn released(key: Key) -> Step {
        Step::Input(InputEvent::Key(KeyEvent {
            action: KeyAction::Release,
            ..event(key, Modifiers::NONE)
        }))
    }

    /// Un carácter con su tecla, como lo manda la vista.
    fn letter(letter: char) -> Step {
        Step::Input(InputEvent::Key(KeyEvent {
            text: Some(letter.to_string()),
            unshifted: Some(letter),
            ..event(Key::Char(letter), Modifiers::NONE)
        }))
    }

    fn pasted(text: &str) -> Step {
        Step::Input(InputEvent::Paste(text.to_owned()))
    }

    fn mouse(kind: MouseEventKind) -> Step {
        Step::Input(InputEvent::Mouse(MouseEvent {
            kind,
            mods: Modifiers::NONE,
            col: 0,
            row: 0,
        }))
    }

    fn says(state: ProgramState) -> Step {
        Step::Says(state, "")
    }

    fn typed(text: &str) -> Vec<Step> {
        text.chars().map(letter).collect()
    }

    /// Junta trozos de historia.
    fn story(parts: &[&[Step]]) -> Vec<Step> {
        parts.concat()
    }

    fn after(steps: &[Step]) -> Typing {
        let mut typing = Typing::default();
        for step in steps {
            match step {
                Step::Input(event) => typing.input(event),
                Step::Mention => typing.mark(),
                Step::Says(state, id) => typing.report(&ProgramStatus {
                    state: *state,
                    kind: None,
                    progress: None,
                    id: (*id).to_owned(),
                    app: "agente".to_owned(),
                    title: String::new(),
                    message: String::new(),
                }),
                Step::Paste => {
                    typing.input(&InputEvent::Paste("lote con C:\\x dentro.".to_owned()));
                    typing.restart();
                }
            }
        }
        typing
    }

    #[track_caller]
    fn check(cases: &[(&str, Vec<Step>)], expected: bool) {
        for (name, steps) in cases {
            assert_eq!(after(steps).has_draft(), expected, "{name}: {steps:?}");
        }
    }

    /// Los casos del plan, uno a uno, y alguno más.
    #[test]
    fn en_todos_estos_hay_algo_sin_mandar() {
        let hola = &typed("hola")[..];
        let works = &[says(Working)][..];
        let shift_enter = press(Key::Enter, Modifiers::SHIFT);
        let ctrl_enter = press(Key::Enter, Modifiers::CTRL);
        let alt_enter = press(Key::Enter, Modifiers::ALT);
        let ctrl_j = press(Key::Char('j'), Modifiers::CTRL);
        check(
            &[
                ("una letra", typed("h")),
                ("una frase", hola.to_vec()),
                ("un pegado", vec![pasted("hola")]),
                ("una frase y su Intro", story(&[hola, &[enter()]])),
                (
                    "`\\` e Intro, y se pone a trabajar él solo",
                    story(&[&typed("hola\\"), &[enter()], works]),
                ),
                (
                    "Mayús+Intro",
                    story(&[hola, std::slice::from_ref(&shift_enter), works]),
                ),
                ("Ctrl+Intro", story(&[hola, &[ctrl_enter], works])),
                ("Alt+Intro", story(&[hola, &[alt_enter], works])),
                ("Ctrl+J", story(&[hola, &[ctrl_j], works])),
                ("la flecha arriba", story(&[&[key(Key::ArrowUp)], works])),
                (
                    "Escape dos veces",
                    story(&[&[key(Key::Escape), key(Key::Escape)], works]),
                ),
                (
                    "una orden que abre un menú",
                    story(&[&typed("/model"), &[enter()]]),
                ),
                (
                    "y elegir en el menú",
                    story(&[&typed("/model"), &[enter(), key(Key::ArrowDown), enter()]]),
                ),
                ("una mención", vec![Step::Mention]),
                (
                    "una mención, y se pone a trabajar",
                    story(&[hola, &[enter(), Step::Mention], works]),
                ),
                (
                    "una frase empezada entre el Intro y que diga que trabaja",
                    story(&[hola, &[enter()], &typed("y"), works]),
                ),
                (
                    "una frase escrita con él trabajando",
                    story(&[works, hola, works, &[says(Idle)]]),
                ),
                (
                    "y mandada: puede haberse puesto en cola",
                    story(&[works, hola, &[enter()], works, &[says(Idle)]]),
                ),
                (
                    "a medias, y se pone a trabajar él solo",
                    story(&[&[says(Idle)], hola, works]),
                ),
                (
                    "interrumpirlo con Escape",
                    story(&[
                        hola,
                        &[enter()],
                        works,
                        &[key(Key::Escape), says(Idle)],
                        works,
                    ]),
                ),
                (
                    "un clic que recibe el programa",
                    story(&[&[mouse(MouseEventKind::Press(MouseButton::Left))], works]),
                ),
                (
                    "soltar el botón, que puede ser lo que cuente",
                    vec![mouse(MouseEventKind::Release(MouseButton::Left))],
                ),
                (
                    "arrastrar",
                    vec![mouse(MouseEventKind::Move(Some(MouseButton::Left)))],
                ),
                (
                    "que trabaje un hijo no es que se ponga él",
                    story(&[hola, &[enter(), Step::Says(Working, "orden")]]),
                ),
                ("un lote pegado", vec![Step::Paste]),
                (
                    "un lote pegado, y se pone a trabajar él solo",
                    story(&[&[Step::Paste], works]),
                ),
            ],
            true,
        );
    }

    #[test]
    fn con_un_mensaje_normal_ya_no_queda_nada() {
        let hola = &typed("hola")[..];
        let works = &[says(Working)][..];
        let shift_enter = press(Key::Enter, Modifiers::SHIFT);
        let caps = press(Key::Enter, Modifiers::CAPS_LOCK);
        check(
            &[
                ("nada", vec![]),
                ("un mensaje", story(&[hola, &[enter()], works])),
                (
                    "y todo lo que venga después sin teclear",
                    story(&[
                        hola,
                        &[enter()],
                        works,
                        &[says(Blocked), says(Working), says(Done), says(Idle)],
                    ]),
                ),
                (
                    "soltar el Intro no es teclear",
                    story(&[hola, &[enter(), released(Key::Enter)], works]),
                ),
                ("soltar una letra", vec![released(Key::Char('a'))]),
                (
                    "con el bloqueo de mayúsculas",
                    story(&[hola, &[caps], works]),
                ),
                (
                    "un mensaje de dos líneas",
                    story(&[hola, &[shift_enter], hola, &[enter()], works]),
                ),
                (
                    "dos líneas con `\\`",
                    story(&[&typed("hola\\"), &[enter()], hola, &[enter()], works]),
                ),
                (
                    "una ruta de Windows",
                    story(&[&typed("mira C:\\x"), &[enter()], works]),
                ),
                (
                    "un mensaje anterior, otra vez",
                    story(&[&[key(Key::ArrowUp), enter()], works]),
                ),
                (
                    "el siguiente, después de interrumpirlo",
                    story(&[&[key(Key::Escape), says(Idle)], hola, &[enter()], works]),
                ),
                (
                    "uno en cola, cuando le toca",
                    story(&[works, hola, &[enter(), says(Idle)], works]),
                ),
                (
                    "un lote y su Intro",
                    story(&[&[Step::Paste, enter()], works]),
                ),
                ("el foco", vec![Step::Input(InputEvent::Focus(true))]),
                (
                    "pasar el ratón por encima",
                    vec![mouse(MouseEventKind::Move(None))],
                ),
                (
                    "la rueda",
                    vec![mouse(MouseEventKind::Wheel(WheelDirection::Up))],
                ),
            ],
            false,
        );
    }

    /// Una `\` cuenta si puede estar justo delante del cursor, se haya llegado como se haya
    /// llegado.
    #[test]
    fn un_intro_detras_de_una_barra_no_manda() {
        let works = says(Working);
        let ends = |steps: &[Step]| story(&[steps, &[enter(), works.clone()]]);
        let alt_gr = Step::Input(InputEvent::Key(KeyEvent {
            text: Some("\\".to_owned()),
            consumed_mods: Modifiers::CTRL.union(Modifiers::ALT),
            ..event(Key::Char('º'), Modifiers::CTRL.union(Modifiers::ALT))
        }));
        // Un atajo lleva también su letra, y no la escribe.
        let shortcut = |mods| {
            Step::Input(InputEvent::Key(KeyEvent {
                text: Some("b".to_owned()),
                ..event(Key::Char('b'), mods)
            }))
        };
        check(
            &[
                ("con AltGr", ends(&[alt_gr])),
                ("pegada", ends(&[pasted("C:\\")])),
                (
                    "borrando lo de detrás",
                    ends(&story(&[&typed("\\x"), &[key(Key::Backspace)]])),
                ),
                (
                    "volviendo atrás",
                    ends(&story(&[&typed("\\x"), &[key(Key::ArrowLeft)]])),
                ),
                (
                    "borrando lo de detrás en un pegado",
                    ends(&[pasted("C:\\x"), key(Key::Backspace)]),
                ),
                (
                    "volviendo atrás después de un salto de línea",
                    ends(&story(&[&typed("hola\\"), &[enter(), key(Key::ArrowLeft)]])),
                ),
                (
                    "volviendo atrás con Alt",
                    ends(&story(&[&typed("\\x"), &[shortcut(Modifiers::ALT)]])),
                ),
                (
                    "volviendo atrás con Ctrl",
                    ends(&story(&[&typed("\\x"), &[shortcut(Modifiers::CTRL)]])),
                ),
                (
                    "volviendo atrás con la tecla de Windows",
                    ends(&story(&[&typed("\\x"), &[shortcut(Modifiers::SUPER)]])),
                ),
                (
                    "y un pegado vacío",
                    ends(&story(&[&typed("\\"), &[pasted("")]])),
                ),
                (
                    "y una mención",
                    ends(&story(&[&typed("\\"), &[Step::Mention]])),
                ),
            ],
            true,
        );
        check(
            &[
                ("en medio", ends(&typed("\\x"))),
                ("en medio de un pegado", ends(&[pasted("C:\\x")])),
                // La primera vez es un salto de línea, y la segunda manda.
                ("dos Intros", ends(&story(&[&typed("hola\\"), &[enter()]]))),
                // La de otro mensaje ya no está.
                (
                    "la de antes",
                    story(&[
                        &ends(&typed("\\x")),
                        &[says(Idle), key(Key::ArrowLeft), enter(), says(Working)],
                    ]),
                ),
            ],
            false,
        );
    }

    /// Contestar a un permiso acaba en un Intro, y detrás el agente dice que trabaja: es lo
    /// mismo que un mensaje, y puede haber una frase a medias debajo.
    #[test]
    fn contestar_a_una_pregunta_no_manda_lo_que_hubiera_a_medias() {
        let hola = &typed("hola")[..];
        let answer = [key(Key::ArrowDown), enter(), says(Working)];
        check(
            &[
                (
                    "una frase a medias",
                    story(&[&[says(Working)], hola, &[says(Blocked)], &answer]),
                ),
                (
                    "también si antes de trabajar se para",
                    story(&[hola, &[says(Blocked), enter(), says(Idle), says(Working)]]),
                ),
                (
                    "y si pregunta dos cosas",
                    story(&[hola, &[says(Blocked)], &[says(Blocked)], &answer]),
                ),
                // El Intro puede ser la respuesta a un diálogo que ya se veía.
                (
                    "un Intro justo antes de que lo diga",
                    story(&[&[says(Working)], hola, &[enter(), says(Blocked)], &answer]),
                ),
                (
                    "y que sea ese el que la contesta",
                    story(&[
                        &[says(Working)],
                        hola,
                        &[enter(), says(Blocked), says(Working)],
                    ]),
                ),
                ("sin contestar", vec![says(Blocked), key(Key::ArrowDown)]),
                // Una letra puede ser la respuesta entera, pero también lo primero de un texto.
                (
                    "contestando con una letra",
                    vec![says(Working), says(Blocked), letter('1'), says(Working)],
                ),
                (
                    "contestando que no con Escape",
                    vec![says(Working), says(Blocked), key(Key::Escape), says(Idle)],
                ),
            ],
            true,
        );
        check(
            &[
                (
                    "sin nada a medias",
                    story(&[&[says(Working), says(Blocked)], &answer]),
                ),
                (
                    "con una cifra y un Intro",
                    vec![says(Blocked), letter('1'), enter(), says(Working)],
                ),
                (
                    "dos seguidas",
                    story(&[
                        &[says(Working), says(Blocked)],
                        &answer,
                        &[says(Blocked)],
                        &answer,
                    ]),
                ),
                (
                    "y al acabar la frase y mandarla",
                    story(&[
                        hola,
                        &[says(Blocked)],
                        &answer,
                        &[says(Idle)],
                        hola,
                        &[enter(), says(Working)],
                    ]),
                ),
            ],
            false,
        );
    }

    /// Se pone a trabajar si estaba parado: repetirlo, como con un porcentaje que avanza, no
    /// cuenta nada nuevo. Acabar, fallar y borrarlo todo es pararse.
    #[test]
    fn ponerse_a_trabajar_es_pasar_de_parado_a_trabajando() {
        let sent = story(&[&[says(Working)], &typed("hola"), &[enter()]]);
        assert!(after(&story(&[&sent, &[says(Working)]])).has_draft());
        for stopped in [Idle, Done, Error, Clear] {
            let steps = story(&[&sent, &[says(stopped), says(Working)]]);
            assert!(!after(&steps).has_draft(), "{stopped:?}");
            // Lo que diga un hijo no para a la raíz.
            let child = Step::Says(stopped, "a");
            let steps = story(&[&sent, &[child, says(Working)]]);
            assert!(after(&steps).has_draft(), "{stopped:?}");
        }
    }

    #[test]
    fn se_sabe_que_se_ha_tecleado_desde_el_pegado() {
        use TypedSince::{Enter, More, Nothing};
        let wheel = mouse(MouseEventKind::Wheel(WheelDirection::Up));
        for (name, steps, expected) in [
            ("nada", vec![], Nothing),
            ("un Intro", vec![enter()], Enter),
            ("dos", vec![enter(), enter()], More),
            ("una letra", typed("a"), More),
            ("un Intro y una letra", vec![enter(), letter('a')], More),
            ("una letra y un Intro", vec![letter('a'), enter()], More),
            (
                "Mayús+Intro",
                vec![press(Key::Enter, Modifiers::SHIFT)],
                More,
            ),
            ("otro pegado", vec![pasted("a")], More),
            ("una mención", vec![Step::Mention], More),
            (
                "un clic",
                vec![mouse(MouseEventKind::Press(MouseButton::Left))],
                More,
            ),
            // No escribe nada, pero puede mover lo que un Intro acepta.
            ("la rueda", vec![wheel], More),
            (
                "pasar por encima",
                vec![mouse(MouseEventKind::Move(None))],
                Nothing,
            ),
            (
                "el foco",
                vec![Step::Input(InputEvent::Focus(false))],
                Nothing,
            ),
            // El Intro con el que se ha pedido mandarlo, por ejemplo.
            ("soltar una tecla", vec![released(Key::Enter)], Nothing),
            // Lo de después ya es otra frase.
            (
                "un Intro, trabaja, y lo siguiente",
                vec![enter(), says(Working), letter('a'), enter()],
                Enter,
            ),
            (
                "trabaja él solo, y después se teclea",
                vec![says(Working), letter('a')],
                More,
            ),
            (
                "trabaja él solo, y después un Intro",
                vec![says(Working), enter()],
                Enter,
            ),
            // El Intro es de la pregunta.
            (
                "un Intro a una pregunta",
                vec![says(Blocked), enter(), says(Working)],
                More,
            ),
            // El siguiente empieza de cero.
            ("otro lote", vec![letter('a'), Step::Paste], Nothing),
            (
                "otro lote después de uno mandado",
                vec![enter(), says(Working), Step::Paste, letter('a')],
                More,
            ),
        ] {
            let steps = story(&[&[letter('x'), Step::Paste], &steps]);
            assert_eq!(after(&steps).since(), expected, "{name}");
        }
    }

    #[test]
    fn esta_ocupado_si_trabaja_o_si_espera_algo() {
        assert!(!Typing::default().is_busy());
        for (state, expected) in [
            (Working, true),
            (Blocked, true),
            (Idle, false),
            (Done, false),
            (Error, false),
            (Clear, false),
        ] {
            for before in [Working, Blocked, Idle] {
                let steps = [says(before), says(state)];
                assert_eq!(after(&steps).is_busy(), expected, "{before:?}, {state:?}");
            }
            assert!(!after(&[Step::Says(state, "hijo")]).is_busy());
        }
    }
}
