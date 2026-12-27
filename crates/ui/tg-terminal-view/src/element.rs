//! El elemento de GPUI que pinta la rejilla y por el que entra el ratón.

use gpui::{
    App, Bounds, CursorStyle, Element, ElementId, Entity, Focusable, GlobalElementId, Hitbox,
    HitboxBehavior, InspectorElementId, LayoutId, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Point, ScrollEvent, Style, Window, relative,
};
use tg_ui::sizes;

use crate::view::{Ime, Shown, TerminalView};

/// Ocupa todo el sitio que le dejan y pinta en él la pantalla de `view`.
pub(crate) struct Grid {
    pub view: Entity<TerminalView>,
}

/// Lo que se sabe al ir a pintar.
pub(crate) struct Placed {
    /// La esquina de la rejilla, en píxeles del dispositivo.
    origin: Point<i32>,
    /// La vista entera, con sus márgenes.
    area: Hitbox,
    /// La barra de desplazamiento, aunque no se vea.
    bar: Option<Hitbox>,
    shown: Entity<Shown>,
}

impl Grid {
    /// Le pasa a la vista lo que hace el ratón.
    ///
    /// Los movimientos y lo que se suelta le llegan estén donde estén: quien ha pulsado
    /// dentro puede soltar fuera, y al irse el puntero hay que quitar lo que iba con él.
    fn listen(&self, area: &Hitbox, shown: Entity<Shown>, window: &mut Window) {
        let (view, hitbox) = (self.view.downgrade(), area.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            // GPUI suelta esto con el fotograma. Si la vista no está en el siguiente, es que
            // la han quitado.
            let _ = &shown;
            if phase.bubble() && hitbox.is_hovered(window) {
                // Si la vista ya no está, no hay nada que hacer. Ni aquí ni en los demás.
                let _ = view.update(cx, |view, cx| view.mouse_down(event, cx));
            }
        });
        let (view, hitbox) = (self.view.downgrade(), area.clone());
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase.capture() {
                let hovered = hitbox.is_hovered(window);
                let _ = view.update(cx, |view, cx| view.mouse_move(event, hovered, cx));
            }
        });
        let (view, hitbox) = (self.view.downgrade(), area.clone());
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if phase.capture() {
                let hovered = hitbox.is_hovered(window);
                let _ = view.update(cx, |view, cx| view.mouse_up(event, hovered, cx));
            }
        });
        let (view, hitbox) = (self.view.downgrade(), area.clone());
        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
            if phase.bubble() && hitbox.should_handle_scroll(window) {
                cx.stop_propagation();
                let _ = view.update(cx, |view, cx| view.wheel(event, cx));
            }
        });
    }
}

impl Element for Grid {
    type RequestLayoutState = ();
    type PrepaintState = Placed;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Placed {
        // GPUI la pone en un píxel entero, pero lo dice en los suyos: al volver, la cuenta
        // no siempre sale exacta.
        let scale = window.scale_factor();
        let origin = bounds
            .origin
            .map(|length| (f32::from(length) * scale).round() as i32);
        self.view
            .update(cx, |view, cx| view.prepare(origin, bounds.size, window, cx));
        let margins = Bounds {
            origin: bounds.origin
                - gpui::point(sizes::TERMINAL_PADDING_X, sizes::TERMINAL_PADDING_Y),
            size: bounds.size
                + gpui::size(
                    sizes::TERMINAL_PADDING_X * 2.,
                    sizes::TERMINAL_PADDING_Y * 2.,
                ),
        };
        let bar = self.view.read(cx).bar_bounds();
        Placed {
            shown: self.view.update(cx, TerminalView::shown),
            origin,
            area: window.insert_hitbox(margins, HitboxBehavior::Normal),
            bar: bar.map(|bar| window.insert_hitbox(bar, HitboxBehavior::Normal)),
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        placed: &mut Placed,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.listen(&placed.area, placed.shown.clone(), window);
        let view = self.view.read(cx);
        window.set_cursor_style(view.style(), &placed.area);
        if let Some(bar) = &placed.bar {
            window.set_cursor_style(CursorStyle::Arrow, bar);
        }
        if view.is_dragging_bar() {
            window.set_window_cursor_style(CursorStyle::Arrow);
        }
        let origin = placed.origin;
        // Todo en una capa: dentro de ella GPUI pinta los rectángulos, después las líneas y
        // después el texto, y no tiene que buscarle sitio a cada letra. Lo que se resalta va
        // en otra, para taparlo, y el cursor va fuera, y así tapa lo que hay en su celda.
        window.paint_layer(|window| view.orders(origin, &mut |order| order.paint(window)));
        window.paint_layer(|window| {
            view.highlight_orders(origin, &mut |order| order.paint(window));
        });
        view.cursor_orders(origin, &mut |order| order.paint(window));
        view.thumb_orders(&mut |order| order.paint(window));
        let ime = Ime::new(self.view.downgrade());
        window.handle_input(&view.focus_handle(cx), ime, cx);
    }
}
