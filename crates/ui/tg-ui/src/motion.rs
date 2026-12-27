//! El movimiento: duraciones, curvas y distancias (`docs/identidad-visual.md`, puntos 5
//! a 7).
//!
//! ```no_run
//! # use gpui::{Animation, AnimationExt, IntoElement, Styled, div};
//! # use tg_ui::motion;
//! # fn example() -> impl IntoElement {
//! div().with_animation(
//!     "entrada",
//!     Animation::new(motion::DURATION_NORMAL).with_easing(motion::EASING_ENTER.curve()),
//!     |element, progress| element.opacity(progress),
//! )
//! # }
//! ```
//!
//! Con el movimiento reducido, lo que se anima con `with_animation` se pinta quieto sin
//! hacer nada más. Lo que se anime de otra forma tiene que mirar `cx.reduce_motion()`.

use std::time::Duration;

use gpui::{Pixels, px};
use gpui_component::animation::cubic_bezier;

/// Lo que no se anima: el texto y el cursor del terminal y del editor, y el contenido
/// al cambiar de sesión.
pub const DURATION_INSTANT: Duration = Duration::ZERO;
/// Pasar el ratón, pulsar, aparecer un tooltip, cerrar menús.
pub const DURATION_FAST: Duration = Duration::from_millis(120);
/// Mover la selección, abrir menús, la llegada de una notificación.
pub const DURATION_NORMAL: Duration = Duration::from_millis(180);
/// Abrir y cerrar paneles del dock y diálogos.
pub const DURATION_SLOW: Duration = Duration::from_millis(280);
/// El anillo que aparece cuando una sesión pasa a «necesita respuesta», entero.
pub const DURATION_ATTENTION: Duration = Duration::from_millis(1200);
/// Los pulsos de ese anillo, que se reparten [`DURATION_ATTENTION`].
pub const ATTENTION_PULSES: u32 = 2;
/// Cada paso del indicador de «trabajando».
pub const STEP_WORKING: Duration = Duration::from_millis(500);
/// Los pasos de cada ciclo de ese indicador.
pub const WORKING_STEPS: u32 = 3;
/// La espera antes de mostrar un tooltip.
pub const DELAY_TOOLTIP: Duration = Duration::from_millis(500);
/// Cada fase del parpadeo del cursor.
pub const BLINK_INTERVAL: Duration = Duration::from_millis(500);
/// Lo que tarda el cursor en dejar de parpadear, a la vista, sin teclear ni moverlo.
pub const BLINK_IDLE_TIMEOUT: Duration = Duration::from_millis(5000);

/// Lo que se desplazan al entrar los menús y los tooltips.
pub const DISTANCE_SHORT: Pixels = px(4.);
/// Lo que se desplazan al entrar las notificaciones y los paneles.
pub const DISTANCE_MEDIUM: Pixels = px(8.);

/// Lo que aparece: sale rápido y frena al llegar.
pub const EASING_ENTER: Easing = Easing::new(0.16, 1., 0.3, 1.);
/// Lo que se va: acelera al irse.
pub const EASING_EXIT: Easing = Easing::new(0.4, 0., 1., 1.);
/// Lo que cambia de sitio, de tamaño o de color.
pub const EASING_MOVE: Easing = Easing::new(0.2, 0., 0., 1.);
/// El pulso del anillo de atención.
pub const EASING_ATTENTION: Easing = Easing::new(0.37, 0., 0.63, 1.);

/// Una curva, como la `cubic-bezier(x1, y1, x2, y2)` de CSS.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Easing {
    /// Los dos puntos de control: x1, y1, x2, y2.
    pub(crate) points: [f32; 4],
}

impl Easing {
    const fn new(x1: f32, y1: f32, x2: f32, y2: f32) -> Self {
        Self {
            points: [x1, y1, x2, y2],
        }
    }

    /// La función que piden las animaciones de GPUI: del tiempo al avance, los dos de 0
    /// a 1.
    pub fn curve(self) -> impl Fn(f32) -> f32 + 'static {
        let [x1, y1, x2, y2] = self.points;
        cubic_bezier(x1, y1, x2, y2)
    }
}

/// Lo que dura la salida de algo que entra en `enter`: un escalón menos.
pub fn exit_duration(enter: Duration) -> Duration {
    if enter >= DURATION_SLOW {
        DURATION_NORMAL
    } else {
        enter.min(DURATION_FAST)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_salidas_duran_un_escalon_menos() {
        assert_eq!(exit_duration(DURATION_SLOW), DURATION_NORMAL);
        assert_eq!(exit_duration(DURATION_NORMAL), DURATION_FAST);
        assert_eq!(exit_duration(DURATION_FAST), DURATION_FAST);
        assert_eq!(exit_duration(DURATION_INSTANT), DURATION_INSTANT);
    }

    /// Evaluada aparte, con el parámetro de la curva y no con el tiempo.
    #[test]
    fn las_curvas_pasan_por_donde_dicen_sus_puntos() {
        for easing in [EASING_ENTER, EASING_EXIT, EASING_MOVE, EASING_ATTENTION] {
            let [x1, y1, x2, y2] = easing.points;
            let curve = easing.curve();
            let mut last = 0.;
            for step in 0..=100 {
                let s = step as f32 / 100.;
                let bezier = |a: f32, b: f32| {
                    3. * (1. - s) * (1. - s) * s * a + 3. * (1. - s) * s * s * b + s * s * s
                };
                let (time, progress) = (bezier(x1, x2), bezier(y1, y2));
                let value = curve(time);
                assert!(
                    (value - progress).abs() < 1e-3,
                    "{easing:?} en {time}: {value}, y no {progress}"
                );
                assert!(value >= last - 1e-6, "{easing:?} retrocede en {time}");
                last = value;
            }
            assert_eq!((curve(0.), curve(1.)), (0., 1.), "{easing:?}");
        }
    }
}
