//! La barra de desplazamiento: dónde está el historial que se ve, y a dónde lleva
//! arrastrarla.
//!
//! Solo cuentas, en píxeles del dispositivo desde lo alto de la barra.

use std::ops::Range;

use tg_vt::{Frame, Scroll};

/// Una barra de `height` píxeles para lo que se ve de un terminal con historial.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Scrollbar {
    height: i32,
    /// Lo que mide el tirador.
    thumb: i32,
    first: u64,
    /// Las líneas de historial, que son las posiciones que hay menos una.
    history: u64,
    /// Las que quedan por encima de lo que se ve.
    above: u64,
}

impl Scrollbar {
    /// `None` si no hay por dónde moverse: sin historial, o en la pantalla alternativa, que
    /// no lo tiene. El tirador no mide menos de `least`, para poder cogerlo.
    pub fn new(frame: &Frame, height: i32, least: i32) -> Option<Self> {
        let history = frame.history_lines() + frame.lines_below();
        if history == 0 || height <= 0 || frame.modes.alt_screen {
            return None;
        }
        let rows = f64::from(frame.size.rows());
        let thumb = (f64::from(height) * rows / (rows + history as f64)).round() as i32;
        Some(Self {
            height,
            thumb: thumb.max(least).min(height),
            first: frame.lines.first,
            history,
            above: frame.history_lines(),
        })
    }

    /// Lo que se puede mover el tirador.
    fn travel(&self) -> i32 {
        self.height - self.thumb
    }

    pub fn thumb(&self) -> Range<i32> {
        let start = f64::from(self.travel()) * (self.above as f64 / self.history as f64);
        let start = start.round() as i32;
        start..start + self.thumb
    }

    /// Por dónde se coge el tirador al pulsar en `y`: por donde se ha pulsado o, fuera de
    /// él, por el medio, y así va hasta ahí.
    pub fn grab(&self, y: i32) -> i32 {
        let thumb = self.thumb();
        if thumb.contains(&y) {
            y - thumb.start
        } else {
            self.thumb / 2
        }
    }

    /// A dónde lleva arrastrar hasta `y` el tirador, cogido por `grab`. Abajo del todo se
    /// queda abajo, con lo que escriba el programa.
    pub fn target(&self, y: i32, grab: i32) -> Scroll {
        let travel = self.travel();
        let start = y.saturating_sub(grab).clamp(0, travel);
        if start >= travel {
            return Scroll::Bottom;
        }
        let above = self.history as f64 * (f64::from(start) / f64::from(travel));
        Scroll::To(self.first + (above.round() as u64).min(self.history))
    }
}

#[cfg(test)]
mod tests;
