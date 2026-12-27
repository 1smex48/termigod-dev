//! Lo que hay que contar de una sesión recién creada: los avisos de su carpeta, cómo fue la orden
//! de preparación y si su agente no ha arrancado.

use std::collections::HashSet;
use std::path::PathBuf;

use tg_core::session::{Created, Phase, PrepareEnd, Sessions, Stopped};
use tg_types::SessionId;
use tg_ui::names::{name, one_line};

use crate::pieces::told as told_by_core;

/// Las líneas que se enseñan de lo que ha escrito la orden de preparación.
const LINES: usize = 12;

/// Lo que hay que contar de una.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct News {
    pub(crate) session: SessionId,
    pub(crate) name: String,
    /// Por qué no ha arrancado su agente, si no ha arrancado: la sesión está, porque en su carpeta
    /// ya había algo que perder.
    pub(crate) failure: Option<String>,
    /// Cada aviso, una frase.
    pub(crate) warnings: Vec<String>,
    /// Lo último que escribió la orden de preparación, si no acabó bien.
    pub(crate) output: Vec<String>,
}

impl News {
    /// `None` si no hay nada que contar. `told` son los avisos que ya se han contado de cada
    /// proyecto, y se apuntan los nuevos: el mismo cada vez que se crea una sería un botón más
    /// que pulsar sin leerlo. Que no arranque el agente o que falle la orden se cuenta siempre.
    pub(crate) fn of(
        session: SessionId,
        created: &Created,
        photo: &Sessions,
        told: &mut HashSet<(PathBuf, String)>,
    ) -> Option<Self> {
        let info = photo.get(session);
        let phase = info.map(|info| &info.phase);
        let failure = match phase {
            Some(Phase::Stopped(Stopped::Failed(why))) => Some(told_by_core(&why.to_string())),
            _ => None,
        };
        let project = info.map(|info| info.project.clone()).unwrap_or_default();
        let warnings = created
            .warnings
            .iter()
            .map(|one| told_by_core(&one.to_string()));
        let mut warnings: Vec<_> = warnings.collect();
        let mut is_new = failure.is_some();
        for warning in &warnings {
            is_new |= told.insert((project.clone(), warning.clone()));
        }
        let mut output = Vec::new();
        if let Some(prepared) = &created.prepared
            && prepared.end != PrepareEnd::Done
        {
            is_new = true;
            warnings.push(told_by_core(&prepared.end.to_string()));
            output = last_lines(&prepared.output);
        }
        is_new.then(|| Self {
            session,
            name: info.map_or_else(String::new, |info| info.name.clone()),
            failure,
            warnings,
            output,
        })
    }

    /// Cómo ha ido, en pocas palabras.
    pub(crate) fn summary(&self) -> String {
        match (&self.failure, self.warnings.len()) {
            (Some(_), _) => "está creada, pero su agente no ha arrancado".to_owned(),
            (None, 1) => "está creada, con un aviso".to_owned(),
            (None, count) => format!("está creada, con {count} avisos"),
        }
    }
}

/// Las últimas líneas con algo de lo que ha escrito un programa, como se verían en un terminal que
/// no entendiera de colores ni de mover el cursor.
///
/// Lo ha escrito cualquiera, y aquí no se interpreta: se quita.
fn last_lines(output: &str) -> Vec<String> {
    let text = without_escapes(output);
    let lines = text.lines().rev().filter_map(|line| {
        // Una barra de progreso se reescribe volviendo al principio: vale lo último.
        let mut parts = line.rsplit('\r').map(one_line);
        let last = parts.find(|part| !part.is_empty())?;
        Some(name(&last))
    });
    let mut lines: Vec<_> = lines.take(LINES).collect();
    lines.reverse();
    lines
}

/// Sin las secuencias de escape: ni las de colores, ni las que llevan un texto dentro, como la que
/// pone el título. Una sin acabar, porque se cortó ahí, se quita hasta el final.
fn without_escapes(text: &str) -> String {
    let mut clean = String::with_capacity(text.len());
    let mut letters = text.chars();
    while let Some(letter) = letters.next() {
        let kind = match letter {
            '\u{1b}' => letters.next(),
            '\u{9b}' => Some('['),
            '\u{9d}' => Some(']'),
            _ => {
                clean.push(letter);
                continue;
            }
        };
        match kind {
            // CSI: hasta la letra que dice qué es.
            Some('[') => _ = letters.find(|letter| matches!(letter, '\u{40}'..='\u{7e}')),
            // OSC, DCS, SOS, PM y APC: hasta que se cierran.
            Some(']' | 'P' | 'X' | '^' | '_') => {
                let mut before = ' ';
                _ = letters.find(|&letter| {
                    let is_end = matches!(letter, '\u{7}' | '\u{9c}');
                    let is_closed = is_end || before == '\u{1b}' && letter == '\\';
                    before = letter;
                    is_closed
                });
            }
            // Las que llevan algo en medio, como la que elige un juego de letras.
            Some('\u{20}'..='\u{2f}') => {
                _ = letters.find(|letter| !matches!(letter, '\u{20}'..='\u{2f}'));
            }
            // Las de una letra ya están enteras.
            _ => {}
        }
    }
    clean
}

#[cfg(test)]
mod tests {
    use tg_core::session::{Prepared, SessionError, Warning};

    use super::*;
    use crate::testing::{IDLE, id, photo, session};

    fn created(warnings: &[Warning], prepared: Option<(PrepareEnd, &str)>) -> Created {
        Created {
            warnings: warnings.to_vec(),
            prepared: prepared.map(|(end, output)| Prepared {
                end,
                output: output.to_owned(),
            }),
        }
    }

    fn news(created: &Created, told: &mut HashSet<(PathBuf, String)>) -> Option<News> {
        let photo = photo([session(1, "/a", IDLE), session(2, "/b", IDLE)]);
        News::of(id(1), created, &photo, told)
    }

    #[test]
    fn sin_avisos_no_hay_nada_que_contar() {
        let told = &mut HashSet::new();
        assert_eq!(news(&created(&[], None), told), None);
        let done = created(&[], Some((PrepareEnd::Done, "added 12 packages")));
        assert_eq!(news(&done, told), None);
    }

    #[test]
    fn cada_aviso_es_una_frase() {
        let warnings = [
            Warning::LongFiles {
                count: 2,
                longest: "a/b.txt".into(),
            },
            Warning::NotMeasured("acceso denegado".to_owned()),
            Warning::SkippedHook,
            Warning::SkippedFilters(vec!["crlf".to_owned()]),
            Warning::LfsPointers,
            Warning::Submodules,
            Warning::NotCopied(vec![(".env".into(), "no\nestá".to_owned())]),
        ];
        let told = news(&created(&warnings, None), &mut HashSet::new()).unwrap();
        assert_eq!(told.warnings.len(), warnings.len());
        for (said, warning) in told.warnings.iter().zip(&warnings) {
            assert!(!said.starts_with(char::is_lowercase), "{said}");
            assert!(said.ends_with('.') && !said.contains('\n'), "{said}");
            // Con las palabras del núcleo, menos las comillas.
            let letters = |text: &str| -> String {
                let letters = text.chars().filter(|letter| letter.is_alphanumeric());
                letters.collect::<String>().to_lowercase()
            };
            assert_eq!(letters(said), letters(&warning.to_string()));
            assert!(!said.contains('`'), "{said}");
        }
        assert_eq!(told.summary(), "está creada, con 7 avisos");
        assert_eq!((told.name.as_str(), told.failure), ("sesión 1", None));
    }

    #[test]
    fn la_orden_que_no_acaba_bien_se_cuenta_con_lo_ultimo_que_dijo() {
        for (end, said) in [
            (
                PrepareEnd::Failed(Some(1)),
                "La orden de preparación ha acabado con el código 1.",
            ),
            (
                PrepareEnd::Failed(None),
                "Algo ha matado a la orden de preparación.",
            ),
            (
                PrepareEnd::TimedOut(std::time::Duration::from_secs(1800)),
                "La orden de preparación no ha acabado en 1800 s.",
            ),
            (
                PrepareEnd::TooMuchOutput(9),
                "La orden de preparación ha escrito más de 9 bytes.",
            ),
            (PrepareEnd::Stopped, "Se ha parado la orden de preparación."),
            (
                PrepareEnd::Broken("no está".to_owned()),
                "No se pudo ejecutar la orden de preparación: no está.",
            ),
        ] {
            let created = created(&[], Some((end, "npm ERR! uno\r\n")));
            let told = &mut HashSet::new();
            // Cada vez, aunque diga lo mismo.
            for _ in 0..2 {
                let news = news(&created, told).unwrap();
                assert_eq!(news.warnings, [said]);
                assert_eq!(news.output, ["npm ERR! uno"]);
                assert_eq!(news.summary(), "está creada, con un aviso");
            }
        }
    }

    /// El mismo aviso del mismo proyecto no vuelve a parar; con uno nuevo salen todos.
    #[test]
    fn un_aviso_ya_contado_no_se_repite() {
        let told = &mut HashSet::new();
        let one = created(&[Warning::SkippedHook], None);
        assert!(news(&one, told).is_some());
        assert_eq!(news(&one, told), None);
        let both = created(&[Warning::SkippedHook, Warning::Submodules], None);
        assert_eq!(news(&both, told).unwrap().warnings.len(), 2);
        // De otro proyecto, sí.
        let photo = photo([session(1, "/a", IDLE), session(2, "/b", IDLE)]);
        assert!(News::of(id(2), &one, &photo, told).is_some());
    }

    /// Está creada porque en su carpeta ya había algo, pero el agente no ha arrancado.
    #[test]
    fn que_no_arranque_su_agente_es_lo_primero() {
        let why = SessionError::Terminal("no hay\nmemoria".to_owned());
        let failed = session(1, "/a", Phase::Stopped(Stopped::Failed(why)));
        let told = &mut HashSet::new();
        for _ in 0..2 {
            let news = News::of(id(1), &Created::default(), &photo([failed.clone()]), told);
            let news = news.unwrap();
            let failure = "Ha fallado el terminal: no hay memoria.";
            assert_eq!(news.failure.as_deref(), Some(failure));
            assert_eq!(
                news.summary(),
                "está creada, pero su agente no ha arrancado"
            );
        }
    }

    #[test]
    fn lo_que_escribe_la_orden_se_limpia() {
        for (output, expected) in [
            ("", &[][..]),
            ("uno\n\n  \ndos\r\n", &["uno", "dos"]),
            // Colores, mover el cursor y borrar la línea.
            ("\x1b[31mrojo\x1b[0m \x1b[2Kfin\x1b[1;5H", &["rojo fin"]),
            // El título, cerrado de las dos formas, y un enlace.
            ("\x1b]0;título\x07a\x1b]8;;http://b\x1b\\c", &["ac"]),
            ("\x1bPq#0;\x1b\\a\x1b(Bb\x1b=c\u{9b}1md", &["abcd"]),
            // Una barra de progreso.
            ("10 %\r50 %\r100 %\r\nya", &["100 %", "ya"]),
            ("a\r\r\n", &["a"]),
            // Cortada a medias.
            ("bien\x1b", &["bien"]),
            ("bien\x1b[3", &["bien"]),
            ("bien\n\x1b]0;sin fin", &["bien"]),
            // Lo que da la vuelta a la línea.
            ("fin\u{202E}txt.exe\u{8}\u{0}", &["fintxt.exe"]),
        ] {
            assert_eq!(last_lines(output), expected, "{output:?}");
        }
        let many: String = (1..=40).map(|at| format!("línea {at}\n")).collect();
        let last = last_lines(&many);
        assert_eq!(last.len(), LINES);
        assert_eq!((&*last[0], &*last[11]), ("línea 29", "línea 40"));
        assert_eq!(last_lines(&"a".repeat(60_000))[0].chars().count(), 201);
    }
}
