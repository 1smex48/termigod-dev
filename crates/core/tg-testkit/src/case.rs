//! Un caso del corpus: los pasos que se dan a un backend y lo que se espera.

use std::collections::HashSet;
use std::fmt;

use tg_vt::InputEvent;

use crate::outcome::Outcome;
use crate::show::{show, show_short};

/// Comprueba que `name` vale como nombre de un caso y de su archivo
/// esperado: de 1 a 64 letras minúsculas ASCII, cifras o guiones, sin guion
/// al principio ni al final. Así no puede salir de la carpeta de los
/// archivos esperados.
pub(crate) fn check_name(name: &str) -> Result<(), String> {
    let valid = !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('-')
        && !name.ends_with('-')
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
    if valid {
        Ok(())
    } else {
        Err(format!(
            "el nombre «{name}» no vale: hacen falta de 1 a 64 letras minúsculas ASCII, cifras o guiones, sin guion al principio ni al final"
        ))
    }
}

/// De dónde sale un caso.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    /// Portado del corpus sintético del prototipo S3
    /// (`spikes/s3-vt/src/corpus.rs`), con sus comprobaciones.
    S3,
    /// Añadido en el paquete P8, con lo que pedía la nota 0004.
    P8,
    /// De los tests del backend de libghostty, del paquete P9. Son las tablas
    /// de entrada ([`input_tables`](crate::input_tables)), que no están en el
    /// corpus.
    P9,
}

/// Un caso: una lista de pasos que se dan a un backend recién creado, y las
/// comprobaciones propias de su protocolo.
///
/// Lo que se espera de un caso tiene dos partes:
///
/// - **Las comprobaciones** ([`checks`](Self::checks) y las entradas con
///   [`InputExpect::Bytes`] o [`InputExpect::KnownDifference`]): lo que dice
///   la especificación de cada protocolo, escrito a mano, sin depender de
///   ningún núcleo.
/// - **El archivo esperado** ([`Expectations`](crate::Expectations)): todo lo
///   que se observó en un núcleo (los fotogramas, las respuestas al PTY, los
///   eventos, la entrada codificada y el texto guardado), para que ese núcleo
///   sea el oráculo de los demás.
pub struct Case {
    /// Nombre único. Es también el nombre de su archivo esperado: letras
    /// minúsculas ASCII, cifras y guiones.
    pub name: &'static str,
    /// El grupo del caso, como en la tabla del prototipo S3.
    pub group: &'static str,
    /// De dónde sale.
    pub source: Source,
    /// Columnas y filas con las que se crea el backend.
    pub size: (u16, u16),
    /// Los pasos, en orden. Después del último, el arnés pide siempre un
    /// fotograma final.
    pub steps: Vec<Step>,
    /// Las comprobaciones propias, además de las de las entradas.
    pub checks: Vec<Check>,
}

/// Un paso de un caso.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// Bytes que escribe el programa: van a `feed`. Las respuestas salen en
    /// las de este paso.
    Feed(Vec<u8>),
    /// Cambia el tamaño de la rejilla, con celdas de
    /// [`CELL_PX`](crate::CELL_PX).
    Resize {
        /// Columnas.
        cols: u16,
        /// Filas.
        rows: u16,
    },
    /// Codifica una entrada con `encode_input`, con los modos de ese
    /// momento.
    Input(InputProbe),
    /// Adelanta el reloj tantos milisegundos y se lo dice al backend con
    /// `tick`. El reloj empieza en una hora de origen, t0, que se lee una
    /// vez por caso; `Tick(0)` da la hora t0. No se espera nada de verdad.
    Tick(u64),
    /// Pide un fotograma con `SnapshotKind::SinceLast`, lo aplica sobre los
    /// anteriores y guarda el resultado. El fotograma final se pide siempre,
    /// así que un caso no acaba con este paso.
    Frame,
}

/// Una entrada que se codifica en su paso.
#[derive(Debug, Clone, PartialEq)]
pub struct InputProbe {
    /// Cómo se llama en los mensajes. Único dentro del caso.
    pub label: String,
    /// El evento.
    pub event: InputEvent,
    /// Qué bytes se esperan.
    pub expect: InputExpect,
}

/// Qué bytes se esperan de una entrada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputExpect {
    /// Los que dice la especificación del protocolo.
    Bytes(Vec<u8>),
    /// Ninguno en concreto: no hay norma. Solo cuenta el archivo esperado.
    Unchecked,
    /// Los que manda libghostty, que se apartan de los de xterm. Se espera
    /// `expected`; `xterm` se anota para que se vea la diferencia conocida.
    KnownDifference {
        /// Lo que manda libghostty.
        expected: Vec<u8>,
        /// Lo que mandaría xterm.
        xterm: Vec<u8>,
    },
}

impl InputExpect {
    /// Los bytes que se comprueban, si hay alguno.
    pub fn expected(&self) -> Option<&[u8]> {
        match self {
            Self::Bytes(bytes)
            | Self::KnownDifference {
                expected: bytes, ..
            } => Some(bytes),
            Self::Unchecked => None,
        }
    }
}

impl InputProbe {
    /// El nombre de la comprobación de esta entrada, si se comprueba. Es el
    /// que se usa en [`KnownFailure`](crate::KnownFailure).
    pub fn check_name(&self) -> Option<String> {
        match &self.expect {
            InputExpect::Bytes(bytes) => Some(format!("{} manda {}", self.label, show(bytes))),
            InputExpect::KnownDifference { expected, xterm } => Some(format!(
                "{} manda {} (xterm manda {}: diferencia conocida)",
                self.label,
                show(expected),
                show(xterm)
            )),
            InputExpect::Unchecked => None,
        }
    }
}

/// La función de una comprobación: `Err` con lo que encontró cuando no se
/// cumple.
type CheckFn = dyn Fn(&Outcome) -> Result<(), String>;

/// Una comprobación propia de un caso.
pub struct Check {
    what: String,
    test: Box<CheckFn>,
}

impl Check {
    /// Una comprobación que se llama `what`. `test` devuelve `Err` con lo
    /// que encontró cuando no se cumple.
    pub fn new(
        what: impl Into<String>,
        test: impl Fn(&Outcome) -> Result<(), String> + 'static,
    ) -> Self {
        Self {
            what: what.into(),
            test: Box::new(test),
        }
    }

    /// Lo que comprueba, como se dice en los mensajes.
    pub fn what(&self) -> &str {
        &self.what
    }

    /// La pasa sobre lo que dejó un backend. `Err` con lo que encontró.
    pub fn run(&self, outcome: &Outcome) -> Result<(), String> {
        (self.test)(outcome)
    }
}

impl fmt::Debug for Check {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Check").field("what", &self.what).finish()
    }
}

impl Case {
    /// Cuántas comprobaciones tiene: las propias y las de las entradas que
    /// esperan unos bytes. Es la cuenta del prototipo S3
    /// (`checks_total`, en `spikes/s3-vt/src/main.rs`).
    pub fn checks_total(&self) -> usize {
        self.checks.len()
            + self
                .inputs()
                .filter(|(_, probe)| probe.check_name().is_some())
                .count()
    }

    /// Las entradas del caso, con el índice de su paso.
    pub fn inputs(&self) -> impl Iterator<Item = (usize, &InputProbe)> {
        self.steps
            .iter()
            .enumerate()
            .filter_map(|(index, step)| match step {
                Step::Input(probe) => Some((index, probe)),
                _ => None,
            })
    }

    /// Cómo se llama cada paso en los mensajes y en el archivo esperado, y
    /// después el fotograma final, que se llama «final».
    pub fn step_names(&self) -> Vec<String> {
        let mut clock = 0u64;
        let mut names: Vec<String> = self
            .steps
            .iter()
            .enumerate()
            .map(|(index, step)| {
                let what = match step {
                    Step::Feed(bytes) => format!("feed {}", show_short(bytes, 48)),
                    Step::Resize { cols, rows } => format!("resize a {cols}x{rows}"),
                    Step::Input(probe) => format!("entrada «{}»", probe.label),
                    Step::Tick(ms) => {
                        clock = clock.saturating_add(*ms);
                        format!("tick a t0 + {clock}ms")
                    }
                    Step::Frame => "fotograma".to_owned(),
                };
                format!("{index}: {what}")
            })
            .collect();
        names.push("final".to_owned());
        names
    }

    /// Comprueba que el caso está bien formado: nombre válido, tamaños
    /// distintos de cero, pasos con contenido y nombres de entrada únicos.
    pub fn validate(&self) -> Result<(), String> {
        let name = self.name;
        check_name(name)?;
        let problem = |detail: String| Err(format!("caso «{name}»: {detail}"));
        if self.group.is_empty() {
            return problem("no tiene grupo".to_owned());
        }
        if self.size.0 == 0 || self.size.1 == 0 {
            return problem(format!(
                "el tamaño {}x{} tiene un cero",
                self.size.0, self.size.1
            ));
        }
        let mut labels = HashSet::new();
        for (index, step) in self.steps.iter().enumerate() {
            match step {
                Step::Feed(bytes) if bytes.is_empty() => {
                    return problem(format!("el paso {index} da un feed sin bytes"));
                }
                Step::Resize { cols, rows } if *cols == 0 || *rows == 0 => {
                    return problem(format!(
                        "el paso {index} cambia a {cols}x{rows}, con un cero"
                    ));
                }
                Step::Input(probe) => {
                    if probe.label.is_empty() {
                        return problem(format!("la entrada del paso {index} no tiene nombre"));
                    }
                    if !labels.insert(probe.label.as_str()) {
                        return problem(format!("la entrada «{}» se repite", probe.label));
                    }
                }
                _ => {}
            }
        }
        if matches!(self.steps.last(), Some(Step::Frame)) {
            return problem(
                "acaba con un paso de fotograma, que sobra: el final se pide siempre".to_owned(),
            );
        }
        let mut whats = HashSet::new();
        for check in &self.checks {
            if !whats.insert(check.what()) {
                return problem(format!("la comprobación «{}» se repite", check.what()));
            }
        }
        Ok(())
    }
}
