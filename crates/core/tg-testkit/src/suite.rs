//! La batería que ejecuta el binario `vt-suite`: el corpus con sus archivos
//! esperados, las tablas de entrada, las capturas de S4 y las sesiones grabadas,
//! con cada backend, y un informe con lo que pasa y lo que no.

use std::env::consts::{ARCH, OS};
use std::io::{self, Write};
use std::path::PathBuf;

use tg_vt::{GridSize, InputConfig, TerminalBackend, TerminalOptions};

use crate::captures::verify_captures;
use crate::corpus::{CORPUS_INPUT, CORPUS_OPTIONS, cases, input_tables};
use crate::expected::{Expectations, UpdateMode, default_dir};
use crate::runner::{CorpusSummary, KnownFailure, verify_corpus, verify_input_tables};
use crate::sessions::{Sessions, verify_sessions};
use crate::show::show_path;

/// Las comprobaciones del corpus que libghostty-vt 1.0.2 no cumple. Están aquí
/// y no en `tg-vt-ghostty` porque las usan `vt-suite` y los tests de ese crate.
pub const LIBGHOSTTY_KNOWN_FAILURES: &[KnownFailure] = &[KnownFailure {
    case: "osc99",
    check: "evento Notification { title: \"Hola\", body: \"\" }",
    reason: "libghostty-vt 1.0.2 reconoce OSC 99 y no lo entrega: ni como aviso ni al callback de \
             secuencias desconocidas (medido en P9; nota 0004, «Decisiones (2026-12-20), paquete \
             P9, primera parte»)",
}];

/// Crea un backend del tamaño, con las opciones y con la regla de entrada que
/// se le dan.
pub type NewBackend =
    dyn FnMut(GridSize, TerminalOptions, InputConfig) -> tg_vt::Result<Box<dyn TerminalBackend>>;

/// Un backend al que se le pasa la batería.
pub struct SuiteBackend {
    /// Cómo se llama en el informe.
    pub name: &'static str,
    /// Cómo se crea.
    pub new_backend: Box<NewBackend>,
    /// Lo del corpus que se sabe que no cumple.
    pub known: &'static [KnownFailure],
}

/// De qué carpeta salen las capturas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Captures {
    /// Si no hay ninguna, se dice que no se ejecutaron, y no es un fallo.
    IfPresent(PathBuf),
    /// Si no hay ninguna, es un fallo: alguien pidió que se pasaran.
    Required(PathBuf),
}

/// Pasa la batería entera a cada backend y escribe el informe en `out`.
/// Devuelve si todo pasa; sin ningún backend no pasa, porque no se ha probado
/// nada. El error es el de escribir en `out`.
///
/// Las sesiones grabadas solo se pasan si se piden: pueden ser muchas y ocupar
/// mucho, y las de una versión vieja fallan.
///
/// Los archivos esperados solo se comparan: `TG_TESTKIT_UPDATE` no se mira.
/// Reescribirlos es cosa de los tests del backend que los escribió.
pub fn run_suite(
    backends: &mut [SuiteBackend],
    captures: &Captures,
    mut sessions: Option<&mut Sessions>,
    out: &mut dyn Write,
) -> io::Result<bool> {
    if backends.is_empty() {
        writeln!(
            out,
            "vt-suite: FALLA: no hay ningún backend de terminal para este sistema ({OS} {ARCH}), y no se ha probado nada"
        )?;
        return Ok(false);
    }
    let expectations = expectations();
    let mut report = Report {
        out,
        failed: Vec::new(),
    };
    for backend in backends {
        let SuiteBackend {
            name,
            new_backend,
            known,
        } = backend;
        report.section(format!("{name}, corpus"), || {
            let mut new_backend = |size| new_backend(size, CORPUS_OPTIONS, CORPUS_INPUT);
            verify_corpus(&cases(), &mut new_backend, Some(&expectations), known)
                .map(|summary| counts("casos", &summary))
                .map_err(|failure| failure.to_string())
        })?;
        report.section(format!("{name}, teclas y ratón"), || {
            let mut new_backend = |size, input| new_backend(size, CORPUS_OPTIONS, input);
            verify_input_tables(&input_tables(), &mut new_backend)
                .map(|summary| counts("tablas", &summary))
                .map_err(|failure| failure.to_string())
        })?;
        report.section(format!("{name}, capturas"), || {
            let (dir, required) = match captures {
                Captures::IfPresent(dir) => (dir, false),
                Captures::Required(dir) => (dir, true),
            };
            let mut new_backend = |size| new_backend(size, CORPUS_OPTIONS, CORPUS_INPUT);
            match verify_captures(dir, &mut new_backend) {
                Err(failure) => Err(failure.to_string()),
                Ok(Some(summary)) => Ok(format!(
                    "{} capturas, {} bytes",
                    summary.files, summary.bytes
                )),
                Ok(None) if required => Err(format!("No hay capturas en {}", show_path(dir))),
                Ok(None) => Ok(format!(
                    "no ejecutado: no hay capturas en {}",
                    show_path(dir)
                )),
            }
        })?;
        report.section(format!("{name}, sesiones"), || {
            match sessions.as_deref_mut() {
                Some(sessions) => verify_sessions(sessions, new_backend.as_mut()),
                None => Ok("no ejecutado: se piden con --sessions".to_owned()),
            }
        })?;
    }
    if report.failed.is_empty() {
        writeln!(report.out, "vt-suite: pasa")?;
        return Ok(true);
    }
    writeln!(report.out, "vt-suite: FALLA: {}", report.failed.join("; "))?;
    Ok(false)
}

/// Los archivos esperados del corpus, siempre solo para compararlos.
fn expectations() -> Expectations {
    Expectations::new(default_dir(), UpdateMode::Compare)
}

fn counts(what: &str, summary: &CorpusSummary) -> String {
    format!(
        "{} {what}, {} comprobaciones, {} cumplidas, fallos conocidos: {}",
        summary.cases, summary.checks, summary.passed, summary.known_failures
    )
}

/// El informe a medio escribir.
struct Report<'a> {
    out: &'a mut dyn Write,
    /// Las partes que fallaron.
    failed: Vec<String>,
}

impl Report<'_> {
    /// Ejecuta una parte y escribe lo que devuelve. El nombre sale antes de
    /// empezar: si el proceso se cuelga o muere a medias, se ve en cuál fue.
    fn section(
        &mut self,
        name: String,
        run: impl FnOnce() -> Result<String, String>,
    ) -> io::Result<()> {
        write!(self.out, "{name}: ")?;
        self.out.flush()?;
        match run() {
            Ok(text) => writeln!(self.out, "{text}"),
            Err(problems) => {
                self.failed.push(name);
                writeln!(self.out, "FALLA. {}", problems.trim_end())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;
    use crate::expected::UPDATE_VAR;

    /// Se mira en otro proceso, este mismo test con la variable puesta, y sin
    /// pasar el corpus: así, si falla, no reescribe los archivos de git.
    #[test]
    fn los_archivos_esperados_solo_se_comparan_aunque_se_pida_reescribirlos() {
        if UpdateMode::from_env() == Ok(UpdateMode::Write) {
            assert_eq!(expectations().mode(), UpdateMode::Compare);
            return;
        }
        let name =
            "suite::tests::los_archivos_esperados_solo_se_comparan_aunque_se_pida_reescribirlos";
        let output = Command::new(std::env::current_exe().unwrap())
            .args([name, "--exact"])
            .env(UPDATE_VAR, "1")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        // Con un nombre que no existe no se ejecuta nada y acaba bien.
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "{stdout}"
        );
    }
}
