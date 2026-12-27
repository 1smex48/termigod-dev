//! Lo que hace falta para pintar algo que se va. El reloj de lo que se mueve es de `tg-ui`
//! ([`tg_ui::Passage`] y [`tg_ui::Fade`]).

use gpui::{
    AnyElement, App, Bounds, ContentMask, Element, ElementId, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, Pixels, Size, Window,
};

/// Algo que se pinta y no recibe nada del ratón: lo recibe lo que tenga debajo.
///
/// Es para lo que ya no está y se ve irse. GPUI no tiene cómo pedirlo: aquí se le dice, al
/// colocarlo, que no se ve nada de ello, y al pintarlo, que sí.
pub(crate) struct Untouchable(AnyElement);

impl Untouchable {
    pub(crate) fn new(element: impl IntoElement) -> Self {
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
