//! La entrada del usuario: teclas, ratón, pegado y foco.
//!
//! La vista convierte lo que le da el sistema de ventanas en un
//! [`InputEvent`], y [`TerminalBackend::encode_input`](crate::TerminalBackend::encode_input)
//! lo convierte en los bytes que espera el programa, según los modos que
//! tenga puestos. Son datos planos y serializables: viajan de la vista al
//! núcleo.

use serde::{Deserialize, Serialize};

/// Algo que hizo el usuario y que el programa del terminal puede querer
/// saber.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputEvent {
    /// Una tecla, o texto que llega sin tecla (un método de entrada).
    Key(KeyEvent),
    /// El ratón: un botón, un movimiento o la rueda.
    Mouse(MouseEvent),
    /// Texto pegado. Se codifica entre corchetes si el programa lo pidió
    /// (`?2004`), y nunca como si fueran teclas.
    Paste(String),
    /// La ventana del terminal ganó el foco (`true`) o lo perdió (`false`).
    /// Solo produce bytes si el programa lo pidió (`?1004`).
    Focus(bool),
}

/// Una pulsación de tecla, con todo lo que los formatos de entrada piden.
///
/// Los tres formatos (el clásico, el teclado kitty y win32-input-mode) miran
/// campos distintos, así que la vista los rellena todos:
///
/// - `key` y `mods` bastan para las teclas con nombre y para Ctrl+letra en el
///   formato clásico.
/// - El teclado kitty necesita además `text`, `unshifted` y `consumed_mods`:
///   sin texto ni punto de código, Ctrl+I, Ctrl+M y Ctrl+Mayús+A no producen
///   nada.
/// - win32-input-mode necesita `physical`, y manda también las teclas al
///   soltarlas (`action`). Sin `physical`, su codificador deduce la tecla
///   virtual de `key` ([`encode_win32_key`](crate::encode_win32_key)).
///
/// Ejemplo, Mayús+A en un teclado español: `key` es `Char('a')`, `mods` y
/// `consumed_mods` llevan Mayús, `text` es `"A"` y `unshifted` es `'a'`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyEvent {
    /// La tecla lógica: qué tecla es, no dónde está en el teclado.
    pub key: Key,
    /// Los modificadores que estaban pulsados.
    pub mods: Modifiers,
    /// De esos, los que ya se gastaron en producir `text`. Mayús al escribir
    /// una mayúscula, o Ctrl y Alt cuando hacen de AltGr.
    pub consumed_mods: Modifiers,
    /// Lo que escribe la tecla con la distribución del teclado y los
    /// modificadores puestos. `None` si no escribe nada, como una flecha.
    pub text: Option<String>,
    /// El punto de código que da la tecla sin Mayús, con la distribución del
    /// teclado. `None` si no da ninguno.
    pub unshifted: Option<char>,
    /// Si se pulsó, se está repitiendo o se soltó.
    pub action: KeyAction,
    /// La tecla física, tal como la cuenta Windows. `None` si no se sabe:
    /// quien codifica win32-input-mode la deduce de `key`.
    pub physical: Option<PhysicalKey>,
}

/// La tecla física de un evento, como la describe Windows.
///
/// La necesita win32-input-mode, que manda las dos cifras al programa.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PhysicalKey {
    /// Código de tecla virtual de Windows. 0 cuando el texto no viene de una
    /// tecla, como el de un método de entrada.
    pub vk: u16,
    /// Código de exploración. 0 si no se sabe.
    pub scan: u16,
}

/// Una tecla lógica.
///
/// Dice qué tecla es según la distribución del teclado, no su posición. Están
/// las que el sistema de ventanas distingue hoy; una tecla que no esté aquí y
/// que escriba algo va como [`Unidentified`](Self::Unidentified) con su
/// texto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Key {
    /// No se sabe qué tecla es, o no hay tecla: texto que llega de un método
    /// de entrada o de una tecla muerta. Lo que cuenta es
    /// [`KeyEvent::text`].
    Unidentified,
    /// Una tecla de carácter: el que tiene pintado, sin modificadores. Las
    /// letras, en minúscula; la barra espaciadora es `Char(' ')`. En una
    /// distribución sin letras latinas, el equivalente ASCII de la tecla.
    Char(char),
    /// Intro.
    Enter,
    /// Tabulador.
    Tab,
    /// Retroceso.
    Backspace,
    /// Escape.
    Escape,
    /// Insertar.
    Insert,
    /// Suprimir.
    Delete,
    /// Inicio.
    Home,
    /// Fin.
    End,
    /// Página anterior.
    PageUp,
    /// Página siguiente.
    PageDown,
    /// Flecha arriba.
    ArrowUp,
    /// Flecha abajo.
    ArrowDown,
    /// Flecha izquierda.
    ArrowLeft,
    /// Flecha derecha.
    ArrowRight,
    /// Tecla de función: `F(1)` es F1. Valen de la 1 a la 24; con otro
    /// número, el codificador no manda nada.
    F(u8),
}

/// Los modificadores pulsados durante un evento, y el bloqueo de mayúsculas.
///
/// Lleva lo que da GPUI en el commit fijado: Mayús, Ctrl, Alt, la tecla de
/// Windows y el bloqueo de mayúsculas. No lleva el lado (izquierdo o derecho)
/// de cada modificador ni el bloqueo del teclado numérico, porque GPUI no los
/// da. win32-input-mode los manda junto a los modificadores, y sin ellos su
/// codificador hace lo que dice
/// [`encode_win32_key`](crate::encode_win32_key). El texto de la tecla sale
/// bien igual, porque viaja en [`KeyEvent::text`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Modifiers {
    /// Mayúsculas.
    pub shift: bool,
    /// Control.
    pub ctrl: bool,
    /// Alt. AltGr llega como Ctrl y Alt a la vez.
    pub alt: bool,
    /// La tecla de Windows, la de comando de macOS o la súper de Linux.
    pub super_key: bool,
    /// El bloqueo de mayúsculas está activo. No es una tecla pulsada sino un
    /// estado del teclado: [`is_empty`](Self::is_empty) no lo cuenta, y en
    /// [`KeyEvent::consumed_mods`] va a `false`.
    pub caps_lock: bool,
}

impl Modifiers {
    /// Ninguno, y sin el bloqueo de mayúsculas.
    pub const NONE: Self = Self {
        shift: false,
        ctrl: false,
        alt: false,
        super_key: false,
        caps_lock: false,
    };
    /// Solo Mayús.
    pub const SHIFT: Self = Self {
        shift: true,
        ..Self::NONE
    };
    /// Solo Ctrl.
    pub const CTRL: Self = Self {
        ctrl: true,
        ..Self::NONE
    };
    /// Solo Alt.
    pub const ALT: Self = Self {
        alt: true,
        ..Self::NONE
    };
    /// Solo la tecla de Windows, comando o súper.
    pub const SUPER: Self = Self {
        super_key: true,
        ..Self::NONE
    };
    /// Solo el bloqueo de mayúsculas.
    pub const CAPS_LOCK: Self = Self {
        caps_lock: true,
        ..Self::NONE
    };

    /// `true` si no hay ninguno pulsado. El bloqueo de mayúsculas no cuenta:
    /// no es una tecla pulsada.
    pub const fn is_empty(self) -> bool {
        !(self.shift || self.ctrl || self.alt || self.super_key)
    }

    /// Los modificadores de los dos juntos, y el bloqueo si lo lleva alguno.
    pub const fn union(self, other: Self) -> Self {
        Self {
            shift: self.shift || other.shift,
            ctrl: self.ctrl || other.ctrl,
            alt: self.alt || other.alt,
            super_key: self.super_key || other.super_key,
            caps_lock: self.caps_lock || other.caps_lock,
        }
    }
}

/// Qué le pasó a la tecla.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KeyAction {
    /// Se pulsó.
    Press,
    /// Sigue pulsada y el teclado la repite.
    Repeat,
    /// Se soltó.
    Release,
}

/// Un evento de ratón sobre la rejilla.
///
/// La posición va en celdas, y la calcula la vista, que conoce el tamaño real
/// de su celda. Si el programa pidió la posición en píxeles (`?1016`), el
/// backend la deduce de la celda y del [`CellPixels`](crate::CellPixels) del
/// último `resize`, apuntando al centro de la celda.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MouseEvent {
    /// Qué pasó.
    pub kind: MouseEventKind,
    /// Los modificadores que estaban pulsados.
    pub mods: Modifiers,
    /// Columna de la celda bajo el puntero, con la 0 a la izquierda.
    pub col: u16,
    /// Fila de la pantalla bajo el puntero, con la 0 arriba.
    pub row: u16,
}

/// Qué pasó con el ratón.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MouseEventKind {
    /// Se pulsó un botón.
    Press(MouseButton),
    /// Se soltó un botón.
    Release(MouseButton),
    /// El puntero pasó a otra celda. Lleva el botón que se mantiene pulsado,
    /// si hay alguno.
    Move(Option<MouseButton>),
    /// La rueda giró un paso.
    Wheel(WheelDirection),
}

/// Un botón del ratón.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MouseButton {
    /// El izquierdo.
    Left,
    /// El central.
    Middle,
    /// El derecho.
    Right,
}

/// Hacia dónde giró la rueda.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WheelDirection {
    /// Hacia arriba: hacia lo más antiguo.
    Up,
    /// Hacia abajo.
    Down,
    /// Hacia la izquierda.
    Left,
    /// Hacia la derecha.
    Right,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mayús+A en un teclado español, con la tecla física de Windows.
    fn shift_a() -> KeyEvent {
        KeyEvent {
            key: Key::Char('a'),
            mods: Modifiers::SHIFT,
            consumed_mods: Modifiers::SHIFT,
            text: Some("A".to_owned()),
            unshifted: Some('a'),
            action: KeyAction::Press,
            physical: Some(PhysicalKey {
                vk: 0x41,
                scan: 0x1e,
            }),
        }
    }

    fn round_trip(event: &InputEvent) -> InputEvent {
        let json = serde_json::to_string(event).unwrap();
        serde_json::from_str(&json).unwrap()
    }

    #[test]
    fn una_tecla_va_y_vuelve_por_json_con_su_forma_exacta() {
        let event = InputEvent::Key(shift_a());
        let json = serde_json::to_string(&event).unwrap();
        assert_eq!(
            json,
            concat!(
                r#"{"Key":{"key":{"Char":"a"},"#,
                r#""mods":{"shift":true,"ctrl":false,"alt":false,"super_key":false,"caps_lock":false},"#,
                r#""consumed_mods":{"shift":true,"ctrl":false,"alt":false,"super_key":false,"caps_lock":false},"#,
                r#""text":"A","unshifted":"a","action":"Press","#,
                r#""physical":{"vk":65,"scan":30}}}"#,
            )
        );
        assert_eq!(serde_json::from_str::<InputEvent>(&json).unwrap(), event);
    }

    #[test]
    fn una_tecla_sin_texto_ni_tecla_fisica_va_y_vuelve() {
        let event = InputEvent::Key(KeyEvent {
            key: Key::ArrowUp,
            mods: Modifiers::CTRL
                .union(Modifiers::ALT)
                .union(Modifiers::CAPS_LOCK),
            consumed_mods: Modifiers::NONE,
            text: None,
            unshifted: None,
            action: KeyAction::Release,
            physical: None,
        });
        let json = serde_json::to_string(&event).unwrap();
        assert_eq!(
            json,
            concat!(
                r#"{"Key":{"key":"ArrowUp","#,
                r#""mods":{"shift":false,"ctrl":true,"alt":true,"super_key":false,"caps_lock":true},"#,
                r#""consumed_mods":{"shift":false,"ctrl":false,"alt":false,"super_key":false,"caps_lock":false},"#,
                r#""text":null,"unshifted":null,"action":"Release","physical":null}}"#,
            )
        );
        assert_eq!(serde_json::from_str::<InputEvent>(&json).unwrap(), event);
    }

    #[test]
    fn todas_las_teclas_van_y_vuelven() {
        let mut keys = vec![
            Key::Unidentified,
            Key::Char('a'),
            Key::Char(' '),
            Key::Char('ñ'),
            Key::Char('\u{1F600}'),
            Key::Enter,
            Key::Tab,
            Key::Backspace,
            Key::Escape,
            Key::Insert,
            Key::Delete,
            Key::Home,
            Key::End,
            Key::PageUp,
            Key::PageDown,
            Key::ArrowUp,
            Key::ArrowDown,
            Key::ArrowLeft,
            Key::ArrowRight,
        ];
        keys.extend((1..=24).map(Key::F));
        for key in keys {
            for action in [KeyAction::Press, KeyAction::Repeat, KeyAction::Release] {
                let event = InputEvent::Key(KeyEvent {
                    key,
                    action,
                    ..shift_a()
                });
                assert_eq!(round_trip(&event), event, "{key:?} {action:?}");
            }
        }
        assert_eq!(serde_json::to_string(&Key::F(5)).unwrap(), r#"{"F":5}"#);
    }

    #[test]
    fn el_texto_de_un_metodo_de_entrada_va_sin_tecla() {
        // La forma que pide win32-input-mode para el texto que no viene de
        // una tecla: tecla virtual 0 y el carácter.
        let event = InputEvent::Key(KeyEvent {
            key: Key::Unidentified,
            mods: Modifiers::NONE,
            consumed_mods: Modifiers::NONE,
            text: Some("ñandú".to_owned()),
            unshifted: None,
            action: KeyAction::Press,
            physical: Some(PhysicalKey { vk: 0, scan: 0 }),
        });
        assert_eq!(round_trip(&event), event);
    }

    #[test]
    fn el_raton_va_y_vuelve_por_json() {
        let kinds = [
            MouseEventKind::Press(MouseButton::Left),
            MouseEventKind::Press(MouseButton::Middle),
            MouseEventKind::Release(MouseButton::Right),
            MouseEventKind::Move(None),
            MouseEventKind::Move(Some(MouseButton::Left)),
            MouseEventKind::Wheel(WheelDirection::Up),
            MouseEventKind::Wheel(WheelDirection::Down),
            MouseEventKind::Wheel(WheelDirection::Left),
            MouseEventKind::Wheel(WheelDirection::Right),
        ];
        for kind in kinds {
            let event = InputEvent::Mouse(MouseEvent {
                kind,
                mods: Modifiers::SHIFT,
                col: 199,
                row: 59,
            });
            assert_eq!(round_trip(&event), event, "{kind:?}");
        }
        let event = InputEvent::Mouse(MouseEvent {
            kind: MouseEventKind::Press(MouseButton::Left),
            mods: Modifiers::NONE,
            col: 3,
            row: 1,
        });
        assert_eq!(
            serde_json::to_string(&event).unwrap(),
            concat!(
                r#"{"Mouse":{"kind":{"Press":"Left"},"#,
                r#""mods":{"shift":false,"ctrl":false,"alt":false,"super_key":false,"caps_lock":false},"#,
                r#""col":3,"row":1}}"#,
            )
        );
    }

    #[test]
    fn el_pegado_y_el_foco_van_y_vuelven_por_json() {
        let paste = InputEvent::Paste("línea 1\nlínea 2\u{1b}[201~".to_owned());
        assert_eq!(round_trip(&paste), paste);
        assert_eq!(
            serde_json::to_string(&InputEvent::Paste("hola".to_owned())).unwrap(),
            r#"{"Paste":"hola"}"#
        );
        for gained in [true, false] {
            assert_eq!(
                round_trip(&InputEvent::Focus(gained)),
                InputEvent::Focus(gained)
            );
        }
        assert_eq!(
            serde_json::to_string(&InputEvent::Focus(true)).unwrap(),
            r#"{"Focus":true}"#
        );
    }

    #[test]
    fn al_deserializar_se_rechaza_un_evento_que_no_existe() {
        for json in [
            r#"{"Scroll":3}"#,
            r#"{"Key":{"key":"Enter"}}"#,
            r#"{"Key":{"key":"F13Extra","mods":{"shift":false,"ctrl":false,"alt":false,"super_key":false,"caps_lock":false},"consumed_mods":{"shift":false,"ctrl":false,"alt":false,"super_key":false,"caps_lock":false},"text":null,"unshifted":null,"action":"Press","physical":null}}"#,
            // Sin el bloqueo de mayúsculas, que no se omite.
            r#"{"Key":{"key":"Enter","mods":{"shift":false,"ctrl":false,"alt":false,"super_key":false},"consumed_mods":{"shift":false,"ctrl":false,"alt":false,"super_key":false,"caps_lock":false},"text":null,"unshifted":null,"action":"Press","physical":null}}"#,
            r#"{"Focus":"sí"}"#,
            "null",
        ] {
            assert!(
                serde_json::from_str::<InputEvent>(json).is_err(),
                "se aceptó {json}"
            );
        }
    }

    #[test]
    fn los_modificadores_se_juntan_y_se_sabe_si_no_hay_ninguno() {
        assert!(Modifiers::NONE.is_empty());
        assert!(Modifiers::default().is_empty());
        for one in [
            Modifiers::SHIFT,
            Modifiers::CTRL,
            Modifiers::ALT,
            Modifiers::SUPER,
        ] {
            assert!(!one.is_empty(), "{one:?}");
            assert_eq!(one.union(Modifiers::NONE), one);
            assert_eq!(Modifiers::NONE.union(one), one);
        }
        // El bloqueo de mayúsculas no es una tecla pulsada.
        assert!(Modifiers::CAPS_LOCK.is_empty());
        assert!(!Modifiers::CAPS_LOCK.union(Modifiers::SHIFT).is_empty());
        assert_eq!(
            Modifiers::CTRL.union(Modifiers::SHIFT),
            Modifiers {
                shift: true,
                ctrl: true,
                alt: false,
                super_key: false,
                caps_lock: false,
            }
        );
        assert_eq!(
            Modifiers::ALT.union(Modifiers::SUPER),
            Modifiers {
                shift: false,
                ctrl: false,
                alt: true,
                super_key: true,
                caps_lock: false,
            }
        );
        assert_eq!(
            Modifiers::CAPS_LOCK.union(Modifiers::CTRL),
            Modifiers {
                shift: false,
                ctrl: true,
                alt: false,
                super_key: false,
                caps_lock: true,
            }
        );
        assert_eq!(
            Modifiers::CTRL.union(Modifiers::CAPS_LOCK),
            Modifiers::CAPS_LOCK.union(Modifiers::CTRL)
        );
        // Cada constante enciende solo lo suyo.
        let flags = |mods: Modifiers| {
            [
                mods.shift,
                mods.ctrl,
                mods.alt,
                mods.super_key,
                mods.caps_lock,
            ]
        };
        assert_eq!(flags(Modifiers::NONE), [false, false, false, false, false]);
        assert_eq!(flags(Modifiers::SHIFT), [true, false, false, false, false]);
        assert_eq!(flags(Modifiers::CTRL), [false, true, false, false, false]);
        assert_eq!(flags(Modifiers::ALT), [false, false, true, false, false]);
        assert_eq!(flags(Modifiers::SUPER), [false, false, false, true, false]);
        assert_eq!(
            flags(Modifiers::CAPS_LOCK),
            [false, false, false, false, true]
        );
    }
}
