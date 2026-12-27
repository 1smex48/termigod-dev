//! Un texto que puede no caber: se ven unas líneas, y a las demás se llega con la rueda o, con el
//! tabulador en él, con las flechas.

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, Context, Div, FocusHandle, InteractiveElement as _, KeyDownEvent, ParentElement as _,
    Pixels, ScrollHandle, Stateful, StatefulInteractiveElement as _, Styled as _, Window, div,
    point,
};
use tg_ui::{Theme, sizes};

use super::NewSession;
use crate::pieces::{ringed, text_like};

/// Lo que se guarda de uno.
pub(super) struct LongText {
    pub(super) focus: FocusHandle,
    scroll: ScrollHandle,
    /// No cabe. Se sabe cuando ya se ha pintado.
    overflows: bool,
}

impl LongText {
    pub(super) fn new(cx: &App) -> Self {
        Self {
            focus: cx.focus_handle().tab_stop(true),
            scroll: ScrollHandle::new(),
            overflows: false,
        }
    }

    /// Lo enseña desde el principio, porque es otro.
    pub(super) fn rewind(&self) {
        self.scroll.set_offset(point(Pixels::ZERO, Pixels::ZERO));
    }

    /// Mira si cabe, ya pintado. Da si ha cambiado, y entonces hay que volver a pintarlo.
    pub(super) fn measure(&mut self) -> bool {
        let overflows = self.scroll.max_offset().y > Pixels::ZERO;
        std::mem::replace(&mut self.overflows, overflows) != overflows
    }

    /// Lo que queda por encima de lo que se ve.
    pub(super) fn top(&self) -> Pixels {
        -self.scroll.offset().y
    }

    /// Si queda algo por debajo de lo que se ve.
    fn has_more(&self) -> bool {
        self.overflows && self.top() < self.scroll.max_offset().y
    }

    /// `text`, con `most` de alto como mucho. Solo es una parada del tabulador si no cabe.
    pub(super) fn boxed(
        &self,
        text: Stateful<Div>,
        most: Pixels,
        window: &Window,
        cx: &Context<NewSession>,
    ) -> Div {
        let scroll = self.scroll.clone();
        // Si deja de hacer falta con el foco puesto, no lo pierde.
        let is_reachable = self.overflows || self.focus.is_focused(window);
        let text = text
            .max_h(most)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .when(is_reachable, |text| {
                text.track_focus(&self.focus).on_key_down(cx.listener(
                    move |_, event: &KeyDownEvent, _, cx| {
                        if !event.keystroke.modifiers.modified()
                            && let Some(top) = moved(&scroll, &event.keystroke.key)
                        {
                            scroll.set_offset(point(Pixels::ZERO, -top));
                            cx.notify();
                        }
                    },
                ))
            });
        ringed(text, &self.focus, Theme::of(cx).focus.ring, window)
    }

    /// Que hay más, si no cabe. Al llegar al final se quita, y su sitio se queda.
    pub(super) fn cue(&self, cx: &App) -> Option<Div> {
        let more = self.has_more().then(|| {
            div()
                .debug_selector(|| "more".to_owned())
                .child("Hay más abajo")
        });
        self.overflows.then(|| {
            text_like(div(), sizes::TEXT_SMALL)
                .flex_none()
                .h(sizes::TEXT_SMALL.line_height)
                .text_color(Theme::of(cx).text.secondary)
                .children(more)
        })
    }
}

/// Lo que quedaría por encima de lo que se ve con esa tecla. `None` si no es de las que lo mueven.
fn moved(scroll: &ScrollHandle, key: &str) -> Option<Pixels> {
    let line = sizes::TEXT_SMALL.line_height;
    // Una línea se repite, para no perder el sitio.
    let page = scroll.bounds().size.height - line;
    let (top, last) = (-scroll.offset().y, scroll.max_offset().y);
    let top = match key {
        "down" => top + line,
        "up" => top - line,
        "pagedown" => top + page,
        "pageup" => top - page,
        "home" => Pixels::ZERO,
        "end" => last,
        _ => return None,
    };
    Some(top.min(last).max(Pixels::ZERO))
}
