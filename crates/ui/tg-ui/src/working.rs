//! Los tres puntos de «trabajando», y el reloj que los mueve.
//!
//! No es una animación de GPUI, `with_animation`, por dos cosas. Esa sigue pintando
//! aunque los puntos queden fuera de lo que se ve, como los de una fila a la que hay que
//! desplazarse. Y lleva un temporizador por indicador, así que con varias vistas puede
//! pintar la ventana una vez por cada una. Aquí hay uno para toda la app, que en cada paso
//! avisa a la vez a todas.

use std::rc::{Rc, Weak};
use std::time::Instant;

use gpui::{
    App, Bounds, Element, ElementId, EntityId, Global, GlobalElementId, InspectorElementId,
    LayoutId, Pixels, Style, Window, fill, point, px, size,
};

use crate::{Tone, motion, sizes};

/// Los tres puntos, en el sitio de un icono pequeño. El resaltado avanza uno en cada
/// paso.
///
/// Solo se mueven a la vista, en la ventana activa y sin movimiento reducido. Quietos, el
/// resaltado es el primero.
pub(crate) struct WorkingDots {
    /// No se repite dentro de lo que lo contiene.
    pub(crate) id: ElementId,
    /// El color del punto resaltado.
    pub(crate) lit: Tone,
    /// El de los otros dos.
    pub(crate) unlit: Tone,
}

/// Una vista que enseña puntos. La guarda el estado del elemento, que GPUI suelta cuando
/// deja de pintarse: así el reloj sabe que ya no está.
type Seen = Rc<EntityId>;

/// El reloj de los puntos: uno para toda la app, y parado si no hay ninguno.
#[derive(Default)]
struct Clock {
    /// Las vistas que los enseñan, una vez por cada indicador.
    seen: Vec<Weak<EntityId>>,
    /// Cuándo empezó el primer paso. `None` si está parado.
    start: Option<Instant>,
    /// Si ya se está esperando al paso siguiente.
    is_waiting: bool,
}

impl Global for Clock {}

impl Clock {
    /// Apunta unos puntos que se acaban de enseñar.
    fn add(view: EntityId, cx: &mut App) -> Seen {
        let seen = Rc::new(view);
        let clock = cx.default_global::<Self>();
        clock.seen.push(Rc::downgrade(&seen));
        seen
    }

    /// Qué punto toca resaltar. Deja pedido el aviso del paso siguiente, si no lo estaba:
    /// quien no se vuelve a pintar, como una ventana minimizada, no lo pide.
    fn step(cx: &mut App) -> u32 {
        let now = cx.background_executor().now();
        let clock = cx.default_global::<Self>();
        let start = *clock.start.get_or_insert(now);
        let elapsed = now.saturating_duration_since(start);
        let step = (elapsed.as_millis() / motion::STEP_WORKING.as_millis()) as u32;
        if !clock.is_waiting {
            clock.is_waiting = true;
            let next = start + motion::STEP_WORKING * (step + 1);
            cx.spawn(async move |cx| {
                // Un temporizador puede saltar antes de tiempo, y se pintaría otra vez el
                // mismo paso.
                loop {
                    let now = cx.background_executor().now();
                    let left = next.saturating_duration_since(now);
                    if left.is_zero() {
                        break;
                    }
                    cx.background_executor().timer(left).await;
                }
                cx.update(Self::tick);
            })
            .detach();
        }
        step % motion::WORKING_STEPS
    }

    /// Ha pasado un paso: repinta los puntos que quedan o, si no queda ninguno, se para.
    fn tick(cx: &mut App) {
        let clock = cx.default_global::<Self>();
        clock.is_waiting = false;
        clock.seen.retain(|seen| seen.strong_count() > 0);
        if clock.seen.is_empty() {
            clock.start = None;
        }
        let views = clock.seen.iter().filter_map(Weak::upgrade);
        for view in views.collect::<Vec<_>>() {
            cx.notify(*view);
        }
    }
}

/// Dónde va cada punto: los tres en fila, repartidos a lo ancho.
fn places(bounds: Bounds<Pixels>) -> impl Iterator<Item = Bounds<Pixels>> {
    let side = sizes::WORKING_DOT;
    let apart = (bounds.size.width - side) / (motion::WORKING_STEPS - 1) as f32;
    let first = bounds.origin + point(px(0.), (bounds.size.height - side) / 2.);
    (0..motion::WORKING_STEPS).map(move |at| {
        let origin = first + point(apart * at as f32, px(0.));
        Bounds::new(origin, size(side, side))
    })
}

impl Element for WorkingDots {
    type RequestLayoutState = ();
    /// Qué punto va resaltado.
    type PrepaintState = u32;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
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
        let style = Style {
            size: size(sizes::ICON_SMALL, sizes::ICON_SMALL).map(Into::into),
            flex_shrink: 0.,
            ..Style::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> u32 {
        let is_in_sight = window.content_mask().bounds.intersects(&bounds);
        let moves = is_in_sight && window.is_window_active() && !cx.reduce_motion();
        // Sin pedir su estado, GPUI lo suelta, y el reloj deja de contar con estos puntos.
        let Some(id) = id.filter(|_| moves) else {
            return 0;
        };
        let view = window.current_view();
        window.with_element_state(id, |seen: Option<Seen>, _| {
            let seen = seen.unwrap_or_else(|| Clock::add(view, cx));
            (Clock::step(cx), seen)
        })
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        step: &mut u32,
        window: &mut Window,
        _: &mut App,
    ) {
        for (at, place) in (0..).zip(places(bounds)) {
            let color = if at == *step { self.lit } else { self.unlit };
            let radius = sizes::radius_full(sizes::WORKING_DOT);
            window.paint_quad(fill(place, color).corner_radii(radius));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::time::Duration;

    use gpui::{
        AnyWindowHandle, AppContext as _, Context, Entity, Hsla, InteractiveElement as _,
        IntoElement, ParentElement as _, Quad, Render, StyleRefinement, Styled as _,
        TestAppContext, WindowHandle, div,
    };

    use super::*;
    use crate::Theme;

    /// Una vista con tantos indicadores en fila, y cuántas veces se ha pintado.
    struct Rows {
        count: usize,
        /// Cuánto quedan por encima de donde se ve.
        hidden: Pixels,
        renders: Rc<Cell<usize>>,
    }

    impl Render for Rows {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.renders.set(self.renders.get() + 1);
            let text = Theme::of(cx).text;
            let rows = (0..self.count).map(move |row| {
                div().id(row).child(WorkingDots {
                    id: "working".into(),
                    lit: text.primary,
                    unlit: text.tertiary,
                })
            });
            let rows = div().relative().top(-self.hidden).children(rows);
            div().size_full().overflow_hidden().child(rows)
        }
    }

    /// Dos vistas, cada una guardada pintada, como las de los paneles.
    struct Bench {
        views: [Entity<Rows>; 2],
        window: AnyWindowHandle,
        renders: [Rc<Cell<usize>>; 2],
    }

    struct Root([Entity<Rows>; 2]);

    impl Render for Root {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let half = StyleRefinement::default().w_full().h(px(300.));
            let views = self.0.clone().map(|view| view.cached(half.clone()));
            div().size_full().children(views)
        }
    }

    impl Bench {
        /// Abre una ventana, y la deja delante, con esos indicadores en cada vista.
        fn open(counts: [usize; 2], cx: &mut TestAppContext) -> Self {
            cx.update(|cx| {
                if !cx.has_global::<gpui_component::Theme>() {
                    crate::init(cx);
                }
            });
            let renders = [(); 2].map(|()| Rc::new(Cell::new(0)));
            let views = [0, 1].map(|at| {
                let rows = Rows {
                    count: counts[at],
                    hidden: px(0.),
                    renders: Rc::clone(&renders[at]),
                };
                cx.new(|_| rows)
            });
            let root = views.clone();
            let window: WindowHandle<Root> = cx.add_window(|_, _| Root(root));
            let bench = Self {
                views,
                window: window.into(),
                renders,
            };
            bench.activate(cx);
            bench.renders(cx);
            bench
        }

        fn activate(&self, cx: &mut TestAppContext) {
            cx.update_window(self.window, |_, window, _| window.activate_window())
                .unwrap();
            cx.run_until_parked();
        }

        /// Cuántas veces se ha pintado cada vista desde la última vez que se preguntó.
        fn renders(&self, cx: &mut TestAppContext) -> [usize; 2] {
            cx.run_until_parked();
            self.renders.each_ref().map(|renders| renders.take())
        }

        fn change(&self, view: usize, cx: &mut TestAppContext, change: impl FnOnce(&mut Rows)) {
            self.views[view].update(cx, |rows, cx| {
                change(rows);
                cx.notify();
            });
            cx.run_until_parked();
        }

        /// Qué punto lleva resaltado cada indicador que hay pintado, de arriba abajo.
        fn lit(&self, cx: &mut TestAppContext) -> Vec<usize> {
            cx.update_window(self.window, |_, window, cx| {
                let text = Theme::of(cx).text;
                let [lit, unlit] = [text.primary, text.tertiary].map(Hsla::from);
                // GPUI los da en otro orden, y uno redondo, en varios trozos con el mismo sitio.
                let place = |quad: &Quad| (quad.bounds.origin.y, quad.bounds.origin.x);
                let mut quads = window.painted_quads();
                quads.sort_by(|a, b| place(a).partial_cmp(&place(b)).unwrap());
                quads.dedup_by_key(|quad| place(quad));
                let dots = quads
                    .into_iter()
                    .filter_map(|quad| quad.background.as_solid())
                    .filter(|color| [lit, unlit].contains(color))
                    .collect::<Vec<_>>();
                let rows = dots.chunks(motion::WORKING_STEPS as usize);
                rows.map(|row| {
                    assert_eq!(row.iter().filter(|color| **color == lit).count(), 1);
                    row.iter().position(|color| *color == lit).unwrap()
                })
                .collect()
            })
            .unwrap()
        }
    }

    fn wait(time: Duration, cx: &mut TestAppContext) {
        cx.executor().advance_clock(time);
        cx.run_until_parked();
    }

    fn is_waiting(cx: &mut TestAppContext) -> bool {
        cx.update(|cx| cx.default_global::<Clock>().is_waiting)
    }

    fn is_stopped(cx: &mut TestAppContext) -> bool {
        cx.update(|cx| {
            let clock = cx.default_global::<Clock>();
            !clock.is_waiting && clock.start.is_none()
        })
    }

    /// Diez en una vista y dos en otra: cada paso pinta cada vista una vez, y todos van a la
    /// vez.
    #[gpui::test]
    fn con_muchos_a_la_vista_hay_un_solo_reloj(cx: &mut TestAppContext) {
        let bench = Bench::open([10, 2], cx);
        assert_eq!(bench.lit(cx), [0; 12]);
        for step in [1, 2, 0, 1] {
            wait(motion::STEP_WORKING, cx);
            assert_eq!(bench.renders(cx), [1, 1], "al llegar al paso {step}");
            assert_eq!(bench.lit(cx), [step; 12]);
        }
        // Dos veces por segundo, y ni una más.
        wait(Duration::from_secs(60), cx);
        assert_eq!(bench.renders(cx), [120, 120]);
    }

    /// Lo que se pinta por otra cosa no adelanta el paso ni pide otro aviso.
    #[gpui::test]
    fn pintar_entre_dos_pasos_no_cambia_el_ritmo(cx: &mut TestAppContext) {
        let bench = Bench::open([1, 0], cx);
        for _ in 0..3 {
            wait(motion::STEP_WORKING / 5, cx);
            bench.change(0, cx, |rows| rows.count += 1);
        }
        assert_eq!(bench.renders(cx), [3, 0]);
        assert_eq!(bench.lit(cx), [0; 4]);
        wait(motion::STEP_WORKING * 2 / 5, cx);
        assert_eq!(bench.renders(cx), [1, 0]);
        assert_eq!(
            bench.lit(cx),
            [1; 4],
            "los que llegan después van con los demás"
        );
    }

    #[gpui::test]
    fn sin_ninguno_a_la_vista_no_hay_reloj(cx: &mut TestAppContext) {
        let hour = Duration::from_secs(60 * 60);
        let bench = Bench::open([0, 0], cx);
        wait(hour, cx);
        assert_eq!(bench.renders(cx), [0, 0]);
        assert!(is_stopped(cx));

        // Los que dejan de estar no se vuelven a pintar ni una vez.
        bench.change(0, cx, |rows| rows.count = 10);
        assert!(!is_stopped(cx));
        bench.change(0, cx, |rows| rows.count = 0);
        bench.renders(cx);
        wait(hour, cx);
        assert_eq!(bench.renders(cx), [0, 0]);
        assert!(is_stopped(cx));

        // Los que hay fuera de lo que se ve, tampoco.
        bench.change(0, cx, |rows| (rows.count, rows.hidden) = (10, px(400.)));
        bench.renders(cx);
        wait(hour, cx);
        assert_eq!(bench.renders(cx), [0, 0]);
        assert!(is_stopped(cx));

        // Y al volver, empiezan por el primero.
        bench.change(0, cx, |rows| rows.hidden = px(0.));
        assert_eq!(bench.lit(cx), [0; 10]);
        bench.renders(cx);
        wait(motion::STEP_WORKING, cx);
        assert_eq!(bench.renders(cx), [1, 0]);
        assert_eq!(bench.lit(cx), [1; 10]);
    }

    #[gpui::test]
    fn sin_foco_se_quedan_quietos(cx: &mut TestAppContext) {
        let first = Bench::open([10, 0], cx);
        wait(motion::STEP_WORKING, cx);
        assert_eq!(first.lit(cx), [1; 10]);

        // Al abrir otra ventana, la primera deja de ser la activa.
        let second = Bench::open([1, 0], cx);
        assert_eq!(first.lit(cx), [0; 10]);
        first.renders(cx);
        wait(motion::STEP_WORKING * 4, cx);
        assert_eq!(first.renders(cx), [0, 0]);
        assert_eq!(second.renders(cx), [4, 0]);

        first.activate(cx);
        first.renders(cx);
        second.renders(cx);
        wait(motion::STEP_WORKING * 4, cx);
        assert_eq!(first.renders(cx), [4, 0]);
        assert_eq!(second.renders(cx), [0, 0]);
    }

    #[gpui::test]
    fn con_el_movimiento_reducido_se_quedan_quietos(cx: &mut TestAppContext) {
        let bench = Bench::open([10, 0], cx);
        wait(motion::STEP_WORKING, cx);
        cx.update(|cx| cx.set_reduce_motion(true));
        assert_eq!(bench.lit(cx), [0; 10]);
        bench.renders(cx);
        wait(motion::STEP_WORKING * 4, cx);
        assert_eq!(bench.renders(cx), [0, 0]);
        assert!(is_stopped(cx));

        cx.update(|cx| cx.set_reduce_motion(false));
        bench.renders(cx);
        wait(motion::STEP_WORKING, cx);
        assert_eq!(bench.renders(cx), [1, 0]);
    }

    /// Lo que pasa con la ventana minimizada: GPUI no la pinta, aunque se le pida, y nadie
    /// vuelve a preguntar qué paso toca.
    #[gpui::test]
    fn sin_volver_a_pintarse_el_reloj_no_sigue(cx: &mut TestAppContext) {
        let view = cx.new(|_| ()).entity_id();
        let seen = cx.update(|cx| {
            let seen = Clock::add(view, cx);
            assert_eq!(Clock::step(cx), 0);
            seen
        });
        wait(motion::STEP_WORKING / 2, cx);
        assert!(is_waiting(cx));
        wait(motion::STEP_WORKING / 2, cx);
        assert!(!is_waiting(cx));

        // Al volver a pintarse, sigue por el paso que toca.
        wait(motion::STEP_WORKING * 3, cx);
        assert_eq!(cx.update(Clock::step), 1);
        assert!(is_waiting(cx));
        drop(seen);
        wait(motion::STEP_WORKING, cx);
        assert!(is_stopped(cx));
    }

    /// Volver a mitad de un paso no lo alarga: los pasos se cuentan desde que arrancó el
    /// reloj, y no desde que alguien pregunta.
    #[gpui::test]
    fn al_volver_a_mitad_de_un_paso_el_siguiente_llega_a_su_hora(cx: &mut TestAppContext) {
        let view = cx.new(|_| ()).entity_id();
        let _seen = cx.update(|cx| {
            let seen = Clock::add(view, cx);
            assert_eq!(Clock::step(cx), 0);
            seen
        });
        wait(motion::STEP_WORKING * 5 / 2, cx);
        assert_eq!(cx.update(Clock::step), 2);
        assert!(is_waiting(cx));
        wait(motion::STEP_WORKING / 2, cx);
        assert!(!is_waiting(cx), "el aviso llega tarde");
        assert_eq!(cx.update(Clock::step), 0);
    }

    /// Los tres caben justos donde va un icono, con el mismo hueco entre ellos.
    #[test]
    fn ocupan_lo_que_un_icono() {
        let icon = size(sizes::ICON_SMALL, sizes::ICON_SMALL);
        let icon = Bounds::new(point(px(100.), px(20.)), icon);
        let places = places(icon).collect::<Vec<_>>();
        let [first, middle, last] = places[..] else {
            panic!("no son tres: {places:?}");
        };
        assert_eq!(first.left(), icon.left());
        assert_eq!(last.right(), icon.right());
        assert_eq!(middle.center(), icon.center());
        assert_eq!(first.center().y, icon.center().y);
        assert_eq!(first.size, size(sizes::WORKING_DOT, sizes::WORKING_DOT));
        assert!(first.right() < middle.left());
    }
}
