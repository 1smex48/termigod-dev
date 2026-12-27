//! El reloj de lo que se mueve una vez.
//!
//! No se usa `with_animation` de GPUI donde el elemento sigue ahí después: le pone un
//! identificador, y al quitárselo al acabar, GPUI toma lo de dentro por otra cosa y pierde
//! lo que sabía de ello. Aquí el elemento es siempre el mismo. Con el movimiento reducido,
//! todo está ya en su sitio.

use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Bounds, ContentMask, Element, ElementId, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, Pixels, Size, Window,
};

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

/// Algo que se pinta y no recibe nada del ratón: lo recibe lo que tenga debajo.
///
/// Es para lo que ya no está y se ve irse. GPUI no tiene cómo pedirlo: aquí se le dice, al
/// colocarlo, que no se ve nada de ello, y al pintarlo, que sí.
pub struct Untouchable(AnyElement);

impl Untouchable {
    /// Envuelve `element`, que se queda como estaba.
    pub fn new(element: impl IntoElement) -> Self {
        Self(element.into_any_element())
    }
}

impl Element for Untouchable {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.0.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let nothing = ContentMask {
            bounds: Bounds::new(bounds.origin, Size::default()),
        };
        window.with_content_mask(Some(nothing), |window| self.0.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.0.paint(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui::{
        Context, InteractiveElement as _, Modifiers, ParentElement as _, Render,
        StatefulInteractiveElement as _, Styled as _, TestAppContext, div,
    };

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

    /// Dos cosas en el mismo sitio, y la de encima se está yendo.
    struct Both {
        clicked: Rc<Cell<[usize; 2]>>,
        is_leaving: bool,
    }

    impl Render for Both {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let one = |index: usize| {
                let clicked = Rc::clone(&self.clicked);
                div()
                    .id(index)
                    .debug_selector(move || format!("one-{index}"))
                    .absolute()
                    .size_full()
                    .occlude()
                    .bg(gpui::white())
                    .on_click(move |_, _, _| {
                        let mut times = clicked.get();
                        times[index] += 1;
                        clicked.set(times);
                    })
            };
            let above = if self.is_leaving {
                Untouchable::new(one(1)).into_any_element()
            } else {
                one(1).into_any_element()
            };
            div().size_full().child(one(0)).child(above)
        }
    }

    #[gpui::test]
    fn lo_que_se_va_se_pinta_y_no_se_puede_tocar(cx: &mut TestAppContext) {
        for is_leaving in [false, true] {
            let clicked = Rc::new(Cell::new([0; 2]));
            let view = Both {
                clicked: Rc::clone(&clicked),
                is_leaving,
            };
            let (_, cx) = cx.add_window_view(|_, _| view);
            let place = cx.debug_bounds("one-1").unwrap();
            assert!(place.size.width > Pixels::ZERO);
            cx.simulate_click(place.center(), Modifiers::none());
            assert_eq!(clicked.get(), if is_leaving { [1, 0] } else { [0, 1] });
            // Los dos fondos.
            let quads = cx.update(|window, _| window.painted_quads().len());
            assert_eq!(quads, 2);
        }
    }
}
