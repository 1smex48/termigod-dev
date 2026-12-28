//! Pegar un texto solo si el programa sabe que es un pegado, y pulsar Intro solo si se
//! sigue viendo.
//!
//! Aquí están las respuestas de [`TerminalHost::paste_framed`](crate::TerminalHost::paste_framed),
//! [`since`](crate::TerminalHost::since) y [`submit`](crate::TerminalHost::submit), y lo que
//! el terminal guarda del último pegado. Ninguna lleva nada de lo que se pega ni de lo que
//! hay en la pantalla.

use serde::{Deserialize, Serialize};

/// Un pegado de [`TerminalHost::paste_framed`](crate::TerminalHost::paste_framed).
///
/// **Solo vale para el último de su terminal.** El número no se repite en todo el
/// anfitrión, así que el de un terminal no vale para otro, ni el de un pegado para el
/// siguiente. No sirve de nada guardarlo para cuando el anfitrión ya no esté.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PasteId(u64);

impl PasteId {
    /// El pegado con ese número. Los reparte el anfitrión.
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// El número.
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// Qué ha pasado al pegar con [`TerminalHost::paste_framed`](crate::TerminalHost::paste_framed).
/// Menos con [`Done`](Self::Done), **al programa no le ha llegado ni un byte**.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Pasted {
    /// Está mandado entero, cada trozo entre sus corchetes. No dice que el programa lo haya
    /// leído: eso se sabe porque lo enseña ([`Since::seen`]).
    Done {
        /// Para preguntar por él y para pulsar Intro.
        paste: PasteId,
        /// Si ya había algo tecleado y sin mandar, o puede que lo hubiera. Entonces el
        /// pegado va detrás de una frase a medias, y
        /// [`submit`](crate::TerminalHost::submit) no pulsa Intro: lo pulsa el usuario.
        typed_before: bool,
    },
    /// El programa no tiene pedido el pegado entre corchetes: cada salto de línea le
    /// llegaría como un Intro.
    NoBrackets,
    /// El programa está a medias de pintar la pantalla (modo 2026), y no se puede saber
    /// cuántas veces está la señal. Dura 150 ms como mucho: se puede volver a pedir.
    Repainting,
    /// El programa ya ha acabado.
    Ended,
}

/// Cómo está un pegado: lo que contesta [`TerminalHost::since`](crate::TerminalHost::since).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Since {
    /// Si la señal está en la pantalla más veces que antes de pegar. Si no se puede
    /// asegurar, es que no: los casos están en
    /// [`TerminalHost::since`](crate::TerminalHost::since).
    pub seen: bool,
    /// Qué se ha tecleado desde entonces.
    pub typed: TypedSince,
}

/// Qué se ha tecleado en un terminal desde un pegado.
///
/// Si solo ha sido un Intro y después el programa dice que se pone a trabajar, el pegado
/// está mandado, y lo que se teclee luego ya no cuenta: sigue siendo
/// [`Enter`](Self::Enter).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TypedSince {
    /// Nada.
    #[default]
    Nothing,
    /// Un Intro de los que mandan, y nada más. Lo haya pulsado el usuario o
    /// [`submit`](crate::TerminalHost::submit).
    Enter,
    /// Otra cosa, o algo más que un Intro.
    More,
}

/// Qué ha hecho [`TerminalHost::submit`](crate::TerminalHost::submit). Menos con
/// [`Pressed`](Self::Pressed), **no se ha pulsado nada**.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Submitted {
    /// Ha pulsado Intro. Que el programa lo haya mandado lo dice él, poniéndose a trabajar.
    Pressed,
    /// Había algo tecleado antes del pegado, o se ha tecleado después. También si lo que se
    /// pulsó fue el Intro de este mismo pegado: no se pulsa dos veces.
    Typed,
    /// Lo último que ha dicho el programa es que trabaja o que espera algo del usuario.
    Busy,
    /// No se ve la señal, o no se puede asegurar ([`Since::seen`]).
    NotSeen,
}

/// Lo que se guarda del último pegado.
pub(crate) struct LastPaste {
    pub id: PasteId,
    /// Lo que enseña el programa cuando lo ha recibido. No sale de aquí.
    pub sign: String,
    /// Cuántas veces estaba ya en la pantalla.
    pub before: usize,
    /// En qué pantalla se pegó. En la otra no vale la cuenta.
    pub alt_screen: bool,
    /// Si después ha cambiado el tamaño. Al recolocarse las líneas puede volver a verse una
    /// señal de antes, así que tampoco vale.
    pub resized: bool,
    pub typed_before: bool,
}

/// El texto, con un espacio en el sitio de cada carácter de control que no sea un salto de
/// línea o un tabulador.
///
/// Los núcleos cambian algunos, y no todos: libghostty deja pasar el retorno de carro, que
/// es lo que manda Intro, y los de 8 bits, uno de los cuales también empieza una secuencia.
/// Dentro de los corchetes no tendrían que hacer nada, pero eso depende de cada programa.
pub(crate) fn without_controls(text: &str) -> String {
    let is_kept = |character: char| !character.is_control() || matches!(character, '\n' | '\t');
    let characters = text.chars();
    characters
        .map(|character| if is_kept(character) { character } else { ' ' })
        .collect()
}

/// Si `bytes` es un solo pegado entre corchetes, entero, y nada de lo que lleva dentro los
/// puede cerrar.
///
/// Se mira en lo que se va a escribir, y no en los modos, para que no haya dos sitios que
/// puedan decir cosas distintas.
pub(crate) fn is_framed(bytes: &[u8]) -> bool {
    let inside = bytes.strip_prefix(b"\x1b[200~");
    let inside = inside.and_then(|rest| rest.strip_suffix(b"\x1b[201~"));
    inside.is_some_and(|inside| !inside.contains(&0x1b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_vale_un_pegado_entero_que_no_se_pueda_cerrar_por_dentro() {
        for (bytes, expected) in [
            ("\x1b[200~hola\nñ\x1b[201~", true),
            ("\x1b[200~\x1b[201~", true),
            ("hola", false),
            ("", false),
            ("\x1b[200~hola", false),
            ("hola\x1b[201~", false),
            // El principio y el final no pueden ser los mismos bytes.
            ("\x1b[201~", false),
            ("\x1b[200~a\x1b[201~\r\x1b[201~", false),
            ("\x1b[200~a\x1b[201~\x1b[200~b\x1b[201~", false),
            ("\x1b[200~a\x1bb\x1b[201~", false),
        ] {
            assert_eq!(is_framed(bytes.as_bytes()), expected, "{bytes:?}");
        }
    }

    /// Lo que cruza a otro proceso en el hito 4, con su forma.
    #[test]
    fn las_respuestas_van_y_vuelven_por_json() {
        #[track_caller]
        fn check<T>(value: T, json: &str)
        where
            T: Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
        {
            assert_eq!(serde_json::to_string(&value).unwrap(), json);
            assert_eq!(serde_json::from_str::<T>(json).unwrap(), value);
        }
        let paste = PasteId::new(7);
        let done = Pasted::Done {
            paste,
            typed_before: true,
        };
        check(paste, "7");
        check(done, r#"{"Done":{"paste":7,"typed_before":true}}"#);
        check(Pasted::NoBrackets, r#""NoBrackets""#);
        check(Pasted::Repainting, r#""Repainting""#);
        check(Pasted::Ended, r#""Ended""#);
        for (typed, name) in [
            (TypedSince::Nothing, "Nothing"),
            (TypedSince::Enter, "Enter"),
            (TypedSince::More, "More"),
        ] {
            let since = Since { seen: true, typed };
            check(since, &format!(r#"{{"seen":true,"typed":"{name}"}}"#));
        }
        check(Submitted::Pressed, r#""Pressed""#);
        check(Submitted::Typed, r#""Typed""#);
        check(Submitted::Busy, r#""Busy""#);
        check(Submitted::NotSeen, r#""NotSeen""#);
    }
}
