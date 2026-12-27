//! Lo que sale al pasar el ratón, para quien usa solo el teclado: quedarse quieto un momento es
//! como dejar el ratón encima.

use gpui::{
    Anchor, AnyElement, Bounds, Context, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Pixels, Styled as _, Task, Window, anchored, deferred, div, point, px,
};
use gpui_component::tooltip::Tooltip;
use tg_ui::{motion, sizes};

use super::AgentsView;
use super::list::tip_lines;
use crate::rows::RowId;

/// Lo que pone el botón de crear una al pasar el ratón.
pub(super) const NEW_SESSION: &str = "Nueva sesión";

/// Lo que le pone GPUI Kit a un tooltip alrededor del texto, entre los dos lados: 12 px de
/// margen, uno de borde y 8 por dentro en cada uno.
const AROUND: Pixels = px(42.);

/// De qué se cuenta algo.
#[derive(Debug, Clone, PartialEq, Eq)]
enum About {
    /// De la fila elegida.
    Row(RowId),
    /// Del botón de crear una, que solo es un dibujo.
    New,
}

/// Lo que se cuenta de donde está el teclado, y desde cuándo está ahí.
#[derive(Default)]
pub(super) struct Hint {
    about: Option<About>,
    is_open: bool,
    /// Se deja de esperar al irse a otro sitio.
    _wait: Option<Task<()>>,
}

impl Hint {
    pub(super) fn is_open(&self) -> bool {
        self.is_open
    }
}

impl AgentsView {
    /// Mira en cada fotograma si el teclado se ha ido a otro sitio: entonces se quita, y se vuelve
    /// a esperar.
    pub(super) fn follow_hint(&mut self, window: &Window, cx: &mut Context<Self>) {
        // Con el ratón, sale donde esté el ratón. Y con otra app delante no se queda flotando.
        let is_keyboard = window.last_input_was_keyboard() && window.is_window_active();
        let about = if !is_keyboard {
            None
        } else if self.focus.is_focused(window) {
            self.cursor().map(About::Row)
        } else {
            let is_new = self.buttons.new.is_focused(window);
            is_new.then_some(About::New)
        };
        if self.hint.about == about {
            return;
        }
        let wait = about.is_some().then(|| {
            cx.spawn(async move |view, cx| {
                cx.background_executor().timer(motion::DELAY_TOOLTIP).await;
                // Sin la barra no hay nada que enseñar.
                _ = view.update(cx, |view, cx| {
                    view.hint.is_open = true;
                    cx.notify();
                });
            })
        });
        self.hint = Hint {
            about,
            is_open: false,
            _wait: wait,
        };
    }

    /// Lo quita sin moverse de ahí, y no vuelve a salir hasta que se mueva.
    pub(super) fn close_hint(&mut self, cx: &mut Context<Self>) {
        self.hint.is_open = false;
        cx.notify();
    }

    /// Al lado de la barra, a la altura de aquello de lo que habla: encima taparía las otras filas. Si
    /// por ese lado no cabe, `anchored` lo pone al otro, y no deja que se salga de la ventana.
    pub(super) fn hint(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let about = self.hint.about.as_ref().filter(|_| self.hint.is_open)?;
        let list = self.scroll.base_handle().bounds();
        let (lines, top, bottom) = match about {
            About::Row(id) => {
                let row = self.rows.list.get(self.rows.position(id)?)?;
                let bottom = self.foot_of(id).y;
                (self.tip(id), bottom - row.height(), bottom)
            }
            About::New => {
                let lines = vec![NEW_SESSION.to_owned()];
                (lines, list.top() - sizes::BAR_HEIGHT, list.top())
            }
        };
        let beside = Bounds::from_corners(point(list.left(), top), point(list.right(), bottom));
        let room = list.left().max(window.viewport_size().width - list.right());
        let width = (room - AROUND).clamp(sizes::SIDEBAR_MIN_WIDTH, sizes::SIDEBAR_MAX_WIDTH);
        let text = Tooltip::element(move |_, _| tip_lines(&lines).max_w(width)).build(window, cx);
        let hint = anchored()
            .attach(beside, Anchor::TopRight)
            .child(div().debug_selector(|| "hint".to_owned()).child(text));
        Some(deferred(hint).with_priority(1).into_any_element())
    }
}
