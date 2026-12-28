//! Los avisos: lo que `fake-agent` dice por la salida.

use std::collections::HashSet;
use std::fmt;

use super::escape::{escape, unescape};
use super::scan::{Piece, Scanner};

/// Qué conversación abre al arrancar un `fake-agent` que hace de un agente.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opened {
    /// Una nueva, que es lo que se le pide.
    New,
    /// Sigue la que se le pide.
    Resumed,
    /// Se le pide seguir una, no hay ninguna, y empieza otra.
    Another,
    /// Se le pide seguir una, no hay ninguna, y acaba.
    Missing,
}

impl Opened {
    const ALL: [Self; 4] = [Self::New, Self::Resumed, Self::Another, Self::Missing];

    fn name(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Resumed => "resumed",
            Self::Another => "another",
            Self::Missing => "missing",
        }
    }
}

/// Un aviso de `fake-agent`. La forma de cada uno está en la tabla del
/// [módulo](super).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Report {
    /// `rx`: bytes recibidos por la entrada.
    Received(Vec<u8>),
    /// `rx-end:marker`: `read` vio su marca.
    MarkerSeen,
    /// `rx-end:eof`: `read` llegó al fin de la entrada.
    InputEnded,
    /// `reply`: llegó una secuencia de escape completa.
    Reply {
        /// Milisegundos desde que se escribió la consulta.
        elapsed_ms: u32,
        /// Lo que llegó, hasta el final de la secuencia.
        bytes: Vec<u8>,
    },
    /// `no-reply`: venció el plazo, o se acabó la entrada.
    NoReply {
        /// Milisegundos desde que se escribió la consulta.
        elapsed_ms: u32,
        /// Lo que llegó, si llegó algo.
        bytes: Vec<u8>,
    },
    /// `key`: una tecla de la consola de Windows.
    Key {
        /// El código virtual de la tecla.
        virtual_key: u16,
        /// La unidad UTF-16 que escribe, o 0.
        unit: u16,
        /// Los bits de `dwControlKeyState`.
        modifiers: u32,
        /// `true` al pulsar y `false` al soltar.
        down: bool,
    },
    /// `size`: columnas y filas, o `None` si la salida no es un terminal.
    Size(Option<(u16, u16)>),
    /// `ctrl-c`: llegó Ctrl+C, con cuántas van.
    CtrlC(u32),
    /// `pid`: su identificador de proceso.
    Pid(u32),
    /// `child`: el identificador del hijo que lanzó.
    Child(u32),
    /// `child-failed`: el hijo no arrancó. Lleva el error del sistema, o 0 si
    /// no lo hay.
    ChildFailed(i32),
    /// `env`: una variable de entorno, con `None` si no existe. En Windows el
    /// valor va en la codificación de `OsStr::as_encoded_bytes`.
    Env {
        /// Su nombre.
        name: String,
        /// Su valor.
        value: Option<Vec<u8>>,
    },
    /// `cwd`: la carpeta actual, con la misma codificación.
    Cwd(Vec<u8>),
    /// `args`: sus argumentos, con un espacio entre uno y otro y la misma
    /// codificación.
    Args(Vec<u8>),
    /// `opened`: qué conversación ha abierto al arrancar. Solo si hace de un agente.
    Opened {
        /// Si es nueva o sigue una.
        how: Opened,
        /// Su identificador, si lo eligió quien la empezó.
        id: Option<String>,
    },
    /// `refused`: no entiende sus argumentos, y por qué. Solo si hace de un agente.
    Refused(String),
    /// `typed`: le han tecleado eso, con el pegado entre corchetes pedido. El Intro que manda o
    /// que elige no va aquí.
    Typed(Vec<u8>),
    /// `pasted`: le han pegado eso de una vez, y aquí va entero, sin los corchetes.
    Pasted(Vec<u8>),
    /// `sent`: han pulsado Intro, y se manda lo que hubiera en el cuadro.
    Sent,
    /// `chosen`: la opción que han elegido en un menú, contando desde 1.
    Chosen(u8),
    /// `commit`: el identificador del commit que ha hecho.
    Committed(String),
}

impl Report {
    /// Lo lee de lo que va entre el número y `>>`. `None` si no es un aviso.
    fn parse(text: &str) -> Option<Self> {
        let (kind, value) = text.split_once(':')?;
        let number = |text: &str| text.parse::<u32>().ok();
        let timed = || {
            let (elapsed, bytes) = value.split_once(':')?;
            Some((number(elapsed)?, unescape(bytes).ok()?))
        };
        Some(match kind {
            "rx" => Self::Received(unescape(value).ok()?),
            "rx-end" if value == "marker" => Self::MarkerSeen,
            "rx-end" if value == "eof" => Self::InputEnded,
            "reply" => {
                let (elapsed_ms, bytes) = timed()?;
                Self::Reply { elapsed_ms, bytes }
            }
            "no-reply" => {
                let (elapsed_ms, bytes) = timed()?;
                Self::NoReply { elapsed_ms, bytes }
            }
            "key" => {
                let mut fields = value.split(':');
                let mut hex = || u32::from_str_radix(fields.next()?, 16).ok();
                Self::Key {
                    virtual_key: hex()?.try_into().ok()?,
                    unit: hex()?.try_into().ok()?,
                    modifiers: hex()?,
                    down: hex()? == 1,
                }
            }
            "size" if value == "none" => Self::Size(None),
            "size" => {
                let (cols, rows) = value.split_once('x')?;
                Self::Size(Some((cols.parse().ok()?, rows.parse().ok()?)))
            }
            "ctrl-c" => Self::CtrlC(number(value)?),
            "pid" => Self::Pid(number(value)?),
            "child" => Self::Child(number(value)?),
            "child-failed" => Self::ChildFailed(value.parse().ok()?),
            "env" => {
                let (name, value) = match value.split_once('=') {
                    Some((name, value)) => (name, Some(unescape(value).ok()?)),
                    None => (value, None),
                };
                Self::Env {
                    name: String::from_utf8(unescape(name).ok()?).ok()?,
                    value,
                }
            }
            "cwd" => Self::Cwd(unescape(value).ok()?),
            "args" => Self::Args(unescape(value).ok()?),
            "opened" => {
                let (name, id) = value.split_once(':')?;
                let how = Opened::ALL.into_iter().find(|how| how.name() == name)?;
                let id = String::from_utf8(unescape(id).ok()?).ok()?;
                Self::Opened {
                    how,
                    id: Some(id).filter(|id| !id.is_empty()),
                }
            }
            "refused" => Self::Refused(String::from_utf8(unescape(value).ok()?).ok()?),
            "typed" => Self::Typed(unescape(value).ok()?),
            "pasted" => Self::Pasted(unescape(value).ok()?),
            "sent" if value == "enter" => Self::Sent,
            "chosen" => Self::Chosen(value.parse().ok()?),
            "commit" => Self::Committed(value.to_owned()),
            _ => return None,
        })
    }
}

/// La clase y el valor, como van en el aviso detrás de su número.
impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        /// Sin espacios, para que un terminal que parta la línea no se coma
        /// ninguno, y sin los signos que cierran el aviso.
        fn value(bytes: &[u8]) -> String {
            let mut out = String::new();
            escape(bytes, &mut out, |_, byte| !b" <>".contains(&byte));
            out
        }

        match self {
            Self::Received(bytes) => write!(f, "rx:{}", value(bytes)),
            Self::MarkerSeen => f.write_str("rx-end:marker"),
            Self::InputEnded => f.write_str("rx-end:eof"),
            Self::Reply { elapsed_ms, bytes } => write!(f, "reply:{elapsed_ms}:{}", value(bytes)),
            Self::NoReply { elapsed_ms, bytes } => {
                write!(f, "no-reply:{elapsed_ms}:{}", value(bytes))
            }
            Self::Key {
                virtual_key,
                unit,
                modifiers,
                down,
            } => write!(
                f,
                "key:{virtual_key:02x}:{unit:04x}:{modifiers:04x}:{}",
                u8::from(*down)
            ),
            Self::Size(Some((cols, rows))) => write!(f, "size:{cols}x{rows}"),
            Self::Size(None) => f.write_str("size:none"),
            Self::CtrlC(count) => write!(f, "ctrl-c:{count}"),
            Self::Pid(pid) => write!(f, "pid:{pid}"),
            Self::Child(pid) => write!(f, "child:{pid}"),
            Self::ChildFailed(code) => write!(f, "child-failed:{code}"),
            Self::Env { name, value: None } => write!(f, "env:{}", value(name.as_bytes())),
            Self::Env {
                name,
                value: Some(bytes),
            } => write!(f, "env:{}={}", value(name.as_bytes()), value(bytes)),
            Self::Cwd(bytes) => write!(f, "cwd:{}", value(bytes)),
            Self::Args(bytes) => write!(f, "args:{}", value(bytes)),
            Self::Opened { how, id } => {
                let id = id.as_deref().unwrap_or_default();
                write!(f, "opened:{}:{}", how.name(), value(id.as_bytes()))
            }
            Self::Refused(reason) => write!(f, "refused:{}", value(reason.as_bytes())),
            Self::Typed(bytes) => write!(f, "typed:{}", value(bytes)),
            Self::Pasted(bytes) => write!(f, "pasted:{}", value(bytes)),
            Self::Sent => f.write_str("sent:enter"),
            Self::Chosen(option) => write!(f, "chosen:{option}"),
            Self::Committed(id) => write!(f, "commit:{id}"),
        }
    }
}

/// Los avisos que hay en la salida de un terminal, en el orden en que
/// llegaron.
///
/// Vale lo que sale de un pseudoterminal: dentro de un aviso se saltan las
/// secuencias de escape y los saltos de línea, que solo los puede haber
/// puesto el terminal al partirlo, y un aviso repetido con su mismo número,
/// de un terminal que repinta, cuenta una vez. Uno a medias, como el último
/// de una salida que sigue llegando, no se da todavía.
///
/// Si en la misma salida hay más de un `fake-agent`, los avisos iguales de los
/// dos cuentan una vez: hay que darle la de cada uno por separado.
pub fn reports(output: &[u8]) -> Vec<Report> {
    let mut scanner = Scanner::default();
    let text: String = output
        .iter()
        .filter_map(|&byte| match scanner.feed(byte)? {
            Piece::Text(byte) if byte.is_ascii_graphic() => Some(char::from(byte)),
            // No puede formar parte de un aviso, pero tiene que cortarlo.
            Piece::Text(_) => Some(' '),
            Piece::Break | Piece::Sequence { .. } => None,
        })
        .collect();

    let mut seen = HashSet::new();
    text.split(">>")
        // Lo que queda detrás del último `>>` no está cerrado.
        .take(text.matches(">>").count())
        .filter_map(|before| before.rsplit_once("<<"))
        .filter(|(_, frame)| seen.insert(*frame))
        .filter_map(|(_, frame)| {
            let (number, report) = frame.split_once(':')?;
            number.parse::<u64>().ok()?;
            Report::parse(report)
        })
        .collect()
}

/// Lo que le ha llegado a un `fake-agent` que tiene pedido el pegado entre corchetes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Arrival {
    /// Lo han tecleado, todo seguido.
    Typed(Vec<u8>),
    /// Lo han pegado, de una vez.
    Pasted(Vec<u8>),
    /// Han pulsado Intro, y ha mandado lo que tuviera en el cuadro.
    Sent,
    /// Han elegido esa opción del menú que tenía delante, contando desde 1.
    Chosen(u8),
}

/// Lo que cuentan esos avisos que le ha llegado, en su orden. Lo tecleado llega en los trozos en
/// los que se lee, y aquí sale junto; un pegado está entero o no está.
///
/// ```
/// use tg_testkit::fake_agent::{Arrival, Report, arrivals};
///
/// let typed = |text: &str| Report::Typed(text.into());
/// let said = [typed("ho"), typed("la"), Report::Pasted("uno\ndos".into()), Report::Sent];
/// let arrived = [
///     Arrival::Typed("hola".into()),
///     Arrival::Pasted("uno\ndos".into()),
///     Arrival::Sent,
/// ];
/// assert_eq!(arrivals(&said), arrived);
/// ```
pub fn arrivals(reports: &[Report]) -> Vec<Arrival> {
    let mut all = Vec::new();
    for report in reports {
        match (report, all.last_mut()) {
            (Report::Typed(more), Some(Arrival::Typed(bytes))) => bytes.extend(more),
            (Report::Typed(bytes), _) => all.push(Arrival::Typed(bytes.clone())),
            (Report::Pasted(bytes), _) => all.push(Arrival::Pasted(bytes.clone())),
            (Report::Sent, _) => all.push(Arrival::Sent),
            (Report::Chosen(option), _) => all.push(Arrival::Chosen(*option)),
            _ => {}
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn without_id(how: Opened) -> Report {
        Report::Opened { how, id: None }
    }

    fn table() -> Vec<(&'static str, Report)> {
        vec![
            (r"rx:a\x1b[A", Report::Received(b"a\x1b[A".into())),
            (
                r"rx:\x20\x3c\x3e\x5c\xc3\xb1:",
                Report::Received(" <>\\ñ:".into()),
            ),
            ("rx-end:marker", Report::MarkerSeen),
            ("rx-end:eof", Report::InputEnded),
            (
                r"reply:12:\x1b[1;1R",
                Report::Reply {
                    elapsed_ms: 12,
                    bytes: b"\x1b[1;1R".into(),
                },
            ),
            (
                "no-reply:500:",
                Report::NoReply {
                    elapsed_ms: 500,
                    bytes: Vec::new(),
                },
            ),
            (
                "key:0d:000d:0010:1",
                Report::Key {
                    virtual_key: 0x0d,
                    unit: 0x0d,
                    modifiers: 0x10,
                    down: true,
                },
            ),
            (
                "key:41:00f1:0000:0",
                Report::Key {
                    virtual_key: 0x41,
                    unit: 0xf1,
                    modifiers: 0,
                    down: false,
                },
            ),
            ("size:80x24", Report::Size(Some((80, 24)))),
            ("size:none", Report::Size(None)),
            ("ctrl-c:2", Report::CtrlC(2)),
            ("pid:1234", Report::Pid(1234)),
            ("child:1235", Report::Child(1235)),
            ("child-failed:5", Report::ChildFailed(5)),
            (
                r"env:TG_X=a=b\x20c",
                Report::Env {
                    name: "TG_X".to_owned(),
                    value: Some("a=b c".into()),
                },
            ),
            (
                "env:TG_X=",
                Report::Env {
                    name: "TG_X".to_owned(),
                    value: Some(Vec::new()),
                },
            ),
            (
                "env:TG_X",
                Report::Env {
                    name: "TG_X".to_owned(),
                    value: None,
                },
            ),
            (r"cwd:C:\x5cruta", Report::Cwd(r"C:\ruta".into())),
            ("args:", Report::Args(Vec::new())),
            (r"args:--a\x20b", Report::Args("--a b".into())),
            (
                "opened:new:7c9e6679-7425",
                Report::Opened {
                    how: Opened::New,
                    id: Some("7c9e6679-7425".to_owned()),
                },
            ),
            ("opened:resumed:", without_id(Opened::Resumed)),
            ("opened:another:", without_id(Opened::Another)),
            ("opened:missing:", without_id(Opened::Missing)),
            (
                r"refused:\xc2\xabx\xc2\xbb\x20no",
                Report::Refused("«x» no".to_owned()),
            ),
            (r"typed:a\x1b[A", Report::Typed(b"a\x1b[A".into())),
            (r"pasted:a:\x0a", Report::Pasted("a:\n".into())),
            ("pasted:", Report::Pasted(Vec::new())),
            ("sent:enter", Report::Sent),
            ("chosen:2", Report::Chosen(2)),
            ("commit:1f3a", Report::Committed("1f3a".to_owned())),
        ]
    }

    #[test]
    fn cada_aviso_se_escribe_y_se_lee() {
        for (text, report) in table() {
            assert_eq!(report.to_string(), text);
            assert_eq!(Report::parse(text).as_ref(), Some(&report), "{text}");
        }
    }

    #[test]
    fn la_ayuda_nombra_cada_clase_de_aviso() {
        for (text, _) in table() {
            let kind = text.split(':').next().unwrap();
            assert!(
                super::super::HELP.contains(&format!(":{kind}:")),
                "`{kind}` no está en guion.md"
            );
        }
    }

    #[test]
    fn los_avisos_se_encuentran_entre_otra_salida() {
        let output = "PS C:\\> fake-agent x << 1\r\n<<0:pid:7>>\r\nhola\x1b[?2026h<<1:rx:a>>\r\n\x1b[?2026l1 >> 2 <<2:size:80x24>>";
        assert_eq!(
            reports(output.as_bytes()),
            [
                Report::Pid(7),
                Report::Received(b"a".into()),
                Report::Size(Some((80, 24)))
            ]
        );
        assert_eq!(reports(b""), []);
        assert_eq!(reports(b">>"), []);
    }

    /// Dos pegados seguidos son dos, aunque digan lo mismo, y uno vacío también es un pegado.
    #[test]
    fn lo_que_llega_sale_junto_y_en_su_sitio() {
        let typed = |text: &str| Report::Typed(text.into());
        let pasted = |text: &str| Report::Pasted(text.into());
        let said = [
            Report::Pid(1),
            typed("a"),
            typed("b"),
            pasted("uno"),
            pasted("uno"),
            pasted(""),
            typed("c"),
            Report::Sent,
            Report::Sent,
            typed("d"),
            Report::Chosen(2),
        ];
        let typed = |text: &str| Arrival::Typed(text.into());
        let pasted = |text: &str| Arrival::Pasted(text.into());
        let expected = [
            typed("ab"),
            pasted("uno"),
            pasted("uno"),
            pasted(""),
            typed("c"),
            Arrival::Sent,
            Arrival::Sent,
            typed("d"),
            Arrival::Chosen(2),
        ];
        assert_eq!(arrivals(&said), expected);
    }

    #[test]
    fn un_aviso_partido_por_el_terminal_se_junta() {
        assert_eq!(
            reports(b"<<0:rx:abc\r\n\x1b[23;80Hdef\x1b]2;>>\x07>\x1b[K>"),
            [Report::Received(b"abcdef".into())]
        );
    }

    #[test]
    fn uno_a_medias_no_se_da_todavia() {
        let whole = b"<<0:pid:7>><<1:pid:8>>";
        for cut in 0..whole.len() {
            let expected = usize::from(cut >= 11);
            assert_eq!(reports(&whole[..cut]).len(), expected, "{cut}");
        }
        assert_eq!(reports(whole).len(), 2);
    }

    #[test]
    fn repetido_con_su_numero_cuenta_una_vez() {
        assert_eq!(
            reports(b"<<0:ctrl-c:1>><<0:ctrl-c:1>><<1:rx:a>><<2:rx:a>>"),
            [
                Report::CtrlC(1),
                Report::Received(b"a".into()),
                Report::Received(b"a".into())
            ]
        );
    }

    #[test]
    fn lo_que_no_es_un_aviso_se_salta() {
        for text in [
            "<<pid:7>>",
            "<<x:pid:7>>",
            "<<0:pid>>",
            "<<0:pid:x>>",
            "<<0:pid: 7>>",
            "<<0:otro:7>>",
            "<<0:size:80>>",
            "<<0:key:0d:000d:1>>",
            "<<0:rx-end:x>>",
            "<<0:opened:new>>",
            "<<0:opened:otra:>>",
            r"<<0:rx:\q>>",
            "<<0:sent:>>",
            "<<0:chosen:x>>",
        ] {
            assert_eq!(reports(text.as_bytes()), [], "{text}");
        }
    }
}
