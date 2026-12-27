//! Lo que hay abierto encima de los paneles, la paleta o una pregunta, y de quién es el foco
//! mientras tanto.
//!
//! El teclado es suyo, pero el panel que lo tenía sigue contando como el que tiene el foco
//! ([`Shell::focused`]): desde él se hace lo que se elija, y a él vuelve. Si se cierra solo, lo
//! hereda otro, como siempre. Hay una cosa abierta como mucho.

use std::time::Duration;

use gpui::{AnyView, Context, Entity, FocusHandle, Pixels, Window};
use tg_types::PanelSpec;
use tg_ui::motion;

use super::Shell;
use super::leaving::Gone;
use super::questions::Motive;
use crate::palette::Palette;
use crate::question::Question;

/// Lo que está abierto, y a dónde vuelve el foco.
pub(super) struct Open {
    pub(super) view: Overlay,
    /// El panel desde el que se hace lo que se elija, y que tendrá el foco al cerrarlo.
    pub(super) from: PanelSpec,
    /// Lo que tenía el foco: puede ser algo de dentro de ese panel.
    pub(super) back: Option<FocusHandle>,
}

pub(super) enum Overlay {
    Palette(Entity<Palette>),
    /// Una pregunta, y de qué va.
    Question(Entity<Question>, Motive),
}

impl Overlay {
    pub(super) fn view(&self) -> AnyView {
        match self {
            Self::Palette(view) => view.clone().into(),
            Self::Question(view, _) => view.clone().into(),
        }
    }

    /// Cuánto tarda en entrar, y hacia dónde se desliza al irse, que es de donde vino.
    fn movement(&self) -> (Duration, Pixels) {
        match self {
            Self::Palette(_) => (motion::DURATION_NORMAL, -motion::DISTANCE_SHORT),
            Self::Question(..) => (motion::DURATION_SLOW, motion::DISTANCE_MEDIUM),
        }
    }
}

impl Open {
    /// Ahora le toca a otro panel.
    pub(super) fn now_from(&mut self, panel: PanelSpec) {
        self.from = panel;
        self.back = None;
    }
}

impl Shell {
    /// Cierra lo que haya abierto y devuelve el foco a donde estaba. `key` es la tecla con la que
    /// se ha hecho: mientras siga apretada, no es para nadie.
    pub(crate) fn close_overlay(
        &mut self,
        key: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Antes de quitarlo: después, el foco no está en ningún panel.
        let here = self.here(window, cx);
        let Some(Open { view, back, .. }) = self.overlay.take() else {
            return;
        };
        if let Some(key) = key {
            self.held_key = Some(key.to_owned());
        }
        if let Some(handle) = here.and_then(|here| self.panels.get(here)) {
            // Mientras estaba abierto, el panel puede haber cambiado por dentro: un terminal
            // que se ha vuelto a abrir, o que ahora ya tiene vista.
            let same = back.filter(|back| back.is_rendered(window) && back != handle.outer());
            let back = same.unwrap_or_else(|| handle.target(cx));
            back.focus(window, cx);
        }
        let (entered, toward) = view.movement();
        let view = view.view();
        self.leave(
            Gone::Overlay {
                view,
                entered,
                toward,
            },
            cx,
        );
        cx.notify();
    }
}
