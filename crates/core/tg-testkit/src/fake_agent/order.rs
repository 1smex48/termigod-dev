//! Las órdenes de un guion: su forma en texto y los bytes de las que
//! escriben una secuencia.

use std::fmt;
use std::ops::RangeInclusive;

use super::escape::{escape, unescape};
use super::{EXIT_EXPIRED, EXIT_FAILED};

/// Lo más que vive un `fake-agent`, y el plazo más largo de una orden, en
/// milisegundos. Es lo que tarda cargo-nextest en matar un test.
pub const LIFETIME_MS: u32 = 120_000;

/// La variable de entorno que acorta [`LIFETIME_MS`] en un `fake-agent` y en
/// sus hijos, que la heredan. Va en milisegundos.
pub const LIFETIME_VAR: &str = "TG_FAKE_AGENT_LIFETIME_MS";

/// La variable de entorno con la ruta del guion, o de una carpeta con uno para cada arranque.
/// Con ella, `fake-agent` no mira sus argumentos: así se hace pasar por otro programa.
pub const SCRIPT_VAR: &str = "TG_FAKE_AGENT_SCRIPT";

/// La variable de entorno con la ruta de un archivo en el que se repiten los avisos,
/// para cuando nadie enseña lo que sale por el terminal. Con un reparto no se mira: para eso
/// está [`Cast::launches`](super::Cast::launches).
pub const REPORTS_VAR: &str = "TG_FAKE_AGENT_REPORTS";

/// La variable de entorno con lo que contesta a `--version`, entero. Cada agente lo dice
/// a su manera.
pub const VERSION_VAR: &str = "TG_FAKE_AGENT_VERSION";

/// Una orden de un guion. Qué hace cada una está en la tabla del
/// [módulo](super); aquí van solo sus datos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Order {
    /// `write BYTES`, con un byte al menos.
    Write(Vec<u8>),
    /// `sync-begin`.
    SyncBegin,
    /// `sync-end`.
    SyncEnd,
    /// `alt-enter`.
    AltEnter,
    /// `alt-leave`.
    AltLeave,
    /// `win32-input on` o `win32-input off`.
    Win32Input(bool),
    /// `kitty-push N`, de 0 a 31.
    KittyPush(u8),
    /// `kitty-pop`.
    KittyPop,
    /// `title TEXTO`.
    Title(Vec<u8>),
    /// `osc7 URL`.
    Osc7(Vec<u8>),
    /// `osc8 URL TEXTO`.
    Osc8 {
        /// Adónde lleva.
        url: Vec<u8>,
        /// Lo que se ve.
        text: Vec<u8>,
    },
    /// `osc133 CUERPO`.
    Osc133(Vec<u8>),
    /// `osc7501 CUERPO`.
    Osc7501(Vec<u8>),
    /// `flood N`: tantos MiB, de 1 a 1024.
    Flood(u32),
    /// `sleep MS`.
    Sleep(u32),
    /// `hang`.
    Hang,
    /// `raw`.
    Raw,
    /// `cooked`.
    Cooked,
    /// `query MS BYTES`.
    Query {
        /// Cuánto espera la respuesta.
        timeout_ms: u32,
        /// La consulta. Vacía, solo espera.
        bytes: Vec<u8>,
    },
    /// `if-reply MS BYTES`, con un byte al menos.
    IfReply {
        /// Cuánto espera la respuesta.
        timeout_ms: u32,
        /// La consulta.
        bytes: Vec<u8>,
    },
    /// `read MARCA`, o `read` hasta el fin de la entrada.
    Read(Option<Vec<u8>>),
    /// `prompt`, o `prompt deaf` si es `true`.
    Prompt {
        /// Sordo: ni con Intro sigue.
        deaf: bool,
    },
    /// `paste on` o `paste off`.
    Paste(bool),
    /// `wait-paste N`: hasta el pegado número N, de 1 a 9.
    WaitPaste(u8),
    /// `menu N`: con tantas opciones, de 1 a 9.
    Menu(u8),
    /// `keys`.
    Keys,
    /// `pid`.
    Pid,
    /// `size`.
    Size,
    /// `watch-size MS`.
    WatchSize(u32),
    /// `env NOMBRE`.
    Env(String),
    /// `cwd`.
    Cwd,
    /// `args`.
    Args,
    /// `create-file NOMBRE BYTES`, o sin bytes para uno vacío.
    CreateFile {
        /// Dónde está, desde la carpeta actual y con `/`.
        name: String,
        /// Lo que lleva.
        bytes: Vec<u8>,
    },
    /// `change-file NOMBRE BYTES`, o sin bytes para dejarlo vacío.
    ChangeFile {
        /// Dónde está, desde la carpeta actual y con `/`.
        name: String,
        /// Lo que lleva desde ahora, entero.
        bytes: Vec<u8>,
    },
    /// `delete-file NOMBRE`.
    DeleteFile(String),
    /// `commit MENSAJE`.
    Commit(Vec<u8>),
    /// `ctrl-c ignore` o `ctrl-c exit N`.
    OnCtrlC(CtrlC),
    /// `child`, o `child detached` si es `true`.
    Child {
        /// Suelto: fuera del job y del terminal.
        detached: bool,
    },
    /// `family`.
    Family,
    /// `remember`.
    Remember,
    /// `exit N`.
    Exit(u8),
    /// `die N`.
    Die(u8),
}

/// Qué hace `fake-agent` cuando le llega Ctrl+C.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CtrlC {
    /// Decir que llegó y seguir.
    Ignore,
    /// Acabar con este código.
    Exit(u8),
}

impl Order {
    /// Los bytes que escribe la orden, si es de las que solo escriben. Las
    /// cadenas acaban en ST, `ESC \`.
    pub fn sequence(&self) -> Option<Vec<u8>> {
        let osc = |number: &str, body: &[u8]| {
            [b"\x1b]", number.as_bytes(), b";", body, b"\x1b\\"].concat()
        };
        Some(match self {
            Self::Write(bytes) => bytes.clone(),
            Self::SyncBegin => b"\x1b[?2026h".to_vec(),
            Self::SyncEnd => b"\x1b[?2026l".to_vec(),
            Self::AltEnter => b"\x1b[?1049h".to_vec(),
            Self::AltLeave => b"\x1b[?1049l".to_vec(),
            Self::Win32Input(true) => b"\x1b[?9001h".to_vec(),
            Self::Win32Input(false) => b"\x1b[?9001l".to_vec(),
            Self::Paste(true) => b"\x1b[?2004h".to_vec(),
            Self::Paste(false) => b"\x1b[?2004l".to_vec(),
            Self::KittyPush(flags) => format!("\x1b[>{flags}u").into_bytes(),
            Self::KittyPop => b"\x1b[<u".to_vec(),
            Self::Title(text) => osc("2", text),
            Self::Osc7(url) => osc("7", url),
            Self::Osc8 { url, text } => [osc("8;", url), text.clone(), osc("8;", b"")].concat(),
            Self::Osc133(body) => osc("133", body),
            Self::Osc7501(body) => osc("7501", body),
            _ => return None,
        })
    }

    /// El nombre de la orden en el texto.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Write(_) => "write",
            Self::SyncBegin => "sync-begin",
            Self::SyncEnd => "sync-end",
            Self::AltEnter => "alt-enter",
            Self::AltLeave => "alt-leave",
            Self::Win32Input(_) => "win32-input",
            Self::KittyPush(_) => "kitty-push",
            Self::KittyPop => "kitty-pop",
            Self::Title(_) => "title",
            Self::Osc7(_) => "osc7",
            Self::Osc8 { .. } => "osc8",
            Self::Osc133(_) => "osc133",
            Self::Osc7501(_) => "osc7501",
            Self::Flood(_) => "flood",
            Self::Sleep(_) => "sleep",
            Self::Hang => "hang",
            Self::Raw => "raw",
            Self::Cooked => "cooked",
            Self::Query { .. } => "query",
            Self::IfReply { .. } => "if-reply",
            Self::Read(_) => "read",
            Self::Prompt { .. } => "prompt",
            Self::Paste(_) => "paste",
            Self::WaitPaste(_) => "wait-paste",
            Self::Menu(_) => "menu",
            Self::Keys => "keys",
            Self::Pid => "pid",
            Self::Size => "size",
            Self::WatchSize(_) => "watch-size",
            Self::Env(_) => "env",
            Self::Cwd => "cwd",
            Self::Args => "args",
            Self::CreateFile { .. } => "create-file",
            Self::ChangeFile { .. } => "change-file",
            Self::DeleteFile(_) => "delete-file",
            Self::Commit(_) => "commit",
            Self::OnCtrlC(_) => "ctrl-c",
            Self::Child { .. } => "child",
            Self::Family => "family",
            Self::Remember => "remember",
            Self::Exit(_) => "exit",
            Self::Die(_) => "die",
        }
    }

    /// Si detrás de esta orden no se ejecuta ninguna.
    pub(super) fn is_last(&self) -> bool {
        matches!(self, Self::Hang | Self::Exit(_) | Self::Die(_))
    }

    /// Lee una línea que no está en blanco ni es un comentario, sin espacios
    /// delante.
    pub(super) fn parse(line: &str) -> Result<Self, String> {
        let (name, rest) = match line.split_once(' ') {
            Some((name, rest)) => (name, Some(rest)),
            None => (line, None),
        };
        let mut args = Args { name, rest };
        let order = match name {
            "write" => Self::Write(args.bytes("BYTES")?),
            "sync-begin" => Self::SyncBegin,
            "sync-end" => Self::SyncEnd,
            "alt-enter" => Self::AltEnter,
            "alt-leave" => Self::AltLeave,
            "win32-input" => Self::Win32Input(args.is_on()?),
            "kitty-push" => Self::KittyPush(args.number("N", 0..=31)?),
            "kitty-pop" => Self::KittyPop,
            "title" => Self::Title(args.bytes("TEXTO")?),
            "osc7" => Self::Osc7(args.bytes("URL")?),
            "osc8" => Self::Osc8 {
                url: unescape(args.word("URL")?)?,
                text: args.bytes("TEXTO")?,
            },
            "osc133" => Self::Osc133(args.bytes("CUERPO")?),
            "osc7501" => Self::Osc7501(args.bytes("CUERPO")?),
            "flood" => Self::Flood(args.number("N", 1..=1024)?),
            "sleep" => Self::Sleep(args.number("MS", 0..=LIFETIME_MS)?),
            "hang" => Self::Hang,
            "raw" => Self::Raw,
            "cooked" => Self::Cooked,
            "query" => Self::Query {
                timeout_ms: args.number("MS", 0..=LIFETIME_MS)?,
                bytes: args.optional_bytes()?.unwrap_or_default(),
            },
            "if-reply" => Self::IfReply {
                timeout_ms: args.number("MS", 0..=LIFETIME_MS)?,
                bytes: args.bytes("BYTES")?,
            },
            "read" => Self::Read(args.optional_bytes()?),
            "prompt" => Self::Prompt {
                deaf: args.has("deaf")?,
            },
            "paste" => Self::Paste(args.is_on()?),
            "wait-paste" => Self::WaitPaste(args.number("N", 1..=9)?),
            "menu" => Self::Menu(args.number("N", 1..=9)?),
            "keys" => Self::Keys,
            "pid" => Self::Pid,
            "size" => Self::Size,
            "watch-size" => Self::WatchSize(args.number("MS", 0..=LIFETIME_MS)?),
            "env" => Self::Env(args.word("NOMBRE")?.to_owned()),
            "cwd" => Self::Cwd,
            "args" => Self::Args,
            "create-file" => Self::CreateFile {
                name: args.file_name()?,
                bytes: args.optional_bytes()?.unwrap_or_default(),
            },
            "change-file" => Self::ChangeFile {
                name: args.file_name()?,
                bytes: args.optional_bytes()?.unwrap_or_default(),
            },
            "delete-file" => Self::DeleteFile(args.file_name()?),
            "commit" => Self::Commit(args.bytes("MENSAJE")?),
            "ctrl-c" => Self::OnCtrlC(match args.word("ignore` o `exit N")? {
                "ignore" => CtrlC::Ignore,
                "exit" => CtrlC::Exit(args.exit_code()?),
                other => {
                    return Err(format!(
                        "`ctrl-c` va con `ignore` o con `exit N`, no con `{other}`"
                    ));
                }
            }),
            "child" => Self::Child {
                detached: args.has("detached")?,
            },
            "family" => Self::Family,
            "remember" => Self::Remember,
            "exit" => Self::Exit(args.exit_code()?),
            "die" => Self::Die(args.exit_code()?),
            other => {
                return Err(format!(
                    "no hay ninguna orden `{other}`: están en `fake-agent --help`"
                ));
            }
        };
        match args.rest {
            None => Ok(order),
            Some(extra) => Err(format!("a `{name}` le sobra `{extra}`")),
        }
    }
}

/// Lo que queda por leer de una línea.
struct Args<'a> {
    name: &'a str,
    rest: Option<&'a str>,
}

impl<'a> Args<'a> {
    /// Lo que va hasta el final de la línea, si hay algo.
    fn optional_bytes(&mut self) -> Result<Option<Vec<u8>>, String> {
        match self.rest.take() {
            None | Some("") => Ok(None),
            Some(text) => unescape(text).map(Some),
        }
    }

    fn bytes(&mut self, what: &str) -> Result<Vec<u8>, String> {
        self.optional_bytes()?.ok_or_else(|| self.missing(what))
    }

    /// La palabra siguiente.
    fn word(&mut self, what: &str) -> Result<&'a str, String> {
        let rest = self.rest.take().unwrap_or("");
        let (word, rest) = match rest.split_once(' ') {
            Some((word, rest)) => (word, Some(rest)),
            None => (rest, None),
        };
        self.rest = rest;
        if word.is_empty() {
            return Err(self.missing(what));
        }
        Ok(word)
    }

    /// Si lleva esa palabra detrás, que es lo único que puede llevar.
    fn has(&mut self, word: &str) -> Result<bool, String> {
        match self.rest.take() {
            None => Ok(false),
            Some(found) if found == word => Ok(true),
            Some(other) => Err(format!(
                "`{}` va solo o con `{word}`, no con `{other}`",
                self.name
            )),
        }
    }

    /// Si va con `on`, y no con `off`.
    fn is_on(&mut self) -> Result<bool, String> {
        match self.word("on` u `off")? {
            "on" => Ok(true),
            "off" => Ok(false),
            other => Err(format!("`{}` va con `on` u `off`, no `{other}`", self.name)),
        }
    }

    /// Un número en base diez, solo con cifras, dentro de `range`.
    fn number<T: Copy + TryFrom<u32> + Into<u32>>(
        &mut self,
        what: &str,
        range: RangeInclusive<T>,
    ) -> Result<T, String> {
        let word = self.word(what)?;
        let (first, last): (u32, u32) = ((*range.start()).into(), (*range.end()).into());
        word.bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| word.parse::<u32>().ok())
            .flatten()
            .filter(|number| (first..=last).contains(number))
            .and_then(|number| T::try_from(number).ok())
            .ok_or_else(|| {
                format!(
                    "{what} de `{}` es un número de {first} a {last}, no `{word}`",
                    self.name
                )
            })
    }

    fn exit_code(&mut self) -> Result<u8, String> {
        let code = self.number("N", 0..=u8::MAX)?;
        if (EXIT_EXPIRED..=EXIT_FAILED).contains(&code) {
            return Err(format!(
                "los códigos de salida {EXIT_EXPIRED} a {EXIT_FAILED} son de `fake-agent`: no puede usarse {code}"
            ));
        }
        Ok(code)
    }

    /// Dónde está un archivo de la carpeta actual o de una de dentro. Sin nada que salga de
    /// ella, y sin lo que empiece por un punto, que es también lo de git.
    fn file_name(&mut self) -> Result<String, String> {
        let name = String::from_utf8(unescape(self.word("NOMBRE")?)?);
        let is_inside = |name: &String| {
            let mut parts = name.split('/');
            !name.contains(['\\', ':'])
                && parts.all(|part| !part.is_empty() && !part.starts_with('.'))
        };
        name.ok().filter(is_inside).ok_or_else(|| {
            format!(
                "el nombre de `{}` va desde la carpeta actual y con `/`, y nada en él empieza por un punto",
                self.name
            )
        })
    }

    fn missing(&self, what: &str) -> String {
        format!("a `{}` le falta `{what}`", self.name)
    }
}

/// La línea del guion, sin el salto final.
impl fmt::Display for Order {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        /// Hasta el final de la línea: un espacio pasa tal cual salvo al
        /// principio y al final, donde no se vería.
        fn rest(bytes: &[u8]) -> String {
            let mut out = String::from(" ");
            let last = bytes.len().saturating_sub(1);
            escape(bytes, &mut out, |index, byte| {
                byte != b' ' || (index != 0 && index != last)
            });
            out
        }
        /// Una sola palabra, sin espacios.
        fn word(bytes: &[u8]) -> String {
            let mut out = String::from(" ");
            escape(bytes, &mut out, |_, byte| byte != b' ');
            out
        }

        f.write_str(self.name())?;
        match self {
            Self::Write(bytes)
            | Self::Title(bytes)
            | Self::Osc7(bytes)
            | Self::Osc133(bytes)
            | Self::Osc7501(bytes)
            | Self::Commit(bytes)
            | Self::Read(Some(bytes)) => f.write_str(&rest(bytes)),
            Self::Osc8 { url, text } => write!(f, "{}{}", word(url), rest(text)),
            Self::Query { timeout_ms, bytes } | Self::IfReply { timeout_ms, bytes } => {
                write!(f, " {timeout_ms}")?;
                if bytes.is_empty() {
                    return Ok(());
                }
                f.write_str(&rest(bytes))
            }
            Self::Win32Input(on) | Self::Paste(on) => f.write_str(if *on { " on" } else { " off" }),
            Self::Flood(number) | Self::Sleep(number) | Self::WatchSize(number) => {
                write!(f, " {number}")
            }
            Self::KittyPush(number)
            | Self::WaitPaste(number)
            | Self::Menu(number)
            | Self::Exit(number)
            | Self::Die(number) => write!(f, " {number}"),
            Self::Env(name) => write!(f, " {name}"),
            Self::DeleteFile(name) => f.write_str(&word(name.as_bytes())),
            Self::CreateFile { name, bytes } | Self::ChangeFile { name, bytes } => {
                f.write_str(&word(name.as_bytes()))?;
                if bytes.is_empty() {
                    return Ok(());
                }
                f.write_str(&rest(bytes))
            }
            Self::OnCtrlC(CtrlC::Ignore) => f.write_str(" ignore"),
            Self::OnCtrlC(CtrlC::Exit(code)) => write!(f, " exit {code}"),
            Self::Child { detached: true } => f.write_str(" detached"),
            Self::Prompt { deaf: true } => f.write_str(" deaf"),
            Self::SyncBegin
            | Self::SyncEnd
            | Self::AltEnter
            | Self::AltLeave
            | Self::KittyPop
            | Self::Hang
            | Self::Raw
            | Self::Cooked
            | Self::Read(None)
            | Self::Prompt { deaf: false }
            | Self::Keys
            | Self::Pid
            | Self::Size
            | Self::Cwd
            | Self::Args
            | Self::Family
            | Self::Remember
            | Self::Child { detached: false } => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cada orden en texto y con sus datos. Está cada variante, y cada forma
    /// de las que tienen varias.
    fn table() -> Vec<(&'static str, Order)> {
        vec![
            ("write hola", Order::Write("hola".into())),
            (
                r"write  \e[1m a  b\x20",
                Order::Write("\x20\x1b[1m a  b ".into()),
            ),
            ("write # ñ😀", Order::Write("# ñ😀".into())),
            (r"write \xff\x00", Order::Write(b"\xff\x00".into())),
            ("sync-begin", Order::SyncBegin),
            ("sync-end", Order::SyncEnd),
            ("alt-enter", Order::AltEnter),
            ("alt-leave", Order::AltLeave),
            ("win32-input on", Order::Win32Input(true)),
            ("win32-input off", Order::Win32Input(false)),
            ("kitty-push 0", Order::KittyPush(0)),
            ("kitty-push 31", Order::KittyPush(31)),
            ("kitty-pop", Order::KittyPop),
            ("title un título", Order::Title("un título".into())),
            ("osc7 file:///tmp", Order::Osc7("file:///tmp".into())),
            (
                r"osc8 https://a.example/b\x20c el enlace",
                Order::Osc8 {
                    url: "https://a.example/b c".into(),
                    text: "el enlace".into(),
                },
            ),
            ("osc133 D;1", Order::Osc133("D;1".into())),
            (
                "osc7501 state=working",
                Order::Osc7501("state=working".into()),
            ),
            ("flood 1", Order::Flood(1)),
            ("flood 1024", Order::Flood(1024)),
            ("sleep 0", Order::Sleep(0)),
            ("sleep 120000", Order::Sleep(LIFETIME_MS)),
            ("hang", Order::Hang),
            ("raw", Order::Raw),
            ("cooked", Order::Cooked),
            (
                r"query 500 \e[6n",
                Order::Query {
                    timeout_ms: 500,
                    bytes: "\x1b[6n".into(),
                },
            ),
            (
                "query 0",
                Order::Query {
                    timeout_ms: 0,
                    bytes: Vec::new(),
                },
            ),
            (
                r"if-reply 500 \e[16t",
                Order::IfReply {
                    timeout_ms: 500,
                    bytes: "\x1b[16t".into(),
                },
            ),
            (r"read \x04", Order::Read(Some(b"\x04".into()))),
            ("read", Order::Read(None)),
            ("prompt", Order::Prompt { deaf: false }),
            ("prompt deaf", Order::Prompt { deaf: true }),
            ("paste on", Order::Paste(true)),
            ("paste off", Order::Paste(false)),
            ("wait-paste 1", Order::WaitPaste(1)),
            ("wait-paste 9", Order::WaitPaste(9)),
            ("menu 3", Order::Menu(3)),
            ("keys", Order::Keys),
            ("pid", Order::Pid),
            ("size", Order::Size),
            ("watch-size 5000", Order::WatchSize(5000)),
            ("env TG_X", Order::Env("TG_X".to_owned())),
            ("cwd", Order::Cwd),
            ("args", Order::Args),
            (
                "create-file vacio.txt",
                Order::CreateFile {
                    name: "vacio.txt".to_owned(),
                    bytes: Vec::new(),
                },
            ),
            (
                r"create-file con\x20espacio a b",
                Order::CreateFile {
                    name: "con espacio".to_owned(),
                    bytes: "a b".into(),
                },
            ),
            (
                "create-file src/a.rs x",
                Order::CreateFile {
                    name: "src/a.rs".to_owned(),
                    bytes: "x".into(),
                },
            ),
            (
                r"change-file src/con\x20espacio/a.rs uno\ndos\n",
                Order::ChangeFile {
                    name: "src/con espacio/a.rs".to_owned(),
                    bytes: "uno\ndos\n".into(),
                },
            ),
            (
                "change-file a.txt",
                Order::ChangeFile {
                    name: "a.txt".to_owned(),
                    bytes: Vec::new(),
                },
            ),
            (
                r"delete-file a\x20b/ñ.txt",
                Order::DeleteFile("a b/ñ.txt".to_owned()),
            ),
            ("commit Un mensaje", Order::Commit("Un mensaje".into())),
            ("ctrl-c ignore", Order::OnCtrlC(CtrlC::Ignore)),
            ("ctrl-c exit 7", Order::OnCtrlC(CtrlC::Exit(7))),
            ("child", Order::Child { detached: false }),
            ("child detached", Order::Child { detached: true }),
            ("family", Order::Family),
            ("remember", Order::Remember),
            ("exit 0", Order::Exit(0)),
            ("exit 255", Order::Exit(255)),
            ("die 119", Order::Die(119)),
        ]
    }

    #[test]
    fn cada_orden_se_lee_y_se_escribe() {
        for (text, order) in table() {
            assert_eq!(Order::parse(text).as_ref(), Ok(&order), "{text}");
            let written = order.to_string();
            assert!(written.is_ascii() && !written.ends_with(' '), "{written}");
            assert_eq!(Order::parse(&written), Ok(order), "{written}");
        }
    }

    #[test]
    fn la_ayuda_nombra_cada_orden() {
        for (_, order) in table() {
            let name = order.name();
            assert!(
                super::super::HELP.contains(&format!("`{name}`"))
                    || super::super::HELP.contains(&format!("`{name} ")),
                "`{name}` no está en guion.md"
            );
        }
    }

    #[test]
    fn cada_secuencia_es_la_de_su_protocolo() {
        for (order, bytes) in [
            (Order::Write("a\r\n".into()), "a\r\n"),
            (Order::SyncBegin, "\x1b[?2026h"),
            (Order::SyncEnd, "\x1b[?2026l"),
            (Order::AltEnter, "\x1b[?1049h"),
            (Order::AltLeave, "\x1b[?1049l"),
            (Order::Win32Input(true), "\x1b[?9001h"),
            (Order::Win32Input(false), "\x1b[?9001l"),
            (Order::Paste(true), "\x1b[?2004h"),
            (Order::Paste(false), "\x1b[?2004l"),
            (Order::KittyPush(5), "\x1b[>5u"),
            (Order::KittyPop, "\x1b[<u"),
            (Order::Title("a".into()), "\x1b]2;a\x1b\\"),
            (Order::Osc7("file:///a".into()), "\x1b]7;file:///a\x1b\\"),
            (
                Order::Osc8 {
                    url: "https://a.example".into(),
                    text: "ver".into(),
                },
                "\x1b]8;;https://a.example\x1b\\ver\x1b]8;;\x1b\\",
            ),
            (Order::Osc133("A".into()), "\x1b]133;A\x1b\\"),
            (Order::Osc7501("?".into()), "\x1b]7501;?\x1b\\"),
        ] {
            assert_eq!(
                order.sequence().as_deref(),
                Some(bytes.as_bytes()),
                "{order}"
            );
        }
        assert_eq!(Order::Cwd.sequence(), None);
    }

    #[test]
    fn cada_error_dice_que_pasa() {
        for (text, reason) in [
            ("escribe hola", "no hay ninguna orden `escribe`"),
            ("WRITE hola", "no hay ninguna orden `WRITE`"),
            ("create-file", "le falta `NOMBRE`"),
            ("create-file ../a", "desde la carpeta actual"),
            (r"create-file a\\b", "desde la carpeta actual"),
            ("create-file C:a", "desde la carpeta actual"),
            ("change-file", "le falta `NOMBRE`"),
            ("change-file /a x", "desde la carpeta actual"),
            ("change-file a/../../b x", "desde la carpeta actual"),
            (r"change-file a/\x2e\x2e/b x", "desde la carpeta actual"),
            (r"change-file \\\\server\\a x", "desde la carpeta actual"),
            ("change-file C:/a x", "desde la carpeta actual"),
            ("change-file a//b x", "desde la carpeta actual"),
            ("change-file a/ x", "desde la carpeta actual"),
            ("change-file ./a x", "desde la carpeta actual"),
            ("change-file .git/config x", "desde la carpeta actual"),
            (r"change-file \xff x", "desde la carpeta actual"),
            ("delete-file", "le falta `NOMBRE`"),
            ("delete-file ..", "desde la carpeta actual"),
            ("delete-file a b", "a `delete-file` le sobra `b`"),
            ("commit", "le falta `MENSAJE`"),
            ("write", "le falta `BYTES`"),
            ("write ", "le falta `BYTES`"),
            (r"write \q", r"`\q`"),
            ("win32-input", "le falta `on` u `off`"),
            ("win32-input si", "no `si`"),
            ("kitty-push", "le falta `N`"),
            ("kitty-push 32", "de 0 a 31, no `32`"),
            ("kitty-push -1", "no `-1`"),
            ("kitty-push +1", "no `+1`"),
            ("title", "le falta `TEXTO`"),
            ("osc7", "le falta `URL`"),
            ("osc8", "le falta `URL`"),
            ("osc8 https://a.example", "le falta `TEXTO`"),
            (r"osc8 \z a", r"`\z`"),
            ("osc133", "le falta `CUERPO`"),
            ("osc7501", "le falta `CUERPO`"),
            ("flood 0", "de 1 a 1024"),
            ("flood 1025", "de 1 a 1024"),
            ("flood 99999999999", "de 1 a 1024"),
            ("sleep", "le falta `MS`"),
            ("sleep 120001", "de 0 a 120000"),
            ("sleep 1.5", "no `1.5`"),
            ("sleep 1 2", "le sobra `2`"),
            ("sleep  1", "le falta `MS`"),
            (r"query \e[6n", "MS de `query`"),
            ("if-reply", "le falta `MS`"),
            ("if-reply 5", "le falta `BYTES`"),
            ("args 3", "a `args` le sobra `3`"),
            ("env", "le falta `NOMBRE`"),
            ("env A B", "le sobra `B`"),
            ("ctrl-c", "le falta `ignore` o `exit N`"),
            ("ctrl-c exit", "le falta `N`"),
            ("ctrl-c exit 121", "son de `fake-agent`"),
            ("ctrl-c para", "no con `para`"),
            ("child suelto", "va solo o con `detached`, no con `suelto`"),
            ("child ", "no con ``"),
            ("prompt sordo", "va solo o con `deaf`, no con `sordo`"),
            ("paste", "le falta `on` u `off`"),
            ("paste si", "`paste` va con `on` u `off`, no `si`"),
            ("wait-paste", "le falta `N`"),
            ("wait-paste 0", "de 1 a 9"),
            ("menu 10", "de 1 a 9"),
            ("family 2", "a `family` le sobra `2`"),
            ("remember x", "a `remember` le sobra `x`"),
            ("exit", "le falta `N`"),
            ("exit 256", "de 0 a 255"),
            ("exit 120", "son de `fake-agent`"),
            ("die 122", "son de `fake-agent`"),
            ("pid 3", "a `pid` le sobra `3`"),
            ("hang 3", "a `hang` le sobra `3`"),
        ] {
            let error = Order::parse(text).unwrap_err();
            assert!(error.contains(reason), "{text}: {error}");
        }
    }
}
