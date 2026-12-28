//! El cuadro en el que se le escribe a un agente, y el menú que puede tener delante, con el
//! pegado entre corchetes pedido (`paste on`).
//!
//! Lo que enseña al pegarle algo largo está leído de los documentos y del código de los de
//! verdad (`docs/plan-hito-3.md`, «Lo que se sabe»). Lo que no se sabe de ellos está elegido, y
//! la ayuda dice qué, en «Cómo recibe un pegado».

use std::io;
use std::mem;

use tg_testkit::fake_agent::{Report, Role, Scanner};

use crate::input::Input;
use crate::output::Output;

const PASTE_BEGIN: &[u8] = b"\x1b[200~";
const PASTE_END: &[u8] = b"\x1b[201~";

const ESCAPE: u8 = 0x1b;
const CTRL_C: &[u8] = b"\x03";
const ENTER: &[u8] = b"\r";
const DELETE: u8 = 0x7f;

/// Las flechas, también como las manda un terminal con el cursor de aplicación.
const UP: [&[u8]; 2] = [b"\x1b[A", b"\x1bOA"];
const DOWN: [&[u8]; 2] = [b"\x1b[B", b"\x1bOB"];

/// Hasta cuándo se espera.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Until {
    /// Hasta que pulsen Intro.
    Enter,
    /// Hasta que le hayan pegado algo tantas veces.
    Pastes(u8),
    /// Hasta que elijan una opción de un menú con tantas.
    Choice(u8),
    /// Hasta que lo echen.
    Forever,
}

/// Lo que le han escrito a un agente, y lo que enseña de ello. Dura lo que el programa: lo que
/// se queda sin mandar sigue ahí en la orden siguiente.
pub struct Composer {
    /// De quién hace, si hace de alguno. Sin nadie, lo pegado se ve siempre entero.
    role: Option<Role>,
    splitter: Splitter,
    /// Cuántos pegados ha enseñado con una señal.
    signs: u32,
    /// Lo último pegado, mientras no llegue otra cosa.
    last_paste: Option<Vec<u8>>,
    /// Lo tecleado que todavía no ha dicho.
    typed: Vec<u8>,
    /// Lo tecleado que se ve y todavía no ha enseñado.
    echo: Vec<u8>,
    /// Si en la línea del cursor hay algo suyo.
    is_line_used: bool,
}

impl Composer {
    pub fn new(role: Option<Role>) -> Self {
        Self {
            role,
            splitter: Splitter::default(),
            signs: 0,
            last_paste: None,
            typed: Vec::new(),
            echo: Vec::new(),
            is_line_used: false,
        }
    }

    /// Espera a que le escriban, y dice todo lo que le llega según llega. Da si sigue: con el
    /// segundo Ctrl+C, o si ya no va a llegar nada, no.
    pub fn wait(&mut self, until: Until, input: &mut Input, output: &Output) -> io::Result<bool> {
        let mut menu = None;
        if let Until::Choice(options) = until {
            self.leave_line(output)?;
            menu = Some(Menu::open(options, output)?);
            self.is_line_used = true;
        }
        let (mut pastes, mut interrupts) = (0_u8, 0);
        while let Some(chunk) = input.next_chunk()? {
            let mut bytes = chunk.into_iter();
            while let Some(byte) = bytes.next() {
                let ends = match self.splitter.feed(byte) {
                    None => None,
                    Some(Piece::Pasted(text)) => {
                        self.paste(text, menu.is_none(), output)?;
                        pastes = pastes.saturating_add(1);
                        (until == Until::Pastes(pastes)).then_some(true)
                    }
                    Some(Piece::Typed(key)) if key == ENTER => {
                        self.tell(output)?;
                        self.last_paste = None;
                        output.note(&match &menu {
                            Some(menu) => Report::Chosen(menu.marked),
                            None => Report::Sent,
                        })?;
                        self.leave_line(output)?;
                        (until == Until::Enter || menu.is_some()).then_some(true)
                    }
                    Some(Piece::Typed(key)) => {
                        self.typed.extend(&key);
                        match &mut menu {
                            Some(menu) => menu.press(&key, output)?,
                            None => self.type_in(&key),
                        }
                        interrupts += u8::from(key == CTRL_C);
                        (interrupts == 2).then_some(false)
                    }
                };
                if let Some(goes_on) = ends {
                    self.tell(output)?;
                    // Lo que haya llegado detrás es de la orden siguiente.
                    input.put_back(bytes.collect());
                    return Ok(goes_on);
                }
            }
            self.tell(output)?;
        }
        // Un pegado sin cerrar, o un Escape: se dice tal como llegó.
        self.typed.extend(self.splitter.take_rest());
        self.tell(output)?;
        Ok(false)
    }

    /// Apunta lo que se ve de una tecla: un carácter, o Ctrl+J, que mete un salto de línea.
    fn type_in(&mut self, key: &[u8]) {
        self.last_paste = None;
        match key {
            b"\n" => self.echo.extend(b"\r\n"),
            &[byte] if byte >= b' ' && byte != DELETE => self.echo.push(byte),
            _ => {}
        }
    }

    /// Dice lo tecleado hasta ahora, y lo enseña.
    fn tell(&mut self, output: &Output) -> io::Result<()> {
        if !self.typed.is_empty() {
            output.note(&Report::Typed(mem::take(&mut self.typed)))?;
        }
        // Un carácter partido entre dos lecturas se enseña con la segunda.
        let is_cut = str::from_utf8(&self.echo).is_err_and(|error| error.error_len().is_none());
        if self.echo.is_empty() || is_cut {
            return Ok(());
        }
        let echo = mem::take(&mut self.echo);
        self.is_line_used = !echo.ends_with(b"\n");
        output.write(String::from_utf8_lossy(&echo).as_bytes())
    }

    /// Dice lo pegado y, con `is_shown`, lo enseña: el texto o, si es largo, la señal del agente
    /// del que hace.
    fn paste(&mut self, text: Vec<u8>, is_shown: bool, output: &Output) -> io::Result<()> {
        self.tell(output)?;
        output.note(&Report::Pasted(text.clone()))?;
        if !is_shown {
            return Ok(());
        }
        let lines = String::from_utf8_lossy(&text)
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        // En opencode, pegar dos veces seguidas lo mismo lo despliega.
        let is_again = self.last_paste.as_ref() == Some(&text);
        self.last_paste = Some(text);
        let role = self.role;
        let role = role.filter(|role| !(is_again && *role == Role::OpenCode));
        if let Some(sign) = role.and_then(|role| sign(role, &lines, self.signs + 1)) {
            self.signs += 1;
            // En su línea, para que no la parta el borde de la pantalla.
            self.leave_line(output)?;
            self.is_line_used = true;
            return output.write(sign.as_bytes());
        }
        let is_seen = |char: &char| *char == '\n' || !char.is_control();
        let seen: String = lines.chars().filter(is_seen).collect();
        if seen.is_empty() {
            return Ok(());
        }
        self.is_line_used = !seen.ends_with('\n');
        output.write(seen.replace('\n', "\r\n").as_bytes())
    }

    /// Pasa a otra línea, si en esta hay algo.
    fn leave_line(&mut self, output: &Output) -> io::Result<()> {
        if mem::take(&mut self.is_line_used) {
            output.write(b"\r\n")?;
        }
        Ok(())
    }
}

/// Un menú, con una opción marcada. Se mueve con las flechas.
struct Menu {
    options: u8,
    /// Contando desde 1.
    marked: u8,
}

impl Menu {
    /// Lo enseña. La marca va en la última línea, y al moverla solo se escribe ahí.
    fn open(options: u8, output: &Output) -> io::Result<Self> {
        let rows = (1..=options).map(|option| format!("  {option}. Opción {option}\r\n"));
        let rows: String = rows.collect();
        output.write(format!("{rows}❯ 1").as_bytes())?;
        Ok(Self { options, marked: 1 })
    }

    fn press(&mut self, key: &[u8], output: &Output) -> io::Result<()> {
        let marked = if UP.contains(&key) {
            self.marked - 1
        } else if DOWN.contains(&key) {
            self.marked + 1
        } else {
            return Ok(());
        };
        self.marked = marked.clamp(1, self.options);
        output.write(format!("\r❯ {}", self.marked).as_bytes())
    }
}

/// Lo que enseña ese agente en lugar de un texto pegado, si es bastante largo. `number` es
/// cuántas lleva con esta.
fn sign(role: Role, text: &str, number: u32) -> Option<String> {
    let chars = text.chars().count();
    let lines = text.matches('\n').count() + 1;
    let (is_long, sign) = match role {
        Role::ClaudeCode => (
            chars > 800 || lines > 3,
            format!("[Pasted text #{number} +{lines} lines]"),
        ),
        Role::Codex => (chars > 1_000, format!("[Pasted Content {chars} chars]")),
        Role::OpenCode => (
            chars > 150 || lines >= 3,
            format!("[Pasted ~{lines} lines]"),
        ),
    };
    is_long.then_some(sign)
}

/// Algo que ha llegado entero.
#[derive(Debug, PartialEq, Eq)]
enum Piece {
    /// Un byte o una secuencia de escape: una tecla, o un trozo de un carácter.
    Typed(Vec<u8>),
    /// Lo que iba entre los corchetes.
    Pasted(Vec<u8>),
}

/// Separa lo pegado de lo tecleado, llegue partido por donde llegue.
#[derive(Default)]
struct Splitter {
    scanner: Scanner,
    /// Lo que ha llegado y todavía no es nada entero.
    held: Vec<u8>,
    /// Si lo que está llegando es un pegado.
    is_pasting: bool,
}

impl Splitter {
    fn feed(&mut self, byte: u8) -> Option<Piece> {
        if self.is_pasting {
            self.held.push(byte);
            let len = self.held.strip_suffix(PASTE_END)?.len();
            self.is_pasting = false;
            let text = mem::take(&mut self.held);
            return Some(Piece::Pasted(text[PASTE_BEGIN.len()..len].to_vec()));
        }
        let ends = self.scanner.feed(byte).is_some();
        // Un Escape deja a medias lo que hubiera, que casi siempre es otro Escape.
        if byte == ESCAPE && !self.held.is_empty() {
            return Some(Piece::Typed(mem::replace(&mut self.held, vec![byte])));
        }
        self.held.push(byte);
        if self.held == PASTE_BEGIN {
            self.is_pasting = true;
        }
        // A `ESC O` le falta otro byte: es una flecha con el cursor de aplicación.
        let is_key = ends && !self.is_pasting && self.held != b"\x1bO";
        is_key.then(|| Piece::Typed(mem::take(&mut self.held)))
    }

    /// Lo que se ha quedado a medias.
    fn take_rest(&mut self) -> Vec<u8> {
        mem::take(&mut self.held)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lo_pegado_se_separa_de_lo_tecleado() {
        let typed = |bytes: &[u8]| Piece::Typed(bytes.into());
        let pasted = |bytes: &[u8]| Piece::Pasted(bytes.into());
        for (bytes, expected, rest) in [
            (&b"a\r"[..], vec![typed(b"a"), typed(b"\r")], &b""[..]),
            (
                b"\x1b[200~a\r\nb\x03\x1b[A\x1b[201~\r",
                vec![pasted(b"a\r\nb\x03\x1b[A"), typed(b"\r")],
                b"",
            ),
            (b"\x1b[200~\x1b[201~", vec![pasted(b"")], b""),
            // Dentro de uno no empieza otro.
            (
                b"\x1b[200~\x1b[200~\x1b[201~",
                vec![pasted(b"\x1b[200~")],
                b"",
            ),
            // Una flecha, Alt+Intro, y un cierre que no cierra nada.
            (
                b"\x1b[A\x1b\r\x1b[201~",
                vec![typed(b"\x1b[A"), typed(b"\x1b\r"), typed(b"\x1b[201~")],
                b"",
            ),
            // Escape, y detrás un pegado, otro Escape o un pegado sin cerrar.
            (
                b"\x1b\x1b[200~a\x1b[201~",
                vec![typed(b"\x1b"), pasted(b"a")],
                b"",
            ),
            (b"\x1b\x1b", vec![typed(b"\x1b")], b"\x1b"),
            (b"\x1b[200~ab", vec![], b"\x1b[200~ab"),
            (b"\x1bOAa", vec![typed(b"\x1bOA"), typed(b"a")], b""),
        ] {
            let mut splitter = Splitter::default();
            let pieces = bytes.iter().filter_map(|&byte| splitter.feed(byte));
            assert_eq!(pieces.collect::<Vec<_>>(), expected, "{bytes:?}");
            assert_eq!(splitter.take_rest(), rest, "{bytes:?}");
        }
    }

    /// Los umbrales de la tabla del plan, y uno menos.
    #[test]
    fn cada_agente_ensena_su_senal_desde_su_umbral() {
        let lines = |count: usize| vec!["a"; count].join("\n");
        let chars = |count: usize| "ñ".repeat(count);
        let claude = Role::ClaudeCode;
        for (role, text, expected) in [
            (claude, lines(3), None),
            (claude, lines(4), Some("[Pasted text #7 +4 lines]")),
            (claude, chars(800), None),
            (claude, chars(801), Some("[Pasted text #7 +1 lines]")),
            (Role::Codex, lines(500), None),
            (Role::Codex, chars(1_000), None),
            (
                Role::Codex,
                chars(1_001),
                Some("[Pasted Content 1001 chars]"),
            ),
            (Role::OpenCode, lines(2), None),
            (Role::OpenCode, lines(3), Some("[Pasted ~3 lines]")),
            (Role::OpenCode, chars(150), None),
            (Role::OpenCode, chars(151), Some("[Pasted ~1 lines]")),
        ] {
            let found = sign(role, &text, 7);
            assert_eq!(found.as_deref(), expected, "{role:?}");
        }
    }
}
