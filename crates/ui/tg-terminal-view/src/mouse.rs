//! Las cuentas del ratón: en qué celda cae un punto, cuántas líneas ha girado la rueda y
//! qué avisos quiere cada programa.
//!
//! No sabe nada de la vista ni manda nada.

use gpui::{Pixels, Point, ScrollDelta};
use tg_vt::{GridSize, Modifiers, MouseButton, MouseEventKind, MouseTracking};

/// Dónde cae la rejilla en la ventana, en píxeles del dispositivo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Area {
    pub origin: Point<i32>,
    /// Lo que mide una celda.
    pub width: i32,
    pub height: i32,
    pub size: GridSize,
    pub scale: f32,
}

/// Lo que hay en un punto de la ventana.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Spot {
    /// La celda. Si el punto cae fuera de la rejilla, la más cercana.
    pub col: u16,
    pub row: u16,
    /// El borde entre dos celdas que queda más cerca: 0 es el de la izquierda de la
    /// primera, y el último, el de la derecha de la última.
    pub edge: u16,
    /// Cae dentro de la rejilla.
    pub inside: bool,
    /// Cuántas filas por encima de la rejilla, en negativo, o por debajo. 0 si está a su
    /// altura.
    pub beyond: i32,
}

/// Lo que se le perdona a un punto para caer en el píxel que le toca. El sistema lo da en
/// píxeles enteros y GPUI los divide por la escala: al volver, 101 puede ser 100,99999.
const ROUNDING: f64 = 0.01;

impl Area {
    pub fn spot(&self, position: Point<Pixels>) -> Spot {
        let from = |position: Pixels, origin: i32| {
            f64::from(f32::from(position)) * f64::from(self.scale) - f64::from(origin) + ROUNDING
        };
        let (x, y) = (
            from(position.x, self.origin.x),
            from(position.y, self.origin.y),
        );
        let (width, height) = (f64::from(self.width), f64::from(self.height));
        let (cols, rows) = (self.size.cols(), self.size.rows());
        let bottom = f64::from(rows) * height;
        // Pasar a entero recorta a los límites del tipo, así que nada se desborda.
        let cell = |at: f64, size: f64, last: u16| ((at / size).max(0.) as u16).min(last);
        Spot {
            col: cell(x, width, cols - 1),
            row: cell(y, height, rows - 1),
            edge: cell(x + width / 2., width, cols),
            inside: x >= 0. && y >= 0. && x < f64::from(cols) * width && y < bottom,
            beyond: if y < 0. {
                (y / height).floor() as i32
            } else if y >= bottom {
                ((y - bottom) / height).floor() as i32 + 1
            } else {
                0
            },
        }
    }
}

/// A quién le toca una vuelta de rueda.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Turned {
    /// El programa pide el ratón.
    Program,
    /// Está en la pantalla alternativa y prefiere flechas (`?1007`).
    Arrows,
    /// El historial.
    History,
}

/// Lo que ha girado la rueda y todavía no llega a una línea.
#[derive(Debug, Default)]
pub(crate) struct Wheel {
    whose: Option<Turned>,
    rest: Point<f64>,
}

/// Lo que se le perdona a una suma para llegar a una línea entera: 17 veces 1/17 no
/// siempre dan 1. Lo que se perdona se descuenta después, así que no se inventa nada.
const NEARLY: f64 = 1e-3;

/// Las líneas que da una muesca de la rueda, de serie, en Windows y en X11.
const LINES_PER_NOTCH: f64 = 3.;

/// Las líneas que cuenta GPUI por muesca si Windows tiene puesto que sea una página
/// (`WHEEL_PAGESCROLL`).
const PAGE: f64 = u32::MAX as f64;

/// Lo menos que gira una rueda en Windows es un trozo así de una muesca (`WHEEL_DELTA`).
const LEAST_OF_NOTCH: f64 = 120.;

impl Wheel {
    /// Los pasos enteros que da este giro: hacia abajo y hacia la derecha, en positivo.
    ///
    /// Un paso es una línea de `height`, y lo que sobra se guarda para el giro siguiente.
    /// Al programa que pide el ratón, en cambio, una muesca de la rueda le llega como un
    /// solo paso y no como sus tres líneas: cada programa multiplica por su cuenta.
    ///
    /// Una rueda fina da la muesca en trozos, y se suman. Se conocen en que no son líneas
    /// enteras: una muesca entera siempre lo es, sean las que sean las que tenga puestas el
    /// usuario. Los que den líneas justas, como los de un tercio, pasan por muescas.
    ///
    /// Windows tiene un ajuste para que cada muesca sea una página, que aquí mide `page`
    /// líneas.
    pub fn turn(
        &mut self,
        whose: Turned,
        delta: ScrollDelta,
        shift: bool,
        height: Pixels,
        page: u16,
    ) -> Point<i64> {
        // Lo que faltaba para una línea del historial no es de quien viene después.
        if self.whose != Some(whose) {
            *self = Self {
                whose: Some(whose),
                rest: Point::default(),
            };
        }
        let (delta, by_lines) = match delta {
            ScrollDelta::Lines(lines) => (lines.map(f64::from), true),
            ScrollDelta::Pixels(pixels) => (pixels.map(|pixels| f64::from(pixels / height)), false),
        };
        // Con Mayús, Windows y X11 dan la rueda de siempre como si fuera de lado.
        let delta = if shift && delta.y == 0. {
            gpui::point(0., delta.x)
        } else {
            delta
        };
        let step = |rest: &mut f64, delta: f64| {
            // GPUI cuenta en positivo hacia arriba y hacia la izquierda.
            let mut turned = -delta;
            if by_lines && turned.abs() >= PAGE / LEAST_OF_NOTCH {
                turned /= PAGE;
                if whose != Turned::Program {
                    turned *= f64::from(page);
                }
            } else if whose == Turned::Program && by_lines {
                turned /= LINES_PER_NOTCH;
                if delta != 0. && delta.fract() == 0. {
                    return turned.abs().round().max(1.).copysign(turned) as i64;
                }
            }
            let total = *rest + turned;
            let steps = (total + NEARLY.copysign(total)).trunc();
            *rest = total - steps;
            steps as i64
        };
        gpui::point(
            step(&mut self.rest.x, delta.x),
            step(&mut self.rest.y, delta.y),
        )
    }
}

/// Si un programa que sigue el ratón así quiere saber eso.
pub(crate) fn wants(tracking: MouseTracking, kind: MouseEventKind) -> bool {
    let least = match kind {
        MouseEventKind::Press(_) => return tracking != MouseTracking::Off,
        MouseEventKind::Release(_) | MouseEventKind::Wheel(_) => MouseTracking::Normal,
        MouseEventKind::Move(Some(_)) => MouseTracking::Button,
        MouseEventKind::Move(None) => MouseTracking::Any,
    };
    // Cada modo incluye lo de los anteriores.
    let order = |tracking| match tracking {
        MouseTracking::Off => 0,
        MouseTracking::X10 => 1,
        MouseTracking::Normal => 2,
        MouseTracking::Button => 3,
        MouseTracking::Any => 4,
    };
    order(tracking) >= order(least)
}

/// El botón, si es uno de los que entiende un terminal. Los de atrás y adelante, no.
pub(crate) fn button(button: gpui::MouseButton) -> Option<MouseButton> {
    match button {
        gpui::MouseButton::Left => Some(MouseButton::Left),
        gpui::MouseButton::Middle => Some(MouseButton::Middle),
        gpui::MouseButton::Right => Some(MouseButton::Right),
        gpui::MouseButton::Navigate(_) => None,
    }
}

pub(crate) fn modifiers(held: gpui::Modifiers) -> Modifiers {
    Modifiers {
        shift: held.shift,
        ctrl: held.control,
        alt: held.alt,
        super_key: held.platform,
        caps_lock: false,
    }
}

#[cfg(test)]
mod tests;
