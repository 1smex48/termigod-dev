//! El reloj de lo que se mueve una vez.
//!
//! No se usa `with_animation` de GPUI donde el elemento sigue ahí después: le pone un
//! identificador, y al quitárselo al acabar, GPUI toma lo de dentro por otra cosa y pierde
//! lo que sabía de ello. Aquí el elemento es siempre el mismo. Con el movimiento reducido,
//! todo está ya en su sitio.

use std::time::{Duration, Instant};

use gpui::{App, Window};

use crate::motion;

/// Un movimiento de una vez, desde que empieza hasta que llega.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Passage {
    started: Instant,
    lasts: Duration,
}

impl Passage {
    /// Empieza ahora.
    pub fn start(lasts: Duration, cx: &App) -> Self {
        Self {
            started: cx.background_executor().now(),
            lasts,
        }
    }

    /// Cuánto lleva, de 0 a 1 y sin curva. `None` si ya ha llegado.
    pub fn progress(&self, cx: &App) -> Option<f32> {
        let elapsed = cx.background_executor().now().duration_since(self.started);
        let moves = !cx.reduce_motion() && elapsed < self.lasts;
        moves.then(|| elapsed.as_secs_f32() / self.lasts.as_secs_f32())
    }

    /// Lo mismo, y si no ha llegado pide que la vista que se está haciendo se repinte en el
    /// fotograma siguiente.
    pub fn step(&self, window: &Window, cx: &App) -> Option<f32> {
        let progress = self.progress(cx);
        if progress.is_some() {
            window.request_animation_frame();
        }
        progress
    }
}

/// Algo que se enciende y se apaga poco a poco, como el fondo de una fila bajo el ratón.
#[derive(Debug, Clone, Copy, Default)]
pub struct Fade {
    is_on: bool,
    /// Lo encendido que estaba al empezar a cambiar.
    from: f32,
    passage: Option<Passage>,
}

impl Fade {
    /// Encendido, o apagado, desde siempre.
    pub fn new(is_on: bool) -> Self {
        Self {
            is_on,
            ..Self::default()
        }
    }

    /// Si está encendido, o encendiéndose.
    pub fn is_on(&self) -> bool {
        self.is_on
    }

    /// Si no hace falta guardarlo: está apagado, y ya no se está apagando.
    pub fn is_over(&self, cx: &App) -> bool {
        let progress = self.passage.and_then(|passage| passage.progress(cx));
        !self.is_on && progress.is_none()
    }

    /// Lo enciende o lo apaga desde como esté, también a medio camino.
    pub fn turn(&mut self, is_on: bool, lasts: Duration, cx: &App) {
        if is_on != self.is_on {
            let progress = self.passage.and_then(|passage| passage.progress(cx));
            *self = Self {
                is_on,
                from: self.at(progress),
                passage: Some(Passage::start(lasts, cx)),
            };
        }
    }

    /// Lo encendido que está, de 0 a 1. Si está cambiando, pide el fotograma siguiente.
    pub fn step(&self, window: &Window, cx: &App) -> f32 {
        self.at(self.passage.and_then(|passage| passage.step(window, cx)))
    }

    fn at(&self, progress: Option<f32>) -> f32 {
        let to = if self.is_on { 1. } else { 0. };
        progress.map_or(to, |progress| {
            self.from + (to - self.from) * motion::EASING_MOVE.curve()(progress)
        })
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;

    const LASTS: Duration = Duration::from_millis(100);

    fn pass(cx: &mut TestAppContext, millis: u64) {
        cx.executor().advance_clock(Duration::from_millis(millis));
    }

    #[gpui::test]
    fn va_de_0_a_1_y_acaba(cx: &mut TestAppContext) {
        let passage = cx.read(|cx| Passage::start(LASTS, cx));
        for expected in [Some(0.), Some(0.25), Some(0.5), Some(0.75), None, None] {
            assert_eq!(cx.read(|cx| passage.progress(cx)), expected);
            pass(cx, 25);
        }
    }

    #[gpui::test]
    fn con_el_movimiento_reducido_ya_ha_llegado(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let passage = cx.read(|cx| Passage::start(LASTS, cx));
        assert_eq!(cx.read(|cx| passage.progress(cx)), None);
        let mut fade = Fade::new(false);
        cx.read(|cx| fade.turn(true, LASTS, cx));
        let progress = cx.read(|cx| fade.passage.unwrap().progress(cx));
        assert_eq!(fade.at(progress), 1.);
        cx.read(|cx| fade.turn(false, LASTS, cx));
        assert!(cx.read(|cx| fade.is_over(cx)));
    }

    /// Al volverse atrás a medio camino no da un salto.
    #[gpui::test]
    fn se_apaga_desde_donde_estaba(cx: &mut TestAppContext) {
        let value = |fade: &Fade, cx: &mut TestAppContext| {
            let progress = cx.read(|cx| fade.passage.and_then(|passage| passage.progress(cx)));
            fade.at(progress)
        };
        let mut fade = Fade::new(false);
        assert_eq!(value(&fade, cx), 0.);
        assert!(cx.read(|cx| fade.is_over(cx)));
        cx.read(|cx| fade.turn(true, LASTS, cx));
        assert_eq!(value(&fade, cx), 0.);
        pass(cx, 20);
        let half = value(&fade, cx);
        assert_eq!(half, motion::EASING_MOVE.curve()(0.2));
        assert!(half > 0.1 && half < 0.9, "{half}");

        // Decirle otra vez lo mismo no lo empieza de nuevo.
        cx.read(|cx| fade.turn(true, LASTS, cx));
        assert_eq!(value(&fade, cx), half);
        pass(cx, 20);
        assert_eq!(value(&fade, cx), motion::EASING_MOVE.curve()(0.4));
        let half = value(&fade, cx);
        cx.read(|cx| fade.turn(false, LASTS, cx));
        assert_eq!(value(&fade, cx), half);
        pass(cx, 20);
        assert!(value(&fade, cx) < half);
        // Apagándose todavía hace falta.
        assert!(!cx.read(|cx| fade.is_over(cx)));
        pass(cx, 80);
        assert_eq!(value(&fade, cx), 0.);
        assert!(cx.read(|cx| fade.is_over(cx)));
        let on = Fade::new(true);
        assert_eq!(value(&on, cx), 1.);
        assert!(!cx.read(|cx| on.is_over(cx)));
    }
}
