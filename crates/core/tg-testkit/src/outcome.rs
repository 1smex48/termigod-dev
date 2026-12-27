//! Lo que deja un backend después de ejecutar un caso.

use std::time::Duration;

use tg_vt::{Cell, Frame, LineBounds, TermEvent};

/// Lo que se observó en un paso.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StepOutcome {
    /// Las respuestas al PTY que salieron en el `feed` de este paso.
    pub replies: Vec<u8>,
    /// Los eventos que dio `drain_events` justo después del paso.
    pub events: Vec<TermEvent>,
    /// Si el paso era una entrada, su nombre y los bytes que dio
    /// `encode_input`.
    pub input: Option<(String, Vec<u8>)>,
    /// Si el paso pedía un fotograma, la pantalla entera tal como quedó al
    /// aplicarlo sobre los anteriores.
    pub frame: Option<Frame>,
    /// Lo que dio `next_deadline` después del paso, contado desde la hora de
    /// origen t0. `None` si no había plazo.
    pub deadline: Option<Duration>,
}

/// Lo que deja un backend después de ejecutar un caso.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    /// Lo de cada paso, en el orden de los pasos del caso.
    pub steps: Vec<StepOutcome>,
    /// Lo del fotograma final, que el arnés pide después del último paso.
    /// Su `frame` es siempre `Some`.
    pub end: StepOutcome,
    /// La pantalla entera al final: el fotograma final aplicado sobre los
    /// anteriores.
    pub frame: Frame,
    /// Lo que dio `line_bounds` al final.
    pub line_bounds: LineBounds,
    /// El texto de todas las líneas que conserva el terminal al final, tal
    /// como lo da `scrollback_text`, sin tocar.
    pub text: String,
}

impl Outcome {
    /// Todas las respuestas al PTY, seguidas.
    pub fn replies(&self) -> Vec<u8> {
        self.all_steps()
            .flat_map(|step| step.replies.iter().copied())
            .collect()
    }

    /// Todos los eventos, en orden.
    pub fn events(&self) -> Vec<TermEvent> {
        self.all_steps()
            .flat_map(|step| step.events.iter().cloned())
            .collect()
    }

    /// Los bytes que dio la entrada que se llama `label`.
    pub fn input(&self, label: &str) -> Option<&[u8]> {
        self.steps.iter().find_map(|step| match &step.input {
            Some((name, bytes)) if name == label => Some(bytes.as_slice()),
            _ => None,
        })
    }

    /// Los fotogramas que se pidieron, en orden, con el final al acabar.
    pub fn frames(&self) -> Vec<&Frame> {
        self.all_steps()
            .filter_map(|step| step.frame.as_ref())
            .collect()
    }

    /// Lo de cada paso y después lo del final.
    pub fn all_steps(&self) -> impl Iterator<Item = &StepOutcome> {
        self.steps.iter().chain(std::iter::once(&self.end))
    }

    /// El texto de la fila `y` de la pantalla final, sin espacios al final.
    /// Vacío si la fila no existe.
    pub fn row_text(&self, y: u16) -> String {
        row_text(&self.frame, y)
    }

    /// La celda `(x, y)` de la pantalla final.
    pub fn cell(&self, x: u16, y: u16) -> Option<&Cell> {
        self.frame
            .rows
            .get(usize::from(y))?
            .cells
            .get(usize::from(x))
    }

    /// La dirección del enlace de la celda `(x, y)` de la pantalla final.
    pub fn link_at(&self, x: u16, y: u16) -> Option<&str> {
        let row = self.frame.rows.get(usize::from(y))?;
        row.link_of(row.cells.get(usize::from(x))?)
    }

    /// El texto guardado como lo comparaba el prototipo S3
    /// (`normalize_text`, en `spikes/s3-vt/src/corpus.rs`): sin espacios al
    /// final de cada línea y sin las líneas vacías del final.
    pub fn normalized_text(&self) -> String {
        normalize_text(&self.text)
    }
}

/// El texto de la fila `y` de `frame`, sin espacios al final. Vacío si la
/// fila no existe.
pub fn row_text(frame: &Frame, y: u16) -> String {
    frame
        .rows
        .get(usize::from(y))
        .map(|row| row.text().trim_end().to_owned())
        .unwrap_or_default()
}

/// Quita los espacios del final de cada línea y las líneas vacías del final.
fn normalize_text(text: &str) -> String {
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    let end = lines
        .iter()
        .rposition(|line| !line.is_empty())
        .map_or(0, |last| last + 1);
    lines[..end].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizar_quita_los_espacios_y_las_lineas_vacias_del_final() {
        assert_eq!(normalize_text("a  \nb\n\n  \n"), "a\nb");
        assert_eq!(normalize_text(""), "");
        assert_eq!(normalize_text("\n\nx"), "\n\nx");
    }
}
